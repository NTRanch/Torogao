//! Gate battery for torogao-nav: upstream fixture
//! expectations re-expressed (validation), plus
//! adversarial meshes and configs.
//!
//! The fixture sections encode the upstream Catch2
//! expectations from `Tests_RecastRasterization.cpp` and
//! `Tests_RecastFilter.cpp` (read as text from the oracle
//! clone), with the six recorded discrepancies (D1–D6)
//! cured: D1 the distinct same-area rcAddSpan section,
//! D2 the distinct low-hanging overlap section, D3 the
//! +10 re-check, D4 `filter_ledge` taking walkable height
//! and climb with the fixture passing (10, 5), D5 the
//! demo case files as byte-identical upstream copies
//! (parsed here in their verbatim format, headers and
//! flag fields included), D6 the rcAddSpan field mirroring
//! the upstream 4x4 / cellSize 1.0 / cellHeight 2.0 setup.

use torogao_nav::generate::{
    AreaMark, Heightfield, add_span, filter_ledge, filter_low_hanging, filter_low_height,
};
use torogao_nav::{Config, Mesh, NavMesh, SegMode, obj};

const NAV_OBJ: &str = include_str!("fixtures/nav_test.obj");
const NAV_CASES: &str = include_str!("fixtures/nav_mesh_test.txt");
const RAY_CASES: &str = include_str!("fixtures/raycast_test.txt");

fn spans_of(hf: &Heightfield, x: usize, z: usize) -> Vec<(u32, u32, u8)> {
    hf.column(x, z)
        .iter()
        .map(|s| (s.smin, s.smax, s.area))
        .collect()
}

/// D6: the rcAddSpan field mirrors the upstream setup:
/// 4x4 cells, cellSize 1.0, cellHeight 2.0, height 10.
fn field_rc_addspan() -> Heightfield {
    Heightfield::new(4, 4, [0.0, 0.0, 0.0], [4.0, 20.0, 4.0], 1.0, 2.0)
}

fn field_1x1() -> Heightfield {
    Heightfield::new(1, 1, [0.0, 0.0, 0.0], [1.0, 1.0, 1.0], 1.0, 1.0)
}

fn approx(a: f32, b: f32, eps: f32) -> bool {
    (a - b).abs() <= eps
}

