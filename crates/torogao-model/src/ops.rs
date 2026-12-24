//! Mesh operations: pure functions from mesh values to new
//! mesh values (clean-room formulations of the documented
//! Sculta operator set).
//!
//! Every operation returns `Result<Mesh, OpError>` and
//! refuses by name on bad input — an empty merge, an
//! out-of-range array count, an inset that would invert a
//! face. `bevel` and `shell` additionally run
//! `mesh::check_invariants` on their result and refuse by
//! name when it fails, so a caller never receives a silently
//! broken solid from them. Materials are preserved through
//! every operation; `merge` unifies material tables by name.

use std::collections::{BTreeMap, BTreeSet};

use crate::document::OpError;
use crate::mesh::{Face, Mesh, MorphTarget, check_invariants};
use crate::prims::Axis;
use crate::selector::{FaceDir, Selector, resolve_faces};

// ----------------------------------------------------------------
// Small vector helpers (mesh.rs keeps its own private copies).
// ----------------------------------------------------------------

type V3 = [f64; 3];

fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn scale(a: V3, s: f64) -> V3 {
    [a[0] * s, a[1] * s, a[2] * s]
}

fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn norm(a: V3) -> f64 {
    dot(a, a).sqrt()
}

fn unit(a: V3) -> Option<V3> {
    let n = norm(a);
    if n.is_finite() && n > 1e-300 {
        Some(scale(a, 1.0 / n))
    } else {
        None
    }
}

fn refused(why: String) -> OpError {
    OpError::Refused(why)
}

fn check_finite(name: &str, v: f64) -> Result<(), OpError> {
    if !v.is_finite() {
        return Err(refused(format!("{name} must be finite, got {v}")));
    }
    Ok(())
}

/// Axis-aligned bounding box `(min, max)`; refuses on a mesh
/// with no vertices.
fn bbox(mesh: &Mesh) -> Result<(V3, V3), OpError> {
    if mesh.verts.is_empty() {
        return Err(refused("mesh has no vertices".to_string()));
    }
    let mut lo = mesh.verts[0];
    let mut hi = mesh.verts[0];
    for v in &mesh.verts {
        for k in 0..3 {
            lo[k] = lo[k].min(v[k]);
            hi[k] = hi[k].max(v[k]);
        }
    }
    Ok((lo, hi))
}

fn axis_index(axis: Axis) -> usize {
    match axis {
        Axis::X => 0,
        Axis::Y => 1,
        Axis::Z => 2,
    }
}

/// Translate a mesh, preserving faces, materials and UVs.
/// Skin data is bind-space independent and carries unchanged.
fn translated(mesh: &Mesh, delta: V3) -> Mesh {
    Mesh {
        verts: mesh
            .verts
            .iter()
            .map(|v| [v[0] + delta[0], v[1] + delta[1], v[2] + delta[2]])
            .collect(),
        faces: mesh.faces.clone(),
        materials: mesh.materials.clone(),
        uvs: mesh.uvs.clone(),
        uvs1: mesh.uvs1.clone(),
        targets: mesh.targets.clone(),
        weights: mesh.weights.clone(),
        skin: mesh.skin,
        joints: mesh.joints.clone(),
        skin_weights: mesh.skin_weights.clone(),
    }
}

// ----------------------------------------------------------------
// Merge and transforms
// ----------------------------------------------------------------

/// Concatenate meshes into one: vertex indices are offset per
/// input, and material tables are merged by name (the first
/// material with a given name wins; face `mat` indices are
/// remapped into the merged table).
///
/// Refusals: an empty input slice.
pub fn merge(meshes: &[Mesh]) -> Result<Mesh, OpError> {
    if meshes.is_empty() {
        return Err(refused("merge needs at least one mesh".to_string()));
    }
    // UV rule: the merged mesh carries UVs exactly when EVERY
    // input does (concatenated in input order). A mixed merge
    // clears the set — a parallel array cannot be half-present
    // — and the DSL stage layer reports that clear in its
    // observation lines. The second UV set follows the same
    // rule independently.
    let carry_uvs = meshes.iter().all(|m| m.uvs.is_some());
    let carry_uvs1 = meshes.iter().all(|m| m.uvs1.is_some());
    // Skin rule: the merged mesh keeps a skin binding exactly
    // when EVERY input binds the SAME skeleton index and
    // every input carries its joint/weight arrays (which
    // concatenate in input order, parallel to the verts).
    // Anything else clears the binding and the arrays — the
    // DSL stage layer reports the clear.
    let skin0 = meshes[0].skin;
    let carry_skin = skin0.is_some()
        && meshes.iter().all(|m| {
            m.skin == skin0 && m.joints.is_some() && m.skin_weights.is_some()
        });
    // Morph rule: the merged mesh carries targets exactly
    // when EVERY input carries the same target name sequence
    // (deltas concatenate per input, parallel to the
    // concatenated verts). Any mismatch — different names,
    // different counts, or a target-less input beside a
    // target-carrying one — refuses by name rather than
    // dropping data. The merged default weights are the
    // first input's (inputs authored from one base agree;
    // copies in array/radial are identical by construction).
    let first_names: Vec<&str> = meshes[0].targets.iter().map(|t| t.name.as_str()).collect();
    for (i, m) in meshes.iter().enumerate().skip(1) {
        let names: Vec<&str> = m.targets.iter().map(|t| t.name.as_str()).collect();
        if names != first_names {
            return Err(refused(format!(
                "merge refused: morph target name sets differ (input 0 has [{}], input {i} has [{}]); merge concatenates targets only when the name sets match",
                first_names.join(", "),
                names.join(", ")
            )));
        }
    }
    let mut targets: Vec<crate::mesh::MorphTarget> = first_names
        .iter()
        .map(|n| crate::mesh::MorphTarget {
            name: (*n).to_string(),
            pos_deltas: Vec::new(),
        })
        .collect();
    let mut verts: Vec<V3> = Vec::new();
    let mut uvs: Option<Vec<[f32; 2]>> = if carry_uvs { Some(Vec::new()) } else { None };
    let mut uvs1: Option<Vec<[f32; 2]>> = if carry_uvs1 { Some(Vec::new()) } else { None };
    let mut joints: Option<Vec<[u16; 4]>> = if carry_skin { Some(Vec::new()) } else { None };
    let mut skin_weights: Option<Vec<[f32; 4]>> =
        if carry_skin { Some(Vec::new()) } else { None };
    let mut faces: Vec<Face> = Vec::new();
    let mut materials: Vec<crate::material::Material> = Vec::new();
    for m in meshes {
        // Remap this mesh's material indices into the table.
        let mut remap: Vec<Option<u32>> = Vec::with_capacity(m.materials.len());
        for mat in &m.materials {
            if let Some(pos) = materials.iter().position(|x| x.name == mat.name) {
                remap.push(Some(pos as u32));
            } else {
                materials.push(mat.clone());
                remap.push(Some((materials.len() - 1) as u32));
            }
        }
        for (ti, t) in m.targets.iter().enumerate() {
            targets[ti].pos_deltas.extend_from_slice(&t.pos_deltas);
        }
        let base = verts.len() as u32;
        verts.extend_from_slice(&m.verts);
        if let (Some(out), Some(src)) = (&mut uvs, &m.uvs) {
            out.extend_from_slice(src);
        }
        if let (Some(out), Some(src)) = (&mut uvs1, &m.uvs1) {
            out.extend_from_slice(src);
        }
        if let (Some(out), Some(src)) = (&mut joints, &m.joints) {
            out.extend_from_slice(src);
        }
        if let (Some(out), Some(src)) = (&mut skin_weights, &m.skin_weights) {
            out.extend_from_slice(src);
        }
        for f in &m.faces {
            let mut nf = f.clone();
            nf.verts = [f.verts[0] + base, f.verts[1] + base, f.verts[2] + base];
            nf.mat = f
                .mat
                .and_then(|mi| remap.get(mi as usize).copied().flatten());
            faces.push(nf);
        }
    }
    Ok(Mesh {
        verts,
        faces,
        materials,
        uvs,
        uvs1,
        targets,
        weights: meshes[0].weights.clone(),
        skin: if carry_skin { skin0 } else { None },
        joints,
        skin_weights,
    })
}

/// Rotate a mesh about the origin by `rx`, `ry`, `rz`
/// degrees. Order: the X rotation is applied first, then Y,
/// then Z — i.e. `v' = Rz * Ry * Rx * v`, matching the DSL
/// `rot(rx, ry, rz)` stage.
///
/// Refusals: a non-finite angle.
pub fn rotate(mesh: &Mesh, rx: f64, ry: f64, rz: f64) -> Result<Mesh, OpError> {
    check_finite("rotate rx", rx)?;
    check_finite("rotate ry", ry)?;
    check_finite("rotate rz", rz)?;
    let (sx, cx) = rx.to_radians().sin_cos();
    let (sy, cy) = ry.to_radians().sin_cos();
    let (sz, cz) = rz.to_radians().sin_cos();
    let rot = |v: V3| -> V3 {
        // Rx
        let v = [v[0], cx * v[1] - sx * v[2], sx * v[1] + cx * v[2]];
        // Ry
        let v = [cy * v[0] + sy * v[2], v[1], -sy * v[0] + cy * v[2]];
        // Rz
        [cz * v[0] - sz * v[1], sz * v[0] + cz * v[1], v[2]]
    };
    Ok(Mesh {
        verts: mesh.verts.iter().map(|&v| rot(v)).collect(),
        faces: mesh.faces.clone(),
        materials: mesh.materials.clone(),
        uvs: mesh.uvs.clone(),
        uvs1: mesh.uvs1.clone(),
        targets: mesh
            .targets
            .iter()
            .map(|t| crate::mesh::MorphTarget {
                name: t.name.clone(),
                pos_deltas: t
                    .pos_deltas
                    .iter()
                    .map(|d| {
                        let r = rot([f64::from(d[0]), f64::from(d[1]), f64::from(d[2])]);
                        [r[0] as f32, r[1] as f32, r[2] as f32]
                    })
                    .collect(),
            })
            .collect(),
        weights: mesh.weights.clone(),
        skin: mesh.skin,
        joints: mesh.joints.clone(),
        skin_weights: mesh.skin_weights.clone(),
    })
}

/// Rotate about a single coordinate axis through the origin.
fn rotate_axis(mesh: &Mesh, axis: Axis, deg: f64) -> Result<Mesh, OpError> {
    match axis {
        Axis::X => rotate(mesh, deg, 0.0, 0.0),
        Axis::Y => rotate(mesh, 0.0, deg, 0.0),
        Axis::Z => rotate(mesh, 0.0, 0.0, deg),
    }
}

