//! Framing and binary layouts. See PROTOCOL.md.
use bytes::{BufMut, Bytes, BytesMut};
use serde_json::Value;

pub const JSON: u8 = 1;
pub const POSE: u8 = 2;
pub const VIDEO: u8 = 3;
pub const PIXELS: u8 = 4;

pub const POSE_LEN: usize = 44;
pub const PIXELS_HEADER: usize = 16;

pub const ALPN: &[u8] = b"msp/3";

/// Largest accepted frame. 4K RGBA fits, a corrupt length does not.
pub const MAX_FRAME: usize = 3840 * 2160 * 4 + 64;
/// Devices never send anything big.
pub const MAX_DEVICE_FRAME: usize = 1 << 20;

pub fn frame(kind: u8, body: &[u8]) -> Bytes {
    let mut b = BytesMut::with_capacity(5 + body.len());
    b.put_u32(body.len() as u32 + 1);
    b.put_u8(kind);
    b.put_slice(body);
    b.freeze()
}

pub fn json(v: &Value) -> Bytes {
    frame(JSON, v.to_string().as_bytes())
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PoseSample {
    pub handle: u16,
    pub flags: u16,
    pub seq: u32,
    pub t: u64,
    pub pose: [f32; 7],
}

impl PoseSample {
    pub fn encode(&self) -> [u8; POSE_LEN] {
        let mut out = [0u8; POSE_LEN];
        out[0..2].copy_from_slice(&self.handle.to_be_bytes());
        out[2..4].copy_from_slice(&self.flags.to_be_bytes());
        out[4..8].copy_from_slice(&self.seq.to_be_bytes());
        out[8..16].copy_from_slice(&self.t.to_be_bytes());
        for (i, v) in self.pose.iter().enumerate() {
            out[16 + i * 4..20 + i * 4].copy_from_slice(&v.to_be_bytes());
        }
        out
    }

    /// Rejects short buffers, non-finite numbers and degenerate rotations, so
    /// nothing downstream has to defend against them.
    pub fn decode(b: &[u8]) -> Option<Self> {
        if b.len() < POSE_LEN {
            return None;
        }
        let mut pose = [0f32; 7];
        for (i, v) in pose.iter_mut().enumerate() {
            *v = f32::from_be_bytes(b[16 + i * 4..20 + i * 4].try_into().ok()?);
            if !v.is_finite() {
                return None;
            }
        }
        let n: f32 = pose[3..].iter().map(|v| v * v).sum();
        if !(0.25..4.0).contains(&n) {
            return None;
        }
        Some(Self {
            handle: u16::from_be_bytes(b[0..2].try_into().ok()?),
            flags: u16::from_be_bytes(b[2..4].try_into().ok()?),
            seq: u32::from_be_bytes(b[4..8].try_into().ok()?),
            t: u64::from_be_bytes(b[8..16].try_into().ok()?),
            pose,
        })
    }
}

#[derive(Clone, Copy, Debug)]
pub struct PixelsHeader {
    pub handle: u16,
    pub bgra: bool,
    pub bottom_up: bool,
    pub w: u16,
    pub h: u16,
    pub t: u64,
}

impl PixelsHeader {
    pub fn decode(b: &[u8]) -> Option<Self> {
        if b.len() < PIXELS_HEADER {
            return None;
        }
        let h = Self {
            handle: u16::from_be_bytes([b[0], b[1]]),
            bgra: b[2] == 1,
            bottom_up: b[3] & 1 != 0,
            w: u16::from_be_bytes([b[4], b[5]]),
            h: u16::from_be_bytes([b[6], b[7]]),
            t: u64::from_be_bytes(b[8..16].try_into().ok()?),
        };
        let size = h.w as usize * h.h as usize * 4;
        let even = h.w % 2 == 0 && h.h % 2 == 0 && h.w >= 64 && h.h >= 64;
        (even && b.len() == PIXELS_HEADER + size).then_some(h)
    }
}

/// Without kind and sequence number, which differ per viewer.
pub fn video(handle: u16, key: bool, w: u16, h: u16, t: u64, nals: &[u8]) -> Bytes {
    let mut b = BytesMut::with_capacity(16 + nals.len());
    b.put_u16(handle);
    b.put_u8(0);
    b.put_u8(key as u8);
    b.put_u16(w);
    b.put_u16(h);
    b.put_u64(t);
    b.put_slice(nals);
    b.freeze()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pose_round_trips() {
        let p = PoseSample { handle: 3, flags: 1, seq: 9, t: 77, pose: [1.0, -2.0, 3.5, 0.0, 0.0, 0.0, 1.0] };
        assert_eq!(PoseSample::decode(&p.encode()), Some(p));
    }

    #[test]
    fn bad_poses_are_rejected() {
        let mut p = PoseSample { handle: 0, flags: 0, seq: 0, t: 0, pose: [f32::NAN, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0] };
        assert!(PoseSample::decode(&p.encode()).is_none());
        p.pose = [0.0; 7];
        assert!(PoseSample::decode(&p.encode()).is_none());
        assert!(PoseSample::decode(&[0; 10]).is_none());
    }
}
