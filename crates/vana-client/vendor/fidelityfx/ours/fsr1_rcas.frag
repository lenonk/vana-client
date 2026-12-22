// Ours (MIT, as the SDK): FSR 1's RCAS as a full-screen fragment pass, one output pixel per fragment.
#version 450
#extension GL_GOOGLE_include_directive : require
#extension GL_EXT_samplerless_texture_functions : require

#include "ffx_core.h"

layout (set = 0, binding = 0) uniform texture2D r_input;
layout (set = 0, binding = 1, std140) uniform cbRcas { uvec4 con; } cb;
layout (location = 0) out vec4 o_color;

#define FSR_RCAS_F 1
// The edge's neighbours clamped in (an out-of-range fetch reads black).
FfxFloat32x4 FsrRcasLoadF(FfxInt32x2 p) { return texelFetch(r_input, clamp(p, ivec2(0), textureSize(r_input, 0) - 1), 0); }
void FsrRcasInputF(inout FfxFloat32 r, inout FfxFloat32 g, inout FfxFloat32 b) {}

#include "fsr1/ffx_fsr1.h"

void main()
{
    FfxFloat32 r, g, b;
    FsrRcasF(r, g, b, FfxUInt32x2(gl_FragCoord.xy), cb.con);
    o_color = vec4(r, g, b, 1.0);
}