/// Mirror a mesh across the plane through the origin
/// perpendicular to `axis`: the axis coordinate is negated
/// and every triangle's winding is reversed, so the result
/// stays outward wound with positive volume.
pub fn mirror(mesh: &Mesh, axis: Axis) -> Result<Mesh, OpError> {
    let k = axis_index(axis);
    let mut out = mesh.clone();
    for v in &mut out.verts {
        v[k] = -v[k];
    }
    // Morph deltas are directions: the mirrored delta has
    // its axis component negated, like the mirrored position.
    for t in &mut out.targets {
        for d in &mut t.pos_deltas {
            d[k] = -d[k];
        }
    }
    for f in &mut out.faces {
        f.verts = [f.verts[0], f.verts[2], f.verts[1]];
    }
    Ok(out)
}

/// How `align_to` anchors a mesh's bounding box on an axis.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AlignMode {
    Min,
    Center,
    Max,
}

/// Translate `mesh` along `axis` only, so that its bounding
/// box's min / centre / max on that axis (per `mode`) lands
/// exactly on `val`. The other two axes are untouched.
///
/// Refusals: a non-finite `val`; a mesh with no vertices.
pub fn align_to(mesh: &Mesh, axis: Axis, mode: AlignMode, val: f64) -> Result<Mesh, OpError> {
    check_finite("align_to val", val)?;
    let (lo, hi) = bbox(mesh)?;
    let k = axis_index(axis);
    let anchor = match mode {
        AlignMode::Min => lo[k],
        AlignMode::Center => (lo[k] + hi[k]) / 2.0,
        AlignMode::Max => hi[k],
    };
    let mut delta = [0.0; 3];
    delta[k] = val - anchor;
    Ok(translated(mesh, delta))
}

/// Place `mesh` on top of `base` along Z (the DSL `on`
/// stage): the mesh's bounding-box minimum z becomes the
/// base's maximum z plus `gap`. X and Y are untouched, and
/// the placement is absolute — the mesh's authored z does not
/// matter.
///
/// Refusals: a non-finite `gap`; either mesh empty of
/// vertices.
pub fn on_top(mesh: &Mesh, base: &Mesh, gap: f64) -> Result<Mesh, OpError> {
    check_finite("on_top gap", gap)?;
    let (mlo, _) = bbox(mesh)?;
    let (_, bhi) = bbox(base)?;
    let dz = bhi[2] + gap - mlo[2];
    Ok(translated(mesh, [0.0, 0.0, dz]))
}

/// Merge `n` copies of `mesh`, copy `i` translated by
/// `i * step` (copy 0 is the mesh itself, untranslated).
///
/// Refusals: `n` outside 1..=512; a non-finite step component.
pub fn array(mesh: &Mesh, n: u32, step: V3) -> Result<Mesh, OpError> {
    if n == 0 || n > 512 {
        return Err(refused(format!("array n must be in 1..=512, got {n}")));
    }
    for (k, c) in step.iter().enumerate() {
        check_finite(&format!("array step component {k}"), *c)?;
    }
    let mut copies: Vec<Mesh> = Vec::with_capacity(n as usize);
    for i in 0..n {
        let s = i as f64;
        copies.push(translated(mesh, [step[0] * s, step[1] * s, step[2] * s]));
    }
    merge(&copies)
}

/// Merge `n` copies of `mesh` arranged radially about `axis`
/// through the origin. Semantics: the mesh is first translated
/// so it sits at distance `r` from the axis — for axis Z by
/// `(r, 0, 0)`, for axis X by `(0, r, 0)`, for axis Y by
/// `(0, 0, r)` — and copy `i` is that placement rotated about
/// the axis by `i * 360 / n` degrees. Copy 0 is the unrotated
/// placement.
///
/// Refusals: `n` outside 1..=512; `r` negative or non-finite.
pub fn radial(mesh: &Mesh, n: u32, r: f64, axis: Axis) -> Result<Mesh, OpError> {
    if n == 0 || n > 512 {
        return Err(refused(format!("radial n must be in 1..=512, got {n}")));
    }
    if !r.is_finite() || r < 0.0 {
        return Err(refused(format!(
            "radial r must be non-negative and finite, got {r}"
        )));
    }
    let offset = match axis {
        Axis::X => [0.0, r, 0.0],
        Axis::Y => [0.0, 0.0, r],
        Axis::Z => [r, 0.0, 0.0],
    };
    let placed = translated(mesh, offset);
    let mut copies: Vec<Mesh> = Vec::with_capacity(n as usize);
    for i in 0..n {
        let ang = 360.0 * (i as f64) / (n as f64);
        copies.push(rotate_axis(&placed, axis, ang)?);
    }
    merge(&copies)
}

// ----------------------------------------------------------------
// inset_faces
// ----------------------------------------------------------------

/// Inset the selected faces: each selected triangle is shrunk
/// in its own plane toward its centroid — every corner moves
/// along its angle bisector by `amt / sin(half-angle)`, which
/// puts the shrunk edge exactly `amt` from the original edge —
/// and the ring between the original and shrunk triangles is
/// filled with coplanar strip triangles, so the face's area is
/// partitioned, never holed. When `depth != 0`, the shrunk
/// face is additionally pushed by `depth` along its own
/// (unit) face normal and walled to the strip ring, forming a
/// raised panel (positive depth) or pocket (negative).
///
/// Route note: the shrink is per-face (corners are split per
/// selected face), and the push is a direct wall build here
/// rather than a call into `document::extrude_faces`, because
/// the shrunk faces are interior faces of the rebuilt mesh,
/// not a boundary selection of the input.
///
/// Refusals: an empty selection; a face index out of range;
/// `amt` not positive and finite; `depth` non-finite; a
/// degenerate selected face; an `amt` so large the shrunk
/// triangle would invert (named per face).
pub fn inset_faces(
    mesh: &Mesh,
    selected: &BTreeSet<usize>,
    amt: f64,
    depth: f64,
) -> Result<Mesh, OpError> {
    if selected.is_empty() {
        return Err(refused(
            "inset_faces: selection is empty; refusing to no-op".to_string(),
        ));
    }
    if !amt.is_finite() || amt <= 0.0 {
        return Err(refused(format!(
            "inset_faces amt must be positive and finite, got {amt}"
        )));
    }
    check_finite("inset_faces depth", depth)?;
    for &fi in selected {
        if fi >= mesh.faces.len() {
            return Err(refused(format!(
                "inset_faces: face index {fi} out of range (mesh has {} faces)",
                mesh.faces.len()
            )));
        }
    }
    let mut verts: Vec<V3> = mesh.verts.clone();
    // UV provenance: a shrunk corner is its original corner
    // moved in-plane, and a raised corner is the shrunk corner
    // moved along the normal — both keep the corner's UV, so
    // the strips/walls interpolate between equal endpoint UVs
    // per corner pair and the cap keeps the face's mapping.
    // Both UV sets follow this provenance.
    let mut uvs: Option<Vec<[f32; 2]>> = mesh.uvs.clone();
    let mut uvs1: Option<Vec<[f32; 2]>> = mesh.uvs1.clone();
    let mut faces: Vec<Face> = Vec::new();
    for (fi, f) in mesh.faces.iter().enumerate() {
        if !selected.contains(&fi) {
            faces.push(f.clone());
            continue;
        }
        let p: [V3; 3] = [
            mesh.verts[f.verts[0] as usize],
            mesh.verts[f.verts[1] as usize],
            mesh.verts[f.verts[2] as usize],
        ];
        let n_raw = cross(sub(p[1], p[0]), sub(p[2], p[0]));
        let n_hat =
            unit(n_raw).ok_or_else(|| refused(format!("inset_faces: face {fi} is degenerate")))?;
        // Overshoot validation: a triangle inset by `amt`
        // degenerates exactly when `amt` reaches the face's
        // inradius (area / semiperimeter) and inverts beyond
        // it. The shrunk-normal sign check below cannot catch
        // this on its own: past the inradius the moved corners
        // cross the centroid and re-emerge with the original
        // orientation, so the sign test passes on a face that
        // has already inverted. Refuse at or past the inradius
        // by name, per face.
        let area = 0.5 * norm(n_raw);
        let perimeter = norm(sub(p[1], p[0])) + norm(sub(p[2], p[1])) + norm(sub(p[0], p[2]));
        if perimeter <= 0.0 {
            return Err(refused(format!("inset_faces: face {fi} is degenerate")));
        }
        let inradius = 2.0 * area / perimeter;
        if amt >= inradius {
            return Err(refused(format!(
                "inset_faces: amt {amt} meets or exceeds the inradius {inradius} of face {fi}; the shrunk face would invert"
            )));
        }
        // Shrunk corners, in the face plane.
        let mut shrunk: [u32; 3] = [0; 3];
        for k in 0..3 {
            let v = p[k];
            let prev = p[(k + 2) % 3];
            let next = p[(k + 1) % 3];
            let u1 = unit(sub(prev, v))
                .ok_or_else(|| refused(format!("inset_faces: face {fi} has a zero-length edge")))?;
            let u2 = unit(sub(next, v))
                .ok_or_else(|| refused(format!("inset_faces: face {fi} has a zero-length edge")))?;
            let bis = add(u1, u2);
            let bis_len = norm(bis);
            if bis_len < 1e-12 {
                return Err(refused(format!(
                    "inset_faces: face {fi} has a degenerate corner"
                )));
            }
            // |u1 + u2| = 2 cos(half-angle); the corner travels
            // amt / sin(half-angle) along the bisector.
            let cos_half = bis_len / 2.0;
            let sin_half = (1.0 - cos_half * cos_half).max(0.0).sqrt();
            if sin_half < 1e-12 {
                return Err(refused(format!(
                    "inset_faces: face {fi} has a degenerate corner"
                )));
            }
            let moved = add(v, scale(bis, amt / (bis_len * sin_half)));
            shrunk[k] = verts.len() as u32;
            verts.push(moved);
            if let (Some(out), Some(src)) = (&mut uvs, &mesh.uvs) {
                out.push(src[f.verts[k] as usize]);
            }
            if let (Some(out), Some(src)) = (&mut uvs1, &mesh.uvs1) {
                out.push(src[f.verts[k] as usize]);
            }
        }
        let sp: [V3; 3] = [
            verts[shrunk[0] as usize],
            verts[shrunk[1] as usize],
            verts[shrunk[2] as usize],
        ];
        let shrunk_normal = cross(sub(sp[1], sp[0]), sub(sp[2], sp[0]));
        if dot(shrunk_normal, n_raw) <= 0.0 {
            return Err(refused(format!(
                "inset_faces: amt {amt} is too large for face {fi} (shrunk face inverts)"
            )));
        }
        // Planar strips between the original and shrunk edges.
        for k in 0..3 {
            let k2 = (k + 1) % 3;
            let (a, b) = (f.verts[k], f.verts[k2]);
            let (a2, b2) = (shrunk[k], shrunk[k2]);
            let mut s1 = Face::new([a, b, b2]);
            s1.tags = f.tags.clone();
            s1.mat = f.mat;
            let mut s2 = Face::new([a, b2, a2]);
            s2.tags = f.tags.clone();
            s2.mat = f.mat;
            faces.push(s1);
            faces.push(s2);
        }
        if depth != 0.0 {
            // Raise the shrunk face along its normal; wall the
            // gap between the base ring and the raised ring.
            let off = scale(n_hat, depth);
            let mut raised: [u32; 3] = [0; 3];
            for k in 0..3 {
                raised[k] = verts.len() as u32;
                verts.push(add(sp[k], off));
                if let (Some(out), Some(src)) = (&mut uvs, &mesh.uvs) {
                    out.push(src[f.verts[k] as usize]);
                }
                if let (Some(out), Some(src)) = (&mut uvs1, &mesh.uvs1) {
                    out.push(src[f.verts[k] as usize]);
                }
            }
            for k in 0..3 {
                let k2 = (k + 1) % 3;
                let (a, b) = (shrunk[k], shrunk[k2]);
                let (a2, b2) = (raised[k], raised[k2]);
                let mut w1 = Face::new([a, b, b2]).with_tag("wall");
                w1.mat = f.mat;
                let mut w2 = Face::new([a, b2, a2]).with_tag("wall");
                w2.mat = f.mat;
                faces.push(w1);
                faces.push(w2);
            }
            let mut cap = Face::new(raised);
            cap.tags = f.tags.clone();
            cap.mat = f.mat;
            faces.push(cap);
        } else {
            let mut cap = Face::new(shrunk);
            cap.tags = f.tags.clone();
            cap.mat = f.mat;
            faces.push(cap);
        }
    }
    // Morph behaviour: inset CLEARS morph targets — split
    // corners have no delta provenance. The DSL stage layer
    // reports the clear.
    // Skin behaviour: inset CLEARS the skin binding and
    // arrays, for the same reason. The DSL stage layer
    // reports the clear.
    Ok(Mesh {
        verts,
        faces,
        materials: mesh.materials.clone(),
        uvs,
        uvs1,
        targets: Vec::new(),
        weights: Vec::new(),
        skin: None,
        joints: None,
        skin_weights: None,
    })
}

