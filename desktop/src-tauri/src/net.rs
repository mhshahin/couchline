//! HTTPS to Couchline servers, with certificate pinning for servers without a
//! domain, plus a local tunnel that gives LiveKit the same pinned connection.

use std::sync::Arc;
use std::time::Duration;

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{CryptoProvider, verify_tls12_signature, verify_tls13_signature};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{ClientConfig, DigitallySignedStruct, RootCertStore, SignatureScheme};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;
use tokio::net::{TcpListener, TcpStream};
use tokio_rustls::TlsConnector;

use crate::links::ServerAddress;

#[derive(Debug, Error)]
pub enum NetError {
    #[error("Could not reach the server. Check the address and your connection.")]
    Unreachable,
    #[error("{message}")]
    Server {
        status: reqwest::StatusCode,
        message: String,
    },
    #[error("This room is no longer available. Ask for a new invite or start a new room.")]
    RoomMissing,
    #[error("The server's certificate does not match the link. Ask the owner for a new link.")]
    WrongCertificate,
    #[error("This is not a Couchline server, or it runs an incompatible version.")]
    NotCouchline,
}

/// Accepts exactly one certificate: the one whose SHA-256 matches the link.
#[derive(Debug)]
struct PinnedCertificate {
    fingerprint: [u8; 32],
    provider: Arc<CryptoProvider>,
}

impl ServerCertVerifier for PinnedCertificate {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        let digest: [u8; 32] = Sha256::digest(end_entity.as_ref()).into();
        if digest == self.fingerprint {
            Ok(ServerCertVerified::assertion())
        } else {
            Err(rustls::Error::General(
                "certificate fingerprint mismatch".into(),
            ))
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls12_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls13_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}

// ring rather than aws-lc-rs: no C/CMake toolchain in the three OS builds and
// a smaller binary. rustls deprecates it only for lacking post-quantum key
// exchange, which room traffic (short-lived tokens, no stored secrets) can forgo.
#[allow(deprecated)]
fn provider() -> Arc<CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

pub fn tls_config(address: &ServerAddress) -> Result<ClientConfig, NetError> {
    let builder = ClientConfig::builder_with_provider(provider())
        .with_safe_default_protocol_versions()
        .map_err(|_| NetError::Unreachable)?;
    let config = match &address.fingerprint {
        Some(fp) => {
            let mut fingerprint = [0u8; 32];
            hex::decode_to_slice(fp, &mut fingerprint).map_err(|_| NetError::WrongCertificate)?;
            builder
                .dangerous()
                .with_custom_certificate_verifier(Arc::new(PinnedCertificate {
                    fingerprint,
                    provider: provider(),
                }))
                .with_no_client_auth()
        }
        None => {
            let roots = RootCertStore {
                roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
            };
            builder.with_root_certificates(roots).with_no_client_auth()
        }
    };
    Ok(config)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServerInfo {
    pub service: String,
    pub protocol: u32,
    #[serde(default)]
    pub name: String,
    pub max_room_size: u32,
}

#[derive(Debug, Deserialize)]
struct CreatedRoom {
    room: String,
}

#[derive(Debug, Deserialize)]
struct Joined {
    token: String,
}

#[derive(Debug, Deserialize)]
struct ErrorReply {
    error: String,
}

pub struct Api {
    client: reqwest::Client,
    base: String,
}

impl Api {
    pub fn new(address: &ServerAddress) -> Result<Self, NetError> {
        let client = reqwest::Client::builder()
            .use_preconfigured_tls(tls_config(address)?)
            .connect_timeout(Duration::from_secs(8))
            .timeout(Duration::from_secs(15))
            .user_agent(concat!("Couchline/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|_| NetError::Unreachable)?;
        Ok(Self {
            client,
            base: address.base_url(),
        })
    }

    async fn send<T: for<'de> Deserialize<'de>>(
        &self,
        request: reqwest::RequestBuilder,
    ) -> Result<T, NetError> {
        let reply = request.send().await.map_err(classify)?;
        let status = reply.status();
        if status.is_success() {
            return reply.json().await.map_err(|_| NetError::NotCouchline);
        }
        match reply.json::<ErrorReply>().await {
            Ok(body) => Err(NetError::Server {
                status,
                message: body.error,
            }),
            Err(_) if status == reqwest::StatusCode::NOT_FOUND => Err(NetError::NotCouchline),
            Err(_) => Err(NetError::Server {
                status,
                message: format!("The server answered with an error ({status})."),
            }),
        }
    }

    pub async fn info(&self) -> Result<ServerInfo, NetError> {
        let info: ServerInfo = self
            .send(self.client.get(format!("{}/api/info", self.base)))
            .await?;
        if info.service != "couchline" || info.protocol != 2 {
            return Err(NetError::NotCouchline);
        }
        Ok(info)
    }

    pub async fn create_room(&self) -> Result<String, NetError> {
        let created: CreatedRoom = self
            .send(self.client.post(format!("{}/api/rooms", self.base)))
            .await?;
        Ok(created.room)
    }

    pub async fn join(&self, room: &str, name: &str) -> Result<String, NetError> {
        let body = serde_json::json!({ "room": room, "name": name });
        let joined: Joined = self
            .send(
                self.client
                    .post(format!("{}/api/join", self.base))
                    .json(&body),
            )
            .await
            .map_err(|error| match error {
                NetError::Server {
                    status: reqwest::StatusCode::NOT_FOUND,
                    ..
                } => NetError::RoomMissing,
                other => other,
            })?;
        Ok(joined.token)
    }
}

fn classify(error: reqwest::Error) -> NetError {
    let mut source: Option<&dyn std::error::Error> = Some(&error);
    while let Some(err) = source {
        if err.to_string().contains("fingerprint mismatch") {
            return NetError::WrongCertificate;
        }
        source = err.source();
    }
    NetError::Unreachable
}

/// LiveKit's signalling client only trusts certificate authorities. For a pinned
/// server, it connects to `ws://127.0.0.1:<port>` and this tunnel carries the
/// bytes over TLS with the pinned certificate. Returns the local URL; the tunnel
/// lives until the returned handle is aborted.
pub async fn pinned_tunnel(
    address: &ServerAddress,
) -> Result<(String, tokio::task::JoinHandle<()>), NetError> {
    let connector = TlsConnector::from(Arc::new(tls_config(address)?));
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .map_err(|_| NetError::Unreachable)?;
    let local = listener.local_addr().map_err(|_| NetError::Unreachable)?;
    let remote = address.host.clone();
    let remote = if remote.contains(':') && !remote.ends_with(']') {
        remote
    } else {
        format!("{remote}:443")
    };
    let server_name = ServerName::try_from(crate::links::host_only(&address.host).to_owned())
        .map_err(|_| NetError::Unreachable)?;
    let task = tokio::spawn(async move {
        while let Ok((mut inbound, _)) = listener.accept().await {
            let (connector, remote, server_name) =
                (connector.clone(), remote.clone(), server_name.clone());
            tokio::spawn(async move {
                let Ok(tcp) = TcpStream::connect(&remote).await else {
                    return;
                };
                let _ = tcp.set_nodelay(true);
                let Ok(mut tls) = connector.connect(server_name, tcp).await else {
                    return;
                };
                let _ = tokio::io::copy_bidirectional(&mut inbound, &mut tls).await;
            });
        }
    });
    Ok((format!("ws://{local}"), task))
}
