//! Local bridge for the Couchline browser extension (YouTube tabs).
//!
//! The extension POSTs the tab's state to `http://127.0.0.1:47480/state` with
//! `X-Couchline: 1` and gets back the commands queued since its last report.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::routing::post;
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::task::JoinHandle;

use super::PlayerError;
use crate::sync::{PlayState, Status, valid_rate};

pub const BRIDGE_PORT: u16 = 47480;
const STALE: Duration = Duration::from_secs(2);

#[derive(Default)]
struct Shared {
    status: Option<(Status, Instant)>,
    commands: Vec<Value>,
}

pub struct BrowserBridge {
    shared: Arc<Mutex<Shared>>,
    task: JoinHandle<()>,
}

#[derive(Deserialize)]
struct Report {
    state: Option<String>,
    #[serde(default)]
    t: f64,
    #[serde(default)]
    length: f64,
    /// Missing from extensions before 0.1.2.
    rate: Option<f64>,
}

/// Only the extension may talk to the bridge. Web pages cannot send the custom
/// header without a CORS preflight, which is never approved; the Host check
/// stops DNS rebinding.
fn trusted(headers: &HeaderMap, port: u16) -> bool {
    let header = |name: &str| {
        headers
            .get(name)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
    };
    let origin = header("origin");
    let host = header("host");
    header("x-couchline") == "1"
        && (host == format!("127.0.0.1:{port}") || host == format!("localhost:{port}"))
        && (origin.is_empty()
            || origin.starts_with("chrome-extension://")
            || origin.starts_with("moz-extension://"))
}

async fn report(
    State(shared): State<Arc<Mutex<Shared>>>,
    headers: HeaderMap,
    Json(report): Json<Report>,
) -> Result<Json<Value>, StatusCode> {
    if !trusted(&headers, BRIDGE_PORT) {
        return Err(StatusCode::FORBIDDEN);
    }
    let state = match report.state.as_deref() {
        Some("playing") => PlayState::Playing,
        Some("paused") => PlayState::Paused,
        Some("ad") => PlayState::Ad,
        Some("idle") => PlayState::Idle,
        _ => return Err(StatusCode::BAD_REQUEST),
    };
    if !report.t.is_finite() || !report.length.is_finite() {
        return Err(StatusCode::BAD_REQUEST);
    }
    let mut shared = shared.lock().expect("bridge lock");
    shared.status = Some((
        Status {
            state,
            t: report.t,
            length: report.length,
            rate: report.rate.and_then(valid_rate),
        },
        Instant::now(),
    ));
    let commands = std::mem::take(&mut shared.commands);
    Ok(Json(json!({ "commands": commands })))
}

impl BrowserBridge {
    pub async fn start() -> Result<Self, PlayerError> {
        let listener = TcpListener::bind(("127.0.0.1", BRIDGE_PORT))
            .await
            .map_err(|_| PlayerError::BridgeBusy)?;
        let shared = Arc::new(Mutex::new(Shared::default()));
        let app = Router::new()
            .route("/state", post(report))
            .with_state(shared.clone());
        let task = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        Ok(Self { shared, task })
    }

    pub fn status(&self) -> Result<Status, PlayerError> {
        match self.shared.lock().expect("bridge lock").status {
            Some((status, seen)) if seen.elapsed() < STALE => Ok(status),
            _ => Err(PlayerError::NoTab),
        }
    }

    fn queue(&self, command: Value) {
        self.shared
            .lock()
            .expect("bridge lock")
            .commands
            .push(command);
    }

    pub fn pause(&self) {
        self.queue(json!({ "cmd": "pause" }));
    }

    pub fn play(&self) {
        self.queue(json!({ "cmd": "play" }));
    }

    pub fn seek(&self, t: f64) {
        self.queue(json!({ "cmd": "seek", "t": t.max(0.0) }));
    }

    pub fn set_rate(&self, rate: f64) {
        self.queue(json!({ "cmd": "rate", "rate": rate }));
    }
}

impl Drop for BrowserBridge {
    fn drop(&mut self) {
        self.task.abort();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn headers(pairs: &[(&'static str, &'static str)]) -> HeaderMap {
        let mut map = HeaderMap::new();
        for (k, v) in pairs {
            map.insert(*k, v.parse().unwrap());
        }
        map
    }

    #[test]
    fn only_the_extension_is_trusted() {
        let ok = [
            ("x-couchline", "1"),
            ("host", "127.0.0.1:47480"),
            ("origin", "moz-extension://abc"),
        ];
        assert!(trusted(&headers(&ok), 47480));
        assert!(!trusted(&headers(&ok[1..]), 47480));
        assert!(!trusted(
            &headers(&[ok[0], ("host", "evil.example:47480")]),
            47480
        ));
        assert!(!trusted(
            &headers(&[ok[0], ok[1], ("origin", "https://evil.example")]),
            47480
        ));
    }
}
