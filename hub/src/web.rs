//! The hub page: a small web server for browsers on this computer.
//!
//! It only listens on the loopback address. That keeps the network out, but other programs, other people
//! logged in here and any web site in the same browser can still reach it. So everything but the page's own
//! files needs the key from the link, and requests that came by way of another site are refused.
use anyhow::Result;
use base64::{engine::general_purpose::STANDARD, Engine};
use ring::digest::{digest, SHA1_FOR_LEGACY_USE_ONLY};
use serde_json::{json, Value};
use std::io::{Read, Seek, SeekFrom};
use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};
use tokio::net::{TcpListener, TcpStream};
use tokio::time::timeout;

use crate::hub::{Fail, Hub, Role};
use crate::identity::random_id;
use crate::outbox::{Batch, Outbox};
use crate::wire;

const MAX_HEAD: usize = 16 << 10;
const MAX_MESSAGE: usize = 1 << 20;
/// Movies go out in pieces of this size at most. The page asks for the next one.
const PIECE: u64 = 8 << 20;
const IDLE: Duration = Duration::from_secs(60);
/// The browser answers these by itself, even for a tab in the background.
const PING_EVERY: Duration = Duration::from_secs(2);
const SILENCE: Duration = Duration::from_secs(10);

macro_rules! files {
    ($($path:literal $kind:literal $file:literal),* $(,)?) => {
        /// Address, type, name in `web/`, and the file itself.
        const FILES: &[(&str, &str, &str, &[u8])] = &[$(($path, $kind, $file, include_bytes!(concat!("../web/", $file)))),*];
    };
}
files! {
    "/" "text/html; charset=utf-8" "index.html",
    "/room" "text/html; charset=utf-8" "index.html",
    "/hub.css" "text/css; charset=utf-8" "hub.css",
    "/icons.js" "text/javascript; charset=utf-8" "icons.js",
    "/link.js" "text/javascript; charset=utf-8" "link.js",
    "/pictures.js" "text/javascript; charset=utf-8" "pictures.js",
    "/stage.js" "text/javascript; charset=utf-8" "stage.js",
    "/view.js" "text/javascript; charset=utf-8" "view.js",
    "/hub.js" "text/javascript; charset=utf-8" "hub.js",
    "/icon.svg" "image/svg+xml" "icon.svg",
}

/// Returns the port. It is the devices' port number if that is free, so there is one number to remember.
pub async fn start(hub: Arc<Hub>, port: u16) -> Result<u16> {
    let l = match TcpListener::bind((Ipv4Addr::LOCALHOST, port)).await {
        Ok(l) => l,
        Err(_) => TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?,
    };
    let port = l.local_addr()?.port();
    hub.identity.page_port.store(port, Ordering::Relaxed);
    tokio::spawn(async move {
        loop {
            let Ok((s, _)) = l.accept().await else { continue };
            let hub = hub.clone();
            tokio::spawn(async move {
                let _ = serve(hub, s, port).await;
            });
        }
    });
    Ok(port)
}

struct Request {
    method: String,
    path: String,
    headers: Vec<(String, String)>,
}

impl Request {
    async fn read(r: &mut BufReader<OwnedReadHalf>) -> Option<Self> {
        let mut head = vec![];
        loop {
            let n = (&mut *r).take((MAX_HEAD - head.len()) as u64).read_until(b'\n', &mut head).await.ok()?;
            if n == 0 {
                return None; // closed, or far too long
            }
            if head.ends_with(b"\r\n\r\n") {
                break;
            }
        }
        let text = String::from_utf8(head).ok()?;
        let mut lines = text.split("\r\n");
        let mut first = lines.next()?.split(' ');
        let (method, target) = (first.next()?.to_string(), first.next()?);
        let headers = lines.filter_map(|l| l.split_once(':')).map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string())).collect();
        Some(Self { method, path: target.split('?').next()?.to_string(), headers })
    }

    fn header(&self, name: &str) -> &str {
        self.headers.iter().find(|h| h.0 == name).map_or("", |h| &h.1)
    }

    /// Was this address typed or linked for us? A page of another site can point a name of its own at
    /// this computer, but then the browser says so here.
    fn is_ours(&self, port: u16) -> bool {
        let ours = |h: &str| h == format!("127.0.0.1:{port}") || h == format!("localhost:{port}");
        let origin = self.header("origin");
        ours(self.header("host")) && (origin.is_empty() || origin.strip_prefix("http://").is_some_and(ours))
    }

    /// `bytes=<first>-<last>` or `bytes=<first>-`
    fn range(&self) -> Option<(u64, Option<u64>)> {
        let (a, b) = self.header("range").strip_prefix("bytes=")?.split_once('-')?;
        Some((a.parse().ok()?, if b.is_empty() { None } else { Some(b.parse().ok()?) }))
    }
}

