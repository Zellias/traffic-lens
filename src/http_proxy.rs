use std::{
    net::IpAddr,
    pin::Pin,
    sync::Arc,
    task::{Context, Poll},
    time::Duration,
};

use http_body_util::BodyExt;
use hudsucker::{
    Body, HttpContext, HttpHandler, RequestOrResponse,
    futures::{SinkExt, StreamExt},
    hyper::{Method, Request, Response, StatusCode, Uri, body::Body as HttpBody, header},
    hyper_util::client::legacy,
    rustls::ClientConfig,
};
use tokio_tungstenite::{Connector, connect_async_tls_with_config, tungstenite::Message};

use crate::capture::{Capture, Direction, Kind, headers};

pub const CERT_URL: &str = "http://traffic-lens.test/ca.cer";

#[derive(Clone)]
pub struct Inspector {
    pub capture: Capture,
    pub device: Option<IpAddr>,
    pub cert: Arc<Vec<u8>>,
    pub tls: Arc<ClientConfig>,
    pub pass_through: Arc<Vec<String>>,
    id: Option<u64>,
}

impl Inspector {
    pub fn new(
        capture: Capture,
        device: Option<IpAddr>,
        cert: Arc<Vec<u8>>,
        tls: Arc<ClientConfig>,
        pass_through: Vec<String>,
    ) -> Self {
        Self {
            capture,
            device,
            cert,
            tls,
            pass_through: Arc::new(pass_through),
            id: None,
        }
    }

    async fn websocket(&self, mut req: Request<Body>, id: u64) -> Response<Body> {
        let Ok((mut response, client_upgrade)) = hyper_tungstenite::upgrade(&mut req, None) else {
            self.capture
                .finish(id, "Failed", Some("Invalid WebSocket handshake".into()));
            return error_response(StatusCode::BAD_REQUEST, "Invalid WebSocket handshake");
        };

        let mut uri = req.uri().clone().into_parts();
        uri.scheme = Some(
            if req.uri().scheme_str() == Some("https") {
                "wss"
            } else {
                "ws"
            }
            .parse()
            .unwrap(),
        );
        let Ok(uri) = Uri::from_parts(uri) else {
            self.capture
                .finish(id, "Failed", Some("Invalid WebSocket destination".into()));
            return error_response(StatusCode::BAD_REQUEST, "Invalid WebSocket destination");
        };
        let (mut parts, _) = req.into_parts();
        parts.uri = uri;
        parts.headers.remove(header::SEC_WEBSOCKET_EXTENSIONS);
        let upstream = Request::from_parts(parts, ());

        let result = tokio::time::timeout(
            Duration::from_secs(15),
            connect_async_tls_with_config(
                upstream,
                None,
                false,
                Some(Connector::Rustls(self.tls.clone())),
            ),
        )
        .await;

        let (mut upstream, upstream_response) = match result {
            Ok(Ok(connection)) => connection,
            Ok(Err(tokio_tungstenite::tungstenite::Error::Http(upstream))) => {
                let (parts, body) = (*upstream).into_parts();
                self.capture.response(
                    id,
                    parts.status.as_u16(),
                    headers(&parts.headers),
                    "WebSocket",
                );
                if let Some(bytes) = &body {
                    self.capture.bytes(id, Direction::Incoming, bytes);
                }
                self.capture.finish(id, "Rejected", None);
                let mut response = Response::new(body.unwrap_or_default().into());
                *response.status_mut() = parts.status;
                *response.headers_mut() = parts.headers;
                return response;
            }
            failure => {
                let message = match failure {
                    Ok(Err(error)) => error.to_string(),
                    Err(_) => "Upstream WebSocket timed out".into(),
                    Ok(Ok(_)) => unreachable!(),
                };
                self.capture.response(id, 502, Vec::new(), "WebSocket");
                self.capture.finish(id, "Failed", Some(message));
                return error_response(StatusCode::BAD_GATEWAY, "Upstream WebSocket failed");
            }
        };

        for (name, value) in upstream_response.headers() {
            if !matches!(
                name.as_str(),
                "connection"
                    | "upgrade"
                    | "sec-websocket-accept"
                    | "sec-websocket-extensions"
                    | "content-length"
                    | "transfer-encoding"
            ) {
                response.headers_mut().append(name, value.clone());
            }
        }

        self.capture
            .response(id, 101, headers(response.headers()), "WebSocket");
        let capture = self.capture.clone();
        tokio::spawn(async move {
            let result = async {
                let mut client = client_upgrade.await?;
                loop {
                    let (message, direction) = tokio::select! {
                        message = client.next() => (message, Direction::Outgoing),
                        message = upstream.next() => (message, Direction::Incoming),
                    };
                    let Some(message) = message else { break };
                    let message = message?;
                    let opcode = match &message {
                        Message::Text(_) => "Text",
                        Message::Binary(_) => "Binary",
                        Message::Ping(_) => "Ping",
                        Message::Pong(_) => "Pong",
                        Message::Close(_) => "Close",
                        Message::Frame(_) => "Frame",
                    };
                    let closing = message.is_close();
                    if let Message::Close(Some(frame)) = &message {
                        let description = format!("{} {}", frame.code, frame.reason);
                        capture.message(id, direction, opcode, description.as_bytes());
                    } else {
                        capture.message(id, direction, opcode, &message.clone().into_data());
                    }
                    match (direction, message) {
                        (Direction::Outgoing, Message::Ping(_)) => client.flush().await?,
                        (Direction::Incoming, Message::Ping(_)) => upstream.flush().await?,
                        (_, Message::Pong(_)) => (),
                        (Direction::Outgoing, message) => upstream.send(message).await?,
                        (Direction::Incoming, message) => client.send(message).await?,
                    }
                    if closing {
                        match direction {
                            Direction::Outgoing => {
                                let _ = client.flush().await;
                            }
                            Direction::Incoming => {
                                let _ = upstream.flush().await;
                            }
                        }
                        break;
                    }
                }
                Ok::<_, anyhow::Error>(())
            }
            .await;
            match result {
                Ok(()) => capture.finish(id, "Closed", None),
                Err(error) => capture.finish(id, "Failed", Some(error.to_string())),
            }
        });
        response.map(Body::from)
    }
}

