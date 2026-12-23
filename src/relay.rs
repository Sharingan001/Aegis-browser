//! Encrypted DNS (level N1). Servo cannot look names up over HTTPS, but it can use
//! a proxy, so Aegis runs a small one inside its own process. The relay resolves
//! every name over encrypted DNS and connects. Pages stay encrypted end to end:
//! the relay sees host names, never what is sent. When the DNS server does not
//! answer, the connection fails; Windows is never asked instead.

use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use base64::prelude::{BASE64_STANDARD, Engine as _};
use http::{Method, Request, StatusCode};
use http_body_util::{BodyExt, Full, Limited};
use hyper::body::Bytes;
use hyper_rustls::{HttpsConnector, HttpsConnectorBuilder};
use hyper_util::client::legacy::{Client, connect::HttpConnector};
use hyper_util::rt::{TokioExecutor, TokioTimer};
use rustls::{ClientConfig, RootCertStore};
use tokio::io::{AsyncReadExt, AsyncWriteExt, copy_bidirectional};
use tokio::net::{TcpListener, TcpStream};
use tokio::time::timeout;
use url::{Host, Url};

/// Quad9, written as a number: looking up the DNS server's own name would need
/// the unencrypted DNS this replaces.
pub const DEFAULT_RESOLVER: &str = "https://9.9.9.9/dns-query";
const A: u16 = 1;
const AAAA: u16 = 28;

/// The certificate authorities Mozilla trusts. Windows' own check is not used,
/// because it asks for revocation lists by name over unencrypted DNS.
pub fn public_roots() -> RootCertStore {
    webpki_roots::TLS_SERVER_ROOTS.iter().cloned().collect()
}

struct Relay {
    resolver: Url,
    client: Client<HttpsConnector<HttpConnector>, Full<Bytes>>,
    /// What a client must present. Other programs could otherwise browse with it.
    authorization: String,
    on_failure: Box<dyn Fn() + Send + Sync>,
}

/// Starts the relay and returns its address, password included. `on_failure` is
/// called whenever the DNS server gives no usable answer.
pub fn start(
    resolver: &str,
    roots: RootCertStore,
    on_failure: impl Fn() + Send + Sync + 'static,
) -> io::Result<String> {
    let resolver = Url::parse(resolver)
        .ok()
        .filter(|u| {
            u.scheme() == "https" && matches!(u.host(), Some(Host::Ipv4(_) | Host::Ipv6(_)))
        })
        .ok_or(io::Error::other(
            "dns_resolver in settings.json must be an https address with a number, such as https://9.9.9.9/dns-query",
        ))?;
    let mut secret = [0; 32];
    aws_lc_rs::rand::fill(&mut secret).map_err(|_| io::Error::other("no random numbers"))?;
    let password: String = secret.iter().map(|b| format!("{b:02x}")).collect();

    let tls = ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .map_err(io::Error::other)?
    .with_root_certificates(roots)
    .with_no_client_auth();
    // Quad9 answers HTTP/2 only.
    let connector = HttpsConnectorBuilder::new()
        .with_tls_config(tls)
        .https_only()
        .enable_http2()
        .build();
    let relay = Arc::new(Relay {
        resolver,
        client: Client::builder(TokioExecutor::new())
            .timer(TokioTimer::new())
            .pool_timer(TokioTimer::new())
            // Notices a connection that died, for example while the PC slept.
            .http2_keep_alive_interval(Duration::from_secs(2))
            .http2_keep_alive_timeout(Duration::from_secs(2))
            .build(connector),
        authorization: BASE64_STANDARD.encode(format!("aegis:{password}")),
        on_failure: Box::new(on_failure),
    });

    let listener = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    listener.set_nonblocking(true)?;
    let port = listener.local_addr()?.port();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    std::thread::Builder::new()
        .name("aegis-relay".into())
        .spawn(move || {
            runtime.block_on(async {
                let listener = TcpListener::from_std(listener).expect("the socket is open");
                loop {
                    match listener.accept().await {
                        Ok((stream, _)) => {
                            tokio::spawn(serve(relay.clone(), stream));
                        }
                        Err(_) => tokio::time::sleep(Duration::from_millis(100)).await,
                    }
                }
            })
        })?;
    Ok(format!("http://aegis:{password}@127.0.0.1:{port}"))
}

