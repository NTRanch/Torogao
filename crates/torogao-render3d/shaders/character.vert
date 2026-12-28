#version 460
// Character vertex shader: vertex pulling over storage
// buffers, morph + skin in the shared chunk. One draw per
// mesh; gl_VertexIndex is the post-index vertex id.

layout(std140, set = 0, binding = 0) uniform Uniforms {
    mat4 view_proj;
    mat4 light_view_proj;
    vec4 sun;        // xyz: direction to light, w: energy
    vec4 fill;       // xyz: direction to light, w: energy
    vec4 world;      // xyz: ambient colour
    vec4 camera_pos; // xyz
    // The toon + light-group + C-3 extensions, declared
    // in full so the bake gate (bake0.x) is readable in
    // the vertex stage; the buffer always carries the
    // full block (see character.frag).
    mat4 view;
    vec4 toon0;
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
    // The fields past bake0 (local lights, cel rows)
    // are declared in character.frag's full block; this
    // stage declares through the jiggle extension
    // (V3), appended last in the block: x: stage
    // active (0/1), yzw: reserved.
    vec4 local_pos[16];
    vec4 local_col[16];
    vec4 local_dir[16];
    vec4 local_misc[16];
    vec4 local_meta;
    vec4 cel0;
    vec4 cel1;
    vec4 cel2;
    vec4 cel3;
    vec4 jiggle0; // x: stage active (0/1)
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
layout(std430, set = 0, binding = 5) readonly buffer Color1 {
    vec4 in_color1[];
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
// Gap-fix channels (2026-11-26). Binding 23: planar UV
// (GAP-4) — xy = TEXCOORD_2, z = 1 when the mesh carried
// TEXCOORD_2, else 0 (the whole buffer is zeros then).
layout(std430, set = 0, binding = 23) readonly buffer PlanarUv {
    vec4 in_planar[];
};
// Binding 24: shading (toon) normal (GAP-8) — xyz =
// TEXCOORD_3 direction in bind space, w = 1 when the
// mesh carried TEXCOORD_3, else 0.
layout(std430, set = 0, binding = 24) readonly buffer ToonNormals {
    vec4 in_toon_nrm[];
};
// Binding 26: per-vertex contact occlusion (review
// item B1), written by the ray-query AO pass
// (contact_ao.comp) before the draw that consumes it;
// all zeros until a pass runs (the neutral state —
// the fragment side multiplies by exactly 1.0 while
// the AO block is disabled anyway).
layout(std430, set = 0, binding = 26) readonly buffer AoOcclusion {
    float in_ao_occlusion[];
};
layout(std430, set = 0, binding = 16) readonly buffer OutlineData {
    vec4 in_outline[];
};
// The C-3 control rows (spec: src/bakeset.rs).
layout(std430, set = 0, binding = 38) readonly buffer Control {
    vec4 in_control[];
};
// Binding 39: the jiggle stage's displaced positions
// (V3), written by the jiggle.comp dispatch before the
// draw; read only when u.jiggle0.x = 1 (the scene packs
// jiggle data), so pre-stage frames stay bit-identical.
layout(std430, set = 0, binding = 39) readonly buffer JigglePositions {
    vec4 in_jiggle_positions[];
};

layout(push_constant) uniform Push {
    vec4 base_color;
    float roughness;
    float metallic;
    // Alpha-overlay pass flag (1 = this mesh's material
    // is blend class); consumed by the fragment stage,
    // declared here so both stages share one block.
    float overlay;
    float _push_pad;
} push;

#include "skin.glsl"

layout(location = 0) out vec3 v_albedo;
layout(location = 1) out vec3 v_normal;
layout(location = 2) out vec3 v_world_pos;
layout(location = 3) out vec4 v_color1;
layout(location = 4) out vec4 v_uvs;
layout(location = 5) out vec3 v_planar;
layout(location = 6) out vec4 v_toon_normal;
// Contact occlusion (B1), interpolated to the
// fragment side like every other per-vertex channel.
layout(location = 7) out float v_ao_occ;
layout(location = 8) out vec4 v_control;

void main() {
    uint v = uint(gl_VertexIndex);
    vec3 pos;
    vec3 nrm;
    skin_vertex(v, pos, nrm);
    // Jiggle stage (V3): the dispatch's displaced
    // position replaces the skinned one when the stage
    // is active. The stage is a pure translation, so
    // the skinned normal stands unchanged.
    if (u.jiggle0.x > 0.5) {
        pos = in_jiggle_positions[v].xyz;
    }
    v_ao_occ = in_ao_occlusion[v];
    v_planar = in_planar[v].xyz;
    // The shading normal skins by the same joint weights
    // as the geometric normal but takes NO morph deltas:
    // it is authored as a finished direction field, and
    // morphing it would double-apply the shape work.
    vec4 tn = in_toon_nrm[v];
    if (tn.w > 0.5) {
        uvec4 joints = in_joints[v];
        vec4 weights = in_weights[v];
        vec3 acc = vec3(0.0);
        for (int slot = 0; slot < 4; slot++) {
            float w = weights[slot];
            if (w == 0.0) {
                continue;
            }
            acc += w * (mat3(in_joint_matrices[joints[slot]]) * tn.xyz);
        }
        float len = length(acc);
        v_toon_normal = vec4(len > 1e-8 ? acc / len : nrm, 1.0);
    } else {
        v_toon_normal = vec4(0.0, 0.0, 0.0, 0.0);
    }
    // The C-3 control row rides along for the fragment
    // terms; its B channel (the smooth-normal blend)
    // applies here, where both normal sets are at hand:
    // the outline (smooth) normal is skinned by the same
    // joint weights, exactly as the outline pass skins
    // it (morph deltas do not bend it, the same declared
    // v1 limitation). Neutral rows carry B = 0, so
    // control-less meshes are untouched even gated on.
    vec4 ctrl = in_control[v];
    v_control = ctrl;
    if (u.bake0.x > 0.5 && ctrl.z > 0.0) {
        vec3 onrm = vec3(0.0);
        uvec4 joints = in_joints[v];
        vec4 w = in_weights[v];
        for (int i = 0; i < 4; i++) {
            onrm += w[i] * (mat3(in_joint_matrices[joints[i]]) * in_outline[v].xyz);
        }
        float nl = length(onrm);
        onrm = nl > 1e-8 ? onrm / nl : nrm;
        nrm = normalize(mix(nrm, onrm, ctrl.z));
    }
    // xy: TEXCOORD_0 (face SDF space); zw: TEXCOORD_1
    // (packed-lightmap space). Consumed by the toon
    // model only; the legacy path ignores them.
    v_uvs = in_uv[v];
    // Binding 4 carries the mesh's PAINT set: COLOR_1
    // when the mesh has one, else COLOR_0 (the backend
    // packs it so; measured on Prima, COLOR_0 is constant
    // white and COLOR_1 is the paint). push.base_color is
    // the material factor, or white when the paint came
    // from COLOR_1 (the factor is baked into that paint).
    v_albedo = in_color0[v].rgb * push.base_color.rgb;
    v_normal = nrm;
    v_world_pos = pos;
    // The non-paint colour set, carried for evidence and
    // future shading terms; not consumed in rung 1.
    v_color1 = in_color1[v];
    gl_Position = u.view_proj * vec4(pos, 1.0);
}
