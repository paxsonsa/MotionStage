//! How the connection of every device has been, one value a second for the last half hour.
use serde_json::{json, Value};
use std::collections::{BTreeMap, VecDeque};

use crate::stage::Id;

const KEEP: usize = 30 * 60;
/// Seconds that decide whether a device has trouble now.
const RECENT: usize = 4;
const BAD_LOSS: u32 = 4;
const BAD_RTT: u32 = 120;
/// Good seconds in a row until trouble counts as over.
const CALM: u32 = 6;

#[derive(Clone, Copy, Default)]
struct Second {
    /// Nothing was connected.
    away: bool,
    /// Milliseconds there and back.
    rtt: u16,
    /// Percent of the motion that never arrived.
    loss: u8,
    /// Pictures that made it to the device.
    fps: u8,
}

#[derive(Default)]
pub struct Signal {
    seconds: VecDeque<Second>,
    rtt: u32,
    got: u32,
    lost: u32,
    /// Moving a camera, but nothing came for a while.
    pub silent: bool,
    /// Since when it has trouble, in hub time.
    pub weak: Option<u64>,
    calm: u32,
}

impl Signal {
    pub fn round_trip(&mut self, ms: u32) {
        self.rtt = ms;
    }

    /// `skipped` samples between this one and the last never arrived.
    pub fn motion(&mut self, skipped: u32) {
        self.got += 1;
        self.lost += skipped.min(1000);
    }

    fn close(&mut self, online: bool, pictures: u32, now: u64) {
        let all = self.got + self.lost;
        let loss = if self.silent { 100 } else if all == 0 { 0 } else { (self.lost * 100).div_ceil(all) };
        (self.got, self.lost) = (0, 0);
        self.seconds.push_back(match online {
            true => Second { away: false, rtt: self.rtt.min(9999) as u16, loss: loss as u8, fps: pictures.min(255) as u8 },
            false => Second { away: true, ..Default::default() },
        });
        if self.seconds.len() > KEEP {
            self.seconds.pop_front();
        }
        let last: Vec<_> = self.seconds.iter().rev().take(RECENT).filter(|s| !s.away).collect();
        let loss = last.iter().map(|s| s.loss as u32).sum::<u32>() / last.len().max(1) as u32;
        // One slow answer is nothing, an app that just started gives a few of them.
        let slow = last.iter().filter(|s| s.rtt as u32 > BAD_RTT).count() > 1;
        if online && (slow || loss > BAD_LOSS) {
            self.weak.get_or_insert(now);
            self.calm = 0;
        } else {
            self.calm += 1;
            if self.calm >= CALM || !online {
                self.weak = None;
            }
        }
    }

    /// The last second, as [ms there and back, % lost, pictures], or null.
    pub fn latest(&self) -> Value {
        self.seconds.back().filter(|s| !s.away).map_or(Value::Null, |s| json!([s.rtt, s.loss, s.fps]))
    }
}

#[derive(Default)]
pub struct Signals {
    pub devices: BTreeMap<Id, Signal>,
    /// Milliseconds from a pose to its picture, which is how quick the DCC is.
    host: VecDeque<Option<u16>>,
    host_now: Option<u32>,
}

impl Signals {
    pub fn of(&mut self, device: &str) -> &mut Signal {
        self.devices.entry(device.into()).or_default()
    }

    pub fn host_took(&mut self, ms: u32) {
        self.host_now = Some(self.host_now.map_or(ms, |v| (v * 7 + ms) / 8));
    }

    /// Once a second. `online` says how many pictures reached each connected device.
    pub fn tick(&mut self, online: &BTreeMap<Id, u32>, now: u64) {
        online.keys().for_each(|id| { self.of(id); });
        for (id, s) in &mut self.devices {
            s.close(online.contains_key(id), online.get(id).copied().unwrap_or(0), now);
        }
        self.devices.retain(|_, s| s.seconds.iter().any(|s| !s.away));
        self.host.push_back(self.host_now.take().map(|v| v.min(9999) as u16));
        if self.host.len() > KEEP {
            self.host.pop_front();
        }
    }

    pub fn host_ms(&self) -> Option<u16> {
        self.host.iter().rev().take(5).find_map(|v| *v)
    }

    /// Everything, oldest first. The last value of each list is from the last second. -1 means it was not there.
    pub fn history(&self) -> Value {
        let devices: BTreeMap<_, _> = self.devices.iter().map(|(id, s)| {
            let list = |f: fn(&Second) -> i32| s.seconds.iter().map(|s| if s.away { -1 } else { f(s) }).collect::<Vec<_>>();
            (id, json!({"rtt": list(|s| s.rtt as i32), "loss": list(|s| s.loss as i32), "fps": list(|s| s.fps as i32)}))
        }).collect();
        json!({"devices": devices, "host": self.host.iter().map(|v| v.map_or(-1, |v| v as i32)).collect::<Vec<_>>()})
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_slow_answer_is_no_trouble() {
        let mut s = Signals::default();
        let mut second = |t: u64, ms: u32| {
            s.of("a").round_trip(ms);
            s.tick(&[("a".to_string(), 30)].into(), t);
            s.of("a").weak
        };
        assert_eq!([second(0, 900), second(1, 5), second(2, 5)], [None; 3], "the app was still starting");
        (3..9).for_each(|t| assert_eq!(second(t, 5), None));
        assert_eq!([second(9, 300), second(10, 300)], [None, Some(10)]);
    }

    #[test]
    fn trouble_starts_quickly_and_ends_slowly() {
        let mut s = Signals::default();
        let here: BTreeMap<Id, u32> = [("a".to_string(), 30)].into();
        let second = |s: &mut Signals, t: u64, lost: u32| {
            s.of("a").round_trip(8);
            (0..60 - lost).for_each(|_| s.of("a").motion(0));
            s.of("a").motion(lost);
            s.tick(&here, t);
        };
        (0..10).for_each(|t| second(&mut s, t, 0));
        assert_eq!((s.of("a").weak, s.of("a").latest()), (None, json!([8, 0, 30])));
        second(&mut s, 10, 1);
        assert_eq!(s.of("a").weak, None, "one lost sample is nothing");
        (11..15).for_each(|t| second(&mut s, t, 20));
        assert_eq!(s.of("a").weak, Some(11));
        (15..19).for_each(|t| second(&mut s, t, 0));
        assert!(s.of("a").weak.is_some());
        (19..28).for_each(|t| second(&mut s, t, 0));
        assert_eq!(s.of("a").weak, None);
        s.tick(&BTreeMap::new(), 28);
        assert_eq!(s.of("a").latest(), Value::Null);
        assert_eq!(s.history()["devices"]["a"]["rtt"].as_array().unwrap().last(), Some(&json!(-1)));
    }

    #[test]
    fn half_an_hour_is_kept() {
        let mut s = Signals::default();
        let here: BTreeMap<Id, u32> = [("a".to_string(), 30)].into();
        (0..2000).for_each(|t| s.tick(&here, t));
        assert_eq!(s.history()["devices"]["a"]["fps"].as_array().unwrap().len(), KEEP);
        (0..KEEP as u64).for_each(|t| s.tick(&BTreeMap::new(), t));
        assert!(s.devices.is_empty(), "long gone");
    }
}
