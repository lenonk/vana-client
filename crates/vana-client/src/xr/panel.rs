//! Where the UI's parts (render/vrui.rs) float in VR: the window's layout wrapped round the head on one upright
//! cylinder, each window at its place on the screen turned into an angle across and a height, all bent alike. What sits
//! at the bottom of the screen is low, what sits at its edges is to the side, the middle stays clear; windows are
//! pushed apart where they would overlap. The windows that take the keys (the chat being typed in, a menu) come to
//! the middle, a little nearer. The whole hangs on a frame that follows the body lazily: it holds still while the
//! head looks round it and turns back in front once the head has turned well past its edges.

use glam::{Quat, Vec3};

const DEG: f32 = std::f32::consts::PI / 180.0;
/// The windows with the keys come this much nearer than the cylinder.
const INPUT_NEAR: f32 = 6.0 / 7.0;
/// How far below eye level the screen's middle sits, and the middle of the windows with the keys.
const CENTRE_DOWN: f32 = 0.0;
const INPUT_DOWN: f32 = 6.0 * DEG;

/// The cylinder's shape (Settings' VR page).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    /// The radius (metres).
    pub radius: f32,
    /// The view angle the window's whole width spans (radians); its height takes the same length per pixel.
    pub span: f32,
    /// The screen's lower half spread further down by this, out of the view's middle.
    pub stretch: f32,
}

impl Default for Shape {
    fn default() -> Self {
        Self { radius: 1.4, span: 90.0 * DEG, stretch: 1.2 }
    }
}

impl Shape {
    /// From the config: the distance (cm), the size and the lower spread (percent). As a real screen, farther looks
    /// smaller: the size is the width's angle at the default distance.
    pub fn of(distance: u32, size: u32, lower: u32) -> Self {
        let d = Self::default();
        let radius = distance.clamp(50, 500) as f32 / 100.0;
        let span = d.span * size.clamp(25, 300) as f32 / 100.0 * d.radius / radius;
        Self { radius, span: span.clamp(20.0 * DEG, 180.0 * DEG), stretch: lower.clamp(100, 200) as f32 / 100.0 }
    }
}
/// The gap kept between windows pushed apart (window pixels).
const GAP: f32 = 8.0;
/// The head's turn away that brings the frame round (past the layout's edges) and where the turn ends.
const BODY_TURN: f32 = 70.0 * DEG;
const TURN_END: f32 = 2.0 * DEG;
/// Rates (per second) at which the frame turns and follows the head's position, and the keyed windows come forward.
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

/// What a ray met: the window pixel, the distance and the part.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    pub px: [f32; 2],
    pub t: f32,
    pub on: Grip,
}

/// A part as met: its place, its rect on the window, the angle per pixel inside it, whether it is a flat panel. A
/// drag keeps the part it pressed on: the pointer follows the ray on that part's surface, past its edges, as the
/// window moves under it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grip {
    place: Place,
    rect: [f32; 4],
    a: f32,
    flat: bool,
}

impl Grip {
    /// The window pixel a ray meets on this part's surface, and the distance; `bounded`: only on the part.
    pub fn pixel(&self, from: Vec3, dir: Vec3, bounded: bool) -> Option<([f32; 2], f32)> {
        let (p, r) = (&self.place, self.rect);
        let (off, t) = if self.flat { flat_hit(p, from, dir, bounded)? } else { section_hit(p, from, dir, bounded)? };
        let off = if self.flat {
            [off[0] / p.flat_width().max(1e-6) * r[2], off[1] / p.height.max(1e-6) * r[3]]
        } else {
            [off[0] / self.a, off[1] / (self.a * p.radius)]
        };
        Some(([r[0] + r[2] / 2.0 + off[0], r[1] + r[3] / 2.0 + off[1]], t))
    }
}

/// A part's place: a section of an upright cylinder.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    /// The cylinder's axis at the section's middle height, and the heading of the section's middle.
    pub axis: Vec3,
    pub yaw: f32,
    pub radius: f32,
    /// The angle the section spans, and its height (metres).
    pub angle: f32,
    pub height: f32,
}

impl Place {
    /// Facing back along the heading (a layer faces +Z in its own frame).
    pub fn rot(&self) -> Quat {
        Quat::from_rotation_y(self.yaw)
    }