// ----------------------------------------------------------------
// bevel (corner-shrink method)
// ----------------------------------------------------------------

/// The welded corner index of `vertex` in `face`.
fn corner_of(corner_idx: &[Vec<u32>], mesh: &Mesh, face: usize, vertex: u32) -> u32 {
    let f = &mesh.faces[face];
    for k in 0..3 {
        if f.verts[k] == vertex {
            return corner_idx[face][k];
        }
    }
    corner_idx[face][0] // unreachable for a well-formed call
}

/// Chamfer or fillet the selected edges by the corner-shrink
/// method:
///
/// 1. Vertices are split per face-corner. In each face, a
///    corner is offset from every selected edge that is
///    incident to its vertex and lies in the face's plane:
///    it moves in the face plane away from that edge by
///    `width` (along the in-plane perpendicular); a corner
///    touching two such edges is offset from both by solving
///    the two distance constraints in the plane (with equal
///    widths the solution is `width / (1 + cos)` along each
///    perpendicular). Selected edges whose adjacent faces
///    are coplanar (triangulation diagonals inside a flat
///    surface) are dropped first — they have no dihedral to
///    chamfer.
/// 2. Original faces are rebuilt from the moved corners.
/// 3. Corners are welded by exact position, so faces whose
///    moved edges coincide share them again.
/// 4. Each selected edge's gap is filled with a strip of
///    `segs` quads following the circular arc between the two
///    adjacent faces' moved edges (`segs = 1` is a flat
///    chamfer). Any *unselected* edge whose moved edges
///    diverged gets a flat gap quad (or triangle) — this is
///    what closes the surface along edges adjacent to a
///    bevelled vertex.
/// 5. At each vertex where the corners did not all weld back
///    together, the remaining gap is filled with a fan over
///    the corner loop (through the strips' arc endpoints).
///
/// The result is checked with `check_invariants`; a failure
/// is refused by name rather than returned.
///
/// Refusals: empty edge set; an edge that is not shared by
/// exactly two faces; `width` not positive and finite; `segs`
/// outside 1..=64; a corner whose two selected edges are
/// near-parallel in a face (offset undefined); a post-bevel
/// invariant failure.
pub fn bevel(
    mesh: &Mesh,
    edges: &BTreeSet<(u32, u32)>,
    width: f64,
    segs: u32,
) -> Result<Mesh, OpError> {
    if edges.is_empty() {
        return Err(refused(
            "bevel: edge selection is empty; refusing to no-op".to_string(),
        ));
    }
    if !width.is_finite() || width <= 0.0 {
        return Err(refused(format!(
            "bevel width must be positive and finite, got {width}"
        )));
    }
    if segs == 0 || segs > 64 {
        return Err(refused(format!("bevel segs must be in 1..=64, got {segs}")));
    }
    let edge_map = mesh.edge_map();
    for e in edges {
        match edge_map.get(e) {
            Some(half) if half.len() == 2 => {}
            Some(half) => {
                return Err(refused(format!(
                    "bevel: edge ({}, {}) is shared by {} faces, not 2",
                    e.0,
                    e.1,
                    half.len()
                )));
            }
            None => {
                return Err(refused(format!(
                    "bevel: edge ({}, {}) does not exist in the mesh",
                    e.0, e.1
                )));
            }
        }
    }
    // Effective selection: a selected edge whose two adjacent
    // faces are coplanar has no dihedral to chamfer — it is a
    // triangulation diagonal inside one flat surface (an
    // `EdgeClass::All` selection on a triangulated box names
    // six of them), and offsetting corners from it cuts the
    // flat face along a line that is not a surface edge,
    // pushing corners outside the solid. Such edges are
    // dropped from the selection; if nothing effective
    // remains, refuse rather than no-op.
    let mut eff_edges: BTreeSet<(u32, u32)> = BTreeSet::new();
    for e in edges {
        let half = &edge_map[e];
        let na = unit(mesh.face_normal(half[0].0));
        let nb = unit(mesh.face_normal(half[1].0));
        let coplanar = match (na, nb) {
            (Some(a), Some(b)) => dot(a, b) > 1.0 - 1e-9,
            _ => false,
        };
        if !coplanar {
            eff_edges.insert(*e);
        }
    }
    if eff_edges.is_empty() {
        return Err(refused(
            "bevel: every selected edge joins coplanar faces; nothing to chamfer".to_string(),
        ));
    }
    let edges = &eff_edges;
    // Selected edges incident to each vertex, for step 1.
    let mut incident_sel: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    for &(a, b) in edges {
        incident_sel.entry(a).or_default().push(b);
        incident_sel.entry(b).or_default().push(a);
    }
    // Step 1: moved corner positions, per (face, corner).
    //
    // A corner is offset from every selected edge that is
    // incident to its vertex AND lies in this face's plane
    // (edge direction perpendicular to the face normal) — not
    // merely from the two edges of this one triangle. A quad
    // surface arrives as two triangles sharing a diagonal:
    // each triangle contains only one of the quad's two rim
    // edges at a corner, so per-triangle offsets tear the
    // quad along its diagonal and the two halves compute
    // different shrunk corners. Considering every in-plane
    // incident selected edge makes both halves compute the
    // same shrunk corner, so the diagonal stays welded and no
    // gap filler is needed along it. An incident selected
    // edge that leaves the face's plane contributes nothing
    // here: its in-plane perpendicular is undefined (the
    // direction is parallel to the normal), and the strip
    // over that edge accounts for the offset in the adjacent
    // face instead.
    let mut corner_pos: Vec<Vec<V3>> = Vec::with_capacity(mesh.faces.len());
    for (fi, f) in mesh.faces.iter().enumerate() {
        let p: [V3; 3] = [
            mesh.verts[f.verts[0] as usize],
            mesh.verts[f.verts[1] as usize],
            mesh.verts[f.verts[2] as usize],
        ];
        let n_hat = unit(cross(sub(p[1], p[0]), sub(p[2], p[0])))
            .ok_or_else(|| refused(format!("bevel: face {fi} is degenerate")))?;
        let centroid = scale(add(add(p[0], p[1]), p[2]), 1.0 / 3.0);
        let mut row: Vec<V3> = Vec::with_capacity(3);
        for k in 0..3 {
            let v = p[k];
            let mut dirs: Vec<V3> = Vec::new();
            if let Some(nbrs) = incident_sel.get(&f.verts[k]) {
                for &nb in nbrs {
                    let edge_dir = unit(sub(mesh.verts[nb as usize], v)).ok_or_else(|| {
                        refused(format!("bevel: face {fi} has a zero-length edge"))
                    })?;
                    if dot(edge_dir, n_hat).abs() > 1e-9 {
                        continue; // edge leaves this face's plane
                    }
                    let mut d = cross(n_hat, edge_dir);
                    if dot(d, sub(centroid, v)) < 0.0 {
                        d = scale(d, -1.0);
                    }
                    let d = unit(d).ok_or_else(|| {
                        refused(format!("bevel: face {fi} corner offset is undefined"))
                    })?;
                    if !dirs.contains(&d) {
                        dirs.push(d);
                    }
                }
            }
            let moved = match dirs.len() {
                0 => v,
                1 => add(v, scale(dirs[0], width)),
                _ => {
                    let cos = dot(dirs[0], dirs[1]).clamp(-1.0, 1.0);
                    if 1.0 + cos < 1e-9 {
                        return Err(refused(format!(
                            "bevel: corner at vertex {} in face {fi} has near-parallel selected edges; offset undefined",
                            f.verts[k]
                        )));
                    }
                    let a = width / (1.0 + cos);
                    add(v, scale(add(dirs[0], dirs[1]), a))
                }
            };
            row.push(moved);
        }
        corner_pos.push(row);
    }
    // Step 3 (weld) applied before rebuilding: corners with
    // exactly equal positions share one vertex.
    let mut weld: BTreeMap<[u64; 3], u32> = BTreeMap::new();
    let mut verts: Vec<V3> = Vec::new();
    let mut corner_idx: Vec<Vec<u32>> = Vec::with_capacity(mesh.faces.len());
    for row in &corner_pos {
        let mut idx_row: Vec<u32> = Vec::with_capacity(3);
        for p in row {
            let key = [p[0].to_bits(), p[1].to_bits(), p[2].to_bits()];
            let idx = *weld.entry(key).or_insert_with(|| {
                verts.push(*p);
                (verts.len() - 1) as u32
            });
            idx_row.push(idx);
        }
        corner_idx.push(idx_row);
    }
    // Step 2: rebuilt original faces.
    let mut faces: Vec<Face> = Vec::new();
    for (fi, f) in mesh.faces.iter().enumerate() {
        let mut nf = Face::new([corner_idx[fi][0], corner_idx[fi][1], corner_idx[fi][2]]);
        nf.tags = f.tags.clone();
        nf.mat = f.mat;
        faces.push(nf);
    }
    // Step 4a: arc strips over selected edges. For edge (u, v),
    // face A is the one traversing u -> v, face B the other.
    let mut grids: BTreeMap<(u32, u32), Vec<[u32; 2]>> = BTreeMap::new();
    for e in edges {
        let (u, v) = *e;
        let half = &edge_map[e];
        let (fa, fb) = if half[0].1 == u {
            (half[0].0, half[1].0)
        } else {
            (half[1].0, half[0].0)
        };
        let ou = mesh.verts[u as usize];
        let ov = mesh.verts[v as usize];
        let axis_dir = match unit(sub(ov, ou)) {
            Some(d) => d,
            None => continue,
        };
        let ca_u = corner_of(&corner_idx, mesh, fa, u);
        let ca_v = corner_of(&corner_idx, mesh, fa, v);
        let cb_u = corner_of(&corner_idx, mesh, fb, u);
        let cb_v = corner_of(&corner_idx, mesh, fb, v);
        if ca_u == cb_u && ca_v == cb_v {
            continue; // offsets coincide; the faces still share the edge
        }
        let arc_point = |pa: V3, pb: V3, origin: V3, t: f64| -> V3 {
            if t == 0.0 {
                return pa;
            }
            if t == 1.0 {
                return pb;
            }
            let foot_a = add(origin, scale(axis_dir, dot(sub(pa, origin), axis_dir)));
            let foot_b = add(origin, scale(axis_dir, dot(sub(pb, origin), axis_dir)));
            let ra = sub(pa, foot_a);
            let rb = sub(pb, foot_b);
            let foot = add(foot_a, scale(sub(foot_b, foot_a), t));
            let (la, lb) = (norm(ra), norm(rb));
            let vec = if la < 1e-300 || lb < 1e-300 {
                add(ra, scale(sub(rb, ra), t))
            } else {
                let cos = (dot(ra, rb) / (la * lb)).clamp(-1.0, 1.0);
                let omega = cos.acos();
                if omega < 1e-12 {
                    add(ra, scale(sub(rb, ra), t))
                } else {
                    let s = omega.sin();
                    add(
                        scale(ra, ((1.0 - t) * omega).sin() / s),
                        scale(rb, (t * omega).sin() / s),
                    )
                }
            };
            add(foot, vec)
        };
        let mut grid: Vec<[u32; 2]> = Vec::with_capacity(segs as usize + 1);
        for s in 0..=segs {
            let t = (s as f64) / (segs as f64);
            let iu = if s == 0 {
                ca_u
            } else if s == segs {
                cb_u
            } else {
                let p = arc_point(verts[ca_u as usize], verts[cb_u as usize], ou, t);
                verts.push(p);
                (verts.len() - 1) as u32
            };
            let iv = if s == 0 {
                ca_v
            } else if s == segs {
                cb_v
            } else {
                let p = arc_point(verts[ca_v as usize], verts[cb_v as usize], ov, t);
                verts.push(p);
                (verts.len() - 1) as u32
            };
            grid.push([iu, iv]);
        }
        for s in 0..segs as usize {
            let (p0, q0) = (grid[s][0], grid[s][1]);
            let (p1, q1) = (grid[s + 1][0], grid[s + 1][1]);
            faces.push(Face::new([p0, q1, q0]));
            faces.push(Face::new([p0, p1, q1]));
        }
        grids.insert(*e, grid);
    }
    // Step 4b: flat gap fillers over unselected edges whose
    // moved segments diverged.
    for (e, half) in &edge_map {
        if edges.contains(e) || half.len() != 2 {
            continue;
        }
        let (fa, from_a, to_a) = half[0];
        let (fb, from_b, _) = half[1];
        // Face A traverses from_a -> to_a; face B traverses it
        // back (from_b == to_a), so B's corners at the shared
        // vertices are: at to_a it is `from_b`'s corner, at
        // from_a it is B's remaining corner.
        let p = corner_of(&corner_idx, mesh, fa, from_a);
        let q = corner_of(&corner_idx, mesh, fa, to_a);
        let r = corner_of(&corner_idx, mesh, fb, from_b);
        let s = corner_of(&corner_idx, mesh, fb, from_a);
        if p == s && q == r {
            continue; // segments coincide after welding
        }
        // Winding: the filler is adjacent to both faces, so
        // every boundary edge must run opposite to the
        // neighbour that owns it — the A segment is traversed
        // q -> p (face A runs p -> q), the B segment s -> r
        // (face B runs r -> s), and the cross edges at the
        // endpoints run p -> s and r -> q (the corner fans
        // traverse them back). The cycle is therefore
        // (p, s, r, q), not (p, q, r, s).
        if q == r {
            faces.push(Face::new([p, s, q]));
        } else if p == s {
            faces.push(Face::new([p, r, q]));
        } else {
            faces.push(Face::new([p, s, r]));
            faces.push(Face::new([p, r, q]));
        }
    }
    // Step 5: corner fans. Walk the faces around each original
    // vertex in winding order; the loop runs over the welded
    // corners, crossing selected edges through the strips' arc
    // points and unselected edges directly.
    for v in 0..mesh.verts.len() as u32 {
        let incident: Vec<usize> = (0..mesh.faces.len())
            .filter(|&fi| mesh.faces[fi].verts.contains(&v))
            .collect();
        if incident.len() < 3 {
            continue;
        }
        // Build the cycle of faces around v.
        let mut cycle: Vec<usize> = vec![incident[0]];
        let mut complete = false;
        for _ in 0..incident.len() {
            let cur = *cycle.last().unwrap();
            let f = &mesh.faces[cur];
            let k = (0..3).find(|&k| f.verts[k] == v).unwrap();
            let next_v = f.verts[(k + 1) % 3];
            let key = if v < next_v { (v, next_v) } else { (next_v, v) };
            let Some(half) = edge_map.get(&key) else {
                break;
            };
            let Some(other) = half.iter().map(|h| h.0).find(|&g| g != cur) else {
                break;
            };
            if other == cycle[0] {
                complete = cycle.len() == incident.len();
                break;
            }
            if cycle.contains(&other) {
                break;
            }
            cycle.push(other);
        }
        if !complete {
            continue;
        }
        let mut loop_pts: Vec<u32> = Vec::new();
        for (ci, &fi) in cycle.iter().enumerate() {
            let c = corner_of(&corner_idx, mesh, fi, v);
            if loop_pts.last() != Some(&c) {
                loop_pts.push(c);
            }
            // Transition across the edge (v, next_v) to the
            // next face in the cycle.
            let f = &mesh.faces[fi];
            let k = (0..3).find(|&k| f.verts[k] == v).unwrap();
            let next_v = f.verts[(k + 1) % 3];
            let key = if v < next_v { (v, next_v) } else { (next_v, v) };
            if edges.contains(&key)
                && let Some(grid) = grids.get(&key)
            {
                let col = if v == key.0 { 0 } else { 1 };
                let half = &edge_map[&key];
                let a_face = if half[0].1 == key.0 {
                    half[0].0
                } else {
                    half[1].0
                };
                if fi == a_face {
                    for row in grid.iter().take(segs as usize).skip(1) {
                        loop_pts.push(row[col]);
                    }
                } else {
                    for row in grid.iter().take(segs as usize).skip(1).rev() {
                        loop_pts.push(row[col]);
                    }
                }
            }
            let _ = ci;
        }
        if loop_pts.len() > 1 && loop_pts.first() == loop_pts.last() {
            loop_pts.pop();
        }
        if loop_pts.len() < 3 {
            continue;
        }
        let mut centroid = [0.0; 3];
        for &idx in &loop_pts {
            let p = verts[idx as usize];
            centroid[0] += p[0] / loop_pts.len() as f64;
            centroid[1] += p[1] / loop_pts.len() as f64;
            centroid[2] += p[2] / loop_pts.len() as f64;
        }
        let centre = verts.len() as u32;
        verts.push(centroid);
        for i in 0..loop_pts.len() {
            let j = (i + 1) % loop_pts.len();
            // Winding: the loop is walked in face-winding
            // order around the vertex (face A across to face
            // B), and the strips/fillers traverse their cross
            // edges at this vertex in that same A -> B order.
            // An adjacent fan face must traverse each shared
            // cross edge in the opposite direction, so the fan
            // triangles run (centre, loop[j], loop[i]).
            faces.push(Face::new([centre, loop_pts[j], loop_pts[i]]));
        }
    }
    // UV behaviour: bevel CLEARS the UV set — its corner
    // welding is by position alone, so a UV seam at a bevelled
    // vertex has no well-defined image. The DSL stage layer
    // reports the clear in its observation lines.
    // Morph behaviour: bevel CLEARS morph targets, like the
    // UV set — corner welding is by position alone, so a
    // delta at a bevelled vertex has no well-defined image.
    // The DSL stage layer reports the clear.
    // Skin behaviour: bevel CLEARS the skin binding and
    // arrays, for the same reason; the stage layer reports it.
    let out = Mesh {
        verts,
        faces,
        materials: mesh.materials.clone(),
        uvs: None,
        uvs1: None,
        targets: Vec::new(),
        weights: Vec::new(),
        skin: None,
        joints: None,
        skin_weights: None,
    };
    let report = check_invariants(&out);
    if !report.ok() {
        return Err(refused(format!(
            "bevel result failed invariant check: {}",
            report.failures.join("; ")
        )));
    }
    Ok(out)
}