fn dist3(a: [f32; 3], b: [f32; 3]) -> f32 {
    let d = [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt()
}

/// A flat XZ plane of the given half-size at height y,
/// wound for an upward normal.
fn plane_mesh(half: f32, y: f32) -> Mesh {
    let mut mesh = Mesh::new();
    mesh.verts = vec![
        [-half, y, -half],
        [-half, y, half],
        [half, y, half],
        [half, y, -half],
    ];
    mesh.tris = vec![[0, 1, 2], [0, 2, 3]];
    mesh
}

/// A rectangular plane over an explicit XZ range.
fn plane_rect(x0: f32, x1: f32, z0: f32, z1: f32, y: f32) -> Mesh {
    let mut mesh = Mesh::new();
    mesh.verts = vec![[x0, y, z0], [x0, y, z1], [x1, y, z1], [x1, y, z0]];
    mesh.tris = vec![[0, 1, 2], [0, 2, 3]];
    mesh
}

/// Appends an axis-aligned box (12 triangles, outward
/// normals) to a mesh.
fn add_box(mesh: &mut Mesh, min: [f32; 3], max: [f32; 3]) {
    let (x0, y0, z0) = (min[0], min[1], min[2]);
    let (x1, y1, z1) = (max[0], max[1], max[2]);
    let quads: [[[f32; 3]; 4]; 6] = [
        // top (+Y)
        [[x0, y1, z0], [x0, y1, z1], [x1, y1, z1], [x1, y1, z0]],
        // bottom (-Y)
        [[x0, y0, z0], [x1, y0, z0], [x1, y0, z1], [x0, y0, z1]],
        // north (-Z)
        [[x0, y0, z0], [x0, y1, z0], [x1, y1, z0], [x1, y0, z0]],
        // south (+Z)
        [[x0, y0, z1], [x1, y0, z1], [x1, y1, z1], [x0, y1, z1]],
        // west (-X)
        [[x0, y0, z0], [x0, y0, z1], [x0, y1, z1], [x0, y1, z0]],
        // east (+X)
        [[x1, y0, z0], [x1, y1, z0], [x1, y1, z1], [x1, y0, z1]],
    ];
    for quad in quads {
        let base = mesh.verts.len() as u32;
        mesh.verts.extend_from_slice(&quad);
        mesh.tris.push([base, base + 1, base + 2]);
        mesh.tris.push([base, base + 2, base + 3]);
    }
}

/// Floor with a wall across x = 0, leaving a gap at
/// z in (-2, 2).
fn wall_scene() -> Mesh {
    let mut mesh = plane_mesh(10.0, 0.0);
    add_box(&mut mesh, [-0.3, 0.0, -10.0], [0.3, 3.0, -2.0]);
    add_box(&mut mesh, [-0.3, 0.0, 2.0], [0.3, 3.0, 10.0]);
    mesh
}

// ----------------------------------------------------------------
// Upstream fixtures: rcAddSpan
// ----------------------------------------------------------------

#[test]
fn add_span_fixtures() {
    // Add a span to an empty heightfield.
    let mut hf = field_rc_addspan();
    add_span(&mut hf, 0, 0, 0, 1, 42, 1);
    assert_eq!(spans_of(&hf, 0, 0), vec![(0, 1, 42)]);

    // Zero-size and inverted spans do nothing.
    let mut hf = field_rc_addspan();
    add_span(&mut hf, 0, 0, 0, 0, 42, 1);
    add_span(&mut hf, 0, 0, 1, 0, 42, 1);
    assert_eq!(spans_of(&hf, 0, 0), vec![]);

    // Two spans that are not touching are not merged.
    let mut hf = field_rc_addspan();
    add_span(&mut hf, 0, 0, 0, 1, 42, 1);
    add_span(&mut hf, 0, 0, 2, 3, 42, 1);
    assert_eq!(spans_of(&hf, 0, 0), vec![(0, 1, 42), (2, 3, 42)]);

    // Different area ids within the flag merge threshold
    // (tops within 1): merged, highest area id wins.
    let mut hf = field_rc_addspan();
    add_span(&mut hf, 0, 0, 0, 1, 42, 1);
    add_span(&mut hf, 0, 0, 1, 2, 24, 1);
    assert_eq!(spans_of(&hf, 0, 0), vec![(0, 2, 42)]);

    // Outside the threshold: the incoming area wins.
    let mut hf = field_rc_addspan();
    add_span(&mut hf, 0, 0, 0, 1, 42, 1);
    add_span(&mut hf, 0, 0, 1, 8, 24, 1);
    assert_eq!(spans_of(&hf, 0, 0), vec![(0, 8, 24)]);

    // D1: add a span that gets merged with an existing
    // span (the same-area section the first transcription
    // missed).
    let mut hf = field_rc_addspan();
    add_span(&mut hf, 0, 0, 0, 1, 42, 1);
    add_span(&mut hf, 0, 0, 1, 2, 42, 1);
    assert_eq!(spans_of(&hf, 0, 0), vec![(0, 2, 42)]);

    // A span that merges with two spans above and below.
    let mut hf = field_rc_addspan();
    add_span(&mut hf, 0, 0, 0, 1, 42, 1);
    add_span(&mut hf, 0, 0, 2, 3, 42, 1);
    add_span(&mut hf, 0, 0, 1, 2, 42, 1);
    assert_eq!(spans_of(&hf, 0, 0), vec![(0, 3, 42)]);

    // A span inside another changes nothing.
    let mut hf = field_rc_addspan();
    add_span(&mut hf, 0, 0, 0, 8, 42, 1);
    add_span(&mut hf, 0, 0, 2, 3, 42, 1);
    assert_eq!(spans_of(&hf, 0, 0), vec![(0, 8, 42)]);

    // Overlapping spans merge to the union.
    let mut hf = field_rc_addspan();
    add_span(&mut hf, 0, 0, 0, 4, 42, 1);
    add_span(&mut hf, 0, 0, 2, 6, 42, 1);
    assert_eq!(spans_of(&hf, 0, 0), vec![(0, 6, 42)]);

    // Spans stay insertion-sorted.
    let mut hf = field_rc_addspan();
    add_span(&mut hf, 0, 0, 2, 3, 42, 1);
    add_span(&mut hf, 0, 0, 0, 1, 42, 1);
    add_span(&mut hf, 0, 0, 6, 7, 42, 1);
    assert_eq!(
        spans_of(&hf, 0, 0),
        vec![(0, 1, 42), (2, 3, 42), (6, 7, 42)]
    );
}

// ----------------------------------------------------------------
// Upstream fixtures: span filters
// ----------------------------------------------------------------

#[test]
fn filter_low_hanging_fixtures() {
    // Span with no spans above it is unchanged.
    let mut hf = field_1x1();
    add_span(&mut hf, 0, 0, 0, 1, 1, 1);
    filter_low_hanging(&mut hf, 5);
    assert_eq!(spans_of(&hf, 0, 0), vec![(0, 1, 1)]);

    // Span above higher than the climb (top-to-top 6 > 5)
    // is unchanged...
    let mut hf = field_1x1();
    add_span(&mut hf, 0, 0, 0, 1, 1, 1);
    add_span(&mut hf, 0, 0, 6, 7, 0, 1);
    filter_low_hanging(&mut hf, 5);
    assert_eq!(spans_of(&hf, 0, 0), vec![(0, 1, 1), (6, 7, 0)]);

    // D3: ...and still unchanged after the +10 re-check
    // (upper span shifted to 16..17).
    let mut hf = field_1x1();
    add_span(&mut hf, 0, 0, 0, 1, 1, 1);
    add_span(&mut hf, 0, 0, 16, 17, 0, 1);
    filter_low_hanging(&mut hf, 5);
    assert_eq!(spans_of(&hf, 0, 0), vec![(0, 1, 1), (16, 17, 0)]);

    // Low obstacle within the climb (top-to-top 5 <= 5)
    // is marked walkable with the floor's area.
    let mut hf = field_1x1();
    add_span(&mut hf, 0, 0, 0, 1, 1, 1);
    add_span(&mut hf, 0, 0, 5, 6, 0, 1);
    filter_low_hanging(&mut hf, 5);
    assert_eq!(spans_of(&hf, 0, 0), vec![(0, 1, 1), (5, 6, 1)]);

    // D2: the distinct overlap section — second span at
    // smin = 2 + (climb - 1) = 6 (its base overlaps the
    // climb distance measured from the first span's base)
    // is NOT changed.
    let mut hf = field_1x1();
    add_span(&mut hf, 0, 0, 0, 1, 1, 1);
    add_span(&mut hf, 0, 0, 2 + (5 - 1), 2 + (5 - 1) + 1, 0, 1);
    filter_low_hanging(&mut hf, 5);
    assert_eq!(spans_of(&hf, 0, 0), vec![(0, 1, 1), (6, 7, 0)]);

    // Only the first of multiple low obstacles is marked:
    // the promotion does not chain.
    let mut hf = field_1x1();
    add_span(&mut hf, 0, 0, 0, 1, 1, 1);
    let mut smax = 1u32;
    for _ in 0..9 {
        let smin = smax + (5 - 1);
        add_span(&mut hf, 0, 0, smin, smin + 1, 0, 1);
        smax = smin + 1;
    }
    filter_low_hanging(&mut hf, 5);
    let areas: Vec<u8> = spans_of(&hf, 0, 0).iter().map(|s| s.2).collect();
    assert_eq!(areas, vec![1, 1, 0, 0, 0, 0, 0, 0, 0, 0]);
}

#[test]
fn filter_low_height_fixtures() {
    // Nothing above: unchanged.
    let mut hf = field_1x1();
    add_span(&mut hf, 0, 0, 0, 1, 1, 1);
    filter_low_height(&mut hf, 5);
    assert_eq!(spans_of(&hf, 0, 0), vec![(0, 1, 1)]);

    // Lots of room above (ceiling 10, headroom 9 >= 5):
    // unchanged.
    let mut hf = field_1x1();
    add_span(&mut hf, 0, 0, 0, 1, 1, 1);
    add_span(&mut hf, 0, 0, 10, 11, 0, 1);
    filter_low_height(&mut hf, 5);
    assert_eq!(spans_of(&hf, 0, 0), vec![(0, 1, 1), (10, 11, 0)]);

    // Low overhead (ceiling 3, headroom 2 < 5): the floor
    // span is marked unwalkable.
    let mut hf = field_1x1();
    add_span(&mut hf, 0, 0, 0, 1, 1, 1);
    add_span(&mut hf, 0, 0, 3, 4, 0, 1);
    filter_low_height(&mut hf, 5);
    assert_eq!(spans_of(&hf, 0, 0), vec![(0, 1, 0), (3, 4, 0)]);
}

#[test]
fn filter_ledge_fixtures() {
    // D4: the upstream case sets walkableHeight = 10 and
    // walkableClimb = 5; the filter takes both.
    let mut hf = Heightfield::new(10, 10, [0.0, 0.0, 0.0], [10.0, 1.0, 10.0], 1.0, 1.0);
    for z in 0..10 {
        for x in 0..10 {
            add_span(&mut hf, x, z, 0, 1, 1, 1);
        }
    }
    filter_ledge(&mut hf, 10, 5);
    for z in 0..10 {
        for x in 0..10 {
            let spans = spans_of(&hf, x, z);
            assert_eq!(spans.len(), 1);
            if x == 0 || z == 0 || x == 9 || z == 9 {
                assert_eq!(
                    spans[0].2, 0,
                    "border span at ({x}, {z}) must be unwalkable"
                );
            } else {
                assert_eq!(
                    spans[0].2, 1,
                    "interior span at ({x}, {z}) must stay walkable"
                );
            }
        }
    }
}

// ----------------------------------------------------------------
// Behaviour gates
// ----------------------------------------------------------------

#[test]
fn flat_plane_builds_and_paths_are_straight() {
    let mesh = plane_mesh(5.0, 0.0);
    let nav = NavMesh::build(&mesh, &Config::default()).expect("plane must build");
    assert!(!nav.polys().is_empty());
    let path = nav
        .find_path([-4.0, 0.0, -4.0], [4.0, 0.0, 4.0])
        .expect("path across the plane");
    assert!(path.points.len() >= 2);
    let first = path.points[0];
    let last = path.points[path.points.len() - 1];
    assert!(dist3(first, [-4.0, 0.0, -4.0]) < 0.35);
    assert!(dist3(last, [4.0, 0.0, 4.0]) < 0.35);
    // Every point lies on the straight line first -> last
    // (cross-track distance in XZ).
    let (dx, dz) = (last[0] - first[0], last[2] - first[2]);
    let len = (dx * dx + dz * dz).sqrt();
    for point in &path.points {
        let cross = ((point[0] - first[0]) * dz - (point[2] - first[2]) * dx).abs() / len;
        assert!(cross < 0.05, "point {point:?} strays {cross} from the line");
        assert!(
            approx(point[1], 0.0, 0.05),
            "plane path height drifted: {point:?}"
        );
    }
    let straight = dist3([-4.0, 0.0, -4.0], [4.0, 0.0, 4.0]);
    assert!(approx(path.cost, straight, straight * 0.05));
}

#[test]
fn raycast_and_move_along_surface_on_plane() {
    let mesh = plane_mesh(5.0, 0.0);
    let nav = NavMesh::build(&mesh, &Config::default()).expect("plane must build");
    let hit = nav
        .raycast([-4.0, 0.0, 0.0], [4.0, 0.0, 0.0])
        .expect("raycast runs");
    assert!(!hit.hit, "open plane raycast must not hit");
    assert!(approx(hit.t, 1.0, 1e-6));
    assert!(!hit.visited.is_empty());

    let (rest, visited) = nav
        .move_along_surface([-4.0, 0.0, 0.0], [4.0, 0.0, 0.0])
        .expect("move runs");
    assert!(dist3(rest, [4.0, 0.0, 0.0]) < 0.05);
    assert!(!visited.is_empty());

    // Moving toward a point off the mesh clamps onto the
    // surface.
    let (rest, _) = nav
        .move_along_surface([-4.0, 0.0, 0.0], [20.0, 0.0, 0.0])
        .expect("clamped move runs");
    assert!(rest[0] <= 5.0 && rest[0] > 3.5, "clamped at {rest:?}");
}

#[test]
fn wall_blocks_and_gap_passes() {
    let mesh = wall_scene();
    let nav = NavMesh::build(&mesh, &Config::default()).expect("wall scene must build");
    // The direct ray is blocked by the wall.
    let hit = nav
        .raycast([-5.0, 0.0, 5.0], [5.0, 0.0, 5.0])
        .expect("raycast runs");
    assert!(hit.hit, "the wall must block the direct ray");
    assert!(hit.t > 0.0 && hit.t < 1.0);
    // The path detours through the gap at z in (-2, 2).
    let path = nav
        .find_path([-5.0, 0.0, 5.0], [5.0, 0.0, 5.0])
        .expect("path through the gap");
    let through_gap = path
        .points
        .iter()
        .any(|p| p[0].abs() < 1.5 && p[2].abs() < 2.5);
    assert!(through_gap, "path must pass the gap: {:?}", path.points);
    let straight = dist3([-5.0, 0.0, 5.0], [5.0, 0.0, 5.0]);
    assert!(
        path.cost > straight,
        "detour must cost more than the straight line"
    );
}

#[test]
fn off_mesh_connection_bridges_a_gap() {
    let mut mesh = plane_rect(-10.0, -2.0, -5.0, 5.0, 0.0);
    let right = plane_rect(2.0, 10.0, -5.0, 5.0, 0.0);
    let base = mesh.verts.len() as u32;
    mesh.verts.extend_from_slice(&right.verts);
    mesh.tris.extend(
        right
            .tris
            .iter()
            .map(|t| [t[0] + base, t[1] + base, t[2] + base]),
    );
    let mut nav = NavMesh::build(&mesh, &Config::default()).expect("two planes must build");
    assert!(
        nav.find_path([-5.0, 0.0, 0.0], [5.0, 0.0, 0.0]).is_err(),
        "no path may exist across the gap before the connection"
    );
    nav.add_off_mesh_connection(torogao_nav::OffMeshConn {
        start: [-2.5, 0.0, 0.0],
        end: [2.5, 0.0, 0.0],
        radius: 1.5,
        bidirectional: true,
        area: 1,
    })
    .expect("connection attaches");
    let path = nav
        .find_path([-5.0, 0.0, 0.0], [5.0, 0.0, 0.0])
        .expect("path across the connection");
    assert!(
        path.points
            .iter()
            .any(|p| dist3(*p, [-2.5, 0.0, 0.0]) < 0.01),
        "path must enter at the connection start: {:?}",
        path.points
    );
    assert!(
        path.points
            .iter()
            .any(|p| dist3(*p, [2.5, 0.0, 0.0]) < 0.01),
        "path must exit at the connection end: {:?}",
        path.points
    );
}

#[test]
fn area_marking_box_and_cylinder() {
    let mesh = plane_mesh(10.0, 0.0);
    let marks = [
        AreaMark::Box {
            min: [-2.0, -1.0, -2.0],
            max: [2.0, 1.0, 2.0],
            area: 7,
        },
        AreaMark::Cylinder {
            center: [6.0, 0.0, 6.0],
            radius: 1.5,
            y_min: -1.0,
            y_max: 1.0,
            area: 9,
        },
    ];
    let nav = NavMesh::build_with_marks(&mesh, &Config::default(), &marks)
        .expect("marked plane must build");
    let area_at = |point: [f32; 3]| -> u8 {
        let (poly, _) = nav
            .find_nearest_poly(point, [0.6, 2.0, 0.6])
            .expect("polygon near point");
        nav.polys()[poly as usize].area
    };
    assert_eq!(
        area_at([0.0, 0.0, 0.0]),
        7,
        "box centre must carry the box area"
    );
    assert_eq!(
        area_at([6.0, 0.0, 6.0]),
        9,
        "cylinder centre must carry the cylinder area"
    );
    assert_eq!(
        area_at([-8.0, 0.0, -8.0]),
        1,
        "unmarked floor keeps the walkable area"
    );
}

#[test]
fn sliced_search_matches_whole_search() {
    let mesh = wall_scene();
    let nav = NavMesh::build(&mesh, &Config::default()).expect("wall scene must build");
    let whole = nav
        .find_path([-5.0, 0.0, 5.0], [5.0, 0.0, 5.0])
        .expect("whole search");
    let mut sliced = nav
        .sliced_search([-5.0, 0.0, 5.0], [5.0, 0.0, 5.0])
        .expect("sliced search starts");
    let mut status = sliced.step(1);
    let mut guard = 0usize;
    while status == torogao_nav::SlicedStatus::Working {
        status = sliced.step(1);
        guard += 1;
        assert!(guard < 100_000, "sliced search must terminate");
    }
    assert_eq!(status, torogao_nav::SlicedStatus::Success);
    assert_eq!(sliced.corridor(), whole.polys.as_slice());
    let points = nav.straight_path(sliced.corridor(), sliced.start_point(), sliced.end_point());
    let mut cost = 0.0f32;
    for pair in points.windows(2) {
        cost += dist3(pair[0], pair[1]);
    }
    assert!(approx(cost, whole.cost, 1e-3));
}

#[test]
fn segmentation_modes_build() {
    for mode in [SegMode::Monotone, SegMode::Layers] {
        let config = Config {
            segmentation: mode,
            ..Config::default()
        };
        let mesh = plane_mesh(5.0, 0.0);
        let nav = NavMesh::build(&mesh, &config).expect("plane builds in every mode");
        nav.find_path([-4.0, 0.0, -4.0], [4.0, 0.0, 4.0])
            .expect("path exists in every mode");
    }
}

#[test]
fn tiled_build_links_across_tiles() {
    let config = Config {
        tile_size_cells: 16,
        ..Config::default()
    };
    let mesh = plane_rect(-20.0, 20.0, -2.0, 2.0, 0.0);
    let nav = NavMesh::build(&mesh, &config).expect("strip must build");
    assert!(
        nav.tiles().len() >= 3,
        "strip spans several tiles: {}",
        nav.tiles().len()
    );
    let any_cross = nav.links().iter().flatten().any(|link| link.cross_tile);
    assert!(any_cross, "some link must cross a tile boundary");
    nav.find_path([-18.0, 0.0, 0.0], [18.0, 0.0, 0.0])
        .expect("path crosses the tiles");
}

#[test]
fn ramp_heights_follow_source() {
    // A ramp rising 5 units over 10 in +x (26.6 degrees).
    let mut mesh = Mesh::new();
    mesh.verts = vec![
        [-5.0, 0.0, -5.0],
        [-5.0, 0.0, 5.0],
        [5.0, 5.0, 5.0],
        [5.0, 5.0, -5.0],
    ];
    mesh.tris = vec![[0, 1, 2], [0, 2, 3]];
    let nav = NavMesh::build(&mesh, &Config::default()).expect("ramp must build");
    let path = nav
        .find_path([-4.0, 0.5, 0.0], [4.0, 4.5, 0.0])
        .expect("path up the ramp");
    for point in &path.points {
        let expected = (point[0] + 5.0) / 2.0;
        assert!(
            approx(point[1], expected, 0.35),
            "ramp height at {point:?} should be near {expected}"
        );
    }
}

// ----------------------------------------------------------------
// Demo TestCases (byte-identical upstream fixtures, D5)
// ----------------------------------------------------------------

fn parse_cases(text: &str, tag: &str) -> Vec<([f32; 3], [f32; 3])> {
    let mut out = Vec::new();
    for line in text.lines() {
        let tokens: Vec<&str> = line.split_whitespace().collect();
        if tokens.len() >= 7 && tokens[0] == tag {
            let nums: Vec<f32> = tokens[1..7]
                .iter()
                .map(|t| t.parse::<f32>().expect("case coordinate parses"))
                .collect();
            out.push(([nums[0], nums[1], nums[2]], [nums[3], nums[4], nums[5]]));
        }
    }
    out
}

#[test]
fn demo_test_cases_nav_mesh() {
    let mesh = obj::parse_str(NAV_OBJ).expect("fixture OBJ parses");
    let nav = NavMesh::build(&mesh, &Config::default()).expect("demo mesh must build");
    let cases = parse_cases(NAV_CASES, "pf");
    assert_eq!(cases.len(), 21, "the upstream file holds 21 pf cases");
    let mut reachable = 0usize;
    for (start, end) in &cases {
        let Ok(path) = nav.find_path(*start, *end) else {
            continue;
        };
        reachable += 1;
        let straight = dist3(*start, *end);
        assert!(
            path.cost >= 0.95 * straight - 1e-3,
            "case {start:?} -> {end:?}: cost {} below the straight line {straight}",
            path.cost
        );
        assert!(
            path.cost <= 4.0 * straight + 10.0,
            "case {start:?} -> {end:?}: cost {} unreasonably above {straight}",
            path.cost
        );
        // Segment midpoints stay on the mesh.
        for pair in path.points.windows(2) {
            let mid = [
                (pair[0][0] + pair[1][0]) / 2.0,
                (pair[0][1] + pair[1][1]) / 2.0,
                (pair[0][2] + pair[1][2]) / 2.0,
            ];
            let (_, closest) = nav
                .find_nearest_poly(mid, [0.6, 2.5, 0.6])
                .expect("path midpoint must have a nearby polygon");
            assert!(
                dist3(mid, closest) <= 1.0,
                "case {start:?} -> {end:?}: midpoint {mid:?} strays from the mesh"
            );
        }
    }
    assert!(
        reachable * 4 >= cases.len() * 3,
        "at least 3/4 of demo cases must be reachable, got {reachable}/{}",
        cases.len()
    );

    // Raycast cases as self-consistency checks.
    let rays = parse_cases(RAY_CASES, "rc");
    assert_eq!(rays.len(), 4, "the upstream file holds 4 rc cases");
    for (start, end) in &rays {
        let hit = nav.raycast(*start, *end).expect("raycast runs");
        assert!(!hit.visited.is_empty());
        if hit.hit {
            assert!(
                hit.t > 0.0 && hit.t <= 1.0,
                "hit fraction in range: {}",
                hit.t
            );
        } else {
            assert!(approx(hit.t, 1.0, 1e-6));
        }
    }
}

#[test]
fn twin_run_determinism() {
    let mesh = obj::parse_str(NAV_OBJ).expect("fixture OBJ parses");
    let first = NavMesh::build(&mesh, &Config::default()).expect("first build");
    let second = NavMesh::build(&mesh, &Config::default()).expect("second build");
    assert_eq!(first.to_bytes(), second.to_bytes());
    assert_eq!(first.dump(), second.dump());
}

// ----------------------------------------------------------------
// Adversarial
// ----------------------------------------------------------------

#[test]
fn adversarial_meshes_and_configs() {
    let plane = plane_mesh(5.0, 0.0);
    // Hostile configs are typed TG-NAV-CONFIG refusals.
    let bad_configs: Vec<Config> = vec![
        Config {
            cell_size: 0.0,
            ..Config::default()
        },
        Config {
            cell_size: -1.0,
            ..Config::default()
        },
        Config {
            cell_size: f32::NAN,
            ..Config::default()
        },
        Config {
            cell_height: 0.0,
            ..Config::default()
        },
        Config {
            agent_radius: -0.5,
            ..Config::default()
        },
        Config {
            agent_max_slope_deg: 91.0,
            ..Config::default()
        },
        Config {
            max_verts_per_poly: 2,
            ..Config::default()
        },
    ];
    for config in &bad_configs {
        let err = NavMesh::build(&plane, config).expect_err("hostile config must refuse");
        assert_eq!(err.code, "TG-NAV-CONFIG", "{config:?}");
    }

    // Empty mesh.
    let err = NavMesh::build(&Mesh::new(), &Config::default()).expect_err("empty mesh refuses");
    assert_eq!(err.code, "TG-NAV-EMPTY");

    // Bad index.
    let mut bad = Mesh::new();
    bad.verts = vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]];
    bad.tris = vec![[0, 1, 5]];
    let err = NavMesh::build(&bad, &Config::default()).expect_err("bad index refuses");
    assert_eq!(err.code, "TG-NAV-MESH");

    // NaN vertex.
    let mut nan = Mesh::new();
    nan.verts = vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, f32::NAN, 1.0]];
    nan.tris = vec![[0, 1, 2]];
    let err = NavMesh::build(&nan, &Config::default()).expect_err("NaN vertex refuses");
    assert_eq!(err.code, "TG-NAV-MESH");

    // Degenerate (zero-area) triangle only: nothing
    // rasterises, so the build is empty.
    let mut degenerate = Mesh::new();
    degenerate.verts = vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [2.0, 0.0, 0.0]];
    degenerate.tris = vec![[0, 1, 2]];
    let err =
        NavMesh::build(&degenerate, &Config::default()).expect_err("degenerate mesh is empty");
    assert_eq!(err.code, "TG-NAV-EMPTY");

    // A vertical wall only: no walkable slope anywhere.
    let mut wall = Mesh::new();
    wall.verts = vec![
        [0.0, 0.0, 0.0],
        [0.0, 3.0, 0.0],
        [10.0, 3.0, 0.0],
        [10.0, 0.0, 0.0],
    ];
    wall.tris = vec![[0, 1, 2], [0, 2, 3]];
    let err = NavMesh::build(&wall, &Config::default()).expect_err("vertical wall is empty");
    assert_eq!(err.code, "TG-NAV-EMPTY");

    // A single horizontal triangle builds.
    let mut single = Mesh::new();
    single.verts = vec![[0.0, 0.0, 0.0], [0.0, 0.0, 10.0], [10.0, 0.0, 10.0]];
    single.tris = vec![[0, 1, 2]];
    let nav = NavMesh::build(&single, &Config::default()).expect("single triangle builds");
    assert!(!nav.polys().is_empty());

    // Agent radius larger than the mesh: erosion removes
    // everything.
    let tiny = plane_mesh(1.0, 0.0);
    let err = NavMesh::build(&tiny, &Config::default()).expect_err("over-eroded mesh is empty");
    assert_eq!(err.code, "TG-NAV-EMPTY");

    // An unclosed mesh (floor plus two walls, no lid)
    // builds fine.
    let mut open = plane_mesh(5.0, 0.0);
    add_box(&mut open, [-5.0, 0.0, -5.0], [-4.7, 2.0, 5.0]);
    add_box(&mut open, [4.7, 0.0, -5.0], [5.0, 2.0, 5.0]);
    NavMesh::build(&open, &Config::default()).expect("unclosed mesh builds");
}
