//! VR through OpenXR (ours, not retail; config `vr`). The OpenXR loader finds the runtime the system names (SteamVR,
//! Monado, WiVRn, ...), so nothing here knows which one runs. In the world each eye gets its own view of it (a
//! projection layer; render/stereo.rs) with the UI's pieces on floating layers around it (render/vrui.rs,
//! xr/panel.rs); elsewhere (the lobby) the game's frame is shown on a floating screen.
//!
//! Start-up order, which OpenXR's Vulkan binding (XR_KHR_vulkan_enable) dictates:
//! 1. `Start::new`: the OpenXR instance and the headset (the "system"), and the Vulkan extensions the runtime needs.
//! 2. `Start::wgpu_instance`: our Vulkan instance, with those instance extensions added.
//! 3. `Start::device`: which GPU the runtime drives the headset from; `Gpu::for_xr` opens that one, with the
//!    runtime's device extensions.
//! 4. `Start::session`: the session on our device and queue. The runtime then moves it through its states (`poll`).
//!
//! Each frame: `begin_frame` waits for the runtime's frame time, begins the frame and locates the eyes; the client
//! draws (`draw_eyes`, or `draw_screen` for the floating screen); `end_frame` hands the images back and ends the
//! frame with its layers.

pub mod input;
pub mod laser;
mod panel;

use crate::render::stereo;
use crate::render::vrblit::{Blit, Mode};
use crate::render::vrui::Part;
use anyhow::{Context, Result, anyhow, bail};
use ash::vk::{self, Handle};
use openxr as xr;
use std::ffi::{CStr, CString, c_void};

/// The screen's distance in front of the head (where it was when the screen was placed), and its width, in metres.
const SCREEN_DISTANCE: f32 = 2.0;
const SCREEN_WIDTH: f32 = 2.4;
/// The laser's beam width and its dot's size per metre away from the head (metres).
const BEAM_WIDTH: f32 = 0.005;
const DOT_SIZE: f32 = 0.012;

/// Whether VR was asked for: config `vr`, or FFXI_VR=1 for a run.
pub fn wanted(cfg_vr: bool) -> bool {
    cfg_vr || std::env::var_os("FFXI_VR").is_some_and(|v| v != "0")
}

/// An OpenXR instance and headset, before the GPU is opened.
pub struct Start {
    instance: xr::Instance,
    system: xr::SystemId,
    instance_exts: Vec<&'static CStr>,
    device_exts: Vec<&'static CStr>,
    /// The runtime draws cylinder layers (XR_KHR_composition_layer_cylinder): the UI's parts bend round the head.
    cylinder: bool,
    /// The PS VR2 Sense controllers' profile is on (XR_MNDX_psvr2_interaction).
    psvr2: bool,
}

/// The runtime's space-separated extension names, as the 'static strings wgpu-hal's callbacks take (made once).
fn ext_list(names: &str) -> Vec<&'static CStr> {
    names.split_whitespace().filter_map(|n| CString::new(n).ok()).map(|c| &*Box::leak(c.into_boxed_c_str())).collect()
}

impl Start {
    /// Loads the OpenXR loader and finds a headset. Err when there is no loader, no runtime, or no headset.
    pub fn new() -> Result<Self> {
        // Safety: the system's libopenxr_loader, which follows the OpenXR specification.
        let entry = unsafe { xr::Entry::load(&()) }.map_err(|e| anyhow!("no OpenXR loader: {e}"))?;
        let available = entry.enumerate_extensions().context("listing the runtime's extensions")?;
        if !available.khr_vulkan_enable {
            bail!("the OpenXR runtime has no XR_KHR_vulkan_enable");
        }
        let mut exts = xr::ExtensionSet::default();
        exts.khr_vulkan_enable = true;
        exts.khr_composition_layer_cylinder = available.khr_composition_layer_cylinder;
        let psvr2 = available.other.iter().any(|e| e.as_slice() == input::PSVR2_EXT);
        if psvr2 {
            exts.other.push(input::PSVR2_EXT.to_vec());
        }
        let app = xr::ApplicationInfo {
            application_name: "vana-client",
            application_version: 1,
            engine_name: "vana-client",
            engine_version: 1,
            api_version: xr::Version::new(1, 0, 0),
        };
        let instance = entry.create_instance(&app, &exts, &[], &()).context("creating the OpenXR instance")?;
        let props = instance.properties().context("the runtime's properties")?;
        log::info!("VR: runtime {} {}", props.runtime_name, props.runtime_version);
        let cylinder = available.khr_composition_layer_cylinder;
        log::info!("VR: cylinder layers {}", if cylinder { "yes" } else { "no: flat panels round the head" });
        let system = instance.system(xr::FormFactor::HEAD_MOUNTED_DISPLAY).context("no headset found")?;
        let sys = instance.system_properties(system).context("the headset's properties")?;
        log::info!("VR: headset {:?} (vendor {:#x})", sys.system_name, sys.vendor_id);
        let reqs = instance.graphics_requirements::<xr::Vulkan>(system).context("the runtime's Vulkan requirements")?;
        log::info!(
            "VR: Vulkan {}.{} .. {}.{}",
            reqs.min_api_version_supported.major(),
            reqs.min_api_version_supported.minor(),
            reqs.max_api_version_supported.major(),
            reqs.max_api_version_supported.minor()
        );
        let instance_exts = ext_list(&instance.vulkan_legacy_instance_extensions(system)?);
        let device_exts = ext_list(&instance.vulkan_legacy_device_extensions(system)?);
        log::info!("VR: Vulkan instance extensions {instance_exts:?}, device extensions {device_exts:?}");
        Ok(Self { instance, system, instance_exts, device_exts, cylinder, psvr2 })
    }

