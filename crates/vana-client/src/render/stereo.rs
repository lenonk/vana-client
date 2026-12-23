//! VR stereo (ours, not retail; client/xr drives it): each eye's camera, from the game's camera and the head the
//! runtime tracks, and each eye's scene targets and finished frame.
//!
//! The game's camera gives the place and the heading; the head adds its movement from where it was when VR began
//! (or the runtime re-centred). The game camera's pitch is left out: the horizon stays level, as the room is. The head
//! and the eyes never go through the world: each stops short of a wall between it and the game's camera (which the
//! game keeps out of walls), whether the head moved or the camera turned.

use super::scale::SceneScale;
use super::vrblit::{Blit, Mode};
use super::{Camera, Gpu};
use glam::{Mat3, Quat, Vec2, Vec3};

/// World units per metre of head movement *(inferred: a yalm taken as a metre; a Hume's status box is 1.9 units tall)*.
pub const UNITS_PER_METRE: f32 = 1.0;

/// One eye this frame in the runtime's room space (OpenXR LOCAL: metres, +Y up, -Z ahead): its pose, and its field
/// of view as tangents (left, right, down, up; left and down negative).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Eye {
    pub pos: Vec3,
    pub rot: Quat,
    pub tan: [f32; 4],
}

/// This frame's eyes, the room-space head position and heading the game's camera is anchored to, the size each
/// eye's world is drawn at, and the size the headset asks for (FSR 1 takes the world up to it when smaller).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Views {
    pub eyes: [Eye; 2],
    pub origin: (Vec3, f32),
    pub size: [u32; 2],
    pub out: [u32; 2],
}

/// How far short of a wall the head and eyes stop (world units): past the near plane's corners in a headset's view.
pub const WALL_GAP: f32 = 0.3;

/// `to`, moved back along `from -> to` to stop WALL_GAP short of the first wall `wall` (from, to: the hit) finds.
fn short_of(from: Vec3, to: Vec3, wall: &impl Fn(Vec3, Vec3) -> Option<Vec3>) -> Vec3 {
    let d = to - from;
    let len = d.length();
    if len < 1e-5 {
        return to;
    }
    let dir = d / len;
    match wall(from, to + dir * WALL_GAP) {
        Some(hit) => from + dir * ((hit - from).dot(dir) - WALL_GAP).clamp(0.0, len),
        None => to,
    }
}

/// A camera and its projection's aspect.
pub type View = (Camera, f32);

/// The frame's cameras: the head (both eyes' frustums in one, for what is decided once a frame: culling, posing)
/// and each eye.
pub struct Cameras {
    pub head: View,
    pub eyes: [View; 2],
}

/// The heading of a rotation in room space: the angle about +Y of its view direction, 0 looking down -Z.
pub fn yaw(rot: Quat) -> f32 {
    let ahead = rot * Vec3::NEG_Z;
    (-ahead.x).atan2(-ahead.z)
}

