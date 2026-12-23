//! The controllers' laser (ours): one hand points at the UI, the pointer follows the window pixel it meets and its
//! trigger clicks there. Pulling the other hand's trigger while it points at the UI hands the laser over. A trigger
//! pointing at the UI is the laser's, not the pad's.

use super::input::State;
use glam::Vec3;

/// The trigger's pull that presses, and the pull it must fall under to let go.
const PRESS: f32 = 0.6;
const LET_GO: f32 = 0.4;
/// The beam's length when it meets nothing (metres).
const STUB: f32 = 0.4;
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
    /// One frame: the hands and where each one's aim meets the UI (window pixel, distance).
    pub fn step(&mut self, hands: &State, hits: [Option<([f32; 2], f32)>; 2]) {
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
        let aim = ray(&hands[h]).map(|r| r.1);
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
        self.beam = ray(&hands[h]).map(|(from, dir)| Beam {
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

/// The aim of `hand`: from, along.
pub fn ray(hand: &super::input::Hand) -> Option<(Vec3, Vec3)> {
    let p = hand.aim.filter(|_| hand.active)?;
    let (o, q) = (p.orientation, p.position);
    Some((Vec3::new(q.x, q.y, q.z), glam::Quat::from_xyzw(o.x, o.y, o.z, o.w) * Vec3::NEG_Z))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xr::input::Hand;
    use openxr as xr;

    fn hands(left: f32, right: f32) -> State {
        let h = |t| Hand { active: true, trigger: t, aim: Some(xr::Posef::IDENTITY), ..Default::default() };
        [h(left), h(right)]
    }

    #[test]
    fn the_trigger_clicks_where_the_laser_points() {
        let mut l = Laser::default();
        let on = Some(([100.0, 50.0], 1.2));
        l.step(&hands(0.0, 0.0), [None, on]);
        assert_eq!(l.take_acts(), [Act::Move([100.0, 50.0])]);
        assert_eq!(l.taken(), [false, true]);
        assert_eq!(l.beam().map(|b| (b.length, b.at)), Some((1.2, Some([100.0, 50.0]))));
        l.step(&hands(0.0, 0.7), [None, on]);
        assert_eq!(l.take_acts(), [Act::Press]);
        // Held off the UI: still the laser's, and it lets go there.
        l.step(&hands(0.0, 0.5), [None, None]);
        assert_eq!((l.take_acts(), l.taken()), (vec![], [false, true]));
        l.step(&hands(0.0, 0.1), [None, None]);
        assert_eq!((l.take_acts(), l.taken()), (vec![Act::Release], [false, false]));
        assert_eq!(l.beam().map(|b| (b.length, b.at)), Some((STUB, None)));
        // Off the UI, a pull is the pad's.
        l.step(&hands(0.0, 1.0), [None, None]);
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
        l.step(&turned(0.0, 0.0), [None, Some(([100.0, 50.0], 1.0))]);
        l.step(&turned(0.0, 1.0), [None, Some(([100.0, 50.0], 1.0))]);
        assert_eq!(l.take_acts(), [Act::Move([100.0, 50.0]), Act::Press]);
        l.step(&turned(1.0, 1.0), [None, Some(([120.0, 50.0], 1.0))]);
        assert!(l.take_acts().is_empty());
        // Turned on past it: a drag.
        l.step(&turned(2.0, 1.0), [None, Some(([140.0, 50.0], 1.0))]);
        assert_eq!(l.take_acts(), [Act::Move([140.0, 50.0])]);
        l.step(&turned(1.0, 1.0), [None, Some(([120.0, 50.0], 1.0))]);
        assert_eq!(l.take_acts(), [Act::Move([120.0, 50.0])]);
    }

    #[test]
    fn the_other_trigger_on_the_ui_takes_the_laser() {
        let mut l = Laser::default();
        l.step(&hands(0.0, 0.0), [Some(([10.0, 10.0], 1.0)), Some(([500.0, 50.0], 1.0))]);
        assert_eq!(l.take_acts(), [Act::Move([500.0, 50.0])]);
        l.step(&hands(0.9, 0.0), [Some(([10.0, 10.0], 1.0)), Some(([500.0, 50.0], 1.0))]);
        assert_eq!(l.take_acts(), [Act::Move([10.0, 10.0]), Act::Press]);
        assert_eq!(l.taken(), [true, true]);
    }
}