    /// Our Vulkan instance, made by wgpu-hal with the runtime's instance extensions added.
    pub fn wgpu_instance(&self) -> Result<wgpu::Instance> {
        let exts = self.instance_exts.clone();
        let callback: Box<wgpu::hal::vulkan::CreateInstanceCallback<'_>> = Box::new(move |args| {
            for e in exts {
                if !args.extensions.contains(&e) {
                    args.extensions.push(e);
                }
            }
        });
        let desc = wgpu::hal::InstanceDescriptor {
            name: "vana-client",
            flags: wgpu::InstanceFlags::from_build_config().with_env(),
            memory_budget_thresholds: Default::default(),
            backend_options: wgpu::BackendOptions::from_env_or_default(),
            telemetry: None,
            display: None,
        };
        // Safety: the callback only adds the extensions the runtime asked for.
        let hal = unsafe { wgpu::hal::vulkan::Instance::init_with_callback(&desc, Some(callback)) }
            .map_err(|e| anyhow!("creating the Vulkan instance for VR: {e}"))?;
        // Safety: a fresh, valid Vulkan instance; wgpu owns it from here.
        Ok(unsafe { wgpu::Instance::from_hal::<wgpu::hal::api::Vulkan>(hal) })
    }

    /// The GPU the runtime drives the headset from, and the device extensions it needs there.
    pub fn device(&self, instance: &wgpu::Instance) -> Result<crate::render::XrDevice> {
        // Safety: only the instance's handle is read.
        let hal = unsafe { instance.as_hal::<wgpu::hal::api::Vulkan>() }.context("not a Vulkan instance")?;
        let raw = hal.shared_instance().raw_instance().handle().as_raw() as *const c_void;
        // Safety: `raw` is a live instance made with the runtime's extensions (wgpu_instance).
        let pd = unsafe { self.instance.vulkan_graphics_device(self.system, raw) }
            .context("asking the runtime for its GPU")?;
        Ok(crate::render::XrDevice { physical_device: pd as u64, device_exts: self.device_exts.clone() })
    }

    /// The session on the GPU's device and queue.
    pub fn session(self, gpu: &crate::render::Gpu) -> Result<Xr> {
        use wgpu::hal::api::Vulkan;
        // Safety: only handles are read; the device outlives the session (App drops Xr first).
        let info = unsafe {
            let inst = gpu.instance.as_hal::<Vulkan>().context("not a Vulkan instance")?;
            let dev = gpu.device.as_hal::<Vulkan>().context("not a Vulkan device")?;
            xr::vulkan::SessionCreateInfo {
                instance: inst.shared_instance().raw_instance().handle().as_raw() as _,
                physical_device: dev.raw_physical_device().as_raw() as _,
                device: dev.raw_device().handle().as_raw() as _,
                queue_family_index: dev.queue_family_index(),
                queue_index: dev.queue_index(),
            }
        };
        // Safety: the handles are wgpu's live instance, device and queue, made for this runtime.
        let (session, waiter, stream) = unsafe { self.instance.create_session::<xr::Vulkan>(self.system, &info) }
            .context("creating the session")?;
        let space = session
            .create_reference_space(xr::ReferenceSpaceType::LOCAL, xr::Posef::IDENTITY)
            .context("creating the LOCAL space")?;
        let view = session
            .create_reference_space(xr::ReferenceSpaceType::VIEW, xr::Posef::IDENTITY)
            .context("creating the VIEW space")?;
        let formats = session.enumerate_swapchain_formats().context("listing swapchain formats")?;
        let format = pick_format(&formats).with_context(|| format!("no usable swapchain format in {formats:?}"))?;
        log::info!("VR: session made; swapchain format {format:?}");
        // No controllers is no reason to stop: the keyboard, mouse and pads still play.
        let controllers = match input::Controllers::new(&self.instance, &session, self.psvr2) {
            Ok(c) => Some(c),
            Err(e) => {
                log::warn!("VR: no controllers: {e:#}");
                None
            }
        };
        Ok(Xr {
            instance: self.instance,
            system: self.system,
            density: None,
            rate: (std::time::Instant::now(), 0, 0, None),
            hz: 0.0,
            session,
            waiter,
            stream,
            space,
            view,
            screen_pose: None,
            origin: None,
            last_shown: None,
            layout: panel::Layout::default(),
            cylinder: self.cylinder,
            last_end: None,
            eye_size: None,
            world_percent: 100,
            running: false,
            format,
            screen: None,
            eyes: None,
            ui: None,
            opaque: None,
            layer: None,
            frame: None,
            events: xr::EventDataBuffer::new(),
            controllers,
            hands: Default::default(),
            laser: Default::default(),
            laser_colour: [255; 3],
            laser_art: None,
            beam: None,
            dot: None,
            grip: None,
            grips: [None; 2],
        })
    }
}

/// The runtime's swapchain formats we can draw into: 8-bit sRGB first (the runtime then reads the gamma-encoded
/// bytes as they are meant), plain 8-bit after.
fn pick_format(formats: &[u32]) -> Option<wgpu::TextureFormat> {
    let wanted = [
        (vk::Format::B8G8R8A8_SRGB, wgpu::TextureFormat::Bgra8UnormSrgb),
        (vk::Format::R8G8B8A8_SRGB, wgpu::TextureFormat::Rgba8UnormSrgb),
        (vk::Format::B8G8R8A8_UNORM, wgpu::TextureFormat::Bgra8Unorm),
        (vk::Format::R8G8B8A8_UNORM, wgpu::TextureFormat::Rgba8Unorm),
    ];
    wanted.into_iter().find(|(v, _)| formats.contains(&(v.as_raw() as u32))).map(|(_, w)| w)
}

fn vk_format(f: wgpu::TextureFormat) -> vk::Format {
    match f {
        wgpu::TextureFormat::Bgra8UnormSrgb => vk::Format::B8G8R8A8_SRGB,
        wgpu::TextureFormat::Rgba8UnormSrgb => vk::Format::R8G8B8A8_SRGB,
        wgpu::TextureFormat::Bgra8Unorm => vk::Format::B8G8R8A8_UNORM,
        _ => vk::Format::R8G8B8A8_UNORM,
    }
}

/// A swapchain and its images as wgpu views; `held` while an image is acquired and not yet released.
struct Chain {
    /// Before `chain`: the views go first, the runtime's images after.
    views: Vec<wgpu::TextureView>,
    chain: xr::Swapchain<xr::Vulkan>,
    size: [u32; 2],
    held: bool,
}

impl Chain {
    /// The next image, once the runtime is done reading it.
    fn acquire(&mut self) -> Result<usize> {
        let i = self.chain.acquire_image()? as usize;
        self.chain.wait_image(xr::Duration::INFINITE)?;
        self.held = true;
        Ok(i)
    }

    fn release(&mut self) -> Result<()> {
        if std::mem::take(&mut self.held) {
            self.chain.release_image()?;
        }
        Ok(())
    }

    fn sub_image(&self) -> xr::SwapchainSubImage<'_, xr::Vulkan> {
        let [w, h] = self.size;
        self.sub_rect([0, 0, w, h])
    }

    /// Part (x, y, w, h) of the image.
    fn sub_rect(&self, r: [u32; 4]) -> xr::SwapchainSubImage<'_, xr::Vulkan> {
        xr::SwapchainSubImage::new().swapchain(&self.chain).image_array_index(0).image_rect(xr::Rect2Di {
            offset: xr::Offset2Di { x: r[0] as i32, y: r[1] as i32 },
            extent: xr::Extent2Di { width: r[2] as i32, height: r[3] as i32 },
        })
    }
}

/// The floating screen: its swapchain and a sampled copy of the game's frame.
struct Screen {
    chain: Chain,
    /// The game's frame size, and its copy: the window's texture cannot be sampled.
    src_size: [u32; 2],
    copy: wgpu::Texture,
    bind: wgpu::BindGroup,
}

/// What a frame shows.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Shown {
    Nothing,
    Screen,
    /// Each eye's view, and the UI's pieces shown (bits by Piece).
    Eyes {
        pieces: u8,
    },
}

/// A frame begun with the runtime: its display time, the eyes it was drawn for, what it shows, and the UI's pieces
/// with their rects in the UI's atlas (pixels) and the atlas's size.
struct Frame {
    state: xr::FrameState,
    views: Vec<xr::View>,
    shown: Shown,
    pieces: Vec<Part>,
    atlas: [u32; 2],
}

