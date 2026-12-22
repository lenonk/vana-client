//! AMD FidelityFX Super Resolution 1 (MIT; vendor/fidelityfx): EASU's edge-adaptive upscale, then RCAS's sharpening,
//! as two full-screen passes. VR's eyes drawn smaller than the headset asks for (Settings' VR Resolution) go up to its
//! size through it. Both read and write the gamma-encoded bytes as stored (FSR 1 works in perceptual space).

use crate::render::{Gpu, Put};

/// A full-screen triangle for the fragment passes.
const VERTEX: &str = "@vertex fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
}";

pub struct Fsr1 {
    easu: wgpu::RenderPipeline,
    rcas: wgpu::RenderPipeline,
    sampler: wgpu::Sampler,
    cb_easu: wgpu::Buffer,
    cb_rcas: wgpu::Buffer,
    /// EASU's output, RCAS's input (the output's size and format).
    mid: Option<wgpu::Texture>,
    format: wgpu::TextureFormat,
}

impl Fsr1 {
    /// For outputs of `format` (written through its plain view, as stored).
    pub fn new(gpu: &Gpu, format: wgpu::TextureFormat) -> Self {
        let d = &gpu.device;
        let format = format.remove_srgb_suffix();
        let vs = d.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("fsr1 vs"),
            source: wgpu::ShaderSource::Wgsl(VERTEX.into()),
        });
        let pipeline = |label: &str, src: &str| {
            let fs = d.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(label),
                source: wgpu::ShaderSource::Wgsl(src.into()),
            });
            d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: None,
                vertex: wgpu::VertexState {
                    module: &vs,
                    entry_point: Some("vs"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &fs,
                    entry_point: Some("main"),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let buffer = |label: &str, size: u64| {
            d.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        Self {
            easu: pipeline("fsr1 easu", include_str!("fsr1/fsr1_easu.wgsl")),
            rcas: pipeline("fsr1 rcas", include_str!("fsr1/fsr1_rcas.wgsl")),
            sampler: d.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("fsr1"),
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            }),
            cb_easu: buffer("fsr1 easu", 64),
            cb_rcas: buffer("fsr1 rcas", 16),
            mid: None,
            format,
        }
    }

    /// `src` upscaled into `dst` (which must take this format as a view), sharpened at `sharpness` (0 none .. 1
    /// most; none skips RCAS). The constants go through the queue: both eyes share them, being the same sizes.
    pub fn run(
        &mut self,
        gpu: &Gpu,
        enc: &mut wgpu::CommandEncoder,
        src: &wgpu::Texture,
        dst: &wgpu::Texture,
        sharpness: f32,
    ) {
        let (i, o) = ([src.width(), src.height()], [dst.width(), dst.height()]);
        gpu.queue.put(&self.cb_easu, 0, bytemuck::cast_slice(&easu_constants(i, o)));
        let plain = |t: &wgpu::Texture| {
            t.create_view(&wgpu::TextureViewDescriptor {
                format: Some(t.format().remove_srgb_suffix()),
                ..Default::default()
            })
        };
        let sharpen = sharpness > 0.0;
        if sharpen {
            gpu.queue.put(&self.cb_rcas, 0, bytemuck::cast_slice(&super::fsr::Fsr::rcas_constants(sharpness)));
            if self.mid.as_ref().is_none_or(|m| [m.width(), m.height()] != o) {
                self.mid = Some(gpu.device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("fsr1 mid"),
                    size: wgpu::Extent3d { width: o[0], height: o[1], depth_or_array_layers: 1 },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: self.format,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                }));
            }
        }
        let easu_out = if sharpen { plain(self.mid.as_ref().unwrap()) } else { plain(dst) };
        let src_view = plain(src);
        let bind = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fsr1 easu"),
            layout: &self.easu.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&src_view) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                wgpu::BindGroupEntry { binding: 2, resource: self.cb_easu.as_entire_binding() },
            ],
        });
        pass(enc, "fsr1 easu", &easu_out, &self.easu, &bind);
        if sharpen {
            let mid = plain(self.mid.as_ref().unwrap());
            let bind = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("fsr1 rcas"),
                layout: &self.rcas.get_bind_group_layout(0),
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&mid) },
                    wgpu::BindGroupEntry { binding: 1, resource: self.cb_rcas.as_entire_binding() },
                ],
            });
            pass(enc, "fsr1 rcas", &plain(dst), &self.rcas, &bind);
        }
    }
}

