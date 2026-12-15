//! Requests over HTTPS, to the game's service and nowhere else.
//!
//! Certificates are checked against Mozilla's list. Redirects are not followed and no proxy is
//! used, so the session cannot end up at another address. The app says who it is: it does not
//! pass itself off as the game.

use crate::service::{Fault, Reply, Route, Transport};
use crate::session::{Secret, Session};
use serde_json::Value;
use std::sync::Arc;
use std::time::Duration;
use ureq::http::HeaderValue;
use ureq::tls::{RootCerts, TlsConfig};

/// The one address there is.
const BASE: &str = "https://live.radiance.thatgamecompany.com";
const USER_AGENT: &str = concat!("SkyToybox/", env!("CARGO_PKG_VERSION"), " (unofficial)");
const CONNECT: Duration = Duration::from_secs(10);
const WHOLE: Duration = Duration::from_secs(30);

/// `ring` is marked as old because it has no key exchange that withstands quantum computers. The
/// other choice needs a C toolchain and is several times as large.
#[allow(deprecated)]
fn provider() -> rustls::crypto::CryptoProvider {
    rustls::crypto::ring::default_provider()
}

pub struct Https {
    agent: ureq::Agent,
    base: String,
}

impl Https {
    pub fn live() -> Self {
        Self::build(BASE, RootCerts::WebPki, true, WHOLE)
    }

    fn build(base: &str, roots: RootCerts, https_only: bool, whole: Duration) -> Self {
        let tls = TlsConfig::builder().root_certs(roots).unversioned_rustls_crypto_provider(Arc::new(provider())).build();
        let agent = ureq::Agent::config_builder()
            .tls_config(tls)
            .https_only(https_only)
            .http_status_as_error(false)
            .max_redirects(0)
            .max_redirects_will_error(false)
            .proxy(None)
            .user_agent(USER_AGENT)
            .accept("application/json")
            .timeout_connect(Some(CONNECT.min(whole)))
            .timeout_global(Some(whole))
            .build()
            .new_agent();
        Self { agent, base: base.to_owned() }
    }
}

impl Transport for Https {
    fn post(&self, route: Route, s: &Session, body: &Value) -> Result<Reply, Fault> {
        let (user, token) = (header(&s.user)?, header(&s.token)?);
        let mut reply = self
            .agent
            .post(format!("{}{}", self.base, route.path()))
            .header("content-type", "application/json")
            // Versions of the game differ in which pair they send.
            .header("user-id", user.clone())
            .header("session", token.clone())
            .header("x-user-id", user)
            .header("x-session-token", token)
            .send(body.to_string())
            .map_err(fault)?;
        let status = reply.status().as_u16();
        let body = reply.body_mut().with_config().limit(spaces::layout::MAX_BYTES as u64).lossy_utf8(true).read_to_string().map_err(fault)?;
        Ok(Reply { status, body })
    }
}

/// A header that shows itself as "Sensitive" wherever a library prints it.
fn header(s: &Secret) -> Result<HeaderValue, Fault> {
    let mut h = HeaderValue::from_str(s.expose()).map_err(|_| Fault::Session)?;
    h.set_sensitive(true);
    Ok(h)
}

