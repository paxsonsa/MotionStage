//! What the hub page can do that a device cannot, and what it is told once a second.
use super::*;
use crate::export;
use crate::take::label;
use std::path::Path;

/// More than this and somebody is only making noise.
const MAX_ASKS: usize = 8;

/// `24B` as on a slate: the scene, then one to three letters.
fn shot_letters(s: &str) -> Result<(), Fail> {
    match (1..=3).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_uppercase()) {
        true => Ok(()),
        false => fail("bad_request", "A shot is one to three capital letters"),
    }
}

impl Hub {
    /// A device without a code would like to join. Somebody at the hub page says yes or no.
    pub fn knock(&self, id: &str, name: &str) -> Option<oneshot::Receiver<bool>> {
        let mut c = self.lock();
        if c.asks.len() >= MAX_ASKS && !c.asks.contains_key(id) {
            return None;
        }
        let (tx, rx) = oneshot::channel();
        let name = name.trim().chars().take(80).collect::<String>();
        c.asks.insert(id.into(), (if name.is_empty() { "Unnamed device".into() } else { name }, tx));
        self.tell_desks(&mut c);
        Some(rx)
    }

    pub fn round_trip(&self, id: &str, rtt: Duration) {
        self.lock().signals.of(id).round_trip(rtt.as_millis() as u32);
    }

    /// The movie of a take, by its place in the take's `films`.
    pub fn film(&self, take: &str, n: usize) -> Option<PathBuf> {
        let c = self.lock();
        c.files.get(take)?.film_paths(&c.takes_dir).into_iter().nth(n)
    }

    pub fn thumb(&self, take: &str) -> Option<Vec<u8>> {
        let c = self.lock();
        c.files.get(take)?.thumb(&c.takes_dir)
    }

    pub(super) fn manage(&self, c: &mut Core, method: &str, p: &Value) -> Reply {
        match method {
            "hub.pairing" => return Ok(self.identity.pairing()),
            "hub.signals" => return Ok(c.signals.history()),
            "hub.forget" => match p["device"].as_str() {
                Some(d) => {
                    if c.recorder.is_some() && c.rig_of(d).is_some() {
                        return fail("busy", "Stop the take first");
                    }
                    self.identity.forget(d);
                    if c.conns.get(d).is_none_or(|k| k.role == Role::Device) {
                        if let Some(k) = c.conns.remove(d) {
                            k.out.control(wire::json(&json!({"t": "denied", "code": "pairing", "message": "The stage forgot this device. Pair it again."})));
                            k.out.close();
                        }
                        // It is not coming back, so nothing waits for it.
                        c.release(d);
                        c.stage.rigs.values_mut().filter(|r| r.asking.as_deref() == Some(d)).for_each(|r| r.asking = None);
                        c.stage.clients.remove(d);
                        c.gone.remove(d);
                        c.count_viewers();
                    }
                }
                None => self.identity.forget_all(),
            },
            "hub.set" => {
                self.identity.change(|s| {
                    if let Some(n) = p["name"].as_str() {
                        s.name = Some(n.trim().chars().take(60).collect::<String>()).filter(|n| !n.is_empty());
                    }
                    s.open = p["open"].as_bool().unwrap_or(s.open);
                    s.picture = p["picture"].as_u64().map_or(s.picture, |v| v.min(2) as u8);
                });
                let s = self.identity.settings().clone();
                c.stage.name = s.name.unwrap_or_else(|| c.file.clone());
                c.picture = s.picture;
                c.count_viewers();
            }
            "hub.small" => {
                let d = need(p, "device")?.to_string();
                c.small.retain(|s| *s != d);
                if p["on"].as_bool().unwrap_or(true) {
                    c.small.push(d);
                }
                c.count_viewers();
            }
            "join.answer" => {
                let d = need(p, "device")?;
                let Some((_, tx)) = c.asks.remove(d) else { return fail("not_found", "It is not asking any more") };
                let yes = p["yes"].as_bool().unwrap_or(false);
                if let Some(s) = p["subject"].as_str().filter(|_| yes) {
                    c.promised.insert(d.into(), s.into());
                }
                let _ = tx.send(yes);
            }
            "hub.reveal" => {
                std::fs::create_dir_all(&c.takes_dir).map_err(|e| Fail("disk", e.to_string()))?;
                reveal(&c.takes_dir).map_err(|e| Fail("unsupported", e.to_string()))?;
            }
            "hub.restart" => {
                let able = c.stage.host.as_ref().is_some_and(|h| h.online && h.can.iter().any(|c| c == "restart"));
                let Some(host) = c.host.as_ref().filter(|_| able).and_then(|h| c.conns.get(h)) else {
                    return fail("unsupported", "Your 3D software cannot start the hub again by itself");
                };
                host.out.control(wire::json(&json!({"t": "call", "m": "host.restart", "p": {}})));
                c.goodbye(true);
            }
            "hub.stop" => {
                c.goodbye(false);
                self.quit.notify_one();
            }
            _ => return fail("unknown", format!("No method called {method}")),
        }
        Ok(json!({}))
    }