    /// The section's middle.
    pub fn centre(&self) -> Vec3 {
        self.axis + self.rot() * Vec3::new(0.0, 0.0, -self.radius)
    }

    /// The width of a flat panel at the centre spanning the same angle.
    pub fn flat_width(&self) -> f32 {
        2.0 * self.radius * (self.angle / 2.0).tan()
    }
}

#[derive(Default)]
pub struct Layout {
    body: Follow,
    pub shape: Shape,
    /// How far the windows with the keys have come to the middle (0 at their places, 1 there).
    front: f32,
}

impl Layout {
    /// One frame: the head at `head` facing `head_yaw` (radians about +Y, 0 looking along -Z), `dt` seconds on;
    /// whether a window takes the keys.
    pub fn step(&mut self, head: Vec3, head_yaw: f32, input: bool, dt: f32) {
        self.body.step(head, head_yaw, BODY_TURN, dt);
        let k = 1.0 - (-FRONT_RATE * dt.clamp(0.0, 0.25)).exp();
        self.front += (input as u8 as f32 - self.front) * k;
    }

    /// The parts' places: `rects` on a window `window` pixels big, pushed apart where they overlap; those with
    /// `input` set moved together to the middle.
    pub fn place(&self, rects: &[[f32; 4]], input: &[bool], window: [f32; 2]) -> Vec<Place> {
        let (moved, shift) = self.moved(rects, input, window);
        moved.iter().zip(input).map(|(r, keyed)| self.put(*r, shift.filter(|_| *keyed), window)).collect()
    }

    /// The pointer's place: on the part its `tip` is over (the topmost), at the same pixel of it as on the screen
    /// (a part's inside is not stretched as their places are), else at its place on the cylinder, so it shows between
    /// parts too.
    pub fn place_pointer(
        &self,
        rects: &[[f32; 4]],
        input: &[bool],
        window: [f32; 2],
        ptr: [f32; 4],
        tip: [f32; 2],
    ) -> Place {
        let (moved, shift) = self.moved(rects, input, window);
        let inside = |r: &[f32; 4]| (r[0]..r[0] + r[2]).contains(&tip[0]) && (r[1]..r[1] + r[3]).contains(&tip[1]);
        // Drawn in order, the keyed ones last.
        let over = (0..rects.len()).filter(|&i| inside(&rects[i])).max_by_key(|&i| (input[i], i));
        match over {
            Some(i) => {
                let p = self.put(moved[i], shift.filter(|_| input[i]), window);
                let (a, r) = (self.shape.span / window[0].max(1.0), rects[i]);
                let off = [ptr[0] + ptr[2] / 2.0 - r[0] - r[2] / 2.0, ptr[1] + ptr[3] / 2.0 - r[1] - r[3] / 2.0];
                Place {
                    axis: p.axis - Vec3::Y * (off[1] * a * p.radius),
                    yaw: p.yaw - off[0] * a,
                    radius: p.radius,
                    angle: ptr[2] * a,
                    height: ptr[3] * a * p.radius,
                }
            }
            None => self.put(ptr, None, window),
        }
    }

    /// Where a ray from `from` along `dir` meets the parts (the topmost as drawn): the window pixel under it, as the
    /// pointer would be placed there, and what it met. `flat`: the parts are flat panels, not cylinder sections.
    pub fn hit(
        &self,
        rects: &[[f32; 4]],
        input: &[bool],
        window: [f32; 2],
        from: Vec3,
        dir: Vec3,
        flat: bool,
    ) -> Option<Hit> {
        let (moved, shift) = self.moved(rects, input, window);
        let a = self.shape.span / window[0].max(1.0);
        let mut order: Vec<usize> = (0..rects.len()).collect();
        order.sort_by_key(|&i| std::cmp::Reverse((input[i], i)));
        order.into_iter().find_map(|i| {
            let on = Grip { place: self.put(moved[i], shift.filter(|_| input[i]), window), rect: rects[i], a, flat };
            let (px, t) = on.pixel(from, dir, true)?;
            Some(Hit { px, t, on })
        })
    }

    /// How far along a ray the cylinder the windows are on is (the laser's end between windows).
    pub fn surface(&self, from: Vec3, dir: Vec3) -> Option<f32> {
        let p = Place { axis: self.body.anchor, yaw: 0.0, radius: self.shape.radius, angle: 0.0, height: 0.0 };
        section_hit(&p, from, dir, false).map(|(_, t)| t)
    }

