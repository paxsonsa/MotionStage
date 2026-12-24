//! One encoder thread per watched subject and kind of viewer. It always takes the newest frame.
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex};

use crate::wire::{PixelsHeader, PIXELS_HEADER};

pub use backend::Session;

/// What an encoder is for.
#[derive(Clone, Copy, PartialEq)]
pub enum Purpose {
    /// Every picture has to leave right away and may not be much larger than the one before.
    Live,
    /// Nobody waits for it, so quality comes first.
    Film,
}

#[cfg(target_os = "macos")]
#[path = "encode_mac.rs"]
mod backend;
#[cfg(not(target_os = "macos"))]
#[path = "encode_soft.rs"]
mod backend;

pub struct Raw {
    pub head: PixelsHeader,
    /// Header included, so the network buffer is used as is.
    pub body: Vec<u8>,
}

impl Raw {
    pub fn new(body: Vec<u8>) -> Option<Self> {
        Some(Self { head: PixelsHeader::decode(&body)?, body })
    }

    /// Copy into a top-down BGRA image with the given stride.
    fn write_bgra(&self, dst: &mut [u8], stride: usize) {
        let (w, h) = (self.head.w as usize * 4, self.head.h as usize);
        let src = &self.body[PIXELS_HEADER..];
        for (y, out) in dst.chunks_mut(stride).take(h).enumerate() {
            let from = if self.head.bottom_up { h - 1 - y } else { y };
            let row = &src[from * w..(from + 1) * w];
            if self.head.bgra {
                out[..w].copy_from_slice(row);
            } else {
                for (o, i) in out[..w].chunks_exact_mut(4).zip(row.chunks_exact(4)) {
                    let v = u32::from_le_bytes([i[2], i[1], i[0], i[3]]);
                    o.copy_from_slice(&v.to_le_bytes());
                }
            }
        }
    }

    /// The same picture in another size, as top-down BGRA. Every source pixel counts when it shrinks,
    /// or thin lines would flicker in small pictures.
    pub fn scaled(&self, w: u16, h: u16) -> Raw {
        let (w0, h0, w1, h1) = (self.head.w as usize, self.head.h as usize, w as usize, h as usize);
        let mut src = vec![0; w0 * h0 * 4];
        self.write_bgra(&mut src, w0 * 4);
        let mut body = vec![0; PIXELS_HEADER + w1 * h1 * 4];
        let out = &mut body[PIXELS_HEADER..];
        if w1 <= w0 && h1 <= h0 {
            let mut sums = vec![[0u32; 3]; w1];
            for (y, row) in out.chunks_exact_mut(w1 * 4).enumerate() {
                let (a, b) = (y * h0 / h1, (y + 1) * h0 / h1);
                sums.fill([0; 3]);
                for line in src[a * w0 * 4..b * w0 * 4].chunks_exact(w0 * 4) {
                    for (x, s) in sums.iter_mut().enumerate() {
                        for px in line[x * w0 / w1 * 4..(x + 1) * w0 / w1 * 4].chunks_exact(4) {
                            (0..3).for_each(|c| s[c] += px[c] as u32);
                        }
                    }
                }
                for (x, (px, s)) in row.chunks_exact_mut(4).zip(&sums).enumerate() {
                    let n = ((b - a) * ((x + 1) * w0 / w1 - x * w0 / w1)) as u32;
                    px.copy_from_slice(&[(s[0] / n) as u8, (s[1] / n) as u8, (s[2] / n) as u8, 255]);
                }
            }
        } else {
            let place = |i: usize, from: usize, to: usize| {
                let v = ((i as f32 + 0.5) * from as f32 / to as f32 - 0.5).clamp(0.0, (from - 1) as f32);
                (v as usize, (v as usize + 1).min(from - 1), v.fract())
            };
            for (y, row) in out.chunks_exact_mut(w1 * 4).enumerate() {
                let (y0, y1, ky) = place(y, h0, h1);
                for (x, px) in row.chunks_exact_mut(4).enumerate() {
                    let (x0, x1, kx) = place(x, w0, w1);
                    for (c, v) in px.iter_mut().enumerate() {
                        let at = |x: usize, y: usize| src[(y * w0 + x) * 4 + c] as f32;
                        let (top, low) = (at(x0, y0) * (1.0 - kx) + at(x1, y0) * kx, at(x0, y1) * (1.0 - kx) + at(x1, y1) * kx);
                        *v = (top * (1.0 - ky) + low * ky + 0.5) as u8;
                    }
                }
            }
        }
        Raw { head: PixelsHeader { bgra: true, bottom_up: false, w, h, ..self.head }, body }
    }

