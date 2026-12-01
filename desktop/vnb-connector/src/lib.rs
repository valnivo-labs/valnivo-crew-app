//! Card 1071: the Valnivo Network Bridge connector, built into the Valnivo Crew app (desktop/), so a person turns Network access on
//! with one switch: no Node, no download, no command. It speaks the same `vnb.v1` protocol as web/static/vnb/valnivo-vnb-connector.mjs
//! (frames: [type u8][stream id u32 BE][payload], src/vnb/mux.ts) and keeps its rules:
//!   - it only ever connects OUT to Crew (wss), opens no port, and carries only what the hub sends over this one authenticated tunnel;
//!   - ports 80 and 443 only, plus this computer's own localhost on the ports the person listed (localhost.vnb);
//!   - every resolved address is checked before connecting to that exact address: never loopback (except a localhost.vnb open to
//!     127.0.0.1 / ::1), link-local or cloud metadata; a private range only when the organization lists it AND the person allowed
//!     their local networks in the app (`Opts::lan`);
//!   - credit-based flow control per stream (256 KiB window, 32 KiB chunks), heartbeats answered, reconnects with backoff and jitter,
//!     a revoked device stops for good.
//! It never sees inside HTTPS: CONNECT is a byte pipe.
pub mod addr;

use addr::{allowed, ok_local_port, Cidr};
use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::{mpsc, watch, Notify};
use tokio_tungstenite::tungstenite::{client::IntoClientRequest, http::HeaderValue, protocol::CloseFrame, Message};

pub const VERSION: &str = "1.2.0";
pub const PROTO: &str = "vnb.v1";
const WINDOW: i64 = 256 * 1024;
const CHUNK: usize = 32 * 1024;
const ACK_AT: u32 = 64 * 1024;
const MAX_STREAMS: usize = 32;
const IDLE: Duration = Duration::from_secs(300);

mod t {
    pub const OPEN: u8 = 1;
    pub const OPEN_OK: u8 = 2;
    pub const OPEN_ERR: u8 = 3;
    pub const DATA: u8 = 4;
    pub const END: u8 = 5;
    pub const RESET: u8 = 6;
    pub const WINDOW: u8 = 7;
    pub const HELLO: u8 = 8;
    pub const HB: u8 = 9;
    pub const HBR: u8 = 10;
    pub const BYE: u8 = 11;
}

/// the paired device: kept by the app in its own data folder (the secret never goes to the page)
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Cred {
    pub server: String,
    pub device: String,
    pub secret: String,
    pub name: String,
    #[serde(default)]
    pub org: String,
}

/// what the person allowed in the app
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Opts {
    /// their local networks: the private ranges the organization lists (Settings > Network access), never wider
    #[serde(default)]
    pub lan: bool,
    /// this computer's localhost ports agents may open as http://localhost.vnb:<port>
    #[serde(default)]
    pub localhost: Vec<u16>,
}

impl Opts {
    pub fn clean(mut self) -> Opts {
        self.localhost.retain(|p| ok_local_port(*p));
        self.localhost.sort_unstable();
        self.localhost.dedup();
        self.localhost.truncate(20);
        self
    }
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Status {
    Off,
    Connecting,
    Connected,
    Retrying { why: String, in_s: u64 },
    Stopped { why: String },
}

fn os_name() -> &'static str {
    match std::env::consts::OS {
        "windows" => "win32",
        "macos" => "darwin",
        o => o,
    }
}

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new().timeout(Duration::from_secs(15)).redirects(0).user_agent(&format!("valnivo-crew-app-vnb/{VERSION}")).build()
}

fn post(server: &str, path: &str, body: serde_json::Value) -> Result<(u16, serde_json::Value), String> {
    let url = format!("{}{}", server.trim_end_matches('/'), path);
    match agent().post(&url).send_json(body) {
        Ok(r) => { let s = r.status(); Ok((s, r.into_json().unwrap_or(serde_json::Value::Null))) }
        Err(ureq::Error::Status(s, r)) => Ok((s, r.into_json().unwrap_or(serde_json::Value::Null))),
        Err(e) => Err(format!("Crew could not be reached ({e})").chars().take(160).collect()),
    }
}

