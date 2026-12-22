// The game's frame onto a VR swapchain image, shrunk to the headset's pixels. `src` is an sRGB view of the frame, so
// taps come back linear and are averaged in linear light. An sRGB target encodes on store; a plain one (ENCODE) here.

override ENCODE: bool = false;

@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var smp: sampler;

struct Out {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

@vertex
fn vs(@builtin(vertex_index) i: u32) -> Out {
    // One triangle over the whole target.
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    var o: Out;
    o.pos = vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
    o.uv = vec2<f32>(p.x, 1.0 - p.y);
    return o;
}

fn to_srgb(c: vec3<f32>) -> vec3<f32> {
    let lo = c * 12.92;
    let hi = 1.055 * pow(c, vec3<f32>(1.0 / 2.4)) - 0.055;
    return select(hi, lo, c <= vec3<f32>(0.0031308));
}

@fragment
fn fs(i: Out) -> @location(0) vec4<f32> {
    // The output pixel's footprint in the frame, and a box of bilinear taps across it (up to 6 x 6).
    let dx = dpdx(i.uv);
    let dy = dpdy(i.uv);
    let texels = vec2<f32>(textureDimensions(src));
    let n = vec2<u32>(clamp(ceil(vec2<f32>(length(dx * texels), length(dy * texels))), vec2(1.0), vec2(6.0)));
    var sum = vec3<f32>(0.0);
    for (var y = 0u; y < n.y; y++) {
        for (var x = 0u; x < n.x; x++) {
            let f = (vec2<f32>(f32(x), f32(y)) + 0.5) / vec2<f32>(n) - 0.5;
            let c = textureSampleLevel(src, smp, i.uv + dx * f.x + dy * f.y, 0.0);
            sum += c.rgb;
        }
    }
    let avg = sum / f32(n.x * n.y);
    if ENCODE {
        return vec4<f32>(to_srgb(avg), 1.0);
    }
    return vec4<f32>(avg, 1.0);
}
