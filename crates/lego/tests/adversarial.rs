//! Adversarial: hostile inputs are refused by name, never
//! silently converted.

use lego::{ConvertError, Mesh, MeshError, ObjError, Params, convert, parse_obj};

fn mesh(positions: Vec<[f64; 3]>, triangles: Vec<[u32; 3]>) -> Mesh {
    let corner_uvs = vec![[0.0, 0.0]; 3 * triangles.len()];
    Mesh {
        positions,
        triangles,
        corner_uvs,
    }
}

/// A closed unit cube [0, 2]^3 (8 verts, 12 tris).
fn closed_cube() -> Mesh {
    let positions = vec![
        [0.0, 0.0, 0.0],
        [2.0, 0.0, 0.0],
        [2.0, 2.0, 0.0],
        [0.0, 2.0, 0.0],
        [0.0, 0.0, 2.0],
        [2.0, 0.0, 2.0],
        [2.0, 2.0, 2.0],
        [0.0, 2.0, 2.0],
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
    mesh(positions, triangles)
}

#[test]
fn empty_mesh_refused() {
    let m = mesh(vec![], vec![]);
    assert_eq!(
        convert(&m, &Params::default()),
        Err(ConvertError::Mesh(MeshError::Empty))
    );
}

#[test]
fn faceless_mesh_refused() {
    let m = mesh(vec![[0.0, 0.0, 0.0]], vec![]);
    assert_eq!(
        convert(&m, &Params::default()),
        Err(ConvertError::Mesh(MeshError::NoFaces))
    );
}

#[test]
fn non_finite_vertex_refused() {
    let mut m = closed_cube();
    m.positions[3] = [f64::NAN, 0.0, 0.0];
    assert_eq!(
        convert(&m, &Params::default()),
        Err(ConvertError::Mesh(MeshError::NonFiniteVertex { index: 3 }))
    );
}

#[test]
fn open_mesh_refused_by_default_and_named() {
    // Remove the top face's two triangles: the four top rim edges
    // drop to one incident triangle each.
    let mut m = closed_cube();
    m.triangles.retain(|t| *t != [4, 5, 6] && *t != [4, 6, 7]);
    m.corner_uvs = vec![[0.0, 0.0]; 3 * m.triangles.len()];
    assert_eq!(
        convert(&m, &Params::default()),
        Err(ConvertError::MeshNotClosed { open_edges: 4 })
    );
    // The explicit waiver converts it, and the report carries the
    // openness instead of hiding it.
    let params = Params {
        require_closed: false,
        ..Default::default()
    };
    let conv = convert(&m, &params).expect("waived conversion succeeds");
    assert_eq!(conv.report.open_edges, 4);
}

#[test]
fn zero_and_negative_pitch_refused() {
    let m = closed_cube();
    let p = Params {
        brick_size: [1.0, 0.0, 1.21],
        ..Default::default()
    };
    assert_eq!(
        convert(&m, &p),
        Err(ConvertError::InvalidBrickSize {
            axis: 1,
            value: 0.0
        })
    );
    let p = Params {
        brick_size: [1.0, 1.0, -1.21],
        ..Default::default()
    };
    assert!(matches!(
        convert(&m, &p),
        Err(ConvertError::InvalidBrickSize { axis: 2, .. })
    ));
}

#[test]
fn bad_resolution_refused() {
    let m = closed_cube();
    for value in [0.0, -0.2, f64::NAN, f64::INFINITY] {
        let p = Params {
            resolution: value,
            ..Default::default()
        };
        assert!(
            matches!(convert(&m, &p), Err(ConvertError::InvalidResolution { .. })),
            "resolution {value} must be refused"
        );
    }
}

#[test]
fn oversized_grid_refused() {
    // A 3-unit cube at pitch 1e-6 asks for ~2.7e19 candidates.
    let m = closed_cube();
    let p = Params {
        brick_size: [1.0, 1.0, 1.0],
        resolution: 1e-6,
        ..Default::default()
    };
    assert!(matches!(
        convert(&m, &p),
        Err(ConvertError::GridTooLarge { .. })
    ));
}

#[test]
fn corner_centre_is_indeterminate_not_wrong() {
    // [0,2]^3 at pitch 1 puts a cell centre exactly on the cube's
    // corner (0,0,0): every axis ray grazes edges there, so the
    // conversion refuses that cell by name rather than guessing.
    let m = closed_cube();
    let p = Params {
        brick_size: [1.0, 1.0, 1.0],
        resolution: 1.0,
        ..Default::default()
    };
    assert_eq!(
        convert(&m, &p),
        Err(ConvertError::IndeterminateCell { cell: [0, 0, 0] })
    );
}

#[test]
fn obj_contract_violations_are_named() {
    assert_eq!(parse_obj(""), Err(ObjError::Empty));
    assert_eq!(
        parse_obj("v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n"),
        Err(ObjError::FaceMissingUv { line: 4 })
    );
    assert_eq!(
        parse_obj("v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nf -1/1 2/1 3/1\n"),
        Err(ObjError::NegativeIndex { line: 5 })
    );
    assert_eq!(
        parse_obj("v nan 0 0\n"),
        Err(ObjError::NonFinite { line: 1 })
    );
    assert!(matches!(
        parse_obj("v a b c\n"),
        Err(ObjError::BadNumber { line: 1, .. })
    ));
    assert_eq!(
        parse_obj("v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nf 1/1 2/1 9/1\n"),
        Err(ObjError::IndexOutOfRange { line: 5 })
    );
}
