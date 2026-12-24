//! VideoToolbox H.264, tuned for one frame in, one frame out.
use core_foundation::base::{CFType, CFTypeRef, TCFType};
use core_foundation::boolean::CFBoolean;
use core_foundation::dictionary::{CFDictionary, CFDictionaryRef};
use core_foundation::number::CFNumber;
use core_foundation::string::{CFString, CFStringRef};
use std::ffi::c_void;
use std::ptr::{null, null_mut};
use std::sync::Mutex;

use super::{Purpose, Raw};

#[repr(C)]
#[derive(Clone, Copy)]
struct CMTime {
    value: i64,
    timescale: i32,
    flags: u32,
    epoch: i64,
}

const H264: u32 = u32::from_be_bytes(*b"avc1");
const BGRA: u32 = u32::from_be_bytes(*b"BGRA");

type Callback = extern "C" fn(*mut c_void, *mut c_void, i32, u32, *const c_void);

#[link(name = "VideoToolbox", kind = "framework")]
extern "C" {
    fn VTCompressionSessionCreate(alloc: *const c_void, w: i32, h: i32, codec: u32, spec: CFDictionaryRef,
        src: CFDictionaryRef, data_alloc: *const c_void, cb: Callback, refcon: *mut c_void, out: *mut *mut c_void) -> i32;
    fn VTCompressionSessionEncodeFrame(s: *mut c_void, img: *mut c_void, pts: CMTime, dur: CMTime,
        props: CFDictionaryRef, refcon: *mut c_void, info: *mut u32) -> i32;
    fn VTCompressionSessionCompleteFrames(s: *mut c_void, until: CMTime) -> i32;
    fn VTCompressionSessionInvalidate(s: *mut c_void);
    fn VTCompressionSessionGetPixelBufferPool(s: *mut c_void) -> *mut c_void;
    fn VTSessionSetProperty(s: *mut c_void, k: CFStringRef, v: CFTypeRef) -> i32;
    static kVTVideoEncoderSpecification_EnableLowLatencyRateControl: CFStringRef;
    static kVTCompressionPropertyKey_RealTime: CFStringRef;
    static kVTCompressionPropertyKey_AllowFrameReordering: CFStringRef;
    static kVTCompressionPropertyKey_ProfileLevel: CFStringRef;
    static kVTCompressionPropertyKey_ExpectedFrameRate: CFStringRef;
    static kVTCompressionPropertyKey_AverageBitRate: CFStringRef;
    static kVTCompressionPropertyKey_MaxKeyFrameInterval: CFStringRef;
    static kVTCompressionPropertyKey_ColorPrimaries: CFStringRef;
    static kVTCompressionPropertyKey_TransferFunction: CFStringRef;
    static kVTCompressionPropertyKey_YCbCrMatrix: CFStringRef;
    static kVTProfileLevel_H264_High_AutoLevel: CFStringRef;
    static kVTEncodeFrameOptionKey_ForceKeyFrame: CFStringRef;
}

#[link(name = "CoreVideo", kind = "framework")]
extern "C" {
    fn CVPixelBufferPoolCreatePixelBuffer(alloc: *const c_void, pool: *mut c_void, out: *mut *mut c_void) -> i32;
    fn CVPixelBufferLockBaseAddress(b: *mut c_void, flags: u64) -> i32;
    fn CVPixelBufferUnlockBaseAddress(b: *mut c_void, flags: u64) -> i32;
    fn CVPixelBufferGetBaseAddress(b: *mut c_void) -> *mut u8;
    fn CVPixelBufferGetBytesPerRow(b: *mut c_void) -> usize;
    static kCVPixelBufferPixelFormatTypeKey: CFStringRef;
    static kCVPixelBufferWidthKey: CFStringRef;
    static kCVPixelBufferHeightKey: CFStringRef;
    static kCVPixelBufferIOSurfacePropertiesKey: CFStringRef;
    static kCVImageBufferColorPrimaries_ITU_R_709_2: CFStringRef;
    static kCVImageBufferTransferFunction_ITU_R_709_2: CFStringRef;
    static kCVImageBufferYCbCrMatrix_ITU_R_709_2: CFStringRef;
}

