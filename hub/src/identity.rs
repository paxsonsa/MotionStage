//! Who the hub is, who may connect, how devices pair, and settings that outlive a run.
use anyhow::{Context, Result};
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use ring::digest::{digest, SHA256};
use ring::rand::{SecureRandom, SystemRandom};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::net::UdpSocket;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::{Mutex, MutexGuard};

use crate::hub::Fail;

pub fn random<const N: usize>() -> [u8; N] {
    let mut b = [0; N];
    SystemRandom::new().fill(&mut b).expect("system randomness");
    b
}

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn random_id() -> String {
    hex(&random::<8>())
}

fn sha(b: &[u8]) -> String {
    hex(digest(&SHA256, b).as_ref())
}

fn new_code() -> String {
    format!("{:06}", u32::from_be_bytes(random()) % 1_000_000)
}

/// Comparison time does not depend on where the strings differ.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0, |d, (x, y)| d | (x ^ y)) == 0
}

#[derive(Clone, Serialize, Deserialize)]
struct Paired {
    id: String,
    name: String,
    hash: String,
}

/// What somebody chose on the hub page.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Instead of the name of the open file.
    pub name: Option<String>,
    /// Anyone who can reach the port may join.
    pub open: bool,
    /// How large pictures to devices may be: 0 as asked, 1 smaller, 2 smallest.
    pub picture: u8,
}

pub struct Identity {
    pub id: String,
    pub cert: Vec<u8>,
    pub key: Vec<u8>,
    pub fingerprint: String,
    pub host_key: String,
    /// Opens the hub page. Stays the same, so the page keeps working after a restart.
    pub page_key: String,
    pub port: AtomicU16,
    pub page_port: AtomicU16,
    dir: PathBuf,
    code: Mutex<(String, u32)>,
    paired: Mutex<Vec<Paired>>,
    settings: Mutex<Settings>,
}

