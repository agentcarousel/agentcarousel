//! HTTPS clients with post-quantum key exchange.
//!
//! Every outbound HTTP client in agc is built here, so the key-exchange policy applies in one
//! place (clippy's `disallowed-methods` rejects `reqwest::Client::builder()` and friends
//! elsewhere).
//!
//! - [`Policy::RequirePq`]: for requests that carry API keys or evaluation data (model
//!   providers, the judge, batch APIs, custom endpoints). Only hybrid post-quantum key exchange
//!   (X25519MLKEM768, SECP256R1MLKEM768) over TLS 1.3 is offered, so a recorded session can't be
//!   decrypted later with a quantum computer. A server without it fails with an error that names
//!   the host and the override.
//! - [`Policy::PreferPq`]: for public downloads (release checks, pricing tables). Post-quantum
//!   key exchange first, classical groups and TLS 1.2 allowed.
//!
//! `--allow-classical-tls`, or `AGC_ALLOW_CLASSICAL_TLS=1`, relaxes `RequirePq` to `PreferPq`.
//! Server certificates are still classical WebPKI certificates: this protects what is sent, not
//! who the server is.

use std::error::Error as StdError;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Once};

use rustls::crypto::{aws_lc_rs, CryptoProvider, SupportedKxGroup};

/// Environment variable equivalent of `--allow-classical-tls`.
pub const ALLOW_CLASSICAL_ENV: &str = "AGC_ALLOW_CLASSICAL_TLS";

static ALLOW_CLASSICAL: AtomicBool = AtomicBool::new(false);
static WARN_CLASSICAL: Once = Once::new();
static INSTALL_PROVIDER: Once = Once::new();

/// Key-exchange policy for a client.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Policy {
    /// Hybrid post-quantum key exchange only (TLS 1.3).
    RequirePq,
    /// Post-quantum key exchange first; classical groups allowed.
    PreferPq,
}

/// Record `--allow-classical-tls` for the rest of the process.
pub fn set_allow_classical(allow: bool) {
    ALLOW_CLASSICAL.store(allow, Ordering::Relaxed);
}

/// Whether `--allow-classical-tls` or `AGC_ALLOW_CLASSICAL_TLS` is in effect.
pub fn allow_classical() -> bool {
    ALLOW_CLASSICAL.load(Ordering::Relaxed)
        || std::env::var(ALLOW_CLASSICAL_ENV)
            .map(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes"))
            .unwrap_or(false)
}

fn effective(policy: Policy, allow_classical: bool) -> Policy {
    if policy == Policy::RequirePq && allow_classical {
        Policy::PreferPq
    } else {
        policy
    }
}

fn kx_groups(policy: Policy) -> Vec<&'static dyn SupportedKxGroup> {
    use aws_lc_rs::kx_group::{SECP256R1, SECP256R1MLKEM768, SECP384R1, X25519, X25519MLKEM768};
    match policy {
        Policy::RequirePq => vec![X25519MLKEM768, SECP256R1MLKEM768],
        Policy::PreferPq => vec![
            X25519MLKEM768,
            SECP256R1MLKEM768,
            X25519,
            SECP256R1,
            SECP384R1,
        ],
    }
}

/// Some code paths in reqwest and hyper-rustls look up the process-wide provider; make sure
/// there is one even in library and test use, where `agc`'s `main` never runs.
fn install_default_provider() {
    INSTALL_PROVIDER.call_once(|| {
        // Err means another provider was installed first; ours is applied per client anyway.
        let _ = aws_lc_rs::default_provider().install_default();
    });
}

fn config_for(policy: Policy) -> rustls::ClientConfig {
    install_default_provider();
    let provider = CryptoProvider {
        kx_groups: kx_groups(policy),
        ..aws_lc_rs::default_provider()
    };
    let versions: &[&rustls::SupportedProtocolVersion] = match policy {
        Policy::RequirePq => &[&rustls::version::TLS13],
        Policy::PreferPq => rustls::DEFAULT_VERSIONS,
    };
    let roots = rustls::RootCertStore {
        roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
    };
    rustls::ClientConfig::builder_with_provider(Arc::new(provider))
        .with_protocol_versions(versions)
        .expect("aws-lc-rs supports TLS 1.2 and 1.3")
        .with_root_certificates(roots)
        .with_no_client_auth()
}