    /// The size this picture gets for viewers who asked for `height`, if that is smaller.
    pub fn fit(&self, height: u32) -> Option<(u16, u16)> {
        let (w, h) = (self.head.w as u32, self.head.h as u32);
        let even = |v: u32| (v / 2 * 2).max(64) as u16;
        (h > height + height / 20).then(|| (even(height * w / h), even(height)))
    }
}

#[derive(Default)]
struct Shared {
    /// The newest picture, its rate and the height its viewers want, then whether to stop.
    next: Mutex<(Option<(Arc<Raw>, u32, u32)>, bool)>,
    wake: Condvar,
    key: AtomicBool,
    /// Percent of the nominal bitrate.
    rate: AtomicU32,
}

pub struct Encoder(Arc<Shared>);

pub fn nominal_bitrate(w: u16, h: u16, fps: u32) -> u32 {
    (w as f64 * h as f64 * fps as f64 * 0.17).clamp(600e3, 30e6) as u32
}

impl Encoder {
    pub fn spawn(deliver: impl Fn(PixelsHeader, bool, &[u8]) + Send + 'static) -> Self {
        let s = Arc::new(Shared { rate: AtomicU32::new(100), ..Default::default() });
        let t = s.clone();
        std::thread::Builder::new().name("encoder".into()).spawn(move || {
            let mut enc: Option<(Session, u16, u16, u32)> = None;
            let mut rate = 0;
            loop {
                let (mut raw, fps, height) = {
                    let mut g = t.next.lock().unwrap();
                    loop {
                        if g.1 {
                            return;
                        }
                        if let Some(f) = g.0.take() {
                            break f;
                        }
                        g = t.wake.wait(g).unwrap();
                    }
                };
                if let Some((w, h)) = raw.fit(height) {
                    raw = Arc::new(raw.scaled(w, h));
                }
                let (w, h) = (raw.head.w, raw.head.h);
                if !matches!(&enc, Some((_, a, b, f)) if (*a, *b, *f) == (w, h, fps)) {
                    rate = 0;
                    enc = match Session::new(w, h, fps, Purpose::Live) {
                        Ok(e) => Some((e, w, h, fps)),
                        Err(e) => {
                            eprintln!("motionstage: cannot encode {w}x{h}: {e}");
                            None
                        }
                    };
                }
                let Some((e, ..)) = &mut enc else { continue };
                let key = t.key.swap(false, Ordering::Relaxed) || rate == 0;
                let full = nominal_bitrate(w, h, fps) / 100 * t.rate.load(Ordering::Relaxed);
                // A keyframe is many times the size of other pictures and holds up the ones behind it.
                // It gets less detail, and the next few pictures bring that back.
                let want = if key { (full / 4).max(full.min(600_000)) } else { full };
                if want != rate {
                    rate = want;
                    e.bitrate(rate);
                }
                match e.encode(&raw, key) {
                    Ok((key, nals)) if !nals.is_empty() => deliver(raw.head, key, &nals),
                    Ok(_) => {}
                    Err(err) => {
                        eprintln!("motionstage: encoder restarted: {err}");
                        enc = None;
                    }
                }
            }
        }).expect("spawn encoder thread");
        Self(s)
    }