/// The frame's cameras for `v`, the game's camera giving the place and heading; `wall` finds the first wall on a
/// segment (the game camera's collision), so no eye is ever placed in one.
pub fn cameras(v: &Views, game: &Camera, wall: impl Fn(Vec3, Vec3) -> Option<Vec3>) -> Cameras {
    // Room axes into the world: room +X to the camera's right, +Y to the world's up (-Y), -Z to its level heading;
    // the head's heading at the origin turned to that heading.
    let up = Vec3::NEG_Y;
    let ahead =
        Vec3::new(game.target.x - game.eye.x, 0.0, game.target.z - game.eye.z).try_normalize().unwrap_or(Vec3::X);
    let basis = Mat3::from_cols(ahead.cross(up), up, -ahead) * Mat3::from_rotation_y(-v.origin.1);
    let dist = game.eye.distance(game.target).max(1.0);
    let place = |pos: Vec3| game.eye + basis * (pos - v.origin.0) * UNITS_PER_METRE;
    let camera = |at: Vec3, rot: Quat, tan: [f32; 4]| -> View {
        let r = basis * Mat3::from_quat(rot);
        let [l, rt, d, u] = tan;
        let (w, h) = ((rt - l).max(1e-3), (u - d).max(1e-3));
        // An off-axis frustum as the symmetric one plus an NDC offset (the jitter's place in Camera::proj).
        let cam = Camera {
            eye: at,
            target: at + r * Vec3::NEG_Z * dist,
            up: r * Vec3::Y,
            fov_y: 2.0 * (h / 2.0).atan(),
            jitter: Vec2::new(-(rt + l) / w, -(u + d) / h),
        };
        (cam, w / h)
    };
    let [a, b] = v.eyes;
    let union = [a.tan[0].min(b.tan[0]), a.tan[1].max(b.tan[1]), a.tan[2].min(b.tan[2]), a.tan[3].max(b.tan[3])];
    // The head stops short of a wall between it and the game's camera, the eyes (moved with it) short of one between
    // them and the head.
    let head = place((a.pos + b.pos) / 2.0);
    let held = short_of(game.eye, head, &wall);
    let eye = |e: &Eye| camera(short_of(held, place(e.pos) + held - head, &wall), e.rot, e.tan);
    Cameras { head: camera(held, a.rot.slerp(b.rot, 0.5), union), eyes: [eye(&a), eye(&b)] }
}

/// How much larger the marks over actors (name plates, target cursors) look in the headset than on the screen,
/// beside the world: a headset shows fewer pixels to a degree, and small text needs more of them.
pub const MARK_SCALE: f32 = 1.5;

/// The UI pixels of an eye's canvas for the marks over actors: as many to a unit of view tangent as the flat UI
/// (`layout`, seen through the game camera's `game_fov`) has, over the eye's tangent span, divided by MARK_SCALE.
pub fn mark_canvas(layout: [u32; 2], game_fov: f32, eye_fov: f32, eye_aspect: f32) -> [u32; 2] {
    let h = layout[1] as f32 * (eye_fov / 2.0).tan() / (game_fov / 2.0).tan().max(1e-3) / MARK_SCALE;
    [(h * eye_aspect).round().max(1.0) as u32, h.round().max(1.0) as u32]
}

/// Each eye's scene targets and finished frame, the UI's layer, and the window's mirror of the left eye.
pub struct Targets {
    format: wgpu::TextureFormat,
    scale: [SceneScale; 2],
    frames: [Option<wgpu::Texture>; 2],
    /// Drawn smaller than the headset asks: each eye's finished world before FSR 1 takes it up into `frames`.
    low: [Option<wgpu::Texture>; 2],
    fsr: Option<super::upscale::fsr1::Fsr1>,
    ui: Option<wgpu::Texture>,
    /// The UI's pieces for the headset (render/vrui.rs), two windows wide and high.
    atlas: Option<wgpu::Texture>,
    mirror: Blit,
    over: Blit,
}

impl Targets {
    pub fn new(gpu: &Gpu, format: wgpu::TextureFormat) -> Self {
        Self {
            format,
            scale: [SceneScale::new(gpu, format), SceneScale::new(gpu, format)],
            frames: [None, None],
            low: [None, None],
            fsr: None,
            ui: None,
            atlas: None,
            mirror: Blit::new(&gpu.device, format, format, Mode::Opaque),
            over: Blit::new(&gpu.device, format, format, Mode::Over),
        }
    }

    /// Eye `eye`'s scene targets at `size`: colour, depth, its texture, and the plain view the world draws through.
    pub fn target(
        &mut self,
        gpu: &Gpu,
        eye: usize,
        size: [u32; 2],
    ) -> (wgpu::TextureView, wgpu::TextureView, wgpu::Texture, wgpu::TextureView) {
        let s = &mut self.scale[eye];
        let (view, depth, tex) = s.target(gpu, size);
        let raw = s.raw_view().unwrap_or_else(|| view.clone());
        (view, depth, tex, raw)
    }

