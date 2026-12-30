// stamps.frag.wgsl — the tip texture's alpha is the ink
// density (RGB forced white at intake).
struct FsIn { @location(0) uv: vec2<f32> };
@group(0) @binding(1) var tip: texture_2d<f32>;
@group(0) @binding(2) var tip_sampler: sampler;
@group(0) @binding(3) var<uniform> step_alpha: f32;
@fragment
fn main(in: FsIn) -> @location(0) vec4<f32> {
    let ink = textureSample(tip, tip_sampler, in.uv).a;
    return vec4(vec3(ink * step_alpha), 1.0);
}