    /// Pictures taller than `height` are made smaller first.
    pub fn submit(&self, raw: Arc<Raw>, fps: u32, height: u32) {
        self.0.next.lock().unwrap().0 = Some((raw, fps, height));
        self.0.wake.notify_one();
    }

    pub fn want_key(&self) {
        self.0.key.store(true, Ordering::Relaxed);
    }

    /// The link is full, send less.
    pub fn ease(&self) {
        let r = self.0.rate.load(Ordering::Relaxed);
        self.0.rate.store((r * 85 / 100).max(8), Ordering::Relaxed);
    }

    pub fn recover(&self) {
        let r = self.0.rate.load(Ordering::Relaxed);
        self.0.rate.store((r + r / 8 + 3).min(100), Ordering::Relaxed);
    }
}

impl Drop for Encoder {
    fn drop(&mut self) {
        self.0.next.lock().unwrap().1 = true;
        self.0.wake.notify_one();
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;

    pub fn picture(w: u16, h: u16, t: u64) -> Raw {
        let mut b = vec![0u8; PIXELS_HEADER];
        b[1] = 5;
        b[3] = 1;
        b[4..6].copy_from_slice(&w.to_be_bytes());
        b[6..8].copy_from_slice(&h.to_be_bytes());
        b[8..16].copy_from_slice(&t.to_be_bytes());
        for y in 0..h as usize {
            for x in 0..w as usize {
                b.extend([(x + t as usize * 4) as u8, y as u8, 90, 255]);
            }
        }
        Raw::new(b).unwrap()
    }

    fn nal_types(mut b: &[u8]) -> Vec<u8> {
        let mut out = vec![];
        while b.len() > 4 {
            let n = u32::from_be_bytes(b[..4].try_into().unwrap()) as usize;
            out.push(b[4] & 31);
            b = &b[4 + n..];
        }
        assert!(b.is_empty(), "length prefixes must add up");
        out
    }

    #[test]
    fn rows_are_flipped_and_swizzled() {
        let r = picture(64, 64, 0);
        let mut out = vec![0; 64 * 64 * 4];
        r.write_bgra(&mut out, 64 * 4);
        assert_eq!(&out[4..8], &[90, 63, 1, 255]);
    }

    #[test]
    fn small_viewers_get_small_pictures() {
        let p = picture(1920, 1080, 3);
        assert_eq!((p.fit(1080), p.fit(1050), p.fit(180)), (None, None, Some((320, 180))));
        let s = p.scaled(320, 180);
        assert_eq!((s.head.w, s.head.h, s.head.t, s.body.len()), (320, 180, 3, PIXELS_HEADER + 320 * 180 * 4));
        // Top row of the result is the average of the top six rows, which arrive last.
        let px = &s.body[PIXELS_HEADER..][..4];
        assert_eq!((px[0], px[1], px[3]), (90, ((1074..1080).map(|v| v % 256).sum::<u32>() / 6) as u8, 255));
        let up = picture(64, 64, 0).scaled(128, 128);
        assert_eq!(&up.body[PIXELS_HEADER + 8..][..4], &[90, 63, 1, 255]);
    }

    #[test]
    fn every_frame_comes_out_and_keyframes_are_self_contained() {
        let (tx, rx) = mpsc::channel();
        let e = Encoder::spawn(move |h, key, n| tx.send((h.t, key, nal_types(n))).unwrap());
        for t in 0..12 {
            if t == 7 {
                e.want_key();
            }
            e.submit(Arc::new(picture(640, 360, t)), 30, 360);
            // One in, one out: no frame may be held back.
            let (got, key, types) = rx.recv_timeout(Duration::from_secs(5)).expect("encoder is silent");
            assert_eq!(got, t);
            assert_eq!(key, t == 0 || t == 7, "frame {t}");
            if key {
                assert_eq!(types[..2], [7, 8]);
            }
            assert!(types.contains(if key { &5 } else { &1 }), "{types:?}");
        }
    }
}
