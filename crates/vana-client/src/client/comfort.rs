//! VR comfort (ours; Settings' VR Comfort page), in the headset only: the view's shake and the screen flashes scaled,
//! the trails (op 0x0e's feedback blur) dropped, and the cutscene camera held still between short blinks to black
//! instead of moving the view on its own.

use super::World;
use crate::render::Camera;

/// The settings (config vr_shake, vr_flash, vr_trails, vr_cutscene); the defaults are retail's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Comfort {
    pub shake: f32,
    pub flash: f32,
    pub trails: bool,
    pub blink: bool,
}

impl Default for Comfort {
    fn default() -> Self {
        Self { shake: 1.0, flash: 1.0, trails: true, blink: false }
    }
}

impl Comfort {
    pub fn of(cfg: &crate::config::Config) -> Self {
        Self {
            shake: cfg.vr_shake.min(100) as f32 / 100.0,
            flash: cfg.vr_flash.min(100) as f32 / 100.0,
            trails: cfg.vr_trails,
            blink: cfg.vr_cutscene == 1,
        }
    }
}

/// How far the cutscene camera may move or turn from the held view before it blinks there, the blink's each half
/// (seconds) and the least time between blinks.
const MOVE: f32 = 1.5;
const TURN: f32 = 25.0 * std::f32::consts::PI / 180.0;
const BLINK: f32 = 0.12;
const GAP: f32 = 0.5;

/// The held cutscene camera and the blink: the darkness (0..1), going dark, the time since the last.
#[derive(Default)]
pub struct Hold {
    cam: Option<Camera>,
    dark: f32,
    out: bool,
    since: f32,
}

fn on(w: &World) -> Comfort {
    if w.vr_eyes { w.comfort } else { Comfort::default() }
}

/// The view's shake scale.
pub fn shake(w: &World) -> f32 {
    on(w).shake
}

/// The screen flash, its alpha scaled (none at 0).
pub fn flash(w: &World, f: Option<[f32; 4]>) -> Option<[f32; 4]> {
    let k = on(w).flash;
    f.filter(|_| k > 0.0).map(|[r, g, b, a]| [r, g, b, a * k])
}

/// The feedback blur, unless trails are off.
pub fn blur<T>(w: &World, b: Option<T>) -> Option<T> {
    b.filter(|_| on(w).trails)
}

/// The blink's darkness over the scene.
pub fn dark(w: &World) -> f32 {
    if w.vr_eyes { w.vr_hold.dark } else { 0.0 }
}

/// The camera the game forces (a rig's or the cutscene's), the held one while blinks are on.
pub fn forced(w: &World) -> Option<Camera> {
    let c = super::rig_camera(w).or_else(|| super::event::camera(w))?;
    if w.vr_eyes && w.comfort.blink { w.vr_hold.cam.or(Some(c)) } else { Some(c) }
}

/// One frame: the held camera kept until the forced one has moved or turned too far, then a blink to it.
pub fn step(w: &mut World, dt: f32) {
    let want =
        (w.vr_eyes && w.comfort.blink).then(|| super::rig_camera(w).or_else(|| super::event::camera(w))).flatten();
    let before = w.vr_hold.cam.map(|c| c.eye);
    hold(&mut w.vr_hold, want, dt);
    if let (Some(a), Some(b)) = (before, w.vr_hold.cam.map(|c| c.eye))
        && a != b
    {
        log::info!("VR: cutscene camera blinked {:.1} m on", (b - a).length());
    }
}

fn hold(h: &mut Hold, want: Option<Camera>, dt: f32) {
    h.since += dt;
    let Some(want) = want else {
        (h.cam, h.out) = (None, false);
        h.dark = (h.dark - dt / BLINK).max(0.0);
        return;
    };
    // The cutscene's first view comes at once, as retail's cut to it does.
    let held = *h.cam.get_or_insert(want);
    if !h.out && h.dark == 0.0 && h.since >= GAP && far(&held, &want) {
        h.out = true;
    }
    if h.out {
        h.dark += dt / BLINK;
        if h.dark >= 1.0 {
            (h.dark, h.out, h.cam, h.since) = (1.0, false, Some(want), 0.0);
        }
    } else {
        h.dark = (h.dark - dt / BLINK).max(0.0);
    }
}

fn far(a: &Camera, b: &Camera) -> bool {
    let heading = |c: &Camera| {
        let d = c.target - c.eye;
        d.x.atan2(d.z)
    };
    let turn =
        (heading(a) - heading(b) + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
    (a.eye - b.eye).length() > MOVE || turn.abs() > TURN
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec3;

    fn cam(x: f32, look: Vec3) -> Camera {
        Camera { eye: Vec3::new(x, 0.0, 0.0), target: Vec3::new(x, 0.0, 0.0) + look, ..Default::default() }
    }

    /// A slow pan holds the view, then blinks to where the camera has got to; with no cutscene the view is free.
    #[test]
    fn a_moving_cutscene_camera_holds_then_blinks() {
        let mut h = Hold::default();
        let dt = 1.0 / 60.0;
        hold(&mut h, Some(cam(0.0, Vec3::Z)), dt);
        assert_eq!(h.cam.unwrap().eye.x, 0.0);
        let mut x = 0.0;
        let mut blinks = 0;
        for _ in 0..240 {
            x += 1.0 * dt;
            let was = h.cam.unwrap().eye.x;
            hold(&mut h, Some(cam(x, Vec3::Z)), dt);
            assert!(h.dark <= 1.0);
            if h.cam.unwrap().eye.x != was {
                blinks += 1;
                assert_eq!(h.dark, 1.0, "it moves only in the dark");
            }
        }
        // 4 m at 1 m/s: a jump each 1.5 m.
        assert_eq!(blinks, 2);
        // A turn past 25 degrees blinks too.
        let mut h = Hold::default();
        hold(&mut h, Some(cam(0.0, Vec3::Z)), 1.0);
        hold(&mut h, Some(cam(0.0, Vec3::new(1.0, 0.0, 1.0))), dt);
        assert!(h.out);
        // The cutscene over: nothing held, the dark fades.
        hold(&mut h, None, 1.0);
        assert_eq!((h.cam.is_none(), h.dark), (true, 0.0));
    }
}
