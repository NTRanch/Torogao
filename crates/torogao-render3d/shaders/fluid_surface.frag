#version 460
// Fluid surface fragment stage (lane V4): shades the
// heightfield slab from the SurfaceSpec data —
// Beer-Lambert absorption of the background tint by
// thickness, a wrap diffuse term and a Blinn specular
// whose sharpness is the spec's roughness. Output is
// linear colour; the display transform belongs to the
// renderer's frame path when this surface is drawn
// inside a scene (the rung-1 driver writes the linear
// values straight to its evidence PNG and says so).
#include "fluid.glsl"

layout(push_constant) uniform Push {
    mat4 view_proj;
    vec4 camera_pos; // xyz used
} push;

layout(location = 0) in float v_thickness;
layout(location = 1) in vec3 v_normal;
layout(location = 2) in vec3 v_world_pos;

layout(location = 0) out vec4 out_color;

void main() {
    vec3 tint = params.surface_a.xyz;
    float absorption = params.surface_a.w;
    float roughness = params.surface_b.x;
    vec3 background = vec3(
        params.surface_b.z, params.surface_b.w, params.surface_c.x);
    vec3 light_dir = normalize(params.surface_c.yzw);

    float thickness = max(v_thickness, 0.0);
    float opacity = 1.0 - exp(-absorption * thickness);
    vec3 base = mix(background, tint, opacity);

    vec3 n = normalize(v_normal);
    vec3 view_dir = normalize(push.camera_pos.xyz - v_world_pos);
    float wrap = clamp((dot(n, light_dir) + 0.4) / 1.4, 0.0, 1.0);
    vec3 half_dir = normalize(light_dir + view_dir);
    float shininess = mix(160.0, 6.0, roughness);
    float spec = pow(max(dot(n, half_dir), 0.0), shininess)
        * (1.0 - roughness * 0.7) * opacity;

    vec3 colour = base * (0.25 + 0.75 * wrap) + vec3(1.0) * spec;
    out_color = vec4(colour, 1.0);
}
