//! CPU-to-GPU copies under a per-frame time budget. Every write goes through wgpu's mapped staging memory, which
//! the allocator puts in device-local, host-visible memory when there is any (gpu-allocator CpuToGpu): over an
//! eGPU's Thunderbolt link that runs at a few hundred MB/s, so a frame may only copy what fits its share of time.
//! The rate is measured as the copies go, so faster machines get more a frame.

use super::Gpu;
use super::Put;
use std::time::Instant;

/// Copy time a frame in the world, and while the zone indicator is up.
pub const FRAME_MS: f64 = 2.0;
pub const LOADING_MS: f64 = 8.0;
/// The smallest piece worth a call.
const MIN_PIECE: u64 = 64 << 10;
/// The most decoded in one go: a decode is slower than the copy the budget is measured by, and charged after it ran.
const DECODE_PIECE: u64 = 256 << 10;

pub struct Budget {
    left: i64,
    /// Measured bytes per ms (starts at 1 GB/s).
    rate: f64,
}

impl Default for Budget {
    fn default() -> Self {
        Budget { left: 0, rate: 1e6 }
    }
}

impl Gpu {
    /// Starts a frame's copies: `ms` of them at the measured rate.
    pub fn begin_uploads(&self, ms: f64) {
        if let Ok(mut b) = self.uploads.lock() {
            b.left = ((b.rate * ms) as i64).clamp(MIN_PIECE as i64, 64 << 20);
        }
    }

    /// Bytes this frame may still copy.
    pub fn upload_room(&self) -> u64 {
        self.uploads.lock().map_or(0, |b| b.left.max(0) as u64)
    }

    /// Runs one copy of `bytes`, charging it and measuring the rate.
    pub fn upload<T>(&self, bytes: u64, f: impl FnOnce() -> T) -> T {
        let t = Instant::now();
        let r = f();
        let ms = t.elapsed().as_secs_f64() * 1000.0;
        if let Ok(mut b) = self.uploads.lock() {
            b.left -= bytes as i64;
            if bytes >= MIN_PIECE && ms > 0.05 {
                b.rate = b.rate * 0.8 + bytes as f64 / ms * 0.2;
            }
        }
        r
    }

    /// Runs work a copy waits for (an image decoded again), charging its time as the bytes that could have gone up in it.
    pub fn spend<T>(&self, f: impl FnOnce() -> T) -> T {
        let t = Instant::now();
        let r = f();
        if let Ok(mut b) = self.uploads.lock() {
            b.left -= (b.rate * t.elapsed().as_secs_f64() * 1000.0) as i64;
        }
        r
    }

    /// Room for a piece: up to the budget, rounded down to `unit` (at least one unit, so work always moves).
    pub fn piece(&self, remaining: u64, unit: u64) -> u64 {
        let room = self.upload_room().max(unit.max(1));
        remaining.min(room / unit.max(1) * unit.max(1)).max(unit.min(remaining))
    }
}

/// Level 0 of an image as it goes up: the file's DXT blocks as BC1 / BC2 when the device samples them (both sides
/// a multiple of 4), else RGBA. (kind, format, bytes per row, rows, texel rows per row): a row is one of blocks, or of texels.
pub fn level0(
    gpu: &Gpu,
    t: &crate::dat::zone::Texture,
    srgb: bool,
) -> (super::mipgen::Kind, wgpu::TextureFormat, u32, u32, u32) {
    use super::mipgen::Kind;
    use wgpu::TextureFormat as F;
    let (w, h) = (t.width, t.height);
    let pick = |s: F, u: F| if srgb { s } else { u };
    let bc = gpu.device.features().contains(wgpu::Features::TEXTURE_COMPRESSION_BC)
        && !super::UNCOMPRESSED.load(std::sync::atomic::Ordering::Relaxed);
    match &t.dxt {
        Some((true, _)) if bc && w % 4 == 0 && h % 4 == 0 => {
            (Kind::Bc2, pick(F::Bc2RgbaUnormSrgb, F::Bc2RgbaUnorm), w / 4 * 16, h / 4, 4)
        }
        Some((false, _)) if bc && w % 4 == 0 && h % 4 == 0 => {
            (Kind::Bc1, pick(F::Bc1RgbaUnormSrgb, F::Bc1RgbaUnorm), w / 4 * 8, h / 4, 4)
        }
        _ => (Kind::Rgba, pick(F::Rgba8UnormSrgb, F::Rgba8Unorm), w * 4, h, 1),
    }
}