#[link(name = "CoreMedia", kind = "framework")]
extern "C" {
    fn CMSampleBufferGetDataBuffer(s: *const c_void) -> *const c_void;
    fn CMSampleBufferGetFormatDescription(s: *const c_void) -> *const c_void;
    fn CMBlockBufferGetDataLength(b: *const c_void) -> usize;
    fn CMBlockBufferCopyDataBytes(b: *const c_void, off: usize, len: usize, dst: *mut c_void) -> i32;
    fn CMVideoFormatDescriptionGetH264ParameterSetAtIndex(d: *const c_void, i: usize, p: *mut *const u8,
        len: *mut usize, count: *mut usize, nal: *mut i32) -> i32;
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFRelease(p: *const c_void);
}

type Out = Mutex<Option<Result<(bool, Vec<u8>), i32>>>;

pub struct Session {
    raw: *mut c_void,
    out: Box<Out>,
    frame: i64,
    fps: i32,
}

// Owned and used by exactly one encoder thread.
unsafe impl Send for Session {}

fn key(s: CFStringRef) -> CFString {
    unsafe { CFString::wrap_under_get_rule(s) }
}

extern "C" fn done(refcon: *mut c_void, _: *mut c_void, status: i32, _: u32, sample: *const c_void) {
    let out = unsafe { &*(refcon as *const Out) };
    let r = if status != 0 { Err(status) } else if sample.is_null() { Ok((false, vec![])) } else { unsafe { collect(sample) } };
    *out.lock().unwrap() = Some(r);
}

unsafe fn collect(sample: *const c_void) -> Result<(bool, Vec<u8>), i32> {
    let data = CMSampleBufferGetDataBuffer(sample);
    let len = CMBlockBufferGetDataLength(data);
    let mut body = vec![0u8; len];
    let e = CMBlockBufferCopyDataBytes(data, 0, len, body.as_mut_ptr().cast());
    if e != 0 {
        return Err(e);
    }
    let mut at = 0;
    let mut idr = false;
    while at + 4 < len {
        idr |= body[at + 4] & 31 == 5;
        at += 4 + u32::from_be_bytes(body[at..at + 4].try_into().unwrap()) as usize;
    }
    if !idr {
        return Ok((false, body));
    }
    let desc = CMSampleBufferGetFormatDescription(sample);
    let mut full = Vec::with_capacity(len + 128);
    for i in 0..2 {
        let (mut p, mut n) = (null(), 0);
        let e = CMVideoFormatDescriptionGetH264ParameterSetAtIndex(desc, i, &mut p, &mut n, null_mut(), null_mut());
        if e != 0 {
            return Err(e);
        }
        full.extend((n as u32).to_be_bytes());
        full.extend_from_slice(std::slice::from_raw_parts(p, n));
    }
    full.extend(body);
    Ok((true, full))
}