/// pairs this computer with a code the signed-in page just asked for (POST /api/console/vnb/pair): the same register call as the Node connector
pub fn register(server: &str, code: &str, name: &str) -> Result<Cred, String> {
    if !(server.starts_with("https://") || server.starts_with("http://127.0.0.1:")) {
        return Err("not Crew's address".into());
    }
    let name: String = name.chars().filter(|c| !c.is_control()).take(60).collect();
    let (s, j) = post(server, "/api/vnb/register", serde_json::json!({ "code": code.trim().to_uppercase(), "name": name, "os": os_name(), "arch": std::env::consts::ARCH, "ver": VERSION }))?;
    if s != 201 {
        return Err(j["why"].as_str().map(String::from).unwrap_or_else(|| format!("pairing refused ({s})")));
    }
    let (device, secret) = (j["device"].as_str().unwrap_or(""), j["secret"].as_str().unwrap_or(""));
    if device.is_empty() || secret.is_empty() {
        return Err("pairing answer without a device".into());
    }
    Ok(Cred { server: server.trim_end_matches('/').into(), device: device.into(), secret: secret.into(), name, org: j["org_name"].as_str().unwrap_or("").into() })
}

enum SessErr {
    Fatal(String),
    Retry(String),
}

struct Session {
    token: String,
    tunnel: String,
    rotate: Option<String>,
}

fn session(c: &Cred) -> Result<Session, SessErr> {
    let (s, j) = post(&c.server, "/api/vnb/session", serde_json::json!({ "device": c.device, "secret": c.secret, "ver": VERSION, "os": os_name() })).map_err(SessErr::Retry)?;
    let why = j["why"].as_str().map(String::from);
    match s {
        200 => {
            let (token, tunnel) = (j["token"].as_str().unwrap_or(""), j["tunnel"].as_str().unwrap_or(""));
            if token.is_empty() || !(tunnel.starts_with("wss://") || tunnel.starts_with("ws://127.0.0.1:")) {
                return Err(SessErr::Retry("a session answer without a tunnel".into()));
            }
            Ok(Session { token: token.into(), tunnel: tunnel.into(), rotate: j["rotate"].as_str().filter(|r| !r.is_empty()).map(String::from) })
        }
        403 => Err(SessErr::Fatal(why.unwrap_or_else(|| "this computer was removed from Network access".into()))),
        401 => Err(SessErr::Retry(why.unwrap_or_else(|| "not authorised".into()))),
        _ => Err(SessErr::Retry(why.unwrap_or_else(|| format!("session refused ({s})")))),
    }
}

/// a running connector; dropping it does not stop it, call `stop()`
pub struct Connector {
    stop: watch::Sender<bool>,
    status: Arc<Mutex<Status>>,
}

impl Connector {
    /// start on the current tokio runtime (the app's). `on_rotate` saves a rotated device secret.
    pub fn start(cred: Cred, opts: Opts, on_rotate: Arc<dyn Fn(&Cred) + Send + Sync>) -> Connector {
        let (stop, rx) = watch::channel(false);
        let status = Arc::new(Mutex::new(Status::Connecting));
        tokio::spawn(run(cred, opts.clean(), status.clone(), rx, on_rotate));
        Connector { stop, status }
    }
    pub fn status(&self) -> Status {
        self.status.lock().map(|s| s.clone()).unwrap_or(Status::Off)
    }
    pub fn stop(&self) {
        let _ = self.stop.send(true);
    }
}

fn set(st: &Arc<Mutex<Status>>, v: Status) {
    if let Ok(mut s) = st.lock() {
        *s = v;
    }
}

fn jitter() -> f64 {
    let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.subsec_nanos()).unwrap_or(0);
    0.5 + (n % 1000) as f64 / 2000.0
}

