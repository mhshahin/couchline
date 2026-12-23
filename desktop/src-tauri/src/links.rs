//! Parses `couchline://` server links and room invites.
//!
//! - `couchline://server?host=watch.example.com[&fp=<sha256 hex>][&name=…]`
//! - `couchline://join?host=…[&fp=…]&room=<id>`
//!
//! `fp` is present for servers without a domain; the app then pins that
//! certificate instead of trusting a certificate authority.

use serde::{Deserialize, Serialize};
use thiserror::Error;
use url::Url;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum LinkError {
    #[error("This is not a Couchline link.")]
    NotCouchline,
    #[error("The link is missing the server address.")]
    MissingHost,
    #[error("The server address in the link is not valid.")]
    BadHost,
    #[error("The certificate fingerprint in the link is damaged.")]
    BadFingerprint,
    #[error("The room in this invite is not valid.")]
    BadRoom,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerAddress {
    /// `host` or `host:port`, as clients dial it.
    pub host: String,
    /// Lower-case hex SHA-256 of the pinned certificate, if any.
    pub fingerprint: Option<String>,
}

impl ServerAddress {
    pub fn base_url(&self) -> String {
        format!("https://{}", self.host)
    }

    /// Stable key for the saved-servers list.
    pub fn key(&self) -> String {
        self.host.to_ascii_lowercase()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Link {
    Server {
        address: ServerAddress,
        name: Option<String>,
    },
    Join {
        address: ServerAddress,
        room: String,
    },
}

/// Accepts a full link, or a bare `host[:port]` typed by the user.
pub fn parse(input: &str) -> Result<Link, LinkError> {
    let input = input.trim();
    if !input.contains("://") {
        return Ok(Link::Server {
            address: address(input, None)?,
            name: None,
        });
    }
    let url = Url::parse(input).map_err(|_| LinkError::NotCouchline)?;
    if url.scheme() != "couchline" {
        return Err(LinkError::NotCouchline);
    }
    let query = |key: &str| {
        url.query_pairs()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.into_owned())
            .filter(|v| !v.is_empty())
    };
    let host = query("host").ok_or(LinkError::MissingHost)?;
    let address = address(&host, query("fp").as_deref())?;
    match url.host_str() {
        Some("server") => {
            let name = query("name").map(|n| n.chars().take(64).collect());
            Ok(Link::Server { address, name })
        }
        Some("join") => {
            let room = query("room").ok_or(LinkError::BadRoom)?;
            if !valid_room(&room) {
                return Err(LinkError::BadRoom);
            }
            Ok(Link::Join { address, room })
        }
        _ => Err(LinkError::NotCouchline),
    }
}

fn address(host: &str, fingerprint: Option<&str>) -> Result<ServerAddress, LinkError> {
    let host = host.trim().trim_end_matches('/');
    if host.is_empty() {
        return Err(LinkError::MissingHost);
    }
    // Let the URL parser validate the host and port; reject anything with a path.
    let url = Url::parse(&format!("https://{host}/")).map_err(|_| LinkError::BadHost)?;
    if url.host_str().is_none() || url.path() != "/" || !url.username().is_empty() {
        return Err(LinkError::BadHost);
    }
    let fingerprint = match fingerprint {
        None => None,
        Some(fp) => {
            let fp = fp.to_ascii_lowercase();
            if fp.len() != 64 || !fp.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err(LinkError::BadFingerprint);
            }
            Some(fp)
        }
    };
    let host = match url.port() {
        Some(port) => format!("{}:{port}", url.host_str().unwrap_or_default()),
        None => url.host_str().unwrap_or_default().to_owned(),
    };
    Ok(ServerAddress { host, fingerprint })
}

/// `host` without the port and IPv6 brackets, for TLS server names.
pub fn host_only(host_port: &str) -> &str {
    let host = match host_port.rsplit_once(':') {
        Some((host, port))
            if !port.contains(']') && (host.ends_with(']') || !host.contains(':')) =>
        {
            host
        }
        _ => host_port,
    };
    host.trim_start_matches('[').trim_end_matches(']')
}

/// Room IDs are 16 random bytes in unpadded base64url (22 characters).
pub fn valid_room(room: &str) -> bool {
    room.len() == 22
        && room
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

pub fn server_link(address: &ServerAddress, name: Option<&str>) -> String {
    let mut url = Url::parse("couchline://server").expect("static URL");
    {
        let mut q = url.query_pairs_mut();
        q.append_pair("host", &address.host);
        if let Some(fp) = &address.fingerprint {
            q.append_pair("fp", fp);
        }
        if let Some(name) = name {
            q.append_pair("name", name);
        }
    }
    url.into()
}

pub fn invite_link(address: &ServerAddress, room: &str) -> String {
    let mut url = Url::parse("couchline://join").expect("static URL");
    {
        let mut q = url.query_pairs_mut();
        q.append_pair("host", &address.host);
        if let Some(fp) = &address.fingerprint {
            q.append_pair("fp", fp);
        }
        q.append_pair("room", room);
    }
    url.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    const FP: &str = "1e7aba6cf2bdb196e189b5aafe679bb9d309a4a2ce48ae61db217327d588d422";

    #[test]
    fn parses_server_link_from_the_server() {
        let link = parse(&format!(
            "couchline://server?fp={FP}&host=203.0.113.5%3A47443&name=Movie+club"
        ));
        assert_eq!(
            link,
            Ok(Link::Server {
                address: ServerAddress {
                    host: "203.0.113.5:47443".into(),
                    fingerprint: Some(FP.into())
                },
                name: Some("Movie club".into()),
            })
        );
    }

    #[test]
    fn parses_invite_and_round_trips() {
        let address = ServerAddress {
            host: "watch.example.com".into(),
            fingerprint: None,
        };
        let invite = invite_link(&address, "feiSyAnmt1Tm_VhtxTGzew");
        assert_eq!(
            parse(&invite),
            Ok(Link::Join {
                address,
                room: "feiSyAnmt1Tm_VhtxTGzew".into()
            })
        );
    }

    #[test]
    fn accepts_a_typed_host() {
        let Ok(Link::Server { address, .. }) = parse("  Watch.Example.com:8443/ ") else {
            panic!()
        };
        assert_eq!(address.host, "watch.example.com:8443");
        assert_eq!(address.base_url(), "https://watch.example.com:8443");
    }

    #[test]
    fn strips_ports_for_tls_names() {
        assert_eq!(host_only("watch.example.com"), "watch.example.com");
        assert_eq!(host_only("203.0.113.5:47443"), "203.0.113.5");
        assert_eq!(host_only("[2001:db8::1]:47443"), "2001:db8::1");
        assert_eq!(host_only("[2001:db8::1]"), "2001:db8::1");
    }

    #[test]
    fn rejects_bad_links() {
        assert_eq!(parse("https://example.com"), Err(LinkError::NotCouchline));
        assert_eq!(parse("couchline://server"), Err(LinkError::MissingHost));
        assert_eq!(
            parse("couchline://server?host=a.com&fp=xyz"),
            Err(LinkError::BadFingerprint)
        );
        assert_eq!(
            parse("couchline://join?host=a.com&room=short"),
            Err(LinkError::BadRoom)
        );
        assert_eq!(
            parse("couchline://other?host=a.com"),
            Err(LinkError::NotCouchline)
        );
        assert_eq!(parse("a.com/path"), Err(LinkError::BadHost));
        assert_eq!(parse("user@a.com"), Err(LinkError::BadHost));
    }
}
