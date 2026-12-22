//! VR through OpenXR (ours, not retail; config `vr`). The OpenXR loader finds the runtime the system names (SteamVR,
//! Monado, WiVRn, ...), so nothing here knows which one runs. For now the game's frame is shown on a screen that
//! floats in front of the player (a quad layer); the stereo world comes next.
//!
//! Start-up order, which OpenXR's Vulkan binding (XR_KHR_vulkan_enable) dictates:
//! 1. `Start::new`: the OpenXR instance and the headset (the "system"), and the Vulkan extensions the runtime needs.
//! 2. `Start::wgpu_instance`: our Vulkan instance, with those instance extensions added.
//! 3. `Start::device`: which GPU the runtime drives the headset from; `Gpu::for_xr` opens that one, with the
//!    runtime's device extensions.
//! 4. `Start::session`: the session on our device and queue. The runtime then moves it through its states (`poll`).
//!
//! Each frame: `before_submit` waits for the runtime's frame time, begins the frame and draws the game's frame into a
//! swapchain image; `after_submit` hands the image back and ends the frame with the quad layer.

use anyhow::{Context, Result, anyhow, bail};
use ash::vk::{self, Handle};
use openxr as xr;
use std::ffi::{CStr, CString, c_void};

/// The screen's distance in front of the head (where it was when the screen was placed), and its width, in metres.
const SCREEN_DISTANCE: f32 = 2.0;
const SCREEN_WIDTH: f32 = 2.4;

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
        Ok(Self { instance, system, instance_exts, device_exts })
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
        Ok(Xr {
            instance: self.instance,
            system: self.system,
            density: None,
            session,
            waiter,
            stream,
            space,
            view,
            screen_pose: None,
            running: false,
            format,
            screen: None,
            blit: None,
            frame: None,
            events: xr::EventDataBuffer::new(),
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

/// The floating screen: its swapchain, the images as wgpu textures, and a sampled copy of the game's frame.
struct Screen {
    /// Before `chain`: the views go first, the runtime's images after.
    views: Vec<wgpu::TextureView>,
    chain: xr::Swapchain<xr::Vulkan>,
    /// The swapchain's size: the game's frame shrunk to the headset's pixels (`screen_size`).
    size: [u32; 2],
    /// The game's frame size, and its copy: the window's texture cannot be sampled.
    src_size: [u32; 2],
    copy: wgpu::Texture,
    bind: wgpu::BindGroup,
}

/// The pipeline that draws the copy into an image.
struct Blit {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    src_format: wgpu::TextureFormat,
}

/// A frame begun with the runtime: its display time, and whether an image was drawn for it.
struct Frame {
    state: xr::FrameState,
    drawn: bool,
}

/// A running VR session. Fields drop in order: what was made from the session (the screen's swapchain, the space)
/// before the session, the session before the instance.
pub struct Xr {
    screen: Option<Screen>,
    blit: Option<Blit>,
    frame: Option<Frame>,
    space: xr::Space,
    /// The head (VIEW space), located in `space` to place the screen.
    view: xr::Space,
    stream: xr::FrameStream<xr::Vulkan>,
    waiter: xr::FrameWaiter,
    session: xr::Session<xr::Vulkan>,
    instance: xr::Instance,
    system: xr::SystemId,
    /// The headset's pixels per unit of view tangent (`density`), measured once.
    density: Option<f32>,
    /// Between the runtime's READY and STOPPING: frames are waited for and submitted only then.
    running: bool,
    format: wgpu::TextureFormat,
    events: xr::EventDataBuffer,
    /// Where the screen is, in `space`: placed in front of the head on the first frame it can be, and again when the
    /// runtime re-centres (SteamVR's Reset View).
    screen_pose: Option<xr::Posef>,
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
                xr::Event::ReferenceSpaceChangePending(_) => self.screen_pose = None,
                _ => {}
            }
        }
        Ok(())
    }

    /// Before the frame's submit: waits for the runtime's frame, begins it and records the game's frame (`src`, the
    /// window's texture) into a swapchain image. Err drops VR.
    pub fn before_submit(
        &mut self,
        gpu: &crate::render::Gpu,
        enc: &mut wgpu::CommandEncoder,
        src: &wgpu::Texture,
    ) -> Result<()> {
        self.poll()?;
        if !self.running {
            return Ok(());
        }
        let state = self.waiter.wait()?;
        self.stream.begin()?;
        self.frame = Some(Frame { state, drawn: false });
        if self.screen_pose.is_none() {
            self.screen_pose = self.place_screen(state.predicted_display_time);
        }
        if !state.should_render || !src.usage().contains(wgpu::TextureUsages::COPY_SRC) {
            return Ok(());
        }
        match self.draw(gpu, enc, src, state.predicted_display_time) {
            Ok(()) => {
                if let Some(f) = self.frame.as_mut() {
                    f.drawn = true;
                }
            }
            // The frame still ends (after_submit), with nothing shown.
            Err(e) => log::warn!("VR: no image this frame: {e:#}"),
        }
        Ok(())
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
    /// eye. None while the runtime cannot say yet.
    fn density(&self, time: xr::Time) -> Option<f32> {
        let stereo = xr::ViewConfigurationType::PRIMARY_STEREO;
        let sizes = self.instance.enumerate_view_configuration_views(self.system, stereo).ok()?;
        let (_, views) = self.session.locate_views(stereo, time, &self.view).ok()?;
        let d = sizes
            .iter()
            .zip(&views)
            .map(|(s, v)| s.recommended_image_rect_width as f32 / (v.fov.angle_right.tan() - v.fov.angle_left.tan()))
            .filter(|d| d.is_finite() && *d > 0.0)
            .fold(None, |m: Option<f32>, d| Some(m.map_or(d, |m| m.max(d))))?;
        log::info!("VR: headset {d:.0} px per tangent unit ({sizes:?})");
        Some(d)
    }

    fn draw(
        &mut self,
        gpu: &crate::render::Gpu,
        enc: &mut wgpu::CommandEncoder,
        src: &wgpu::Texture,
        time: xr::Time,
    ) -> Result<()> {
        let src_size = [src.width(), src.height()];
        if self.density.is_none() {
            self.density = self.density(time);
        }
        let size = screen_size(src_size, self.density);
        if self.blit.as_ref().is_none_or(|b| b.src_format != src.format()) {
            self.blit = Some(make_blit(&gpu.device, src.format(), self.format));
            self.screen = None;
        }
        if self.screen.as_ref().is_none_or(|s| s.size != size || s.src_size != src_size) {
            self.screen = None;
            let blit = self.blit.as_ref().unwrap();
            self.screen = Some(make_screen(&self.session, gpu, blit, self.format, src.format(), src_size, size)?);
        }
        let (screen, blit) = (self.screen.as_mut().unwrap(), self.blit.as_ref().unwrap());
        let i = screen.chain.acquire_image()? as usize;
        screen.chain.wait_image(xr::Duration::INFINITE)?;
        enc.copy_texture_to_texture(
            src.as_image_copy(),
            screen.copy.as_image_copy(),
            wgpu::Extent3d { width: src_size[0], height: src_size[1], depth_or_array_layers: 1 },
        );
        // A render pass, not a copy, so the image is left as a colour attachment, as OpenXR wants it back.
        let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("vr screen"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &screen.views[i],
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
            })],
            ..Default::default()
        });
        pass.set_pipeline(&blit.pipeline);
        pass.set_bind_group(0, &screen.bind, &[]);
        pass.draw(0..3, 0..1);
        Ok(())
    }

    /// After the frame's submit: the image goes back and the frame ends, with the screen when one was drawn. Err drops
    /// VR.
    pub fn after_submit(&mut self) -> Result<()> {
        let Some(frame) = self.frame.take() else { return Ok(()) };
        let screen = self.screen.as_mut().filter(|_| frame.drawn);
        let Some(screen) = screen else {
            self.stream.end(frame.state.predicted_display_time, xr::EnvironmentBlendMode::OPAQUE, &[])?;
            return Ok(());
        };
        screen.chain.release_image()?;
        let [w, h] = screen.size;
        let quad = xr::CompositionLayerQuad::new()
            .space(&self.space)
            .eye_visibility(xr::EyeVisibility::BOTH)
            .sub_image(xr::SwapchainSubImage::new().swapchain(&screen.chain).image_array_index(0).image_rect(
                xr::Rect2Di {
                    offset: xr::Offset2Di { x: 0, y: 0 },
                    extent: xr::Extent2Di { width: w as i32, height: h as i32 },
                },
            ))
            .pose(self.screen_pose.unwrap_or(xr::Posef {
                orientation: xr::Quaternionf::IDENTITY,
                position: xr::Vector3f { x: 0.0, y: 0.0, z: -SCREEN_DISTANCE },
            }))
            .size(xr::Extent2Df { width: SCREEN_WIDTH, height: SCREEN_WIDTH * h as f32 / w as f32 });
        self.stream.end(frame.state.predicted_display_time, xr::EnvironmentBlendMode::OPAQUE, &[&quad])?;
        Ok(())
    }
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

