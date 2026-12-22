//! Where the UI's pieces (render/vrui.rs) float in VR. The HUD, party and chat hang on a frame that follows the body
//! lazily: it holds still while the head looks around and turns back in front once the head has turned well away.
//! The HUD sits just below the view's middle, the chat to the left and the party to the right, a little low; the chat
//! comes to the front while its line is typed in. Menus pop up in front at eye level where the head looks when they
//! open, and stay put while open unless the head turns far from them.

use crate::render::vrui::Piece;
use glam::{Quat, Vec3};

/// Tangent units the window's whole width spans (each piece keeps its share of it, whatever its distance).
pub const SPAN: f32 = 2.2;
const DEG: f32 = std::f32::consts::PI / 180.0;
/// The head's turn away that brings the body's frame round, the menus', and where the turn ends (radians).
const BODY_TURN: f32 = 45.0 * DEG;
const MENU_TURN: f32 = 55.0 * DEG;
const TURN_END: f32 = 2.0 * DEG;
/// Rates (per second) at which a frame turns and follows the head's position, and the chat comes forward.
const TURN_RATE: f32 = 4.0;
const FOLLOW_RATE: f32 = 2.0;
const FRONT_RATE: f32 = 8.0;

/// A piece's place on its frame: yaw to the left of the frame's middle (for the side pieces, of their inner edge),
/// angle below eye level (radians), distance.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Spot {
    yaw: f32,
    down: f32,
    distance: f32,
}

const HUD: Spot = Spot { yaw: 0.0, down: 10.0 * DEG, distance: 1.4 };
const CHAT: Spot = Spot { yaw: 12.0 * DEG, down: 8.0 * DEG, distance: 1.4 };
const CHAT_TYPING: Spot = Spot { yaw: 0.0, down: 4.0 * DEG, distance: 1.2 };
const PARTY: Spot = Spot { yaw: -12.0 * DEG, down: 8.0 * DEG, distance: 1.4 };
/// The menus stand on their bottom edge, this far below eye level: clear of the HUD, growing up.
const MENU: Spot = Spot { yaw: 0.0, down: 3.0 * DEG, distance: 1.25 };

/// The most view tangent a piece's packed parts take across: wider, they are drawn smaller.
pub fn widest(p: Piece) -> f32 {
    match p {
        Piece::Menu | Piece::Hidden => 1.6,
        Piece::Hud => 0.5,
        Piece::Party => 0.6,
        Piece::Chat => 0.9,
    }
}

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

    /// The centre and orientation of a piece at `s` (a quad faces +Z in its own frame).
    fn place(&self, s: Spot) -> (Vec3, Quat) {
        let rot = Quat::from_rotation_y(self.yaw + s.yaw) * Quat::from_rotation_x(-s.down);
        (self.anchor + rot * Vec3::new(0.0, 0.0, -s.distance), rot)
    }
}

#[derive(Default)]
pub struct Layout {
    body: Follow,
    menu: Follow,
    menu_open: bool,
    /// How far the chat has come to the front (0 at its side, 1 in front).
    chat_front: f32,
}

impl Layout {
    /// One frame: the head at `head` facing `head_yaw` (radians about +Y, 0 looking along -Z), `dt` seconds on;
    /// whether a menu is shown and the chat line is being typed in.
    pub fn step(&mut self, head: Vec3, head_yaw: f32, menu: bool, typing: bool, dt: f32) {
        self.body.step(head, head_yaw, BODY_TURN, dt);
        // A menu opens where the head looks.
        if menu && !self.menu_open {
            self.menu.placed = false;
        }
        self.menu_open = menu;
        self.menu.step(head, head_yaw, MENU_TURN, dt);
        let k = 1.0 - (-FRONT_RATE * dt.clamp(0.0, 0.25)).exp();
        self.chat_front += (typing as u8 as f32 - self.chat_front) * k;
    }

