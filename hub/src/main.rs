use anyhow::{bail, Context, Result};
use motionstage::discovery::{register, Advert};
use motionstage::{hub::Hub, identity::Identity, net};
use serde_json::json;
use std::path::PathBuf;
use std::sync::Mutex;
use tokio::io::AsyncReadExt;

const HELP: &str = "\
motionstage: the MotionStage hub

Usage: motionstage [options]
  --name <text>      stage name shown on devices (default: this computer)
  --port <n>         device port, QUIC over UDP (default 7788, or any free one)
  --data-dir <path>  identity and pairings
  --takes <path>     where takes are saved until the host picks a folder
  --open             let anyone on the network join without a pairing code
  --no-discovery     do not advertise over Bonjour
  --utc-offset <s>   seconds local time is ahead of UTC, for timecode (default 0)
  --child            exit when standard input closes (used by DCC add-ons)

Prints one line of JSON on standard output when it is ready. `page` in it opens the hub
page in a browser on this computer.";

fn data_dir() -> PathBuf {
    let home = || PathBuf::from(std::env::var_os("HOME").or(std::env::var_os("USERPROFILE")).unwrap_or_default());
    if cfg!(target_os = "macos") {
        home().join("Library/Application Support/MotionStage")
    } else if cfg!(windows) {
        std::env::var_os("APPDATA").map_or_else(home, PathBuf::from).join("MotionStage")
    } else {
        std::env::var_os("XDG_DATA_HOME").map_or_else(|| home().join(".local/share"), PathBuf::from).join("motionstage")
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    let (mut name, mut port, mut data, mut takes) = (None, 7788u16, data_dir(), None);
    let (mut open, mut discovery, mut child, mut utc_offset) = (false, true, false, 0i64);
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        let mut value = || args.next().with_context(|| format!("{a} needs a value"));
        match a.as_str() {
            "--name" => name = Some(value()?),
            "--port" => port = value()?.parse().context("--port must be a number")?,
            "--data-dir" => data = value()?.into(),
            "--takes" => takes = Some(PathBuf::from(value()?)),
            "--utc-offset" => utc_offset = value()?.parse().context("--utc-offset must be a number")?,
            "--open" => open = true,
            "--no-discovery" => discovery = false,
            "--child" => child = true,
            "-h" | "--help" => {
                println!("{HELP}");
                return Ok(());
            }
            "--version" => {
                println!("motionstage {}", env!("CARGO_PKG_VERSION"));
                return Ok(());
            }
            _ => bail!("unknown option {a}\n\n{HELP}"),
        }
    }
    let name = name.unwrap_or_else(|| "MotionStage".into());
    let identity = Identity::load(data.clone(), open)?;
    let hub = Hub::new(name.clone(), identity, takes.unwrap_or_else(|| data.join("takes")), utc_offset);
    let net = net::start(hub.clone(), port).await?;

    if discovery {
        let ad = Advert { id: hub.identity.id.clone(), fp: hub.identity.fingerprint.clone(), port: net.port };
        let current = Mutex::new((None, (String::new(), String::new())));
        let publish = move |name: &str, host: &str| {
            let mut c = current.lock().unwrap();
            let want = (name.to_string(), host.to_string());
            if c.0.is_some() && c.1 == want {
                return;
            }
            c.0 = None;
            match register(&ad, name, host) {
                Ok(r) => *c = (Some(r), want),
                Err(e) => eprintln!("motionstage: devices must use the QR code or address: {e}"),
            }
        };
        publish(&name, "");
        *hub.on_name.lock().unwrap() = Some(Box::new(publish));
    }

    println!("{}", json!({"ready": true, "port": net.port, "host_port": net.host_port, "key": hub.identity.host_key,
        "hub": hub.identity.id, "fp": hub.identity.fingerprint, "page": hub.identity.page(), "version": env!("CARGO_PKG_VERSION")}));

    let parent_gone = async {
        if child {
            let mut b = [0u8; 64];
            while matches!(tokio::io::stdin().read(&mut b).await, Ok(n) if n > 0) {}
        } else {
            std::future::pending::<()>().await;
        }
    };
    #[cfg(unix)]
    let terminated = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut s) => { s.recv().await; }
            Err(_) => std::future::pending().await,
        }
    };
    #[cfg(not(unix))]
    let terminated = std::future::pending::<()>();
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {}
        _ = parent_gone => {}
        _ = terminated => {}
        // Give the page a moment to read why.
        _ = hub.quit.notified() => tokio::time::sleep(std::time::Duration::from_millis(150)).await,
    }
    hub.shutdown();
    net.close().await;
    // Dropping the registration takes the name off the network.
    *hub.on_name.lock().unwrap() = None;
    std::process::exit(0);
}
