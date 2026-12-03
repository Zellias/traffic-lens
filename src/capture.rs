use std::{
    collections::BTreeMap,
    io::Read,
    sync::{Arc, Mutex},
    time::{SystemTime, UNIX_EPOCH},
};

use base64::{Engine, engine::general_purpose::STANDARD};
use hudsucker::hyper::HeaderMap;
use serde::Serialize;

const MAX_FLOWS: usize = 400;
const MAX_MESSAGES: usize = 48;
const BODY_LIMIT: usize = 32 * 1024;
const MESSAGE_LIMIT: usize = 2 * 1024;

#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Http,
    Websocket,
    Tunnel,
    Tcp,
    Udp,
}

#[derive(Clone, Copy)]
pub enum Direction {
    Outgoing,
    Incoming,
}

#[derive(Clone, Serialize)]
pub struct Summary {
    id: u64,
    pub kind: Kind,
    pub method: String,
    url: String,
    peer: String,
    started: u64,
    pub status: Option<u16>,
    pub state: &'static str,
    pub duration_ms: Option<u64>,
    sent: u64,
    received: u64,
}

#[derive(Default)]
struct Preview {
    bytes: Vec<u8>,
    total: u64,
}

impl Preview {
    fn append(&mut self, data: &[u8], limit: usize) {
        self.total += data.len() as u64;
        let remaining = limit.saturating_sub(self.bytes.len());
        self.bytes
            .extend_from_slice(&data[..remaining.min(data.len())]);
    }

    fn view(&self, headers: &Headers) -> PreviewView {
        let encoding = headers
            .iter()
            .find(|(name, _)| name == "content-encoding")
            .map(|(_, value)| value.trim().to_ascii_lowercase())
            .unwrap_or_default();

        let mut decoded = Vec::new();
        let compressed = match encoding.as_str() {
            "gzip" | "x-gzip" => unpack(
                flate2::read::GzDecoder::new(self.bytes.as_slice()),
                &mut decoded,
            ),
            "deflate" => unpack(
                flate2::read::ZlibDecoder::new(self.bytes.as_slice()),
                &mut decoded,
            ),
            "br" => unpack(
                brotli::Decompressor::new(self.bytes.as_slice(), 4096),
                &mut decoded,
            ),
            _ => false,
        };
        let truncated = self.total > self.bytes.len() as u64 || decoded.len() > BODY_LIMIT;
        decoded.truncate(BODY_LIMIT);
        let bytes = if compressed { &decoded } else { &self.bytes };
        let content = match std::str::from_utf8(bytes) {
            Ok(text)
                if text
                    .chars()
                    .all(|c| !c.is_control() || matches!(c, '\t' | '\r' | '\n')) =>
            {
                text.to_owned()
            }
            _ => STANDARD.encode(bytes),
        };
        let format = if std::str::from_utf8(bytes).is_ok_and(|text| text == content) {
            "text"
        } else {
            "base64"
        };
        PreviewView {
            content,
            format,
            bytes: self.total,
            truncated,
        }
    }
}

fn unpack(reader: impl Read, decoded: &mut Vec<u8>) -> bool {
    reader
        .take(BODY_LIMIT as u64 + 1)
        .read_to_end(decoded)
        .is_ok()
        || !decoded.is_empty()
}

#[derive(Serialize)]
struct PreviewView {
    content: String,
    format: &'static str,
    bytes: u64,
    truncated: bool,
}

pub type Headers = Vec<(String, String)>;

pub fn headers(map: &HeaderMap) -> Headers {
    map.iter()
        .take(100)
        .map(|(name, value)| {
            let bytes = value.as_bytes();
            let text = String::from_utf8_lossy(&bytes[..bytes.len().min(2048)]);
            (name.as_str().to_owned(), text.into_owned())
        })
        .collect()
}

struct Flow {
    summary: Summary,
    pub request: Headers,
    pub response: Headers,
    pub protocol: String,
    pub error: Option<String>,
    outgoing: Preview,
    incoming: Preview,
    messages: Vec<Message>,
    omitted_messages: u64,
}

#[derive(Serialize)]
struct Message {
    at: u64,
    direction: &'static str,
    opcode: &'static str,
    preview: PreviewView,
}

#[derive(Default)]
struct State {
    next_id: u64,
    revision: u64,
    flows: BTreeMap<u64, Flow>,
}

#[derive(Clone, Default)]
pub struct Capture(Arc<Mutex<State>>);

#[derive(Serialize)]
pub struct Snapshot {
    revision: u64,
    rows: Vec<Summary>,
}