// ----------------------------------------------------------------
// shell
// ----------------------------------------------------------------

/// One offset plane equation at a vertex: a unit outward
/// normal `n` and an inward offset `o`; every plane passes
/// through the vertex `v`, so the offset plane is
/// `n . x = n . v - o`. Body planes carry `o = thickness`;
/// rim planes (the dropped top faces at an open rim) carry
/// `o = 0` — a rim vertex stays in the opening's plane.
type PlaneEq = (V3, f64);

/// Solve three plane equations by Cramer's rule.
fn solve_three(v: V3, eqs: &[PlaneEq; 3]) -> Option<(f64, V3)> {
    let (a, b, c) = (eqs[0].0, eqs[1].0, eqs[2].0);
    let det = dot(a, cross(b, c));
    if det == 0.0 {
        return None;
    }
    let rhs = [
        dot(a, v) - eqs[0].1,
        dot(b, v) - eqs[1].1,
        dot(c, v) - eqs[2].1,
    ];
    let p = scale(
        add(
            add(scale(cross(b, c), rhs[0]), scale(cross(c, a), rhs[1])),
            scale(cross(a, b), rhs[2]),
        ),
        1.0 / det,
    );
    Some((det.abs(), p))
}

/// Solve for the true-offset position of one vertex from its
/// plane equations (`eqs[..rim_count]` are rim equations,
/// the rest body equations):
///
/// - 1 equation: the normal offset `v - o n`.
/// - 2 equations: the point on both offset planes closest to
///   `v` — the displacement lies in the span of the two
///   normals and solves the 2x2 Gram system (for equal
///   offsets `t` and cosine `c` this is the familiar
///   `-t (n1 + n2) / (1 + c)`).
/// - 3 or more equations: the equations do not concur in
///   general, so this lane's stated choice is the triple
///   whose normals are most independent (maximum
///   |determinant|), solved exactly. For a rim vertex the
///   triple must include a rim equation: the rim constraint
///   is mandatory, not one candidate among many — without it
///   a bevel corner fan's diagonal plane can win the
///   determinant contest and drag the rim vertex deep below
///   the opening plane. The caller validates the result
///   against *every* equation and falls back when it is
///   implausible, so the ignored planes can demote a bad
///   solve but never silently pass one.
///
/// Returns `None` when the system is degenerate (near-parallel
/// normals in the 2-equation case, or no admissible triple
/// with |det| above 1e-9 in the 3+-equation case).
fn offset_point(v: V3, eqs: &[PlaneEq], rim_count: usize) -> Option<V3> {
    match eqs.len() {
        0 => None,
        1 => Some(sub(v, scale(eqs[0].0, eqs[0].1))),
        2 => {
            let (n1, o1) = eqs[0];
            let (n2, o2) = eqs[1];
            let c = dot(n1, n2);
            let denom = 1.0 - c * c;
            if denom < 1e-12 {
                return None;
            }
            let a = (-o1 + o2 * c) / denom;
            let b = (-o2 + o1 * c) / denom;
            Some(add(v, add(scale(n1, a), scale(n2, b))))
        }
        _ => {
            let mut best: Option<(f64, V3)> = None;
            for i in 0..eqs.len() {
                for j in (i + 1)..eqs.len() {
                    for k in (j + 1)..eqs.len() {
                        // Rim equations come first, so a
                        // triple contains one iff its smallest
                        // index is a rim index.
                        if rim_count > 0 && i >= rim_count {
                            continue;
                        }
                        let triple = [eqs[i], eqs[j], eqs[k]];
                        if let Some((det_abs, p)) = solve_three(v, &triple)
                            && best.as_ref().is_none_or(|(d, _)| det_abs > *d)
                        {
                            best = Some((det_abs, p));
                        }
                    }
                }
            }
            match best {
                Some((det_abs, p)) if det_abs > 1e-9 => Some(p),
                _ => None,
            }
        }
    }
}