    /// Everything the page shows that devices have no use for.
    pub(super) fn tell_desks(&self, c: &mut Core) {
        if !c.conns.values().any(|k| k.role == Role::Desk) {
            return;
        }
        c.asks.retain(|_, a| !a.1.is_closed());
        let mut devices = Map::new();
        for (id, name) in self.identity.paired() {
            devices.insert(id, json!({"name": name, "online": false, "paired": true}));
        }
        for (id, k) in c.stage.clients.iter().filter(|k| k.1.role == "device") {
            let watch = c.conns.get(id).and_then(|k| k.viewing.iter().max_by_key(|v| v.1.0)).map(|v| v.0);
            let (signal, weak) = c.signals.devices.get(id).map_or((Value::Null, None), |s| (s.latest(), s.weak));
            devices.insert(id.clone(), json!({"name": k.name, "app": k.app, "online": k.online, "paired": devices.contains_key(id), "watch": watch,
                                              "signal": signal, "weak": weak, "small": c.small.contains(id)}));
        }
        let s = self.identity.settings().clone();
        let asks: BTreeMap<_, _> = c.asks.iter().map(|(id, a)| (id, &a.0)).collect();
        let m = wire::json(&json!({
            "t": "desk", "devices": devices, "asks": asks, "host_ms": c.signals.host_ms(), "pairing": self.identity.pairing(),
            "own_name": s.name, "open": s.open, "picture": s.picture, "folder": c.takes_dir, "free": free(&c.takes_dir),
        }));
        c.conns.values().filter(|k| k.role == Role::Desk).for_each(|k| k.out.control(m.clone()));
    }

    /// Writes takes as files for other programs. Answers when they are there, which can take a moment.
    pub(super) fn export(&self, c: MutexGuard<'_, Core>, id: &str, call: Option<u64>, p: &Value) {
        let takes: Vec<TakeFile> = p["takes"].as_array().into_iter().flatten().filter_map(|t| c.files.get(t.as_str()?).cloned()).collect();
        let what = p["what"].as_str().unwrap_or("").to_string();
        let mut letters: Vec<_> = c.stage.subjects.iter().filter(|s| s.1.kind == "camera").map(|s| (s.1.handle, s.0.clone())).collect();
        letters.sort();
        let letters: Vec<Id> = letters.into_iter().map(|l| l.1).collect();
        let (hub, dir, id) = (c.hub.upgrade(), c.takes_dir.clone(), id.to_string());
        drop(c);
        std::thread::spawn(move || {
            let r = write_out(&takes, &what, &dir, &letters);
            if let (Some(hub), Some(call)) = (hub, call) {
                hub.lock().reply(&id, call, r);
            }
        });
    }
}

fn write_out(takes: &[TakeFile], what: &str, dir: &Path, letters: &[Id]) -> Reply {
    let Some(first) = takes.first() else { return fail("not_found", "Those takes are gone") };
    let disk = |e: std::io::Error| Fail("disk", e.to_string());
    let out = dir.join("exports");
    std::fs::create_dir_all(&out).map_err(disk)?;
    let clean = |n: &str| n.chars().map(|c| if c.is_alphanumeric() || " _-.".contains(c) { c } else { '_' }).collect::<String>();
    let mut files = vec![];
    match what {
        "list" => {
            let name = format!("shot list {}{}.csv", clean(&label(first.info.scene, &first.info.shot, first.info.number)), if takes.len() > 1 { " and more" } else { "" });
            std::fs::write(out.join(&name), export::csv(&takes.iter().collect::<Vec<_>>())).map_err(disk)?;
            files.push(name);
        }
        "path" => {
            for t in takes {
                let name = clean(&t.info.name) + ".usda";
                std::fs::write(out.join(&name), export::usda(t)).map_err(disk)?;
                files.push(name);
            }
        }
        "movie" => {
            for t in takes {
                for (i, (subject, path)) in t.info.films.keys().zip(t.film_paths(dir)).enumerate() {
                    let n = letters.iter().position(|l| l == subject).unwrap_or(i);
                    let name = format!("{}_{}.mp4", clean(&t.info.name), (b'A' + (n % 26) as u8) as char);
                    std::fs::copy(&path, out.join(&name)).map_err(disk)?;
                    files.push(name);
                }
            }
            if files.is_empty() {
                return fail("not_found", "There is no video of this");
            }
        }
        _ => return fail("bad_request", "`what` is movie, path or list"),
    }
    Ok(json!({"folder": out, "files": files}))
}

