//! Validation: the mechanism on fixtures whose answers are known
//! by construction.

use lego::{Mesh, Params, brick_mesh, convert, read_placements, write_placements};

/// A closed cube of half-size `h`, centred at the origin, with
/// corner UVs `((x/2h)+0.5, (y/2h)+0.5)` of the corner's vertex.
fn cube(h: f64) -> Mesh {
    let positions = vec![
        [-h, -h, -h],
        [h, -h, -h],
        [h, h, -h],
        [-h, h, -h],
        [-h, -h, h],
        [h, -h, h],
        [h, h, h],
        [-h, h, h],
    ];
    let triangles: Vec<[u32; 3]> = vec![
        [0, 2, 1],
        [0, 3, 2],
        [4, 5, 6],
        [4, 6, 7],
        [0, 1, 5],
        [0, 5, 4],
        [2, 3, 7],
        [2, 7, 6],
        [3, 0, 4],
        [3, 4, 7],
        [1, 2, 6],
        [1, 6, 5],
    ];
    let mut corner_uvs = Vec::new();
    for t in &triangles {
        for &vi in t {
            let p = positions[vi as usize];
            corner_uvs.push([p[0] / (2.0 * h) + 0.5, p[1] / (2.0 * h) + 0.5]);
        }
    }
    Mesh {
        positions,
        triangles,
        corner_uvs,
    }
}

fn unit_params() -> Params {
    Params {
        brick_size: [1.0, 1.0, 1.0],
        resolution: 1.0,
        brick_layers: 2.0,
        rotation: [0.0, 0.0, 0.0],
        require_closed: true,
    }
}

#[test]
fn cube_fills_solid_3x3x3() {
    // Cube [-1.5, 1.5]^3 at pitch 1: centres -1, 0, 1 per axis,
    // all strictly inside -> 27 placements, 9 per layer. The solid
    // fill (interior cells included) is the observed behaviour.
    let conv = convert(&cube(1.5), &unit_params()).expect("cube converts");
    assert_eq!(conv.placements.len(), 27);
    assert_eq!(conv.report.open_edges, 0);
    for k in -1..=1 {
        let layer = conv.placements.iter().filter(|p| p.cell[2] == k).count();
        assert_eq!(layer, 9, "layer {k}");
    }
    // Positions are exactly the cell centres.
    for p in &conv.placements {
        assert_eq!(
            p.position,
            [p.cell[0] as f64, p.cell[1] as f64, p.cell[2] as f64]
        );
    }
}

#[test]
fn colour_is_nearest_corner_uv() {
    let conv = convert(&cube(1.5), &unit_params()).expect("cube converts");
    let at = |cell: [i32; 3]| conv.placements.iter().find(|p| p.cell == cell).unwrap().uv;
    // Centre (1,1,1): unique nearest vertex (1.5,1.5,1.5) -> uv (1,1).
    assert_eq!(at([1, 1, 1]), [1.0, 1.0]);
    // Centre (-1,-1,-1): vertex (-1.5,-1.5,-1.5) -> uv (0,0).
    assert_eq!(at([-1, -1, -1]), [0.0, 0.0]);
    // Centre (0,0,0): every face is equidistant and every closest
    // point lands on a face diagonal, so all 12 triangles tie; the
    // lowest triangle index wins, and within it the corner tie
    // breaks to the lowest corner (vertex 0) -> uv (0,0).
    assert_eq!(at([0, 0, 0]), [0.0, 0.0]);
}

