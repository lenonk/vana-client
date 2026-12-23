//! The controllers' laser (ours): one hand points at the UI, the pointer follows the window pixel it meets and its
//! trigger clicks there. Pulling the other hand's trigger hands the laser over (and clicks, on the UI); that pull is
//! the laser's, as is a trigger pointing at the UI, never the pad's. The beam is in the theme's accent colour, with a dot where it
//! meets the UI. The rays are steadied: while the runtime has lost a controller's position the last tracked one is
//! held (the runtime's own guess drifts), the beam glides back when it is found, and jitter is filtered out of slow
//! aims without lagging fast ones.

use super::input::{Hand, State};
use glam::Vec3;

/// The trigger's pull that presses, and the pull it must fall under to let go.
const PRESS: f32 = 0.6;
const LET_GO: f32 = 0.4;
/// The beam's length when it meets neither the UI nor the surface the UI is on (metres).
const FAR: f32 = 3.0;
/// How fast the beam glides to where a controller is found again (the time constant, seconds).
const GLIDE: f32 = 0.12;
/// The pointer moves once the laser's pixel has moved this far (the filter's tail would move it every frame).
const MOVE_PX: f32 = 0.5;
/// The jitter filter (one euro: cutoff in Hz, rising with speed) for the aim's direction (per radian a second) and its
/// position (per metre a second), and for the speed itself.
const DIR_FILTER: (f32, f32) = (1.5, 8.0);
const POS_FILTER: (f32, f32) = (1.5, 20.0);
const SPEED_CUTOFF: f32 = 1.0;
/// Where a controller whose position is not tracked is taken to be, from the head (metres; right, up, ahead negative),
/// for the right hand; the left's is mirrored.
const ARM: Vec3 = Vec3::new(0.18, -0.45, -0.3);
/// A held click keeps the pointer where it pressed until the aim turns this far (radians): a pull jerks the hand.
const STEADY: f32 = 1.0 * std::f32::consts::PI / 180.0;

/// What the laser does to the window's pointer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Act {
    Move([f32; 2]),
    Press,
    Release,
}

/// The beam drawn: from, along, how long, and the window pixel it meets the UI at.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Beam {
    pub from: Vec3,
    pub dir: Vec3,
    pub length: f32,
    pub at: Option<[f32; 2]>,
}

pub struct Laser {
    /// The pointing hand (0 left, 1 right).
    hand: usize,
    pulled: [bool; 2],
    held: bool,
    /// The hand whose pull handed it the laser off the UI, until let go.
    switch: Option<usize>,
    /// The aim when the click pressed, until it turns past STEADY.
    steady: Option<Vec3>,
    at: Option<[f32; 2]>,
    acts: Vec<Act>,
    /// Each trigger as the laser's this frame.
    taken: [bool; 2],
    beam: Option<Beam>,
    /// Per hand: the last tracked position, whether it is tracked now, the last ray, the glide still to go (origin,
    /// direction) and the filters on the origin and direction.
    origin: [Option<Vec3>; 2],
    tracked: [bool; 2],
    last: [Option<(Vec3, Vec3)>; 2],
    glide: [(Vec3, Vec3); 2],
    smooth: [[Smooth; 2]; 2],
}

impl Default for Laser {
    fn default() -> Self {
        Self {
            hand: 1,
            pulled: [false; 2],
            held: false,
            switch: None,
            steady: None,
            at: None,
            acts: Vec::new(),
            taken: [false; 2],
            beam: None,
            origin: [None; 2],
            tracked: [false; 2],
            last: [None; 2],
            glide: [(Vec3::ZERO, Vec3::ZERO); 2],
            smooth: Default::default(),
        }
    }
}