/// A texture going up in bands of rows; its mips are queued once level 0 is complete.
pub struct TexUp {
    pub texture: wgpu::Texture,
    kind: super::mipgen::Kind,
    srgb: bool,
    row: u32,
    rows: u32,
    block_h: u32,
    done: u32,
    /// Level 0's mips, queued once it is in.
    seq: Option<u64>,
    /// The texture's material maps (material.rs) not on the GPU yet: they go up after the image, under the same budget.
    mat: Option<MatUp>,
}

impl TexUp {
    pub fn new(gpu: &Gpu, t: &crate::dat::zone::Texture, srgb: bool) -> Self {
        let (kind, format, row, rows, block_h) = level0(gpu, t, srgb);
        let levels = super::mipgen::level_count(t.width, t.height);
        let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d { width: t.width, height: t.height, depth_or_array_layers: 1 },
            mip_level_count: levels,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let bytes: u64 = (0..levels).map(|k| level_bytes(kind, (t.width >> k).max(1), (t.height >> k).max(1))).sum();
        super::TEXTURE_BYTES.fetch_add(bytes, std::sync::atomic::Ordering::Relaxed);
        let mat = t
            .material
            .as_ref()
            .filter(|m| m.gpu.get().is_none() && crate::material::gpu_supported())
            .map(|m| MatUp::new(gpu, m.clone()));
        TexUp { texture, kind, srgb, row, rows, block_h, done: 0, seq: None, mat }
    }

    /// Copies bands of `t` (the same image `new` saw) as the budget allows, all of it when `all`, in the form `new` chose
    /// (the Textures setting may change meanwhile). Pixels not held are decoded band by band, not kept. Once level 0 is
    /// in, lets go of the pixels that were, queues the mips, then sends the material maps; returns the mips' sequence
    /// number when all of it is in.
    pub fn step(&mut self, gpu: &Gpu, t: &crate::dat::zone::Texture, all: bool) -> Option<u64> {
        let sending = self.done < self.rows;
        let pixels = self.kind == super::mipgen::Kind::Rgba;
        // The whole image, unless only its blocks are held and the pixels are wanted.
        let held = (sending && pixels).then(|| t.held_rgba()).flatten();
        let whole = if pixels { held.as_ref().map(|p| p.as_slice()) } else { t.dxt.as_ref().map(|d| d.1.as_slice()) };
        while self.done < self.rows && (all || gpu.upload_room() > 0) {
            let left = self.rows - self.done;
            // A band to decode is whole rows of blocks.
            let unit = self.row * if whole.is_none() { 4 } else { 1 };
            let n = if all {
                left
            } else {
                let most =
                    if whole.is_none() { DECODE_PIECE.max(unit as u64) / unit as u64 * unit as u64 } else { u64::MAX };
                (gpu.piece((left as u64 * self.row as u64).min(most), unit as u64) / self.row as u64) as u32
            };
            let band;
            let data = match whole {
                Some(d) => {
                    let at = (self.done * self.row) as usize;
                    &d[at..at + (n * self.row) as usize]
                }
                None => {
                    band = gpu.spend(|| t.decode_rows(self.done, n));
                    band.as_slice()
                }
            };
            gpu.upload(data.len() as u64, || {
                gpu.queue.write_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: &self.texture,
                        mip_level: 0,
                        origin: wgpu::Origin3d { x: 0, y: self.done * self.block_h, z: 0 },
                        aspect: wgpu::TextureAspect::All,
                    },
                    data,
                    wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(self.row), rows_per_image: Some(n) },
                    wgpu::Extent3d { width: t.width, height: n * self.block_h, depth_or_array_layers: 1 },
                )
            });
            self.done += n;
        }
        if self.done < self.rows {
            return None;
        }
        if sending {
            t.release_rgba();
        }
        let seq = *self.seq.get_or_insert_with(|| {
            gpu.mips
                .lock()
                .map(|mut m| m.push(self.texture.clone(), t.width, t.height, self.kind, !self.srgb))
                .unwrap_or(0)
        });
        if let Some(m) = &mut self.mat {
            if !m.step(gpu, all) {
                return None;
            }
            self.mat = None;
        }
        Some(seq)
    }
}

