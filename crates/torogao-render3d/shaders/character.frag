#version 460
// Character fragment shader: two shading models behind
// one pipeline. The legacy model (half-Lambert wrap +
// single GGX lobe, R5) renders when the scene carries no
// toon data; the toon model (gap G1, Amendment A3) renders
// when it does. Both share the sun shadow map (3x3 PCF,
// manual compare — hardware comparison samplers vary
// across vendors and this frame must be deterministic on
// a fixed adapter) and the display transform.

layout(std140, set = 0, binding = 0) uniform Uniforms {
    mat4 view_proj;
    mat4 light_view_proj;
    vec4 sun;
    vec4 fill;
    vec4 world;
    vec4 camera_pos;
    // Toon extension (gap G1). Shaders that predate the
    // extension (set, depth) declare only the prefix
    // above; the buffer always carries the full block.
    mat4 view;
    vec4 toon0; // x: toon enabled, y: warm_cool,
                // z: outline width (m), w: rim strength
    vec4 toon1; // x: head joint index (-1 = face branch
                // off), y: SDF softness, z: Family B
                // albedo-texture flag, w: output mode
                // (0 = display, 1 = linear pass)
    vec4 head_forward; // xyz: head-local forward axis
    vec4 head_right;   // xyz: head-local right axis
    // Light-group reception (v2), appended after the
    // v1 block: per material class (id 0..15, four
    // classes per vec4), the bitmask of light groups
    // the class receives (bit g set = receives g).
    uvec4 reception[4];
    vec4 light_groups; // x: sun's group, y: fill's
                       // group (ambient is group 0)
    // Gap-fix extension (2026-11-26), appended after the
    // v2 reception fields at the gapfix landing
    // (composition order ruled 2026-11-30: main's fields
    // first, identically in vulkan.rs); prefix-declaring
    // shaders stay legal.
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
    // C-3 bake-set extension, appended after the
    // light-group block: x: bake-set gate (1 = the scene
    // carries a character bake-set; the bake samplers
    // below then hold its textures, otherwise the spec's
    // defaults, which are never sampled — the gate is
    // what keeps pre-C-3 frames bit-identical).
    vec4 bake0;
    // Local-light extension (scene-3d/1 Phase 1),
    // appended after the C-3 bake fields, identically in
    // vulkan.rs; layout table there. One row per local
    // light (bound 16): pos = xyz position + w range;
    // col = rgb colour + w energy; dir = xyz spot travel
    // direction + w cos(outer); misc = x cos(inner),
    // y kind (0 point, 1 spot), z group; meta.x = count.
    vec4 local_pos[16];
    vec4 local_col[16];
    vec4 local_dir[16];
    vec4 local_misc[16];
    vec4 local_meta;
    // Cel extension (SK-0702 law, 2026-12-24), appended
    // after the local-light fields, identically in
    // vulkan.rs; layout table in cel.rs
    // (CelSpec::uniforms). Prefix-declaring shaders
    // stay legal, as with every extension above.
    vec4 cel0; // x: enabled, y: gain, z: steps,
               // w: spec threshold
    vec4 cel1; // xyz: thresholds t1..t3, w: outline
               // ink factor
    vec4 cel2; // xyz: ratios mid/shadow/deep,
               // w: shadow hue shift (degrees)
    vec4 cel3; // xyz: outline ink colour (linear),
               // w: reserved
    // Jiggle extension (V3), appended after the cel
    // fields, identically in vulkan.rs and
    // character.vert: x: stage active (0/1) — the
    // vertex stage reads the jiggle dispatch's
    // displaced positions; yzw: reserved. Declared
    // here so this block stays the full block of
    // record; the fragment stage reads no jiggle term.
    vec4 jiggle0;
    // Toon-layer rung 1 extension (2026-11-27). Appended
    // after the gap-fix fields; prefix-declaring shaders
    // stay legal.
    vec4 toon8; // x: eye specular scale, y: tear glint
                // strength, z: body-skin flush strength,
                // w: skin specular scale (expression
                // system)
    vec4 toon9; // x: blush spread, yzw: flush colour
                // (expression system)
} u;
layout(set = 0, binding = 13) uniform sampler2D shadow_map;
// The joint matrices ride along in the fragment stage:
// the face branch needs the head joint's world rotation.
layout(std430, set = 0, binding = 1) readonly buffer JointMatrices {
    mat4 in_joint_matrices[];
};
layout(set = 0, binding = 14) uniform sampler2D toon_packed;
layout(set = 0, binding = 17) uniform sampler2D toon_ramp_tex;
layout(set = 0, binding = 18) uniform sampler2D toon_face;
layout(set = 0, binding = 19) uniform sampler2D toon_sphere;
// The packed texture again through a NEAREST sampler:
// the material ID channel must never blend.
layout(set = 0, binding = 20) uniform sampler2D toon_packed_id;
// Family B: the scene's shared base-colour texture (the
// character's atlas), sampled in TEXCOORD_0 space. Bound
// always; sampled only when toon1.z flags it present.
layout(set = 0, binding = 21) uniform sampler2D albedo_tex;
// The per-ID parameter table (GAP-1/2/3/5 + hair
// highlight colour), fetched by texelFetch in toon.glsl.
layout(set = 0, binding = 22) uniform sampler2D toon_params_tex;
// Skin thickness map (V1): UV1 space, R = thickness.
// Bound always; sampled only when skin2.w selects the
// map source.
layout(set = 0, binding = 25) uniform sampler2D skin_thickness_tex;
// The C-3 character bake-set (bindings in BakeSlot::ALL
// order; see bakeset.glsl). Bound always — the resolved
// set when the scene carries one, the spec's 1x1
// defaults otherwise — and sampled only under the
// bake0.x gate.
layout(set = 0, binding = 27) uniform sampler2D bake_diffuse;
layout(set = 0, binding = 28) uniform sampler2D bake_normal;
layout(set = 0, binding = 29) uniform sampler2D bake_shadow_tint;
layout(set = 0, binding = 30) uniform sampler2D bake_shadow_color;
layout(set = 0, binding = 31) uniform sampler2D bake_pattern;
layout(set = 0, binding = 32) uniform sampler2D bake_gloss;
layout(set = 0, binding = 33) uniform sampler2D bake_gloss_mask;
layout(set = 0, binding = 34) uniform sampler2D bake_self_lit;
layout(set = 0, binding = 35) uniform sampler2D bake_reflection;
layout(set = 0, binding = 36) uniform sampler2D bake_reflection_mask;
layout(set = 0, binding = 37) uniform sampler2D bake_outline_width;

