//! Encrypted DNS (level N1) and Tor (level N2). Servo can do neither, but it can
//! use a proxy, so Aegis runs a small one inside its own process. The relay looks
//! every name up over encrypted DNS and connects, or passes the name to Tor.
//! Encrypted pages stay so end to end: the relay sees host names, not what is
//! sent. A relay has one route for its whole life. When that fails, the connection
//! fails; there is no other way out. It also knows which names lead to this computer or its
//! network, so that sites of the internet do not get there unasked.

use std::collections::HashMap;
use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::pin::pin;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use arti_client::{DataStream, IsolationToken, StreamPrefs, TorClient, TorClientConfig};
use base64::prelude::{BASE64_STANDARD, Engine as _};
use http::{Method, Request, StatusCode};
use http_body_util::{BodyExt, Full, Limited};
use hyper::body::Bytes;
use hyper_rustls::{HttpsConnector, HttpsConnectorBuilder};
use hyper_util::client::legacy::{Client, connect::HttpConnector};
use hyper_util::rt::{TokioExecutor, TokioTimer};
use rustls::{ClientConfig, RootCertStore};
use tokio::io::{
    AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, copy_bidirectional_with_sizes,
};
use tokio::net::{TcpListener, TcpStream};
use tokio::runtime::Handle;
use tokio::task::JoinSet;
use tokio::time::timeout;
use tor_rtcompat::tokio::TokioRustlsRuntime;
use url::{Host, Url};

use crate::address::{private_v4, private_v6, site_of};
use crate::system::address_towards;

/// Quad9, written as a number: looking up the DNS server's own name would need
/// the unencrypted DNS this replaces.
pub const DEFAULT_RESOLVER: &str = "https://9.9.9.9/dns-query";
const A: u16 = 1;
const AAAA: u16 = 28;
/// When to ask the DNS server a second time.
const AGAIN: Duration = Duration::from_millis(250);
/// When to try the next address of a server that does not answer.
const NEXT: Duration = Duration::from_millis(250);
/// How many seconds an answer is kept, whatever it says itself.
const KEPT: (u64, u64) = (60, 600);
/// The same after a failure.
const FAILED: u64 = 2;
/// What it copies at a time. With 8 KB, the usual size, the same data takes three times the work.
const BUFFER: usize = 32 * 1024;
/// A page can make up any number of names.
const MAX_ANSWERS: usize = 2_000;
const MAX_PLACES: usize = 50_000;

/// The certificate authorities Mozilla trusts. Windows' own check is not used,
/// because it asks for revocation lists by name over unencrypted DNS.
pub fn public_roots() -> RootCertStore {
    webpki_roots::TLS_SERVER_ROOTS.iter().cloned().collect()
}

/// Checks the address of an encrypted DNS server.
pub fn resolver(address: &str) -> io::Result<Url> {
    Url::parse(address)
        .ok()
        .filter(|u| {
            u.scheme() == "https" && matches!(u.host(), Some(Host::Ipv4(_) | Host::Ipv6(_)))
        })
        .ok_or(io::Error::other(
            "The DNS server must be an https address with a number, such as https://9.9.9.9/dns-query.",
        ))
}

/// Which way a window's connections go.
#[expect(clippy::large_enum_variant, reason = "a window has one")]
pub enum Route {
    /// The DNS server's address, and who may vouch for it. The tests name an address of this
    /// computer that counts as the internet.
    EncryptedDns(String, RootCertStore, Option<IpAddr>),
    Tor(TorClientConfig),
}

/// News for the user: progress, or what went wrong.
pub type News = Result<&'static str, String>;

/// Where a name or address leads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Internet,
    /// This computer, or the network it is in.
    Near,
}

/// The way out of a window.
#[derive(Clone)]
pub struct Exit {
    /// The proxy for pages, password included.
    pub pages: String,
    /// The proxy for what the user asked Aegis for, such as a download. It may lead anywhere.
    pub own: String,
    relay: Arc<Relay>,
    runtime: Handle,
}

impl Exit {
    /// Where a host leads. `None` if it is a name nobody has looked up, or that does not exist.
    pub fn place(&self, host: &str) -> Option<Place> {
        self.relay.place(host)
    }