fn write_private(path: &Path, b: &[u8]) -> Result<()> {
    std::fs::write(path, b).with_context(|| format!("cannot write {}", path.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

impl Identity {
    pub fn load(dir: PathBuf, open: bool) -> Result<Self> {
        std::fs::create_dir_all(&dir).with_context(|| format!("cannot create {}", dir.display()))?;
        let read = |n: &str| std::fs::read(dir.join(n)).ok();
        let (id, cert, key) = match (read("id"), read("cert.der"), read("key.der")) {
            (Some(i), Some(c), Some(k)) => (String::from_utf8_lossy(&i).trim().to_string(), c, k),
            _ => {
                let id = random_id();
                let c = rcgen::generate_simple_self_signed(vec!["motionstage.local".into()])?;
                let (cert, key) = (c.cert.der().to_vec(), c.key_pair.serialize_der());
                write_private(&dir.join("key.der"), &key)?;
                write_private(&dir.join("cert.der"), &cert)?;
                write_private(&dir.join("id"), id.as_bytes())?;
                (id, cert, key)
            }
        };
        let paired = read("paired.json").and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let mut settings: Settings = read("settings.json").and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        settings.open |= open;
        let page_key = match read("page.key").and_then(|b| String::from_utf8(b).ok()).filter(|k| k.len() == 32) {
            Some(k) => k,
            None => {
                let k = hex(&random::<16>());
                write_private(&dir.join("page.key"), k.as_bytes())?;
                k
            }
        };
        Ok(Self {
            id, fingerprint: sha(&cert), cert, key, host_key: hex(&random::<16>()), page_key, port: AtomicU16::new(0),
            page_port: AtomicU16::new(0), dir, code: Mutex::new((new_code(), 0)), paired: Mutex::new(paired), settings: Mutex::new(settings),
        })
    }

    pub fn settings(&self) -> MutexGuard<'_, Settings> {
        self.settings.lock().unwrap()
    }

    pub fn change(&self, f: impl FnOnce(&mut Settings)) {
        let mut s = self.settings();
        f(&mut s);
        if let Err(e) = write_private(&self.dir.join("settings.json"), &serde_json::to_vec(&*s).unwrap()) {
            eprintln!("motionstage: settings will not be remembered: {e:#}");
        }
    }

    /// Is this the key of the hub page?
    pub fn opens_page(&self, key: &str) -> bool {
        same(key, &self.page_key)
    }

    /// The key is behind a `#`, which browsers keep to themselves.
    pub fn page(&self) -> String {
        format!("http://127.0.0.1:{}/#{}", self.page_port.load(Ordering::Relaxed), self.page_key)
    }

    /// `Ok(Some(token))` means a new pairing the client should remember.
    pub fn admit(&self, hello: &Value, client: &str, host: bool) -> Result<Option<String>, Fail> {
        if host {
            return match hello["key"].as_str().is_some_and(|k| same(k, &self.host_key)) {
                true => Ok(None),
                false => Err(Fail("key", "Wrong host key".into())),
            };
        }
        if self.settings().open {
            return Ok(None);
        }
        if let Some(t) = hello["token"].as_str() {
            let h = sha(t.as_bytes());
            if self.paired.lock().unwrap().iter().any(|p| p.id == client && same(&p.hash, &h)) {
                return Ok(None);
            }
        }
        let Some(given) = hello["code"].as_str() else {
            return Err(Fail("pairing", "Enter the pairing code shown in your DCC".into()));
        };
        let mut code = self.code.lock().unwrap();
        if !same(given, &code.0) {
            code.1 += 1;
            if code.1 >= 5 {
                *code = (new_code(), 0); // six digits only hold up if guesses are scarce
            }
            return Err(Fail("pairing", "That pairing code is not right".into()));
        }
        code.1 = 0;
        drop(code);
        Ok(Some(self.pair(client, hello["name"].as_str().unwrap_or(""))))
    }

    /// Remembers a device. It gets the token.
    pub fn pair(&self, client: &str, name: &str) -> String {
        let token = B64.encode(random::<32>());
        let mut all = self.paired.lock().unwrap();
        all.retain(|p| p.id != client);
        all.push(Paired { id: client.into(), name: name.chars().take(80).collect(), hash: sha(token.as_bytes()) });
        self.store(&all);
        token
    }

    /// (id, name) of every device that needs no code.
    pub fn paired(&self) -> Vec<(String, String)> {
        self.paired.lock().unwrap().iter().map(|p| (p.id.clone(), p.name.clone())).collect()
    }

    pub fn forget(&self, client: &str) {
        let mut all = self.paired.lock().unwrap();
        all.retain(|p| p.id != client);
        self.store(&all);
    }

    fn store(&self, all: &[Paired]) {
        if let Err(e) = write_private(&self.dir.join("paired.json"), &serde_json::to_vec(all).unwrap()) {
            eprintln!("motionstage: pairing will not be remembered: {e:#}");
        }
    }

    pub fn forget_all(&self) {
        let mut all = self.paired.lock().unwrap();
        all.clear();
        self.store(&all);
        *self.code.lock().unwrap() = (new_code(), 0);
    }

    pub fn pairing(&self) -> Value {
        let (code, port, ip) = (self.code.lock().unwrap().0.clone(), self.port.load(Ordering::Relaxed), lan_ip());
        let url = format!("motionstage://{ip}:{port}?fp={}&code={code}", self.fingerprint);
        let qr = qrcode::QrCode::with_error_correction_level(url.as_bytes(), qrcode::EcLevel::L)
            .map(|q| {
                let w = q.width();
                q.to_colors().chunks(w)
                    .map(|r| r.iter().map(|c| if *c == qrcode::Color::Dark { '1' } else { '0' }).collect::<String>())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        json!({"code": code, "address": ip, "port": port, "url": url, "qr": qr, "open": self.settings().open,
               "paired": self.paired.lock().unwrap().iter().map(|p| p.name.clone()).collect::<Vec<_>>()})
    }
}

/// The address other machines most likely reach us on. Sends nothing.
fn lan_ip() -> String {
    let probe = |to: &str| {
        let s = UdpSocket::bind("0.0.0.0:0").ok()?;
        s.connect(to).ok()?;
        Some(s.local_addr().ok()?.ip()).filter(|i| !i.is_unspecified())
    };
    probe("192.0.2.1:9").map_or("127.0.0.1".into(), |i| i.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pairing_once_is_enough_and_tokens_belong_to_one_device() {
        let dir = std::env::temp_dir().join(format!("msid-{}", random_id()));
        let a = Identity::load(dir.clone(), false).unwrap();
        let code = a.pairing()["code"].as_str().unwrap().to_string();
        assert!(a.admit(&json!({}), "phone", false).is_err());
        let token = a.admit(&json!({"code": code}), "phone", false).unwrap().unwrap();

        let b = Identity::load(dir.clone(), false).unwrap();
        assert_eq!((&a.id, &a.fingerprint, &a.page_key), (&b.id, &b.fingerprint, &b.page_key));
        assert!(b.opens_page(&a.page_key) && !b.opens_page("") && !b.opens_page(&b.host_key));
        assert!(b.admit(&json!({"token": token}), "phone", false).unwrap().is_none());
        assert!(b.admit(&json!({"token": token}), "tablet", false).is_err());
        let tablet = b.pair("tablet", "iPad");
        b.forget("phone");
        assert!(b.admit(&json!({"token": token}), "phone", false).is_err());
        assert!(b.admit(&json!({"token": tablet}), "tablet", false).is_ok());
        b.forget_all();
        assert!(b.admit(&json!({"token": tablet}), "tablet", false).is_err());
        b.change(|s| s.open = true);
        assert!(Identity::load(dir.clone(), false).unwrap().admit(&json!({}), "anyone", false).is_ok());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn guessing_rotates_the_code_and_devices_cannot_be_hosts() {
        let dir = std::env::temp_dir().join(format!("msid-{}", random_id()));
        let a = Identity::load(dir.clone(), false).unwrap();
        let code = a.pairing()["code"].as_str().unwrap().to_string();
        for _ in 0..5 {
            assert!(a.admit(&json!({"code": "nope"}), "x", false).is_err());
        }
        assert_ne!(a.pairing()["code"], json!(code));
        assert!(a.admit(&json!({"code": code}), "x", true).is_err());
        assert!(a.admit(&json!({"key": a.host_key}), "x", true).is_ok());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