impl HttpHandler for Inspector {
    async fn handle_request(
        &mut self,
        ctx: &HttpContext,
        mut req: Request<Body>,
    ) -> RequestOrResponse {
        if self
            .device
            .is_some_and(|device| ctx.client_addr.ip() != device)
        {
            return error_response(StatusCode::FORBIDDEN, "This device is not permitted").into();
        }
        if req.uri().host() == Some("traffic-lens.test") {
            if req.method() == Method::GET && req.uri().path() == "/health" {
                return error_response(StatusCode::NO_CONTENT, "").into();
            }
            if req.method() == Method::GET && req.uri().path() == "/ca.cer" {
                return Response::builder()
                    .header(header::CONTENT_TYPE, "application/x-x509-ca-cert")
                    .header(
                        header::CONTENT_DISPOSITION,
                        "attachment; filename=traffic-lens-ca.cer",
                    )
                    .body(Body::from(self.cert.as_ref().clone()))
                    .unwrap()
                    .into();
            }
            return error_response(StatusCode::NOT_FOUND, CERT_URL).into();
        }

        let websocket = hyper_tungstenite::is_upgrade_request(&req);
        let kind = if req.method() == Method::CONNECT {
            Kind::Tunnel
        } else if websocket {
            Kind::Websocket
        } else {
            Kind::Http
        };
        let url = if websocket {
            req.uri().to_string().replacen("http", "ws", 1)
        } else {
            req.uri().to_string()
        };
        let id = self.capture.start(
            kind,
            req.method().as_str(),
            &url,
            &ctx.client_addr.to_string(),
            &format!("{:?}", req.version()),
        );
        self.id = Some(id);
        req.headers_mut().remove(header::PROXY_AUTHORIZATION);
        req.headers_mut().remove("proxy-connection");
        self.capture.request(id, headers(req.headers()));

        if kind == Kind::Tunnel {
            self.capture.state(id, "Requested");
            return req.into();
        }

        if websocket {
            return self.websocket(req, id).await.into();
        }

        req.map(|body| Tap::wrap(body, self.capture.clone(), id, Direction::Outgoing))
            .into()
    }

    async fn handle_response(&mut self, _: &HttpContext, res: Response<Body>) -> Response<Body> {
        let Some(id) = self.id else { return res };
        self.capture.response(
            id,
            res.status().as_u16(),
            headers(res.headers()),
            &format!("{:?}", res.version()),
        );
        res.map(|body| Tap::wrap(body, self.capture.clone(), id, Direction::Incoming))
    }

    async fn handle_error(&mut self, _: &HttpContext, error: legacy::Error) -> Response<Body> {
        if let Some(id) = self.id {
            self.capture.response(id, 502, Vec::new(), "HTTP");
            self.capture
                .finish(id, "Failed", Some(format!("{error:#}")));
        }
        error_response(StatusCode::BAD_GATEWAY, "Upstream request failed")
    }

    async fn should_intercept_connect(&mut self, _: &HttpContext, req: &Request<Body>) -> bool {
        !self.pass_through.iter().any(|host| {
            req.uri()
                .host()
                .is_some_and(|value| value.eq_ignore_ascii_case(host))
        })
    }
}

fn error_response(status: StatusCode, content: &'static str) -> Response<Body> {
    Response::builder()
        .status(status)
        .body(content.into())
        .unwrap()
}

struct Tap {
    body: Body,
    capture: Capture,
    id: u64,
    direction: Direction,
    done: bool,
}

impl Tap {
    fn wrap(body: Body, capture: Capture, id: u64, direction: Direction) -> Body {
        if body.is_end_stream() {
            if matches!(direction, Direction::Incoming) {
                capture.finish(id, "Complete", None);
            }
            return body;
        }
        Body::from(
            Self {
                body,
                capture,
                id,
                direction,
                done: false,
            }
            .boxed(),
        )
    }

    fn finish(&mut self, state: &'static str, error: Option<String>) {
        if !self.done {
            self.done = true;
            if matches!(self.direction, Direction::Incoming) {
                self.capture.finish(self.id, state, error);
            }
        }
    }
}

impl HttpBody for Tap {
    type Data = <Body as HttpBody>::Data;
    type Error = <Body as HttpBody>::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<hudsucker::hyper::body::Frame<Self::Data>, Self::Error>>> {
        let frame = Pin::new(&mut self.body).poll_frame(cx);
        match &frame {
            Poll::Ready(Some(Ok(frame))) => {
                if let Some(data) = frame.data_ref() {
                    self.capture.bytes(self.id, self.direction, data);
                }
                if self.body.is_end_stream() {
                    self.finish("Complete", None);
                }
            }
            Poll::Ready(Some(Err(error))) => self.finish("Failed", Some(error.to_string())),
            Poll::Ready(None) => self.finish("Complete", None),
            Poll::Pending => (),
        }
        frame
    }

    fn is_end_stream(&self) -> bool {
        self.body.is_end_stream()
    }

    fn size_hint(&self) -> hudsucker::hyper::body::SizeHint {
        self.body.size_hint()
    }
}

impl Drop for Tap {
    fn drop(&mut self) {
        self.finish("Interrupted", None);
    }
}
