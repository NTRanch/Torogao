// dots.vert.wgsl — WGSL dots are INSTANCED QUADS:
// WebGPU has no gl_PointCoord and no point sprites, so
// each step draws a quad and the fragment reconstructs
// the dot coordinate from the quad UV.
struct StepIn {
    @location(0) center: vec2<f32>,
    @location(1) pressure: f32,
    @location(2) diameter: f32,
};
struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) pressure: f32,
};
@group(0) @binding(0) var<uniform> canvas_size: vec2<f32>;
const CORNERS = array<vec2<f32>, 4>(
    vec2(-0.5, -0.5), vec2(0.5, -0.5), vec2(-0.5, 0.5), vec2(0.5, 0.5));
@vertex
fn main(in: StepIn, @builtin(vertex_index) vi: u32) -> VsOut {
    let corner = CORNERS[vi];
    let size = max(in.diameter * (0.25 + 0.75 * max(in.pressure, 0.05)), 1.0);
    let pos = in.center + corner * size;
    let clip = (pos / canvas_size) * 2.0 - vec2(1.0, 1.0);
    var out: VsOut;
    out.pos = vec4(clip.x, -clip.y, 0.0, 1.0);
    out.uv = corner * 2.0;
    out.pressure = in.pressure;
    return out;
}
