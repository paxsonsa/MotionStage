//! Turns a tracked device into a subject's motion.
//!
//! Position is relative: walking moves the subject from wherever it was.
//! Heading is relative too, but tilt and roll follow gravity, so a level phone
//! is always a level camera.
use crate::stage::Lock;
use glam::{DQuat, DVec3};
use std::f64::consts::TAU;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub p: DVec3,
    pub q: DQuat,
}

impl Default for Pose {
    fn default() -> Self {
        Self { p: DVec3::ZERO, q: DQuat::IDENTITY }
    }
}

impl Pose {
    pub fn from_wire(v: [f32; 7]) -> Self {
        let v = v.map(f64::from);
        Self { p: DVec3::new(v[0], v[1], v[2]), q: DQuat::from_xyzw(v[3], v[4], v[5], v[6]).normalize() }
    }
    pub fn wire(&self) -> [f32; 7] {
        let (p, q) = (self.p.as_vec3(), self.q.as_quat());
        [p.x, p.y, p.z, q.x, q.y, q.z, q.w]
    }
    pub fn mix(&self, to: &Pose, k: f64) -> Pose {
        Pose { p: self.p.lerp(to.p, k), q: self.q.slerp(to.q, k).normalize() }
    }
}

/// Yaw of the view direction. Stays defined when looking straight up or down.
pub fn heading(q: DQuat) -> f64 {
    let f = q * DVec3::NEG_Z;
    let h = if f.x.hypot(f.z) > 0.17 {
        f
    } else {
        let up = q * DVec3::Y;
        if f.y < 0.0 { up } else { -up }
    };
    (-h.x).atan2(-h.z)
}

/// (yaw, pitch, roll) with q = Ry * Rx * Rz. Exact, unlike `heading`, which
/// trades exactness for calm near the poles.
fn split(q: DQuat) -> (f64, f64, f64) {
    let f = q * DVec3::NEG_Z;
    let yaw = if f.x.hypot(f.z) > 1e-5 { (-f.x).atan2(-f.z) } else { heading(q) };
    let level = DQuat::from_rotation_y(-yaw) * q;
    let f = level * DVec3::NEG_Z;
    let pitch = f.y.atan2(-f.z);
    let r = DQuat::from_rotation_x(-pitch) * level;
    (yaw, pitch, 2.0 * r.z.atan2(r.w))
}

fn join(yaw: f64, pitch: f64, roll: f64) -> DQuat {
    DQuat::from_rotation_y(yaw) * DQuat::from_rotation_x(pitch) * DQuat::from_rotation_z(roll)
}

/// One Euro filter: heavy smoothing when still, almost none when moving fast.
#[derive(Default)]
struct Steady {
    last: Option<(u64, Pose)>,
    v: f64,
    w: f64,
}