/// A texture's two BC5 maps (normal, roughness / metal) written a band of block rows at a time, level by level.
struct MatUp {
    m: std::sync::Arc<crate::material::Material>,
    tex: [wgpu::Texture; 2],
    /// The chain (0 normal, 1 roughness / metal), its level and the block rows done in it.
    at: (usize, u32, u32),
}

impl MatUp {
    fn new(gpu: &Gpu, m: std::sync::Arc<crate::material::Material>) -> Self {
        let make = || {
            gpu.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("material"),
                size: wgpu::Extent3d { width: m.width, height: m.height, depth_or_array_layers: 1 },
                mip_level_count: m.levels,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Bc5RgUnorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            })
        };
        let tex = [make(), make()];
        super::TEXTURE_BYTES.fetch_add((m.normal.len() * 2) as u64, std::sync::atomic::Ordering::Relaxed);
        MatUp { m, tex, at: (0, 0, 0) }
    }

    /// Writes as the budget allows (all when `all`); true once both chains are in (their views kept on the material).
    fn step(&mut self, gpu: &Gpu, all: bool) -> bool {
        let m = &self.m;
        while self.at.0 < 2 && (all || gpu.upload_room() > 0) {
            let (chain, level, done) = self.at;
            let (w, h) = (m.width >> level, m.height >> level);
            let (row, rows) = ((w / 4 * 16) as u64, h / 4);
            let start: usize = (0..level).map(|l| crate::material::level_size(m.width >> l, m.height >> l)).sum();
            let data = if chain == 0 { &m.normal } else { &m.rough_metal };
            let left = (rows - done) as u64;
            let n = if all { left } else { gpu.piece(left * row, row) / row } as u32;
            let at = start + (done as u64 * row) as usize;
            let len = (n as u64 * row) as usize;
            gpu.upload(len as u64, || {
                gpu.queue.write_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: &self.tex[chain],
                        mip_level: level,
                        origin: wgpu::Origin3d { x: 0, y: done * 4, z: 0 },
                        aspect: wgpu::TextureAspect::All,
                    },
                    &data[at..at + len],
                    wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row as u32), rows_per_image: Some(n) },
                    wgpu::Extent3d { width: w, height: n * 4, depth_or_array_layers: 1 },
                )
            });
            self.at.2 += n;
            if self.at.2 >= rows {
                self.at = if level + 1 < m.levels { (chain, level + 1, 0) } else { (chain + 1, 0, 0) };
            }
        }
        if self.at.0 < 2 {
            return false;
        }
        let view = |t: &wgpu::Texture| t.create_view(&Default::default());
        m.gpu.get_or_init(|| (view(&self.tex[0]), view(&self.tex[1])));
        true
    }
}

fn level_bytes(kind: super::mipgen::Kind, w: u32, h: u32) -> u64 {
    use super::mipgen::Kind;
    let (w, h) = (w as u64, h as u64);
    match kind {
        Kind::Rgba => w * h * 4,
        Kind::Bc1 => w.div_ceil(4) * h.div_ceil(4) * 8,
        Kind::Bc2 => w.div_ceil(4) * h.div_ceil(4) * 16,
    }
}

