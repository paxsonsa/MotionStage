//! Sockets: one QUIC port for devices, loopback TCP for the host.
use anyhow::{Context, Result};
use bytes::Bytes;
use quinn::{congestion::CubicConfig, Connection, Endpoint, EndpointConfig, SendStream, ServerConfig, TransportConfig};
use serde_json::{json, Value};
use socket2::{Domain, Socket, Type};
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, UdpSocket};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio::task::JoinSet;
use tokio::time::timeout;

use crate::hub::{Fail, Hub, Role};
use crate::outbox::{Frame, Outbox};
use crate::video::Raw;
use crate::web;
use crate::wire::{self, PoseSample};

/// A device pings every second, so this is five lost in a row.
const DEVICE_SILENCE: Duration = Duration::from_secs(5);
/// A DCC can freeze for a while when it loads a scene.
const HOST_SILENCE: Duration = Duration::from_secs(10);
const GOODBYE: Duration = Duration::from_secs(2);
const MAX_CONNECTIONS: usize = 64;
/// How long a device without a code may wait for somebody to let it in.
const PATIENCE: Duration = Duration::from_secs(300);

pub struct Net {
    hub: Arc<Hub>,
    quic: Endpoint,
    pub port: u16,
    pub host_port: u16,
}

/// Dual stack where the system has IPv6, plain IPv4 where it does not.
fn bind(port: u16) -> std::io::Result<UdpSocket> {
    let go = |v6: bool| {
        let s = Socket::new(if v6 { Domain::IPV6 } else { Domain::IPV4 }, Type::DGRAM, None)?;
        let addr: SocketAddr = if v6 {
            s.set_only_v6(false)?;
            (Ipv6Addr::UNSPECIFIED, port).into()
        } else {
            (Ipv4Addr::UNSPECIFIED, port).into()
        };
        s.set_nonblocking(true)?;
        s.bind(&addr.into())?;
        // A keyframe is a burst. Best effort, the system may cap these.
        let _ = s.set_send_buffer_size(2 << 20);
        let _ = s.set_recv_buffer_size(2 << 20);
        Ok(s.into())
    };
    go(true).or_else(|e: std::io::Error| match e.kind() {
        // Windows would let us have the IPv4 half of a port whose other half belongs to another hub.
        std::io::ErrorKind::AddrInUse => Err(e),
        _ => go(false),
    })
}

fn server_config(hub: &Hub) -> Result<ServerConfig> {
    let cert = rustls::pki_types::CertificateDer::from(hub.identity.cert.clone());
    let key = rustls::pki_types::PrivatePkcs8KeyDer::from(hub.identity.key.clone());
    // The default provider needs cmake and a C toolchain. LAN sessions do not need post-quantum keys.
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let mut tls = rustls::ServerConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .with_no_client_auth()
        .with_single_cert(vec![cert], key.into())?;
    tls.alpn_protocols = vec![wire::ALPN.to_vec()];

    let mut cubic = CubicConfig::default();
    // The first picture is a whole keyframe. Do not trickle it out over many round trips.
    cubic.initial_window(128 << 10);
    let mut t = TransportConfig::default();
    t.max_idle_timeout(Some(DEVICE_SILENCE.try_into()?))
        .max_concurrent_bidi_streams(4u32.into())
        .max_concurrent_uni_streams(4u32.into())
        .stream_receive_window((2 * wire::MAX_DEVICE_FRAME as u32).into())
        .receive_window((4 * wire::MAX_DEVICE_FRAME as u32).into())
        .datagram_receive_buffer_size(Some(16 << 10))
        .datagram_send_buffer_size(16 << 10)
        .congestion_controller_factory(Arc::new(cubic));
    let mut cfg = ServerConfig::with_crypto(Arc::new(quinn::crypto::rustls::QuicServerConfig::try_from(tls)?));
    cfg.transport_config(Arc::new(t));
    Ok(cfg)
}