    /// Looks a name up, then says whether it leads anywhere. The answer is kept, so this costs
    /// a page no time.
    pub fn look(&self, host: &str, then: impl FnOnce(bool) + Send + 'static) {
        let (relay, name) = (self.relay.clone(), plain(host));
        self.runtime.spawn(async move {
            then(match &relay.way {
                Way::Dns(dns) => dns.find(&name).await.is_ok_and(|found| !found.is_empty()),
                Way::Tor(_) => true,
            });
        });
    }

    /// Like [`Exit::place`], but looks the name up if need be. Not for the window's thread.
    pub fn find(&self, host: &str) -> Option<Place> {
        self.place(host).or_else(|| {
            let (sender, answer) = std::sync::mpsc::channel();
            self.look(host, move |_| {
                let _ = sender.send(());
            });
            let _ = answer.recv();
            self.place(host)
        })
    }
}

/// A host as the relay remembers it.
fn plain(host: &str) -> String {
    let host = host.trim_matches(['[', ']']).trim_end_matches('.');
    host.to_ascii_lowercase()
}

trait Connection: AsyncRead + AsyncWrite + Send + Unpin {}
impl<T: AsyncRead + AsyncWrite + Send + Unpin> Connection for T {}

#[expect(clippy::large_enum_variant, reason = "a window has one")]
enum Way {
    Dns(Dns),
    Tor(Tor),
}

struct Relay {
    way: Way,
    /// What a client must present: pages, and Aegis itself. Other programs could otherwise
    /// browse with it.
    logins: [String; 2],
    tell: Box<dyn Fn(News) + Send + Sync>,
}

struct Dns {
    resolver: Url,
    client: Client<HttpsConnector<HttpConnector>, Full<Bytes>>,
    counts_as_internet: Option<IpAddr>,
    answers: Mutex<HashMap<String, Arc<tokio::sync::Mutex<Answer>>>>,
    /// Unlike the answers, these are kept as long as the window is open.
    places: Mutex<HashMap<String, Place>>,
}

/// What a name led to, and until when that is good. Nothing at first.
#[derive(Default)]
struct Answer(Option<(Instant, Result<Vec<IpAddr>, io::ErrorKind>)>);

struct Tor {
    client: Arc<TorClient<TokioRustlsRuntime>>,
    /// Sites that must not share a path through Tor. New at each start.
    sites: Mutex<HashMap<String, IsolationToken>>,
}