/// `ureq` puts addresses and certificates in its errors, not headers; still only the kind is kept.
fn fault(e: ureq::Error) -> Fault {
    use std::io::ErrorKind;
    match e {
        ureq::Error::Timeout(_) => Fault::Slow,
        ureq::Error::BodyExceedsLimit(_) => Fault::Odd("it is far too long".into()),
        ureq::Error::Rustls(_) | ureq::Error::Tls(_) | ureq::Error::RequireHttpsOnly(_) | ureq::Error::TlsRequired => Fault::Unsafe,
        ureq::Error::Io(e) => match e.kind() {
            ErrorKind::TimedOut | ErrorKind::WouldBlock => Fault::Slow,
            // Where `rustls` reports a certificate it does not trust.
            ErrorKind::InvalidData => Fault::Unsafe,
            _ => Fault::Offline,
        },
        ureq::Error::HostNotFound | ureq::Error::ConnectionFailed => Fault::Offline,
        _ => Fault::Odd("it is not a proper reply".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::service::Service;
    use crate::session::{TOKEN, USER, sample};
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::mpsc::{Receiver, channel};

    /// Reads one request from a connection: its head and its body.
    fn request(c: &mut impl Read) -> String {
        let (mut got, mut buf) = (Vec::new(), [0u8; 4096]);
        loop {
            let n = c.read(&mut buf).unwrap_or(0);
            got.extend_from_slice(&buf[..n]);
            let text = String::from_utf8_lossy(&got).into_owned();
            let whole = text.split_once("\r\n\r\n").is_some_and(|(head, body)| {
                let len = head.lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").and_then(|v| v.trim().parse::<usize>().ok()));
                body.len() >= len.unwrap_or(0)
            });
            if n == 0 || whole {
                return text;
            }
        }
    }

    fn answer(status: &str, extra: &str, body: &str) -> Vec<u8> {
        format!("HTTP/1.1 {status}\r\nContent-Type: text/plain\r\n{extra}Content-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).into_bytes()
    }

    /// A stand-in on this computer that answers each connection in turn.
    fn server(answers: Vec<Vec<u8>>) -> (String, Receiver<String>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", l.local_addr().unwrap());
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            for a in answers {
                let Ok((mut c, _)) = l.accept() else { return };
                let _ = tx.send(request(&mut c));
                let _ = c.write_all(&a);
            }
        });
        (base, rx)
    }

    fn plain(base: &str, whole: Duration) -> Service {
        Service::with(Arc::new(Https::build(base, RootCerts::WebPki, false, whole)), Duration::ZERO)
    }

    #[test]
    fn the_request_is_what_the_service_expects() {
        let body = r#"{"level_id":"Some_Level","stage_id":"spot","status":"OK","props":[]}"#;
        let (base, rx) = server(vec![answer("200 OK", "", body)]);
        let l = plain(&base, WHOLE).load_space(&sample(), "Some_Level", "spot").unwrap().unwrap();
        assert!(l.props.is_empty());
        let asked = rx.recv().unwrap();
        let head = asked.to_ascii_lowercase();
        assert!(asked.starts_with("POST /service/stage/api/v1/get HTTP/1.1\r\n"), "{asked}");
        assert!(head.contains(&format!("user-id: {USER}")) && head.contains(&format!("session: {TOKEN}")));
        assert!(head.contains("user-agent: skytoybox/") && head.contains("content-type: application/json"));
        let v: Value = serde_json::from_str(asked.split_once("\r\n\r\n").unwrap().1).unwrap();
        assert_eq!((&v["stage_id"], &v["user_id"], &v["session"]), (&"spot".into(), &USER.into(), &TOKEN.into()));
    }

    #[test]
    fn headers_hide_the_session() {
        let s = sample();
        let shown = format!("{:?} {:?}", header(&s.user).unwrap(), header(&s.token).unwrap());
        assert!(!shown.contains("invented") && !shown.contains("4444"), "{shown}");
    }

    #[test]
    fn redirects_are_not_followed() {
        let (other, seen) = server(vec![answer("200 OK", "", "{}")]);
        let (base, _) = server(vec![answer("302 Found", &format!("Location: {other}/\r\n"), "")]);
        assert_eq!(plain(&base, WHOLE).load_space(&sample(), "L", "s").unwrap_err(), Fault::Server(302));
        assert!(seen.try_recv().is_err(), "the session went to another address");
    }

    #[test]
    fn long_slow_and_missing_servers_are_faults() {
        let (base, _rx) = server(vec![answer("200 OK", "", &" ".repeat(spaces::layout::MAX_BYTES + 10))]);
        assert!(matches!(plain(&base, WHOLE).load_space(&sample(), "L", "s").unwrap_err(), Fault::Odd(_)));

        // Takes the connection and says nothing.
        let quiet = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", quiet.local_addr().unwrap());
        assert_eq!(plain(&base, Duration::from_millis(300)).load_space(&sample(), "L", "s").unwrap_err(), Fault::Slow);

        let gone = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", gone.local_addr().unwrap());
        drop(gone);
        assert_eq!(plain(&base, WHOLE).load_space(&sample(), "L", "s").unwrap_err(), Fault::Offline);
    }

    #[test]
    fn the_real_thing_only_speaks_https() {
        let live = Https::live();
        assert!(live.base.starts_with("https://") && live.base.ends_with(".thatgamecompany.com"));
        let c = live.agent.config();
        assert!(c.https_only() && c.proxy().is_none() && c.max_redirects() == 0 && !c.tls_config().disable_verification());
        assert!(matches!(c.tls_config().root_certs(), RootCerts::WebPki));
        // The same settings refuse a plain address before anything is sent.
        let (base, seen) = server(vec![answer("200 OK", "", "{}")]);
        let strict = Service::with(Arc::new(Https::build(&base, RootCerts::WebPki, true, WHOLE)), Duration::ZERO);
        assert_eq!(strict.load_space(&sample(), "L", "s").unwrap_err(), Fault::Unsafe);
        assert!(seen.try_recv().is_err());
    }

    /// A stand-in with a certificate made up for the test.
    fn tls_server() -> (String, ureq::tls::Certificate<'static>, Receiver<String>) {
        let made = rcgen::generate_simple_self_signed(vec!["localhost".into()]).unwrap();
        let der = made.cert.der().clone();
        let key = rustls::pki_types::PrivateKeyDer::try_from(made.signing_key.serialize_der()).unwrap();
        let config = rustls::ServerConfig::builder_with_provider(Arc::new(provider()))
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(vec![der.clone()], key)
            .unwrap();
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("https://localhost:{}", l.local_addr().unwrap().port());
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            while let Ok((c, _)) = l.accept() {
                let Ok(conn) = rustls::ServerConnection::new(Arc::new(config.clone())) else { return };
                let mut s = rustls::StreamOwned::new(conn, c);
                let asked = request(&mut s);
                if !asked.is_empty() {
                    let _ = tx.send(asked);
                    let _ = s.write_all(&answer("200 OK", "", r#"{"status":"no result"}"#));
                    s.conn.send_close_notify();
                    let _ = s.flush();
                }
            }
        });
        (base, ureq::tls::Certificate::from_der(der.as_ref()).to_owned(), rx)
    }

    #[test]
    fn a_certificate_nobody_vouches_for_is_refused() {
        let (base, cert, seen) = tls_server();
        let ask = |roots| Service::with(Arc::new(Https::build(&base, roots, true, WHOLE)), Duration::ZERO).load_space(&sample(), "L", "s");
        assert_eq!(ask(RootCerts::WebPki).unwrap_err(), Fault::Unsafe);
        assert!(seen.try_recv().is_err(), "the session was sent to a server nobody vouches for");
        // With the certificate on the list the same server is fine, so it was the check.
        assert_eq!(ask(RootCerts::new_with_certs(&[cert])), Ok(None));
        assert!(seen.recv().unwrap().starts_with("POST "));
    }
}
