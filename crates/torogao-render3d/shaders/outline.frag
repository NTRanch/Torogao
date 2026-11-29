#version 460
// Outline fragment: the hull's flat ink — the vertex
// paint darkened by the outline factor (applied in the
// vertex shader), through the shared display transform
// so the ink sits in the same output space as the body.
//
// Light-group contribution passes (toon1.w = 1) carry
// shading only: the ink is a finishing layer, not a
// light contribution — it is not attributable to any
// group, and a copy of it in every pass would sum to
// several times the ink in the composite. The fragment
// discards in linear mode; the display render draws
// the ink exactly as before.

#include "shade.glsl"

layout(std140, set = 0, binding = 0) uniform Uniforms {
    mat4 view_proj;
    mat4 light_view_proj;
    vec4 sun;
    vec4 fill;
    vec4 world;
    vec4 camera_pos;
    mat4 view;
    vec4 toon0;
    vec4 toon1; // w: output mode (0 = display,
                // 1 = linear contribution pass)
    vec4 head_forward;
    vec4 head_right;
} u;

layout(location = 0) in vec3 v_color;
layout(location = 0) out vec4 out_colour;

void main() {
    if (u.toon1.w > 0.5) {
        discard;
    }
    out_colour = vec4(display_transform(v_color), 1.0);
}