pub async fn start(hub: Arc<Hub>, port: u16) -> Result<Arc<Net>> {
    // The port is taken when another hub runs. Bonjour and the QR code carry the real one.
    let udp = bind(port).or_else(|_| bind(0)).context("no free network port")?;
    let quic = Endpoint::new(EndpointConfig::default(), Some(server_config(&hub)?), udp, Arc::new(quinn::TokioRuntime))?;
    let port = quic.local_addr()?.port();
    let local = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
    hub.identity.port.store(port, Ordering::Relaxed);
    web::start(hub.clone(), port).await?;

    let net = Arc::new(Net { hub: hub.clone(), quic, port, host_port: local.local_addr()?.port() });
    tokio::spawn(hub.clone().run_flush());
    tokio::spawn(hub.run_engine());
    let n = net.clone();
    tokio::spawn(async move {
        loop {
            let Ok((s, _)) = local.accept().await else { continue };
            tokio::spawn(n.clone().serve_host(s));
        }
    });
    let n = net.clone();
    tokio::spawn(async move {
        while let Some(incoming) = n.quic.accept().await {
            if n.quic.open_connections() >= MAX_CONNECTIONS {
                incoming.refuse();
                continue;
            }
            let n = n.clone();
            tokio::spawn(async move {
                if let Ok(Ok(c)) = timeout(DEVICE_SILENCE, incoming).await {
                    n.serve_device(c).await;
                }
            });
        }
    });
    Ok(net)
}

type Message = (u8, Vec<u8>);

async fn read_frame<R: AsyncRead + Unpin>(r: &mut R, max: usize) -> Result<Message> {
    let n = r.read_u32().await? as usize;
    anyhow::ensure!((1..=max).contains(&n), "bad frame length {n}");
    let kind = r.read_u8().await?;
    let mut body = Vec::with_capacity(n - 1);
    r.take(n as u64 - 1).read_to_end(&mut body).await?;
    anyhow::ensure!(body.len() == n - 1, "connection closed mid-frame");
    Ok((kind, body))
}

impl Net {
    /// Tell devices we are leaving. UDP has nobody else to do it for us.
    pub async fn close(&self) {
        self.quic.close(0u32.into(), b"The stage was stopped");
        let _ = timeout(Duration::from_millis(300), self.quic.wait_idle()).await;
    }

    async fn serve_host(self: Arc<Self>, s: TcpStream) {
        let _ = s.set_nodelay(true);
        let (mut r, mut w) = s.into_split();
        let out = Arc::new(Outbox::default());
        let o = out.clone();
        let writer = tokio::spawn(async move {
            while let Some(b) = o.next().await {
                let mut bytes = Vec::with_capacity(b.control.len() + b.poses.len() * 49);
                for p in &b.poses {
                    bytes.extend_from_slice(&wire::frame(wire::POSE, p));
                }
                bytes.extend_from_slice(&b.control);
                if w.write_all(&bytes).await.is_err() {
                    break;
                }
            }
            let _ = w.shutdown().await;
        });
        let abort = writer.abort_handle();
        if let Ok(Ok(hello)) = timeout(HOST_SILENCE, read_frame(&mut r, wire::MAX_DEVICE_FRAME)).await {
            self.session(hello, &mut r, &out, None).await;
        }
        out.close();
        // Let the goodbye drain, but never wait on a dead peer.
        if timeout(GOODBYE, writer).await.is_err() {
            abort.abort();
        }
        // Closing a socket with something unread in it resets it, and the host would never see why it was refused.
        let _ = timeout(GOODBYE, tokio::io::copy(&mut r, &mut tokio::io::sink())).await;
    }