impl Laser {
    /// One frame: the hands, their rays (`rays`), where each meets the UI (window pixel, distance) and, off it, how
    /// far the surface the UI is on is (where the beam ends).
    pub fn step(
        &mut self,
        hands: &State,
        rays: [Option<(Vec3, Vec3)>; 2],
        hits: [Option<([f32; 2], f32)>; 2],
        ends: [Option<f32>; 2],
    ) {
        let mut pressed = [false; 2];
        for (i, h) in hands.iter().enumerate() {
            let pull = if h.active { h.trigger } else { 0.0 };
            let was = self.pulled[i];
            self.pulled[i] = if was { pull > LET_GO } else { pull > PRESS };
            pressed[i] = self.pulled[i] && !was;
        }
        let other = 1 - self.hand;
        if !self.held && pressed[other] {
            self.hand = other;
            log::info!("VR: the laser goes to the {} hand", SIDES[other]);
            // Off the UI the pull only hands the laser over: kept from the pad until let go.
            self.switch = hits[other].is_none().then_some(other);
        }
        if self.switch.is_some_and(|i| !self.pulled[i]) {
            self.switch = None;
        }
        let h = self.hand;
        let aim = rays[h].map(|r| r.1);
        if let (Some(from), Some(dir)) = (self.steady, aim)
            && from.angle_between(dir) > STEADY
        {
            self.steady = None;
        }
        if let Some((px, _)) = hits[h]
            && self.at.is_none_or(|a| (a[0] - px[0]).abs().max((a[1] - px[1]).abs()) >= MOVE_PX)
            && self.steady.is_none()
        {
            self.acts.push(Act::Move(px));
            self.at = Some(px);
        }
        if !self.held && pressed[h] && hits[h].is_some() && self.switch.is_none() {
            self.acts.push(Act::Press);
            (self.held, self.steady) = (true, aim);
        } else if self.held && !self.pulled[h] {
            self.acts.push(Act::Release);
            (self.held, self.steady) = (false, None);
        }
        self.taken = [0, 1].map(|i| hits[i].is_some() || (self.held && i == h) || self.switch == Some(i));
        self.beam = rays[h].map(|(from, dir)| Beam {
            from,
            dir,
            length: hits[h].map(|(_, t)| t).or(ends[h]).unwrap_or(FAR),
            at: hits[h].map(|(px, _)| px),
        });
    }

    /// Nothing to point at (no UI shown): a held click lets go.
    pub fn idle(&mut self) {
        if std::mem::take(&mut self.held) {
            self.acts.push(Act::Release);
        }
        self.steady = None;
        (self.taken, self.beam) = ([false; 2], None);
    }

    pub fn take_acts(&mut self) -> Vec<Act> {
        std::mem::take(&mut self.acts)
    }

    /// Whether each hand's trigger belongs to the laser this frame (kept from the pad).
    pub fn taken(&self) -> [bool; 2] {
        self.taken
    }

    pub fn beam(&self) -> Option<Beam> {
        self.beam
    }

    /// The hand holding a click.
    pub fn holding(&self) -> Option<usize> {
        self.held.then_some(self.hand)
    }

    /// Both hands' rays this frame, `dt` seconds on (`ray`, steadied).
    pub fn rays(&mut self, hands: &State, head: Option<(Vec3, f32)>, dt: f32) -> [Option<(Vec3, Vec3)>; 2] {
        [0, 1].map(|i| {
            let h = &hands[i];
            let Some((raw, dir)) = ray(h) else {
                (self.origin[i], self.last[i], self.smooth[i]) = (None, None, Default::default());
                return None;
            };
            // Lost: held where last tracked (never tracked yet: an arm's reach below the head).
            let from = match (h.tracked, self.origin[i], head) {
                (true, ..) => {
                    self.origin[i] = Some(raw);
                    raw
                }
                (false, Some(held), _) => held,
                (false, None, Some(head)) => arm(i, head),
                (false, None, None) => raw,
            };
            // Found again (or lost): from the last ray, gliding to the new one.
            if h.tracked != self.tracked[i] {
                self.tracked[i] = h.tracked;
                if let Some((f, d)) = self.last[i] {
                    self.glide[i] = (f - from, d - dir);
                    if h.tracked && f.distance(from) > 0.1 {
                        log::info!(
                            "VR: the {} controller found {:.0} cm from where it was held",
                            SIDES[i],
                            f.distance(from) * 100.0
                        );
                    }
                }
            }
            let k = (-dt.max(0.0) / GLIDE).exp();
            let g = &mut self.glide[i];
            (g.0, g.1) = (g.0 * k, g.1 * k);
            let (from, dir) = (from + g.0, (dir + g.1).try_normalize().unwrap_or(dir));
            self.last[i] = Some((from, dir));
            let [p, d] = &mut self.smooth[i];
            let from = p.step(from, dt, POS_FILTER);
            let dir = d.step(dir, dt, DIR_FILTER).try_normalize().unwrap_or(dir);
            Some((from, dir))
        })
    }
}