/// A running VR session. Fields drop in order: what was made from the session (the swapchains, the spaces) before
/// the session, the session before the instance.
pub struct Xr {
    screen: Option<Screen>,
    eyes: Option<[Chain; 2]>,
    ui: Option<Chain>,
    opaque: Option<Blit>,
    layer: Option<Blit>,
    frame: Option<Frame>,
    space: xr::Space,
    /// The head (VIEW space), located in `space` to place the screen.
    view: xr::Space,
    stream: xr::FrameStream<xr::Vulkan>,
    waiter: xr::FrameWaiter,
    session: xr::Session<xr::Vulkan>,
    instance: xr::Instance,
    system: xr::SystemId,
    /// The headset's pixels per unit of view tangent (`density`) and each eye's recommended size, read once.
    density: Option<f32>,
    eye_size: Option<[u32; 2]>,
    /// The world's size in percent of `eye_size` (Settings' VR Resolution).
    world_percent: u32,
    /// Between the runtime's READY and STOPPING: frames are waited for and submitted only then.
    running: bool,
    /// The frames waited for since `rate.0`, the display periods skipped among them, the last display time.
    rate: (std::time::Instant, u32, u32, Option<xr::Time>),
    /// The headset's display rate (Hz).
    hz: f32,
    format: wgpu::TextureFormat,
    events: xr::EventDataBuffer,
    /// Where the screen (and the UI layer) is, in `space`: placed in front of the head on the first frame it can be,
    /// and again when the runtime re-centres (SteamVR's Reset View).
    screen_pose: Option<xr::Posef>,
    /// The head's room position and heading the game's camera is anchored to (render/stereo.rs), set with the screen.
    origin: Option<(glam::Vec3, f32)>,
    /// What the last frame showed (logged when it changes).
    last_shown: Option<Shown>,
    /// Where the UI's parts float, whether they are cylinder layers, and when the last frame ended.
    layout: panel::Layout,
    cylinder: bool,
    last_end: Option<std::time::Instant>,
    /// The controllers' actions, and both hands as last read.
    controllers: Option<input::Controllers>,
    hands: input::State,
    /// The controllers' laser at the UI, its colour, the images it is drawn from and its beam's and dot's layers.
    laser: laser::Laser,
    laser_colour: [u8; 3],
    laser_art: Option<LaserArt>,
    beam: Option<Chain>,
    dot: Option<Chain>,
    /// The part a held click pressed on (the drag follows the ray on it), and the parts each ray met this frame.
    grip: Option<panel::Grip>,
    grips: [Option<panel::Grip>; 2],
}

/// The laser's beam and dot images in one colour, and the blit that copies them into their layers.
struct LaserArt {
    colour: [u8; 3],
    blit: Blit,
    beam: wgpu::BindGroup,
    dot: wgpu::BindGroup,
}

impl Xr {
    /// The runtime's events: the session begun when it is READY, ended when it is STOPPING. Err when the session or
    /// the instance is lost (the runtime quit): the caller drops VR.
    fn poll(&mut self) -> Result<()> {
        while let Some(event) = self.instance.poll_event(&mut self.events)? {
            match event {
                xr::Event::SessionStateChanged(e) => {
                    log::info!("VR: session {:?}", e.state());
                    match e.state() {
                        xr::SessionState::READY => {
                            self.session.begin(xr::ViewConfigurationType::PRIMARY_STEREO)?;
                            self.running = true;
                        }
                        xr::SessionState::STOPPING => {
                            self.session.end()?;
                            self.running = false;
                        }
                        xr::SessionState::EXITING | xr::SessionState::LOSS_PENDING => {
                            bail!("the runtime ended the session")
                        }
                        _ => {}
                    }
                }
                xr::Event::InstanceLossPending(_) => bail!("the runtime is going away"),
                xr::Event::ReferenceSpaceChangePending(_) => {
                    (self.screen_pose, self.origin) = (None, None);
                    self.layout.reset();
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// Settings' VR Resolution: the world drawn at `percent` of the size the headset asks for.
    pub fn set_world_percent(&mut self, percent: u32) {
        self.world_percent = percent;
    }

    /// Settings' VR page: the UI's distance (cm), size and lower half's spread (percent).
    pub fn set_ui_shape(&mut self, distance: u32, size: u32, lower: u32) {
        self.layout.shape = panel::Shape::of(distance, size, lower);
    }

    /// The laser: where each hand's aim meets what this frame shows (the UI's parts, or the floating screen).
    fn point(&mut self, frame: &Frame, screen: xr::Posef, head: Option<(glam::Vec3, f32)>, dt: f32) {
        let rays = self.laser.rays(&self.hands, head, dt);
        let holding = self.laser.holding();
        let (hits, ends) = match (frame.shown, self.screen.as_ref()) {
            (Shown::Eyes { .. }, _) => {
                let parts: Vec<&Part> = frame.pieces.iter().filter(|p| p.tip.is_none()).collect();
                let rects: Vec<_> = parts.iter().map(|p| on_window(p, frame.atlas)).collect();
                let input: Vec<_> = parts.iter().map(|p| p.input).collect();
                let window = [frame.atlas[0] / 2, frame.atlas[1] / 2].map(|v| v as f32);
                let hits = rays.map(|r| {
                    let (from, dir) = r?;
                    self.layout.hit(&rects, &input, window, from, dir, !self.cylinder)
                });
                self.grips = hits.map(|h| h.map(|h| h.on));
                // A drag stays on the part it pressed on, past its edges, wherever the window goes.
                let mut px = hits.map(|h| h.map(|h| (h.px, h.t)));
                if let (Some(i), Some(g)) = (holding, self.grip) {
                    px[i] = rays[i].and_then(|(from, dir)| g.pixel(from, dir, false));
                }
                (px, rays.map(|r| r.and_then(|(from, dir)| self.layout.surface(from, dir))))
            }
            (Shown::Screen, Some(s)) => {
                self.grips = [None; 2];
                let at = |bounded| {
                    rays.map(|r| r.and_then(|(from, dir)| screen_hit(screen, s.src_size, from, dir, bounded)))
                };
                (at(true), at(false).map(|h| h.map(|h| h.1)))
            }
            _ => {
                self.laser.idle();
                return;
            }
        };
        let on = |l: &laser::Laser| l.beam().and_then(|b| b.at.map(|at| (b, at)));
        let was = on(&self.laser).is_some();
        self.laser.step(&self.hands, rays, hits, ends);
        self.grip = match (holding, self.laser.holding()) {
            (None, Some(i)) => self.grips[i],
            (_, None) => None,
            _ => self.grip,
        };
        match (on(&self.laser), was) {
            (Some((b, at)), false) => {
                let (yaw, pitch) = ((-b.dir.x).atan2(-b.dir.z).to_degrees(), b.dir.y.asin().to_degrees());
                log::info!("VR: the laser (yaw {yaw:.0}, pitch {pitch:.0}) is on the UI at {at:?}");
            }
            (None, true) => log::info!("VR: the laser left the UI"),
            _ => {}
        }
    }

    /// The beam's and the dot's images into their layers, while a hand can point.
    fn laser_frame(&mut self, gpu: &crate::render::Gpu, enc: &mut wgpu::CommandEncoder) {
        if !self.hands.iter().any(|h| h.active && h.aim.is_some()) {
            return;
        }
        if self.laser_art.as_ref().is_none_or(|a| a.colour != self.laser_colour) {
            let blit = Blit::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm, self.format, Mode::Layer);
            let image = |size: [u32; 2], px: Vec<u8>| {
                let tex = gpu.device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("vr laser"),
                    size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                    view_formats: &[],
                });
                gpu.queue.write_texture(
                    tex.as_image_copy(),
                    &px,
                    wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(size[0] * 4), rows_per_image: None },
                    tex.size(),
                );
                blit.bind(&gpu.device, &tex)
            };
            let c = self.laser_colour;
            let beam = image(laser::BEAM_PX, laser::beam_pixels(c));
            let dot = image([laser::DOT_PX; 2], laser::dot_pixels(c));
            self.laser_art = Some(LaserArt { colour: c, blit, beam, dot });
        }
        for (chain, size, label) in
            [(&mut self.beam, laser::BEAM_PX, "vr beam"), (&mut self.dot, [laser::DOT_PX; 2], "vr laser dot")]
        {
            if chain.is_none() {
                match make_chain(&self.session, gpu, self.format, size, label) {
                    Ok(c) => *chain = Some(c),
                    Err(e) => return log::warn!("VR: no laser: {e:#}"),
                }
            }
        }
        let art = self.laser_art.as_ref().unwrap();
        for (chain, bind) in [(self.beam.as_mut(), &art.beam), (self.dot.as_mut(), &art.dot)] {
            let Some(chain) = chain.filter(|c| !c.held) else { continue };
            match chain.acquire() {
                Ok(i) => art.blit.draw(enc, &chain.views[i], bind, Some(wgpu::Color::TRANSPARENT), None),
                Err(e) => log::warn!("VR: no laser this frame: {e:#}"),
            }
        }
    }

