// stamps.vert.wgsl — one textured quad per walked step.
// Rotation modes: none / random (per-step hashed) /
// natural (path heading), resolved CPU-side into the
// step record's rotation field.
struct StepIn {
    @location(0) center: vec2<f32>,
    @location(1) heading: f32,
    @location(2) rotation: f32,
    @location(3) size: f32,
};
struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};
@group(0) @binding(0) var<uniform> canvas_size: vec2<f32>;
const CORNERS = array<vec2<f32>, 4>(
    vec2(-0.5, -0.5), vec2(0.5, -0.5), vec2(-0.5, 0.5), vec2(0.5, 0.5));
@vertex
fn main(in: StepIn, @builtin(vertex_index) vi: u32) -> VsOut {
    let corner = CORNERS[vi];
    let angle = in.heading + in.rotation;
    let ca = cos(angle);
    let sa = sin(angle);
    let offset = vec2(corner.x * ca - corner.y * sa,
                      corner.x * sa + corner.y * ca) * in.size;
    let pos = in.center + offset;
    let clip = (pos / canvas_size) * 2.0 - vec2(1.0, 1.0);
    var out: VsOut;
    out.pos = vec4(clip.x, -clip.y, 0.0, 1.0);
    out.uv = corner + 0.5;
    return out;
}