fn pass(
    enc: &mut wgpu::CommandEncoder,
    label: &str,
    target: &wgpu::TextureView,
    pipeline: &wgpu::RenderPipeline,
    bind: &wgpu::BindGroup,
) {
    let mut p = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some(label),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: target,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    p.set_pipeline(pipeline);
    p.set_bind_group(0, bind, &[]);
    p.draw(0..3, 0..1);
}

/// ffxFsrPopulateEasuConstants for the whole of an `input`-sized image up to `output`.
fn easu_constants(input: [u32; 2], output: [u32; 2]) -> [u32; 16] {
    let (iw, ih) = (input[0] as f32, input[1] as f32);
    let (ow, oh) = (output[0] as f32, output[1] as f32);
    let (rx, ry) = (1.0 / iw, 1.0 / ih);
    [
        iw / ow,
        ih / oh,
        0.5 * iw / ow - 0.5,
        0.5 * ih / oh - 0.5,
        rx,
        ry,
        rx,
        -ry,
        -rx,
        2.0 * ry,
        rx,
        2.0 * ry,
        0.0,
        4.0 * ry,
        0.0,
        0.0,
    ]
    .map(f32::to_bits)
}

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn an_edge_doubles_sharp_and_flat_colour_stays() {
        let Ok(gpu) = Gpu::headless() else { return };
        // Left half dark grey, right half light (BGRA, as the window's frames are), 16 x 4 up to 32 x 8.
        let f = wgpu::TextureFormat::Bgra8Unorm;
        let px: Vec<u8> =
            (0..16 * 4).flat_map(|i| if i % 16 < 8 { [40, 40, 40, 255] } else { [200, 200, 200, 255] }).collect();
        let src = texture(&gpu, [16, 4], f, &px);
        let dst = texture(&gpu, [32, 8], f, &[]);
        for sharpness in [0.0, 1.0] {
            let mut fsr = Fsr1::new(&gpu, f);
            let mut enc = gpu.device.create_command_encoder(&Default::default());
            fsr.run(&gpu, &mut enc, &src, &dst, sharpness);
            gpu.queue.submit([enc.finish()]);
            let out = read(&gpu, &dst);
            let at = |x: usize, y: usize| out[(y * 32 + x) * 4];
            // Flat areas keep their colour; the edge stays between columns 15 and 16, a step not a ramp.
            assert!(
                at(4, 4).abs_diff(40) <= 2 && at(27, 4).abs_diff(200) <= 2,
                "{sharpness}: {} {}",
                at(4, 4),
                at(27, 4)
            );
            assert!(at(14, 4) < 70 && at(17, 4) > 170, "{sharpness}: {} {}", at(14, 4), at(17, 4));
        }
    }

    #[test]
    fn easu_constants_as_ffx_sets_them() {
        let c = easu_constants([2000, 1000], [4000, 2000]);
        let f = |i: usize| f32::from_bits(c[i]);
        // Output pixel to input pixel: half as far, centres lined up.
        assert_eq!((f(0), f(1), f(2), f(3)), (0.5, 0.5, -0.25, -0.25));
        assert_eq!((f(4), f(7), f(9), f(13)), (1.0 / 2000.0, -1.0 / 1000.0, 2.0 / 1000.0, 4.0 / 1000.0));
        assert_eq!((c[14], c[15]), (0, 0));
    }
}
