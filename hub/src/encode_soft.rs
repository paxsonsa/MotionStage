//! OpenH264 for platforms without a hardware path yet.
use openh264::encoder::{BitRate, Encoder, EncoderConfig, FrameRate, FrameType};
use openh264::formats::{BgraSliceU8, YUVBuffer};
use openh264::OpenH264API;

use super::{Purpose, Raw};

pub struct Session {
    enc: Encoder,
    yuv: YUVBuffer,
    bgra: Vec<u8>,
    size: (usize, usize),
}

/// `ENCODER_OPTION_BITRATE` and its argument from the OpenH264 API.
const OPTION_BITRATE: u8 = 5;
const ALL_LAYERS: i32 = 4;

#[repr(C)]
struct BitrateInfo {
    layer: i32,
    bps: i32,
}

impl Session {
    pub fn new(w: u16, h: u16, fps: u32, _purpose: Purpose) -> Result<Self, String> {
        let size = (w as usize, h as usize);
        let cfg = EncoderConfig::new().max_frame_rate(FrameRate::from_hz(fps as f32))
            .bitrate(BitRate::from_bps(super::nominal_bitrate(w, h, fps)))
            .skip_frames(false);
        Ok(Self {
            enc: Encoder::with_api_config(OpenH264API::from_source(), cfg).map_err(|e| e.to_string())?,
            yuv: YUVBuffer::new(size.0, size.1), bgra: vec![0; size.0 * size.1 * 4], size,
        })
    }

    pub fn bitrate(&mut self, bps: u32) {
        // The crate can only set this at the start, and starting over would cost a keyframe.
        let mut info = BitrateInfo { layer: ALL_LAYERS, bps: bps as i32 };
        unsafe { self.enc.raw_api().set_option(OPTION_BITRATE as _, (&raw mut info).cast()) };
    }

    pub fn encode(&mut self, raw: &Raw, force_key: bool) -> Result<(bool, Vec<u8>), String> {
        raw.write_bgra(&mut self.bgra, self.size.0 * 4);
        self.yuv.read_rgb(BgraSliceU8::new(&self.bgra, self.size));
        if force_key {
            self.enc.force_intra_frame();
        }
        let bits = self.enc.encode(&self.yuv).map_err(|e| e.to_string())?;
        let key = matches!(bits.frame_type(), FrameType::IDR | FrameType::I);
        let mut out = Vec::new();
        for l in 0..bits.num_layers() {
            let layer = bits.layer(l).unwrap();
            for n in 0..layer.nal_count() {
                let nal = layer.nal_unit(n).unwrap();
                let nal = nal.strip_prefix(&[0, 0, 0, 1]).or(nal.strip_prefix(&[0, 0, 1])).unwrap_or(nal);
                out.extend((nal.len() as u32).to_be_bytes());
                out.extend_from_slice(nal);
            }
        }
        Ok((key, out))
    }
}