impl Core {
    /// Calls that change who does what on the stage.
    pub(super) fn direct(&mut self, method: &str, p: &Value, now: u64) -> Reply {
        match method {
            "rig.give" => {
                let s = self.subject(p)?;
                if self.recorder.is_some() {
                    return fail("busy", "Stop the take first");
                }
                let to = p["device"].as_str();
                if to.is_some_and(|d| self.conns.get(d).is_none_or(|k| k.role != Role::Device)) {
                    return fail("not_found", "That device is not on the stage");
                }
                let from = self.stage.rigs.get(&s).and_then(|r| r.operator.clone());
                if from.as_deref() != to {
                    if let Some(f) = from {
                        self.release(&f);
                    }
                    if let Some(d) = to {
                        self.grab(d, &s, now);
                    }
                }
            }
            "room.show" => {
                // Only what is given changes. The clock runs on for the rest.
                let r = &mut self.stage.room;
                r.t += now.saturating_sub(r.at) as f64 / 1e6 * r.speed;
                r.at = now;
                let mut next = serde_json::to_value(&*r).unwrap();
                next.as_object_mut().unwrap().extend(p.as_object().cloned().unwrap_or_default());
                next["at"] = json!(now);
                let mut next: Room = serde_json::from_value(next).map_err(|e| Fail("bad_request", e.to_string()))?;
                let there = |t: &Option<Id>| t.as_ref().is_some_and(|t| self.stage.takes.contains_key(t));
                if self.recorder.is_some() || !there(&next.take) {
                    next.take = None;
                }
                if next.take.is_none() || !there(&next.other) {
                    next.other = None;
                }
                self.stage.room = next;
            }
            "shot.title" => {
                let shot = need(p, "shot")?;
                let digits = shot.bytes().take_while(u8::is_ascii_digit).count();
                shot_letters(&shot[digits..])?;
                let title: String = need(p, "title")?.trim().chars().take(80).collect();
                match title.is_empty() {
                    true => self.stage.titles.remove(shot),
                    false => self.stage.titles.insert(shot.into(), title),
                };
                std::fs::create_dir_all(&self.takes_dir)
                    .and_then(|()| std::fs::write(self.takes_dir.join(TITLES), serde_json::to_vec_pretty(&self.stage.titles).unwrap()))
                    .map_err(|e| Fail("disk", e.to_string()))?;
            }
            _ => return fail("unknown", format!("No method called {method}")),
        }
        Ok(json!({}))
    }

