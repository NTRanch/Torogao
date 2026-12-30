// pressure.glsl — the arc-length pressure model, shader
// form. ONE formula home: the Rust model in brush.rs.
// The constants below must match brush.rs exactly; a
// torogao-paint unit test asserts the values agree.
const float BUMP_ASYM_BEFORE = 1.2;
const float BUMP_ASYM_AFTER = 0.8;
const float BUMP_EXPONENT_BASE = 3.0;
const float BUMP_EXPONENT_SPAN = 0.5;
const float VARIATION_STRETCH = 0.08;
const float VARIATION_OFFSET = 0.08;
const float VARIATION_TILT = 0.06;
const float VARIATION_GAIN = 0.06;
const int PRESSURE_TABLE_LEN = 257;

// Bump: 1 / (1 + |d'|^exponent) around the peak, with
// asymmetric half-widths (1.2x before, 0.8x after).
float pressure_bump(float d, float total, float peak, float exponent) {
    float half_width = d < peak ? BUMP_ASYM_BEFORE * peak
                                : BUMP_ASYM_AFTER * (total - peak);
    if (half_width <= 0.0) return d == peak ? 1.0 : 0.0;
    float x = (d - peak) / half_width;
    return 1.0 / (1.0 + pow(abs(x), exponent));
}

// Custom: the 257-entry sampled table, warped per stroke
// inside the variation envelope.
float pressure_custom(sampler2D table, float t, float stretch,
                      float offset, float tilt, float gain) {
    float warped = clamp(t * stretch + offset, 0.0, 1.0);
    float v = texture(table, vec2(warped, 0.5)).r;
    return clamp(v * gain + tilt * (t - 0.5), 0.0, 1.0);
}

// Linear: end caps only.
float pressure_linear(float d, float total) {
    return total <= 0.0 ? 1.0 : clamp(d / total, 0.0, 1.0);
}