/// The screen's image size: as many pixels across as the headset shows over the screen's width (SCREEN_WIDTH at
/// SCREEN_DISTANCE), never more than the game's frame has, keeping its shape. The game's frame as it is while the
/// density is unknown.
fn screen_size(src: [u32; 2], density: Option<f32>) -> [u32; 2] {
    let Some(d) = density else { return src };
    let w = ((d * SCREEN_WIDTH / SCREEN_DISTANCE).ceil() as u32).clamp(256.min(src[0]), src[0]);
    let h = ((w as u64 * src[1] as u64).div_ceil(src[0] as u64) as u32).clamp(1, src[1]);
    [w, h]
}

fn make_blit(device: &wgpu::Device, src_format: wgpu::TextureFormat, dst_format: wgpu::TextureFormat) -> Blit {
    let shader = device.create_shader_module(wgpu::include_wgsl!("blit.wgsl"));
    let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("vr blit"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
        ],
    });
    let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("vr blit"),
        bind_group_layouts: &[Some(&layout)],
        immediate_size: 0,
    });
    let encode = if dst_format.is_srgb() { 0.0 } else { 1.0 };
    let constants = [("ENCODE", encode)];
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("vr blit"),
        layout: Some(&pl),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs"),
            compilation_options: wgpu::PipelineCompilationOptions { constants: &constants, ..Default::default() },
            targets: &[Some(dst_format.into())],
        }),
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    });
    let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("vr blit"),
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        ..Default::default()
    });
    Blit { pipeline, layout, sampler, src_format }
}

