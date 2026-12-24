//! The picture of a take, saved as an ordinary H.264 movie next to it.
//!
//! The live stream is no good for this: it gets worse when a phone has bad Wi-Fi, and it has almost no
//! keyframes, so jumping around in it is slow. A film has its own encoder and a keyframe twice a second.
//! Its pictures sit on the frames of the take, so frame 40 of the take is frame 40 of the movie.
use anyhow::{Context, Result};
use std::fs::File;
use std::io::{BufWriter, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender, TrySendError};
use std::sync::Arc;

use crate::video::{nominal_bitrate, Purpose, Raw, Session};

/// Going back a frame means decoding from the keyframe before it, so they are close together.
const KEY_EVERY: u32 = 12;
/// The still for lists of takes is this tall.
const STILL: u32 = 360;
/// Pictures are 8 MB each at 1080p. An encoder that is this far behind skips some.
const QUEUE: usize = 4;

type Done = Box<dyn FnOnce(bool) + Send>;

enum Msg {
    Picture(Arc<Raw>, u32),
    End(u32, Done),
}

pub struct Film {
    tx: SyncSender<Msg>,
    last: Option<u32>,
}

impl Film {
    /// `still` gets the first picture by itself, small, as one H.264 keyframe.
    pub fn start(path: PathBuf, fps: f64, still: Option<PathBuf>) -> Self {
        let (tx, rx) = sync_channel(QUEUE);
        std::thread::Builder::new().name("film".into()).spawn(move || run(&path, fps, still, rx)).expect("spawn film thread");
        Self { tx, last: None }
    }

    /// Each frame of the take gets the first picture that arrives during it. Frames without one show the picture before.
    pub fn add(&mut self, raw: &Arc<Raw>, frame: u32) {
        if self.last.is_some_and(|l| frame <= l) {
            return;
        }
        match self.tx.try_send(Msg::Picture(raw.clone(), frame)) {
            Ok(()) => self.last = Some(frame),
            Err(TrySendError::Full(_) | TrySendError::Disconnected(_)) => {}
        }
    }

    /// `done` hears whether there is a movie now. It runs on the film's own thread.
    pub fn finish(self, frames: usize, done: impl FnOnce(bool) + Send + 'static) {
        // The thread always gets to this one, so waiting for room in the queue is fine. It is a few frames at most.
        if let Err(e) = self.tx.send(Msg::End(frames as u32, Box::new(done))) {
            if let Msg::End(_, done) = e.0 {
                done(false);
            }
        }
    }
}

fn save_still(raw: &Raw, path: &Path) -> Result<()> {
    let small = raw.fit(STILL).map(|(w, h)| raw.scaled(w, h));
    let raw = small.as_ref().unwrap_or(raw);
    let mut enc = Session::new(raw.head.w, raw.head.h, 30, Purpose::Film).map_err(anyhow::Error::msg)?;
    enc.bitrate(nominal_bitrate(raw.head.w, raw.head.h, 30) * 4);
    let (_, nals) = enc.encode(raw, true).map_err(anyhow::Error::msg)?;
    std::fs::create_dir_all(path.parent().context("no folder")?)?;
    Ok(std::fs::write(path, crate::wire::video(raw.head.handle, true, raw.head.w, raw.head.h, 0, &nals))?)
}