/// Whether a candidate inner vertex is plausible: finite;
/// its inward distance from every body plane — the signed
/// distance it moved against that plane's outward normal —
/// lies in `[-tol, 4t + tol]` (an exact offset sits at
/// exactly `t`); and it stays on every rim plane (distance
/// within `tol`). A solve that lands outside the original
/// solid on some body plane, implausibly deep against a
/// plane the chosen triple did not include, or off the
/// opening plane is rejected so the caller can fall back
/// for that vertex.
fn offset_plausible(v: V3, p: V3, body: &[V3], rim: &[V3], t: f64) -> bool {
    if !p.iter().all(|c| c.is_finite()) {
        return false;
    }
    let tol = 1e-9 + 1e-7 * t;
    body.iter().all(|n| {
        let inward = -dot(*n, sub(p, v));
        inward >= -tol && inward <= 4.0 * t + tol
    }) && rim.iter().all(|n| dot(*n, sub(p, v)).abs() <= tol)
}

/// Hollow a solid: build an inner copy of the mesh as a true
/// offset polyhedron — for each vertex, the distinct planes
/// of its adjacent faces are each offset inward by
/// `thickness` and the inner vertex is the point satisfying
/// the offset plane equations (see [`offset_point`] for the
/// 1-, 2- and 3+-plane cases and the stated max-|det| triple
/// choice). This keeps the wall thickness uniform: at a box
/// corner the inner vertex lands at distance `thickness`
/// from all three faces, where the previous angle-weighted
/// vertex-normal offset landed at `thickness / sqrt(3)` from
/// each and systematically over-enlarged the cavity. A vertex
/// whose plane system is degenerate, or whose solution is
/// implausible against its remaining planes, falls back to
/// the angle-weighted vertex-normal offset for that vertex
/// alone. Inner faces keep the original connectivity with
/// reversed winding and are tagged `inner`. When the top is
/// opened, the dropped top faces' planes enter a rim
/// vertex's system at offset zero: the rim vertex stays in
/// the top plane, inset by `thickness` from the side planes
/// only, so the lip is flat and one thickness wide.
///
/// With `open_top = true`, the outer top faces (selector
/// `FaceDir::Top`) and their inner counterparts are dropped
/// and the rim loop(s) are bridged with quads tagged `wall`
/// (bridging the outer rim loop to the new inner rim loop),
/// giving an open container. With `open_top = false` the
/// result is two closed components — outer shell plus
/// reversed inner shell — whose signed volumes subtract, so
/// the total is the hollow volume `outer - inner`; that is
/// the documented hollow-closed semantics.
///
/// Cavity inversion is refused by name: if `thickness` is so
/// large that the offset planes cross, the inner polyhedron
/// (the inner vertices under the original connectivity) has
/// non-positive signed volume and the shell refuses before
/// building anything. The result is additionally checked
/// with `check_invariants`; a failure is refused by name.
///
/// Refusals: `thickness` not positive and finite; a vertex
/// with no well-defined normal; `open_top` on a mesh with no
/// top faces (the selector refusal propagates); a cavity
/// inversion (inner polyhedron volume not positive); a
/// post-shell invariant failure.
pub fn shell(mesh: &Mesh, thickness: f64, open_top: bool) -> Result<Mesh, OpError> {
    if !thickness.is_finite() || thickness <= 0.0 {
        return Err(refused(format!(
            "shell thickness must be positive and finite, got {thickness}"
        )));
    }
    let top_faces: BTreeSet<usize> = if open_top {
        resolve_faces(mesh, &Selector::Faces(FaceDir::Top))?
    } else {
        BTreeSet::new()
    };
    // Unit face normals and per-vertex adjacency, plus the
    // angle-weighted vertex normals used as the per-vertex
    // fallback offset.
    let mut face_units: Vec<V3> = Vec::with_capacity(mesh.faces.len());
    let mut accum: Vec<V3> = vec![[0.0; 3]; mesh.verts.len()];
    let mut v_faces: Vec<Vec<usize>> = vec![Vec::new(); mesh.verts.len()];
    for (fi, f) in mesh.faces.iter().enumerate() {
        let p: [V3; 3] = [
            mesh.verts[f.verts[0] as usize],
            mesh.verts[f.verts[1] as usize],
            mesh.verts[f.verts[2] as usize],
        ];
        let Some(n_hat) = unit(mesh.face_normal(fi)) else {
            return Err(refused(format!("shell: face {fi} is degenerate")));
        };
        face_units.push(n_hat);
        for k in 0..3 {
            v_faces[f.verts[k] as usize].push(fi);
            let v = p[k];
            let e1 = unit(sub(p[(k + 1) % 3], v));
            let e2 = unit(sub(p[(k + 2) % 3], v));
            let (Some(e1), Some(e2)) = (e1, e2) else {
                return Err(refused(format!("shell: face {fi} has a zero-length edge")));
            };
            let angle = dot(e1, e2).clamp(-1.0, 1.0).acos();
            let slot = &mut accum[f.verts[k] as usize];
            *slot = add(*slot, scale(n_hat, angle));
        }
    }
    // True-offset inner vertices: one solved point per
    // original vertex, shared by every face at that vertex by
    // construction, so the inner surface cannot tear.
    let nv = mesh.verts.len();
    let mut inner_verts: Vec<V3> = Vec::with_capacity(nv);
    for i in 0..nv {
        let v = mesh.verts[i];
        // Distinct planes at this vertex, split by role:
        // adjacent faces with (near-)parallel unit normals
        // share one plane. Kept faces are body planes (offset
        // by `thickness`); faces dropped for the opening are
        // rim planes (offset zero — a rim vertex lies in the
        // opening's own plane, the flat lip of the container,
        // one thickness in from the side walls, not one
        // thickness below the top: offsetting it by the
        // dropped top plane as well would slant the wall
        // bridge into a frustum and shrink the material the
        // analytic inset says is there).
        let mut body: Vec<V3> = Vec::new();
        let mut rim: Vec<V3> = Vec::new();
        for &fi in &v_faces[i] {
            let n = face_units[fi];
            let slot = if open_top && top_faces.contains(&fi) {
                &mut rim
            } else {
                &mut body
            };
            if !slot.iter().any(|p| dot(*p, n) > 1.0 - 1e-9) {
                slot.push(n);
            }
        }
        // Rim equations first: `offset_point` requires any
        // 3+-equation triple to include one of them.
        let mut eqs: Vec<PlaneEq> = Vec::with_capacity(rim.len() + body.len());
        eqs.extend(rim.iter().map(|n| (*n, 0.0)));
        eqs.extend(body.iter().map(|n| (*n, thickness)));
        let body_eqs: Vec<PlaneEq> = body.iter().map(|n| (*n, thickness)).collect();
        let solved = offset_point(v, &eqs, rim.len())
            .filter(|p| offset_plausible(v, *p, &body, &rim, thickness))
            .or_else(|| {
                // The rim-constrained system failed: try the
                // body planes alone before the normal fallback.
                if rim.is_empty() {
                    None
                } else {
                    offset_point(v, &body_eqs, 0)
                        .filter(|p| offset_plausible(v, *p, &body, &[], thickness))
                }
            });
        let inner_v = match solved {
            Some(p) => p,
            None => {
                let n_hat = unit(accum[i]).ok_or_else(|| {
                    refused(format!("shell: vertex {i} has no well-defined normal"))
                })?;
                sub(v, scale(n_hat, thickness))
            }
        };
        inner_verts.push(inner_v);
    }
    // Cavity-inversion guard: the inner polyhedron under the
    // original connectivity must keep positive signed volume.
    // When the offset planes cross (thickness beyond the
    // cavity), it inverts and its volume goes non-positive —
    // refuse by name instead of relying on the invariant gate
    // alone (an inverted inner shell can still be manifold
    // with positive total volume).
    let inner_mesh = Mesh {
        verts: inner_verts.clone(),
        faces: mesh.faces.clone(),
        materials: Vec::new(),
        uvs: None,
        uvs1: None,
        targets: Vec::new(),
        weights: Vec::new(),
        skin: None,
        joints: None,
        skin_weights: None,
    };
    if inner_mesh.signed_volume() <= 0.0 {
        return Err(refused(format!(
            "shell: thickness {thickness} inverts the cavity (inner offset polyhedron has non-positive volume); refusing"
        )));
    }
    let mut verts: Vec<V3> = mesh.verts.clone();
    verts.extend_from_slice(&inner_verts);
    let inner = |v: u32| -> u32 { v + nv as u32 };
    let mut faces: Vec<Face> = Vec::new();
    for (fi, f) in mesh.faces.iter().enumerate() {
        if open_top && top_faces.contains(&fi) {
            continue;
        }
        faces.push(f.clone());
    }
    for (fi, f) in mesh.faces.iter().enumerate() {
        if open_top && top_faces.contains(&fi) {
            continue;
        }
        let mut nf = Face::new([inner(f.verts[0]), inner(f.verts[2]), inner(f.verts[1])]);
        nf.tags = f.tags.clone();
        nf.tags.insert("inner".to_string());
        nf.mat = f.mat;
        faces.push(nf);
    }
    if open_top {
        // Bridge every edge shared by exactly one dropped top
        // face and one kept face, following the top face's
        // traversal of the edge.
        for half in mesh.edge_map().values() {
            if half.len() != 2 {
                continue;
            }
            let (f0, f1) = (half[0].0, half[1].0);
            let (top_half, _) = if top_faces.contains(&f0) && !top_faces.contains(&f1) {
                (half[0], half[1])
            } else if top_faces.contains(&f1) && !top_faces.contains(&f0) {
                (half[1], half[0])
            } else {
                continue;
            };
            let (a, b) = (top_half.1, top_half.2);
            faces.push(Face::new([a, b, inner(b)]).with_tag("wall"));
            faces.push(Face::new([a, inner(b), inner(a)]).with_tag("wall"));
        }
    }
    // UV behaviour: shell CLEARS the UV set — the inner
    // offset surface has no UV provenance from the outer
    // surface. The DSL stage layer reports the clear.
    // Morph behaviour: shell CLEARS morph targets, like the
    // UV set — the inner offset surface has no delta
    // provenance. The DSL stage layer reports the clear.
    // Skin behaviour: shell CLEARS the skin binding and
    // arrays, for the same reason; the stage layer reports it.
    let out = Mesh {
        verts,
        faces,
        materials: mesh.materials.clone(),
        uvs: None,
        uvs1: None,
        targets: Vec::new(),
        weights: Vec::new(),
        skin: None,
        joints: None,
        skin_weights: None,
    };
    let report = check_invariants(&out);
    if !report.ok() {
        return Err(refused(format!(
            "shell result failed invariant check: {}",
            report.failures.join("; ")
        )));
    }
    Ok(out)
}