async fn answer(w: &mut OwnedWriteHalf, status: &str, more: &[(&str, String)], body: &[u8]) -> std::io::Result<()> {
    let mut head = format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\nX-Content-Type-Options: nosniff\r\nCross-Origin-Resource-Policy: same-origin\r\n", body.len());
    for (k, v) in more {
        head += &format!("{k}: {v}\r\n");
    }
    head += "\r\n";
    w.write_all(head.as_bytes()).await?;
    w.write_all(body).await
}

async fn serve(hub: Arc<Hub>, s: TcpStream, port: u16) -> std::io::Result<()> {
    s.set_nodelay(true)?;
    let (r, mut w) = s.into_split();
    let mut r = BufReader::new(r);
    while let Ok(Some(q)) = timeout(IDLE, Request::read(&mut r)).await {
        if !q.is_ours(port) {
            return answer(&mut w, "403 Forbidden", &[("Connection", "close".into())], b"").await;
        }
        if q.method != "GET" {
            return answer(&mut w, "405 Method Not Allowed", &[("Connection", "close".into())], b"").await;
        }
        if q.path == "/link" {
            // A browser always names the page that opens a socket. Without a name it is not our page.
            let nonce = q.header("sec-websocket-key");
            if nonce.is_empty() || q.header("origin").is_empty() || !q.header("upgrade").eq_ignore_ascii_case("websocket") {
                return answer(&mut w, "400 Bad Request", &[("Connection", "close".into())], b"").await;
            }
            let sum = digest(&SHA1_FOR_LEGACY_USE_ONLY, format!("{nonce}258EAFA5-E914-47DA-95CA-C5AB0DC85B11").as_bytes());
            w.write_all(format!("HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {}\r\n\r\n",
                                STANDARD.encode(sum)).as_bytes()).await?;
            desk(hub, r, w).await;
            return Ok(());
        }
        if let Some((_, kind, name, body)) = FILES.iter().find(|f| f.0 == q.path) {
            // For working on the page without building the hub each time.
            let fresh = std::env::var_os("MOTIONSTAGE_WEB").and_then(|d| std::fs::read(PathBuf::from(d).join(name)).ok());
            let policy = format!("default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; \
                                  connect-src 'self' ws://127.0.0.1:{port} ws://localhost:{port}; frame-ancestors 'none'; base-uri 'none'; form-action 'none'");
            let head = [("Content-Type", kind.to_string()), ("Cache-Control", "no-cache".into()), ("Content-Security-Policy", policy),
                        ("Referrer-Policy", "no-referrer".into())];
            answer(&mut w, "200 OK", &head, fresh.as_deref().unwrap_or(body)).await?;
            continue;
        }
        let private = [("Content-Type", "application/octet-stream".to_string()), ("Cache-Control", "no-store".into())];
        if !q.header("authorization").strip_prefix("Bearer ").is_some_and(|k| hub.identity.opens_page(k)) {
            answer(&mut w, "404 Not Found", &private, b"").await?;
            continue;
        }
        let parts: Vec<&str> = q.path.split('/').skip(1).collect();
        match parts[..] {
            ["pic", take] => match hub.thumb(take) {
                Some(b) => answer(&mut w, "200 OK", &private, &b).await?,
                None => answer(&mut w, "404 Not Found", &private, b"").await?,
            },
            ["film", take, n] => {
                let path = n.parse().ok().and_then(|n| hub.film(take, n));
                let range = q.range();
                let piece = tokio::task::spawn_blocking(move || read_piece(&path?, range?)).await.ok().flatten();
                match piece {
                    Some((from, all, b)) => {
                        let range = ("Content-Range", format!("bytes {from}-{}/{all}", from + b.len() as u64 - 1));
                        answer(&mut w, "206 Partial Content", &[&private[..], &[range]].concat(), &b).await?;
                    }
                    None => answer(&mut w, "404 Not Found", &private, b"").await?,
                }
            }
            _ => answer(&mut w, "404 Not Found", &private, b"").await?,
        }
    }
    Ok(())
}