    pub(super) fn edit(&mut self, p: &Value, host: bool) -> Reply {
        let id = need(p, "take")?.to_string();
        let dir = self.takes_dir.clone();
        let Some(f) = self.files.get(&id) else { return fail("not_found", "That take is gone") };
        let was = (f.info.scene, f.info.shot.clone(), f.info.number);
        let number = |k: &str, or: u32| p[k].as_u64().map_or(or, |n| n.clamp(1, 9999) as u32);
        let now = (number("scene", was.0), p["shot"].as_str().unwrap_or(&was.1).to_string(), number("number", was.2));
        if now != was {
            shot_letters(&now.1)?;
            if self.stage.takes.iter().any(|(k, t)| *k != id && (t.scene, &t.shot, t.number) == (now.0, &now.1, now.2)) {
                return fail("taken", format!("There already is a {}{} take {}", now.0, now.1, now.2));
            }
        }
        let disk = |e: anyhow::Error| Fail("disk", format!("{e:#}"));
        let f = self.files.get_mut(&id).unwrap();
        if now != was {
            // A take that was never given a name of its own is called after its slate.
            if f.info.name == label(was.0, &was.1, was.2) {
                f.info.name = label(now.0, &now.1, now.2);
            }
            f.renumber(&dir, now.2).map_err(disk)?;
            (f.info.scene, f.info.shot) = (now.0, now.1.clone());
        }
        if let Some(n) = p["name"].as_str().map(str::trim).filter(|n| !n.is_empty()) {
            f.info.name = n.chars().take(80).collect();
        }
        if let Some(r) = p["rating"].as_u64() {
            f.info.rating = r.min(5) as u8;
        }
        if let Some(n) = p["note"].as_str() {
            f.info.note = n.trim().chars().take(500).collect();
        }
        if let Some(s) = p["sent"].as_bool().filter(|_| host) {
            f.info.sent = s;
        }
        f.save(&dir).map_err(disk)?;
        self.stage.takes.insert(id, f.summary());
        if (self.stage.slate.scene, &self.stage.slate.shot) == (now.0, &now.1) && self.recorder.is_none() {
            self.stage.slate.take = self.stage.slate.take.max(self.next_take(now.0, &now.1));
        }
        Ok(json!({}))
    }

    /// The take is keyframes in the DCC now.
    pub(super) fn sent(&mut self, take: &str) {
        let _ = self.edit(&json!({"take": take, "sent": true}), true);
    }

    /// The cameras a take is filmed with: those that somebody moves. If they only move other things, whatever people look at.
    pub(super) fn to_film(&self, moved: &[Id]) -> Vec<Id> {
        let camera = |s: &&Id| self.stage.subjects.get(*s).is_some_and(|s| s.kind == "camera");
        let mut list: Vec<Id> = moved.iter().filter(camera).cloned().collect();
        if list.is_empty() {
            list = self.stage.views.keys().filter(camera).cloned().collect();
        }
        if list.is_empty() {
            list.extend(self.stage.subjects.iter().filter(|s| s.1.kind == "camera").min_by_key(|s| s.1.handle).map(|s| s.0.clone()));
        }
        list
    }

    pub(super) fn film_done(&mut self, take: &str, subject: &str, name: String, ok: bool) {
        self.finishing -= 1;
        if !ok {
            return;
        }
        let dir = self.takes_dir.clone();
        if let Some(f) = self.files.get_mut(take) {
            f.info.films.insert(subject.into(), name);
            if let Err(e) = f.save(&dir) {
                eprintln!("motionstage: {e:#}");
            }
            self.stage.takes.insert(take.into(), f.summary());
        } else if let Some(f) = self.dropped.get_mut(take) {
            f.info.films.insert(subject.into(), name);
            let _ = f.trash(&dir);
        }
    }

    fn goodbye(&self, again: bool) {
        let m = wire::json(&json!({"t": "bye", "again": again}));
        self.conns.values().filter(|k| k.role == Role::Desk).for_each(|k| k.out.control(m.clone()));
    }
}

/// Opens a folder the way a double click would.
fn reveal(dir: &Path) -> std::io::Result<()> {
    let program = if cfg!(target_os = "macos") { "open" } else if cfg!(windows) { "explorer" } else { "xdg-open" };
    let mut child = std::process::Command::new(program).arg(dir).spawn()?;
    std::thread::spawn(move || child.wait());
    Ok(())
}

/// Bytes left where the takes go.
#[cfg(unix)]
fn free(dir: &Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt;
    // The folder appears with the first take.
    let there = dir.ancestors().find(|d| d.exists())?;
    let path = std::ffi::CString::new(there.as_os_str().as_bytes()).ok()?;
    let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
    (unsafe { libc::statvfs(path.as_ptr(), &mut s) } == 0).then(|| s.f_bavail as u64 * s.f_frsize as u64)
}

#[cfg(windows)]
fn free(dir: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    extern "system" {
        fn GetDiskFreeSpaceExW(dir: *const u16, free: *mut u64, total: *mut u64, all: *mut u64) -> i32;
    }
    let there = dir.ancestors().find(|d| d.exists())?;
    let path: Vec<u16> = there.as_os_str().encode_wide().chain([0]).collect();
    let mut n = 0;
    (unsafe { GetDiskFreeSpaceExW(path.as_ptr(), &mut n, std::ptr::null_mut(), std::ptr::null_mut()) } != 0).then_some(n)
}