/// An L-shaped prism: cross-section (0,0),(3,0),(3,1),(1,1),(1,3),
/// (0,3) in xy, extruded over z in [0,1], then shifted by
/// (0.5, 0.5, 0.5) so grid centres fall strictly inside/outside.
fn l_prism() -> Mesh {
    let poly: [[f64; 2]; 6] = [
        [0.0, 0.0],
        [3.0, 0.0],
        [3.0, 1.0],
        [1.0, 1.0],
        [1.0, 3.0],
        [0.0, 3.0],
    ];
    let off = [0.5, 0.5, 0.5];
    let mut positions: Vec<[f64; 3]> = Vec::new();
    for z in [0.0, 1.0] {
        for p in poly {
            positions.push([p[0] + off[0], p[1] + off[1], z + off[2]]);
        }
    }
    // Vertex i is (poly[i], z=0.5); vertex 6+i is (poly[i], z=1.5).
    let mut triangles: Vec<[u32; 3]> = Vec::new();
    // Bottom fan (normal -z): fan around vertex 0, reversed winding.
    for i in 1..5 {
        triangles.push([0, (i + 1) as u32, i as u32]);
    }
    // Top fan (normal +z).
    for i in 1..5 {
        triangles.push([6, 6 + i as u32, 6 + (i + 1) as u32]);
    }
    // Walls: edge (i, i+1) of the polygon.
    for i in 0..6 {
        let j = (i + 1) % 6;
        let (a, b) = (i as u32, j as u32);
        let (a2, b2) = (a + 6, b + 6);
        triangles.push([a, b, b2]);
        triangles.push([a, b2, a2]);
    }
    let corner_uvs = vec![[0.0, 0.0]; 3 * triangles.len()];
    Mesh {
        positions,
        triangles,
        corner_uvs,
    }
}

#[test]
fn l_prism_places_only_the_l() {
    let conv = convert(&l_prism(), &unit_params()).expect("L converts");
    let mut cells: Vec<[i32; 3]> = conv.placements.iter().map(|p| p.cell).collect();
    cells.sort();
    // Centres at z=1; the (2..3, 2..3) notch stays empty.
    assert_eq!(
        cells,
        vec![[1, 1, 1], [1, 2, 1], [1, 3, 1], [2, 1, 1], [3, 1, 1]]
    );
}

#[test]
fn shipped_pitch_and_solid_fill() {
    // Default params are the shipped scene's: pitch (0.2, 0.2, 0.242).
    let params = Params::default();
    assert_eq!(params.pitch(), [0.2, 0.2, 1.21 * 0.2]);
    // A cube of half 0.55 at that pitch: x/y centres -0.4..0.4
    // (5 per axis), z centres -0.484..0.484 (5) -> 125 placements,
    // the middle of each layer fully interior (solid fill).
    let conv = convert(&cube(0.55), &params).expect("cube converts");
    assert_eq!(conv.placements.len(), 125);
    let layer0 = conv.placements.iter().filter(|p| p.cell[2] == 0).count();
    assert_eq!(layer0, 25);
}

#[test]
fn brick_geometry_matches_measured_dims() {
    let mesh = brick_mesh(&lego::BrickDims::default()).expect("brick builds");
    mesh.validate().expect("brick validates");
    let (min, max) = mesh.bounds();
    assert_eq!(min, [-0.5, -0.5, 0.0516]);
    assert_eq!(max, [0.5, 0.5, 1.4696]);
    // 12 box triangles + 24 segments x (2 side + 1 top + 1 bottom).
    assert_eq!(mesh.triangles.len(), 12 + 24 * 4);
    // The authored brick is closed (two interpenetrating solids,
    // each edge shared by exactly two triangles).
    assert_eq!(mesh.audit_closed().open_edges, 0);
}

#[test]
fn placement_file_round_trips() {
    let params = unit_params();
    let conv = convert(&cube(1.5), &params).expect("cube converts");
    let text = write_placements(&conv, &params);
    let (params2, placements) = read_placements(&text).expect("file parses");
    assert_eq!(params2.brick_size, params.brick_size);
    assert_eq!(params2.resolution, params.resolution);
    assert_eq!(placements.len(), conv.placements.len());
    for (a, b) in conv.placements.iter().zip(&placements) {
        assert_eq!(a.cell, b.cell);
        for axis in 0..3 {
            assert!((a.position[axis] - b.position[axis]).abs() < 1e-6);
        }
        for axis in 0..2 {
            assert!((a.uv[axis] - b.uv[axis]).abs() < 1e-6);
        }
    }
}