    /// The laser's colour (the theme's accent).
    pub fn set_laser_colour(&mut self, colour: [u8; 3]) {
        self.laser_colour = colour;
    }

    /// The controllers as read at this frame's start (left, right).
    pub fn hands(&self) -> &input::State {
        &self.hands
    }

    /// What the laser did to the pointer since last asked (window pixels).
    pub fn laser_acts(&mut self) -> Vec<laser::Act> {
        self.laser.take_acts()
    }

    /// Each hand's trigger as the laser's (kept from the pad).
    pub fn laser_triggers(&self) -> [bool; 2] {
        self.laser.taken()
    }

    /// Whether the runtime paces the frames (its frame wait runs every frame): no other limit is wanted then.
    pub fn running(&self) -> bool {
        self.running
    }

    /// A frame waited for, to be displayed at `time`: the periods skipped since the last one (a missed display).
    fn count_frame(&mut self, time: xr::Time, period: xr::Duration) {
        let p = period.as_nanos().max(1);
        if let Some(last) = self.rate.3 {
            let gap = time.as_nanos() - last.as_nanos();
            self.rate.2 += ((gap + p / 2) / p - 1).clamp(0, 1000) as u32;
        }
        self.rate.1 += 1;
        self.rate.3 = Some(time);
        self.hz = 1e9 / p as f32;
    }

    /// Every 5 s: the frames per second shown, the headset's rate and the displays missed in that time.
    pub fn rate(&mut self) -> Option<(f32, f32, u32)> {
        let el = self.rate.0.elapsed().as_secs_f32();
        if el < 5.0 || self.rate.1 == 0 {
            return None;
        }
        let out = (self.rate.1 as f32 / el, self.hz, self.rate.2);
        self.rate = (std::time::Instant::now(), 0, 0, self.rate.3);
        Some(out)
    }

    /// Before the frame is drawn: waits for the runtime's frame, begins it and locates the eyes for its display time.
    /// None when nothing is to be drawn for the headset (not running, hidden, the head not tracked). Err drops VR.
    pub fn begin_frame(&mut self) -> Result<Option<stereo::Views>> {
        self.poll()?;
        if !self.running {
            return Ok(None);
        }
        let state = self.waiter.wait()?;
        self.stream.begin()?;
        let time = state.predicted_display_time;
        self.count_frame(time, state.predicted_display_period);
        self.frame = Some(Frame { state, views: Vec::new(), shown: Shown::Nothing, pieces: Vec::new(), atlas: [1, 1] });
        if self.screen_pose.is_none() {
            self.screen_pose = self.place_screen(time);
        }
        if self.density.is_none() {
            self.density = self.density(time);
        }
        if let Some(c) = self.controllers.as_mut() {
            self.hands = c.sync(&self.session, &self.space, time);
        }
        if !state.should_render {
            return Ok(None);
        }
        let (flags, views) = self.session.locate_views(xr::ViewConfigurationType::PRIMARY_STEREO, time, &self.space)?;
        let tracked = xr::ViewStateFlags::POSITION_VALID | xr::ViewStateFlags::ORIENTATION_VALID;
        let (Some(size), true, 2) = (self.eye_size, flags.contains(tracked), views.len()) else { return Ok(None) };
        let (out, size) = (size, world_size(size, self.world_percent));
        let eye = |v: &xr::View| {
            let (p, q, f) = (v.pose.position, v.pose.orientation, v.fov);
            stereo::Eye {
                pos: glam::Vec3::new(p.x, p.y, p.z),
                rot: glam::Quat::from_xyzw(q.x, q.y, q.z, q.w),
                tan: [f.angle_left.tan(), f.angle_right.tan(), f.angle_down.tan(), f.angle_up.tan()],
            }
        };
        let eyes = [eye(&views[0]), eye(&views[1])];
        let origin = *self.origin.get_or_insert_with(|| {
            let o = ((eyes[0].pos + eyes[1].pos) / 2.0, stereo::yaw(eyes[0].rot));
            let ipd = eyes[0].pos.distance(eyes[1].pos) * 1000.0;
            log::info!("VR: head origin {:?}, heading {:.1} degrees, eyes {ipd:.0} mm apart", o.0, o.1.to_degrees());
            o
        });
        if let Some(f) = self.frame.as_mut() {
            f.views = views;
        }
        Ok(Some(stereo::Views { eyes, origin, size, out }))
    }

    /// The screen's pose: SCREEN_DISTANCE ahead of the head at `time`, at eye height, upright and turned to face it
    /// (the head's yaw only, so a tilted head still gets a level screen). None while the head is not tracked.
    fn place_screen(&self, time: xr::Time) -> Option<xr::Posef> {
        let loc = self.view.locate(&self.space, time).ok()?;
        let tracked = xr::SpaceLocationFlags::POSITION_VALID | xr::SpaceLocationFlags::ORIENTATION_VALID;
        if !loc.location_flags.contains(tracked) {
            return None;
        }
        let (p, q) = (loc.pose.position, loc.pose.orientation);
        let pose = screen_pose(glam::Vec3::new(p.x, p.y, p.z), glam::Quat::from_xyzw(q.x, q.y, q.z, q.w));
        log::info!("VR: screen placed at {:?}", pose.position);
        Some(pose)
    }

    /// The headset's pixels per unit of view tangent: each eye's recommended width over its field of view, the denser
    /// eye; the recommended eye size with it. None while the runtime cannot say yet.
    fn density(&mut self, time: xr::Time) -> Option<f32> {
        let stereo = xr::ViewConfigurationType::PRIMARY_STEREO;
        let sizes = self.instance.enumerate_view_configuration_views(self.system, stereo).ok()?;
        let (_, views) = self.session.locate_views(stereo, time, &self.view).ok()?;
        let d = sizes
            .iter()
            .zip(&views)
            .map(|(s, v)| s.recommended_image_rect_width as f32 / (v.fov.angle_right.tan() - v.fov.angle_left.tan()))
            .filter(|d| d.is_finite() && *d > 0.0)
            .fold(None, |m: Option<f32>, d| Some(m.map_or(d, |m| m.max(d))))?;
        let s = sizes.first()?;
        self.eye_size = Some([s.recommended_image_rect_width, s.recommended_image_rect_height]);
        log::info!("VR: headset {d:.0} px per tangent unit ({sizes:?})");
        Some(d)
    }

