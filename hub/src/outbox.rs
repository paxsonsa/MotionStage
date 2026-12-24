//! Per-connection send queue. Control is ordered and never dropped, poses are
//! latest-wins, and pictures are paced: see `pace`.
use bytes::{Bytes, BytesMut};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::Notify;

use crate::wire;

const MAX_CONTROL: usize = 20_000;
/// This many pictures on their way, half of them for longer than they should be, is a full link.
/// One lost packet only holds up one picture, so it does not count as that.
const CROWD: usize = 4;
const SLOW: Duration = Duration::from_millis(40);
/// When to give up on a viewer that others leave behind. Everything after a keyframe needs it, so that gets more time.
const LATE: Duration = Duration::from_millis(400);
const LATE_KEY: Duration = Duration::from_secs(2);
const EASE_EVERY: Duration = Duration::from_millis(150);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pace {
    /// Another picture would only wait in line.
    pub full: bool,
    /// Time to lower the bitrate a step.
    pub ease: bool,
}

pub struct Frame {
    pub handle: u16,
    /// Counts up by one per picture sent to this viewer, so it can put them in order.
    pub seq: u32,
    pub priority: i32,
    pub body: Bytes,
    pub cancel: Arc<Notify>,
}

struct Flight {
    seq: u32,
    key: bool,
    since: Instant,
    cancel: Arc<Notify>,
}

#[derive(Default)]
struct Lane {
    seq: u32,
    need_key: bool,
    flights: VecDeque<Flight>,
    eased: Option<Instant>,
}

impl Lane {
    fn crowded(&self, now: Instant, rtt: Duration) -> bool {
        let f = &self.flights;
        f.len() >= CROWD && now.saturating_duration_since(f[f.len() / 2].since) > rtt + SLOW
    }

    fn give_up(&mut self) {
        self.flights.drain(..).for_each(|f| f.cancel.notify_one());
    }
}

#[derive(Default)]
pub struct Batch {
    pub poses: Vec<[u8; wire::POSE_LEN]>,
    pub control: Bytes,
    pub video: Vec<Frame>,
}

#[derive(Default)]
struct Queues {
    control: VecDeque<Bytes>,
    poses: BTreeMap<u16, [u8; wire::POSE_LEN]>,
    video: Vec<Frame>,
    lanes: HashMap<u16, Lane>,
    sent: i32,
    /// Pictures that arrived since somebody last asked.
    seen: u32,
    /// Round trip without queues in the way: the lowest seen, creeping up in case the network changed.
    rtt: Option<Duration>,
    closed: bool,
}

#[derive(Default)]
pub struct Outbox {
    q: Mutex<Queues>,
    wake: Notify,
}

impl Outbox {
    pub fn control(&self, b: Bytes) {
        let mut q = self.q.lock().unwrap();
        q.control.push_back(b);
        if q.control.len() > MAX_CONTROL {
            q.closed = true;
        }
        drop(q);
        self.wake.notify_one();
    }

    pub fn pose(&self, handle: u16, b: [u8; wire::POSE_LEN]) {
        self.q.lock().unwrap().poses.insert(handle, b);
        self.wake.notify_one();
    }

    /// Ask before encoding. A picture that is never made costs nothing, but every one made is needed
    /// to decode the next, so throwing it away later costs a keyframe.
    pub fn pace(&self, handle: u16) -> Pace {
        self.pace_at(Instant::now(), handle)
    }

    fn pace_at(&self, now: Instant, handle: u16) -> Pace {
        let mut q = self.q.lock().unwrap();
        let rtt = q.rtt.unwrap_or_default();
        let Some(lane) = q.lanes.get_mut(&handle) else { return Pace::default() };
        let full = lane.crowded(now, rtt);
        let ease = full && lane.eased.is_none_or(|t| now - t >= EASE_EVERY);
        if ease {
            lane.eased = Some(now);
        }
        Pace { full, ease }
    }

    /// Returns true when this viewer had to be left behind and needs a keyframe.
    pub fn video(&self, handle: u16, key: bool, body: Bytes) -> bool {
        let behind = self.video_at(Instant::now(), handle, key, body);
        self.wake.notify_one();
        behind
    }

    fn video_at(&self, now: Instant, handle: u16, key: bool, body: Bytes) -> bool {
        let mut q = self.q.lock().unwrap();
        let q = &mut *q;
        let lane = q.lanes.entry(handle).or_default();
        let mut behind = false;
        if lane.crowded(now, q.rtt.unwrap_or_default()) {
            let oldest = &lane.flights[0];
            if now - oldest.since > if oldest.key { LATE_KEY } else { LATE } {
                lane.give_up();
                lane.need_key = true;
                behind = true;
            }
        }
        if key {
            // Older pictures are no use to anyone who gets this one.
            lane.give_up();
            lane.need_key = false;
        }
        if lane.need_key {
            return behind;
        }
        let cancel = Arc::new(Notify::new());
        lane.flights.push_back(Flight { seq: lane.seq, key, since: now, cancel: cancel.clone() });
        q.video.push(Frame { handle, seq: lane.seq, priority: -(q.sent & 0x3fff_ffff), body, cancel });
        lane.seq = lane.seq.wrapping_add(1);
        q.sent = q.sent.wrapping_add(1);
        behind
    }

