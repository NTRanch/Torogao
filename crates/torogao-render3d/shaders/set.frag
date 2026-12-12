#version 460
// Set fragment shader: the same R5 shading model as the
// character path, plus unshadowed emission for the hypno
// screen and rings (EEVEE adds Principled emission
// post-lighting, pre-tonemap — matched here).

layout(std140, set = 0, binding = 0) uniform Uniforms {
    mat4 view_proj;
    mat4 light_view_proj;
    vec4 sun;
    vec4 fill;
    vec4 world;
    vec4 camera_pos;
    // Toon extension (gap G1), declared to the same
    // prefix depth as character.frag: the buffer always
    // carries the full block.
    mat4 view;
    vec4 toon0; // x: toon enabled, y: warm_cool,
                // z: outline width, w: rim strength
    // The full block, declared to the same depth as
    // character.frag so the local-light rows appended
    // after bake0 land at their true offsets (the set
    // path reads only the prefix, the toon fields it
    // already used, and the local rows). Field comments
    // mirror character.frag / vulkan.rs.
    vec4 toon1;
    vec4 head_forward;
    vec4 head_right;
    uvec4 reception[4];
    vec4 light_groups;
    vec4 toon2;
    vec4 toon3;
    vec4 toon4;
    vec4 toon5;
    vec4 toon6;
    vec4 toon7;
    vec4 skin0;
    vec4 skin1;
    vec4 skin2;
    vec4 skin3;
    vec4 skin4;
    vec4 skin5;
    vec4 surf0;
    vec4 surf1;
    vec4 surf2;
    vec4 surf3;
    vec4 surf4;
    vec4 ao0;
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
} u;
layout(set = 0, binding = 1) uniform sampler2D shadow_map;
// The shared ramp (env-set/1): a toon-bound set piece
// shades by the same rows as the character.
layout(set = 0, binding = 3) uniform sampler2D toon_ramp_tex;

#include "shade.glsl"
#include "toon.glsl"
#include "locallights.glsl"

layout(location = 0) in vec3 v_albedo;
layout(location = 1) in vec3 v_normal;
layout(location = 2) in vec3 v_world_pos;
layout(location = 3) in vec4 v_emission;
layout(location = 4) in float v_roughness;
layout(location = 5) in vec4 v_toon;

layout(location = 0) out vec4 out_colour;

float shadow_factor(vec3 world_pos, vec3 n) {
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

// The toon model for a bound set piece: character.frag's
// shade_toon with the anatomy branches (face SDF, hair
// sphere) removed — a set piece has no anatomy — and the
// light-group reception at its default (every group
// received, the factor-1.0 table). Same ramp, same rig,
// same terms: the room and the figure shade by one model.
// The gap-fix per-ID specular model (GAP-3) takes the
// exponent and the tint from the parameter table. The
// set path carries no table; it passes the renderer's
// own default-table values (toon.rs,
// `ToonMaterialParams::default` — uniform across IDs:
// exponent 48, the pre-gap-fix shader constant, and
// tint 0), so a bound set piece shades with the same
// specular lobe the character path's default table
// gives its IDs.
const float SET_SPEC_EXPONENT = 48.0;
const float SET_SPEC_TINT = 0.0;

vec3 shade_toon_set(vec3 albedo, vec3 n, vec3 v, float shadow) {
    ToonSample ts;
    ts.ao = v_toon.y;
    ts.spec = v_toon.z;
    ts.metal = v_toon.w;
    ts.id = int(v_toon.x + 0.5);
    float ramp_u = dot(n, u.sun.xyz) * 0.5 + 0.5;
    vec3 ramp_sun = toon_ramp(toon_ramp_tex, ramp_u, ts.id, u.toon0.y);
    float fill_u = dot(n, u.fill.xyz) * 0.5 + 0.5;
    vec3 ramp_fill = toon_ramp(toon_ramp_tex, fill_u, ts.id, u.toon0.y);
    vec3 col = albedo * u.world.rgb * ts.ao;
    col += albedo * ramp_sun * (u.sun.w * shadow * ts.ao);
    col += albedo * ramp_fill * (u.fill.w * ts.ao);
    col += toon_spec(n, v, u.sun.xyz, ts.spec, ts.metal, albedo,
                     SET_SPEC_EXPONENT, SET_SPEC_TINT)
        * (u.sun.w * shadow);
    col += toon_spec(n, v, u.fill.xyz, ts.spec, ts.metal, albedo,
                     SET_SPEC_EXPONENT, SET_SPEC_TINT)
        * u.fill.w;
    // Local lights (scene-3d/1): the same ramp model,
    // per-light distance/cone window. Set pieces carry
    // no reception class (the v2 table's default, as
    // with the directional terms above).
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
            float lu = dot(n, l) * 0.5 + 0.5;
            vec3 lramp = toon_ramp(toon_ramp_tex, lu, ts.id, u.toon0.y);
            col += albedo * lramp * (radiance * atten * ts.ao);
            col += toon_spec(n, v, l, ts.spec, ts.metal, albedo,
                             SET_SPEC_EXPONENT, SET_SPEC_TINT)
                * (radiance * atten);
        }
    }
    float fres = pow(1.0 - max(dot(n, v), 0.0), 3.0);
    col += vec3(fres * (dot(n, u.sun.xyz) * 0.5 + 0.5)
        * u.toon0.w * u.sun.w * shadow * ts.ao);
    return col;
}

void main() {
    vec3 N = normalize(v_normal);
    vec3 V = normalize(u.camera_pos.xyz - v_world_pos);
    float shadow = shadow_factor(v_world_pos, N);
    vec3 linear;
    if (v_toon.x >= 0.0) {
        linear = shade_toon_set(v_albedo, N, V, shadow);
    } else {
        linear = shade_point(
            v_albedo, N, V, v_roughness,
            u.world.rgb,
            u.sun.xyz, u.sun.w, shadow,
            u.fill.xyz, u.fill.w
        );
        linear += shade_locals_legacy(v_albedo, N, V, v_roughness,
                                      v_world_pos);
    }
    linear += v_emission.rgb * v_emission.a;
    out_colour = vec4(display_transform(linear), 1.0);
}