fn run(path: &Path, fps: f64, still: Option<PathBuf>, rx: Receiver<Msg>) {
    let tmp = path.with_extension("mp4.tmp");
    let mut film: Option<(Session, Mp4)> = None;
    let mut size = (0, 0);
    let mut key = 0;
    let mut broken = false;
    for m in rx {
        match m {
            Msg::Picture(raw, frame) if !broken => {
                let r = (|| -> Result<()> {
                    if film.is_none() {
                        if let Some(Err(e)) = still.as_ref().map(|p| save_still(&raw, p)) {
                            eprintln!("motionstage: no still for this take: {e:#}");
                        }
                        size = (raw.head.w, raw.head.h);
                        let mut s = Session::new(size.0, size.1, fps.ceil() as u32, Purpose::Film).map_err(anyhow::Error::msg)?;
                        s.bitrate(nominal_bitrate(size.0, size.1, fps.ceil() as u32) / 4 * 5);
                        film = Some((s, Mp4::create(&tmp, size, fps)?));
                    }
                    let (enc, out) = film.as_mut().unwrap();
                    // The DCC may shrink its pictures when a scene gets heavy. A movie has one size.
                    let scaled = ((raw.head.w, raw.head.h) != size).then(|| raw.scaled(size.0, size.1));
                    let want = out.samples.is_empty() || frame - key >= KEY_EVERY;
                    let (is_key, nals) = enc.encode(scaled.as_ref().unwrap_or(&raw), want).map_err(anyhow::Error::msg)?;
                    if is_key {
                        key = frame;
                    }
                    if !nals.is_empty() {
                        out.add(frame, is_key, &nals)?;
                    }
                    Ok(())
                })();
                if let Err(e) = r {
                    eprintln!("motionstage: no video for this take: {e:#}");
                    broken = true;
                }
            }
            Msg::Picture(..) => {}
            Msg::End(frames, done) => {
                let saved = match film.take() {
                    Some((_, out)) if !broken => out.finish(frames).and_then(|()| Ok(std::fs::rename(&tmp, path)?)),
                    _ => Err(anyhow::anyhow!("no pictures arrived")),
                };
                if let Err(e) = &saved {
                    eprintln!("motionstage: {} was not saved: {e:#}", path.display());
                    let _ = std::fs::remove_file(&tmp);
                }
                return done(saved.is_ok());
            }
        }
    }
    let _ = std::fs::remove_file(&tmp); // nobody wants it any more
}

struct Sample {
    frame: u32,
    size: u32,
    key: bool,
}

/// Just enough of an MP4 writer: one H.264 track, pictures first and the index at the end.
struct Mp4 {
    f: BufWriter<File>,
    size: (u16, u16),
    /// Ticks per second. A frame is always 1000 ticks, so 23.976 stays exact.
    rate: u32,
    samples: Vec<Sample>,
    config: Vec<u8>,
}

fn boxed(kind: &[u8; 4], parts: &[&[u8]]) -> Vec<u8> {
    let n = 8 + parts.iter().map(|p| p.len()).sum::<usize>();
    let mut b = Vec::with_capacity(n);
    b.extend((n as u32).to_be_bytes());
    b.extend(kind);
    parts.iter().for_each(|p| b.extend(*p));
    b
}

fn words(w: &[u32]) -> Vec<u8> {
    w.iter().flat_map(|w| w.to_be_bytes()).collect()
}

/// Walks NAL units with four byte lengths in front.
fn nals(mut b: &[u8]) -> impl Iterator<Item = &[u8]> {
    std::iter::from_fn(move || {
        let n = u32::from_be_bytes(b.get(..4)?.try_into().ok()?) as usize;
        let nal = b.get(4..4 + n)?;
        b = &b[4 + n..];
        Some(nal)
    })
}

impl Mp4 {
    const FTYP: &'static [u8] = b"isom\x00\x00\x02\x00isomiso2avc1mp41";
    /// Where the pictures start: ftyp, then an mdat with a 64 bit length.
    const START: u64 = 8 + Self::FTYP.len() as u64 + 16;

