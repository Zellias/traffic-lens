use std::{
    net::{IpAddr, SocketAddr},
    sync::Arc,
};

use anyhow::{Context, Result};
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde::Deserialize;

use crate::{capture::Capture, http_proxy::CERT_URL};

#[derive(Clone)]
pub struct Viewer {
    capture: Capture,
    cert: Arc<Vec<u8>>,
    token: String,
    http: SocketAddr,
    socks: SocketAddr,
    ui: SocketAddr,
    device: Option<IpAddr>,
}

impl Viewer {
    pub fn new(
        capture: Capture,
        cert: Arc<Vec<u8>>,
        http: SocketAddr,
        socks: SocketAddr,
        ui: SocketAddr,
        device: Option<IpAddr>,
    ) -> Result<Self> {
        let mut key = [0; 24];
        getrandom::fill(&mut key).context("generate inspector access key")?;
        Ok(Self {
            capture,
            cert,
            token: URL_SAFE_NO_PAD.encode(key),
            http,
            socks,
            ui,
            device,
        })
    }

    pub fn url(&self) -> String {
        format!("http://{}/#{}", self.ui, self.token)
    }

    pub fn router(self) -> Router {
        Router::new()
            .route(
                "/",
                get(|| async {
                    asset(
                        "text/html; charset=utf-8",
                        include_bytes!("../web/index.html"),
                    )
                }),
            )
            .route(
                "/app.js",
                get(|| async {
                    asset(
                        "text/javascript; charset=utf-8",
                        include_bytes!("../web/app.js"),
                    )
                }),
            )
            .route(
                "/style.css",
                get(|| async {
                    asset(
                        "text/css; charset=utf-8",
                        include_bytes!("../web/style.css"),
                    )
                }),
            )
            .route("/api/config", get(config))
            .route("/api/traffic", get(traffic))
            .route("/api/traffic/{id}", get(detail))
            .route("/api/clear", post(clear))
            .route("/api/ca", get(cert))
            .with_state(self)
    }

    fn authenticate(&self, headers: &HeaderMap) -> std::result::Result<(), StatusCode> {
        let auth = headers
            .get(header::AUTHORIZATION)
            .and_then(|value| value.to_str().ok());
        if auth.and_then(|value| value.strip_prefix("Bearer ")) == Some(self.token.as_str()) {
            Ok(())
        } else {
            Err(StatusCode::UNAUTHORIZED)
        }
    }
}

fn asset(content_type: &'static str, bytes: &'static [u8]) -> Response {
    ([
        (header::CONTENT_TYPE, content_type),
        (header::CACHE_CONTROL, "no-store"),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::CONTENT_SECURITY_POLICY, "default-src 'self'; base-uri 'none'; frame-ancestors 'none'; object-src 'none'; form-action 'none'"),
        (header::REFERRER_POLICY, "no-referrer"),
    ], bytes).into_response()
}

async fn config(
    State(state): State<Viewer>,
    headers: HeaderMap,
) -> std::result::Result<impl IntoResponse, StatusCode> {
    state.authenticate(&headers)?;
    Ok(private_json(serde_json::json!({
        "host": state.http.ip(),
        "http": state.http.port(),
        "socks": state.socks.port(),
        "device": state.device,
        "certificate_url": CERT_URL,
    })))
}

#[derive(Deserialize)]
struct Changes {
    since: Option<u64>,
}

async fn traffic(
    State(state): State<Viewer>,
    headers: HeaderMap,
    Query(changes): Query<Changes>,
) -> std::result::Result<Response, StatusCode> {
    state.authenticate(&headers)?;
    Ok(match state.capture.snapshot(changes.since) {
        Some(snapshot) => private_json(snapshot).into_response(),
        None => StatusCode::NO_CONTENT.into_response(),
    })
}

async fn detail(
    State(state): State<Viewer>,
    headers: HeaderMap,
    Path(id): Path<u64>,
) -> std::result::Result<impl IntoResponse, StatusCode> {
    state.authenticate(&headers)?;
    state
        .capture
        .detail(id)
        .map(private_json)
        .ok_or(StatusCode::NOT_FOUND)
}

async fn clear(
    State(state): State<Viewer>,
    headers: HeaderMap,
) -> std::result::Result<StatusCode, StatusCode> {
    state.authenticate(&headers)?;
    state.capture.clear();
    Ok(StatusCode::NO_CONTENT)
}

async fn cert(
    State(state): State<Viewer>,
    headers: HeaderMap,
) -> std::result::Result<impl IntoResponse, StatusCode> {
    state.authenticate(&headers)?;
    Ok((
        [
            (header::CONTENT_TYPE, "application/x-x509-ca-cert"),
            (
                header::CONTENT_DISPOSITION,
                "attachment; filename=traffic-lens-ca.cer",
            ),
            (header::CACHE_CONTROL, "no-store"),
        ],
        state.cert.as_ref().clone(),
    ))
}

fn private_json(value: impl serde::Serialize) -> impl IntoResponse {
    (
        [
            (header::CACHE_CONTROL, "no-store"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        Json(value),
    )
}