impl Steady {
    fn run(&mut self, target: Pose, t: u64, amount: f64, scale: f64) -> Pose {
        let Some((t0, prev)) = self.last.filter(|_| amount > 0.001) else {
            self.last = Some((t, target));
            (self.v, self.w) = (0.0, 0.0);
            return target;
        };
        let dt = (t.saturating_sub(t0) as f64 / 1e6).clamp(0.0005, 0.25);
        let alpha = |hz: f64| 1.0 / (1.0 + 1.0 / (TAU * hz * dt));
        self.v += alpha(2.0) * (prev.p.distance(target.p) / dt / scale - self.v);
        self.w += alpha(2.0) * (prev.q.angle_between(target.q) / dt - self.w);
        let floor = 12.0 * 0.04f64.powf(amount);
        let give = 1.0 - 0.75 * amount;
        let out = Pose {
            p: prev.p.lerp(target.p, alpha(floor + 6.0 * give * self.v)),
            q: prev.q.slerp(target.q, alpha(floor + 4.0 * give * self.w)).normalize(),
        };
        self.last = Some((t.max(t0), out));
        out
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tuning {
    pub scale: f64,
    pub steady: f64,
    pub lock: Lock,
}

const EASE_US: u64 = 350_000;

pub struct RigState {
    base: Pose,
    anchor: Option<Pose>,
    device: Option<Pose>,
    target: Pose,
    out: Pose,
    pub home: Pose,
    ease: Option<(Pose, u64)>,
    steady: Steady,
    pub tuning: Tuning,
    pub engaged: bool,
    pub drive: DVec3,
    /// rad/s
    pub turn: f64,
}

impl RigState {
    pub fn new(at: Pose, tuning: Tuning) -> Self {
        Self {
            base: at, anchor: None, device: None, target: at, out: at, home: at, ease: None,
            steady: Steady::default(), tuning, engaged: false, drive: DVec3::ZERO, turn: 0.0,
        }
    }

    pub fn out(&self) -> Pose {
        self.out
    }

    /// Continue from where the subject is now, whatever changed.
    fn rebase(&mut self, at: Pose, now: u64) {
        self.base = at;
        self.anchor = self.device;
        self.ease = Some((self.out, now));
        self.steady.last = None;
    }

    /// The host moved the subject, or a take is replaying it.
    pub fn place(&mut self, at: Pose) {
        self.base = at;
        self.anchor = self.device;
        self.target = at;
        self.out = at;
        self.ease = None;
        self.steady.last = None;
    }

    pub fn jump(&mut self, to: Pose, now: u64) {
        self.rebase(to, now);
        self.target = to;
    }

    pub fn engage(&mut self, on: bool, now: u64) {
        self.engaged = on;
        self.rebase(self.out, now);
    }

    pub fn tune(&mut self, tuning: Tuning, now: u64) {
        self.rebase(self.target, now);
        self.tuning = tuning;
    }

    /// A device reconnected: its tracking origin may have moved.
    pub fn forget_device(&mut self, now: u64) {
        self.device = None;
        self.rebase(self.out, now);
    }

    pub fn driving(&self) -> bool {
        self.engaged && (self.drive != DVec3::ZERO || self.turn != 0.0)
    }

    pub fn sample(&mut self, device: Pose, t: u64) -> Option<Pose> {
        self.device = Some(device);
        if self.anchor.is_none() {
            self.anchor = Some(device);
            self.ease = Some((self.out, t));
        }
        self.engaged.then(|| self.solve(t))
    }

    /// Advance the sticks by `dt` seconds.
    pub fn tick(&mut self, dt: f64, now: u64) -> Option<Pose> {
        if !self.driving() {
            return None;
        }
        if self.turn != 0.0 {
            // Pivot on the subject, not on the anchor it started from.
            let panned = match (&self.device, &self.anchor) {
                (Some(d), Some(a)) if !self.tuning.lock.pan => heading(d.q) - heading(a.q),
                _ => 0.0,
            };
            let q = DQuat::from_rotation_y(panned + self.turn * dt) * self.base.q;
            self.base = Pose { p: self.target.p, q: q.normalize() };
            self.anchor = self.device;
        }
        self.base.p += DQuat::from_rotation_y(heading(self.target.q)) * self.drive * dt;
        Some(self.solve(now))
    }

    fn solve(&mut self, t: u64) -> Pose {
        let Tuning { scale, steady, lock } = self.tuning;
        self.target = match (self.device, self.anchor) {
            (Some(d), Some(a)) => {
                let (yaw_a, yaw_b) = (heading(a.q), heading(self.base.q));
                let mut step = DQuat::from_rotation_y(-yaw_a) * (d.p - a.p) * scale;
                if lock.truck { step.x = 0.0 }
                if lock.boom { step.y = 0.0 }
                if lock.dolly { step.z = 0.0 }
                let mut q = DQuat::from_rotation_y(yaw_b - yaw_a) * d.q;
                if lock.pan || lock.tilt || lock.roll {
                    let (yaw, pitch, roll) = split(q);
                    q = join(
                        if lock.pan { yaw_b } else { yaw },
                        if lock.tilt { split(self.base.q).1 } else { pitch },
                        if lock.roll { 0.0 } else { roll },
                    );
                }
                Pose { p: self.base.p + DQuat::from_rotation_y(yaw_b) * step, q: q.normalize() }
            }
            _ => self.base,
        };
        let mut want = self.target;
        if let Some((from, t0)) = self.ease {
            let k = t.saturating_sub(t0) as f64 / EASE_US as f64;
            if k >= 1.0 {
                self.ease = None;
            } else {
                want = from.mix(&want, k * k * (3.0 - 2.0 * k));
            }
        }
        self.out = self.steady.run(want, t, steady, scale.max(1e-3));
        self.out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::{FRAC_PI_2, PI};

    const LATER: u64 = 10_000_000;

    fn plain() -> Tuning {
        Tuning { scale: 1.0, steady: 0.0, lock: Lock::default() }
    }
    fn at(x: f64, y: f64, z: f64, yaw: f64, pitch: f64, roll: f64) -> Pose {
        Pose { p: DVec3::new(x, y, z), q: join(yaw, pitch, roll) }
    }
    fn close(a: Pose, b: Pose) {
        assert!(a.p.distance(b.p) < 1e-6 && a.q.angle_between(b.q) < 1e-3, "{a:?} != {b:?}");
    }
    fn live(subject: Pose, device: Pose, tuning: Tuning) -> RigState {
        let mut r = RigState::new(subject, tuning);
        r.sample(device, 0);
        r.engage(true, 0);
        r
    }

    #[test]
    fn split_and_join_are_inverse() {
        for (y, p, r) in [(0.3, -0.7, 0.2), (-3.0, 1.3, -0.4), (2.0, -1.5, 1.0), (1.0, -1.45, 0.0)] {
            let (a, b, c) = split(join(y, p, r));
            assert!(join(a, b, c).angle_between(join(y, p, r)) < 1e-6);
        }
    }

    #[test]
    fn walking_forward_dollies_along_the_subjects_heading() {
        // Subject faces -X (yaw 90), device faces -Z. Device walks forward 1 m.
        let mut r = live(at(5.0, 1.0, 5.0, FRAC_PI_2, 0.0, 0.0), at(0.0, 1.5, 0.0, 0.0, 0.0, 0.0), plain());
        let out = r.sample(at(0.0, 1.5, -1.0, 0.0, 0.0, 0.0), LATER).unwrap();
        close(out, at(4.0, 1.0, 5.0, FRAC_PI_2, 0.0, 0.0));
    }

    #[test]
    fn heading_is_relative_but_tilt_and_roll_follow_gravity() {
        let mut r = live(at(0.0, 0.0, 0.0, 1.0, 0.8, 0.0), at(0.0, 0.0, 0.0, -2.0, 0.0, 0.0), plain());
        let out = r.sample(at(0.0, 0.0, 0.0, -1.9, 0.2, 0.1), LATER).unwrap();
        close(out, at(0.0, 0.0, 0.0, 1.1, 0.2, 0.1));
    }

    #[test]
    fn engaging_eases_instead_of_snapping() {
        let s = at(1.0, 2.0, 3.0, 0.0, 0.9, 0.0);
        let mut r = live(s, at(9.0, 9.0, 9.0, 2.0, 0.0, 0.0), plain());
        close(r.sample(at(9.0, 9.0, 9.0, 2.0, 0.0, 0.0), 0).unwrap(), s);
    }

    #[test]
    fn holding_ignores_the_device_and_resumes_without_a_jump() {
        let d = at(0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
        let mut r = live(at(1.0, 0.0, 0.0, 0.0, 0.0, 0.0), d, plain());
        r.sample(d, LATER);
        r.engage(false, LATER);
        let moved = at(3.0, 0.0, 3.0, 1.0, 0.0, 0.0);
        assert!(r.sample(moved, LATER).is_none());
        r.engage(true, LATER);
        close(r.sample(moved, 2 * LATER).unwrap(), at(1.0, 0.0, 0.0, 0.0, 0.0, 0.0));
    }

    #[test]
    fn scale_change_keeps_position_then_applies() {
        let mut r = live(Pose::default(), Pose::default(), plain());
        let d = at(1.0, 0.0, 0.0, 0.0, 0.0, 0.0);
        r.sample(d, LATER);
        r.tune(Tuning { scale: 10.0, ..plain() }, LATER);
        close(r.sample(d, 2 * LATER).unwrap(), d);
        close(r.sample(at(1.5, 0.0, 0.0, 0.0, 0.0, 0.0), 2 * LATER).unwrap(), at(6.0, 0.0, 0.0, 0.0, 0.0, 0.0));
    }

    #[test]
    fn locks_hold_their_axis() {
        let lock = Lock { roll: true, boom: true, pan: true, ..Lock::default() };
        let mut r = live(at(0.0, 1.0, 0.0, 0.5, 0.0, 0.0), Pose::default(), Tuning { lock, ..plain() });
        let out = r.sample(at(0.0, 1.0, 0.0, 0.7, 0.3, 0.4), LATER).unwrap();
        close(out, at(0.0, 1.0, 0.0, 0.5, 0.3, 0.0));
    }

    #[test]
    fn stick_forward_follows_the_view_and_turn_pivots_in_place() {
        let mut r = live(at(2.0, 0.0, 0.0, FRAC_PI_2, 0.0, 0.0), Pose::default(), plain());
        r.drive = DVec3::new(0.0, 0.0, -1.0);
        for i in 0..100 {
            r.tick(0.01, LATER + i * 10_000);
        }
        close(r.out(), at(1.0, 0.0, 0.0, FRAC_PI_2, 0.0, 0.0));
        r.drive = DVec3::ZERO;
        r.turn = PI / 2.0;
        // The device has also wandered off its anchor, which used to be the pivot.
        r.sample(at(0.0, 0.0, -1.0, 0.3, 0.0, 0.0), 2 * LATER);
        let before = r.out();
        for i in 0..100 {
            r.tick(0.01, 2 * LATER + i * 10_000);
        }
        close(r.out(), Pose { p: before.p, q: DQuat::from_rotation_y(FRAC_PI_2) * before.q });
    }

    #[test]
    fn steadying_removes_jitter_and_still_arrives() {
        let mut r = live(Pose::default(), Pose::default(), Tuning { steady: 0.6, ..plain() });
        let (mut lo, mut hi) = (f64::MAX, f64::MIN);
        for i in 0..240u64 {
            let x = if i % 2 == 0 { 0.002 } else { -0.002 };
            let o = r.sample(at(x, 0.0, 0.0, 0.0, 0.0, 0.0), LATER + i * 16_667).unwrap();
            if i > 60 {
                lo = lo.min(o.p.x);
                hi = hi.max(o.p.x);
            }
        }
        assert!(hi - lo < 0.001, "jitter {}", hi - lo);
        let mut o = Pose::default();
        for i in 240..400u64 {
            o = r.sample(at(1.0, 0.0, 0.0, 0.0, 0.0, 0.0), LATER + i * 16_667).unwrap();
        }
        assert!((o.p.x - 1.0).abs() < 0.01, "{}", o.p.x);
    }
}