layout(push_constant) uniform Push {
    vec4 base_color;
    float roughness;
    float metallic;
    // Alpha-overlay pass flag (1 = blend class): the
    // fragment's alpha leaves with the framebuffer blend
    // instead of the opaque 1.0.
    float overlay;
    float _push_pad;
} push;

#include "shade.glsl"
#include "toon.glsl"
#include "cel.glsl"
#include "skinfx.glsl"
#include "bakeset.glsl"
#include "locallights.glsl"

layout(location = 0) in vec3 v_albedo;
layout(location = 1) in vec3 v_normal;
layout(location = 2) in vec3 v_world_pos;
layout(location = 3) in vec4 v_color1;
layout(location = 4) in vec4 v_uvs;
// GAP-4/GAP-8 channels: xy = planar UV (TEXCOORD_2),
// z = planar present flag.
layout(location = 5) in vec3 v_planar;
// xyz = skinned shading (toon) normal, w = present flag.
layout(location = 6) in vec4 v_toon_normal;
// Contact occlusion (B1): per-vertex ray-query
// occlusion from binding 26, interpolated.
layout(location = 7) in float v_ao_occ;
// The C-3 control row (vertex stage already applied
// its B channel to v_normal; the fragment terms read
// G and A here).
layout(location = 8) in vec4 v_control;

layout(location = 0) out vec4 out_colour;

// The contact-AO ambient multiplier: exactly 1.0
// while the block is disabled (ao0.x = 0), whatever
// the varying carries — the disabled frame is
// bit-identical to the pre-extension render.
float ao_factor() {
    return mix(1.0, clamp(1.0 - u.ao0.y * v_ao_occ, 0.0, 1.0), u.ao0.x);
}

float shadow_factor(vec3 world_pos, vec3 n) {
    // Normal-offset bias (0.5 cm) plus a small constant
    // depth bias; both are rung-1 tuned constants.
    vec3 p = world_pos + n * 0.005;
    vec4 lp = u.light_view_proj * vec4(p, 1.0);
    vec3 proj = lp.xyz / lp.w;
    vec2 uv = proj.xy * 0.5 + 0.5;
    if (uv.x < 0.0 || uv.x > 1.0 || uv.y < 0.0 || uv.y > 1.0 || proj.z > 1.0) {
        return 1.0;
    }
    vec2 texel = 1.0 / vec2(textureSize(shadow_map, 0));
    float lit = 0.0;
    for (int x = -1; x <= 1; x++) {
        for (int y = -1; y <= 1; y++) {
            float depth = texture(shadow_map, uv + vec2(x, y) * texel).r;
            lit += (proj.z - 0.0008 <= depth) ? 1.0 : 0.0;
        }
    }
    return lit / 9.0;
}