    /// The pipeline that draws an opaque frame of `src` into the swapchain format.
    fn opaque(&mut self, gpu: &crate::render::Gpu, src: wgpu::TextureFormat) -> &Blit {
        if self.opaque.as_ref().is_none_or(|b| b.src_format != src) {
            self.opaque = Some(Blit::new(&gpu.device, src, self.format, Mode::Opaque));
        }
        self.opaque.as_ref().unwrap()
    }

    /// The game's frame (`src`, the window's texture) on the floating screen, shrunk to the headset's pixels.
    pub fn draw_screen(&mut self, gpu: &crate::render::Gpu, enc: &mut wgpu::CommandEncoder, src: &wgpu::Texture) {
        let Some(f) = self.frame.as_ref() else { return };
        if !f.state.should_render || !src.usage().contains(wgpu::TextureUsages::COPY_SRC) {
            return;
        }
        match self.screen_frame(gpu, enc, src) {
            Ok(()) => {
                self.shown(Shown::Screen);
                self.laser_frame(gpu, enc);
            }
            // The frame still ends (end_frame), with nothing shown.
            Err(e) => log::warn!("VR: no image this frame: {e:#}"),
        }
    }

    fn shown(&mut self, s: Shown) {
        if let Some(f) = self.frame.as_mut() {
            f.shown = s;
        }
    }

    fn screen_frame(
        &mut self,
        gpu: &crate::render::Gpu,
        enc: &mut wgpu::CommandEncoder,
        src: &wgpu::Texture,
    ) -> Result<()> {
        let src_size = [src.width(), src.height()];
        let size = screen_size(src_size, self.density, SCREEN_WIDTH / SCREEN_DISTANCE);
        let fresh = self.opaque.as_ref().is_none_or(|b| b.src_format != src.format());
        self.opaque(gpu, src.format());
        if fresh || self.screen.as_ref().is_none_or(|s| s.chain.size != size || s.src_size != src_size) {
            self.screen = None;
            let chain = make_chain(&self.session, gpu, self.format, size, "vr screen")?;
            let copy = gpu.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("vr screen copy"),
                size: wgpu::Extent3d { width: src_size[0], height: src_size[1], depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: src.format(),
                usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[src.format().add_srgb_suffix()],
            });
            let bind = self.opaque.as_ref().unwrap().bind(&gpu.device, &copy);
            log::info!("VR: screen {}x{} from {}x{}", size[0], size[1], src_size[0], src_size[1]);
            self.screen = Some(Screen { chain, src_size, copy, bind });
        }
        let (screen, blit) = (self.screen.as_mut().unwrap(), self.opaque.as_ref().unwrap());
        let i = screen.chain.acquire()?;
        enc.copy_texture_to_texture(
            src.as_image_copy(),
            screen.copy.as_image_copy(),
            wgpu::Extent3d { width: src_size[0], height: src_size[1], depth_or_array_layers: 1 },
        );
        // A render pass, not a copy, so the image is left as a colour attachment, as OpenXR wants it back.
        blit.draw(enc, &screen.chain.views[i], &screen.bind, Some(wgpu::Color::BLACK), None);
        Ok(())
    }

    /// Each eye's finished frame into its swapchain, and the UI's atlas (premultiplied; render/vrui.rs) with its
    /// pieces' rects onto the UI's layers.
    pub fn draw_eyes(
        &mut self,
        gpu: &crate::render::Gpu,
        enc: &mut wgpu::CommandEncoder,
        frames: [&wgpu::Texture; 2],
        ui: Option<(&wgpu::Texture, &[Part])>,
    ) {
        if self.frame.as_ref().is_none_or(|f| f.views.len() != 2) {
            return;
        }
        let atlas = ui.filter(|(_, p)| !p.is_empty()).map(|(t, _)| t);
        match self.eye_frames(gpu, enc, frames, atlas) {
            Ok(drawn) => {
                let pieces = if drawn { ui.map_or(Vec::new(), |(_, p)| p.to_vec()) } else { Vec::new() };
                let bits = pieces.iter().fold(0u8, |b, p| b | 1 << p.piece.index());
                if let (Some(f), Some((t, _))) = (self.frame.as_mut(), ui) {
                    (f.pieces, f.atlas) = (pieces, [t.width(), t.height()]);
                }
                self.shown(Shown::Eyes { pieces: bits });
                self.laser_frame(gpu, enc);
            }
            Err(e) => log::warn!("VR: no image this frame: {e:#}"),
        }
    }

    fn eye_frames(
        &mut self,
        gpu: &crate::render::Gpu,
        enc: &mut wgpu::CommandEncoder,
        frames: [&wgpu::Texture; 2],
        ui: Option<&wgpu::Texture>,
    ) -> Result<bool> {
        let size = [frames[0].width(), frames[0].height()];
        self.opaque(gpu, frames[0].format());
        if self.eyes.as_ref().is_none_or(|e| e[0].size != size) {
            self.eyes = None;
            let a = make_chain(&self.session, gpu, self.format, size, "vr eye")?;
            let b = make_chain(&self.session, gpu, self.format, size, "vr eye")?;
            log::info!("VR: eyes {}x{}", size[0], size[1]);
            self.eyes = Some([a, b]);
        }
        let (eyes, blit) = (self.eyes.as_mut().unwrap(), self.opaque.as_ref().unwrap());
        for (chain, frame) in eyes.iter_mut().zip(frames) {
            let i = chain.acquire()?;
            let bind = blit.bind(&gpu.device, frame);
            blit.draw(enc, &chain.views[i], &bind, Some(wgpu::Color::BLACK), None);
        }
        let Some(ui) = ui else { return Ok(false) };
        if self.layer.as_ref().is_none_or(|b| b.src_format != ui.format()) {
            self.layer = Some(Blit::new(&gpu.device, ui.format(), self.format, Mode::Layer));
        }
        // The atlas is two windows wide.
        let size = screen_size([ui.width(), ui.height()], self.density, 2.0 * self.layout.shape.span);
        if self.ui.as_ref().is_none_or(|c| c.size != size) {
            self.ui = None;
            self.ui = Some(make_chain(&self.session, gpu, self.format, size, "vr ui")?);
            log::info!("VR: UI atlas {}x{} from {}x{}", size[0], size[1], ui.width(), ui.height());
        }
        let (chain, blit) = (self.ui.as_mut().unwrap(), self.layer.as_ref().unwrap());
        let i = chain.acquire()?;
        let bind = blit.bind(&gpu.device, ui);
        blit.draw(enc, &chain.views[i], &bind, Some(wgpu::Color::TRANSPARENT), None);
        Ok(true)
    }

    /// After the frame's submit: the images go back and the frame ends with what it shows. Err drops VR.
    pub fn end_frame(&mut self) -> Result<()> {
        let Some(frame) = self.frame.take() else { return Ok(()) };
        if self.last_shown != Some(frame.shown) {
            log::info!("VR: showing {:?}", frame.shown);
            self.last_shown = Some(frame.shown);
        }
        let laser_drawn = [&self.beam, &self.dot].map(|c| c.as_ref().is_some_and(|c| c.held));
        let chains = self.screen.as_mut().map(|s| &mut s.chain).into_iter();
        let eyes = self.eyes.iter_mut().flatten();
        let laser = self.beam.as_mut().into_iter().chain(self.dot.as_mut());
        for c in chains.chain(eyes).chain(self.ui.as_mut()).chain(laser) {
            c.release()?;
        }
        let time = frame.state.predicted_display_time;
        let pose = self.screen_pose.unwrap_or(xr::Posef {
            orientation: xr::Quaternionf::IDENTITY,
            position: xr::Vector3f { x: 0.0, y: 0.0, z: -SCREEN_DISTANCE },
        });
        let now = std::time::Instant::now();
        let dt = self.last_end.map_or(0.0, |t| now.duration_since(t).as_secs_f32());
        self.last_end = Some(now);
        // The UI's pieces, from the head as the eyes were drawn (between them, facing their way).
        let head = match frame.views.as_slice() {
            [a, b] => Some((v3(a.pose.position) + v3(b.pose.position)) / 2.0),
            _ => None,
        };
        let head = head.zip(frame.views.first()).map(|(head, a)| {
            let q = a.pose.orientation;
            (head, stereo::yaw(glam::Quat::from_xyzw(q.x, q.y, q.z, q.w)))
        });
        if let Some((at, yaw)) = head {
            self.layout.step(at, yaw, frame.pieces.iter().any(|p| p.input), dt);
        }
        self.point(&frame, pose, head, dt);
        let (beam, dot) = match (self.laser.beam(), head) {
            (Some(b), Some((head, _))) => (
                self.beam.as_ref().filter(|_| laser_drawn[0]).and_then(|c| beam_layer(&self.space, c, b, head)),
                self.dot.as_ref().filter(|_| laser_drawn[1]).and_then(|c| dot_layer(&self.space, c, b, head)),
            ),
            _ => (None, None),
        };
        let blend = xr::EnvironmentBlendMode::OPAQUE;
        match (frame.shown, self.screen.as_ref(), self.eyes.as_ref(), self.ui.as_ref()) {
            (Shown::Screen, Some(s), _, _) => {
                let screen = quad(&self.space, &s.chain, pose, SCREEN_WIDTH);
                let mut layers: Vec<&xr::CompositionLayerBase<'_, xr::Vulkan>> = vec![&*screen];
                layers.extend(beam.as_ref().map(|b| &**b));
                layers.extend(dot.as_ref().map(|b| &**b));
                self.stream.end(time, blend, &layers)?
            }
            (Shown::Eyes { pieces }, _, Some(eyes), u) => {
                let views: Vec<_> = frame
                    .views
                    .iter()
                    .zip(eyes)
                    .map(|(v, c)| {
                        xr::CompositionLayerProjectionView::new().pose(v.pose).fov(v.fov).sub_image(c.sub_image())
                    })
                    .collect();
                let proj = xr::CompositionLayerProjection::new().space(&self.space).views(&views);
                let ui = u.filter(|_| pieces != 0);
                let places = ui.map_or(Vec::new(), |u| ui_places(&self.layout, &frame.pieces, frame.atlas, u.size));
                let (mut quads, mut cylinders) = (Vec::new(), Vec::new());
                for (u, (r, p)) in ui.into_iter().flat_map(|u| places.iter().map(move |rp| (u, rp))) {
                    let sub = u.sub_rect(*r);
                    let pose = |at: glam::Vec3| xr::Posef {
                        orientation: {
                            let q = p.rot();
                            xr::Quaternionf { x: q.x, y: q.y, z: q.z, w: q.w }
                        },
                        position: xr::Vector3f { x: at.x, y: at.y, z: at.z },
                    };
                    let flags = xr::CompositionLayerFlags::BLEND_TEXTURE_SOURCE_ALPHA;
                    if self.cylinder {
                        cylinders.push(
                            xr::CompositionLayerCylinderKHR::new()
                                .space(&self.space)
                                .eye_visibility(xr::EyeVisibility::BOTH)
                                .layer_flags(flags)
                                .sub_image(sub)
                                .pose(pose(p.axis))
                                .radius(p.radius)
                                .central_angle(p.angle)
                                .aspect_ratio(p.radius * p.angle / p.height.max(1e-6)),
                        );
                    } else {
                        quads.push(
                            xr::CompositionLayerQuad::new()
                                .space(&self.space)
                                .eye_visibility(xr::EyeVisibility::BOTH)
                                .layer_flags(flags)
                                .sub_image(sub)
                                .pose(pose(p.centre()))
                                .size(xr::Extent2Df { width: p.flat_width(), height: p.height }),
                        );
                    }
                }
                let mut layers: Vec<&xr::CompositionLayerBase<'_, xr::Vulkan>> = vec![&*proj];
                layers.extend(quads.iter().map(|q| &**q));
                layers.extend(cylinders.iter().map(|q| &**q));
                layers.extend(beam.as_ref().map(|b| &**b));
                layers.extend(dot.as_ref().map(|b| &**b));
                self.stream.end(time, blend, &layers)?
            }
            _ => self.stream.end(time, blend, &[])?,
        }
        Ok(())
    }
}