/// rustls configuration for `policy`, after applying `--allow-classical-tls`.
pub fn tls_config(policy: Policy) -> rustls::ClientConfig {
    let allow = allow_classical();
    if policy == Policy::RequirePq && allow {
        WARN_CLASSICAL.call_once(|| {
            eprintln!(
                "warning: classical TLS allowed (--allow-classical-tls or {ALLOW_CLASSICAL_ENV}); \
                 API keys and evaluation data may be sent without post-quantum key exchange"
            );
        });
    }
    config_for(effective(policy, allow))
}

/// Async client builder with the TLS policy applied.
#[allow(clippy::disallowed_methods)]
pub fn client_builder(policy: Policy) -> reqwest::ClientBuilder {
    reqwest::Client::builder().use_preconfigured_tls(tls_config(policy))
}

/// Blocking client builder with the TLS policy applied.
#[allow(clippy::disallowed_methods)]
pub fn blocking_client_builder(policy: Policy) -> reqwest::blocking::ClientBuilder {
    reqwest::blocking::Client::builder().use_preconfigured_tls(tls_config(policy))
}

fn rustls_error_in<'a>(err: &'a (dyn StdError + 'static)) -> Option<&'a rustls::Error> {
    let mut current = Some(err);
    while let Some(e) = current {
        if let Some(found) = e.downcast_ref::<rustls::Error>() {
            return Some(found);
        }
        // io::Error::source() skips the wrapped error itself, so look inside it explicitly.
        if let Some(inner) = e
            .downcast_ref::<std::io::Error>()
            .and_then(|io| io.get_ref())
        {
            if let Some(found) = rustls_error_in(inner) {
                return Some(found);
            }
        }
        current = e.source();
    }
    None
}

/// Whether `err` is a server refusing the key exchange or TLS version a `RequirePq` client
/// offers.
pub fn is_pq_handshake_failure(err: &(dyn StdError + 'static)) -> bool {
    use rustls::AlertDescription::{HandshakeFailure, InsufficientSecurity, ProtocolVersion};
    matches!(
        rustls_error_in(err),
        Some(rustls::Error::AlertReceived(
            HandshakeFailure | ProtocolVersion | InsufficientSecurity
        )) | Some(rustls::Error::PeerIncompatible(_))
    )
}

/// Explanation for a failed request from a `RequirePq` client, if post-quantum key exchange is
/// why it failed. Names only the host, never the URL (query strings can carry API keys).
pub fn pq_failure_hint(err: &reqwest::Error) -> Option<String> {
    if !is_pq_handshake_failure(err) {
        return None;
    }
    let host = err
        .url()
        .and_then(|url| url.host_str())
        .unwrap_or("the server");
    Some(format!(
        "{host} did not accept post-quantum key exchange (X25519MLKEM768), which agc requires \
         for requests that carry API keys or evaluation data. Pass --allow-classical-tls or set \
         {ALLOW_CLASSICAL_ENV}=1 to connect anyway"
    ))
}

/// Request error text without the URL, plus [`pq_failure_hint`] when it applies.
pub fn request_error_message(err: reqwest::Error) -> String {
    match pq_failure_hint(&err) {
        Some(hint) => format!("{}: {hint}", err.without_url()),
        None => err.without_url().to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    fn names(policy: Policy) -> Vec<String> {
        config_for(policy)
            .crypto_provider()
            .kx_groups
            .iter()
            .map(|g| format!("{:?}", g.name()))
            .collect()
    }

    #[test]
    fn require_pq_offers_only_hybrid_groups() {
        assert_eq!(
            names(Policy::RequirePq),
            ["X25519MLKEM768", "secp256r1MLKEM768"]
        );
        assert_eq!(names(Policy::PreferPq)[0], "X25519MLKEM768");
        assert!(names(Policy::PreferPq).contains(&"X25519".to_string()));
    }

    #[test]
    fn override_relaxes_only_require_pq() {
        assert_eq!(effective(Policy::RequirePq, true), Policy::PreferPq);
        assert_eq!(effective(Policy::RequirePq, false), Policy::RequirePq);
        assert_eq!(effective(Policy::PreferPq, false), Policy::PreferPq);
    }

    /// A TLS 1.3 server on localhost that offers only classical X25519, with a self-signed
    /// certificate. Serves one connection.
    fn classical_only_server() -> u16 {
        let cert = include_bytes!("../../tests/fixtures/tls/localhost.crt.der").to_vec();
        let key = include_bytes!("../../tests/fixtures/tls/localhost.key.der").to_vec();
        let provider = CryptoProvider {
            kx_groups: vec![aws_lc_rs::kx_group::X25519],
            ..aws_lc_rs::default_provider()
        };
        let config = rustls::ServerConfig::builder_with_provider(Arc::new(provider))
            .with_protocol_versions(&[&rustls::version::TLS13])
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(
                vec![cert.into()],
                rustls::pki_types::PrivateKeyDer::Pkcs8(key.into()),
            )
            .unwrap();
        let config = Arc::new(config);
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            if let Ok((mut sock, _)) = listener.accept() {
                let mut conn = rustls::ServerConnection::new(config).unwrap();
                let mut tls = rustls::Stream::new(&mut conn, &mut sock);
                let mut buf = [0u8; 1];
                let _ = tls.read(&mut buf);
                let _ = tls.flush();
            }
        });
        port
    }

    #[allow(clippy::disallowed_methods)]
    fn get(policy: Policy, port: u16) -> reqwest::Error {
        reqwest::blocking::Client::builder()
            .use_preconfigured_tls(config_for(policy))
            .build()
            .unwrap()
            .get(format!("https://localhost:{port}/?key=secret"))
            .send()
            .unwrap_err()
    }

    #[test]
    fn require_pq_refuses_classical_server_and_names_host() {
        let err = get(Policy::RequirePq, classical_only_server());
        let message = request_error_message(err);
        assert!(message.contains("localhost did not accept"), "{message}");
        assert!(message.contains("--allow-classical-tls"), "{message}");
        assert!(message.contains(ALLOW_CLASSICAL_ENV), "{message}");
        assert!(!message.contains("secret"), "{message}");
    }

    #[test]
    fn prefer_pq_gets_past_key_exchange_with_classical_server() {
        // Key exchange succeeds; the untrusted self-signed certificate is then rejected.
        let err = get(Policy::PreferPq, classical_only_server());
        assert!(!is_pq_handshake_failure(&err), "{err:?}");
        assert!(
            matches!(
                rustls_error_in(&err),
                Some(rustls::Error::InvalidCertificate(_))
            ),
            "{err:?}"
        );
    }

    /// Live check against the real hosts. Run by hand:
    /// `cargo test --lib core::tls -- --ignored --nocapture`.
    #[test]
    #[ignore = "needs network"]
    fn live_hosts_follow_policy() {
        let strict = blocking_client_builder(Policy::RequirePq).build().unwrap();
        for url in [
            "https://api.openai.com/v1/models",
            "https://api.anthropic.com/v1/models",
            "https://generativelanguage.googleapis.com/v1beta/models",
            "https://openrouter.ai/api/v1/models",
            "https://agentcarousel.com/",
        ] {
            let status = strict.get(url).send().map(|r| r.status());
            println!("RequirePq {url}: {status:?}");
            assert!(status.is_ok(), "{url}: {status:?}");
        }
        let err = strict.get("https://api.github.com/").send().unwrap_err();
        println!("RequirePq api.github.com: {}", request_error_message(err));

        let public = blocking_client_builder(Policy::PreferPq)
            .user_agent("agentcarousel-cli")
            .build()
            .unwrap();
        for url in [
            "https://api.github.com/repos/agentcarousel/agentcarousel/releases/latest",
            "https://github.com/agentcarousel/agentcarousel/releases/latest/download/SHA256SUMS",
        ] {
            let response = public.get(url).send().unwrap();
            println!(
                "PreferPq {url}: {} (via {})",
                response.status(),
                response.url().host_str().unwrap_or("?")
            );
            assert!(response.status().is_success(), "{url}");
        }
    }
}