// Strand direction for the anisotropic sheen (V2):
// the world-space direction of increasing planar
// along-length coordinate (TEXCOORD_2) when the mesh
// carries it — the surface gradient of that
// coordinate, by the unparametrized-surface
// construction. Meshes without TEXCOORD_2 take the
// stated fallback below: gravity-aligned strands.
vec3 surf_strand_direction(vec3 n_geom) {
    if (v_planar.z > 0.5) {
        vec3 qx = dFdx(v_world_pos);
        vec3 qy = dFdy(v_world_pos);
        float sx = dFdx(v_planar.y);
        float sy = dFdy(v_planar.y);
        vec3 g = cross(qy, n_geom) * sx + cross(n_geom, qx) * sy;
        float len = length(g);
        if (len > 1e-8) {
            return g / len;
        }
    }
    // Fallback convention: gravity-aligned strands —
    // world down projected onto the tangent plane.
    // (The first version crossed the normal with the
    // up axis, which lays strands horizontal on
    // front-facing hair; the measured sheen response
    // was ~5e-6 mean luminance, a lobe that almost
    // never aligns. The projection keeps strands
    // vertical on the face of the hair mass, where
    // hair actually runs.) Degenerate at the crown,
    // where down is parallel to the normal: cross
    // with the x axis there.
    vec3 d = vec3(0.0, -1.0, 0.0);
    vec3 t = d - n_geom * dot(d, n_geom);
    if (dot(t, t) < 1e-6) {
        t = cross(n_geom, vec3(1.0, 0.0, 0.0));
    }
    return normalize(t);
}

// The cel model (SK-0702 law; cel.glsl carries the
// pure functions, cel.rs the spec contract). Entered
// only when cel0.x gates it on; with the gate off this
// function is never called and the frame is the
// pre-cel frame bit-for-bit. SSS is excluded by
// construction: the branch returns before the toon
// path's SSS zone, skin transmission, and wet-sheen
// terms, and the spec carries no SSS term at all. The
// face-SDF branch is likewise bypassed: every class
// reads the one normalised diffuse term.
vec3 shade_cel(vec3 albedo, vec3 n, vec3 v, float shadow,
               ToonSample ts, ToonParams prm) {
    // The raw diffuse factor: the law's un-normalised
    // term (the Blender rig's Shader-to-RGB diffuse),
    // with the packed AO as its authored multiplier.
    float raw = max(dot(n, u.sun.xyz), 0.0) * ts.ao;
    // Hard shadow: the PCF factor hardens at 0.5, so a
    // shadowed pixel takes the deep band, never an
    // intermediate scale.
    float shadow_hard = step(0.5, shadow);
    float u_norm = clamp(raw * u.cel0.y, 0.0, 1.0) * shadow_hard;
    float band = cel_quantise(u_norm, u.cel0.z, u.cel1.xyz);
    vec3 band_col = cel_band_colour(albedo, band, u.cel0.z,
                                    u.cel2.xyz, u.cel2.w);
    // One light scale for every band: the sun energy
    // plus the world floor (ambient is a floor only,
    // never a second light). A single uniform scale
    // keeps the band colours the only values the
    // subject can take.
    float floor_avg = (u.world.r + u.world.g + u.world.b) / 3.0;
    float light_scale = u.sun.w + floor_avg;
    vec3 col = band_col * light_scale;
    // Banded specular: the Blinn lobe hardened at the
    // spec threshold, gated by the packed spec mask
    // (mask 0 = specular absent, the law's other
    // lawful state).
    vec3 h = normalize(u.sun.xyz + v);
    float lobe = pow(max(dot(n, h), 0.0), prm.spec_exponent);
    float spec = cel_spec_band(lobe, u.cel0.w) * ts.spec;
    vec3 spec_tint = mix(vec3(1.0), albedo,
                         clamp(ts.metal + prm.spec_tint * (1.0 - ts.metal),
                               0.0, 1.0));
    col += spec_tint * (spec * u.sun.w * shadow_hard);
    // Rim: one flat band of the per-ID rim colour at
    // the master strength (toon0.w, the toon model's
    // existing rim channel).
    float rim = cel_rim_band(dot(n, v), prm.rim_size);
    col += prm.rim_color * (rim * u.toon0.w * u.sun.w * shadow_hard);
    return col;
}

