// Skin material extension (Vulkan shader assets V1):
// the dynamic skin terms layered over the toon model —
// SSS wrap + thickness transmission, arousal flush is
// orchestrated in character.frag (it rewrites the
// albedo before lighting, like the painted face tints),
// the pure math lives here. character.frag owns the
// sampler declarations and the parameter block.
//
// Every function is an exact identity at its neutral
// parameter (wrap 0 returns the unwrapped term bit for
// bit; the transmission and wet lobes are multiplied by
// their driving parameter outside, and both are zero
// when it is), which is what makes the neutral render
// bit-identical to the pre-extension frame.

// Wrap lighting for the body-skin ramp term: the
// standard wrap diffuse (ndl + w) / (1 + w), expressed
// in the ramp's u space (ndl * 0.5 + 0.5), so the
// terminator softens the way light wraps through
// skin. At w = 0 the arithmetic reduces to the
// unwrapped u exactly ((ndl + 0) / 1, then the same
// remap the caller used before the extension).
float skin_wrap_u(float ndl, float wrap) {
    float wrapped = clamp((ndl + wrap) / (1.0 + wrap), -1.0, 1.0);
    return wrapped * 0.5 + 0.5;
}

// Thickness transmission lobe (the wrap-transmission
// form): light arriving through thin geometry toward
// the viewer. The effective light direction bends
// along the surface normal by `distortion`, so thin
// parts (ears, fingers, nose rim) glow when the key
// light sits behind them. Thickness and strength
// multiply outside.
float skin_transmission(vec3 v, vec3 l, vec3 n, float distortion,
                        float power) {
    vec3 trans_l = normalize(l + n * distortion);
    float d = clamp(dot(v, -trans_l), 0.0, 1.0);
    return pow(d, power);
}

// Wet specular exponent: a tight lobe, far tighter
// than the toon specular's per-ID exponent — a water
// film reads as a sharp highlight over the skin's own
// broader lobe.
const float SKIN_WET_SPEC_EXPONENT = 240.0;

// Wet sheen lobe: one Blinn lobe per light, gated by
// the packed spec mask like the toon specular.
// Strength, wetness and the flow factor multiply
// outside.
vec3 skin_wet_spec(vec3 n, vec3 v, vec3 l, float spec_mask) {
    vec3 h = normalize(l + v);
    float ndh = max(dot(n, h), 0.0);
    return vec3(pow(ndh, SKIN_WET_SPEC_EXPONENT) * spec_mask);
}

// Drip/flow factor for the wet sheen. Convention: the
// drip direction is the world-space direction fluid
// runs (default: straight down); the sheen
// concentrates where the surface runs along it —
// vertical runs (chest, limbs, throat) — which is
// where the surface normal is perpendicular to the
// drip direction. Horizontal ledges (shoulders, the
// top of the breast) pool instead of streaking and
// take the uniform term only. `strength` blends the
// shaping in: 0 = uniform sheen everywhere.
float skin_flow_factor(vec3 n, vec3 drip_dir, float strength) {
    float along = 1.0 - abs(dot(n, drip_dir));
    return mix(1.0, along * along, strength);
}