async fn serve(relay: Arc<Relay>, mut client: TcpStream) {
    let answer = match timeout(Duration::from_secs(10), read_head(&mut client)).await {
        Ok(Ok(head)) => match relay.target(&head) {
            Ok((host, port)) => match relay.connect(&host, port).await {
                Ok(mut server) => {
                    let ok = b"HTTP/1.1 200 OK\r\n\r\n";
                    if client.write_all(ok).await.is_ok() {
                        // Either side may hang up at any time; that is not an error.
                        let _ = copy_bidirectional(&mut client, &mut server).await;
                    }
                    return;
                }
                Err(_) => "502 Bad Gateway",
            },
            Err(refusal) => refusal,
        },
        _ => return,
    };
    let answer = format!("HTTP/1.1 {answer}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    let _ = client.write_all(answer.as_bytes()).await;
}

async fn read_head(stream: &mut TcpStream) -> io::Result<String> {
    let mut head = Vec::new();
    let mut buffer = [0; 1024];
    while !head.ends_with(b"\r\n\r\n") {
        let read = stream.read(&mut buffer).await?;
        if read == 0 || head.len() + read > 8192 {
            return Err(io::ErrorKind::InvalidData.into());
        }
        head.extend_from_slice(&buffer[..read]);
    }
    String::from_utf8(head).map_err(io::Error::other)
}

impl Relay {
    /// Where a request wants to go, if it is a tunnel request with the password.
    fn target(&self, head: &str) -> Result<(String, u16), &'static str> {
        let mut lines = head.split("\r\n");
        let first = lines.next().unwrap_or_default();
        let allowed = lines
            .filter_map(|l| l.split_once(':'))
            .any(|(name, value)| {
                name.eq_ignore_ascii_case("proxy-authorization")
                    && value.trim().strip_prefix("Basic ").is_some_and(|given| {
                        aws_lc_rs::constant_time::verify_slices_are_equal(
                            given.as_bytes(),
                            self.authorization.as_bytes(),
                        )
                        .is_ok()
                    })
            });
        if !allowed {
            return Err("407 Proxy Authentication Required");
        }
        first
            .strip_prefix("CONNECT ")
            .and_then(|rest| rest.strip_suffix(" HTTP/1.1"))
            .and_then(|target| target.rsplit_once(':'))
            .and_then(|(host, port)| Some((host.to_owned(), port.parse().ok()?)))
            .ok_or("400 Bad Request")
    }

    async fn connect(&self, host: &str, port: u16) -> io::Result<TcpStream> {
        let addresses: Vec<SocketAddr> = self
            .resolve(host)
            .await?
            .into_iter()
            .map(|ip| (ip, port).into())
            .collect();
        timeout(Duration::from_secs(15), TcpStream::connect(&addresses[..])).await?
    }

    // shortcut: no cache, so each new connection asks again; add one that honors
    // the answers' lifetimes if pages feel slow.
    async fn resolve(&self, host: &str) -> io::Result<Vec<IpAddr>> {
        if let Ok(ip) = host.trim_matches(['[', ']']).parse() {
            return Ok(vec![ip]);
        }
        let name = host.trim_end_matches('.').to_ascii_lowercase();
        match name.rsplit('.').next() {
            Some("localhost") => {
                return Ok(vec![Ipv4Addr::LOCALHOST.into(), Ipv6Addr::LOCALHOST.into()]);
            }
            // The DNS server must not learn which onion service was wanted.
            Some("onion") => return Err(io::Error::other("onion services need Tor")),
            _ => {}
        }
        let (v4, v6) = tokio::join!(self.ask(&name, A), self.ask(&name, AAAA));
        let mut addresses = Vec::new();
        let mut failure = None;
        for answer in [v4, v6] {
            match answer {
                Ok(found) => addresses.extend(found),
                Err(e) => failure = Some(e),
            }
        }
        match failure {
            _ if !addresses.is_empty() => Ok(addresses),
            Some(e) => {
                (self.on_failure)();
                Err(e)
            }
            None => Err(io::ErrorKind::NotFound.into()),
        }
    }

    async fn ask(&self, name: &str, kind: u16) -> io::Result<Vec<IpAddr>> {
        let question = question(name, kind).ok_or(io::ErrorKind::InvalidInput)?;
        let once = || async {
            let request = Request::builder()
                .method(Method::POST)
                .uri(self.resolver.as_str())
                .header("content-type", "application/dns-message")
                .header("accept", "application/dns-message")
                .body(Full::from(question.clone()))
                .map_err(io::Error::other)?;
            let answer = self
                .client
                .request(request)
                .await
                .map_err(io::Error::other)?;
            if answer.status() != StatusCode::OK {
                return Err(io::Error::other("the DNS server refused"));
            }
            let body = Limited::new(answer.into_body(), 65_535)
                .collect()
                .await
                .map_err(io::Error::other)?;
            addresses(&body.to_bytes(), kind).ok_or(io::ErrorKind::InvalidData.into())
        };
        // The second try gets a new connection if the first one had died.
        match timeout(Duration::from_secs(5), once()).await {
            Ok(Ok(found)) => Ok(found),
            _ => timeout(Duration::from_secs(5), once()).await?,
        }
    }
}