/// Starts the relay. The Tor route needs a default `rustls` provider.
pub fn start(route: Route, tell: impl Fn(News) + Send + Sync + 'static) -> io::Result<Exit> {
    // Tor needs more than one thread: it blocks one while it writes to disk.
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?;
    let way = match route {
        Route::EncryptedDns(resolver, roots, internet) => {
            Way::Dns(Dns::new(&resolver, roots, internet)?)
        }
        Route::Tor(config) => Way::Tor(Tor::new(config, runtime.handle().clone())?),
    };
    let login = |name: &str| {
        let mut secret = [0; 32];
        aws_lc_rs::rand::fill(&mut secret).map_err(|_| io::Error::other("no random numbers"))?;
        let password: String = secret.iter().map(|b| format!("{b:02x}")).collect();
        Ok::<_, io::Error>(format!("{name}:{password}"))
    };
    let logins = [login("aegis")?, login("own")?];
    let relay = Arc::new(Relay {
        way,
        logins: logins.each_ref().map(|l| BASE64_STANDARD.encode(l)),
        tell: Box::new(tell),
    });
    let handle = runtime.handle().clone();

    let listener = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    listener.set_nonblocking(true)?;
    let port = listener.local_addr()?.port();
    let [pages, own] = logins.map(|login| format!("http://{login}@127.0.0.1:{port}"));
    let exit = Exit {
        pages,
        own,
        relay: relay.clone(),
        runtime: handle,
    };
    std::thread::Builder::new()
        .name("aegis-relay".into())
        .spawn(move || {
            runtime.block_on(async {
                if let Way::Tor(_) = &relay.way {
                    tokio::spawn(relay.clone().join_tor());
                }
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
    Ok(exit)
}

impl Dns {
    fn new(resolver: &str, roots: RootCertStore, internet: Option<IpAddr>) -> io::Result<Self> {
        let resolver = self::resolver(resolver)?;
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
        Ok(Self {
            resolver,
            client: Client::builder(TokioExecutor::new())
                .timer(TokioTimer::new())
                .pool_timer(TokioTimer::new())
                // Notices a connection that died, for example while the PC slept.
                .http2_keep_alive_interval(Duration::from_secs(2))
                .http2_keep_alive_timeout(Duration::from_secs(2))
                .build(connector),
            counts_as_internet: internet,
            answers: Mutex::default(),
            places: Mutex::default(),
        })
    }

    fn place_of(&self, ip: IpAddr) -> Place {
        let near = match ip {
            _ if self.counts_as_internet == Some(ip) => false,
            IpAddr::V4(v4) if private_v4(v4) => true,
            IpAddr::V6(v6) if private_v6(v6) => true,
            // Mostly with IPv6, everything at home has an address of the internet.
            _ => address_towards(ip).is_some_and(|ours| is_same_network(ours, ip)),
        };
        if near { Place::Near } else { Place::Internet }
    }

    /// The addresses of a name, from memory while the last answer is good.
    async fn find(&self, name: &str) -> io::Result<Vec<IpAddr>> {
        let answer = {
            let mut answers = self.answers.lock().expect("no holder can panic");
            if answers.len() >= MAX_ANSWERS {
                answers.retain(|_, answer| Arc::strong_count(answer) > 1);
            }
            answers.entry(name.to_owned()).or_default().clone()
        };
        // Whoever wants the same name meanwhile waits here, and gets this answer too.
        let mut answer = answer.lock().await;
        if let Some((until, found)) = &answer.0
            && Instant::now() < *until
        {
            return found.clone().map_err(io::Error::from);
        }
        let (found, seconds) = match self.resolve(name).await {
            Ok((found, seconds)) => (self.sort(name, found), seconds),
            Err(e) => (Err(e.kind()), FAILED),
        };
        // A name that does not exist can soon do so.
        let seconds = if matches!(&found, Ok(a) if a.is_empty()) {
            10
        } else {
            seconds
        };
        answer.0 = Some((Instant::now() + Duration::from_secs(seconds), found.clone()));
        found.map_err(io::Error::from)
    }

    /// Notes where a name leads, and returns the addresses to use.
    fn sort(&self, name: &str, found: Vec<IpAddr>) -> Result<Vec<IpAddr>, io::ErrorKind> {
        let (internet, near): (Vec<_>, Vec<_>) = found
            .into_iter()
            // What DNS servers answer for names that they block.
            .filter(|ip| !ip.is_unspecified())
            .partition(|ip| self.place_of(*ip) == Place::Internet);
        let mut places = self.places.lock().expect("no holder can panic");
        let before = places.get(name).copied();
        let (place, found) = match (internet.is_empty(), near.is_empty()) {
            (true, true) => return Ok(Vec::new()),
            (true, false) => (Place::Near, near),
            // Of both kinds only these, or a site could choose which one a page gets.
            (false, _) => (Place::Internet, internet),
        };
        match before {
            // Otherwise a site could let its own name lead to the router, and read what it says
            // as if it were its own page (DNS rebinding). The other way round is as bad: an old
            // connection to the router can still be open under this name.
            Some(before) if before != place => return Err(io::ErrorKind::PermissionDenied),
            Some(_) => {}
            // One that is not noted never leads into the network, see `Relay::connect`.
            None if places.len() >= MAX_PLACES => {}
            None => {
                places.insert(name.to_owned(), place);
            }
        }
        Ok(found)
    }

    /// Asks for a name. Also returns for how many seconds the answer is good.
    async fn resolve(&self, name: &str) -> io::Result<(Vec<IpAddr>, u64)> {
        // The DNS server must not learn which onion service was wanted.
        if name.ends_with(".onion") || name == "onion" {
            return Ok((Vec::new(), KEPT.1));
        }
        let (v4, v6) = tokio::join!(self.ask(name, A), self.ask(name, AAAA));
        let (mut addresses, mut good) = (Vec::new(), KEPT.1);
        let mut failure = None;
        for answer in [v4, v6] {
            match answer {
                Ok((found, seconds)) => {
                    addresses.extend(found);
                    good = good.min(seconds.into()).max(KEPT.0);
                }
                Err(e) => failure = Some(e),
            }
        }
        match failure {
            Some(e) if addresses.is_empty() => Err(e),
            // Half an answer. The other half may be the one that works here.
            Some(_) => Ok((addresses, FAILED)),
            None => Ok((addresses, good)),
        }
    }

    async fn ask(&self, name: &str, kind: u16) -> io::Result<(Vec<IpAddr>, u32)> {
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
        // One question in ten takes several times as long as the others, and everything on the
        // page then waits for it. A second one mostly overtakes it.
        let (first, second) = (once(), async {
            tokio::time::sleep(AGAIN).await;
            once().await
        });
        let either = async {
            let (mut first, mut second) = (pin!(first), pin!(second));
            tokio::select! {
                Ok(found) = &mut first => Ok(found),
                Ok(found) = &mut second => Ok(found),
                else => Err(io::Error::other("no answer")),
            }
        };
        // The last try gets a new connection if the first one had died.
        match timeout(Duration::from_secs(5), either).await {
            Ok(Ok(found)) => Ok(found),
            _ => timeout(Duration::from_secs(5), once()).await?,
        }
    }
}

/// Connects to the first address that answers. One that does not answer must not use up the time
/// of the others, so the next one is tried soon, too (RFC 8305).
async fn reach(addresses: Vec<SocketAddr>) -> io::Result<TcpStream> {
    let mut addresses = addresses.into_iter();
    // Those that are left are given up when this goes away.
    let mut tries = JoinSet::new();
    let mut failure = io::Error::new(io::ErrorKind::InvalidInput, "no address");
    loop {
        if let Some(address) = addresses.next() {
            tries.spawn(TcpStream::connect(address));
        }
        tokio::select! {
            done = tries.join_next() => match done {
                Some(Ok(Ok(stream))) => return Ok(stream),
                Some(Ok(Err(e))) => failure = e,
                Some(Err(e)) => failure = io::Error::other(e),
                None => return Err(failure),
            },
            () = tokio::time::sleep(NEXT), if addresses.len() > 0 => {}
        }
    }
}

async fn serve(relay: Arc<Relay>, mut client: TcpStream) {
    // Small pieces, such as a question or the end of an answer, must not wait for more.
    let _ = client.set_nodelay(true);
    let answer = match timeout(Duration::from_secs(10), read_head(&mut client)).await {
        Ok(Ok(head)) => match relay.target(&head) {
            Ok((host, port, own)) => match relay.connect(&host, port, own).await {
                Ok(mut server) => {
                    let ok = b"HTTP/1.1 200 OK\r\n\r\n";
                    if client.write_all(ok).await.is_ok() {
                        // Either side may hang up at any time; that is not an error.
                        let _ =
                            copy_bidirectional_with_sizes(&mut client, &mut server, BUFFER, BUFFER)
                                .await;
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
    fn place(&self, host: &str) -> Option<Place> {
        let name = plain(host);
        let Way::Dns(dns) = &self.way else {
            // Tor finds the addresses of names far away, and never leads back.
            return Some(match name.parse() {
                Ok(IpAddr::V4(ip)) if private_v4(ip) => Place::Near,
                Ok(IpAddr::V6(ip)) if private_v6(ip) => Place::Near,
                Err(_) if is_localhost(&name) => Place::Near,
                _ => Place::Internet,
            });
        };
        if let Ok(ip) = name.parse() {
            return Some(dns.place_of(ip));
        }
        if is_localhost(&name) {
            return Some(Place::Near);
        }
        let places = dns.places.lock().expect("no holder can panic");
        places.get(&name).copied()
    }

    /// Where a request wants to go, if it is a tunnel request with a password, and whether it
    /// is one of Aegis itself.
    fn target(&self, head: &str) -> Result<(String, u16, bool), &'static str> {
        let mut lines = head.split("\r\n");
        let first = lines.next().unwrap_or_default();
        let given = lines
            .filter_map(|l| l.split_once(':'))
            .find(|(name, _)| name.eq_ignore_ascii_case("proxy-authorization"))
            .and_then(|(_, value)| value.trim().strip_prefix("Basic "))
            .unwrap_or_default();
        let [pages, own] = self.logins.each_ref().map(|login| {
            aws_lc_rs::constant_time::verify_slices_are_equal(given.as_bytes(), login.as_bytes())
                .is_ok()
        });
        if !pages && !own {
            return Err("407 Proxy Authentication Required");
        }
        first
            .strip_prefix("CONNECT ")
            .and_then(|rest| rest.strip_suffix(" HTTP/1.1"))
            .and_then(|target| target.rsplit_once(':'))
            .and_then(|(host, port)| Some((host.to_owned(), port.parse().ok()?, own)))
            .ok_or("400 Bad Request")
    }

    async fn connect(&self, host: &str, port: u16, own: bool) -> io::Result<Box<dyn Connection>> {
        match &self.way {
            Way::Dns(dns) => {
                let name = plain(host);
                let before = self.place(&name);
                let found = match name.parse() {
                    Ok(ip) => Ok(vec![ip]),
                    Err(_) if is_localhost(&name) => {
                        Ok(vec![Ipv4Addr::LOCALHOST.into(), Ipv6Addr::LOCALHOST.into()])
                    }
                    Err(_) => dns.find(&name).await,
                };
                let found = found.inspect_err(|e| {
                    (self.tell)(Err(if e.kind() == io::ErrorKind::PermissionDenied {
                        format!("{name} led into your own network before and to the internet now, or the other way round. Aegis did not connect. If that is right, close this window and open it again.")
                    } else {
                        "The encrypted DNS server did not answer, so the page could not load. Aegis does not use unencrypted DNS instead.".into()
                    }));
                })?;
                // Before a page may go anywhere, the engine asks where that leads, and refuses.
                // What it did not ask about must not lead into the network.
                let is_near = |ip: &IpAddr| dns.place_of(*ip) == Place::Near;
                if !own && before.is_none() && found.iter().any(is_near) {
                    return Err(io::ErrorKind::PermissionDenied.into());
                }
                let addresses: Vec<SocketAddr> =
                    found.into_iter().map(|ip| (ip, port).into()).collect();
                let stream = timeout(Duration::from_secs(15), reach(addresses)).await??;
                stream.set_nodelay(true)?;
                Ok(Box::new(stream))
            }
            Way::Tor(tor) => {
                let stream = timeout(Duration::from_secs(90), tor.connect(host, port)).await;
                // Otherwise the site is at fault, and the page says so.
                if !matches!(stream, Ok(Ok(_)))
                    && !tor.client.bootstrap_status().ready_for_traffic()
                {
                    (self.tell)(Err(tor.trouble()));
                }
                Ok(Box::new(stream?.map_err(io::Error::other)?))
            }
        }
    }

    /// Connects to Tor ahead of the first page, and keeps trying.
    async fn join_tor(self: Arc<Self>) {
        let Way::Tor(tor) = &self.way else { return };
        (self.tell)(Ok("Connecting to Tor. The first time can take a minute."));
        let mut told = false;
        while !matches!(
            timeout(Duration::from_secs(30), tor.client.bootstrap()).await,
            Ok(Ok(()))
        ) {
            if !told {
                (self.tell)(Err(tor.trouble()));
                told = true;
            }
            tokio::time::sleep(Duration::from_secs(5)).await;
        }
        (self.tell)(Ok("Connected to Tor."));
    }
}

impl Tor {
    /// Connects to nothing yet.
    fn new(config: TorClientConfig, runtime: tokio::runtime::Handle) -> io::Result<Self> {
        Ok(Self {
            client: TorClient::with_runtime(TokioRustlsRuntime::from(runtime))
                .config(config)
                .create_unbootstrapped()
                .map_err(io::Error::other)?,
            sites: Mutex::default(),
        })
    }

    async fn connect(&self, host: &str, port: u16) -> arti_client::Result<DataStream> {
        // Tor finds the address itself. It refuses addresses on this computer and
        // on private networks.
        let host = host.trim_matches(['[', ']']).trim_end_matches('.');
        let mut prefs = StreamPrefs::new();
        prefs.set_isolation(self.token(host));
        self.client.connect_with_prefs((host, port), &prefs).await
    }

    fn token(&self, host: &str) -> IsolationToken {
        let site = Url::parse(&format!("https://{host}/"))
            .ok()
            .and_then(|url| site_of(&url))
            .unwrap_or_else(|| host.to_owned());
        let mut sites = self.sites.lock().expect("no holder can panic");
        *sites.entry(site).or_insert_with(IsolationToken::new)
    }

    fn trouble(&self) -> String {
        format!(
            "Tor is not connected ({}). Nothing loads until it is, and nothing is sent around it. Aegis keeps trying.",
            self.client.bootstrap_status()
        )
    }
}

/// Whether `ip` belongs to this computer, or to the network of its address `ours`. A network with
/// IPv6 has the first half of the address in common. IPv4 has no such rule, but few devices
/// at home have an address of the internet there.
fn is_same_network(ours: IpAddr, ip: IpAddr) -> bool {
    match (ours, ip) {
        (IpAddr::V6(ours), IpAddr::V6(ip)) => ours.segments()[..4] == ip.segments()[..4],
        _ => ours == ip,
    }
}

fn is_localhost(name: &str) -> bool {
    name == "localhost" || name.ends_with(".localhost")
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

/// The addresses in a DNS answer, and for how many seconds they are good: no address if the
/// name does not exist, `None` if the answer is damaged or reports a failure.
fn addresses(message: &[u8], kind: u16) -> Option<(Vec<IpAddr>, u32)> {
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
    let (mut found, mut good) = (Vec::new(), u32::MAX);
    for _ in 0..number(6)? {
        at = after_name(at)?;
        let (this, length) = (number(at)?, usize::from(number(at + 8)?));
        good = good.min(u32::from(number(at + 4)?) << 16 | u32::from(number(at + 6)?));
        let data = message.get(at + 10..at + 10 + length)?;
        if this == kind {
            found.push(match kind {
                A => IpAddr::from(<[u8; 4]>::try_from(data).ok()?),
                _ => IpAddr::from(<[u8; 16]>::try_from(data).ok()?),
            });
        }
        at += 10 + length;
    }
    Some((found, good))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_that_does_not_answer_holds_up_nothing() {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let good = server.local_addr().unwrap();
            // Nobody listens there. Windows takes two seconds to say so.
            let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let bad = closed.local_addr().unwrap();
            drop(closed);
            let started = std::time::Instant::now();
            let found = reach(vec![bad, good]).await.unwrap();
            assert_eq!(found.peer_addr().unwrap(), good);
            assert!(started.elapsed() < Duration::from_millis(1500));
            assert!(reach(vec![bad]).await.is_err());
            assert!(reach(Vec::new()).await.is_err());
        });
    }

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
        let (found, good) = addresses(&answer, A).unwrap();
        assert_eq!(good, 60);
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
        assert_eq!(addresses(&missing, A), Some((Vec::new(), u32::MAX)));
    }

    #[test]
    fn only_the_browser_can_use_the_relay() {
        use std::io::{Read, Write};
        let site = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let target = site.local_addr().unwrap();
        let route = Route::EncryptedDns(DEFAULT_RESOLVER.into(), public_roots(), None);
        let exit = start(route, |_| {}).unwrap();
        let (login, place) = exit.pages["http://".len()..].split_once('@').unwrap();
        let (own, _) = exit.own["http://".len()..].split_once('@').unwrap();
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
        assert_eq!(ask(&tunnel, own), "200");
        assert_eq!(ask(&tunnel, "aegis:guess"), "407");
        assert_eq!(ask(&tunnel, ""), "407");
        assert_eq!(ask(&format!("GET http://{target}/ HTTP/1.1"), login), "400");
        assert_eq!(ask("CONNECT abc.onion:80 HTTP/1.1", login), "502");
    }

    #[test]
    fn names_do_not_move_into_the_network() {
        let dns = Dns::new(DEFAULT_RESOLVER, public_roots(), None).unwrap();
        let sort = |name: &str, found: &[&str]| {
            let found = found.iter().map(|ip| ip.parse().unwrap()).collect();
            let found = dns.sort(name, found)?;
            Ok::<Vec<String>, io::ErrorKind>(found.iter().map(ToString::to_string).collect())
        };
        let place = |name: &str| dns.places.lock().unwrap().get(name).copied();
        assert_eq!(sort("a.test", &["93.184.216.1"]).unwrap(), ["93.184.216.1"]);
        assert_eq!(place("a.test"), Some(Place::Internet));
        let refused = Err(io::ErrorKind::PermissionDenied);
        for near in [
            "192.168.1.1",
            "127.0.0.1",
            "10.0.0.7",
            "::1",
            "fd00::1",
            "::ffff:10.0.0.1",
        ] {
            assert_eq!(sort("a.test", &[near]), refused, "{near}");
        }
        // The own address, and with IPv6 the network around it.
        let same = |a: &str, b: &str| is_same_network(a.parse().unwrap(), b.parse().unwrap());
        assert!(same("93.184.216.1", "93.184.216.1") && !same("93.184.216.1", "93.184.216.2"));
        assert!(
            same("2a00:1:2:3::7", "2a00:1:2:3:ffff::1") && !same("2a00:1:2:3::7", "2a00:1:2:4::7")
        );
        // Of both kinds only the internet, in any order.
        for both in [["10.0.0.7", "93.184.216.1"], ["93.184.216.1", "10.0.0.7"]] {
            assert_eq!(sort("b.test", &both).unwrap(), ["93.184.216.1"]);
        }
        assert_eq!(place("b.test"), Some(Place::Internet));
        // A device with a name of its own does not become a site either.
        assert_eq!(sort("nas.test", &["192.168.1.5"]).unwrap(), ["192.168.1.5"]);
        assert_eq!(place("nas.test"), Some(Place::Near));
        for moved in [&["93.184.216.1"][..], &["192.168.1.5", "93.184.216.1"]] {
            assert_eq!(sort("nas.test", moved), refused);
        }
        assert_eq!(place("nas.test"), Some(Place::Near));
        // DNS servers answer this for names that they block.
        assert_eq!(sort("ads.test", &["0.0.0.0", "::"]), Ok(Vec::new()));
        assert_eq!(place("ads.test"), None);
        // A page that makes up names without end does not keep others from the internet.
        let many = (0..MAX_PLACES).map(|n| (format!("{n}.test"), Place::Internet));
        dns.places.lock().unwrap().extend(many);
        assert_eq!(
            sort("late.test", &["93.184.216.1"]).unwrap(),
            ["93.184.216.1"]
        );
        assert_eq!(place("late.test"), None);
    }

    #[test]
    fn each_site_has_its_own_path_through_tor() {
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
        let dir = tempfile::tempdir().unwrap();
        let config = arti_client::config::TorClientConfigBuilder::from_directories(
            dir.path().join("state"),
            dir.path().join("cache"),
        );
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let tor = Tor::new(config.build().unwrap(), runtime.handle().clone()).unwrap();
        let same = |a: &str, b: &str| tor.token(a) == tor.token(b);
        assert!(same("www.example.com", "cdn.example.com"));
        assert!(!same("example.com", "example.org"));
        assert!(!same("a.github.io", "b.github.io"));
        assert!(!same("192.0.2.1", "192.0.2.2"));
        assert!(!same("a.onion", "b.onion"));
    }

    #[test]
    fn the_dns_server_must_be_a_number_over_https() {
        for bad in [
            "https://dns.quad9.net/dns-query",
            "http://9.9.9.9/dns-query",
            "9.9.9.9",
            "",
        ] {
            assert!(
                start(
                    Route::EncryptedDns(bad.into(), public_roots(), None),
                    |_| {}
                )
                .is_err(),
                "{bad}"
            );
        }
    }
}
