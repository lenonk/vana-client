// VR blits (render/vrblit.rs), shrinking with a box of bilinear taps over each output pixel's footprint.
// MODE 0: an opaque frame read through an sRGB view (taps linear); an sRGB target encodes on store, a plain one
//         (ENCODE) here.
// MODE 1: the UI layer over the window: premultiplied, in gamma space, as it was drawn.
// MODE 2: the UI layer for a headset layer: premultiplied gamma to premultiplied linear.

override MODE: u32 = 0u;
override ENCODE: bool = false;

@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var smp: sampler;

struct Out {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

@vertex
fn vs(@builtin(vertex_index) i: u32) -> Out {
    // One triangle over the whole viewport.
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    var o: Out;
    o.pos = vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
    o.uv = vec2<f32>(p.x, 1.0 - p.y);
    return o;
}

fn to_linear(c: vec3<f32>) -> vec3<f32> {
    let lo = c / 12.92;
    let hi = pow((c + 0.055) / 1.055, vec3<f32>(2.4));
    return select(hi, lo, c <= vec3<f32>(0.04045));
}

fn to_srgb(c: vec3<f32>) -> vec3<f32> {
    let lo = c * 12.92;
    let hi = 1.055 * pow(c, vec3<f32>(1.0 / 2.4)) - 0.055;
    return select(hi, lo, c <= vec3<f32>(0.0031308));
}

@fragment
fn fs(i: Out) -> @location(0) vec4<f32> {
    // The output pixel's footprint in the source, and a box of bilinear taps across it (up to 6 x 6).
    let dx = dpdx(i.uv);
    let dy = dpdy(i.uv);
    let texels = vec2<f32>(textureDimensions(src));
    let n = vec2<u32>(clamp(ceil(vec2<f32>(length(dx * texels), length(dy * texels))), vec2(1.0), vec2(6.0)));
    var sum = vec4<f32>(0.0);
    for (var y = 0u; y < n.y; y++) {
        for (var x = 0u; x < n.x; x++) {
            let f = (vec2<f32>(f32(x), f32(y)) + 0.5) / vec2<f32>(n) - 0.5;
            sum += textureSampleLevel(src, smp, i.uv + dx * f.x + dy * f.y, 0.0);
        }
    }
    let avg = sum / f32(n.x * n.y);
    if MODE == 1u {
        return avg;
    }
    if MODE == 2u {
        // Colour with no coverage (additive text) stays additive.
        let a = avg.a;
        var c = to_linear(avg.rgb);
        if a > 0.002 {
            c = to_linear(min(avg.rgb / a, vec3<f32>(1.0))) * a;
        }
        if ENCODE {
            return vec4<f32>(to_srgb(c), a);
        }
        return vec4<f32>(c, a);
    }
    if ENCODE {
        return vec4<f32>(to_srgb(avg.rgb), 1.0);
    }
    return vec4<f32>(avg.rgb, 1.0);
}
