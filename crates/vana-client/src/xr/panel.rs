//! Where the UI's parts (render/vrui.rs) float in VR: the window's layout wrapped round the head, each window at its
//! place on the screen turned into an angle (left / right, up / down) at one distance, facing the head. What sits at
//! the bottom of the screen is low, what sits at its edges is to the side, the middle stays clear. The whole hangs on
//! a frame that follows the body lazily: it holds still while the head looks round it and turns back in front once
//! the head has turned well past its edges. The chat comes to the front while its line is typed in.

use glam::{Quat, Vec3};

const DEG: f32 = std::f32::consts::PI / 180.0;
/// The view angle the window's whole width spans (radians); its height takes the same angle per pixel.
pub const SPAN: f32 = 90.0 * DEG;
/// How far below eye level the screen's middle sits.
const CENTRE_DOWN: f32 = 0.0;
const DISTANCE: f32 = 1.4;
/// The chat while typed in: in front, this far below eye level, nearer.
const CHAT_DOWN: f32 = 6.0 * DEG;
const CHAT_DISTANCE: f32 = 1.2;
/// The head's turn away that brings the frame round (past the layout's edges) and where the turn ends.
const BODY_TURN: f32 = 70.0 * DEG;
const TURN_END: f32 = 2.0 * DEG;
/// Rates (per second) at which the frame turns and follows the head's position, and the chat comes forward.
const TURN_RATE: f32 = 4.0;
const FOLLOW_RATE: f32 = 2.0;
const FRONT_RATE: f32 = 8.0;

/// A frame that follows the head lazily: its heading and where it hangs from.
#[derive(Default)]
struct Follow {
    placed: bool,
    yaw: f32,
    anchor: Vec3,
    turning: bool,
}

impl Follow {
    fn step(&mut self, head: Vec3, head_yaw: f32, turn: f32, dt: f32) {
        if !self.placed {
            (self.placed, self.yaw, self.anchor, self.turning) = (true, head_yaw, head, false);
        }
        let k = |rate: f32| 1.0 - (-rate * dt.clamp(0.0, 0.25)).exp();
        let off = wrap(head_yaw - self.yaw);
        if off.abs() > turn {
            self.turning = true;
        }
        if self.turning {
            self.yaw = wrap(self.yaw + off * k(TURN_RATE));
            self.turning = wrap(head_yaw - self.yaw).abs() > TURN_END;
        }
        self.anchor += (head - self.anchor) * k(FOLLOW_RATE);
    }
}

#[derive(Default)]
pub struct Layout {
    body: Follow,
    /// How far the chat has come to the front (0 at its place, 1 in front).
    chat_front: f32,
}

impl Layout {
    /// One frame: the head at `head` facing `head_yaw` (radians about +Y, 0 looking along -Z), `dt` seconds on;
    /// whether the chat line is being typed in.
    pub fn step(&mut self, head: Vec3, head_yaw: f32, typing: bool, dt: f32) {
        self.body.step(head, head_yaw, BODY_TURN, dt);
        let k = 1.0 - (-FRONT_RATE * dt.clamp(0.0, 0.25)).exp();
        self.chat_front += (typing as u8 as f32 - self.chat_front) * k;
    }

    /// Whether the chat is (coming) in front, to be drawn over the rest.
    pub fn chat_in_front(&self) -> bool {
        self.chat_front > 0.01
    }

    /// A part's centre, orientation (a quad faces +Z in its own frame) and size in metres: `r` its rect on a window
    /// `window` pixels big; `chat` the chat's bounds there when the part is the chat's (they move to the front
    /// together while it is typed in).
    pub fn place(&self, r: [f32; 4], window: [f32; 2], chat: Option<[f32; 4]>) -> (Vec3, Quat, [f32; 2]) {
        let a = SPAN / window[0].max(1.0);
        // Yaw to the left, pitch up, of a point on the window.
        let angle = |x: f32, y: f32| (-(x - window[0] / 2.0) * a, -(y - window[1] / 2.0) * a - CENTRE_DOWN);
        let (mut yaw, mut pitch) = angle(r[0] + r[2] / 2.0, r[1] + r[3] / 2.0);
        let mut d = DISTANCE;
        if let Some(c) = chat {
            let (cy, cp) = angle(c[0] + c[2] / 2.0, c[1] + c[3] / 2.0);
            let t = self.chat_front;
            yaw -= cy * t;
            pitch += (-CHAT_DOWN - cp) * t;
            d += (CHAT_DISTANCE - DISTANCE) * t;
        }
        let rot = Quat::from_rotation_y(self.body.yaw + yaw) * Quat::from_rotation_x(pitch);
        let size = [2.0 * d * (r[2] * a / 2.0).tan(), 2.0 * d * (r[3] * a / 2.0).tan()];
        (self.body.anchor + rot * Vec3::new(0.0, 0.0, -d), rot, size)
    }