// The toon model (toon.glsl carries the shared math).
// The face SDF governs the SUN term and, per the Phase 1
// render contract (2026-11-30), the face FILL term too:
// the reference node graph addresses both ramp lookups
// with the one lit field (u_sun = u_fill = lit). The
// pre-contract engine ramped the face fill by its own
// NdotL - the G1 gap-5 divergence, now closed. Non-face
// IDs keep the NdotL fill ramp on both sides.
// `n_geom` is the mesh normal (shadow bias, sheen view
// transform); `n` is the shading normal — the authored
// toon normal when the mesh carries one (GAP-8).
vec3 shade_toon(vec3 albedo, vec3 n_geom, vec3 n, vec3 v, float shadow,
                bool front_facing) {
    vec4 packed_linear = texture(toon_packed, v_uvs.zw);
    float id_alpha = texture(toon_packed_id, v_uvs.zw).a;
    ToonSample ts = toon_decode(packed_linear, id_alpha);
    // The C-3 bake-set layer (spec: src/bakeset.rs). All
    // of it is gated: with no bake-set in the scene the
    // terms below are skipped whole and the frame is the
    // pre-C-3 frame bit-for-bit. The bake set samples in
    // TEXCOORD_0 (the authoring space).
    bool bake_on = u.bake0.x > 0.5;
    BakeControl bc = bake_decode(v_control);
    vec2 buv = v_uvs.xy;
    if (bake_on) {
        // The authored albedo layer and the printed
        // pattern multiply the paint, like every other
        // albedo factor in this shader.
        albedo *= texture(bake_diffuse, buv).rgb;
        albedo *= texture(bake_pattern, buv).rgb;
        // The authored normal map perturbs the shading
        // normal (its B-channel control blend already
        // ran in the vertex stage).
        vec3 tn = texture(bake_normal, buv).rgb * 2.0 - 1.0;
        n = bake_apply_normal(n, v_world_pos, buv, tn);
    }
    ToonParams prm = toon_params(toon_params_tex, ts.id);
    if (!front_facing) {
        // Back faces take the per-ID back colour as
        // their albedo; every ramp/spec/rim term below
        // then applies over it (GAP-5).
        albedo = prm.back_color;
    }
    if (ts.id == 0) {
        // Body-skin flush (rung 1): the flush colour
        // mixes into the body skin ID's albedo only.
        // The face plate (ID 1) flushes through the
        // blush route below instead, so face flush and
        // body flush never move together by default.
        albedo = mix(albedo, u.toon9.yzw,
                     u.toon8.z * TOON_FLUSH_MAX_MIX);
    }
    if (u.cel0.x > 0.5) {
        // Cel mode (SK-0702 law): the quantised-band
        // branch. It returns here, before the bake,
        // skin, SSS, ramp, and local-light terms
        // below, so a cel scene shades by the law
        // alone; with cel0.x = 0 this branch never
        // runs and the path below is untouched.
        return shade_cel(albedo, n, v, shadow, ts, prm);
    }
    // Skin material extension (V1): the dynamic block
    // applies to the skin classes only (0 body skin,
    // 1 face); every other class renders untouched,
    // and at the neutral block every term below is an
    // exact identity (skinfx.glsl carries the proof
    // obligations; the proving gate measures them).
    bool skin_class = ts.id == 0 || ts.id == 1;
    bool skin_on = u.skin0.x > 0.5 && skin_class;
    float face_blush = 0.0;
    float flush_mask = 0.0;
    // Surface states (V2): wet cloth. The factor is
    // zero for the face and hair classes and wherever
    // the waterline mask closes; every use mixes from
    // the pre-V2 value by this factor, so wetness 0
    // (or a dry region) is bit-identical.
    float wetf = 0.0;
    if (u.surf0.x > 0.0 && ts.id != 1 && ts.id != 2) {
        wetf = surf_wet_factor(v_world_pos.y, u.surf0.x, u.surf0.y,
                              u.surf0.z);
    }
    // Wet cloth darkens (saturated fabric albedo).
    albedo *= mix(1.0, 0.45, wetf);
    // Wet cloth's specular tightens and strengthens:
    // the per-ID exponent and mask, wet-scaled.
    float spec_exp = prm.spec_exponent * mix(1.0, u.surf4.z, wetf);
    float spec_mask = ts.spec * mix(1.0, 1.6, wetf);
    // Goosebumps (V2): procedural micro-normal detail
    // over skin and cloth — never the hair class, whose
    // normal field is the sheen's input. Guarded, so
    // amount 0 leaves the shading normal untouched.
    if (u.surf1.x > 0.0 && ts.id != 2) {
        n = surf_goosebump_normal(n, v_world_pos, u.surf1.x,
                                  u.surf1.y);
    }
    float ndl_sun = dot(n, u.sun.xyz);
    float ramp_u = ndl_sun * 0.5 + 0.5;
    if (ts.id == 1) {
        // Face: painted SDF by head-relative light angle.
        // The light's horizontal direction against the
        // head basis sets a sweep threshold; the side of
        // the light mirrors the SDF sample.
        vec3 hf = u.head_forward.xyz;
        vec3 hr = u.head_right.xyz;
        if (u.toon1.x >= 0.0) {
            mat4 jm = in_joint_matrices[int(u.toon1.x + 0.5)];
            hf = normalize((jm * vec4(hf, 0.0)).xyz);
            hr = normalize((jm * vec4(hr, 0.0)).xyz);
        }
        vec2 fuv = v_uvs.xy;
        if (dot(hr.xz, u.sun.xyz.xz) <= 0.0) {
            fuv.x = 1.0 - fuv.x;
        }
        vec4 sdf = texture(toon_face, fuv);
        face_blush = sdf.g;
        float fdotl = dot(hf.xz, u.sun.xyz.xz);
        float sweep = 1.0 - (fdotl * 0.5 + 0.5);
        ramp_u = toon_face_lit(sdf.r, sweep, u.toon1.y);
        // Face tint set: ToonData settings since the
        // gap-fix round (GAP-9), values unchanged. The
        // blush mask is gained by the rung-1 spread
        // remap first: 2^(2*spread-1), the identity at
        // spread 0.5, so low spread keeps only the
        // strongest painted blush (cheek-local) and
        // high spread lifts the faint mask (nose/ears).
        float blush_mask = clamp(
            sdf.g * pow(2.0, u.toon9.x * 2.0 - 1.0), 0.0, 1.0);
        albedo = mix(albedo, u.toon4.xyz, blush_mask * u.toon4.w);
        albedo *= 1.0 - sdf.b * u.toon6.x;
        albedo = mix(albedo, u.toon5.xyz, sdf.a * u.toon5.w);
    }
    if (skin_on) {
        // Arousal flush: the face flushes through its
        // painted blush mask (captured above); body
        // skin through the authored constant weight
        // (skin3.y — chest/ears read it as authored).
        flush_mask = ts.id == 1 ? face_blush : u.skin3.y;
        albedo = mix(albedo, u.skin4.xyz,
                     flush_mask * u.skin0.y * u.skin3.x);
        // Wet darkening under the sheen: albedo scales
        // down as wetness rises (identity at 0).
        albedo *= 1.0 - u.skin4.w * u.skin0.z;
        if (ts.id == 0) {
            // SSS wrap, body skin only: the face's wrap
            // is authored in its painted SDF, which
            // already set ramp_u above.
            ramp_u = skin_wrap_u(ndl_sun, u.skin0.w);
        }
    }
    // The control row's G channel pivots the ramp
    // coordinate (the self-shadow threshold), and the
    // shadow side of the pivoted coordinate drives the
    // two authored shadow inputs: the tint multiplies
    // the albedo as the shadow side claims the pixel,
    // the shadow colour replaces the lit colour there
    // (applied after the lit terms, below).
    float shadow_side = 0.0;
    if (bake_on) {
        ramp_u = bake_shadow_pivot(ramp_u, bc.shadow_threshold);
        shadow_side = 1.0 - ramp_u;
        albedo *= mix(vec3(1.0), texture(bake_shadow_tint, buv).rgb, shadow_side);
    }
    // Light-group reception (v2): this pixel's material
    // class may refuse a group; a refused group
    // contributes exactly zero to this class, here in
    // the display render and in every contribution
    // pass alike. The default table (all bits set)
    // leaves every factor 1.0.
    uint recv_mask = u.reception[ts.id >> 2][ts.id & 3];
    float recv_ambient = float(recv_mask & 1u);
    float recv_sun = float((recv_mask >> uint(u.light_groups.x + 0.5)) & 1u);
    float recv_fill = float((recv_mask >> uint(u.light_groups.y + 0.5)) & 1u);
    vec3 ramp_sun = toon_ramp(toon_ramp_tex, ramp_u, ts.id, u.toon0.y);
    float fill_u = dot(n, u.fill.xyz) * 0.5 + 0.5;
    if (ts.id == 1) {
        // Face fill reads the SDF lit value (contract
        // text above), not its own NdotL.
        fill_u = ramp_u;
    }
    vec3 ramp_fill = toon_ramp(toon_ramp_tex, fill_u, ts.id, u.toon0.y);
    // The calibrated world colour (GAP-7): every
    // material consumes the same rebalanced ambient.
    // It replaces main's raw world term one-for-one and
    // takes that term's mask, recv_ambient.
    vec3 world_c = toon_world_calibrate(u.world.rgb, u.toon3.y, u.toon3.z,
                                         u.toon3.w);
    vec3 col = albedo * world_c * ts.ao * recv_ambient * ao_factor();
    col += albedo * ramp_sun * (u.sun.w * shadow * ts.ao) * recv_sun;
    col += albedo * ramp_fill * (u.fill.w * ts.ao) * recv_fill;
    // SSS transition band (GAP-1): the per-ID tint in
    // the ramp's transition zone, sun term only — it
    // takes the sun term's mask, recv_sun.
    col += prm.sss_color
        * (toon_sss_zone(ramp_u, prm.sss_width) * u.sun.w * shadow * ts.ao)
        * recv_sun;
    // Shadow tint injection (GAP-6): a scene-level tint
    // in the shaded band the sun ramp lookup implies,
    // applied after the sun/fill sum. It follows the sun
    // term it modifies (Owner ruling 2026-11-30):
    // recv_sun.
    float shaded_mask = 1.0 - smoothstep(0.35, 0.65, ramp_u);
    col += u.toon2.xyz * (shaded_mask * u.toon2.w * ts.ao) * recv_sun;
    // Flush specular scale (V1): the toon model's
    // roughness modulation — flushed skin's specular
    // mask scales with arousal through the flush
    // mask. It modulates the one spec_mask the calls
    // below consume (declared in the V2 block above,
    // where the wet scale is applied); exactly 1.0
    // unless the skin block is live, and the wet
    // scale is exactly 1.0 at wetness 0, so at both
    // neutral blocks the two calls below are the
    // pre-extension calls.
    if (skin_on) {
        spec_mask *= 1.0 + u.skin3.z * u.skin0.y * flush_mask;
    }
    // The authored gloss (C-3): the gloss texture
    // x its mask scale both specular lobes (the
    // packed spec mask still gates where specular
    // may live at all).
    float gloss_scale = 1.0;
    if (bake_on) {
        gloss_scale = texture(bake_gloss, buv).r
            * texture(bake_gloss_mask, buv).r;
    }
    // Expression specular scales (rung 1): the eye IDs
    // (5 sclera/highlight, 6 iris/pupil) take the eye
    // gloss scale; the skin IDs (0 body, 1 face) take
    // the skin sheen scale. Both are 1.0 at the authored
    // rest state.
    float spec_scale = 1.0;
    if (ts.id == 5 || ts.id == 6) {
        spec_scale = u.toon8.x;
    } else if (ts.id == 0 || ts.id == 1) {
        spec_scale = u.toon8.w;
    }
    col += toon_spec(n, v, u.sun.xyz, spec_mask, ts.metal, albedo,
                     spec_exp, prm.spec_tint)
        * (u.sun.w * shadow) * recv_sun * gloss_scale * spec_scale;
    col += toon_spec(n, v, u.fill.xyz, spec_mask, ts.metal, albedo,
                     spec_exp, prm.spec_tint)
        * u.fill.w * recv_fill * gloss_scale * spec_scale;
    if ((ts.id == 5 || ts.id == 11) && u.toon8.y > 0.0) {
        // Tear glint (rung 1): a soft white lobe over
        // the sclera and the EyeShadowFilm, strength =
        // tear_sheen. The film is the tear-film route's
        // surface; the sclera carries the wet-eye read
        // where no film fragment covers. The exponent
        // is deliberately wide (28): a 90-power lobe at
        // the proof rig's angle peaks near the 8-bit
        // output's quantization step. Render-verifying
        // this term needs a fixture whose eye surfaces
        // actually carry IDs 5/11 -- Prima's current
        // export assigns the whole eye kit a constant
        // ID-2 packed texel (census, 2026-11-27), so on
        // Prima the term has no fragment to land on.
        col += vec3(1.0)
            * (toon_spec(n, v, u.sun.xyz, 1.0, 0.0, vec3(1.0),
                         28.0, 0.0)
                * u.toon8.y * u.sun.w * shadow);
    }
    // Local lights (scene-3d/1): point/spot practicals.
    // Each contributes its own ramp diffuse + specular,
    // windowed by distance (and, for spots, cone), and
    // takes its own group's reception mask — the
    // per-source algebra the light-group passes rely on.
    // A scene with no locals (local_meta.x = 0) skips the
    // loop entirely and renders bit-identical to before.
    {
        int local_count = int(u.local_meta.x + 0.5);
        for (int i = 0; i < LOCAL_LIGHT_MAX; i++) {
            if (i >= local_count) {
                break;
            }
            vec3 l;
            float atten;
            vec3 radiance;
            float group;
            if (!local_light_at(i, v_world_pos, l, atten, radiance, group)) {
                continue;
            }
            float recv_local = float((recv_mask >> uint(group + 0.5)) & 1u);
            float local_u = dot(n, l) * 0.5 + 0.5;
            if (ts.id == 1) {
                // Face: the SDF lit value, as with fill.
                local_u = ramp_u;
            }
            vec3 ramp_local = toon_ramp(toon_ramp_tex, local_u, ts.id,
                                        u.toon0.y);
            col += albedo * ramp_local * (radiance * atten * ts.ao)
                * recv_local;
            col += toon_spec(n, v, l, spec_mask, ts.metal, albedo,
                             spec_exp, prm.spec_tint)
                * (radiance * atten) * recv_local * gloss_scale;
        }
    }
    if (skin_on) {
        // SSS transmission (V1): light through thin
        // skin toward the viewer. A sun term — it
        // takes the sun term's mask, recv_sun, like
        // the GAP-1 transition band above.
        float thickness = u.skin2.w > 0.5
            ? texture(skin_thickness_tex, v_uvs.zw).r
            : u.skin1.w;
        float trans = skin_transmission(v, u.sun.xyz, n,
                                        u.skin1.y, u.skin1.z);
        col += u.skin2.xyz
            * (trans * thickness * u.skin1.x * u.sun.w
                * shadow * ts.ao) * recv_sun;
        // Sweat/wetness sheen (V1): one tight lobe per
        // light over the skin's own specular, shaped
        // by the drip convention (skinfx.glsl). Each
        // light's lobe takes that light's mask.
        float wet = u.skin0.z * u.skin3.w
            * skin_flow_factor(n, u.skin5.xyz, u.skin5.w);
        col += skin_wet_spec(n, v, u.sun.xyz, ts.spec)
            * (wet * u.sun.w * shadow) * recv_sun;
        col += skin_wet_spec(n, v, u.fill.xyz, ts.spec)
            * (wet * u.fill.w) * recv_fill;
    }
    // Wet-cloth transmission (V2): sun through wet
    // cloth toward the camera. Transmission is a
    // back-light phenomenon: the factor is the view
    // direction's alignment with the sun direction
    // reversed, clamped at the horizon — a front-lit
    // surface transmits nothing, so the term can
    // never lift a front-lit read (measured: a wrapped
    // factor brightened the front-lit wet sweep,
    // defeating the darkening response). It takes the
    // sun term's reception mask; the shadow map is
    // the front surface's, so it does not apply here.
    if (wetf > 0.0) {
        float through = pow(clamp(dot(v, -u.sun.xyz), 0.0, 1.0),
                            2.0);
        col += albedo * (through * wetf * u.surf0.w * u.sun.w
            * ts.ao) * recv_sun;
    }
    // Rim (GAP-2): per-ID colour/size/smooth from the
    // parameter table; toon0.w stays the master strength.
    // Still gated by the terminator so it lives at the
    // lit side's edge. It replaces main's fresnel rim
    // term one-for-one and takes that term's mask,
    // recv_sun.
    float rim = toon_rim_band(dot(n, v), prm.rim_size, prm.rim_smooth);
    col += prm.rim_color
        * (rim * (ndl_sun * 0.5 + 0.5) * u.toon0.w * u.sun.w
            * shadow * ts.ao) * recv_sun;
    if (ts.id == 2) {
        // Hair: sphere-map sheen by view-space normal
        // (geometric normal — the sheen is view-locked
        // by construction).
        vec3 nv = normalize((u.view * vec4(n_geom, 0.0)).xyz);
        vec3 sheen = texture(toon_sphere, nv.xy * 0.5 + 0.5).rgb;
        col += albedo * sheen
            * (ts.spec * (ndl_sun * 0.5 + 0.5) * TOON_SHEEN_SCALE
                * u.sun.w * shadow) * recv_sun;
        // Hair planar bands (GAP-4): the second,
        // authored-placement highlight, driven by the
        // planar along-length coordinate when the mesh
        // carries TEXCOORD_2. View dependence fades the
        // bands toward the camera-facing read by
        // toon7.z. A sun highlight like the sheen above,
        // it takes the sheen's mask, recv_sun
        // (composition ruling 2026-11-30).
        if (v_planar.z > 0.5) {
            float view_term = mix(1.0, pow(max(dot(n, v), 0.0), 1.5),
                                  u.toon7.z);
            float bands = toon_hair_bands(v_planar.y, u.toon6.y, u.toon6.z,
                                          u.toon6.w, u.toon7.x, u.toon7.y);
            col += prm.highlight_color
                * (bands * prm.highlight_strength * ts.spec * view_term
                    * u.sun.w * shadow) * recv_sun;
        }
        // Anisotropic sheen (V2): the Kajiya-Kay lobe
        // over the strand field, beside the sphere-map
        // sheen (which it does not replace). A sun
        // highlight like the sheen, it takes the
        // sheen's mask, recv_sun.
        if (u.surf1.z > 0.0) {
            vec3 strand = surf_strand_direction(n_geom);
            float aniso = surf_hair_aniso(strand, n, u.sun.xyz, v,
                                          spec_exp * u.surf4.y,
                                          u.surf1.w);
            col += prm.highlight_color
                * (aniso * u.surf1.z * ts.spec * u.sun.w * shadow)
                * recv_sun;
        }
    }
    // Emissive accents (V2): a self-lit term for the
    // one material class the settings name — lit
    // accents (toy LEDs, glow trims). Self-lit: no
    // light-group reception applies. The pulse is a
    // curve carried as data, evaluated at the scene
    // time (surf4.x), never a wall clock.
    if (u.surf2.w > 0.0 && u.surf3.w > -0.5
        && int(u.surf3.w + 0.5) == ts.id) {
        float pulse = surf_pulse(u.surf3.x, u.surf3.y, u.surf3.z,
                                 u.surf4.x);
        col += u.surf2.xyz * (u.surf2.w * pulse);
    }
    if (bake_on) {
        // The bake fresnel (C-3 declared it beside
        // its rim term; on this lineage the rim is
        // GAP-2’s, so it is declared at its
        // remaining use, the reflection term below).
        float fres = pow(1.0 - max(dot(n, v), 0.0), 3.0);
        // The authored shadow colour: on the shadow side
        // the pixel falls toward albedo x shadow colour
        // (over the ambient floor), at 0.8 weight so the
        // ramp's own shadow rows still read underneath.
        vec3 shadow_col = albedo * texture(bake_shadow_color, buv).rgb
            * (u.world.rgb + vec3(0.08)) * ts.ao;
        col = mix(col, shadow_col, shadow_side * 0.8);
        // Self-lit: the mask's texels emit their diffuse
        // colour unlit, scaled by the control row's A.
        col += albedo * texture(bake_self_lit, buv).r * bc.self_lit_scale;
        // Fake reflection: the painted reflection plate,
        // gated by its mask and a soft fresnel so it
        // lives at grazing angles, sun group only.
        col += texture(bake_reflection, buv).rgb
            * texture(bake_reflection_mask, buv).r
            * (0.25 + 0.75 * fres) * recv_sun;
    }
    return col;
}