/// The UI's parts' rects in the UI chain's image (`chain` pixels: the atlas, `atlas` pixels, 2 x 2 window-sized
/// cells, drawn at that size) and their places round the head (panel::Layout), the ones with the keys last.
fn ui_places(
    layout: &panel::Layout,
    parts: &[Part],
    atlas: [u32; 2],
    chain: [u32; 2],
) -> Vec<([u32; 4], panel::Place)> {
    let window = [atlas[0] / 2, atlas[1] / 2].map(|v| v as f32);
    let (pointer, parts): (Vec<&Part>, Vec<&Part>) = parts.iter().partition(|p| p.tip.is_some());
    let rects: Vec<[f32; 4]> = parts.iter().map(|p| on_window(p, atlas)).collect();
    let input: Vec<bool> = parts.iter().map(|p| p.input).collect();
    let places = layout.place(&rects, &input, window);
    let mut out: Vec<_> =
        parts.iter().map(|p| chain_rect(p.rect, atlas, chain)).zip(places).zip(input.clone()).collect();
    out.sort_by_key(|(_, input)| *input);
    let mut out: Vec<_> = out.into_iter().map(|(p, _)| p).collect();
    // The pointer last, over everything.
    for p in pointer {
        let place = layout.place_pointer(&rects, &input, window, on_window(p, atlas), p.tip.unwrap_or_default());
        out.push((chain_rect(p.rect, atlas, chain), place));
    }
    out
}

/// The eyes' size for the world at `percent` (10..100) of the headset's `size`.
fn world_size(size: [u32; 2], percent: u32) -> [u32; 2] {
    let k = percent.clamp(10, 100) as f32 / 100.0;
    size.map(|v| ((v as f32 * k).round() as u32).max(1))
}

/// A rect of the atlas (`atlas` pixels) in the UI chain's image (`size`, the atlas drawn smaller or as big), kept
/// inside it (rounding up must not reach past its edge: the runtime refuses such a rect).
fn v3(p: xr::Vector3f) -> glam::Vec3 {
    glam::Vec3::new(p.x, p.y, p.z)
}