async fn run(mut cred: Cred, opts: Opts, status: Arc<Mutex<Status>>, mut stop: watch::Receiver<bool>, on_rotate: Arc<dyn Fn(&Cred) + Send + Sync>) {
    let mut backoff: u64 = 1000;
    loop {
        if *stop.borrow() {
            break;
        }
        set(&status, Status::Connecting);
        let c = cred.clone();
        let why = match tokio::task::spawn_blocking(move || session(&c)).await.unwrap_or(Err(SessErr::Retry("internal".into()))) {
            Ok(s) => {
                if let Some(r) = s.rotate {
                    cred.secret = r;
                    on_rotate(&cred);
                }
                match tunnel(&s.tunnel, &s.token, &cred, &opts, &status, &mut stop).await {
                    Ok(Some(fatal)) => {
                        set(&status, Status::Stopped { why: fatal });
                        return;
                    }
                    Ok(None) => {
                        backoff = 1000;
                        "the connection to Crew closed".to_string()
                    }
                    Err(e) => e,
                }
            }
            Err(SessErr::Fatal(w)) => {
                set(&status, Status::Stopped { why: w });
                return;
            }
            Err(SessErr::Retry(w)) => w,
        };
        if *stop.borrow() {
            break;
        }
        let wait = (backoff.min(60_000) as f64 * jitter()) as u64;
        backoff = (backoff * 2).min(60_000);
        set(&status, Status::Retrying { why, in_s: (wait + 999) / 1000 });
        tokio::select! {
            _ = tokio::time::sleep(Duration::from_millis(wait)) => {}
            _ = stop.changed() => {}
        }
    }
    set(&status, Status::Off);
}

fn frame(t: u8, sid: u32, p: &[u8]) -> Message {
    let mut b = Vec::with_capacity(5 + p.len());
    b.push(t);
    b.extend_from_slice(&sid.to_be_bytes());
    b.extend_from_slice(p);
    Message::Binary(b)
}

fn jframe(t: u8, sid: u32, v: serde_json::Value) -> Message {
    frame(t, sid, v.to_string().as_bytes())
}

enum Cmd {
    Data(Vec<u8>),
    Window(u32),
    End,
    Reset,
}

type Streams = Arc<Mutex<HashMap<u32, mpsc::UnboundedSender<Cmd>>>>;

/// tests only: one tunnel session against a given hub (no Crew session call)
#[doc(hidden)]
pub async fn tunnel_for_test(url: &str, token: &str, opts: Opts) -> (Result<Option<String>, String>, Status) {
    let cred = Cred { server: String::new(), device: String::new(), secret: String::new(), name: "test".into(), org: String::new() };
    let status = Arc::new(Mutex::new(Status::Connecting));
    let (_keep, mut rx) = watch::channel(false);
    let r = tunnel(url, token, &cred, &opts.clean(), &status, &mut rx).await;
    let st = status.lock().unwrap().clone();
    (r, st)
}