#[derive(Serialize)]
pub struct Detail<'a> {
    #[serde(flatten)]
    summary: &'a Summary,
    protocol: &'a str,
    request_headers: &'a Headers,
    response_headers: &'a Headers,
    error: &'a Option<String>,
    outgoing: PreviewView,
    incoming: PreviewView,
    messages: &'a [Message],
    omitted_messages: u64,
}

impl Capture {
    pub fn start(&self, kind: Kind, method: &str, url: &str, peer: &str, protocol: &str) -> u64 {
        let mut state = self.0.lock().unwrap();
        state.next_id += 1;
        state.revision += 1;
        let id = state.next_id;
        if state.flows.len() == MAX_FLOWS {
            state.flows.pop_first();
        }
        let url = url.chars().take(4096).collect();
        state.flows.insert(
            id,
            Flow {
                summary: Summary {
                    id,
                    kind,
                    method: method.to_owned(),
                    url,
                    peer: peer.to_owned(),
                    started: now(),
                    status: None,
                    state: "Pending",
                    duration_ms: None,
                    sent: 0,
                    received: 0,
                },
                request: Vec::new(),
                response: Vec::new(),
                protocol: protocol.to_owned(),
                error: None,
                outgoing: Preview::default(),
                incoming: Preview::default(),
                messages: Vec::new(),
                omitted_messages: 0,
            },
        );
        id
    }

    fn update(&self, id: u64, change: impl FnOnce(&mut Flow)) {
        let mut state = self.0.lock().unwrap();
        if let Some(flow) = state.flows.get_mut(&id) {
            change(flow);
            state.revision += 1;
        }
    }

    pub fn request(&self, id: u64, headers: Headers) {
        self.update(id, |flow| flow.request = headers);
    }

    pub fn response(&self, id: u64, status: u16, headers: Headers, protocol: &str) {
        self.update(id, |flow| {
            flow.response = headers;
            flow.protocol = protocol.to_owned();
            flow.summary.status = Some(status);
            flow.summary.state = if status == 101 { "Open" } else { "Receiving" };
        });
    }

    pub fn state(&self, id: u64, value: &'static str) {
        self.update(id, |flow| flow.summary.state = value);
    }

    pub fn finish(&self, id: u64, status: &'static str, error: Option<String>) {
        self.update(id, |flow| {
            flow.summary.duration_ms = Some(now().saturating_sub(flow.summary.started));
            flow.summary.state = status;
            flow.error = error;
        });
    }

    pub fn bytes(&self, id: u64, direction: Direction, bytes: &[u8]) {
        self.update(id, |flow| match direction {
            Direction::Outgoing => {
                flow.outgoing.append(bytes, BODY_LIMIT);
                flow.summary.sent = flow.outgoing.total;
            }
            Direction::Incoming => {
                flow.incoming.append(bytes, BODY_LIMIT);
                flow.summary.received = flow.incoming.total;
            }
        });
    }

    pub fn message(&self, id: u64, direction: Direction, opcode: &'static str, bytes: &[u8]) {
        self.update(id, |flow| {
            let label = match direction {
                Direction::Outgoing => {
                    flow.summary.sent += bytes.len() as u64;
                    "Sent"
                }
                Direction::Incoming => {
                    flow.summary.received += bytes.len() as u64;
                    "Received"
                }
            };
            if flow.messages.len() == MAX_MESSAGES {
                flow.omitted_messages += 1;
                return;
            }
            let mut preview = Preview::default();
            preview.append(bytes, MESSAGE_LIMIT);
            flow.messages.push(Message {
                at: now(),
                direction: label,
                opcode,
                preview: preview.view(&Vec::new()),
            });
        });
    }

    pub fn snapshot(&self, since: Option<u64>) -> Option<Snapshot> {
        let state = self.0.lock().unwrap();
        (since != Some(state.revision)).then(|| Snapshot {
            revision: state.revision,
            rows: state
                .flows
                .values()
                .map(|flow| flow.summary.clone())
                .collect(),
        })
    }

    pub fn detail(&self, id: u64) -> Option<serde_json::Value> {
        let state = self.0.lock().unwrap();
        let flow = state.flows.get(&id)?;
        Some(
            serde_json::to_value(Detail {
                summary: &flow.summary,
                protocol: &flow.protocol,
                request_headers: &flow.request,
                response_headers: &flow.response,
                error: &flow.error,
                outgoing: flow.outgoing.view(&flow.request),
                incoming: flow.incoming.view(&flow.response),
                messages: &flow.messages,
                omitted_messages: flow.omitted_messages,
            })
            .expect("serializable flow"),
        )
    }

    pub fn clear(&self) {
        let mut state = self.0.lock().unwrap();
        state.flows.clear();
        state.revision += 1;
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}