/// Where a ray meets the floating screen at `pose`: the game's pixel (`src` big) and the distance.
fn screen_hit(
    pose: xr::Posef,
    src: [u32; 2],
    from: glam::Vec3,
    dir: glam::Vec3,
    bounded: bool,
) -> Option<([f32; 2], f32)> {
    use glam::Vec3;
    let o = pose.orientation;
    let (rot, c) = (glam::Quat::from_xyzw(o.x, o.y, o.z, o.w), v3(pose.position));
    let n = rot * Vec3::Z;
    let dn = dir.dot(n);
    if dn > -1e-6 {
        return None;
    }
    let t = (c - from).dot(n) / dn;
    let h = from + dir * t - c;
    let height = SCREEN_WIDTH * src[1] as f32 / src[0].max(1) as f32;
    let (u, v) = (h.dot(rot * Vec3::X) / SCREEN_WIDTH + 0.5, 0.5 - h.dot(rot * Vec3::Y) / height);
    (t > 0.0 && (!bounded || (0.0..1.0).contains(&u) && (0.0..1.0).contains(&v)))
        .then_some(([u * src[0] as f32, v * src[1] as f32], t))
}

/// The laser's beam: a thin strip along it, turned about its length to face the head.
fn beam_layer<'a>(
    space: &'a xr::Space,
    c: &'a Chain,
    b: laser::Beam,
    head: glam::Vec3,
) -> Option<xr::CompositionLayerQuad<'a, xr::Vulkan>> {
    let mid = b.from + b.dir * (b.length / 2.0);
    let y = b.dir.try_normalize()?;
    let to_head = head - mid;
    let z = (to_head - y * to_head.dot(y)).try_normalize()?;
    let q = glam::Quat::from_mat3(&glam::Mat3::from_cols(y.cross(z), y, z));
    Some(
        xr::CompositionLayerQuad::new()
            .space(space)
            .eye_visibility(xr::EyeVisibility::BOTH)
            .layer_flags(xr::CompositionLayerFlags::BLEND_TEXTURE_SOURCE_ALPHA)
            .sub_image(c.sub_image())
            .pose(xr::Posef {
                orientation: xr::Quaternionf { x: q.x, y: q.y, z: q.z, w: q.w },
                position: xr::Vector3f { x: mid.x, y: mid.y, z: mid.z },
            })
            .size(xr::Extent2Df { width: BEAM_WIDTH, height: b.length }),
    )
}

/// The laser's dot where the beam ends, facing the head, as big as it is far.
fn dot_layer<'a>(
    space: &'a xr::Space,
    c: &'a Chain,
    b: laser::Beam,
    head: glam::Vec3,
) -> Option<xr::CompositionLayerQuad<'a, xr::Vulkan>> {
    let at = b.from + b.dir * b.length;
    let z = (head - at).try_normalize()?;
    let x = glam::Vec3::Y.cross(z).try_normalize()?;
    let q = glam::Quat::from_mat3(&glam::Mat3::from_cols(x, z.cross(x), z));
    let size = DOT_SIZE * head.distance(at);
    Some(
        xr::CompositionLayerQuad::new()
            .space(space)
            .eye_visibility(xr::EyeVisibility::BOTH)
            .layer_flags(xr::CompositionLayerFlags::BLEND_TEXTURE_SOURCE_ALPHA)
            .sub_image(c.sub_image())
            .pose(xr::Posef {
                orientation: xr::Quaternionf { x: q.x, y: q.y, z: q.z, w: q.w },
                position: xr::Vector3f { x: at.x, y: at.y, z: at.z },
            })
            .size(xr::Extent2Df { width: size, height: size }),
    )
}

/// A part's rect on the window, out of its piece's cell of the atlas.
fn on_window(p: &Part, atlas: [u32; 2]) -> [f32; 4] {
    let o = crate::render::vrui::cell(p.piece.index(), [atlas[0] / 2, atlas[1] / 2]);
    let r = p.rect;
    [(r[0] - o[0]) as f32, (r[1] - o[1]) as f32, r[2] as f32, r[3] as f32]
}

fn chain_rect(r: [u32; 4], atlas: [u32; 2], size: [u32; 2]) -> [u32; 4] {
    let k = [size[0] as f32 / atlas[0].max(1) as f32, size[1] as f32 / atlas[1].max(1) as f32];
    let x = ((r[0] as f32 * k[0]).floor() as u32).min(size[0].saturating_sub(1));
    let y = ((r[1] as f32 * k[1]).floor() as u32).min(size[1].saturating_sub(1));
    let w = ((r[2] as f32 * k[0]).ceil() as u32).clamp(1, size[0] - x);
    let h = ((r[3] as f32 * k[1]).ceil() as u32).clamp(1, size[1] - y);
    [x, y, w, h]
}

/// A floating layer of `c`'s image at `pose`, `width` metres wide.
fn quad<'a>(
    space: &'a xr::Space,
    c: &'a Chain,
    pose: xr::Posef,
    width: f32,
) -> xr::CompositionLayerQuad<'a, xr::Vulkan> {
    let [w, h] = c.size;
    xr::CompositionLayerQuad::new()
        .space(space)
        .eye_visibility(xr::EyeVisibility::BOTH)
        .sub_image(c.sub_image())
        .pose(pose)
        .size(xr::Extent2Df { width, height: width * h as f32 / w as f32 })
}

/// SCREEN_DISTANCE ahead of a head at `head` facing `facing`, level, facing back at it. A quad faces +Z in its own
/// frame, so the head's yaw alone turns it towards the head.
fn screen_pose(head: glam::Vec3, facing: glam::Quat) -> xr::Posef {
    let ahead = facing * glam::Vec3::NEG_Z;
    // Looking straight up or down: no yaw to take, so straight ahead along -Z.
    let flat = glam::Vec3::new(ahead.x, 0.0, ahead.z).try_normalize().unwrap_or(glam::Vec3::NEG_Z);
    let yaw = glam::Quat::from_rotation_y((-flat.x).atan2(-flat.z));
    let at = head + flat * SCREEN_DISTANCE;
    xr::Posef {
        orientation: xr::Quaternionf { x: yaw.x, y: yaw.y, z: yaw.z, w: yaw.w },
        position: xr::Vector3f { x: at.x, y: at.y, z: at.z },
    }
}

/// A layer's image size: as many pixels across as the headset shows over the layer's width (`span`: its width over
/// its distance), never more than the source has, keeping its shape. The source's size while the density is unknown.
fn screen_size(src: [u32; 2], density: Option<f32>, span: f32) -> [u32; 2] {
    let Some(d) = density else { return src };
    let w = ((d * span).ceil() as u32).clamp(256.min(src[0]), src[0]);
    let h = ((w as u64 * src[1] as u64).div_ceil(src[0] as u64) as u32).clamp(1, src[1]);
    [w, h]
}

