// pressure.wgsl — the arc-length pressure model, WGSL
// form. ONE formula home: the Rust model in brush.rs.
// The constants below must match brush.rs exactly; a
// torogao-paint unit test asserts the values agree.
const BUMP_ASYM_BEFORE: f32 = 1.2;
const BUMP_ASYM_AFTER: f32 = 0.8;
const BUMP_EXPONENT_BASE: f32 = 3.0;
const BUMP_EXPONENT_SPAN: f32 = 0.5;
const VARIATION_STRETCH: f32 = 0.08;
const VARIATION_OFFSET: f32 = 0.08;
const VARIATION_TILT: f32 = 0.06;
const VARIATION_GAIN: f32 = 0.06;
const PRESSURE_TABLE_LEN: i32 = 257;

fn pressure_bump(d: f32, total: f32, peak: f32, exponent: f32) -> f32 {
    var half_width = BUMP_ASYM_AFTER * (total - peak);
    if (d < peak) { half_width = BUMP_ASYM_BEFORE * peak; }
    if (half_width <= 0.0) {
        if (d == peak) { return 1.0; }
        return 0.0;
    }
    let x = (d - peak) / half_width;
    return 1.0 / (1.0 + pow(abs(x), exponent));
}

fn pressure_linear(d: f32, total: f32) -> f32 {
    if (total <= 0.0) { return 1.0; }
    return clamp(d / total, 0.0, 1.0);
}
