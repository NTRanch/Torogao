//! Determinism: same input → byte-identical output, twice.

use lego::{BrickDims, Mesh, Params, brick_mesh, convert, parse_obj, write_placements};

const CUBE_OBJ: &str = "\
v -1.5 -1.5 -1.5
v 1.5 -1.5 -1.5
v 1.5 1.5 -1.5
v -1.5 1.5 -1.5
v -1.5 -1.5 1.5
v 1.5 -1.5 1.5
v 1.5 1.5 1.5
v -1.5 1.5 1.5
vt 0.0 0.0
vt 1.0 0.0
vt 1.0 1.0
vt 0.0 1.0
vt 0.0 0.0
vt 1.0 0.0
vt 1.0 1.0
vt 0.0 1.0
f 1/1 3/3 2/2
f 1/1 4/4 3/3
f 5/5 6/6 7/7
f 5/5 7/7 8/8
f 1/1 2/2 6/6
f 1/1 6/6 5/5
f 3/3 4/4 8/8
f 3/3 8/8 7/7
f 4/4 1/1 5/5
f 4/4 5/5 8/8
f 2/2 3/3 7/7
f 2/2 7/7 6/6
";

#[test]
fn twin_run_byte_identical() {
    let mesh = parse_obj(CUBE_OBJ).expect("fixture parses");
    let params = Params {
        brick_size: [1.0, 1.0, 1.0],
        resolution: 1.0,
        ..Default::default()
    };
    let first = write_placements(&convert(&mesh, &params).expect("converts"), &params);
    let second = write_placements(&convert(&mesh, &params).expect("converts"), &params);
    assert_eq!(first, second);
    assert!(first.starts_with("lego-placements/1\n"));
}

#[test]
fn brick_mesh_is_reproducible() {
    let a: Mesh = brick_mesh(&BrickDims::default()).expect("brick builds");
    let b: Mesh = brick_mesh(&BrickDims::default()).expect("brick builds");
    assert_eq!(a, b);
}

#[test]
fn parse_is_reproducible() {
    let a = parse_obj(CUBE_OBJ).expect("fixture parses");
    let b = parse_obj(CUBE_OBJ).expect("fixture parses");
    assert_eq!(a, b);
}
