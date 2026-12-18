#version 460
// Fluid surface vertex stage (lane V4): the liquid
// rendered as a heightfield slab over the sim's
// vertical cross-section. The host supplies a corner
// grid over the cells ((width+1) x (height+1) vertices
// at integer world positions); each vertex samples the
// dye field bilinearly (the shared sampler, origin at
// the cell centres) and displaces toward the viewer
// (+z) by thickness * height_scale. Normals come from
// central differences of the same height function, so
// the lit surface is the sampled field, not a smoothed
// retelling of it.
#include "fluid.glsl"

layout(std430, set = 0, binding = 1) readonly buffer DyeBuf {
    float data[];
} dye_buf;

layout(push_constant) uniform Push {
    mat4 view_proj;
    vec4 camera_pos; // xyz used
} push;

layout(location = 0) in vec3 in_position; // (x, y, 0) cell coords

layout(location = 0) out float v_thickness;
layout(location = 1) out vec3 v_normal;
layout(location = 2) out vec3 v_world_pos;

float height_at(vec2 p) {
    uint fw = params.width;
    FluidCoords s = fluid_coords(fw, params.height, vec2(0.5, 0.5), p);
    float dye = fluid_bilerp(
        dye_buf.data[s.y0 * fw + s.x0], dye_buf.data[s.y0 * fw + s.x1],
        dye_buf.data[s.y1 * fw + s.x0], dye_buf.data[s.y1 * fw + s.x1],
        s.t);
    return dye * params.surface_b.y;
}

void main() {
    vec2 p = in_position.xy;
    float hgt = height_at(p);
    float hx = height_at(p + vec2(1.0, 0.0)) - height_at(p - vec2(1.0, 0.0));
    float hy = height_at(p + vec2(0.0, 1.0)) - height_at(p - vec2(0.0, 1.0));
    v_normal = normalize(vec3(-hx * 0.5, -hy * 0.5, 1.0));
    v_thickness = hgt / max(params.surface_b.y, 1e-6);
    vec3 world = vec3(p, hgt);
    v_world_pos = world;
    gl_Position = push.view_proj * vec4(world, 1.0);
}