    /// The device has this picture, or we stopped sending it.
    pub fn arrived(&self, handle: u16, seq: u32, rtt: Duration) {
        let mut q = self.q.lock().unwrap();
        q.rtt = Some(q.rtt.map_or(rtt, |old| rtt.min(old + rtt.saturating_sub(old) / 256)));
        q.seen += 1;
        if let Some(l) = q.lanes.get_mut(&handle) {
            l.flights.retain(|f| f.seq != seq);
        }
    }

    pub fn take_seen(&self) -> u32 {
        std::mem::take(&mut self.q.lock().unwrap().seen)
    }

    /// A new viewer has nothing to decode against until a keyframe arrives.
    pub fn start_video(&self, handle: u16) {
        self.q.lock().unwrap().lanes.entry(handle).or_default().need_key = true;
    }

    pub fn close(&self) {
        self.q.lock().unwrap().closed = true;
        self.wake.notify_one();
    }

    /// Everything there is to write, or None once closed and drained.
    pub async fn next(&self) -> Option<Batch> {
        loop {
            {
                let mut q = self.q.lock().unwrap();
                if !q.control.is_empty() || !q.poses.is_empty() || !q.video.is_empty() {
                    let mut control = BytesMut::new();
                    q.control.drain(..).for_each(|c| control.extend_from_slice(&c));
                    return Some(Batch {
                        poses: std::mem::take(&mut q.poses).into_values().collect(),
                        control: control.freeze(),
                        video: std::mem::take(&mut q.video),
                    });
                }
                if q.closed {
                    return None;
                }
            }
            self.wake.notified().await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const B: Bytes = Bytes::from_static(b"f");
    const MS: Duration = Duration::from_millis(1);

    #[tokio::test]
    async fn poses_are_latest_wins_and_close_drains_first() {
        let o = Outbox::default();
        o.pose(1, [1; 44]);
        o.pose(1, [2; 44]);
        o.control(Bytes::from_static(b"denied"));
        o.close();
        let b = o.next().await.unwrap();
        assert_eq!((b.poses, &b.control[..]), (vec![[2; 44]], &b"denied"[..]));
        assert!(o.next().await.is_none());
    }

    const FINE: Pace = Pace { full: false, ease: false };

    #[tokio::test]
    async fn a_viewer_that_keeps_up_gets_every_picture_in_order() {
        let (o, t) = (Outbox::default(), Instant::now());
        o.start_video(1);
        o.video_at(t, 1, false, B);
        for i in 0..100u32 {
            assert_eq!(o.pace_at(t + i * 33 * MS, 1), FINE);
            assert!(!o.video_at(t + i * 33 * MS, 1, i == 0, B));
            let v = o.next().await.unwrap().video;
            assert_eq!((v.len(), v[0].seq), (1, i), "nothing is sent before the keyframe");
            o.arrived(1, i, 4 * MS);
        }
    }

    #[test]
    fn a_full_link_stops_new_pictures_and_keeps_the_ones_on_their_way() {
        let (o, t) = (Outbox::default(), Instant::now());
        let (mut made, mut eased) = (0, 0);
        for i in 0..60u32 {
            let p = o.pace_at(t + i * 33 * MS, 1);
            eased += p.ease as u32;
            if !p.full {
                assert!(!o.video_at(t + i * 33 * MS, 1, i == 0, B));
                made += 1;
            }
        }
        assert_eq!(made, CROWD, "two seconds of nothing arriving");
        assert!((10..14).contains(&eased), "{eased}");
        (0..CROWD as u32).for_each(|s| o.arrived(1, s, 4 * MS));
        assert_eq!(o.pace_at(t + 2000 * MS, 1), FINE);
    }

    #[test]
    fn one_lost_packet_is_not_a_full_link() {
        let (o, t) = (Outbox::default(), Instant::now());
        for i in 0..10u32 {
            assert_eq!(o.pace_at(t + i * 33 * MS, 1), FINE);
            assert!(!o.video_at(t + i * 33 * MS, 1, i == 0, B));
            if i != 3 {
                o.arrived(1, i, 4 * MS);
            }
        }
    }

    #[tokio::test]
    async fn a_viewer_others_leave_behind_restarts_on_a_keyframe() {
        let (o, t) = (Outbox::default(), Instant::now());
        o.video_at(t, 1, true, B);
        o.arrived(1, 0, MS);
        // Another viewer is fine, so pictures keep coming whatever this one's pace says.
        let behind: Vec<u32> = (1..20).filter(|i| o.video_at(t + i * 33 * MS, 1, false, B)).collect();
        assert_eq!(behind.len(), 1, "{behind:?}");
        let v = o.next().await.unwrap().video;
        tokio::time::timeout(MS, v.last().unwrap().cancel.notified()).await.expect("late pictures are cancelled");
        o.video_at(t + 700 * MS, 1, true, B);
        let v = o.next().await.unwrap().video;
        assert_eq!((v.len(), v[0].seq), (1, behind[0]));
    }
}