/// Where the piece starts, how long the file is, and the bytes.
fn read_piece(path: &std::path::Path, (from, to): (u64, Option<u64>)) -> Option<(u64, u64, Vec<u8>)> {
    let mut f = std::fs::File::open(path).ok()?;
    let all = f.metadata().ok()?.len();
    let to = to.map_or(all, |t| t.saturating_add(1)).min(all).min(from.saturating_add(PIECE));
    if from >= to {
        return None;
    }
    f.seek(SeekFrom::Start(from)).ok()?;
    let mut b = Vec::with_capacity((to - from) as usize);
    f.take(to - from).read_to_end(&mut b).ok()?;
    (!b.is_empty()).then_some((from, all, b))
}

// ---- the page's connection ---------------------------------------------

const TEXT: u8 = 1;
const BINARY: u8 = 2;
const CLOSE: u8 = 8;
const PING: u8 = 9;

fn head(op: u8, len: usize) -> Vec<u8> {
    let mut h = vec![0x80 | op];
    match len {
        0..126 => h.push(len as u8),
        126..=0xffff => {
            h.push(126);
            h.extend((len as u16).to_be_bytes());
        }
        _ => {
            h.push(127);
            h.extend((len as u64).to_be_bytes());
        }
    }
    h
}

/// The next whole message. Control frames count as signs of life and are otherwise ignored.
async fn message(r: &mut BufReader<OwnedReadHalf>) -> Option<Vec<u8>> {
    let mut all = vec![];
    loop {
        let (a, b) = (r.read_u8().await.ok()?, r.read_u8().await.ok()?);
        let n = match b & 0x7f {
            126 => r.read_u16().await.ok()? as usize,
            127 => usize::try_from(r.read_u64().await.ok()?).ok()?,
            n => n as usize,
        };
        let op = a & 15;
        // Browsers always mask. Whatever does not is something else.
        if b & 0x80 == 0 || op == CLOSE || all.len().checked_add(n)? > MAX_MESSAGE {
            return None;
        }
        let mut mask = [0; 4];
        r.read_exact(&mut mask).await.ok()?;
        let mut body = vec![0; n];
        r.read_exact(&mut body).await.ok()?;
        if op > CLOSE {
            // An answer to a ping. It may come between two parts of a message.
            if all.is_empty() {
                return Some(all);
            }
            continue;
        }
        all.extend(body.iter().enumerate().map(|(i, v)| v ^ mask[i % 4]));
        if a & 0x80 != 0 {
            return Some(all);
        }
    }
}

async fn write(w: &mut OwnedWriteHalf, b: Batch, out: &Outbox) -> std::io::Result<()> {
    let mut small = vec![];
    // The outbox frames messages for a plain stream. Here every message is a frame already.
    let mut rest = &b.control[..];
    while rest.len() > 5 {
        let n = u32::from_be_bytes(rest[..4].try_into().unwrap()) as usize;
        small.extend(head(TEXT, n - 1));
        small.extend(&rest[5..4 + n]);
        rest = &rest[4 + n..];
    }
    for p in &b.poses {
        small.extend(head(BINARY, 1 + p.len()));
        small.push(wire::POSE);
        small.extend(p);
    }
    w.write_all(&small).await?;
    for f in b.video {
        let mut h = head(BINARY, 5 + f.body.len());
        h.push(wire::VIDEO);
        h.extend(f.seq.to_be_bytes());
        w.write_all(&h).await?;
        w.write_all(&f.body).await?;
        out.arrived(f.handle, f.seq, Duration::ZERO);
    }
    Ok(())
}

