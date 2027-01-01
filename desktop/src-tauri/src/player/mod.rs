//! The local player being synced: VLC, or a YouTube tab through the extension.

pub mod browser;
pub mod vlc;

use thiserror::Error;

use crate::sync::{Command, Status};

#[derive(Debug, Error)]
pub enum PlayerError {
    #[error("VLC is not installed. Install it from videolan.org, then try again.")]
    VlcMissing,
    #[error("VLC could not start.")]
    VlcFailed,
    #[error("Waiting for the player…")]
    NotReady,
    #[error("Waiting for the YouTube tab. Is the Couchline extension installed?")]
    NoTab,
    #[error("Another Couchline window is already syncing a browser tab.")]
    BridgeBusy,
}

pub enum Player {
    Vlc(Box<vlc::Vlc>),
    Browser(browser::BrowserBridge),
}

impl Player {
    pub async fn status(&self) -> Result<Status, PlayerError> {
        match self {
            Player::Vlc(vlc) => vlc.status().await,
            Player::Browser(bridge) => bridge.status(),
        }
    }

    pub async fn run(&self, command: Command, length: f64) -> Result<(), PlayerError> {
        match (self, command) {
            (Player::Vlc(vlc), Command::Pause) => vlc.pause().await,
            (Player::Vlc(vlc), Command::Play) => vlc.play().await,
            (Player::Vlc(vlc), Command::Seek(t)) => vlc.seek(t, length).await,
            (Player::Vlc(vlc), Command::Rate(rate)) => vlc.set_rate(rate).await,
            (Player::Browser(b), command) => {
                match command {
                    Command::Pause => b.pause(),
                    Command::Play => b.play(),
                    Command::Seek(t) => b.seek(t),
                    Command::Rate(rate) => b.set_rate(rate),
                }
                Ok(())
            }
        }
    }

    /// True once the user closed VLC; browser tabs come and go.
    pub fn closed(&mut self) -> bool {
        match self {
            Player::Vlc(vlc) => vlc.exited(),
            Player::Browser(_) => false,
        }
    }
}

/// Longest link the room will pass around.
const MAX_SHARED_URL: usize = 2048;

/// The normalised link if `media` can be shared with the room: an http(s)
/// URL (YouTube or a movie on a web server). Local files and other schemes
/// stay private, and links received from others go through this check too.
pub fn shareable(media: &str) -> Option<String> {
    let media = media.trim();
    if media.len() > MAX_SHARED_URL {
        return None;
    }
    let url = url::Url::parse(media).ok()?;
    (matches!(url.scheme(), "http" | "https") && url.host_str().is_some_and(|h| !h.is_empty()))
        .then(|| url.to_string())
}

/// YouTube links play in the browser; everything else opens in VLC.
pub fn is_youtube(media: &str) -> bool {
    url::Url::parse(media.trim()).is_ok_and(|url| {
        matches!(url.scheme(), "http" | "https")
            && matches!(
                url.host_str().map(str::to_ascii_lowercase).as_deref(),
                Some(
                    "youtube.com"
                        | "www.youtube.com"
                        | "m.youtube.com"
                        | "music.youtube.com"
                        | "youtu.be"
                )
            )
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_web_links_are_shared() {
        use super::shareable;
        assert_eq!(
            shareable(" https://www.youtube.com/watch?v=sQvju4WR7BI ").as_deref(),
            Some("https://www.youtube.com/watch?v=sQvju4WR7BI")
        );
        assert!(shareable("http://media.example/film.mkv").is_some());
        for private in [
            "/Users/sam/Movies/film.mkv",
            "C:\\Movies\\film.mkv",
            "file:///Users/sam/film.mkv",
            "smb://nas/film.mkv",
            "javascript:alert(1)",
            "https://",
        ] {
            assert_eq!(shareable(private), None, "{private}");
        }
        assert_eq!(
            shareable(&format!("https://a.example/{}", "x".repeat(3000))),
            None
        );
    }

    #[test]
    fn detects_youtube() {
        assert!(super::is_youtube("https://www.youtube.com/watch?v=abc"));
        assert!(super::is_youtube(" https://youtu.be/abc "));
        assert!(!super::is_youtube("https://notyoutube.com/x"));
        assert!(!super::is_youtube("/Users/me/movie.mkv"));
    }
}