// ----------------------------------------------------------------
// subsurf (Catmull-Clark)
// ----------------------------------------------------------------

/// Catmull-Clark subdivision, `levels` times. Triangles are
/// treated as polygons: each becomes 3 quads, emitted as 6
/// triangles, so the face count multiplies by 6 per level.
/// Face points are centroids; edge points average the edge
/// endpoints and the adjacent face points; vertex points use
/// the standard `(F + 2R + (n-3)V) / n` rule with `F` the
/// average adjacent face point, `R` the average adjacent edge
/// midpoint, and `n` the number of adjacent faces. Boundary
/// edges and vertices (only possible on an open input) fall
/// back to midpoint / boundary rules. Child faces inherit
/// their parent face's tags and material.
///
/// Refusals: `levels` above 3.
pub fn subsurf(mesh: &Mesh, levels: u32) -> Result<Mesh, OpError> {
    if levels > 3 {
        return Err(refused(format!(
            "subsurf levels must be in 0..=3, got {levels}"
        )));
    }
    let mut cur = mesh.clone();
    for _ in 0..levels {
        cur = subsurf_once(&cur);
    }
    // UV behaviour: subsurf CLEARS the UV set — Catmull-Clark
    // limit-surface UVs need the subdivision UV rules, which
    // this kernel does not carry; inventing interpolated UVs
    // here would silently corrupt seams. The DSL stage layer
    // reports the clear. (levels = 0 still clears: the op's
    // contract is uniform.)
    cur.uvs = None;
    cur.uvs1 = None;
    // Morph behaviour: subsurf CLEARS morph targets, like
    // the UV set. The DSL stage layer reports the clear.
    cur.targets = Vec::new();
    cur.weights = Vec::new();
    // Skin behaviour: subsurf CLEARS the skin binding and
    // arrays, like the UV set. The DSL stage layer reports
    // the clear.
    cur.skin = None;
    cur.joints = None;
    cur.skin_weights = None;
    Ok(cur)
}

/// One Catmull-Clark step.
fn subsurf_once(mesh: &Mesh) -> Mesh {
    let nv = mesh.verts.len();
    let nf = mesh.faces.len();
    // Face points.
    let mut face_pts: Vec<V3> = Vec::with_capacity(nf);
    for fi in 0..nf {
        face_pts.push(mesh.face_centroid(fi));
    }
    // Edge points, keyed by undirected edge (BTreeMap order).
    let edge_map = mesh.edge_map();
    let mut edge_pts: BTreeMap<(u32, u32), u32> = BTreeMap::new();
    let mut verts: Vec<V3> = Vec::new();
    // Vertex points occupy 0..nv; edge points follow; face
    // points come last.
    verts.resize(nv, [0.0; 3]);
    for (e, half) in &edge_map {
        let a = mesh.verts[e.0 as usize];
        let b = mesh.verts[e.1 as usize];
        let mut p = add(a, b);
        let mut w = 2.0;
        let mut seen: Vec<usize> = Vec::new();
        for h in half {
            if !seen.contains(&h.0) {
                seen.push(h.0);
                p = add(p, face_pts[h.0]);
                w += 1.0;
            }
        }
        let idx = verts.len() as u32;
        verts.push(scale(p, 1.0 / w));
        edge_pts.insert(*e, idx);
    }
    let face_base = verts.len() as u32;
    verts.extend_from_slice(&face_pts);
    // Adjacency for vertex points.
    let mut v_faces: Vec<Vec<usize>> = vec![Vec::new(); nv];
    let mut v_edges: Vec<Vec<(u32, u32)>> = vec![Vec::new(); nv];
    for (fi, f) in mesh.faces.iter().enumerate() {
        for v in f.verts {
            v_faces[v as usize].push(fi);
        }
    }
    for e in edge_map.keys() {
        v_edges[e.0 as usize].push(*e);
        v_edges[e.1 as usize].push(*e);
    }
    for v in 0..nv {
        let p = mesh.verts[v];
        let adj_faces = &v_faces[v];
        let adj_edges = &v_edges[v];
        if adj_faces.is_empty() || adj_edges.is_empty() {
            verts[v] = p; // isolated vertex: keep it
            continue;
        }
        // Boundary edges at this vertex (one incident face).
        let boundary: Vec<(u32, u32)> = adj_edges
            .iter()
            .copied()
            .filter(|e| edge_map[e].len() == 1)
            .collect();
        if !boundary.is_empty() && boundary.len() <= 2 {
            // Boundary rule: 3/4 V + 1/8 (n1 + n2) over the
            // boundary neighbours (each counted once).
            let mut sum = scale(p, 6.0);
            let mut nbrs: Vec<u32> = Vec::new();
            for e in &boundary {
                let other = if e.0 as usize == v { e.1 } else { e.0 };
                if !nbrs.contains(&other) {
                    nbrs.push(other);
                    sum = add(sum, mesh.verts[other as usize]);
                }
            }
            let w = 6.0 + nbrs.len() as f64;
            verts[v] = scale(sum, 1.0 / w);
            continue;
        }
        let n = adj_faces.len() as f64;
        let mut f_avg = [0.0; 3];
        for &fi in adj_faces {
            f_avg = add(f_avg, face_pts[fi]);
        }
        f_avg = scale(f_avg, 1.0 / n);
        let mut r_avg = [0.0; 3];
        for e in adj_edges {
            let mid = scale(add(mesh.verts[e.0 as usize], mesh.verts[e.1 as usize]), 0.5);
            r_avg = add(r_avg, mid);
        }
        r_avg = scale(r_avg, 1.0 / adj_edges.len() as f64);
        // (F + 2R + (n-3)V) / n
        verts[v] = scale(
            add(add(f_avg, scale(r_avg, 2.0)), scale(p, n - 3.0)),
            1.0 / n,
        );
    }
    // New faces: per triangle, three quads around the face
    // point, each split into two triangles.
    let mut faces: Vec<Face> = Vec::with_capacity(nf * 6);
    let eidx = |a: u32, b: u32| -> u32 {
        let key = if a < b { (a, b) } else { (b, a) };
        edge_pts[&key]
    };
    for (fi, f) in mesh.faces.iter().enumerate() {
        let (a, b, c) = (f.verts[0], f.verts[1], f.verts[2]);
        let fp = face_base + fi as u32;
        let (eab, ebc, eca) = (eidx(a, b), eidx(b, c), eidx(c, a));
        let quads: [[u32; 4]; 3] = [[a, eab, fp, eca], [b, ebc, fp, eab], [c, eca, fp, ebc]];
        for q in quads {
            for tri in [[q[0], q[1], q[2]], [q[0], q[2], q[3]]] {
                let mut nf = Face::new(tri);
                nf.tags = f.tags.clone();
                nf.mat = f.mat;
                faces.push(nf);
            }
        }
    }
    Mesh {
        verts,
        faces,
        materials: mesh.materials.clone(),
        uvs: None,
        uvs1: None,
        targets: Vec::new(),
        weights: Vec::new(),
        skin: None,
        joints: None,
        skin_weights: None,
    }
}