/// The game's frame read through an sRGB view: texels decode to linear before the sampler blends them.
fn linear_view(tex: &wgpu::Texture) -> wgpu::TextureView {
    tex.create_view(&wgpu::TextureViewDescriptor { format: Some(tex.format().add_srgb_suffix()), ..Default::default() })
}

fn make_screen(
    session: &xr::Session<xr::Vulkan>,
    gpu: &crate::render::Gpu,
    blit: &Blit,
    format: wgpu::TextureFormat,
    src_format: wgpu::TextureFormat,
    src_size: [u32; 2],
    size: [u32; 2],
) -> Result<Screen> {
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
        .context("creating the screen's swapchain")?;
    let extent = wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 };
    let mut views = Vec::new();
    for raw in chain.enumerate_images()? {
        let hal_desc = wgpu::hal::TextureDescriptor {
            label: Some("vr screen"),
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
                    label: Some("vr screen"),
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
    let copy = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("vr screen copy"),
        size: wgpu::Extent3d { width: src_size[0], height: src_size[1], depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: src_format,
        usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[src_format.add_srgb_suffix()],
    });
    let bind = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("vr blit"),
        layout: &blit.layout,
        entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&linear_view(&copy)) },
            wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&blit.sampler) },
        ],
    });
    log::info!("VR: screen {}x{} from {}x{} ({} images)", size[0], size[1], src_size[0], src_size[1], views.len());
    Ok(Screen { chain, views, size, src_size, copy, bind })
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
        xr.before_submit(&gpu, &mut enc, &tex)?;
        let began = xr.frame.is_some();
        gpu.queue.submit([enc.finish()]);
        xr.after_submit()?;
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
        assert_eq!(screen_size([2560, 1440], Some(1000.0)), [1200, 675]);
        // Never more than the game's frame, nor below 256 px.
        assert_eq!(screen_size([1280, 720], Some(5000.0)), [1280, 720]);
        assert_eq!(screen_size([1280, 720], Some(10.0)), [256, 144]);
        assert_eq!(screen_size([1280, 720], None), [1280, 720]);
    }

    /// The blit of `src` into a `size` target of `format`, read back as bytes.
    fn blit(gpu: &crate::render::Gpu, src: &wgpu::Texture, format: wgpu::TextureFormat, size: [u32; 2]) -> Vec<u8> {
        let b = make_blit(&gpu.device, src.format(), format);
        let bind = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &b.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&linear_view(src)) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&b.sampler) },
            ],
        });
        let extent = wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 };
        let out = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let row = (size[0] * 4).div_ceil(256) * 256;
        let buf = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: (row * size[1]) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut enc = gpu.device.create_command_encoder(&Default::default());
        {
            let view = out.create_view(&Default::default());
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(&b.pipeline);
            pass.set_bind_group(0, &bind, &[]);
            pass.draw(0..3, 0..1);
        }
        enc.copy_texture_to_buffer(
            out.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buf,
                layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: None },
            },
            extent,
        );
        gpu.queue.submit([enc.finish()]);
        buf.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        gpu.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let data = buf.slice(..).get_mapped_range().unwrap();
        (0..size[1]).flat_map(|y| data[(y * row) as usize..(y * row + size[0] * 4) as usize].to_vec()).collect()
    }

    #[test]
    fn thin_lines_shrink_to_an_even_grey() {
        let Ok(gpu) = crate::render::Gpu::headless() else { return };
        // 1 px white lines every third column, shrunk 2.9 times.
        let (w, h) = (1280u32, 8u32);
        let px: Vec<u8> = (0..w * h).flat_map(|i| if i % w % 3 == 0 { [255; 4] } else { [0, 0, 0, 255] }).collect();
        let src = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[wgpu::TextureFormat::Rgba8UnormSrgb],
        });
        gpu.queue.write_texture(
            src.as_image_copy(),
            &px,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * 4), rows_per_image: Some(h) },
            src.size(),
        );
        let size = [441, 3];
        let plain = blit(&gpu, &src, wgpu::TextureFormat::Rgba8Unorm, size);
        let srgb = blit(&gpu, &src, wgpu::TextureFormat::Rgba8UnormSrgb, size);
        // The same bytes either way: averaged in linear light, encoded once.
        assert!(plain.iter().zip(&srgb).all(|(a, b)| a.abs_diff(*b) <= 1));
        // A third of the light, sRGB-encoded, is 156; one tap a pixel would give columns of 0 and 255.
        let reds: Vec<u8> = plain.chunks(4).skip(size[0] as usize).take(size[0] as usize).map(|p| p[0]).collect();
        let (lo, hi) = (*reds.iter().min().unwrap(), *reds.iter().max().unwrap());
        let mean = reds.iter().map(|&r| r as f32).sum::<f32>() / reds.len() as f32;
        assert!(hi - lo < 80, "columns from {lo} to {hi}");
        assert!((mean - 156.0).abs() < 12.0, "mean {mean}");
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