    /// Piece `p`'s centre, orientation and distance from the head; `half` is half its width and height in view
    /// tangent (a side piece hangs by its inner edge, the menus stand on their bottom one).
    pub fn place(&self, p: Piece, half: [f32; 2]) -> (Vec3, Quat, f32) {
        let side = |s: Spot| Spot { yaw: s.yaw + s.yaw.signum() * half[0].atan(), ..s };
        let (frame, s) = match p {
            Piece::Menu | Piece::Hidden => (&self.menu, Spot { down: MENU.down - half[1].atan(), ..MENU }),
            Piece::Hud => (&self.body, HUD),
            Piece::Party => (&self.body, side(PARTY)),
            Piece::Chat => (&self.body, mix(side(CHAT), CHAT_TYPING, self.chat_front)),
        };
        let (at, rot) = frame.place(s);
        (at, rot, s.distance)
    }

    /// Placed afresh at the next step (the runtime re-centred the room).
    pub fn reset(&mut self) {
        self.body.placed = false;
        self.menu.placed = false;
    }
}

/// The gap left between a piece's parts, window pixels.
const PART_GAP: f32 = 16.0;

/// Where each of a piece's parts (rects in the window's pixels) goes: its centre's offset from the piece's middle
/// (x right, y up, window pixels). Windows far apart on the screen come together: the menus side by side in their
/// order across the screen, keeping their heights (a submenu beside its row); the HUD's side by side, level; the
/// party's and the chat's stacked in their order down the screen, the party's held by their right edges, the chat's
/// by their left.
pub fn pack(p: Piece, rects: &[[u32; 4]]) -> Vec<[f32; 2]> {
    let f = |r: &[u32; 4]| r.map(|v| v as f32);
    let mut order: Vec<usize> = (0..rects.len()).collect();
    let mut out = vec![[0.0; 2]; rects.len()];
    match p {
        Piece::Menu | Piece::Hud | Piece::Hidden => {
            order.sort_by_key(|&i| rects[i][0]);
            let total = rects.iter().map(|r| r[2] as f32).sum::<f32>() + PART_GAP * (rects.len().max(1) - 1) as f32;
            let top = rects.iter().map(|r| r[1]).min().unwrap_or(0) as f32;
            let bottom = rects.iter().map(|r| r[1] + r[3]).max().unwrap_or(0) as f32;
            let mid = (top + bottom) / 2.0;
            let mut x = -total / 2.0;
            for i in order {
                let r = f(&rects[i]);
                let y = if p == Piece::Menu { mid - (r[1] + r[3] / 2.0) } else { 0.0 };
                out[i] = [x + r[2] / 2.0, y];
                x += r[2] + PART_GAP;
            }
        }
        Piece::Party | Piece::Chat => {
            order.sort_by_key(|&i| rects[i][1]);
            let total = rects.iter().map(|r| r[3] as f32).sum::<f32>() + PART_GAP * (rects.len().max(1) - 1) as f32;
            let widest = rects.iter().map(|r| r[2]).max().unwrap_or(0) as f32;
            let mut y = total / 2.0;
            for i in order {
                let r = f(&rects[i]);
                let x = if p == Piece::Party { (widest - r[2]) / 2.0 } else { (r[2] - widest) / 2.0 };
                out[i] = [x, y - r[3] / 2.0];
                y -= r[3] + PART_GAP;
            }
        }
    }
    out
}