void main() {
    vec3 N = normalize(v_normal);
    // The shading normal (GAP-8): the authored toon
    // normal when present, else the mesh normal.
    vec3 Ns = (v_toon_normal.w > 0.5) ? normalize(v_toon_normal.xyz) : N;
    vec3 V = normalize(u.camera_pos.xyz - v_world_pos);
    float shadow = shadow_factor(v_world_pos, N);
    // Family B: the base-colour texture multiplies the
    // vertex-paint albedo (the glTF base-colour rule:
    // factor x texture x vertex colour), on both shading
    // paths — the texture is a model property, not a toon
    // feature. The texel's alpha rides along: it is the
    // alpha-overlay route's coverage (the EyeShadowFilm
    // samples the face atlas, whose alpha channel is the
    // film's authored alpha).
    vec4 albedo_texel = vec4(1.0);
    if (u.toon1.z > 0.5) {
        albedo_texel = texture(albedo_tex, v_uvs.xy);
    }
    vec3 albedo = v_albedo * albedo_texel.rgb;
    vec3 linear;
    if (u.toon0.x > 0.5) {
        linear = shade_toon(albedo, N, Ns, V, shadow, gl_FrontFacing);
        // Display calibration (GAP-7): the exposure gain
        // of the global configuration block, applied to
        // the toon path before the shared display
        // transform. Identity at 1.0.
        linear *= u.toon3.x;
    } else {
        linear = shade_point(
            albedo, N, V, push.roughness,
            // The world colour is shade_point's ambient
            // term: the contact-AO factor scales exactly
            // it, never the sun/fill/specular terms.
            u.world.rgb * ao_factor(),
            u.sun.xyz, u.sun.w, shadow,
            u.fill.xyz, u.fill.w
        );
        // Local lights (scene-3d/1) on the legacy model:
        // the same per-light wrap diffuse + GGX terms.
        linear += shade_locals_legacy(albedo, N, V, push.roughness,
                                      v_world_pos);
    }
    // Opaque fragments write alpha 1. Overlay fragments
    // (drawn by the blend pipeline, after the opaque
    // pass, no depth write) write their coverage: atlas
    // alpha x material factor alpha. The factor alpha
    // rides push.base_color.a, which is 1.0 when the
    // paint came from COLOR_1 (the factor is baked into
    // that paint; its alpha is not carried — no estate
    // overlay material needs it).
    float alpha = push.overlay > 0.5
        ? clamp(albedo_texel.a * push.base_color.a, 0.0, 1.0)
        : 1.0;
    // Light-group contribution passes (toon1.w = 1)
    // write the linear colour untouched: the display
    // transform is nonlinear, so the composite applies
    // it once, after the passes are summed. The display
    // path (toon1.w = 0) is unchanged.
    vec3 out_rgb = u.toon1.w > 0.5 ? linear : display_transform(linear);
    out_colour = vec4(out_rgb, alpha);
}
