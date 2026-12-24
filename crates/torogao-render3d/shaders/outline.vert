#version 460
// Inverted-hull outline pass (Amendment A4): the skinned
// vertex is displaced along the smoothed outline normal
// (the second normal set) by the per-vertex width carried
// in COLOR_0 alpha, scaled by the scene's outline width.
// The C-3 bake-set extends the width stack with its
// outline-width texture and the control row's R channel
// (gated on bake0.x; spec: src/bakeset.rs).
// Paired with a front-face-culling raster state, only the
// hull's far side rasterizes, ringing the silhouette.
// The fragment side is a flat darkened paint colour.

layout(std140, set = 0, binding = 0) uniform Uniforms {
    mat4 view_proj;
    mat4 light_view_proj;
    vec4 sun;
    vec4 fill;
    vec4 world;
    vec4 camera_pos;
    mat4 view;
    vec4 toon0; // z: outline width (m)
    vec4 toon1;
    vec4 head_forward;
    vec4 head_right;
    uvec4 reception[4];
    vec4 light_groups;
    // The intervening fields of the full block
    // (character.frag’s order) are declared here
    // too, so bake0 lands at its true offset; this
    // stage reads only bake0 of them.
    vec4 toon2; // xyz: shadow tint colour (GAP-6),
                // w: shadow tint factor
    vec4 toon3; // x: exposure, y: world saturation,
                // z: world value, w: value enhance (GAP-7)
    vec4 toon4; // xyz: blush colour, w: blush strength
                // (GAP-9)
    vec4 toon5; // xyz: lip colour, w: lip strength
                // (GAP-9)
    vec4 toon6; // x: nose strength (GAP-9), y: band
                // frequency, z: band mix, w: band offset
                // (GAP-4)
    vec4 toon7; // x: band window lo, y: band window hi,
                // z: band view dependence (GAP-4),
                // w: reserved
    // Skin material extension (Vulkan shader assets
    // V1), appended after the gap-fix fields; layout
    // table in skin.rs (SkinSettings::uniforms).
    vec4 skin0; // x: enabled, y: arousal, z: wetness,
                // w: SSS wrap amount
    vec4 skin1; // x: transmission strength,
                // y: transmission distortion,
                // z: transmission power,
                // w: thickness constant
    vec4 skin2; // xyz: transmission tint (linear),
                // w: thickness source (0 constant,
                // 1 map)
    vec4 skin3; // x: flush strength, y: flush body
                // weight, z: flush specular scale,
                // w: wet specular boost
    vec4 skin4; // xyz: flush colour (linear),
                // w: wet albedo darkening
    vec4 skin5; // xyz: drip direction (world, unit),
                // w: drip strength
    // Surface states (V2, 2026-12-01), appended after
    // the V1 skin extension: prefix-declaring shaders
    // (set, depth, outline) stay legal, as with every
    // extension above.
    vec4 surf0; // x: wetness (0..1), y: wet waterline
                // (world Y, m), z: wet band softness
                // (m), w: wet transmission strength
    vec4 surf1; // x: goosebumps amount (0..1),
                // y: goosebumps scale (cells/m),
                // z: aniso sheen strength, w: aniso
                // highlight shift
    vec4 surf2; // xyz: emissive colour, w: emissive
                // intensity
    vec4 surf3; // x: emissive pulse amplitude,
                // y: emissive pulse frequency (Hz),
                // z: emissive pulse phase (cycles),
                // w: emissive material ID (-1 = none)
    vec4 surf4; // x: scene time (s, render data),
                // y: aniso exponent scale, z: wet
                // spec exponent scale, w: reserved
    // Contact-AO extension (review item B1), appended
    // after the V2 surface fields; layout table in
    // contactao.rs (AoSettings::uniforms). Radius and
    // bias ride along for debug surfaces; the shade
    // side reads x/y only.
    vec4 ao0;   // x: enabled (0/1), y: strength,
                // z: radius (m), w: bias (m)
    vec4 bake0; // x: bake-set gate (1 = bake-set bound)
    // The remaining fields of the full block
    // (character.frag's order), declared so cel0/cel3
    // land at their true offsets; this stage reads
    // only the cel rows of them.
    vec4 local_pos[16];
    vec4 local_col[16];
    vec4 local_dir[16];
    vec4 local_misc[16];
    vec4 local_meta;
    // Cel extension (SK-0702 law, 2026-12-24); layout
    // table in cel.rs (CelSpec::uniforms).
    vec4 cel0; // x: enabled, y: gain, z: steps,
               // w: spec threshold
    vec4 cel1; // xyz: thresholds t1..t3, w: outline
               // ink factor
    vec4 cel2; // xyz: ratios mid/shadow/deep,
               // w: shadow hue shift (degrees)
    vec4 cel3; // xyz: outline ink colour (linear),
               // w: reserved
} u;

