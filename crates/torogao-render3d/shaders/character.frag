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

layout(location = 0) in vec3 v_albedo;
layout(location = 1) in vec3 v_normal;
layout(location = 2) in vec3 v_world_pos;
layout(location = 3) in vec4 v_color1;
layout(location = 4) in vec4 v_uvs;

layout(location = 0) out vec4 out_colour;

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

// The toon model (toon.glsl carries the shared math).
// The face SDF governs the SUN term and, per the Phase 1
// render contract (2026-11-30), the face FILL term too:
// the reference node graph addresses both ramp lookups
// with the one lit field (u_sun = u_fill = lit). The
// pre-contract engine ramped the face fill by its own
// NdotL - the G1 gap-5 divergence, now closed. Non-face
// IDs keep the NdotL fill ramp on both sides.
vec3 shade_toon(vec3 albedo, vec3 n, vec3 v, float shadow) {
    vec4 packed_linear = texture(toon_packed, v_uvs.zw);
    float id_alpha = texture(toon_packed_id, v_uvs.zw).a;
    ToonSample ts = toon_decode(packed_linear, id_alpha);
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
        float fdotl = dot(hf.xz, u.sun.xyz.xz);
        float sweep = 1.0 - (fdotl * 0.5 + 0.5);
        ramp_u = toon_face_lit(sdf.r, sweep, u.toon1.y);
        albedo = mix(albedo, TOON_BLUSH_RGB, sdf.g * 0.55);
        albedo *= 1.0 - sdf.b * 0.15;
        albedo = mix(albedo, TOON_LIP_RGB, sdf.a * 0.6);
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
    vec3 col = albedo * u.world.rgb * ts.ao * recv_ambient;
    col += albedo * ramp_sun * (u.sun.w * shadow * ts.ao) * recv_sun;
    col += albedo * ramp_fill * (u.fill.w * ts.ao) * recv_fill;
    col += toon_spec(n, v, u.sun.xyz, ts.spec, ts.metal, albedo)
        * (u.sun.w * shadow) * recv_sun;
    col += toon_spec(n, v, u.fill.xyz, ts.spec, ts.metal, albedo)
        * u.fill.w * recv_fill;
    // Rim, gated by the terminator so it lives at the
    // lit side's edge.
    float fres = pow(1.0 - max(dot(n, v), 0.0), 3.0);
    col += vec3(fres * (ndl_sun * 0.5 + 0.5) * u.toon0.w * u.sun.w
        * shadow * ts.ao) * recv_sun;
    if (ts.id == 2) {
        // Hair: sphere-map sheen by view-space normal.
        vec3 nv = normalize((u.view * vec4(n, 0.0)).xyz);
        vec3 sheen = texture(toon_sphere, nv.xy * 0.5 + 0.5).rgb;
        col += albedo * sheen
            * (ts.spec * (ndl_sun * 0.5 + 0.5) * TOON_SHEEN_SCALE
                * u.sun.w * shadow) * recv_sun;
    }
    return col;
}

void main() {
    vec3 N = normalize(v_normal);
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
        linear = shade_toon(albedo, N, V, shadow);
    } else {
        linear = shade_point(
            albedo, N, V, push.roughness,
            u.world.rgb,
            u.sun.xyz, u.sun.w, shadow,
            u.fill.xyz, u.fill.w
        );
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