    async fn serve_device(self: Arc<Self>, c: Connection) {
        // Control is the stream that says hello. Apple's QUIC opens an empty one first.
        // Dropping the others would close them, so they stay in here until the device leaves.
        let (tx, mut rx) = mpsc::channel(1);
        let mut streams = JoinSet::new();
        let (control, mut r, hello) = loop {
            tokio::select! {
                s = c.accept_bi() => {
                    let Ok((s, mut r)) = s else { return };
                    let tx = tx.clone();
                    streams.spawn(async move {
                        if let Ok(f) = read_frame(&mut r, wire::MAX_DEVICE_FRAME).await {
                            let _ = tx.send((s, r, f)).await;
                        }
                    });
                }
                Some(first) = rx.recv() => break first,
                _ = tokio::time::sleep(DEVICE_SILENCE) => return,
            }
        };
        let out = Arc::new(Outbox::default());
        let writer = tokio::spawn(write_device(c.clone(), control, out.clone()));
        self.session(hello, &mut r, &out, Some(&c)).await;
        let _ = timeout(GOODBYE, writer).await;
        // Closing discards data in flight, so let the device hang up once it has read our answer.
        let _ = timeout(GOODBYE, c.closed()).await;
        c.close(0u32.into(), b"");
    }

    /// Everything from hello to the last message. The outbox is closed on return.
    async fn session<R: AsyncRead + Unpin>(self: &Arc<Self>, hello: Message, r: &mut R, out: &Arc<Outbox>, device: Option<&Connection>) {
        if let Err(Fail(code, m)) = self.talk(hello, r, out, device).await {
            out.control(wire::json(&json!({"t": "denied", "code": code, "message": m})));
        }
        out.close();
    }

    async fn talk<R: AsyncRead + Unpin>(self: &Arc<Self>, hello: Message, r: &mut R, out: &Arc<Outbox>, device: Option<&Connection>) -> Result<(), Fail> {
        let host = device.is_none();
        let (silence, max) = if host { (HOST_SILENCE, wire::MAX_FRAME) } else { (DEVICE_SILENCE, wire::MAX_DEVICE_FRAME) };
        let hello: Value = match hello {
            (wire::JSON, b) => serde_json::from_slice(&b).unwrap_or_default(),
            _ => Value::Null,
        };
        if hello["t"] != "hello" {
            return Err(Fail("bad_request", "Expected hello".into()));
        }
        if hello["msp"] != 3 {
            return Err(Fail("version", "This stage speaks MotionStage Protocol 3. Update the app or the add-on.".into()));
        }
        if hello["role"] != if host { "host" } else { "device" } {
            return Err(Fail("bad_request", "Devices connect over QUIC, hosts over the local TCP port".into()));
        }
        let id = hello["id"].as_str().unwrap_or("").to_string();
        if !(8..=64).contains(&id.len()) || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
            return Err(Fail("bad_request", "`id` must be 8 to 64 letters, digits or dashes".into()));
        }
        let token = match self.hub.identity.admit(&hello, &id, host) {
            Ok(t) => t,
            Err(e) if e.0 == "pairing" && hello["ask"] == true && hello["code"].is_null() => {
                let name = hello["name"].as_str().unwrap_or("");
                if !self.wait(&id, name, r, out).await {
                    return Err(Fail("pairing", "Nobody let this device in. Enter the pairing code".into()));
                }
                Some(self.hub.identity.pair(&id, name))
            }
            Err(e) => {
                tokio::time::sleep(Duration::from_millis(700)).await;
                return Err(e);
            }
        };
        let extra = token.map_or(json!({}), |t| json!({"token": t}));
        let role = if host { Role::Host } else { Role::Device };
        let epoch = self.hub.join(&id, &hello, role, out.clone(), extra)?;
        let datagrams = device.map(|c| {
            let (c, hub, id) = (c.clone(), self.hub.clone(), id.clone());
            tokio::spawn(async move {
                while let Ok(d) = c.read_datagram().await {
                    if let Some((&wire::POSE, body)) = d.split_first() {
                        if let Some(s) = PoseSample::decode(body) {
                            hub.pose(&id, s);
                        }
                    }
                }
            })
        });
        while let Ok(Ok((kind, body))) = timeout(silence, read_frame(r, max)).await {
            match kind {
                wire::JSON => match serde_json::from_slice(&body) {
                    Ok(m) => {
                        // Devices ping every second, so this keeps up.
                        if let Some(c) = device {
                            self.hub.round_trip(&id, c.rtt());
                        }
                        self.hub.message(&id, epoch, &m);
                    }
                    Err(_) => break,
                },
                wire::POSE => {
                    if let Some(s) = PoseSample::decode(&body) {
                        self.hub.pose(&id, s);
                    }
                }
                wire::PIXELS if host => {
                    if let Some(raw) = Raw::new(body) {
                        self.hub.pixels(&id, raw);
                    }
                }
                _ => {}
            }
        }
        if let Some(d) = datagrams {
            d.abort();
        }
        self.hub.leave(&id, epoch);
        Ok(())
    }
}

