// Ours (MIT, as the SDK): FSR 1's EASU as a full-screen fragment pass, one output pixel per fragment.
#version 450
#extension GL_GOOGLE_include_directive : require

#include "ffx_core.h"

layout (set = 0, binding = 0) uniform texture2D r_input;
layout (set = 0, binding = 1) uniform sampler s_linear;
layout (set = 0, binding = 2, std140) uniform cbEasu { uvec4 con0; uvec4 con1; uvec4 con2; uvec4 con3; } cb;
layout (location = 0) out vec4 o_color;

#define FFX_FSR_EASU_FLOAT 1
FfxFloat32x4 FsrEasuRF(FfxFloat32x2 p) { return textureGather(sampler2D(r_input, s_linear), p, 0); }
FfxFloat32x4 FsrEasuGF(FfxFloat32x2 p) { return textureGather(sampler2D(r_input, s_linear), p, 1); }
FfxFloat32x4 FsrEasuBF(FfxFloat32x2 p) { return textureGather(sampler2D(r_input, s_linear), p, 2); }

#include "fsr1/ffx_fsr1.h"

void main()
{
    FfxFloat32x3 c;
    ffxFsrEasuFloat(c, FfxUInt32x2(gl_FragCoord.xy), cb.con0, cb.con1, cb.con2, cb.con3);
    o_color = vec4(c, 1.0);
}