    fn texture(gpu: &Gpu, format: wgpu::TextureFormat, size: [u32; 2], label: &str) -> wgpu::Texture {
        gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d { width: size[0].max(1), height: size[1].max(1), depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[format.add_srgb_suffix(), format.remove_srgb_suffix()],
        })
    }

    /// Eye `eye`'s drawn scene into its finished frame (`out` big), through the scaling pass (gamma, anti-aliasing,
    /// grading); drawn smaller, then through FSR 1 (sharpened at `sharpness`, 0 none .. 1 most).
    #[allow(clippy::too_many_arguments)]
    pub fn finish(
        &mut self,
        gpu: &Gpu,
        encoder: &mut wgpu::CommandEncoder,
        eye: usize,
        gamma: [f32; 3],
        smaa: bool,
        grading: u32,
        out: [u32; 2],
        sharpness: f32,
    ) {
        let Some(size) = self.scale[eye].size() else { return };
        let fits = |t: &Option<wgpu::Texture>, s: [u32; 2]| t.as_ref().is_some_and(|f| [f.width(), f.height()] == s);
        if !fits(&self.frames[eye], out) {
            self.frames[eye] = Some(Self::texture(gpu, self.format, out, "vr eye"));
        }
        if size == out {
            self.low[eye] = None;
            let view = self.frames[eye].as_ref().unwrap().create_view(&Default::default());
            self.scale[eye].blit(gpu, encoder, &view, size, gamma, None, smaa, grading, None);
            return;
        }
        if !fits(&self.low[eye], size) {
            self.low[eye] = Some(Self::texture(gpu, self.format, size, "vr eye low"));
        }
        let (low, frame) = (self.low[eye].as_ref().unwrap(), self.frames[eye].as_ref().unwrap());
        self.scale[eye].blit(
            gpu,
            encoder,
            &low.create_view(&Default::default()),
            size,
            gamma,
            None,
            smaa,
            grading,
            None,
        );
        let fsr = self.fsr.get_or_insert_with(|| super::upscale::fsr1::Fsr1::new(gpu, self.format));
        fsr.run(gpu, encoder, low, frame, sharpness);
    }

    /// Eye `eye`'s finished frame to draw over, and its size.
    pub fn frame_view(&self, eye: usize) -> Option<(wgpu::TextureView, [u32; 2])> {
        let f = self.frames[eye].as_ref()?;
        Some((f.create_view(&Default::default()), [f.width(), f.height()]))
    }

    pub fn frames(&self) -> Option<[&wgpu::Texture; 2]> {
        Some([self.frames[0].as_ref()?, self.frames[1].as_ref()?])
    }

    /// The left eye into the window, centred at its own shape with black around it.
    pub fn mirror(&self, gpu: &Gpu, encoder: &mut wgpu::CommandEncoder, window: &wgpu::TextureView, size: [u32; 2]) {
        let Some(f) = &self.frames[0] else { return };
        let (fw, fh) = (f.width() as f32, f.height() as f32);
        let (ww, wh) = (size[0] as f32, size[1] as f32);
        let k = (ww / fw).min(wh / fh);
        let (w, h) = (fw * k, fh * k);
        let bind = self.mirror.bind(&gpu.device, f);
        let vp = [((ww - w) / 2.0).floor(), ((wh - h) / 2.0).floor(), w.floor(), h.floor()];
        self.mirror.draw(encoder, window, &bind, Some(wgpu::Color::BLACK), Some(vp));
    }

    /// The UI's layer at the window's size, cleared: the UI draws into it in place of the window.
    pub fn ui_layer(&mut self, gpu: &Gpu, encoder: &mut wgpu::CommandEncoder, size: [u32; 2]) -> wgpu::TextureView {
        if self.ui.as_ref().is_none_or(|t| [t.width(), t.height()] != size) {
            self.ui = Some(Self::texture(gpu, self.format, size, "vr ui"));
        }
        let view = self.ui.as_ref().unwrap().create_view(&Default::default());
        encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("vr ui clear"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        view
    }

    /// The UI's layer over the window, as if drawn there.
    pub fn ui_over(&self, gpu: &Gpu, encoder: &mut wgpu::CommandEncoder, window: &wgpu::TextureView) {
        let Some(ui) = &self.ui else { return };
        let bind = self.over.bind(&gpu.device, ui);
        self.over.draw(encoder, window, &bind, None, None);
    }

    /// The UI's atlas for a window `size` big, cleared: its pieces draw into their cells.
    pub fn ui_atlas(&mut self, gpu: &Gpu, encoder: &mut wgpu::CommandEncoder, size: [u32; 2]) -> wgpu::TextureView {
        let want = super::vrui::atlas_size(size);
        if self.atlas.as_ref().is_none_or(|t| [t.width(), t.height()] != want) {
            self.atlas = Some(Self::texture(gpu, self.format, want, "vr ui atlas"));
        }
        let view = self.atlas.as_ref().unwrap().create_view(&Default::default());
        encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("vr ui atlas clear"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        view
    }

    pub fn atlas(&self) -> Option<&wgpu::Texture> {
        self.atlas.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn eye(x: f32, tan: [f32; 4]) -> Eye {
        Eye { pos: Vec3::new(x, 1.6, 0.0), rot: Quat::IDENTITY, tan }
    }

    fn ndc(view: &View, p: Vec3) -> Vec3 {
        let c = view.0.view_proj(view.1) * p.extend(1.0);
        c.truncate() / c.w
    }

    #[test]
    fn eyes_sit_either_side_of_the_game_camera_looking_its_way() {
        // The game camera at the origin looking along +Z, up -Y; the head where VR began, facing -Z.
        let game = Camera { eye: Vec3::ZERO, target: Vec3::new(0.0, 2.0, 10.0), up: Vec3::NEG_Y, ..Default::default() };
        let tan = [-1.0, 0.8, -0.9, 0.7];
        let v = Views {
            eyes: [eye(-0.032, tan), eye(0.032, tan)],
            origin: (Vec3::new(0.0, 1.6, 0.0), 0.0),
            size: [8, 8],
            out: [8, 8],
        };
        let c = cameras(&v, &game, |_, _| None);
        let [l, r] = &c.eyes;
        // The left eye is to the left: the camera's right is +X (ahead +Z cross up -Y).
        assert!((l.0.eye - Vec3::new(-0.032, 0.0, 0.0)).length() < 1e-5, "{}", l.0.eye);
        assert!((r.0.eye - Vec3::new(0.032, 0.0, 0.0)).length() < 1e-5, "{}", r.0.eye);
        // Level: the pitch down to the target is left out.
        let ahead = (l.0.target - l.0.eye).normalize();
        assert!((ahead - Vec3::Z).length() < 1e-5, "{ahead}");
        assert!((l.0.up - Vec3::NEG_Y).length() < 1e-5);
        // The frustum's edges land on the NDC edges: left tangent -1 at x = -1, up 0.7 at y = 1.
        let at = l.0.eye + Vec3::Z * 5.0;
        let left_edge = ndc(l, at + Vec3::new(-1.0 * 5.0, 0.0, 0.0));
        assert!((left_edge.x + 1.0).abs() < 1e-4, "{left_edge}");
        let top_edge = ndc(l, at + Vec3::new(0.0, -0.7 * 5.0, 0.0));
        assert!((top_edge.y - 1.0).abs() < 1e-4, "{top_edge}");
        // The head holds both eyes' frustums.
        assert!((c.head.0.eye - Vec3::ZERO).length() < 1e-5);
    }

    #[test]
    fn the_head_and_eyes_stop_short_of_a_wall() {
        let game = Camera {
            eye: Vec3::new(10.0, 0.0, 0.0),
            target: Vec3::new(10.0, 0.0, 5.0),
            up: Vec3::NEG_Y,
            ..Default::default()
        };
        let tan = [-1.0, 1.0, -1.0, 1.0];
        // A wall across z = 10.4; the head leans 0.6 m forward (room -Z is the camera's heading, +Z).
        let wall = |a: Vec3, b: Vec3| {
            let t = (10.4 - a.z) / (b.z - a.z);
            ((0.0..=1.0).contains(&t) && b.z != a.z).then(|| a + (b - a) * t)
        };
        let game = Camera { eye: Vec3::new(10.0, 0.0, 10.0), target: Vec3::new(10.0, 0.0, 15.0), ..game };
        let e = |x: f32| Eye { pos: Vec3::new(x, 1.6, -0.6), rot: Quat::IDENTITY, tan };
        let v =
            Views { eyes: [e(-0.032), e(0.032)], origin: (Vec3::new(0.0, 1.6, 0.0), 0.0), size: [8, 8], out: [8, 8] };
        let c = cameras(&v, &game, wall);
        for cam in [&c.head, &c.eyes[0], &c.eyes[1]] {
            assert!((cam.0.eye.z - (10.4 - WALL_GAP)).abs() < 1e-4, "{}", cam.0.eye);
        }
        // Side by side still.
        assert!((c.eyes[1].0.eye.x - c.eyes[0].0.eye.x - 0.064).abs() < 1e-4);
        // Leaning less than the gap from it: untouched.
        let v = Views {
            eyes: [e(0.0), e(0.0)].map(|mut e| {
                e.pos.z = -0.05;
                e
            }),
            ..v
        };
        assert!((cameras(&v, &game, wall).head.0.eye.z - 10.05).abs() < 1e-4);
    }

    #[test]
    fn marks_keep_their_share_of_the_view_tangent() {
        // A 1080-line UI through a 60 degree camera: an eye seeing twice the tangent gets twice the lines (less the
        // mark scale), at the eye's shape.
        let fov = 60f32.to_radians();
        let eye = 2.0 * ((fov / 2.0).tan() * 2.0).atan();
        let c = mark_canvas([1920, 1080], fov, eye, 0.9);
        assert_eq!(c[1], (2160.0 / MARK_SCALE).round() as u32);
        assert_eq!(c[0], (2160.0 / MARK_SCALE * 0.9).round() as u32);
    }

    #[test]
    fn head_movement_and_turns_follow_from_the_origin() {
        let game = Camera {
            eye: Vec3::new(10.0, 0.0, 0.0),
            target: Vec3::new(10.0, 0.0, 5.0),
            up: Vec3::NEG_Y,
            ..Default::default()
        };
        let tan = [-1.0, 1.0, -1.0, 1.0];
        // VR began facing +X in the room (yaw -90 degrees); since then the head stepped 0.5 m along room +X.
        let start = Quat::from_rotation_y(-std::f32::consts::FRAC_PI_2);
        let e = Eye { pos: Vec3::new(0.5, 1.6, 0.0), rot: start, tan };
        let v = Views { eyes: [e, e], origin: (Vec3::new(0.0, 1.6, 0.0), yaw(start)), size: [8, 8], out: [8, 8] };
        let c = cameras(&v, &game, |_, _| None);
        // A step the way the head faced at the start is a step along the game camera's heading (+Z).
        assert!((c.eyes[0].0.eye - Vec3::new(10.0, 0.0, 0.5)).length() < 1e-5, "{}", c.eyes[0].0.eye);
        let ahead = (c.eyes[0].0.target - c.eyes[0].0.eye).normalize();
        assert!((ahead - Vec3::Z).length() < 1e-5, "{ahead}");
    }
}