// ----------------------------------------------------------------
// UV operations
// ----------------------------------------------------------------

/// How `uv_project` assigns UVs from positions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UvProjection {
    /// Project onto the plane perpendicular to the axis; the
    /// other two axes map to (u, v) in axis order (x->(y,z),
    /// y->(x,z), z->(x,y)), normalised over the bounding box.
    Planar(Axis),
    /// Per-vertex dominant-axis projection: each vertex uses
    /// the planar projection of its angle-weighted vertex
    /// normal's dominant axis.
    Box,
    /// Wrap around the axis: u is the angle about the axis
    /// (in turns, 0..1, measured from the first perpendicular
    /// axis toward the second), v is the position along the
    /// axis normalised over the bounding box.
    Cylindrical(Axis),
}

fn uv_planar(p: V3, axis: Axis, lo: V3, hi: V3) -> [f32; 2] {
    let (a, b) = match axis {
        Axis::X => (1usize, 2usize),
        Axis::Y => (0usize, 2usize),
        Axis::Z => (0usize, 1usize),
    };
    let norm = |k: usize, v: f64| -> f32 {
        let extent = hi[k] - lo[k];
        if extent > 0.0 {
            ((v - lo[k]) / extent) as f32
        } else {
            0.0
        }
    };
    [norm(a, p[a]), norm(b, p[b])]
}

/// Assign UVs from positions. With `selected` (a face set),
/// only the vertices of selected faces are (re)assigned —
/// vertices used only by unselected faces keep their
/// existing UVs; on a UV-less mesh the set is created with
/// unselected vertices at (0, 0). Without a selection the
/// whole mesh is projected. Cylindrical projection splits
/// no vertices: the angle seam lands wherever a vertex's
/// angle wraps, and triangles crossing the seam interpolate
/// across it (the documented v1 behaviour — seam splitting
/// is a topology change, not a projection).
///
/// `set` selects the UV set: 0 writes `uvs` (TEXCOORD_0),
/// 1 writes `uvs1` (TEXCOORD_1); any other set refuses by
/// name.
///
/// Refusals: a mesh with no vertices; a selection index out
/// of range; a set other than 0 or 1.
pub fn uv_project(
    mesh: &Mesh,
    projection: UvProjection,
    selected: Option<&BTreeSet<usize>>,
    set: usize,
) -> Result<Mesh, OpError> {
    if set > 1 {
        return Err(refused(format!(
            "uv_project refused: UV set {set} does not exist (only sets 0 and 1 are carried)"
        )));
    }
    if mesh.verts.is_empty() {
        return Err(refused("uv_project: mesh has no vertices".to_string()));
    }
    if let Some(sel) = selected {
        for &fi in sel {
            if fi >= mesh.faces.len() {
                return Err(refused(format!(
                    "uv_project: face index {fi} out of range (mesh has {} faces)",
                    mesh.faces.len()
                )));
            }
        }
    }
    let (lo, hi) = bbox(mesh)?;
    let targets: BTreeSet<usize> = match selected {
        Some(sel) => sel
            .iter()
            .flat_map(|&fi| mesh.faces[fi].verts)
            .map(|v| v as usize)
            .collect(),
        None => (0..mesh.verts.len()).collect(),
    };
    let src = if set == 0 { &mesh.uvs } else { &mesh.uvs1 };
    let mut uvs: Vec<[f32; 2]> = src
        .clone()
        .unwrap_or_else(|| vec![[0.0, 0.0]; mesh.verts.len()]);
    for &vi in &targets {
        let p = mesh.verts[vi];
        uvs[vi] = match projection {
            UvProjection::Planar(axis) => uv_planar(p, axis, lo, hi),
            UvProjection::Box => {
                let n = mesh.vertex_normal(vi);
                let axis = if n[0].abs() >= n[1].abs() && n[0].abs() >= n[2].abs() {
                    Axis::X
                } else if n[1].abs() >= n[2].abs() {
                    Axis::Y
                } else {
                    Axis::Z
                };
                uv_planar(p, axis, lo, hi)
            }
            UvProjection::Cylindrical(axis) => {
                let (a, b, along) = match axis {
                    Axis::X => (1usize, 2usize, 0usize),
                    Axis::Y => (0usize, 2usize, 1usize),
                    Axis::Z => (0usize, 1usize, 2usize),
                };
                let ang = p[b].atan2(p[a]);
                let u = (ang / std::f64::consts::TAU).rem_euclid(1.0) as f32;
                let extent = hi[along] - lo[along];
                let v = if extent > 0.0 {
                    ((p[along] - lo[along]) / extent) as f32
                } else {
                    0.0
                };
                [u, v]
            }
        };
    }
    let mut out = mesh.clone();
    if set == 0 {
        out.uvs = Some(uvs);
    } else {
        out.uvs1 = Some(uvs);
    }
    Ok(out)
}

/// Transform UVs in UV space: flip first (u -> 1-u and/or
/// v -> 1-v), then rotate by `rotate_deg` degrees about the
/// (0.5, 0.5) centre, then scale, then offset. With
/// `selected` (a face set), only the vertices of selected
/// faces are transformed. `set` selects the UV set (0 or 1,
/// as in [`uv_project`]).
///
/// Refusals: a mesh with no such UV set (by name — project
/// first); a non-finite scale/offset/rotation; a selection
/// index out of range; a set other than 0 or 1.
#[allow(clippy::too_many_arguments)]
pub fn uv_transform(
    mesh: &Mesh,
    scale: [f64; 2],
    offset: [f64; 2],
    rotate_deg: f64,
    flip_u: bool,
    flip_v: bool,
    selected: Option<&BTreeSet<usize>>,
    set: usize,
) -> Result<Mesh, OpError> {
    if set > 1 {
        return Err(refused(format!(
            "uv_transform refused: UV set {set} does not exist (only sets 0 and 1 are carried)"
        )));
    }
    let src_opt = if set == 0 { &mesh.uvs } else { &mesh.uvs1 };
    let Some(src) = src_opt else {
        return Err(refused(format!(
            "uv_transform refused: mesh has no UV set {set} (run uv_project with set={set} first)"
        )));
    };
    for (what, v) in [
        ("uv_transform scale u", scale[0]),
        ("uv_transform scale v", scale[1]),
        ("uv_transform offset u", offset[0]),
        ("uv_transform offset v", offset[1]),
        ("uv_transform rotate", rotate_deg),
    ] {
        check_finite(what, v)?;
    }
    if let Some(sel) = selected {
        for &fi in sel {
            if fi >= mesh.faces.len() {
                return Err(refused(format!(
                    "uv_transform: face index {fi} out of range (mesh has {} faces)",
                    mesh.faces.len()
                )));
            }
        }
    }
    let targets: Option<BTreeSet<usize>> = selected.map(|sel| {
        sel.iter()
            .flat_map(|&fi| mesh.faces[fi].verts)
            .map(|v| v as usize)
            .collect()
    });
    let (sin, cos) = rotate_deg.to_radians().sin_cos();
    let mut uvs = src.clone();
    for (vi, t) in uvs.iter_mut().enumerate() {
        if let Some(set) = &targets
            && !set.contains(&vi)
        {
            continue;
        }
        let (mut u, mut v) = (f64::from(t[0]), f64::from(t[1]));
        if flip_u {
            u = 1.0 - u;
        }
        if flip_v {
            v = 1.0 - v;
        }
        let (cu, cv) = (u - 0.5, v - 0.5);
        let (ru, rv) = (cos * cu - sin * cv, sin * cu + cos * cv);
        u = ru * scale[0] + 0.5 + offset[0];
        v = rv * scale[1] + 0.5 + offset[1];
        *t = [u as f32, v as f32];
    }
    let mut out = mesh.clone();
    if set == 0 {
        out.uvs = Some(uvs);
    } else {
        out.uvs1 = Some(uvs);
    }
    Ok(out)
}

// ----------------------------------------------------------------
// Skin binding and weight painting
// ----------------------------------------------------------------

/// Bind a mesh to a skeleton (by document skeleton-table
/// index): the binding is set and the per-vertex joint /
/// weight arrays are (re)created all-zero — every vertex
/// starts unbound, and `paint_weight` assigns influence.
/// Rebinding a skinned mesh replaces its arrays the same
/// way.
pub fn bind_skin(mesh: &Mesh, skeleton: u32) -> Mesh {
    let mut out = mesh.clone();
    out.skin = Some(skeleton);
    out.joints = Some(vec![[0; 4]; mesh.verts.len()]);
    out.skin_weights = Some(vec![[0.0; 4]; mesh.verts.len()]);
    out
}

/// Paint skin weights: for every vertex of the selected
/// faces, assign `joint` (a joint name in `skeleton`) as
/// the vertex's sole influence with weight `w`.
///
/// v1 is HARD ASSIGNMENT: the other influences are
/// normalised out (zeroed), so `w` must be exactly 1.0 —
/// anything else refuses by name rather than leaving a row
/// that does not sum to 1. Smooth blending is authored by
/// importing it or by a future soft-paint; it is not
/// approximated here.
///
/// Refusals: the mesh is not skin-bound; its skin arrays
/// are missing; the joint name is unknown in the skeleton;
/// `w` is not 1.0; a selection index out of range.
pub fn paint_weight(
    mesh: &Mesh,
    skeleton: &crate::skin::Skeleton,
    joint: &str,
    w: f64,
    selected: &BTreeSet<usize>,
) -> Result<Mesh, OpError> {
    if mesh.skin.is_none() {
        return Err(refused(
            "paint_weight refused: the mesh is not bound to a skeleton (bind it with skin() first)"
                .to_string(),
        ));
    }
    let (Some(src_joints), Some(src_weights)) = (&mesh.joints, &mesh.skin_weights) else {
        return Err(refused(
            "paint_weight refused: the mesh is skin-bound but carries no joint/weight arrays"
                .to_string(),
        ));
    };
    let Some(joint_idx) = skeleton.joint_index(joint) else {
        return Err(refused(format!(
            "paint_weight refused: skeleton '{}' has no joint '{joint}'",
            skeleton.name
        )));
    };
    if w != 1.0 {
        return Err(refused(format!(
            "paint_weight refused: v1 painting is hard assignment and needs w = 1.0, got {w} (other influences are normalised out, so a partial weight would leave the row unnormalised)"
        )));
    }
    for &fi in selected {
        if fi >= mesh.faces.len() {
            return Err(refused(format!(
                "paint_weight: face index {fi} out of range (mesh has {} faces)",
                mesh.faces.len()
            )));
        }
    }
    let mut joints = src_joints.clone();
    let mut weights = src_weights.clone();
    let mut touched: BTreeSet<usize> = BTreeSet::new();
    for &fi in selected {
        for v in mesh.faces[fi].verts {
            touched.insert(v as usize);
        }
    }
    for vi in touched {
        joints[vi] = [joint_idx as u16, 0, 0, 0];
        weights[vi] = [1.0, 0.0, 0.0, 0.0];
    }
    let mut out = mesh.clone();
    out.joints = Some(joints);
    out.skin_weights = Some(weights);
    Ok(out)
}

