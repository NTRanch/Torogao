#version 450
// dots.vert — one point per walked step (Vulkan GLSL;
// point sprites exist here). Step record: centre,
// pressure, seed-derived scatter applied CPU-side in the
// record queue; this shader places the point and sizes
// it by pressure.
layout(location = 0) in vec2 in_center;
layout(location = 1) in float in_pressure;
layout(location = 2) in float in_diameter;
layout(location = 0) out float v_pressure;
layout(push_constant) uniform Push { vec2 canvas_size; } pc;
void main() {
    vec2 clip = (in_center / pc.canvas_size) * 2.0 - 1.0;
    gl_Position = vec4(clip.x, -clip.y, 0.0, 1.0);
    gl_PointSize = max(in_diameter * (0.25 + 0.75 * max(in_pressure, 0.05)), 1.0);
    v_pressure = in_pressure;
}
