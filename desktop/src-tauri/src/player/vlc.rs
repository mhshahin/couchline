//! Runs VLC with its local HTTP interface and controls it.

use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

use rand::Rng;
use serde::Deserialize;
use tokio::process::{Child, Command};

use super::PlayerError;
use crate::sync::{PlayState, Status, valid_rate};

pub struct Vlc {
    child: Child,
    port: u16,
    password: String,
    http: reqwest::Client,
}

#[derive(Deserialize)]
struct VlcStatus {
    state: Option<String>,
    #[serde(default)]
    length: f64,
    #[serde(default)]
    position: f64,
    #[serde(default)]
    time: f64,
    rate: Option<f64>,
}

/// Where VLC usually lives; `COUCHLINE_VLC` overrides.
pub fn find_vlc() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("COUCHLINE_VLC") {
        return Some(PathBuf::from(path));
    }
    let candidates: &[&str] = if cfg!(target_os = "macos") {
        &["/Applications/VLC.app/Contents/MacOS/VLC"]
    } else if cfg!(windows) {
        &[
            r"C:\Program Files\VideoLAN\VLC\vlc.exe",
            r"C:\Program Files (x86)\VideoLAN\VLC\vlc.exe",
        ]
    } else {
        &[
            "/usr/bin/vlc",
            "/usr/local/bin/vlc",
            "/snap/bin/vlc",
            "/var/lib/flatpak/exports/bin/org.videolan.VLC",
        ]
    };
    candidates.iter().map(PathBuf::from).find(|p| p.is_file())
}

impl Vlc {
    pub async fn open(executable: PathBuf, media: &str) -> Result<Self, PlayerError> {
        let port = {
            let socket =
                std::net::TcpListener::bind("127.0.0.1:0").map_err(|_| PlayerError::VlcFailed)?;
            socket
                .local_addr()
                .map_err(|_| PlayerError::VlcFailed)?
                .port()
        };
        let password: String = rand::rng()
            .sample_iter(rand::distr::Alphanumeric)
            .take(24)
            .map(char::from)
            .collect();
        let mut command = Command::new(executable);
        if cfg!(target_os = "linux") {
            command.arg("--no-one-instance");
        }
        command
            .args([
                "--start-paused",
                "--extraintf",
                "http",
                "--http-host",
                "127.0.0.1",
                "--http-port",
            ])
            .arg(port.to_string())
            .arg("--http-password")
            .arg(&password)
            .arg("--")
            .arg(media)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        let child = command.spawn().map_err(|_| PlayerError::VlcFailed)?;
        let http = reqwest::Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(2))
            .build()
            .map_err(|_| PlayerError::VlcFailed)?;
        Ok(Self {
            child,
            port,
            password,
            http,
        })
    }

    pub fn exited(&mut self) -> bool {
        !matches!(self.child.try_wait(), Ok(None))
    }

    async fn request(&self, query: &[(&str, &str)]) -> Result<VlcStatus, PlayerError> {
        let reply = self
            .http
            .get(format!(
                "http://127.0.0.1:{}/requests/status.json",
                self.port
            ))
            .basic_auth("", Some(&self.password))
            .query(query)
            .send()
            .await
            .map_err(|_| PlayerError::NotReady)?;
        reply.json().await.map_err(|_| PlayerError::NotReady)
    }

    pub async fn status(&self) -> Result<Status, PlayerError> {
        let s = self.request(&[]).await?;
        let state = match s.state.as_deref() {
            Some("playing") => PlayState::Playing,
            Some("paused") => PlayState::Paused,
            _ => PlayState::Idle,
        };
        // position * length has sub-second precision; `time` is whole seconds.
        let t = if s.length > 0.0 {
            s.position * s.length
        } else {
            s.time
        };
        Ok(Status {
            state,
            t,
            length: s.length,
            rate: s.rate.and_then(valid_rate),
        })
    }

    pub async fn pause(&self) -> Result<(), PlayerError> {
        self.request(&[("command", "pl_forcepause")])
            .await
            .map(drop)
    }

    pub async fn play(&self) -> Result<(), PlayerError> {
        self.request(&[("command", "pl_forceresume")])
            .await
            .map(drop)
    }

    pub async fn set_rate(&self, rate: f64) -> Result<(), PlayerError> {
        self.request(&[("command", "rate"), ("val", &rate.to_string())])
            .await
            .map(drop)
    }

    pub async fn seek(&self, t: f64, length: f64) -> Result<(), PlayerError> {
        let value = if length > 0.0 {
            format!("{:.6}%", (t / length).clamp(0.0, 1.0) * 100.0)
        } else {
            format!("{}", t.max(0.0) as u64)
        };
        self.request(&[("command", "seek"), ("val", &value)])
            .await
            .map(drop)
    }
}
