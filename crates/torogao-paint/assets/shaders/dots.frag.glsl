#version 450
// dots.frag — the procedural soft dot. Default/spray:
// circular soft mask over gl_PointCoord. Marker: the
// flat-nib stadium SDF (nib angle + thickness uniforms).
layout(location = 0) in float v_pressure;
layout(location = 0) out vec4 out_mask;
layout(push_constant) uniform Push {
    vec2 canvas_size;
    float sharpness;
    float marker_mode;   // 1.0 = stadium nib
    float nib_angle;
    float nib_thickness; // fraction of diameter
    vec2 nib_half;       // half length along the nib
} pc;
void main() {
    vec2 p = gl_PointCoord * 2.0 - 1.0;
    float f;
    if (pc.marker_mode > 0.5) {
        float ca = cos(pc.nib_angle), sa = sin(pc.nib_angle);
        vec2 q = mat2(ca, -sa, sa, ca) * p;
        vec2 d = vec2(max(abs(q.x) - pc.nib_half.x, 0.0), q.y);
        float dist = length(d) - pc.nib_thickness;
        f = dist / max(pc.nib_thickness, 1e-6);
    } else {
        f = length(p) - 1.0;
    }
    float edge = 1.0 - pc.sharpness * 0.95;
    float a = 1.0 - smoothstep(-edge, edge, f);
    out_mask = vec4(vec3(a * v_pressure), 1.0);
}
