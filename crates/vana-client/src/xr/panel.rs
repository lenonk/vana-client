//! Where the UI's panel floats in VR. It follows the body lazily: it holds still while the head looks around and turns
//! back in front once the head has turned well away. While a window is in use it stands in front at eye level; the
//! rest of the time it sits below the eyes, tilted up to face them, so the HUD is a glance down and the world ahead
//! is clear.

use glam::{Quat, Vec3};

/// The panel's distance from the head and its width, metres.
pub const DISTANCE: f32 = 1.4;
pub const WIDTH: f32 = 1.7;
/// How far below the eye line its centre sits, at rest and in use (radians).
const REST_DOWN: f32 = 18.0 * std::f32::consts::PI / 180.0;
const USE_DOWN: f32 = 4.0 * std::f32::consts::PI / 180.0;
/// The head's turn away from the panel that brings it round, at rest and in use, and where the turn ends (radians).
const TURN_START: f32 = 35.0 * std::f32::consts::PI / 180.0;
const TURN_START_IN_USE: f32 = 50.0 * std::f32::consts::PI / 180.0;
const TURN_END: f32 = 2.0 * std::f32::consts::PI / 180.0;
/// Rates (per second) at which it turns, rises or sinks, and follows the head's position.
const TURN_RATE: f32 = 4.0;
const RAISE_RATE: f32 = 6.0;
const FOLLOW_RATE: f32 = 2.0;

#[derive(Default)]
pub struct Panel {
    placed: bool,
    yaw: f32,
    anchor: Vec3,
    raise: f32,
    turning: bool,
    in_use: bool,
}

impl Panel {
    /// One frame: the head at `head` facing `head_yaw` (radians about +Y, 0 looking along -Z), `dt` seconds on.
    /// Returns the panel's centre and orientation (a quad faces +Z in its own frame).
    pub fn step(&mut self, head: Vec3, head_yaw: f32, in_use: bool, dt: f32) -> (Vec3, Quat) {
        if !self.placed {
            (self.placed, self.yaw, self.anchor, self.raise) = (true, head_yaw, head, in_use as u8 as f32);
        }
        // A window put in use opens where the head looks.
        if in_use && !self.in_use {
            self.turning = true;
        }
        self.in_use = in_use;
        let k = |rate: f32| 1.0 - (-rate * dt.clamp(0.0, 0.25)).exp();
        let off = wrap(head_yaw - self.yaw);
        if off.abs() > if in_use { TURN_START_IN_USE } else { TURN_START } {
            self.turning = true;
        }
        if self.turning {
            self.yaw = wrap(self.yaw + off * k(TURN_RATE));
            self.turning = wrap(head_yaw - self.yaw).abs() > TURN_END;
        }
        self.anchor += (head - self.anchor) * k(FOLLOW_RATE);
        self.raise += (in_use as u8 as f32 - self.raise) * k(RAISE_RATE);
        let down = REST_DOWN + (USE_DOWN - REST_DOWN) * self.raise;
        let rot = Quat::from_rotation_y(self.yaw) * Quat::from_rotation_x(-down);
        (self.anchor + rot * Vec3::new(0.0, 0.0, -DISTANCE), rot)
    }

    /// Placed afresh at the next step (the runtime re-centred the room).
    pub fn reset(&mut self) {
        self.placed = false;
    }
}

/// An angle into -pi..pi.
fn wrap(a: f32) -> f32 {
    let tau = std::f32::consts::TAU;
    (a + std::f32::consts::PI).rem_euclid(tau) - std::f32::consts::PI
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEAD: Vec3 = Vec3::new(0.0, 1.2, 0.0);

    fn settle(p: &mut Panel, yaw: f32, in_use: bool) -> (Vec3, Quat) {
        let mut out = p.step(HEAD, yaw, in_use, 0.0);
        for _ in 0..300 {
            out = p.step(HEAD, yaw, in_use, 1.0 / 60.0);
        }
        out
    }

    fn angle_below(at: Vec3) -> f32 {
        let d = at - HEAD;
        (-d.y).atan2(Vec3::new(d.x, 0.0, d.z).length())
    }

    #[test]
    fn rests_below_the_eyes_facing_them_and_rises_in_use() {
        let mut p = Panel::default();
        let (at, rot) = settle(&mut p, 0.0, false);
        assert!((angle_below(at) - REST_DOWN).abs() < 1e-3, "{at}");
        assert!(((at - HEAD).length() - DISTANCE).abs() < 1e-3);
        // Its face points back at the head.
        assert!((rot * Vec3::Z).dot((HEAD - at).normalize()) > 0.9999);
        let (at, rot) = settle(&mut p, 0.0, true);
        assert!((angle_below(at) - USE_DOWN).abs() < 1e-3, "{at}");
        assert!((rot * Vec3::Z).dot((HEAD - at).normalize()) > 0.9999);
    }

    #[test]
    fn holds_still_for_a_glance_and_follows_a_turn() {
        let mut p = Panel::default();
        settle(&mut p, 0.0, false);
        // A 20 degree look aside: it stays.
        let (at, _) = settle(&mut p, 20f32.to_radians(), false);
        assert!(at.x.abs() < 1e-3, "{at}");
        // Turned 90 degrees left (yaw +90 looks along -X): it comes round in front.
        let (at, _) = settle(&mut p, 90f32.to_radians(), false);
        assert!(at.x < -1.2 && at.z.abs() < 0.1, "{at}");
    }

    #[test]
    fn a_window_in_use_opens_where_the_head_looks() {
        let mut p = Panel::default();
        settle(&mut p, 0.0, false);
        // Looking 25 degrees aside (not enough to bring it round), then a window opens: it comes to the look.
        settle(&mut p, 25f32.to_radians(), false);
        let (at, _) = settle(&mut p, 25f32.to_radians(), true);
        let yaw = (-at.x).atan2(-at.z);
        assert!((yaw - 25f32.to_radians()).abs() < 3f32.to_radians(), "{}", yaw.to_degrees());
    }

    #[test]
    fn turns_the_short_way_across_behind() {
        let mut p = Panel::default();
        // 160 to -160 degrees is 40 degrees across behind, not 320 the other way round.
        settle(&mut p, 160f32.to_radians(), false);
        let (at, _) = settle(&mut p, -160f32.to_radians(), false);
        let yaw = (-at.x).atan2(-at.z);
        assert!(wrap(yaw - (-160f32).to_radians()).abs() < 3f32.to_radians(), "{}", yaw.to_degrees());
    }
}