layout(std430, set = 0, binding = 1) readonly buffer JointMatrices {
    mat4 in_joint_matrices[];
};
layout(std430, set = 0, binding = 2) readonly buffer Positions {
    vec4 in_positions[];
};
layout(std430, set = 0, binding = 3) readonly buffer Normals {
    vec4 in_normals[];
};
layout(std430, set = 0, binding = 4) readonly buffer Color0 {
    vec4 in_color0[];
};
layout(std430, set = 0, binding = 6) readonly buffer Joints {
    uvec4 in_joints[];
};
layout(std430, set = 0, binding = 7) readonly buffer Weights {
    vec4 in_weights[];
};
layout(std430, set = 0, binding = 8) readonly buffer MorphRanges {
    uvec2 in_ranges[];
};
layout(std430, set = 0, binding = 9) readonly buffer MorphDpos {
    vec4 in_entry_dpos[];
};
layout(std430, set = 0, binding = 10) readonly buffer MorphDnrm {
    vec4 in_entry_dnrm[];
};
layout(std430, set = 0, binding = 11) readonly buffer MorphTarget {
    uint in_entry_target[];
};
layout(std430, set = 0, binding = 12) readonly buffer MorphWeights {
    float in_morph_weights[];
};
layout(std430, set = 0, binding = 15) readonly buffer Uvs {
    vec4 in_uv[];
};
layout(std430, set = 0, binding = 16) readonly buffer OutlineData {
    vec4 in_outline[];
};
// The C-3 control rows and the bake-set's outline-width
// texture: the width stack is scene setting x A4
// COLOR_0 alpha x outline-width texel x control R, the
// last two factors gated on bake0.x (spec:
// src/bakeset.rs). Vertex-stage texture reads use LOD 0
// explicitly.
layout(std430, set = 0, binding = 38) readonly buffer Control {
    vec4 in_control[];
};
layout(set = 0, binding = 37) uniform sampler2D bake_outline_width;

#include "skin.glsl"

layout(location = 0) out vec3 v_color;

void main() {
    uint v = uint(gl_VertexIndex);
    vec3 pos;
    vec3 nrm;
    skin_vertex(v, pos, nrm);
    vec4 od = in_outline[v];
    // Skin the outline normal by the same joint weights
    // (rotation only; morph deltas do not bend the hull
    // direction in v1).
    vec3 onrm = vec3(0.0);
    uvec4 joints = in_joints[v];
    vec4 w = in_weights[v];
    for (int i = 0; i < 4; i++) {
        onrm += w[i] * (mat3(in_joint_matrices[joints[i]]) * od.xyz);
    }
    float nl = length(onrm);
    onrm = nl > 1e-8 ? onrm / nl : nrm;
    float bake_scale = mix(
        1.0,
        textureLod(bake_outline_width, in_uv[v].xy, 0.0).r * in_control[v].r,
        u.bake0.x
    );
    vec3 displaced = pos + onrm * (od.w * u.toon0.z * bake_scale);
    // Cel mode takes the spec's ONE flat ink colour
    // (cel3), so the figure's outline is a single
    // value in the census; non-cel scenes keep the
    // A4 darkened paint (x 0.22).
    v_color = u.cel0.x > 0.5 ? u.cel3.rgb : in_color0[v].rgb * 0.22;
    gl_Position = u.view_proj * vec4(displaced, 1.0);
}
