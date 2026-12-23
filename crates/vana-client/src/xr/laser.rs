//! The controllers' laser (ours): one hand points at the UI, the pointer follows the window pixel it meets and its
//! trigger clicks there. Pulling the other hand's trigger while it points at the UI hands the laser over. A trigger
//! pointing at the UI is the laser's, not the pad's. The beam shows only while it meets the UI (or holds a click),
//! in the theme's accent colour, with a dot where it meets.

use super::input::{Hand, State};
use glam::Vec3;

/// The trigger's pull that presses, and the pull it must fall under to let go.
const PRESS: f32 = 0.6;
const LET_GO: f32 = 0.4;
/// The beam's length while a held click is off the UI (metres).
const STUB: f32 = 0.4;
/// Where a controller whose position is not tracked is taken to be, from the head (metres; right, up, ahead negative),
/// for the right hand; the left's is mirrored.
const ARM: Vec3 = Vec3::new(0.18, -0.45, -0.3);
/// A held click keeps the pointer where it pressed until the aim turns this far (radians): a pull jerks the hand.
const STEADY: f32 = 1.5 * std::f32::consts::PI / 180.0;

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
    /// The aim when the click pressed, until it turns past STEADY.
    steady: Option<Vec3>,
    at: Option<[f32; 2]>,
    acts: Vec<Act>,
    /// Each trigger as the laser's this frame.
    taken: [bool; 2],
    beam: Option<Beam>,
}

impl Default for Laser {
    fn default() -> Self {
        Self {
            hand: 1,
            pulled: [false; 2],
            held: false,
            steady: None,
            at: None,
            acts: Vec::new(),
            taken: [false; 2],
            beam: None,
        }
    }
}

impl Laser {
    /// One frame: the hands, their rays (`ray`) and where each meets the UI (window pixel, distance).
    pub fn step(&mut self, hands: &State, rays: [Option<(Vec3, Vec3)>; 2], hits: [Option<([f32; 2], f32)>; 2]) {
        let mut pressed = [false; 2];
        for (i, h) in hands.iter().enumerate() {
            let pull = if h.active { h.trigger } else { 0.0 };
            let was = self.pulled[i];
            self.pulled[i] = if was { pull > LET_GO } else { pull > PRESS };
            pressed[i] = self.pulled[i] && !was;
        }
        let other = 1 - self.hand;
        if !self.held && pressed[other] && hits[other].is_some() {
            self.hand = other;
        }
        let h = self.hand;
        let aim = rays[h].map(|r| r.1);
        if let (Some(from), Some(dir)) = (self.steady, aim)
            && from.angle_between(dir) > STEADY
        {
            self.steady = None;
        }
        if let Some((px, _)) = hits[h]
            && self.at != Some(px)
            && self.steady.is_none()
        {
            self.acts.push(Act::Move(px));
            self.at = Some(px);
        }
        if !self.held && pressed[h] && hits[h].is_some() {
            self.acts.push(Act::Press);
            (self.held, self.steady) = (true, aim);
        } else if self.held && !self.pulled[h] {
            self.acts.push(Act::Release);
            (self.held, self.steady) = (false, None);
        }
        self.taken = [0, 1].map(|i| hits[i].is_some() || (self.held && i == h));
        self.beam = rays[h].filter(|_| hits[h].is_some() || self.held).map(|(from, dir)| Beam {
            from,
            dir,
            length: hits[h].map_or(STUB, |(_, t)| t),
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
}

/// The aim of hand `side` (0 left, 1 right): from, along. From the controller where its position is tracked; else
/// from an arm's reach below the head (`head`: where, heading), as the runtime's stand-in position is nowhere real.
pub fn ray(hand: &Hand, side: usize, head: Option<(Vec3, f32)>) -> Option<(Vec3, Vec3)> {
    let p = hand.aim.filter(|_| hand.active)?;
    let (o, q) = (p.orientation, p.position);
    let dir = glam::Quat::from_xyzw(o.x, o.y, o.z, o.w) * Vec3::NEG_Z;
    let from = match (hand.tracked, head) {
        (false, Some((at, yaw))) => {
            let arm = if side == 0 { ARM * Vec3::new(-1.0, 1.0, 1.0) } else { ARM };
            at + glam::Quat::from_rotation_y(yaw) * arm
        }
        _ => Vec3::new(q.x, q.y, q.z),
    };
    Some((from, dir))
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
        l.step(hands, [0, 1].map(|i| ray(&hands[i], i, None)), hits);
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
        // Off the UI with nothing held: no beam.
        assert_eq!(l.beam(), None);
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
        step(&mut l, &turned(1.0, 1.0), [None, Some(([120.0, 50.0], 1.0))]);
        assert!(l.take_acts().is_empty());
        // Turned on past it: a drag.
        step(&mut l, &turned(2.0, 1.0), [None, Some(([140.0, 50.0], 1.0))]);
        assert_eq!(l.take_acts(), [Act::Move([140.0, 50.0])]);
        step(&mut l, &turned(1.0, 1.0), [None, Some(([120.0, 50.0], 1.0))]);
        assert_eq!(l.take_acts(), [Act::Move([120.0, 50.0])]);
    }

    #[test]
    fn an_untracked_controller_points_from_an_arms_reach() {
        let mut h = hands(0.0, 0.0)[1];
        h.aim = Some(xr::Posef { position: xr::Vector3f { x: 5.0, y: 5.0, z: 5.0 }, ..xr::Posef::IDENTITY });
        let head = Some((Vec3::new(0.0, 1.6, 0.0), 0.0));
        assert_eq!(ray(&h, 1, head).unwrap().0, Vec3::new(5.0, 5.0, 5.0));
        h.tracked = false;
        assert_eq!(ray(&h, 1, head).unwrap().0, Vec3::new(0.0, 1.6, 0.0) + ARM);
        assert_eq!(ray(&h, 0, head).unwrap().0.x, -ARM.x);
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
    fn the_other_trigger_on_the_ui_takes_the_laser() {
        let mut l = Laser::default();
        step(&mut l, &hands(0.0, 0.0), [Some(([10.0, 10.0], 1.0)), Some(([500.0, 50.0], 1.0))]);
        assert_eq!(l.take_acts(), [Act::Move([500.0, 50.0])]);
        step(&mut l, &hands(0.9, 0.0), [Some(([10.0, 10.0], 1.0)), Some(([500.0, 50.0], 1.0))]);
        assert_eq!(l.take_acts(), [Act::Move([10.0, 10.0]), Act::Press]);
        assert_eq!(l.taken(), [true, true]);
    }
}
