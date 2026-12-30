// dots.frag.wgsl — the procedural soft dot over the
// quad UV (no gl_PointCoord in WebGPU). Marker: the
// flat-nib stadium SDF.
struct FsIn {
    @location(0) uv: vec2<f32>,
    @location(1) pressure: f32,
};
struct Push {
    sharpness: f32,
    marker_mode: f32,
    nib_angle: f32,
    nib_thickness: f32,
    nib_half_x: f32,
};
@group(0) @binding(1) var<uniform> pc: Push;
@fragment
fn main(in: FsIn) -> @location(0) vec4<f32> {
    var f: f32;
    if (pc.marker_mode > 0.5) {
        let ca = cos(pc.nib_angle);
        let sa = sin(pc.nib_angle);
        let q = vec2(in.uv.x * ca - in.uv.y * sa, in.uv.x * sa + in.uv.y * ca);
        let d = vec2(max(abs(q.x) - pc.nib_half_x, 0.0), q.y);
        f = (length(d) - pc.nib_thickness) / max(pc.nib_thickness, 1e-6);
    } else {
        f = length(in.uv) - 1.0;
    }
    let edge = 1.0 - pc.sharpness * 0.95;
    let a = 1.0 - smoothstep(-edge, edge, f);
    return vec4(vec3(a * in.pressure), 1.0);
}