async fn desk(hub: Arc<Hub>, mut r: BufReader<OwnedReadHalf>, mut w: OwnedWriteHalf) {
    let out = Arc::new(Outbox::default());
    let o = out.clone();
    let writer = tokio::spawn(async move {
        let mut ping = tokio::time::interval(PING_EVERY);
        loop {
            let r = tokio::select! {
                b = o.next() => match b {
                    Some(b) => write(&mut w, b, &o).await,
                    None => break,
                },
                _ = ping.tick() => w.write_all(&head(PING, 0)).await,
            };
            if r.is_err() {
                break;
            }
        }
        let _ = w.write_all(&head(CLOSE, 0)).await;
        let _ = w.shutdown().await;
    });
    let abort = writer.abort_handle();
    // A browser may answer the first ping before it says hello.
    let first = async {
        loop {
            match message(&mut r).await {
                Some(b) if b.is_empty() => {}
                b => break b.unwrap_or_default(),
            }
        }
    };
    let hello: Value = timeout(SILENCE, first).await.ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let known = hello["t"] == "hello" && hello["role"] == "desk" && hello["key"].as_str().is_some_and(|k| hub.identity.opens_page(k));
    if known {
        let id = format!("desk-{}", random_id());
        if let Ok(epoch) = hub.join(&id, &hello, Role::Desk, out.clone(), json!({})) {
            while let Ok(Some(b)) = timeout(SILENCE, message(&mut r)).await {
                if let Ok(m) = serde_json::from_slice::<Value>(&b) {
                    hub.message(&id, epoch, &m);
                }
            }
            hub.leave(&id, epoch);
        }
    } else {
        tokio::time::sleep(Duration::from_millis(500)).await;
        let Fail(code, m) = Fail("key", "Open this page from your 3D software".into());
        out.control(wire::json(&json!({"t": "denied", "code": code, "message": m})));
    }
    out.close();
    if timeout(Duration::from_secs(2), writer).await.is_err() {
        abort.abort();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(headers: &[(&str, &str)]) -> Request {
        Request { method: "GET".into(), path: "/".into(), headers: headers.iter().map(|h| (h.0.into(), h.1.into())).collect() }
    }

    #[test]
    fn other_sites_are_kept_out() {
        assert!(request(&[("host", "127.0.0.1:7788")]).is_ours(7788));
        assert!(request(&[("host", "localhost:7788"), ("origin", "http://localhost:7788")]).is_ours(7788));
        for bad in [&[("host", "evil.example:7788")][..], &[("host", "127.0.0.1:80")], &[], &[("host", "127.0.0.1:7788"), ("origin", "https://evil.example")],
                    &[("host", "127.0.0.1:7788"), ("origin", "null")], &[("host", "127.0.0.1:7788"), ("origin", "http://127.0.0.1:77881")]] {
            assert!(!request(bad).is_ours(7788), "{bad:?}");
        }
    }

    #[test]
    fn ranges_and_pieces() {
        let path = std::env::temp_dir().join(format!("msweb-{}", random_id()));
        std::fs::write(&path, b"0123456789").unwrap();
        assert_eq!(request(&[("range", "bytes=2-4")]).range(), Some((2, Some(4))));
        assert_eq!(request(&[("range", "bytes=-4")]).range(), None);
        assert_eq!(read_piece(&path, (2, Some(4))), Some((2, 10, b"234".to_vec())));
        assert_eq!(read_piece(&path, (7, None)), Some((7, 10, b"789".to_vec())));
        assert_eq!(read_piece(&path, (0, Some(u64::MAX))).unwrap().2.len(), 10);
        assert_eq!(read_piece(&path, (10, None)), None);
        std::fs::remove_file(path).unwrap();
    }
}