impl Session {
    pub fn new(w: u16, h: u16, fps: u32, purpose: Purpose) -> Result<Self, String> {
        unsafe {
            let n = |v: i64| CFNumber::from(v).as_CFType();
            let yes = CFBoolean::true_value().as_CFType();
            let spec = CFDictionary::<CFString, CFType>::from_CFType_pairs(&[
                (key(kVTVideoEncoderSpecification_EnableLowLatencyRateControl), yes.clone()),
            ]);
            let src = CFDictionary::<CFString, CFType>::from_CFType_pairs(&[
                (key(kCVPixelBufferPixelFormatTypeKey), n(BGRA as i64)),
                (key(kCVPixelBufferWidthKey), n(w as i64)),
                (key(kCVPixelBufferHeightKey), n(h as i64)),
                (key(kCVPixelBufferIOSurfacePropertiesKey), CFDictionary::<CFString, CFType>::from_CFType_pairs(&[]).as_CFType()),
            ]);
            let out: Box<Out> = Box::default();
            let refcon = &*out as *const Out as *mut c_void;
            let mut raw = null_mut();
            let make = |spec: CFDictionaryRef, raw: &mut *mut c_void| {
                VTCompressionSessionCreate(null(), w as i32, h as i32, H264, spec, src.as_concrete_TypeRef(), null(), done, refcon, raw)
            };
            // Older hardware has no low latency mode. The normal one still works.
            if purpose == Purpose::Film || make(spec.as_concrete_TypeRef(), &mut raw) != 0 {
                let e = make(null(), &mut raw);
                if e != 0 {
                    return Err(format!("VideoToolbox error {e}"));
                }
            }
            let s = Self { raw, out, frame: 0, fps: fps.max(1) as i32 };
            let text = |v: CFStringRef| key(v).as_CFType();
            // Colours are display-referred. 709 tags round-trip on iOS without a shift.
            for (k, v) in [
                (kVTCompressionPropertyKey_RealTime, yes),
                (kVTCompressionPropertyKey_AllowFrameReordering, CFBoolean::false_value().as_CFType()),
                (kVTCompressionPropertyKey_ProfileLevel, text(kVTProfileLevel_H264_High_AutoLevel)),
                (kVTCompressionPropertyKey_ExpectedFrameRate, n(fps as i64)),
                // Only when a viewer needs one. A routine keyframe is a big burst, which shows as a hitch.
                (kVTCompressionPropertyKey_MaxKeyFrameInterval, n(i32::MAX as i64)),
                (kVTCompressionPropertyKey_ColorPrimaries, text(kCVImageBufferColorPrimaries_ITU_R_709_2)),
                (kVTCompressionPropertyKey_TransferFunction, text(kCVImageBufferTransferFunction_ITU_R_709_2)),
                (kVTCompressionPropertyKey_YCbCrMatrix, text(kCVImageBufferYCbCrMatrix_ITU_R_709_2)),
            ] {
                // Unsupported properties are hints we can live without.
                VTSessionSetProperty(raw, k, v.as_CFTypeRef());
            }
            Ok(s)
        }
    }

    pub fn bitrate(&mut self, bps: u32) {
        unsafe {
            VTSessionSetProperty(self.raw, kVTCompressionPropertyKey_AverageBitRate, CFNumber::from(bps as i64).as_CFTypeRef());
        }
    }

    pub fn encode(&mut self, raw: &Raw, force_key: bool) -> Result<(bool, Vec<u8>), String> {
        unsafe {
            let mut img = null_mut();
            let e = CVPixelBufferPoolCreatePixelBuffer(null(), VTCompressionSessionGetPixelBufferPool(self.raw), &mut img);
            if e != 0 {
                return Err(format!("pixel buffer error {e}"));
            }
            CVPixelBufferLockBaseAddress(img, 0);
            let stride = CVPixelBufferGetBytesPerRow(img);
            let dst = std::slice::from_raw_parts_mut(CVPixelBufferGetBaseAddress(img), stride * raw.head.h as usize);
            raw.write_bgra(dst, stride);
            CVPixelBufferUnlockBaseAddress(img, 0);

            let time = |value| CMTime { value, timescale: self.fps, flags: 1, epoch: 0 };
            let props = CFDictionary::<CFString, CFType>::from_CFType_pairs(&[
                (key(kVTEncodeFrameOptionKey_ForceKeyFrame), CFBoolean::from(force_key || self.frame == 0).as_CFType()),
            ]);
            *self.out.lock().unwrap() = None;
            let pts = time(self.frame);
            let e = VTCompressionSessionEncodeFrame(self.raw, img, pts, time(1), props.as_concrete_TypeRef(), null_mut(), null_mut());
            CFRelease(img);
            if e != 0 {
                return Err(format!("encode error {e}"));
            }
            self.frame += 1;
            VTCompressionSessionCompleteFrames(self.raw, pts);
        }
        match self.out.lock().unwrap().take() {
            Some(Ok(r)) => Ok(r),
            Some(Err(e)) => Err(format!("VideoToolbox error {e}")),
            None => Err("no output".into()),
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        unsafe {
            VTCompressionSessionInvalidate(self.raw);
            CFRelease(self.raw);
        }
    }
}
