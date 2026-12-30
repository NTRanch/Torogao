// path.wgsl — path piece evaluation, WGSL form. Pieces
// are straight runs or arcs with a turn rate; the walk is
// by spacing into instanced steps (see brush.rs).
struct Piece {
    a: vec2<f32>,
    b: vec2<f32>,
    radius: f32,
    start_angle: f32,
    turn_rate: f32,
    length: f32,
    pressure_start: f32,
    pressure_end: f32,
    kind: i32,
};

fn piece_length(p: Piece) -> f32 {
    if (p.kind == 0) { return distance(p.a, p.b); }
    return p.length;
}

fn step_hash(seed: u32, step: u32, salt: u32) -> u32 {
    var z = seed + 0x9E3779B9u + step * 0xBF58476Du + salt * 0x94D049BBu;
    z = (z ^ (z >> 30)) * 0xBF58476Du;
    z = (z ^ (z >> 27)) * 0x94D049BBu;
    return z ^ (z >> 31);
}
fn step_u01(seed: u32, step: u32, salt: u32) -> f32 {
    return f32(step_hash(seed, step, salt) >> 8) * (1.0 / 16777216.0);
}