/// one tunnel session: Ok(Some(why)) = stop for good (revoked), Ok(None) = closed normally, Err = retry
async fn tunnel(url: &str, token: &str, cred: &Cred, opts: &Opts, status: &Arc<Mutex<Status>>, stop: &mut watch::Receiver<bool>) -> Result<Option<String>, String> {
    let mut req = url.into_client_request().map_err(|e| format!("bad tunnel address ({e})"))?;
    // the session token goes in Sec-WebSocket-Protocol (never a URL, so never an access log)
    req.headers_mut().insert("Sec-WebSocket-Protocol", HeaderValue::from_str(&format!("{PROTO}, {token}")).map_err(|_| "bad token".to_string())?);
    let (ws, _) = tokio::time::timeout(Duration::from_secs(20), tokio_tungstenite::connect_async(req))
        .await
        .map_err(|_| "the tunnel did not open in time".to_string())?
        .map_err(|e| format!("the tunnel did not open ({e})").chars().take(160).collect::<String>())?;
    let (mut sink, mut source) = ws.split();
    let (out, mut out_rx) = mpsc::channel::<Message>(256);
    let writer = tokio::spawn(async move {
        while let Some(m) = out_rx.recv().await {
            if sink.send(m).await.is_err() {
                break;
            }
        }
        let _ = sink.close().await;
    });
    let hello = serde_json::json!({ "os": os_name(), "arch": std::env::consts::ARCH, "ver": VERSION, "max_streams": MAX_STREAMS, "name": cred.name, "localhost": opts.localhost });
    let _ = out.send(jframe(t::HELLO, 0, hello)).await;
    set(status, Status::Connected);
    let streams: Streams = Arc::new(Mutex::new(HashMap::new()));
    let mut result: Result<Option<String>, String> = Ok(None);
    loop {
        tokio::select! {
            _ = stop.changed() => {
                let _ = out.send(Message::Close(Some(CloseFrame { code: 1000.into(), reason: "stopped".into() }))).await;
                break;
            }
            m = source.next() => {
                let b = match m {
                    Some(Ok(Message::Binary(b))) => b,
                    Some(Ok(Message::Ping(p))) => { let _ = out.send(Message::Pong(p)).await; continue; }
                    Some(Ok(Message::Close(_))) | None => break,
                    Some(Ok(_)) => continue,
                    Some(Err(e)) => { result = Err(format!("the tunnel broke ({e})").chars().take(160).collect()); break; }
                };
                if b.len() < 5 { continue; }
                let (ty, sid, p) = (b[0], u32::from_be_bytes([b[1], b[2], b[3], b[4]]), &b[5..]);
                let js = || serde_json::from_slice::<serde_json::Value>(p).unwrap_or(serde_json::Value::Null);
                match ty {
                    t::HB => {
                        let n = streams.lock().map(|s| s.len()).unwrap_or(0);
                        let _ = out.send(jframe(t::HBR, 0, serde_json::json!({ "t": js()["t"], "rss": 0, "cpu": 0, "streams": n }))).await;
                    }
                    t::BYE => {
                        let reason = js()["reason"].as_str().unwrap_or("").to_string();
                        if reason.contains("revok") { result = Ok(Some("this computer was removed from Network access".into())); break; }
                    }
                    t::OPEN => {
                        // review 972: the limit check and the registration are one step, so parallel opens cannot pass 32 together, and a
                        // RESET that arrives while the name resolves or the dial runs reaches this stream (it is registered from here on)
                        let (tx, rx) = mpsc::unbounded_channel::<Cmd>();
                        let admitted = streams.lock().map(|mut s| {
                            if s.len() >= MAX_STREAMS || s.contains_key(&sid) { false } else { s.insert(sid, tx); true }
                        }).unwrap_or(false);
                        if admitted {
                            tokio::spawn(open(sid, js(), opts.clone(), out.clone(), rx, streams.clone()));
                        } else {
                            let _ = out.send(jframe(t::OPEN_ERR, sid, serde_json::json!({ "code": "busy", "msg": "too many open connections on this computer" }))).await;
                        }
                    }
                    _ => {
                        let tx = streams.lock().ok().and_then(|s| s.get(&sid).cloned());
                        match (tx, ty) {
                            (Some(tx), t::DATA) => { let _ = tx.send(Cmd::Data(p.to_vec())); }
                            (Some(tx), t::WINDOW) if p.len() >= 4 => { let _ = tx.send(Cmd::Window(u32::from_be_bytes([p[0], p[1], p[2], p[3]]))); }
                            (Some(tx), t::END) => { let _ = tx.send(Cmd::End); }
                            (Some(tx), t::RESET) => { let _ = tx.send(Cmd::Reset); }
                            _ => {}
                        }
                    }
                }
            }
        }
    }
    if let Ok(mut s) = streams.lock() {
        for (_, tx) in s.drain() {
            let _ = tx.send(Cmd::Reset);
        }
    }
    drop(out);
    let _ = tokio::time::timeout(Duration::from_secs(2), writer).await;
    result
}

fn host_ok(h: &str) -> bool {
    !h.is_empty() && h.len() <= 253 && h.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'.' || c == b':' || c == b'-')
}

