//! VR blits (ours; client/xr and render/stereo): a texture drawn into another, shrunk with a box of bilinear taps
//! over each output pixel's footprint (`vrblit.wgsl`).

/// What is drawn, and how it meets the target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// An opaque frame (the game's gamma-encoded bytes), averaged in linear light and stored as the same bytes.
    Opaque,
    /// The UI layer (premultiplied, gamma space) over a frame, blended as it was drawn.
    Over,
    /// The UI layer for a headset layer: premultiplied and linear.
    Layer,
}

pub struct Blit {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    pub src_format: wgpu::TextureFormat,
    pub mode: Mode,
}

/// A texture read through an sRGB view: texels decode to linear before the sampler blends them. The texture must
/// list that format among its view formats.
pub fn linear_view(tex: &wgpu::Texture) -> wgpu::TextureView {
    tex.create_view(&wgpu::TextureViewDescriptor { format: Some(tex.format().add_srgb_suffix()), ..Default::default() })
}

/// A texture through a plain (not sRGB) view: its bytes as they are.
pub fn raw_view(tex: &wgpu::Texture) -> wgpu::TextureView {
    tex.create_view(&wgpu::TextureViewDescriptor {
        format: Some(tex.format().remove_srgb_suffix()),
        ..Default::default()
    })
}