impl Net {
    /// A device without a code waits here until somebody at the hub page answers. True means come in.
    async fn wait<R: AsyncRead + Unpin>(&self, id: &str, name: &str, r: &mut R, out: &Outbox) -> bool {
        let Some(mut answer) = self.hub.knock(id, name) else { return false };
        let end = tokio::time::Instant::now() + PATIENCE;
        // A frame that is half read has to be finished, so this future lives on from one round to the next.
        let mut reading = Box::pin(read_frame(r, wire::MAX_DEVICE_FRAME));
        while tokio::time::Instant::now() < end {
            out.control(wire::json(&json!({"t": "waiting"})));
            tokio::select! {
                a = &mut answer => {
                    let yes = a.unwrap_or(false);
                    // The next ping completes it.
                    return yes && matches!(timeout(DEVICE_SILENCE, reading).await, Ok(Ok(_)));
                }
                f = &mut reading => {
                    if f.is_err() {
                        return false; // it left, or came back with a code
                    }
                    drop(reading);
                    reading = Box::pin(read_frame(r, wire::MAX_DEVICE_FRAME));
                }
                _ = tokio::time::sleep(Duration::from_secs(1)) => {}
            }
        }
        false
    }
}

async fn write_device(c: Connection, mut control: SendStream, out: Arc<Outbox>) {
    let _ = control.set_priority(1); // pictures use 0 and below
    while let Some(b) = out.next().await {
        for p in &b.poses {
            let _ = c.send_datagram([&[wire::POSE], &p[..]].concat().into());
        }
        if !b.control.is_empty() && control.write_chunk(b.control).await.is_err() {
            break;
        }
        for f in b.video {
            tokio::spawn(send_frame(c.clone(), f, out.clone()));
        }
    }
    let _ = control.finish();
}

/// One picture, one stream. A lost packet delays this picture and nothing else on the connection.
async fn send_frame(c: Connection, f: Frame, out: Arc<Outbox>) {
    let work = async {
        let mut s = tokio::select! {
            s = c.open_uni() => s.ok()?,
            _ = f.cancel.notified() => return None,
        };
        let _ = s.set_priority(f.priority);
        let mut head = vec![wire::VIDEO];
        head.extend(f.seq.to_be_bytes());
        let mut parts = [Bytes::from(head), f.body.clone()];
        let sent = tokio::select! {
            _ = async {
                s.write_all_chunks(&mut parts).await.ok()?;
                s.finish().ok()?;
                // Resolves once the device has acknowledged all of it.
                s.stopped().await.ok()
            } => true,
            _ = f.cancel.notified() => false,
        };
        if !sent {
            let _ = s.reset(0u32.into());
        }
        Some(())
    };
    work.await;
    out.arrived(f.handle, f.seq, c.rtt());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_hubs_never_share_a_port() {
        let first = bind(0).unwrap();
        let port = first.local_addr().unwrap().port();
        assert_eq!(bind(port).unwrap_err().kind(), std::io::ErrorKind::AddrInUse);
        drop(first);
        bind(port).unwrap();
    }
}