/// Writes `data` into `buf` from byte `*at` as the budget allows; true when all of it is in.
pub fn buffer_step(gpu: &Gpu, buf: &wgpu::Buffer, data: &[u8], at: &mut u64) -> bool {
    let total = data.len() as u64;
    while *at < total && gpu.upload_room() > 0 {
        let n = gpu.piece(total - *at, 4);
        gpu.upload(n, || gpu.queue.put(buf, *at, &data[*at as usize..(*at + n) as usize]));
        *at += n;
    }
    *at >= total
}

#[cfg(test)]
mod tests {
    use crate::dat::zone::Texture;

    /// An image sent as pixels (6 x 6: no BC on sides that are not multiples of 4) does not keep them, and goes up
    /// again after that.
    #[test]
    fn upload_lets_go_of_the_pixels() {
        let Ok(gpu) = crate::render::Gpu::headless() else { return };
        let mut t = Texture::new(String::new(), 0, 6, 6, Vec::new());
        t.dxt = Some((false, [0x1f, 0xf8, 0xe0, 0x07, 0xe4, 0x1b, 0x93, 0x4e].repeat(4)));
        t.rgba_from_blocks();
        for _ in 0..2 {
            crate::render::upload_texture(&gpu, &t, false);
            assert!(!t.holds_rgba());
        }
    }

    /// Pixels that are not held go up band by band, the decode taken from the frame's copies, without being kept; the
    /// bands are the whole image's rows, a height that is not a multiple of 4 included.
    #[test]
    fn bands_are_decoded_as_they_go() {
        let Ok(gpu) = crate::render::Gpu::headless() else { return };
        // 1022 x 1022: sent as pixels whether or not the device has BC.
        let mut t = Texture::new(String::new(), 0, 1022, 1022, Vec::new());
        let blocks = (0..256u32 * 256).flat_map(|i| [i as u8, 0xf8, (i >> 8) as u8, 0x07, 0xe4, 0x1b, i as u8, 0x4e]);
        t.dxt = Some((false, blocks.collect()));
        t.rgba_from_blocks();
        let want = t.rgba();
        t.release_rgba();
        for n in [4, 64, 1000] {
            let got: Vec<u8> = (0..1022).step_by(n).flat_map(|y| t.decode_rows(y, (1022 - y).min(n as u32))).collect();
            assert!(got == *want, "bands of {n}");
        }
        gpu.begin_uploads(super::FRAME_MS);
        let mut up = super::TexUp::new(&gpu, &t, false);
        let mut frames = 1;
        while up.step(&gpu, &t, false).is_none() {
            assert!(up.done % 4 == 0 && !t.holds_rgba());
            gpu.begin_uploads(0.0);
            // Room for one copy only, whatever the rate: no more than a piece is decoded before the room is looked at.
            gpu.uploads.lock().unwrap().left = 1 << 20;
            let (was, at) = (gpu.uploads.lock().unwrap().rate, up.done);
            gpu.uploads.lock().unwrap().rate = 1e12;
            let done = up.step(&gpu, &t, false).is_some();
            assert!((up.done - at) as u64 * up.row as u64 <= super::DECODE_PIECE);
            gpu.uploads.lock().unwrap().rate = was;
            if done {
                break;
            }
            gpu.begin_uploads(0.0);
            frames += 1;
        }
        assert!(frames > 1 && !t.holds_rgba(), "{frames}");
        let left = || gpu.uploads.lock().unwrap().left;
        gpu.begin_uploads(super::LOADING_MS);
        let room = left();
        gpu.spend(|| std::thread::sleep(std::time::Duration::from_millis(2)));
        assert!(left() < room);
    }
}