fn mix(a: Spot, b: Spot, t: f32) -> Spot {
    let l = |x: f32, y: f32| x + (y - x) * t;
    Spot { yaw: l(a.yaw, b.yaw), down: l(a.down, b.down), distance: l(a.distance, b.distance) }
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

    fn settle(l: &mut Layout, yaw: f32, menu: bool, typing: bool) {
        l.step(HEAD, yaw, menu, typing, 0.0);
        for _ in 0..300 {
            l.step(HEAD, yaw, menu, typing, 1.0 / 60.0);
        }
    }

    fn yaw_of(at: Vec3) -> f32 {
        let d = at - HEAD;
        (-d.x).atan2(-d.z)
    }

    fn angle_below(at: Vec3) -> f32 {
        let d = at - HEAD;
        (-d.y).atan2(Vec3::new(d.x, 0.0, d.z).length())
    }

    #[test]
    fn pieces_hang_round_the_view_facing_the_head() {
        let mut l = Layout::default();
        settle(&mut l, 0.0, false, false);
        for (p, s, half) in [(Piece::Hud, HUD, 0.0), (Piece::Chat, CHAT, 0.2f32), (Piece::Party, PARTY, 0.2)] {
            let (at, rot, d) = l.place(p, [half, 0.1]);
            // The side pieces' inner edges at their yaw.
            let yaw = s.yaw + s.yaw.signum() * half.atan();
            assert!((yaw_of(at) - yaw).abs() < 1e-3, "{p:?} {at}");
            assert!((angle_below(at) - s.down).abs() < 1e-3, "{p:?} {at}");
            assert!(((at - HEAD).length() - d).abs() < 1e-3);
            assert!((rot * Vec3::Z).dot((HEAD - at).normalize()) > 0.9999, "{p:?}");
        }
        // The chat is on the left (yaw +), the party on the right.
        assert!(l.place(Piece::Chat, [0.2, 0.1]).0.x < 0.0 && l.place(Piece::Party, [0.2, 0.1]).0.x > 0.0);
    }

    #[test]
    fn the_body_holds_for_a_glance_and_follows_a_turn() {
        let mut l = Layout::default();
        settle(&mut l, 0.0, false, false);
        // A look at the chat, 32 degrees aside: everything stays.
        settle(&mut l, 32f32.to_radians(), false, false);
        assert!(l.place(Piece::Hud, [0.0; 2]).0.x.abs() < 1e-3);
        // Turned 90 degrees left (yaw +90 looks along -X): the HUD comes round in front.
        settle(&mut l, 90f32.to_radians(), false, false);
        let (at, ..) = l.place(Piece::Hud, [0.0; 2]);
        assert!((yaw_of(at) - 90f32.to_radians()).abs() < 3f32.to_radians(), "{at}");
    }

    #[test]
    fn a_menu_opens_where_the_head_looks_and_stays() {
        let mut l = Layout::default();
        settle(&mut l, 0.0, false, false);
        settle(&mut l, 25f32.to_radians(), false, false);
        settle(&mut l, 25f32.to_radians(), true, false);
        let at = l.place(Piece::Menu, [0.0; 2]).0;
        assert!((yaw_of(at) - 25f32.to_radians()).abs() < 1e-3, "{at}");
        // A look 40 degrees away from it while open: it stays where it opened.
        settle(&mut l, (-15f32).to_radians(), true, false);
        assert!((yaw_of(l.place(Piece::Menu, [0.0; 2]).0) - 25f32.to_radians()).abs() < 1e-3);
    }

    #[test]
    fn the_chat_comes_to_the_front_to_type() {
        let mut l = Layout::default();
        settle(&mut l, 0.0, false, true);
        let (at, _, d) = l.place(Piece::Chat, [0.2, 0.1]);
        assert!(yaw_of(at).abs() < 1e-2 && (d - CHAT_TYPING.distance).abs() < 1e-3, "{at}");
    }

    #[test]
    fn parts_come_together() {
        // Menus: a window at the left and one at the right edge, side by side; the right one lower keeps its drop.
        let o = pack(Piece::Menu, &[[1500, 100, 200, 300], [0, 50, 400, 200]]);
        assert_eq!(o[1], [-108.0, 75.0]);
        assert_eq!(o[0], [208.0, -25.0]);
        // The party's, stacked top down, right edges level.
        let o = pack(Piece::Party, &[[1600, 900, 300, 100], [1650, 100, 200, 50]]);
        assert_eq!(o[1], [50.0, 58.0]);
        assert_eq!(o[0], [0.0, -33.0]);
    }

    #[test]
    fn turns_the_short_way_across_behind() {
        let mut l = Layout::default();
        // 160 to -130 degrees is 70 degrees across behind, not 290 the other way round.
        settle(&mut l, 160f32.to_radians(), false, false);
        l.step(HEAD, (-130f32).to_radians(), false, false, 1.0 / 60.0);
        let first = yaw_of(l.place(Piece::Hud, [0.0; 2]).0);
        assert!(first > 160f32.to_radians(), "{}", first.to_degrees());
        settle(&mut l, (-130f32).to_radians(), false, false);
        assert!(wrap(yaw_of(l.place(Piece::Hud, [0.0; 2]).0) - (-130f32).to_radians()).abs() < 3f32.to_radians());
    }
}