/// The one euro filter (Casiez, Roussel and Vogel, 2012) on a vector: smooth when slow, quick when fast.
#[derive(Clone, Copy, Default)]
struct Smooth {
    x: Option<Vec3>,
    speed: Vec3,
}

impl Smooth {
    fn step(&mut self, v: Vec3, dt: f32, (min_cutoff, beta): (f32, f32)) -> Vec3 {
        let Some(prev) = self.x.filter(|_| dt > 0.0) else {
            self.x = Some(v);
            return v;
        };
        let alpha = |cutoff: f32| 1.0 / (1.0 + 1.0 / (std::f32::consts::TAU * cutoff * dt));
        self.speed += ((v - prev) / dt - self.speed) * alpha(SPEED_CUTOFF);
        let x = prev + (v - prev) * alpha(min_cutoff + beta * self.speed.length());
        self.x = Some(x);
        x
    }
}

const SIDES: [&str; 2] = ["left", "right"];

/// The aim of `hand` as the runtime gives it: from, along.
pub fn ray(hand: &Hand) -> Option<(Vec3, Vec3)> {
    let p = hand.aim.filter(|_| hand.active)?;
    let (o, q) = (p.orientation, p.position);
    Some((Vec3::new(q.x, q.y, q.z), glam::Quat::from_xyzw(o.x, o.y, o.z, o.w) * Vec3::NEG_Z))
}

/// Where hand `side` (0 left) is taken to be before its position is ever tracked: an arm's reach below the head
/// (`head`: where, heading).
fn arm(side: usize, (at, yaw): (Vec3, f32)) -> Vec3 {
    let arm = if side == 0 { ARM * Vec3::new(-1.0, 1.0, 1.0) } else { ARM };
    at + glam::Quat::from_rotation_y(yaw) * arm
}

/// The beam's image (premultiplied, gamma-encoded RGBA): pixels across, along (the far end first).
pub const BEAM_PX: [u32; 2] = [16, 256];
/// The dot's image, square.
pub const DOT_PX: u32 = 32;

/// The beam in `colour`: a bright core with soft edges, strongest at the controller, fading along to a third.
pub fn beam_pixels(colour: [u8; 3]) -> Vec<u8> {
    let [w, h] = BEAM_PX;
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        let near = y as f32 / (h - 1) as f32;
        let along = 0.35 + 0.65 * near;
        for x in 0..w {
            let off = ((x as f32 + 0.5) / w as f32 * 2.0 - 1.0).abs();
            let across = (1.0 - off).clamp(0.0, 1.0).powf(0.6);
            let core = (1.0 - off * 3.0).clamp(0.0, 1.0) * 0.5;
            out.extend(premultiplied(mix(colour, [255; 3], core), along * across * 0.9));
        }
    }
    out
}

/// The dot in `colour`: a light centre, the colour round it and a dark rim, so it shows on any window.
pub fn dot_pixels(colour: [u8; 3]) -> Vec<u8> {
    let n = DOT_PX;
    let mut out = Vec::with_capacity((n * n * 4) as usize);
    let r = n as f32 / 2.0;
    for y in 0..n {
        for x in 0..n {
            let d = Vec3::new(x as f32 + 0.5 - r, y as f32 + 0.5 - r, 0.0).length() / r;
            let alpha = ((1.0 - d) * r / 1.5).clamp(0.0, 1.0);
            let c = if d > 0.78 {
                colour.map(|v| (v as f32 * 0.3) as u8)
            } else {
                mix(colour, [255; 3], (0.55 - d).clamp(0.0, 0.55))
            };
            out.extend(premultiplied(c, alpha));
        }
    }
    out
}

fn mix(a: [u8; 3], b: [u8; 3], t: f32) -> [u8; 3] {
    [0, 1, 2].map(|i| (a[i] as f32 + (b[i] as f32 - a[i] as f32) * t).round() as u8)
}