    fn create(path: &Path, size: (u16, u16), fps: f64) -> Result<Self> {
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d).with_context(|| format!("cannot create {}", d.display()))?;
        }
        let mut f = BufWriter::with_capacity(1 << 18, File::create(path).with_context(|| format!("cannot write {}", path.display()))?);
        f.write_all(&boxed(b"ftyp", &[Self::FTYP]))?;
        f.write_all(&words(&[1]))?;
        f.write_all(b"mdat")?;
        f.write_all(&0u64.to_be_bytes())?;
        Ok(Self { f, size, rate: (fps * 1000.0).round() as u32, samples: vec![], config: vec![] })
    }

    fn add(&mut self, frame: u32, key: bool, body: &[u8]) -> Result<()> {
        let mut size = 0;
        let (mut sps, mut pps) = (None, None);
        for nal in nals(body) {
            match nal.first().map(|b| b & 31) {
                // These two belong in the index. Everything else is the picture.
                Some(7) => sps = Some(nal),
                Some(8) => pps = Some(nal),
                _ => {
                    self.f.write_all(&(nal.len() as u32).to_be_bytes())?;
                    self.f.write_all(nal)?;
                    size += 4 + nal.len() as u32;
                }
            }
        }
        if let (true, Some(s), Some(p)) = (self.config.is_empty(), sps, pps) {
            let mut c = vec![1, s[1], s[2], s[3], 0xff, 0xe1];
            for (i, n) in [s, p].into_iter().enumerate() {
                if i == 1 {
                    c.push(1);
                }
                c.extend((n.len() as u16).to_be_bytes());
                c.extend(n);
            }
            if s[1] >= 100 {
                c.extend([0xfd, 0xf8, 0xf8, 0]); // 4:2:0, 8 bits
            }
            self.config = c;
        }
        self.samples.push(Sample { frame, size, key });
        Ok(())
    }

    fn finish(mut self, frames: u32) -> Result<()> {
        anyhow::ensure!(!self.samples.is_empty() && !self.config.is_empty(), "no pictures arrived");
        // Nothing came in yet at the very start. The first picture stands in for that.
        self.samples[0].frame = 0;
        let end = frames.max(self.samples.last().unwrap().frame + 1);
        let bytes: u64 = self.samples.iter().map(|s| s.size as u64).sum();
        let moov = self.index(end);
        self.f.write_all(&moov)?;
        self.f.seek(SeekFrom::Start(Self::START - 8))?;
        self.f.write_all(&(bytes + 16).to_be_bytes())?;
        self.f.into_inner().map_err(|e| e.into_error())?.sync_data()?;
        Ok(())
    }

    fn index(&self, end: u32) -> Vec<u8> {
        let (w, h) = (self.size.0 as u32, self.size.1 as u32);
        let ticks = end.saturating_mul(1000);
        const UNITY: [u32; 9] = [0x10000, 0, 0, 0, 0x10000, 0, 0, 0, 0x40000000];

        // How long each picture stays, with repeats folded together.
        let mut runs: Vec<(u32, u32)> = vec![];
        for (i, s) in self.samples.iter().enumerate() {
            let d = (self.samples.get(i + 1).map_or(end, |n| n.frame) - s.frame) * 1000;
            match runs.last_mut() {
                Some(r) if r.1 == d => r.0 += 1,
                _ => runs.push((1, d)),
            }
        }
        let n = self.samples.len() as u32;
        let stts = boxed(b"stts", &[&words(&[0, runs.len() as u32]), &runs.iter().flat_map(|r| words(&[r.0, r.1])).collect::<Vec<_>>()]);
        let keys: Vec<u32> = (1..).zip(&self.samples).filter(|s| s.1.key).map(|s| s.0).collect();
        let stss = boxed(b"stss", &[&words(&[0, keys.len() as u32]), &words(&keys)]);
        let stsc = boxed(b"stsc", &[&words(&[0, 1, 1, 1, 1])]);
        let stsz = boxed(b"stsz", &[&words(&[0, 0, n]), &self.samples.iter().flat_map(|s| s.size.to_be_bytes()).collect::<Vec<_>>()]);
        let mut at = Self::START;
        let places: Vec<u8> = self.samples.iter().flat_map(|s| {
            let here = at;
            at += s.size as u64;
            here.to_be_bytes()
        }).collect();
        let co64 = boxed(b"co64", &[&words(&[0, n]), &places]);

        let mut entry = vec![0, 0, 0, 0, 0, 0, 0, 1];
        entry.extend([0; 16]);
        entry.extend(self.size.0.to_be_bytes());
        entry.extend(self.size.1.to_be_bytes());
        entry.extend(words(&[0x480000, 0x480000, 0]));
        entry.extend([0, 1]);
        entry.extend([0; 32]);
        entry.extend([0, 24, 0xff, 0xff]);
        let colr = boxed(b"colr", &[b"nclx", &[0, 1, 0, 1, 0, 1, 0]]);
        let avc1 = boxed(b"avc1", &[&entry, &boxed(b"avcC", &[&self.config]), &colr]);
        let stsd = boxed(b"stsd", &[&words(&[0, 1]), &avc1]);

        let stbl = boxed(b"stbl", &[&stsd, &stts, &stss, &stsc, &stsz, &co64]);
        let dref = boxed(b"dref", &[&words(&[0, 1]), &boxed(b"url ", &[&words(&[1])])]);
        let minf = boxed(b"minf", &[&boxed(b"vmhd", &[&words(&[1, 0, 0])]), &boxed(b"dinf", &[&dref]), &stbl]);
        let mdhd = boxed(b"mdhd", &[&words(&[0, 0, 0, self.rate, ticks, 0x55c40000])]);
        let hdlr = boxed(b"hdlr", &[&words(&[0, 0]), b"vide", &words(&[0, 0, 0]), b"MotionStage\0"]);
        let mdia = boxed(b"mdia", &[&mdhd, &hdlr, &minf]);
        let tkhd = boxed(b"tkhd", &[&words(&[3, 0, 0, 1, 0, ticks, 0, 0, 0, 0]), &words(&UNITY), &words(&[w << 16, h << 16])]);
        let trak = boxed(b"trak", &[&tkhd, &mdia]);
        let mvhd = boxed(b"mvhd", &[&words(&[0, 0, 0, self.rate, ticks, 0x10000, 0x1000000, 0, 0]), &words(&UNITY), &words(&[0; 6]), &words(&[2])]);
        boxed(b"moov", &[&mvhd, &trak])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::video::tests::picture;
    use std::sync::mpsc;
    use std::time::Duration;

    fn find<'a>(b: &'a [u8], path: &[&[u8; 4]]) -> &'a [u8] {
        let Some((want, rest)) = path.split_first() else { return b };
        let mut at = 0;
        while at + 8 <= b.len() {
            let n = u32::from_be_bytes(b[at..at + 4].try_into().unwrap()) as usize;
            let (n, head) = if n == 1 { (u64::from_be_bytes(b[at + 8..at + 16].try_into().unwrap()) as usize, 16) } else { (n, 8) };
            if &&b[at + 4..at + 8] == want {
                return find(&b[at + head..at + n], rest);
            }
            at += n;
        }
        panic!("no {:?}", String::from_utf8_lossy(*want));
    }

    fn numbers(b: &[u8]) -> Vec<u32> {
        b.chunks(4).map(|c| u32::from_be_bytes(c.try_into().unwrap())).collect()
    }

    #[test]
    fn a_film_sits_on_the_frames_of_the_take() {
        let dir = std::env::temp_dir().join(format!("msfilm-{}", crate::identity::random_id()));
        let path = dir.join("take.mp4");
        let mut film = Film::start(path.clone(), 24.0, Some(dir.join("take.pic")));
        // Starts late, skips a few, and has a smaller picture in the middle.
        let frames: Vec<u32> = (2..10).chain(14..40).collect();
        for &f in &frames {
            let (w, h) = if f == 20 { (320, 180) } else { (640, 360) };
            let raw = Arc::new(picture(w, h, f as u64));
            // A slow encoder is right to skip some, but this test is about where they land. So wait for room.
            let start = std::time::Instant::now();
            while film.last != Some(f) {
                assert!(start.elapsed() < Duration::from_secs(20), "the film thread is stuck");
                film.add(&raw, f);
                std::thread::sleep(Duration::from_millis(2));
            }
            film.add(&Arc::new(picture(w, h, 99)), f); // a second picture in the same frame is one too many
        }
        let (tx, rx) = mpsc::channel();
        film.finish(45, move |ok| tx.send(ok).unwrap());
        assert!(rx.recv_timeout(Duration::from_secs(10)).unwrap());

        let b = std::fs::read(&path).unwrap();
        let stbl = find(&b, &[b"moov", b"trak", b"mdia", b"minf", b"stbl"]);
        assert_eq!(numbers(find(stbl, &[b"stts"])), [0, 5, 1, 3000, 6, 1000, 1, 5000, 25, 1000, 1, 6000]);
        let sizes = numbers(find(stbl, &[b"stsz"]));
        assert_eq!(sizes[2] as usize, frames.len());
        assert_eq!(numbers(find(stbl, &[b"stss"]))[2], 1, "starts on a keyframe");
        assert!(numbers(find(stbl, &[b"stss"]))[1] >= 3);
        assert_eq!(sizes[3..].iter().sum::<u32>() as usize, find(&b, &[b"mdat"]).len());
        assert!(std::fs::read(dir.join("take.pic")).unwrap().len() > 100);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2, "nothing else is left behind");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_take_without_pictures_has_no_film() {
        let path = std::env::temp_dir().join(format!("msfilm-{}.mp4", crate::identity::random_id()));
        let (tx, rx) = mpsc::channel();
        Film::start(path.clone(), 24.0, None).finish(10, move |ok| tx.send(ok).unwrap());
        assert!(!rx.recv_timeout(Duration::from_secs(5)).unwrap());
        assert!(!path.exists());
    }
}