/// one stream, from OPEN to its end. Already registered by the tunnel (its slot counts toward the limit); every exit removes it.
/// Review 972: the destination write runs in its own task, so WINDOW, END and RESET are always handled at once (a destination that
/// stops reading cannot hold the stream's control frames), RESET drops the socket at once, and the idle limit counts both directions.
async fn open(sid: u32, r: serde_json::Value, opts: Opts, out: mpsc::Sender<Message>, mut rx: mpsc::UnboundedReceiver<Cmd>, streams: Streams) {
    let gone = || { if let Ok(mut m) = streams.lock() { m.remove(&sid); } };
    let refuse = |code: &str, msg: &str| { gone(); jframe(t::OPEN_ERR, sid, serde_json::json!({ "code": code, "msg": msg })) };
    let host = r["host"].as_str().unwrap_or("").to_lowercase();
    let port = r["port"].as_u64().filter(|p| *p > 0 && *p < 65536).map(|p| p as u16);
    let Some(port) = port.filter(|_| host_ok(&host)) else {
        let _ = out.send(refuse("protocol", "bad destination")).await;
        return;
    };
    let mut ips: Vec<IpAddr>;
    if r["local"].as_bool() == Some(true) {
        // localhost.vnb (card 1057): this computer's own loopback, only on the ports the person listed; "localhost" is resolved HERE
        if host != "localhost" {
            let _ = out.send(refuse("protocol", "a localhost open names localhost only")).await;
            return;
        }
        if !ok_local_port(port) || !opts.localhost.contains(&port) {
            let _ = out.send(refuse("port_denied", &format!("this computer does not let agents reach localhost port {port}"))).await;
            return;
        }
        ips = vec![IpAddr::V4(Ipv4Addr::LOCALHOST), IpAddr::V6(Ipv6Addr::LOCALHOST)];
    } else {
        if port != 80 && port != 443 {
            let _ = out.send(refuse("port_denied", "this computer carries ports 80 and 443 only")).await;
            return;
        }
        let hub_priv: Vec<Cidr> = r["priv"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().and_then(Cidr::parse)).collect()).unwrap_or_default();
        let bare = host.trim_start_matches('[').trim_end_matches(']').to_string();
        let found: Result<Vec<IpAddr>, ()> = match bare.parse::<IpAddr>() {
            Ok(ip) => Ok(vec![ip]),
            Err(_) => tokio::select! {
                l = tokio::net::lookup_host((host.as_str(), port)) => match l {      // the computer's own resolver: its VPN's DNS
                    Ok(it) => { let mut v: Vec<IpAddr> = Vec::new(); for a in it { if !v.contains(&a.ip()) { v.push(a.ip()); } } Ok(v) }
                    Err(_) => Err(()),
                },
                _ = rx.recv() => { gone(); return; }                                  // the hub gave up while the name resolved
            },
        };
        ips = match found { Ok(v) if !v.is_empty() => v, _ => { let _ = out.send(refuse("dns", "the name could not be resolved on this computer")).await; return; } };
        if let Some(why) = ips.iter().find_map(|ip| allowed(*ip, &hub_priv, opts.lan).err()) {
            let msg = if why == "lan_not_allowed" { "a local-network address this computer does not allow" } else { "an address this connector never reaches" };
            let _ = out.send(refuse(why, msg)).await;
            return;
        }
        ips.truncate(1);
    }
    let to = Duration::from_millis(r["to"].as_u64().unwrap_or(10_000).clamp(1_000, 30_000));
    let dial = async {
        let mut last = None;
        for ip in &ips {
            match TcpStream::connect(SocketAddr::new(*ip, port)).await {
                Ok(s) => return Ok((s, *ip)),
                Err(e) => last = Some(e),
            }
        }
        Err(last.map(|e| e.kind()).unwrap_or(std::io::ErrorKind::Other))
    };
    // anything from the hub before OPEN_OK can only be a cancel (RESET): the dial is dropped, the handshake never completes
    let (sock, ip) = tokio::select! {
        biased;                                                                   // review nit: a queued RESET wins over a dial that is ready in the same turn
        _ = rx.recv() => { gone(); return; }
        d = tokio::time::timeout(to, dial) => match d {
            Ok(Ok(x)) => x,
            Ok(Err(kind)) => {
                let code = if kind == std::io::ErrorKind::ConnectionRefused { "refused" } else { "unreachable" };
                let _ = out.send(refuse(code, "the destination could not be reached from this computer")).await;
                return;
            }
            Err(_) => { let _ = out.send(refuse("timeout_connect", "the destination did not answer")).await; return; }
        },
    };
    if out.send(jframe(t::OPEN_OK, sid, serde_json::json!({ "ip": ip.to_string() }))).await.is_err() {
        gone();
        return;
    }
    let (mut rd, mut wr) = sock.into_split();
    let credit = Arc::new((AtomicI64::new(WINDOW), Notify::new()));
    let born = std::time::Instant::now();
    let seen = Arc::new(std::sync::atomic::AtomicU64::new(0));                    // ms after `born` of the last byte either way
    let idle = { let seen = seen.clone(); move || (born.elapsed().as_millis() as u64).saturating_sub(seen.load(Ordering::Relaxed)) > IDLE.as_millis() as u64 };
    let touch = { let seen = seen.clone(); move || seen.store(born.elapsed().as_millis() as u64, Ordering::Relaxed) };
    // destination -> hub, within the credit the hub gives
    let mut reader = {
        let (c2, out2, idle, touch) = (credit.clone(), out.clone(), idle.clone(), touch.clone());
        tokio::spawn(async move {
            let mut buf = vec![0u8; CHUNK];
            loop {
                while c2.0.load(Ordering::SeqCst) <= 0 {
                    if tokio::time::timeout(Duration::from_secs(30), c2.1.notified()).await.is_err() && idle() { return false; }
                }
                let n = match tokio::time::timeout(Duration::from_secs(30), rd.read(&mut buf)).await {
                    Ok(Ok(0)) => { let _ = out2.send(frame(t::END, sid, &[])).await; return true; }
                    Ok(Ok(n)) => n,
                    Ok(Err(_)) => return false,
                    Err(_) => { if idle() { return false; } continue; }
                };
                touch();
                c2.0.fetch_sub(n as i64, Ordering::SeqCst);
                if out2.send(frame(t::DATA, sid, &buf[..n])).await.is_err() { return false; }
            }
        })
    };
    // hub -> destination, in its own task; credit goes back to the hub only for bytes actually written
    enum W { Data(Vec<u8>), End }
    let (wtx, mut wrx) = mpsc::unbounded_channel::<W>();
    let mut writer = {
        let (out3, touch) = (out.clone(), touch.clone());
        tokio::spawn(async move {
            let mut unacked: u32 = 0;
            while let Some(w) = wrx.recv().await {
                match w {
                    W::Data(b) => {
                        if !matches!(tokio::time::timeout(IDLE, wr.write_all(&b)).await, Ok(Ok(()))) { return false; }
                        touch();
                        unacked += b.len() as u32;
                        if unacked >= ACK_AT {
                            let _ = out3.send(frame(t::WINDOW, sid, &unacked.to_be_bytes())).await;
                            unacked = 0;
                        }
                    }
                    W::End => { let _ = wr.shutdown().await; return true; }
                }
            }
            true
        })
    };
    let (mut reader_done, mut writer_done) = (false, false);
    loop {
        tokio::select! {
            cmd = rx.recv() => match cmd {
                Some(Cmd::Data(b)) => { if wtx.send(W::Data(b)).is_err() { break; } }
                Some(Cmd::Window(n)) => { credit.0.fetch_add(n as i64, Ordering::SeqCst); credit.1.notify_one(); }
                Some(Cmd::End) => { let _ = wtx.send(W::End); }
                Some(Cmd::Reset) | None => { reader.abort(); writer.abort(); gone(); return; }    // the socket halves drop with their tasks
            },
            r = &mut reader, if !reader_done => { reader_done = true; if !matches!(r, Ok(true)) || writer_done { break; } }
            w = &mut writer, if !writer_done => { writer_done = true; if !matches!(w, Ok(true)) || reader_done { break; } }
        }
    }
    reader.abort();
    writer.abort();
    gone();
    let _ = out.send(jframe(t::RESET, sid, serde_json::json!({ "code": "closed" }))).await;
}
