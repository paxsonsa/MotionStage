//! Bonjour advertisement. macOS goes through the system daemon, which already
//! owns the mDNS port. Elsewhere we bring our own responder.

pub struct Advert {
    pub id: String,
    pub fp: String,
    pub port: u16,
}

#[cfg(target_os = "macos")]
mod imp {
    use super::Advert;
    use std::ffi::{c_char, c_void, CString};
    use std::ptr::{null, null_mut};

    extern "C" {
        fn DNSServiceRegister(r: *mut *mut c_void, flags: u32, iface: u32, name: *const c_char, ty: *const c_char,
            domain: *const c_char, host: *const c_char, port: u16, len: u16, txt: *const u8,
            cb: *const c_void, ctx: *mut c_void) -> i32;
        fn DNSServiceRefDeallocate(r: *mut c_void);
    }

    pub struct Registration(*mut c_void);
    unsafe impl Send for Registration {}

    impl Drop for Registration {
        fn drop(&mut self) {
            unsafe { DNSServiceRefDeallocate(self.0) }
        }
    }

    pub fn register(a: &Advert, name: &str, host: &str) -> Result<Registration, String> {
        let mut txt = vec![];
        for (k, v) in super::txt(a, host) {
            let e = format!("{k}={v}");
            let n = e.len().min(255);
            txt.push(n as u8);
            txt.extend(&e.as_bytes()[..n]);
        }
        let name = CString::new(super::clip(name)).map_err(|e| e.to_string())?;
        let mut r = null_mut();
        let e = unsafe {
            DNSServiceRegister(&mut r, 0, 0, name.as_ptr(), c"_motionstage._udp".as_ptr(), null(), null(),
                a.port.to_be(), txt.len() as u16, txt.as_ptr(), null(), null_mut())
        };
        if e == 0 { Ok(Registration(r)) } else { Err(format!("Bonjour error {e}")) }
    }
}

#[cfg(not(target_os = "macos"))]
mod imp {
    use super::Advert;
    use mdns_sd::{ServiceDaemon, ServiceInfo};

    pub struct Registration(ServiceDaemon);

    impl Drop for Registration {
        fn drop(&mut self) {
            let _ = self.0.shutdown();
        }
    }

    pub fn register(a: &Advert, name: &str, host: &str) -> Result<Registration, String> {
        let d = ServiceDaemon::new().map_err(|e| e.to_string())?;
        let props: Vec<(String, String)> = super::txt(a, host).into_iter().map(|(k, v)| (k.into(), v)).collect();
        let info = ServiceInfo::new("_motionstage._udp.local.", &super::clip(name), &format!("ms-{}.local.", a.id), "",
            a.port, &props[..]).map_err(|e| e.to_string())?.enable_addr_auto();
        d.register(info).map_err(|e| e.to_string())?;
        Ok(Registration(d))
    }
}

pub use imp::{register, Registration};

fn txt(a: &Advert, host: &str) -> Vec<(&'static str, String)> {
    vec![("v", "3".into()), ("id", a.id.clone()), ("fp", a.fp.clone()), ("host", host.into())]
}

/// DNS labels hold 63 bytes.
fn clip(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars().filter(|c| *c != '\0') {
        if out.len() + c.len_utf8() > 63 {
            break;
        }
        out.push(c);
    }
    if out.is_empty() { "MotionStage".into() } else { out }
}