    /// Placed afresh at the next step (the runtime re-centred the room).
    pub fn reset(&mut self) {
        self.body.placed = false;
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
    const WINDOW: [f32; 2] = [1920.0, 1080.0];

    fn settle(l: &mut Layout, yaw: f32, typing: bool) {
        l.step(HEAD, yaw, typing, 0.0);
        for _ in 0..300 {
            l.step(HEAD, yaw, typing, 1.0 / 60.0);
        }
    }

    fn yaw_of(at: Vec3) -> f32 {
        let d = at - HEAD;
        (-d.x).atan2(-d.z)
    }

    fn angle_up(at: Vec3) -> f32 {
        let d = at - HEAD;
        d.y.atan2(Vec3::new(d.x, 0.0, d.z).length())
    }

    #[test]
    fn windows_keep_their_places_on_the_screen() {
        let mut l = Layout::default();
        settle(&mut l, 0.0, false);
        // A window in the middle: straight ahead.
        let (at, rot, size) = l.place([860.0, 490.0, 200.0, 100.0], WINDOW, None);
        assert!(yaw_of(at).abs() < 1e-3 && angle_up(at).abs() < 1e-3, "{at}");
        assert!(((at - HEAD).length() - DISTANCE).abs() < 1e-3);
        assert!((size[0] / size[1] - 2.0).abs() < 0.01);
        // A bar across the bottom right corner: right and low, facing the head.
        let (at, rot2, _) = l.place([1720.0, 1030.0, 200.0, 50.0], WINDOW, None);
        assert!((yaw_of(at) + 40.3 * DEG).abs() < 0.2 * DEG, "{}", yaw_of(at) / DEG);
        assert!((angle_up(at) + 24.1 * DEG).abs() < 0.2 * DEG, "{}", angle_up(at) / DEG);
        for (rot, at) in [(rot, l.place([860.0, 490.0, 200.0, 100.0], WINDOW, None).0), (rot2, at)] {
            assert!((rot * Vec3::Z).dot((HEAD - at).normalize()) > 0.9999);
        }
    }

    #[test]
    fn the_body_holds_for_a_glance_and_follows_a_turn() {
        let mut l = Layout::default();
        let mid = [860.0, 490.0, 200.0, 100.0];
        settle(&mut l, 0.0, false);
        // A look at the screen's edge, 50 degrees aside: everything stays.
        settle(&mut l, 50f32.to_radians(), false);
        assert!(yaw_of(l.place(mid, WINDOW, None).0).abs() < 1e-3);
        // Turned 100 degrees left: the middle comes round in front.
        settle(&mut l, 100f32.to_radians(), false);
        let at = l.place(mid, WINDOW, None).0;
        assert!((yaw_of(at) - 100f32.to_radians()).abs() < 3f32.to_radians(), "{at}");
    }

    #[test]
    fn the_chat_comes_to_the_front_to_type() {
        let mut l = Layout::default();
        let chat = [0.0, 880.0, 600.0, 200.0];
        settle(&mut l, 0.0, true);
        let (at, ..) = l.place(chat, WINDOW, Some(chat));
        assert!(yaw_of(at).abs() < 1e-2 && (angle_up(at) + CHAT_DOWN).abs() < 1e-2, "{at}");
        assert!(((at - HEAD).length() - CHAT_DISTANCE).abs() < 1e-3);
        settle(&mut l, 0.0, false);
        assert!(yaw_of(l.place(chat, WINDOW, Some(chat)).0) > 20.0 * DEG);
    }

    #[test]
    fn turns_the_short_way_across_behind() {
        let mut l = Layout::default();
        let mid = [860.0, 490.0, 200.0, 100.0];
        // 160 to -110 degrees is 90 degrees across behind, not 270 the other way round.
        settle(&mut l, 160f32.to_radians(), false);
        l.step(HEAD, (-110f32).to_radians(), false, 1.0 / 60.0);
        let first = yaw_of(l.place(mid, WINDOW, None).0);
        assert!(first > 160f32.to_radians(), "{}", first.to_degrees());
        settle(&mut l, (-110f32).to_radians(), false);
        assert!(wrap(yaw_of(l.place(mid, WINDOW, None).0) - (-110f32).to_radians()).abs() < 3f32.to_radians());
    }
}