impl Blit {
    pub fn new(
        device: &wgpu::Device,
        src_format: wgpu::TextureFormat,
        dst_format: wgpu::TextureFormat,
        mode: Mode,
    ) -> Self {
        let shader = device.create_shader_module(wgpu::include_wgsl!("vrblit.wgsl"));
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
        let m = match mode {
            Mode::Opaque => 0.0,
            Mode::Over => 1.0,
            Mode::Layer => 2.0,
        };
        let encode = if dst_format.is_srgb() { 0.0 } else { 1.0 };
        let constants = [("MODE", m), ("ENCODE", encode)];
        let blend = (mode == Mode::Over).then_some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING);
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
                targets: &[Some(wgpu::ColorTargetState {
                    format: dst_format,
                    blend,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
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
        Blit { pipeline, layout, sampler, src_format, mode }
    }

    /// The source's bind group: through an sRGB view for an opaque frame, as stored for the UI.
    pub fn bind(&self, device: &wgpu::Device, src: &wgpu::Texture) -> wgpu::BindGroup {
        let view = if self.mode == Mode::Opaque { linear_view(src) } else { raw_view(src) };
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("vr blit"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.sampler) },
            ],
        })
    }

    /// Draws the source into `dst`, over the viewport `[x, y, w, h]` (None: all of it), the target cleared first
    /// when `clear` is given.
    pub fn draw(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        dst: &wgpu::TextureView,
        bind: &wgpu::BindGroup,
        clear: Option<wgpu::Color>,
        viewport: Option<[f32; 4]>,
    ) {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("vr blit"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: dst,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: clear.map_or(wgpu::LoadOp::Load, wgpu::LoadOp::Clear),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        if let Some([x, y, w, h]) = viewport {
            pass.set_viewport(x, y, w, h, 0.0, 1.0);
        }
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, bind, &[]);
        pass.draw(0..3, 0..1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::Gpu;

    fn texture(gpu: &Gpu, size: [u32; 2], format: wgpu::TextureFormat, px: &[u8]) -> wgpu::Texture {
        let tex = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[format.add_srgb_suffix(), format.remove_srgb_suffix()],
        });
        if !px.is_empty() {
            gpu.queue.write_texture(
                tex.as_image_copy(),
                px,
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(size[0] * 4), rows_per_image: None },
                tex.size(),
            );
        }
        tex
    }

    fn read(gpu: &Gpu, tex: &wgpu::Texture) -> Vec<u8> {
        let [w, h] = [tex.width(), tex.height()];
        let row = (w * 4).div_ceil(256) * 256;
        let buf = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: (row * h) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut enc = gpu.device.create_command_encoder(&Default::default());
        enc.copy_texture_to_buffer(
            tex.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buf,
                layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: None },
            },
            tex.size(),
        );
        gpu.queue.submit([enc.finish()]);
        buf.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        gpu.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let data = buf.slice(..).get_mapped_range().unwrap();
        (0..h).flat_map(|y| data[(y * row) as usize..(y * row + w * 4) as usize].to_vec()).collect()
    }

    fn blit(gpu: &Gpu, src: &wgpu::Texture, dst: &wgpu::Texture, mode: Mode, clear: Option<wgpu::Color>) {
        let b = Blit::new(&gpu.device, src.format(), dst.format(), mode);
        let bind = b.bind(&gpu.device, src);
        let mut enc = gpu.device.create_command_encoder(&Default::default());
        b.draw(&mut enc, &dst.create_view(&Default::default()), &bind, clear, None);
        gpu.queue.submit([enc.finish()]);
    }

    #[test]
    fn thin_lines_shrink_to_an_even_grey() {
        let Ok(gpu) = Gpu::headless() else { return };
        // 1 px white lines every third column, shrunk 2.9 times.
        let (w, h) = (1280u32, 8u32);
        let px: Vec<u8> = (0..w * h).flat_map(|i| if i % w % 3 == 0 { [255; 4] } else { [0, 0, 0, 255] }).collect();
        let src = texture(&gpu, [w, h], wgpu::TextureFormat::Rgba8Unorm, &px);
        let plain = texture(&gpu, [441, 3], wgpu::TextureFormat::Rgba8Unorm, &[]);
        let srgb = texture(&gpu, [441, 3], wgpu::TextureFormat::Rgba8UnormSrgb, &[]);
        blit(&gpu, &src, &plain, Mode::Opaque, None);
        blit(&gpu, &src, &srgb, Mode::Opaque, None);
        let (plain, srgb) = (read(&gpu, &plain), read(&gpu, &srgb));
        // The same bytes either way: averaged in linear light, encoded once.
        assert!(plain.iter().zip(&srgb).all(|(a, b)| a.abs_diff(*b) <= 1));
        // A third of the light, sRGB-encoded, is 156; one tap a pixel would give columns of 0 and 255.
        let reds: Vec<u8> = plain.chunks(4).skip(441).take(441).map(|p| p[0]).collect();
        let (lo, hi) = (*reds.iter().min().unwrap(), *reds.iter().max().unwrap());
        let mean = reds.iter().map(|&r| r as f32).sum::<f32>() / reds.len() as f32;
        assert!(hi - lo < 80, "columns from {lo} to {hi}");
        assert!((mean - 156.0).abs() < 12.0, "mean {mean}");
    }

    #[test]
    fn ui_layer_goes_over_as_drawn_and_to_linear_for_the_headset() {
        let Ok(gpu) = Gpu::headless() else { return };
        let f = wgpu::TextureFormat::Rgba8Unorm;
        // Half-covering grey (premultiplied 64 of 128), and additive text (colour, no coverage).
        let ui = texture(&gpu, [2, 1], f, &[64, 64, 64, 128, 40, 40, 40, 0]);
        let frame = texture(&gpu, [2, 1], f, &[200, 100, 0, 255, 200, 100, 0, 255]);
        blit(&gpu, &ui, &frame, Mode::Over, None);
        let over = read(&gpu, &frame);
        // 64 + 200 x (1 - 128 / 255) = 164; 40 + 200 = 240: as if drawn over the frame.
        assert!(over[0].abs_diff(164) <= 1 && over[4].abs_diff(240) <= 1, "{over:?}");
        let layer = texture(&gpu, [2, 1], wgpu::TextureFormat::Rgba8UnormSrgb, &[]);
        blit(&gpu, &ui, &layer, Mode::Layer, Some(wgpu::Color::TRANSPARENT));
        let l = read(&gpu, &layer);
        // Grey 128 (0.216 linear) at half coverage: 0.108 linear stored, sRGB 92; the coverage kept.
        assert!(l[0].abs_diff(92) <= 2 && l[3].abs_diff(128) <= 1, "{l:?}");
        // The text: 40 (0.021 linear) added, stored as 40 again.
        assert!(l[4].abs_diff(40) <= 2 && l[7] == 0, "{l:?}");
    }
}
