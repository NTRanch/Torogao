#version 450
// stamps.frag — the tip texture's alpha is the ink
// density (RGB forced white at intake; alpha carries
// the ink).
layout(location = 0) in vec2 v_uv;
layout(location = 0) out vec4 out_mask;
layout(binding = 0) uniform sampler2D tip;
layout(push_constant) uniform Push {
    vec2 canvas_size;
    float step_alpha;
} pc;
void main() {
    float ink = texture(tip, v_uv).a;
    out_mask = vec4(vec3(ink * pc.step_alpha), 1.0);
}