/// A DNS query (RFC 1035). `None` when `name` cannot be a host name.
fn question(name: &str, kind: u16) -> Option<Vec<u8>> {
    // Number 0, "recursion desired", one question.
    let mut message = vec![0, 0, 1, 0, 0, 1, 0, 0, 0, 0, 0, 0];
    for label in name.split('.') {
        if label.is_empty() || label.len() > 63 || !label.is_ascii() {
            return None;
        }
        message.push(label.len() as u8);
        message.extend(label.as_bytes());
    }
    message.push(0);
    message.extend(kind.to_be_bytes());
    message.extend([0, 1]);
    (name.len() <= 253).then_some(message)
}

/// The addresses in a DNS answer: none if the name does not exist, `None` if the
/// answer is damaged or reports a failure.
fn addresses(message: &[u8], kind: u16) -> Option<Vec<IpAddr>> {
    let number = |at: usize| {
        Some(u16::from_be_bytes(
            message.get(at..at + 2)?.try_into().ok()?,
        ))
    };
    let after_name = |mut at: usize| loop {
        match *message.get(at)? {
            0 => return Some(at + 1),
            length if length >= 0xc0 => return Some(at + 2),
            length => at += 1 + usize::from(length),
        }
    };
    let flags = number(2)?;
    let (is_answer, truncated, code) = (flags & 0x8000 != 0, flags & 0x0200 != 0, flags & 15);
    if !is_answer || truncated || !matches!(code, 0 | 3) {
        return None;
    }
    let mut at = 12;
    for _ in 0..number(4)? {
        at = after_name(at)? + 4;
    }
    let mut found = Vec::new();
    for _ in 0..number(6)? {
        at = after_name(at)?;
        let (this, length) = (number(at)?, usize::from(number(at + 8)?));
        let data = message.get(at + 10..at + 10 + length)?;
        if this == kind {
            found.push(match kind {
                A => IpAddr::from(<[u8; 4]>::try_from(data).ok()?),
                _ => IpAddr::from(<[u8; 16]>::try_from(data).ok()?),
            });
        }
        at += 10 + length;
    }
    Some(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn questions_follow_the_standard() {
        let expected = b"\0\0\x01\0\0\x01\0\0\0\0\0\0\x07example\x03com\0\0\x01\0\x01";
        assert_eq!(question("example.com", A).unwrap(), expected);
        let long = "a".repeat(64);
        let deep = "a.".repeat(127) + "a";
        for bad in ["", "a..b", ".a", long.as_str(), deep.as_str(), "\u{e9}.fr"] {
            assert_eq!(question(bad, A), None, "{bad}");
        }
    }

    #[test]
    fn answers_are_read_and_damaged_ones_refused() {
        // An alias, then two addresses, as real servers send them.
        let mut answer = question("a.test", A).unwrap();
        answer[2] = 0x81;
        answer[7] = 3;
        answer.extend(b"\xc0\x0c\0\x05\0\x01\0\0\0\x3c\0\x04\x01b\xc0\x0e");
        for last in [1, 2] {
            answer.extend(b"\xc0\x0c\0\x01\0\x01\0\0\0\x3c\0\x04\x5d\xb8\xd8");
            answer.push(last);
        }
        let found = addresses(&answer, A).unwrap();
        assert_eq!(
            found,
            [
                IpAddr::from([93, 184, 216, 1]),
                IpAddr::from([93, 184, 216, 2])
            ]
        );
        for end in 0..answer.len() {
            assert_eq!(addresses(&answer[..end], A), None, "cut at {end}");
        }
        let with = |at: usize, byte: u8| {
            let mut changed = answer.clone();
            changed[at] = byte;
            addresses(&changed, A)
        };
        assert_eq!(with(2, 0x01), None, "a question");
        assert_eq!(with(2, 0x83), None, "truncated");
        assert_eq!(with(3, 2), None, "server failure");
        let mut random = [0; 200];
        for _ in 0..5_000 {
            aws_lc_rs::rand::fill(&mut random).unwrap();
            random[2] = 0x81;
            let _ = addresses(&random, A); // must not panic
        }
        // No such name: a proper answer without addresses.
        let mut missing = question("a.test", A).unwrap();
        (missing[2], missing[3]) = (0x81, 3);
        assert_eq!(addresses(&missing, A), Some(Vec::new()));
    }

    #[test]
    fn only_the_browser_can_use_the_relay() {
        use std::io::{Read, Write};
        let site = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let target = site.local_addr().unwrap();
        let address = start(DEFAULT_RESOLVER, public_roots(), || {}).unwrap();
        let (login, place) = address["http://".len()..].split_once('@').unwrap();
        let ask = |first: &str, login: &str| {
            let mut stream = std::net::TcpStream::connect(place).unwrap();
            let login = BASE64_STANDARD.encode(login);
            write!(
                stream,
                "{first}\r\nProxy-Authorization: Basic {login}\r\n\r\n"
            )
            .unwrap();
            let mut answer = [0; 12];
            stream.read_exact(&mut answer).unwrap();
            String::from_utf8_lossy(&answer[9..]).into_owned()
        };
        let tunnel = format!("CONNECT {target} HTTP/1.1");
        assert_eq!(ask(&tunnel, login), "200");
        assert_eq!(ask(&tunnel, "aegis:guess"), "407");
        assert_eq!(ask(&tunnel, ""), "407");
        assert_eq!(ask(&format!("GET http://{target}/ HTTP/1.1"), login), "400");
        assert_eq!(ask("CONNECT abc.onion:80 HTTP/1.1", login), "502");
    }

    #[test]
    fn the_dns_server_must_be_a_number_over_https() {
        for bad in [
            "https://dns.quad9.net/dns-query",
            "http://9.9.9.9/dns-query",
            "9.9.9.9",
            "",
        ] {
            assert!(start(bad, public_roots(), || {}).is_err(), "{bad}");
        }
    }
}