/// Refuse a deform of a target-carrying mesh by name: the
/// deform moves the base positions, so every stored delta
/// would silently go stale. The honest rule is to refuse —
/// drop the targets first (`drop_target`) if the deform is
/// really wanted.
fn refuse_if_targets(mesh: &Mesh, op: &str) -> Result<(), OpError> {
    if !mesh.targets.is_empty() {
        return Err(refused(format!(
            "{op} refused: mesh carries {} morph target(s) ({}); deforming the base would leave the deltas stale — drop_target them first",
            mesh.targets.len(),
            mesh.targets
                .iter()
                .map(|t| t.name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        )));
    }
    Ok(())
}

/// Author a morph target on `mesh` from a posed copy: the
/// target's deltas are `posed - base` per vertex, in vertex
/// order. The posed copy must be the same mesh under a
/// vertex-order-preserving transform (move/rot/scale/mirror
/// of the base, for example).
///
/// Refusals: a vertex-count mismatch between base and posed
/// (by name); a duplicate target name; an empty name.
pub fn add_target(mesh: &Mesh, posed: &Mesh, name: &str) -> Result<Mesh, OpError> {
    if name.is_empty() {
        return Err(refused(
            "add_target refused: target name is empty".to_string(),
        ));
    }
    if mesh.targets.iter().any(|t| t.name == name) {
        return Err(refused(format!(
            "add_target refused: morph target '{name}' already exists on this mesh (duplicate target name)"
        )));
    }
    if posed.verts.len() != mesh.verts.len() {
        return Err(refused(format!(
            "add_target refused: posed copy has {} vertices but the base mesh has {} (vertex-count mismatch; deltas are per-vertex)",
            posed.verts.len(),
            mesh.verts.len()
        )));
    }
    let deltas: Vec<[f32; 3]> = mesh
        .verts
        .iter()
        .zip(posed.verts.iter())
        .map(|(b, p)| {
            // Normalise -0.0 to 0.0 ("zero is 0, never -0").
            let z = |v: f64| if v == 0.0 { 0.0 } else { v };
            [
                z(p[0] - b[0]) as f32,
                z(p[1] - b[1]) as f32,
                z(p[2] - b[2]) as f32,
            ]
        })
        .collect();
    let mut out = mesh.clone();
    out.targets.push(MorphTarget {
        name: name.to_string(),
        pos_deltas: deltas,
    });
    if !out.weights.is_empty() {
        out.weights.push(0.0);
    }
    Ok(out)
}

/// Set the default weight of one target. glTF weights are
/// unbounded in theory, but the estate's governed-expression
/// idiom clamps default weights to [0, 1] — a weight outside
/// that range refuses by name rather than clamping silently.
///
/// Refusals: an unknown target name; a weight outside
/// [0, 1] or non-finite.
pub fn set_weight(mesh: &Mesh, name: &str, w: f64) -> Result<Mesh, OpError> {
    let Some(idx) = mesh.targets.iter().position(|t| t.name == name) else {
        return Err(refused(format!(
            "set_weight refused: no morph target named '{name}' on this mesh"
        )));
    };
    if !w.is_finite() || !(0.0..=1.0).contains(&w) {
        return Err(refused(format!(
            "set_weight refused: weight {w} for target '{name}' is outside [0, 1]"
        )));
    }
    let mut out = mesh.clone();
    if out.weights.is_empty() {
        out.weights = vec![0.0; out.targets.len()];
    }
    out.weights[idx] = w as f32;
    Ok(out)
}

/// Drop one morph target (and its default weight).
///
/// Refusals: an unknown target name.
pub fn drop_target(mesh: &Mesh, name: &str) -> Result<Mesh, OpError> {
    let Some(idx) = mesh.targets.iter().position(|t| t.name == name) else {
        return Err(refused(format!(
            "drop_target refused: no morph target named '{name}' on this mesh"
        )));
    };
    let mut out = mesh.clone();
    out.targets.remove(idx);
    if !out.weights.is_empty() {
        out.weights.remove(idx);
    }
    Ok(out)
}

/// The two axes other than `axis`, in cyclic order: for axis
/// X the pair is (Y, Z), for Y it is (Z, X), for Z it is
/// (X, Y). Deform rotations act in the plane of that pair
/// (bend uses the first of the pair as its in-plane axis).
fn cyclic_pair(axis: Axis) -> (usize, usize) {
    let a = axis_index(axis);
    ((a + 1) % 3, (a + 2) % 3)
}

/// Bend a mesh progressively along `axis`: a vertex at
/// distance `u` past `center` along the axis (and `v` along
/// the cyclic next axis) is rotated in the (axis, next-axis)
/// plane about the pivot line through `center` by
/// `angle_deg * u / span`, where `span` is the bounding-box
/// extent along the axis past `center` — so the far end
/// reaches the full angle and vertices at or before `center`
/// are unchanged. `center = None` uses the bounding-box
/// minimum along the axis. Positions only; UVs carry
/// unchanged.
///
/// Refusals: a mesh carrying morph targets (by name — see
/// [`refuse_if_targets`]); a non-finite angle or center; no
/// extent past `center`.
pub fn bend(mesh: &Mesh, axis: Axis, angle_deg: f64, center: Option<f64>) -> Result<Mesh, OpError> {
    refuse_if_targets(mesh, "bend")?;
    check_finite("bend angle", angle_deg)?;
    let a = axis_index(axis);
    let (b, _) = cyclic_pair(axis);
    let (lo, hi) = bbox(mesh)?;
    let center = match center {
        Some(c) => {
            check_finite("bend center", c)?;
            c
        }
        None => lo[a],
    };
    let span = hi[a] - center;
    if span <= 0.0 {
        return Err(refused(format!(
            "bend refused: no extent along the axis past center {center} (bbox max is {})",
            hi[a]
        )));
    }
    let total = angle_deg.to_radians();
    let mut out = mesh.clone();
    for v in &mut out.verts {
        let u = v[a] - center;
        if u <= 0.0 {
            continue;
        }
        let phi = total * (u / span);
        let (s, c) = phi.sin_cos();
        let w = v[b];
        v[a] = center + u * c - w * s;
        v[b] = u * s + w * c;
    }
    Ok(out)
}

/// Twist a mesh about `axis`: each vertex rotates in the
/// plane perpendicular to the axis by an angle interpolated
/// linearly from 0 at `from` to `angle_deg` at `to` along
/// the axis (clamped outside the range). `from`/`to` default
/// to the bounding-box extent along the axis. Positions
/// only; UVs carry unchanged.
///
/// Refusals: a mesh carrying morph targets; non-finite
/// parameters; `from == to`.
pub fn twist(
    mesh: &Mesh,
    axis: Axis,
    angle_deg: f64,
    from: Option<f64>,
    to: Option<f64>,
) -> Result<Mesh, OpError> {
    refuse_if_targets(mesh, "twist")?;
    check_finite("twist angle", angle_deg)?;
    let a = axis_index(axis);
    let (b, c) = cyclic_pair(axis);
    let (lo, hi) = bbox(mesh)?;
    let from = match from {
        Some(v) => {
            check_finite("twist from", v)?;
            v
        }
        None => lo[a],
    };
    let to = match to {
        Some(v) => {
            check_finite("twist to", v)?;
            v
        }
        None => hi[a],
    };
    if from == to {
        return Err(refused(format!(
            "twist refused: from == to ({from}); the interpolation range is empty"
        )));
    }
    let total = angle_deg.to_radians();
    let mut out = mesh.clone();
    for v in &mut out.verts {
        let t = ((v[a] - from) / (to - from)).clamp(0.0, 1.0);
        if t == 0.0 {
            continue;
        }
        let (s, co) = (total * t).sin_cos();
        let (x, y) = (v[b], v[c]);
        v[b] = x * co - y * s;
        v[c] = x * s + y * co;
    }
    Ok(out)
}

/// Taper a mesh along `axis`: the cross-section coordinates
/// (the two axes other than `axis`) scale by a factor
/// interpolated linearly from `from_scale` at `from` to
/// `to_scale` at `to` along the axis (clamped outside the
/// range). `from`/`to` default to the bounding-box extent
/// along the axis. Positions only; UVs carry unchanged.
///
/// Refusals: a mesh carrying morph targets; non-finite
/// parameters; a negative scale; `from == to`.
pub fn taper(
    mesh: &Mesh,
    axis: Axis,
    from_scale: f64,
    to_scale: f64,
    from: Option<f64>,
    to: Option<f64>,
) -> Result<Mesh, OpError> {
    refuse_if_targets(mesh, "taper")?;
    check_finite("taper from_scale", from_scale)?;
    check_finite("taper to_scale", to_scale)?;
    if from_scale < 0.0 || to_scale < 0.0 {
        return Err(refused(format!(
            "taper refused: scales must be non-negative, got {from_scale} -> {to_scale}"
        )));
    }
    let a = axis_index(axis);
    let (b, c) = cyclic_pair(axis);
    let (lo, hi) = bbox(mesh)?;
    let from = match from {
        Some(v) => {
            check_finite("taper from", v)?;
            v
        }
        None => lo[a],
    };
    let to = match to {
        Some(v) => {
            check_finite("taper to", v)?;
            v
        }
        None => hi[a],
    };
    if from == to {
        return Err(refused(format!(
            "taper refused: from == to ({from}); the interpolation range is empty"
        )));
    }
    let mut out = mesh.clone();
    for v in &mut out.verts {
        let t = ((v[a] - from) / (to - from)).clamp(0.0, 1.0);
        let s = from_scale + (to_scale - from_scale) * t;
        v[b] *= s;
        v[c] *= s;
    }
    Ok(out)
}