/// A swapchain of `size` in `format`, its images wrapped as wgpu textures.
fn make_chain(
    session: &xr::Session<xr::Vulkan>,
    gpu: &crate::render::Gpu,
    format: wgpu::TextureFormat,
    size: [u32; 2],
    label: &'static str,
) -> Result<Chain> {
    let chain = session
        .create_swapchain(&xr::SwapchainCreateInfo {
            create_flags: xr::SwapchainCreateFlags::EMPTY,
            usage_flags: xr::SwapchainUsageFlags::COLOR_ATTACHMENT,
            format: vk_format(format).as_raw() as u32,
            sample_count: 1,
            width: size[0],
            height: size[1],
            face_count: 1,
            array_size: 1,
            mip_count: 1,
        })
        .with_context(|| format!("creating the {label} swapchain"))?;
    let extent = wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 };
    let mut views = Vec::new();
    for raw in chain.enumerate_images()? {
        let hal_desc = wgpu::hal::TextureDescriptor {
            label: Some(label),
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUses::COLOR_TARGET,
            memory_flags: wgpu::hal::MemoryFlags::empty(),
            view_formats: Vec::new(),
        };
        // Safety: the runtime's image, alive as long as the swapchain; the no-op drop callback leaves it to the runtime.
        let tex = unsafe {
            let dev = gpu.device.as_hal::<wgpu::hal::api::Vulkan>().context("not a Vulkan device")?;
            let hal = dev.texture_from_raw(
                vk::Image::from_raw(raw),
                &hal_desc,
                Some(Box::new(|| {})),
                wgpu::hal::vulkan::TextureMemory::External,
            );
            drop(dev);
            gpu.device.create_texture_from_hal::<wgpu::hal::api::Vulkan>(
                hal,
                &wgpu::TextureDescriptor {
                    label: Some(label),
                    size: extent,
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                    view_formats: &[],
                },
                wgpu::TextureUses::UNINITIALIZED,
            )
        };
        views.push(tex.create_view(&Default::default()));
    }
    Ok(Chain { views, chain, size, held: false })
}

/// `vr-check`: a session on the system's runtime with no window and no game, showing a test pattern (a checkerboard,
/// red / green / blue / white corners) for `seconds`.
pub fn check(seconds: u32) -> Result<()> {
    let start = Start::new()?;
    let instance = start.wgpu_instance()?;
    let device = start.device(&instance)?;
    let gpu = crate::render::Gpu::for_xr(instance, None, &device)?;
    log::info!("VR: GPU {}", gpu.adapter.get_info().name);
    let mut xr = start.session(&gpu)?;
    let (w, h) = (1280u32, 720u32);
    let corner = |x: u32, y: u32| match (x < w / 2, y < h / 2) {
        (true, true) => [255, 60, 60],
        (false, true) => [60, 255, 60],
        (true, false) => [60, 60, 255],
        (false, false) => [255, 255, 255],
    };
    let mut px = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let c = corner(x, y);
            let dark = ((x / 80) + (y / 80)) % 2 == 0;
            let k = |v: u8| if dark { v / 3 } else { v };
            px.extend_from_slice(&[k(c[0]), k(c[1]), k(c[2]), 255]);
        }
    }
    let tex = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("vr check"),
        size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    gpu.queue.write_texture(
        tex.as_image_copy(),
        &px,
        wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * 4), rows_per_image: Some(h) },
        tex.size(),
    );
    let end = std::time::Instant::now() + std::time::Duration::from_secs(seconds as u64);
    let mut frames = 0u32;
    while std::time::Instant::now() < end {
        let mut enc = gpu.device.create_command_encoder(&Default::default());
        xr.begin_frame()?;
        let began = xr.frame.is_some();
        xr.draw_screen(&gpu, &mut enc, &tex);
        gpu.queue.submit([enc.finish()]);
        xr.end_frame()?;
        if began {
            frames += 1;
        } else {
            // Not running yet (the runtime starting, the headset asleep): no frame to wait on.
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }
    log::info!("VR: {frames} frames shown in {seconds} s");
    if frames == 0 {
        bail!("the session never started: is the headset on and the runtime running?");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runtime_extension_list_splits_on_spaces() {
        let exts = ext_list(" VK_KHR_surface  VK_KHR_external_memory_capabilities ");
        assert_eq!(exts, [c"VK_KHR_surface", c"VK_KHR_external_memory_capabilities"]);
    }

    #[test]
    fn the_world_size_follows_vr_resolution() {
        assert_eq!(world_size([4000, 4080], 100), [4000, 4080]);
        assert_eq!(world_size([4000, 4080], 50), [2000, 2040]);
        // Out of range: kept within 10..100 %.
        assert_eq!(world_size([4000, 4080], 300), [4000, 4080]);
        assert_eq!(world_size([4000, 4080], 0), [400, 408]);
    }

    #[test]
    fn ui_rects_stay_inside_the_image() {
        // The bottom right cell, scaled by 0.6 (2304 / 3840 rounds up past 1152): still inside.
        let r = chain_rect([1920, 1080, 1920, 1080], [3840, 2160], [2304, 1296]);
        assert!(r[0] + r[2] <= 2304 && r[1] + r[3] <= 1296 && r[2] > 0 && r[3] > 0, "{r:?}");
        assert_eq!(chain_rect([10, 10, 0, 0], [100, 100], [100, 100]), [10, 10, 1, 1]);
    }

    #[test]
    fn screen_goes_ahead_of_the_head_at_eye_height() {
        let head = glam::Vec3::new(0.3, 1.2, -0.5);
        // Facing -Z, tilted down 30 degrees: straight ahead, level, at eye height.
        let p = screen_pose(head, glam::Quat::from_rotation_x(-0.5));
        let at = glam::Vec3::new(p.position.x, p.position.y, p.position.z);
        assert!((at - (head + glam::Vec3::new(0.0, 0.0, -SCREEN_DISTANCE))).length() < 1e-5, "{at}");
        // Turned 90 degrees left (facing -X): the screen is to the left, its front (+Z) towards the head.
        let p = screen_pose(head, glam::Quat::from_rotation_y(std::f32::consts::FRAC_PI_2));
        let at = glam::Vec3::new(p.position.x, p.position.y, p.position.z);
        assert!((at - (head + glam::Vec3::new(-SCREEN_DISTANCE, 0.0, 0.0))).length() < 1e-5, "{at}");
        let o = p.orientation;
        let front = glam::Quat::from_xyzw(o.x, o.y, o.z, o.w) * glam::Vec3::Z;
        assert!((front - glam::Vec3::X).length() < 1e-5, "{front}");
    }

    #[test]
    fn screen_image_matches_the_headset() {
        // 1000 px per tangent unit over a 1.2-tangent-wide screen: 1200 px, the 16:9 shape kept.
        assert_eq!(screen_size([2560, 1440], Some(1000.0), 1.2), [1200, 675]);
        // Never more than the game's frame, nor below 256 px.
        assert_eq!(screen_size([1280, 720], Some(5000.0), 1.2), [1280, 720]);
        assert_eq!(screen_size([1280, 720], Some(10.0), 1.2), [256, 144]);
        assert_eq!(screen_size([1280, 720], None, 1.2), [1280, 720]);
    }

    #[test]
    fn swapchain_format_prefers_srgb() {
        let raw = |f: vk::Format| f.as_raw() as u32;
        let offered = [raw(vk::Format::R8G8B8A8_UNORM), raw(vk::Format::R8G8B8A8_SRGB)];
        assert_eq!(pick_format(&offered), Some(wgpu::TextureFormat::Rgba8UnormSrgb));
        assert_eq!(pick_format(&[raw(vk::Format::B8G8R8A8_UNORM)]), Some(wgpu::TextureFormat::Bgra8Unorm));
        assert_eq!(pick_format(&[raw(vk::Format::R16G16B16A16_SFLOAT)]), None);
    }
}
