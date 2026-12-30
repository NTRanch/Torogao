// path.glsl — path piece evaluation shared by the dots
// and stamps vertex shaders. Pieces are straight runs or
// arcs with a turn rate; the walk is by spacing into
// instanced steps (see brush.rs, the spec's home).
struct Piece {
    vec2 a;        // line: from; arc: center
    vec2 b;        // line: to;   arc: unused
    float radius;  // arc only
    float start_angle;
    float turn_rate; // radians per px of arc length
    float length;
    float pressure_start;
    float pressure_end;
    int kind;      // 0 = line, 1 = arc
};

vec2 piece_point(Piece p, float d, out float heading, out float envelope) {
    float len = p.kind == 0 ? distance(p.a, p.b) : p.length;
    float t = len > 0.0 ? clamp(d / len, 0.0, 1.0) : 0.0;
    envelope = mix(p.pressure_start, p.pressure_end, t);
    if (p.kind == 0) {
        heading = atan(p.b.y - p.a.y, p.b.x - p.a.x);
        return mix(p.a, p.b, t);
    }
    float angle = p.start_angle + p.turn_rate * clamp(d, 0.0, len);
    heading = angle + (p.turn_rate < 0.0 ? -1.5707963 : 1.5707963);
    return p.a + p.radius * vec2(cos(angle), sin(angle));
}

// Hashed PRNG: splitmix64 over (seed, step index, salt).
// Deterministic per seed — the replay contract.
uint step_hash(uint seed, uint step, uint salt) {
    uint z = seed + 0x9E3779B9u + step * 0xBF58476Du + salt * 0x94D049BBu;
    z = (z ^ (z >> 30)) * 0xBF58476Du;
    z = (z ^ (z >> 27)) * 0x94D049BBu;
    return z ^ (z >> 31);
}
float step_u01(uint seed, uint step, uint salt) {
    return float(step_hash(seed, step, salt) >> 8) * (1.0 / 16777216.0);
}
