#version 450
// stamps.vert — one textured quad per walked step
// (custom/image brushes). Rotation modes: none / random
// (per-step hashed) / natural (path heading).
layout(location = 0) in vec2 in_center;
layout(location = 1) in float in_heading;
layout(location = 2) in float in_rotation;
layout(location = 3) in float in_size;
layout(location = 0) out vec2 v_uv;
layout(push_constant) uniform Push { vec2 canvas_size; } pc;
const vec2 CORNERS[4] = vec2[4](
    vec2(-0.5, -0.5), vec2(0.5, -0.5), vec2(-0.5, 0.5), vec2(0.5, 0.5));
void main() {
    vec2 corner = CORNERS[gl_VertexIndex];
    float angle = in_heading + in_rotation;
    float ca = cos(angle), sa = sin(angle);
    vec2 offset = mat2(ca, -sa, sa, ca) * (corner * in_size);
    vec2 pos = in_center + offset;
    vec2 clip = (pos / pc.canvas_size) * 2.0 - 1.0;
    gl_Position = vec4(clip.x, -clip.y, 0.0, 1.0);
    v_uv = corner + 0.5;
}