    /// The rects pushed apart, and the keyed ones' shift to the middle (yaw, height per radius, radius).
    fn moved(&self, rects: &[[f32; 4]], input: &[bool], window: [f32; 2]) -> (Vec<[f32; 4]>, Option<[f32; 3]>) {
        let mut rects = rects.to_vec();
        separate(&mut rects, GAP);
        let mut group = None;
        for (r, _) in rects.iter().zip(input).filter(|(_, i)| **i) {
            crate::render::vrui::grow(&mut group, *r);
        }
        let shift = group.map(|g| {
            let (yaw, up) = at(&self.shape, g[0] + g[2] / 2.0, g[1] + g[3] / 2.0, window);
            let (t, r) = (self.front, self.shape.radius);
            [-yaw * t, (-INPUT_DOWN.tan() - up) * t, r + (r * INPUT_NEAR - r) * t]
        });
        (rects, shift)
    }

    /// A rect's section of the cylinder, moved by `shift` if given.
    fn put(&self, r: [f32; 4], shift: Option<[f32; 3]>, window: [f32; 2]) -> Place {
        let a = self.shape.span / window[0].max(1.0);
        let (mut yaw, mut up) = at(&self.shape, r[0] + r[2] / 2.0, r[1] + r[3] / 2.0, window);
        let mut d = self.shape.radius;
        if let Some([dy, du, dd]) = shift {
            (yaw, up, d) = (yaw + dy, up + du, dd);
        }
        Place {
            axis: self.body.anchor + Vec3::new(0.0, d * up, 0.0),
            yaw: self.body.yaw + yaw,
            radius: d,
            angle: r[2] * a,
            height: r[3] * a * d,
        }
    }

    /// Placed afresh at the next step (the runtime re-centred the room).
    pub fn reset(&mut self) {
        self.body.placed = false;
    }
}

/// Rects (x, y, w, h) pushed apart until none come within `gap` of another, each pair along the way they overlap
/// least, half each.
pub fn separate(rects: &mut [[f32; 4]], gap: f32) {
    for _ in 0..64 {
        let mut moved = false;
        for i in 0..rects.len() {
            for j in i + 1..rects.len() {
                let (a, b) = (rects[i], rects[j]);
                let ox = (a[0] + a[2]).min(b[0] + b[2]) - a[0].max(b[0]) + gap;
                let oy = (a[1] + a[3]).min(b[1] + b[3]) - a[1].max(b[1]) + gap;
                if ox <= 0.01 || oy <= 0.01 {
                    continue;
                }
                let axis = if ox < oy { 0 } else { 1 };
                let push = ox.min(oy) / 2.0;
                let dir = if b[axis] + b[axis + 2] / 2.0 >= a[axis] + a[axis + 2] / 2.0 { 1.0 } else { -1.0 };
                rects[i][axis] -= dir * push;
                rects[j][axis] += dir * push;
                moved = true;
            }
        }
        if !moved {
            break;
        }
    }
}

/// The yaw to the left, and the height as a length per radius, of a point on a window `window` pixels big.
fn at(shape: &Shape, x: f32, y: f32, window: [f32; 2]) -> (f32, f32) {
    let a = shape.span / window[0].max(1.0);
    let down = (y - window[1] / 2.0) * a;
    (-(x - window[0] / 2.0) * a, -down * if down > 0.0 { shape.stretch } else { 1.0 } - CENTRE_DOWN.tan())
}

/// An angle into -pi..pi.
/// A ray's meeting with a cylinder section: the offset from its middle (angle to the right, metres down) and the
/// distance; the nearer of the two crossings that falls on the section.
fn section_hit(p: &Place, from: Vec3, dir: Vec3, bounded: bool) -> Option<([f32; 2], f32)> {
    let o = from - p.axis;
    let (a, b) = (dir.x * dir.x + dir.z * dir.z, o.x * dir.x + o.z * dir.z);
    let c = o.x * o.x + o.z * o.z - p.radius * p.radius;
    let disc = b * b - a * c;
    if a < 1e-9 || disc < 0.0 {
        return None;
    }
    let s = disc.sqrt();
    [(-b - s) / a, (-b + s) / a].into_iter().filter(|t| *t > 0.0).find_map(|t| {
        let h = o + dir * t;
        let right = wrap(p.yaw - (-h.x).atan2(-h.z));
        (!bounded || right.abs() <= p.angle / 2.0 && h.y.abs() <= p.height / 2.0).then_some(([right, -h.y], t))
    })
}

