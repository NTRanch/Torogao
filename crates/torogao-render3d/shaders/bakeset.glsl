// The C-3 character bake-set's shader half (spec:
// src/bakeset.rs). Estate-authored semantics for the
// nine-slot texture set and the vertex-colour control
// convention; the G1 toon model stays the shader, the
// bake-set is the disciplined input set that feeds it.
// character.frag owns the sampler declarations and the
// orchestration; this chunk owns the shared math.
//
// Sampler bindings (set 0; fragment stage, except the
// outline-width sampler, which outline.vert also reads
// in the vertex stage). Binding order is BakeSlot::ALL
// order in the spec:
//   diffuse 27, normal 28, shadow_tint 29,
//   shadow_color 30, pattern 31, gloss 32, gloss_mask 33,
//   self_lit_mask 34, fake_reflection 35,
//   fake_reflection_mask 36, outline_width 37.

// The decoded vertex-colour control row (C-3
// convention): R outline width scale, G self-shadow
// threshold, B smooth-normal blend, A self-lit scale.
struct BakeControl {
    float outline_scale;
    float shadow_threshold;
    float smooth_normal;
    float self_lit_scale;
};

BakeControl bake_decode(vec4 control_row) {
    BakeControl c;
    c.outline_scale = control_row.r;
    c.shadow_threshold = control_row.g;
    c.smooth_normal = control_row.b;
    c.self_lit_scale = control_row.a;
    return c;
}

// The self-shadow threshold term: the ramp coordinate
// pivots around its midpoint with a slope the G channel
// sets — 0.75 + 0.5*G, so the neutral G (0.5) is the
// identity, G above it steepens the terminator (shadow
// claims more of the surface), G below it softens.
float bake_shadow_pivot(float ramp_u, float g) {
    return clamp((ramp_u - 0.5) * (0.75 + 0.5 * g) + 0.5, 0.0, 1.0);
}

// Tangent-space normal perturbation without an authored
// tangent frame: the cotangent frame from screen-space
// derivatives of the world position and the UV. A
// degenerate frame (a UV seam singularity) returns the
// geometric normal untouched rather than a NaN.
vec3 bake_apply_normal(vec3 n, vec3 world_pos, vec2 uv, vec3 tangent_normal) {
    vec3 qx = dFdx(world_pos);
    vec3 qy = dFdy(world_pos);
    vec2 sx = dFdx(uv);
    vec2 sy = dFdy(uv);
    vec3 s = qx * sy.t - qy * sx.t;
    vec3 t = -qx * sy.s + qy * sx.s;
    if (dot(s, s) < 1e-12 || dot(t, t) < 1e-12) {
        return n;
    }
    s = normalize(s);
    t = normalize(t);
    return normalize(s * tangent_normal.x + t * tangent_normal.y
        + n * tangent_normal.z);
}