fn premultiplied(c: [u8; 3], a: f32) -> [u8; 4] {
    let a = a.clamp(0.0, 1.0);
    [c[0], c[1], c[2], 255].map(|v| (v as f32 * a).round() as u8)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xr::input::Hand;
    use openxr as xr;

    fn hands(left: f32, right: f32) -> State {
        let h =
            |t| Hand { active: true, tracked: true, trigger: t, aim: Some(xr::Posef::IDENTITY), ..Default::default() };
        [h(left), h(right)]
    }

    fn step(l: &mut Laser, hands: &State, hits: [Option<([f32; 2], f32)>; 2]) {
        l.step(hands, [0, 1].map(|i| ray(&hands[i])), hits, [None, Some(2.0)]);
    }

    #[test]
    fn the_trigger_clicks_where_the_laser_points() {
        let mut l = Laser::default();
        let on = Some(([100.0, 50.0], 1.2));
        step(&mut l, &hands(0.0, 0.0), [None, on]);
        assert_eq!(l.take_acts(), [Act::Move([100.0, 50.0])]);
        assert_eq!(l.taken(), [false, true]);
        assert_eq!(l.beam().map(|b| (b.length, b.at)), Some((1.2, Some([100.0, 50.0]))));
        step(&mut l, &hands(0.0, 0.7), [None, on]);
        assert_eq!(l.take_acts(), [Act::Press]);
        // Held off the UI: still the laser's, and it lets go there.
        step(&mut l, &hands(0.0, 0.5), [None, None]);
        assert_eq!((l.take_acts(), l.taken()), (vec![], [false, true]));
        step(&mut l, &hands(0.0, 0.1), [None, None]);
        assert_eq!((l.take_acts(), l.taken()), (vec![Act::Release], [false, false]));
        // Off the UI: on to the surface it is on.
        assert_eq!(l.beam().map(|b| (b.length, b.at)), Some((2.0, None)));
        // Off the UI, a pull is the pad's.
        step(&mut l, &hands(0.0, 1.0), [None, None]);
        assert!(l.take_acts().is_empty());
    }

    #[test]
    fn a_held_click_holds_the_pointer_still_through_a_jerk() {
        let mut l = Laser::default();
        let turned = |deg: f32, t: f32| {
            let q = glam::Quat::from_rotation_y(deg.to_radians());
            let mut h = hands(0.0, t);
            h[1].aim = Some(xr::Posef {
                orientation: xr::Quaternionf { x: q.x, y: q.y, z: q.z, w: q.w },
                position: xr::Vector3f::default(),
            });
            h
        };
        step(&mut l, &turned(0.0, 0.0), [None, Some(([100.0, 50.0], 1.0))]);
        step(&mut l, &turned(0.0, 1.0), [None, Some(([100.0, 50.0], 1.0))]);
        assert_eq!(l.take_acts(), [Act::Move([100.0, 50.0]), Act::Press]);
        step(&mut l, &turned(0.5, 1.0), [None, Some(([120.0, 50.0], 1.0))]);
        assert!(l.take_acts().is_empty());
        // Turned on past it: a drag.
        step(&mut l, &turned(2.0, 1.0), [None, Some(([140.0, 50.0], 1.0))]);
        assert_eq!(l.take_acts(), [Act::Move([140.0, 50.0])]);
        step(&mut l, &turned(1.0, 1.0), [None, Some(([120.0, 50.0], 1.0))]);
        assert_eq!(l.take_acts(), [Act::Move([120.0, 50.0])]);
    }

    #[test]
    fn a_lost_position_is_held_and_the_beam_glides_back() {
        let mut l = Laser::default();
        let at = |x: f32, tracked: bool| {
            let mut h = hands(0.0, 0.0);
            h[1].tracked = tracked;
            h[1].aim = Some(xr::Posef { position: xr::Vector3f { x, y: 0.0, z: 0.0 }, ..xr::Posef::IDENTITY });
            h
        };
        let head = Some((Vec3::new(0.0, 1.6, 0.0), 0.0));
        let from = |l: &mut Laser, h: &State, dt: f32| l.rays(h, head, dt)[1].unwrap().0;
        // Never tracked: an arm's reach.
        assert_eq!(from(&mut l, &at(5.0, false), 0.0), Vec3::new(0.0, 1.6, 0.0) + ARM);
        let mut l = Laser::default();
        assert_eq!(from(&mut l, &at(0.3, true), 0.0).x, 0.3);
        // Lost, the runtime's guess drifting away: held.
        for x in [0.35, 0.5, 0.8, 1.0] {
            assert_eq!(from(&mut l, &at(x, false), 0.0).x, 0.3);
        }
        // Found 20 cm on: no jump, there within half a second.
        let dt = 1.0 / 90.0;
        let first = from(&mut l, &at(0.5, true), dt).x;
        assert!(first < 0.32, "{first}");
        let mut x = first;
        for _ in 0..45 {
            x = from(&mut l, &at(0.5, true), dt).x;
        }
        assert!((x - 0.5).abs() < 0.005, "{x}");
    }

    #[test]
    fn slow_jitter_is_filtered_and_fast_moves_are_not() {
        let mut s = Smooth::default();
        let dt = 1.0 / 90.0;
        s.step(Vec3::ZERO, dt, DIR_FILTER);
        // A tremble of 0.002 rad back and forth.
        let mut worst: f32 = 0.0;
        for i in 0..90 {
            let v = Vec3::X * if i % 2 == 0 { 0.002 } else { -0.002 };
            worst = worst.max(s.step(v, dt, DIR_FILTER).length());
        }
        assert!(worst < 0.0006, "{worst}");
        // A sweep at 2 rad/s: within 0.03 rad (about one window's width in pixels at 30) once under way.
        let mut x = 0.0;
        for _ in 0..90 {
            x += 2.0 * dt;
            let got = s.step(Vec3::X * x, dt, DIR_FILTER);
            if x > 0.5 {
                assert!((got.x - x).abs() < 0.03, "{} {x}", got.x);
            }
        }
    }

    #[test]
    fn the_images_are_premultiplied_and_round() {
        let b = beam_pixels([200, 100, 50]);
        assert_eq!(b.len(), (BEAM_PX[0] * BEAM_PX[1] * 4) as usize);
        assert!(b.chunks(4).all(|p| p[0] <= p[3] && p[1] <= p[3] && p[2] <= p[3]));
        let d = dot_pixels([200, 100, 50]);
        let at = |x: u32, y: u32| d[((y * DOT_PX + x) * 4 + 3) as usize];
        assert_eq!((at(0, 0), at(DOT_PX / 2, DOT_PX / 2)), (0, 255));
    }

    #[test]
    fn the_other_trigger_off_the_ui_takes_the_laser_and_not_the_pad() {
        let mut l = Laser::default();
        step(&mut l, &hands(0.0, 0.0), [None, None]);
        step(&mut l, &hands(1.0, 0.0), [None, None]);
        assert_eq!((l.take_acts(), l.taken(), l.hand), (vec![], [true, false], 0));
        // Held, then let go: the next pull off the UI is the pad's.
        step(&mut l, &hands(1.0, 0.0), [None, None]);
        assert_eq!(l.taken(), [true, false]);
        step(&mut l, &hands(0.0, 0.0), [None, None]);
        step(&mut l, &hands(1.0, 0.0), [None, None]);
        assert_eq!((l.taken(), l.hand), ([false, false], 0));
        // And back.
        step(&mut l, &hands(1.0, 1.0), [None, None]);
        assert_eq!((l.taken(), l.hand), ([false, true], 1));
    }

    #[test]
    fn the_other_trigger_on_the_ui_takes_the_laser() {
        let mut l = Laser::default();
        step(&mut l, &hands(0.0, 0.0), [Some(([10.0, 10.0], 1.0)), Some(([500.0, 50.0], 1.0))]);
        assert_eq!(l.take_acts(), [Act::Move([500.0, 50.0])]);
        step(&mut l, &hands(0.9, 0.0), [Some(([10.0, 10.0], 1.0)), Some(([500.0, 50.0], 1.0))]);
        assert_eq!(l.take_acts(), [Act::Move([10.0, 10.0]), Act::Press]);
        assert_eq!(l.taken(), [true, true]);
    }
}