/// A ray's meeting with a flat panel at the section's middle: the offset (metres right, down) and the distance.
fn flat_hit(p: &Place, from: Vec3, dir: Vec3, bounded: bool) -> Option<([f32; 2], f32)> {
    let (rot, c) = (p.rot(), p.centre());
    let n = rot * Vec3::Z;
    let dn = dir.dot(n);
    if dn > -1e-6 {
        return None;
    }
    let t = (c - from).dot(n) / dn;
    let h = from + dir * t - c;
    let (x, y) = (h.dot(rot * Vec3::X), h.dot(Vec3::Y));
    let inside = x.abs() <= p.flat_width() / 2.0 && y.abs() <= p.height / 2.0;
    (t > 0.0 && (!bounded || inside)).then_some(([x, -y], t))
}

fn wrap(a: f32) -> f32 {
    let tau = std::f32::consts::TAU;
    (a + std::f32::consts::PI).rem_euclid(tau) - std::f32::consts::PI
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEAD: Vec3 = Vec3::new(0.0, 1.2, 0.0);
    const WINDOW: [f32; 2] = [1920.0, 1080.0];
    const MID: [f32; 4] = [860.0, 490.0, 200.0, 100.0];

    fn settle(l: &mut Layout, yaw: f32, input: bool) {
        l.step(HEAD, yaw, input, 0.0);
        for _ in 0..300 {
            l.step(HEAD, yaw, input, 1.0 / 60.0);
        }
    }

    fn yaw_of(at: Vec3) -> f32 {
        let d = at - HEAD;
        (-d.x).atan2(-d.z)
    }

    fn one(l: &Layout, r: [f32; 4]) -> Place {
        l.place(&[r], &[false], WINDOW)[0]
    }

    #[test]
    fn windows_keep_their_places_on_one_cylinder() {
        let mut l = Layout::default();
        settle(&mut l, 0.0, false);
        // A window in the middle: straight ahead at eye level.
        let p = one(&l, MID);
        assert!(yaw_of(p.centre()).abs() < 1e-3 && (p.centre().y - HEAD.y).abs() < 1e-3, "{p:?}");
        assert!(((p.centre() - HEAD).length() - Shape::default().radius).abs() < 1e-3);
        // Pixels stay square: the section's arc over its height is the rect's.
        assert!((p.radius * p.angle / p.height - 2.0).abs() < 1e-3);
        // A bar across the bottom right corner: right and low, on the same cylinder, upright like the rest.
        let q = one(&l, [1720.0, 1030.0, 200.0, 50.0]);
        assert!((yaw_of(q.centre()) + 40.3 * DEG).abs() < 0.2 * DEG, "{}", yaw_of(q.centre()) / DEG);
        assert!(q.centre().y < HEAD.y - 0.5 && q.axis.x == p.axis.x && q.radius == p.radius);
        assert!((q.rot() * Vec3::Y).dot(Vec3::Y) > 0.9999);
    }

    #[test]
    fn the_bottom_half_spreads_further_down() {
        let mut l = Layout::default();
        settle(&mut l, 0.0, false);
        // The same distance above and below the middle: the one below goes the stretch times as far.
        let (up, down) = (one(&l, [860.0, 90.0, 200.0, 100.0]), one(&l, [860.0, 890.0, 200.0, 100.0]));
        let (a, b) = (up.axis.y - HEAD.y, HEAD.y - down.axis.y);
        assert!((b / a - Shape::default().stretch).abs() < 1e-3, "{a} {b}");
    }

    #[test]
    fn overlapping_windows_are_pushed_apart() {
        let mut r = [[0.0, 0.0, 100.0, 50.0], [90.0, 10.0, 100.0, 50.0], [400.0, 0.0, 10.0, 10.0]];
        separate(&mut r, 8.0);
        // Overlapping 10 across (less than 40 down): apart across, 8 between them; the far one untouched.
        assert_eq!(r[0], [-9.0, 0.0, 100.0, 50.0]);
        assert_eq!(r[1], [99.0, 10.0, 100.0, 50.0]);
        assert_eq!(r[2], [400.0, 0.0, 10.0, 10.0]);
    }

    #[test]
    fn the_body_holds_for_a_glance_and_follows_a_turn() {
        let mut l = Layout::default();
        settle(&mut l, 0.0, false);
        // A look at the screen's edge, 50 degrees aside: everything stays.
        settle(&mut l, 50f32.to_radians(), false);
        assert!(yaw_of(one(&l, MID).centre()).abs() < 1e-3);
        // Turned 100 degrees left: the middle comes round in front.
        settle(&mut l, 100f32.to_radians(), false);
        let at = one(&l, MID).centre();
        assert!((yaw_of(at) - 100f32.to_radians()).abs() < 3f32.to_radians(), "{at}");
    }

    #[test]
    fn windows_with_the_keys_come_to_the_middle_together() {
        let mut l = Layout::default();
        let (menu, sub, bar) =
            ([1500.0, 300.0, 200.0, 300.0], [1710.0, 400.0, 150.0, 100.0], [0.0, 1000.0, 400.0, 60.0]);
        settle(&mut l, 0.0, true);
        let p = l.place(&[menu, sub, bar], &[true, true, false], WINDOW);
        // The menu and its submenu, side by side as on the screen, about the middle, nearer.
        let (a, b) = (yaw_of(p[0].centre()), yaw_of(p[1].centre()));
        assert!(
            a > 0.0
                && b < 0.0
                && ((a + b) / 2.0 - (sub[2] - menu[2]) / 2.0 * Shape::default().span / WINDOW[0] / 2.0).abs() < 0.05
        );
        assert!((p[0].radius - 1.2).abs() < 1e-3);
        // The bar stays where it was.
        assert_eq!(p[2], one(&l, bar));
        settle(&mut l, 0.0, false);
        assert!(yaw_of(l.place(&[menu], &[true], WINDOW)[0].centre()) < -20.0 * DEG);
    }

    #[test]
    fn the_pointer_shows_between_windows_and_moves_with_the_one_it_is_over() {
        let mut l = Layout::default();
        settle(&mut l, 0.0, true);
        let (menu, bar) = ([1500.0, 300.0, 200.0, 300.0], [0.0, 1000.0, 400.0, 60.0]);
        let (rects, input) = ([menu, bar], [true, false]);
        let ptr = |x: f32, y: f32| ([x, y, 20.0, 30.0], [x, y]);
        // Between windows: at its place on the cylinder, as a window there would be.
        let (r, tip) = ptr(900.0, 500.0);
        assert_eq!(l.place_pointer(&rects, &input, WINDOW, r, tip), one(&l, r));
        // Over the keyed menu: where the menu has gone, at the same spot on it.
        let (r, tip) = ptr(1550.0, 350.0);
        let p = l.place_pointer(&rects, &input, WINDOW, r, tip);
        let m = l.place(&rects, &input, WINDOW)[0];
        assert!((p.radius - m.radius).abs() < 1e-4 && (p.axis - m.axis).length() < 0.2);
        assert!(yaw_of(p.centre()) > yaw_of(m.centre()), "left of the menu's middle");
    }

    /// Settings' VR page: farther moves the windows out and they look smaller, as a real screen would; the size
    /// spreads them wider.
    #[test]
    fn the_shape_follows_the_settings() {
        let mut l = Layout::default();
        settle(&mut l, 0.0, false);
        let r = [1500.0, 800.0, 200.0, 100.0];
        let base = one(&l, r);
        assert_eq!(Shape::of(140, 100, 120), Shape::default());
        l.shape = Shape::of(280, 100, 120);
        let far = one(&l, r);
        let across = |p: Place| (p.centre() - HEAD).with_y(0.0).length();
        assert!((across(far) - 2.8).abs() < 1e-3);
        // Twice as far: half the angle, and the same width and height in metres.
        assert!((far.angle - base.angle / 2.0).abs() < 1e-5 && (far.height - base.height).abs() < 1e-4);
        assert!((yaw_of(far.centre()) - yaw_of(base.centre()) / 2.0).abs() < 1e-4);
        l.shape = Shape::of(140, 150, 120);
        let big = one(&l, r);
        assert!((big.angle - base.angle * 1.5).abs() < 1e-5 && yaw_of(big.centre()) < yaw_of(base.centre()));
    }

    /// In the stretched lower half the tip is drawn on the pixel of the window that a click there hits.
    #[test]
    fn a_ray_finds_the_pixel_the_pointer_would_show_at() {
        let mut l = Layout::default();
        settle(&mut l, 0.3, true);
        let rects = [[200.0, 800.0, 600.0, 200.0], [1500.0, 100.0, 300.0, 400.0], [700.0, 700.0, 300.0, 300.0]];
        let input = [false, false, true];
        let hand = HEAD + Vec3::new(0.25, -0.4, -0.2);
        for tip in [[260.0, 820.0], [1600.0, 380.0], [850.0, 850.0], [790.0, 990.0]] {
            let q = l.place_pointer(&rects, &input, WINDOW, [tip[0], tip[1], 20.0, 30.0], tip);
            let corner = q.axis + Quat::from_rotation_y(q.yaw + q.angle / 2.0) * Vec3::new(0.0, 0.0, -q.radius);
            let at = corner + Vec3::Y * (q.height / 2.0);
            let Hit { px, t, on } = l.hit(&rects, &input, WINDOW, hand, (at - hand).normalize(), false).expect("a hit");
            // Past the part's edge a drag goes on in its pixels.
            let past = Quat::from_rotation_y(-0.3) * (at - hand).normalize();
            assert!(on.pixel(hand, past, true).is_none_or(|(p, _)| p != px));
            assert!(on.pixel(hand, past, false).unwrap().0[0] > tip[0] + 100.0, "{tip:?}");
            assert!((px[0] - tip[0]).abs() < 0.05 && (px[1] - tip[1]).abs() < 0.05, "{tip:?}: {px:?}");
            assert!((t - hand.distance(at)).abs() < 1e-3, "{tip:?}");
        }
        // Between windows, and behind.
        assert!(l.hit(&rects, &input, WINDOW, HEAD, Vec3::Y, false).is_none());
        assert!(l.hit(&rects, &input, WINDOW, HEAD, Quat::from_rotation_y(0.3) * Vec3::Z, false).is_none());
        // A flat panel's middle is its rect's.
        let p = l.place(&rects, &input, WINDOW)[1];
        let px = l.hit(&rects, &input, WINDOW, hand, (p.centre() - hand).normalize(), true).expect("flat").px;
        assert!((px[0] - 1650.0).abs() < 0.05 && (px[1] - 300.0).abs() < 0.05, "{px:?}");
    }

    #[test]
    fn the_tip_is_on_the_pixel_it_clicks() {
        let mut l = Layout::default();
        settle(&mut l, 0.0, false);
        let bar = [200.0, 800.0, 600.0, 200.0];
        let p = l.place(&[bar], &[false], WINDOW)[0];
        let a = Shape::default().span / WINDOW[0];
        for tip in [[260.0, 820.0], [700.0, 990.0]] {
            let q = l.place_pointer(&[bar], &[false], WINDOW, [tip[0], tip[1], 20.0, 30.0], tip);
            // The pointer's top left corner, and the bar's pixel at the tip.
            let (yaw, y) = (q.yaw + q.angle / 2.0, q.axis.y + q.height / 2.0);
            let off = [tip[0] - bar[0] - bar[2] / 2.0, tip[1] - bar[1] - bar[3] / 2.0];
            assert!((yaw - (p.yaw - off[0] * a)).abs() < 1e-5, "{tip:?}");
            assert!((y - (p.axis.y - off[1] * a * p.radius)).abs() < 1e-5, "{tip:?}");
        }
    }

    #[test]
    fn turns_the_short_way_across_behind() {
        let mut l = Layout::default();
        // 160 to -110 degrees is 90 degrees across behind, not 270 the other way round.
        settle(&mut l, 160f32.to_radians(), false);
        l.step(HEAD, (-110f32).to_radians(), false, 1.0 / 60.0);
        let first = yaw_of(one(&l, MID).centre());
        assert!(first > 160f32.to_radians(), "{}", first.to_degrees());
        settle(&mut l, (-110f32).to_radians(), false);
        assert!(wrap(yaw_of(one(&l, MID).centre()) - (-110f32).to_radians()).abs() < 3f32.to_radians());
    }
}
