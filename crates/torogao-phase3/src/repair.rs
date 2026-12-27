//! The bounded repair set (SPEC §6, Step 3) — a
//! closed list of six named commands. Each operation
//! is a pure function from document to document (or a
//! named refusal): the command stack wraps it with a
//! delta before-image, so a refusal leaves the stack
//! byte-identical by construction.
//!
//! Determinism (SPEC §3.3): vertices and faces are
//! visited in index order, edges through the sorted
//! edge census (`doc::edge_faces`), and hash maps are
//! used for lookup only — never iterated into output
//! order.

use crate::doc::{
    MeshDoc, MeshRefusal, averaged_weights, boundary_loops, edge_faces, face_area,
};

/// `mesh.repair.merge_duplicates` payload: the merge
/// epsilon; 0 (the default) is exact bit equality.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct MergeDuplicates {
    #[serde(default)]
    pub epsilon: f32,
}

/// `mesh.repair.weld` payload: the weld epsilon;
/// 0 (the default) is exact bit equality.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Weld {
    #[serde(default)]
    pub epsilon: f32,
}

/// `mesh.repair.fill_holes` payload: the boundary-loop
/// vertex bound; a loop above it refuses the command.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FillHoles {
    #[serde(default = "default_max_loop")]
    pub max_loop: usize,
}

fn default_max_loop() -> usize {
    4096
}

/// `mesh.repair.remove_degenerate` payload: faces
/// whose area is at or below the epsilon are removed
/// (0 = zero-area faces only).
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct RemoveDegenerate {
    #[serde(default)]
    pub epsilon: f32,
}

/// What a merge-class command did, for the measure
/// harness and the landing account.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MergeStats {
    /// Vertices merged away (old count − new count).
    pub merged_vertices: usize,
    /// Faces dropped because merging gave them a
    /// repeated vertex index.
    pub dropped_faces: usize,
    /// Faces dropped as exact duplicates of an earlier
    /// face (weld only; merge_duplicates keeps them).
    pub duplicate_faces: usize,
}

fn check_epsilon(epsilon: f32) -> Result<(), MeshRefusal> {
    if !epsilon.is_finite() || epsilon < 0.0 {
        return Err(MeshRefusal::new(
            "InvalidEpsilon",
            format!("epsilon {epsilon} must be finite and non-negative"),
        ));
    }
    Ok(())
}

/// The shared merge core of `merge_duplicates` and
/// `weld`. Survivor rule (SPEC §6): vertices are
/// visited in index order; a vertex joins the earliest
/// surviving vertex within the epsilon (Euclidean
/// distance; epsilon 0 = exact bit equality), and
/// otherwise becomes a survivor itself. Survivors keep
/// their own UV/mask/weights and their relative order;
/// the new buffer is the survivors in index order.
/// Faces are remapped; a face left with a repeated
/// index is dropped (it is degenerate by the
/// document's own definition). `drop_duplicate_faces`
/// is weld's stated extra: after remapping, a face
/// whose recorded tuple exactly equals an earlier
/// face's is dropped.
fn merge_core(
    doc: &MeshDoc,
    epsilon: f32,
    drop_duplicate_faces: bool,
) -> Result<(MeshDoc, MergeStats), MeshRefusal> {
    check_epsilon(epsilon)?;
    let n = doc.positions.len();
    // survivor_of[i] = new index of vertex i's survivor.
    let mut survivor_of: Vec<u32> = vec![0; n];
    let mut survivors: Vec<u32> = Vec::new();
    if epsilon == 0.0 {
        // Exact: the first vertex with a given bit
        // pattern survives. The map is lookup-only.
        let mut first_at: std::collections::HashMap<(u32, u32, u32), u32> =
            std::collections::HashMap::new();
        for (i, p) in doc.positions.iter().enumerate() {
            let key = (p[0].to_bits(), p[1].to_bits(), p[2].to_bits());
            match first_at.get(&key) {
                Some(&s) => survivor_of[i] = survivor_of[s as usize],
                None => {
                    first_at.insert(key, i as u32);
                    survivor_of[i] = survivors.len() as u32;
                    survivors.push(i as u32);
                }
            }
        }
    } else {
        // Epsilon: survivors are bucketed by the cell
        // of their position (cell size = epsilon); a
        // vertex checks its own and the 26 neighbouring
        // cells' survivors, in ascending survivor order,
        // and joins the first within epsilon. The map
        // is lookup-only; candidate order comes from
        // the survivor list, never from map iteration.
        let cell_of = |p: [f32; 3]| -> (i64, i64, i64) {
            (
                (p[0] / epsilon).floor() as i64,
                (p[1] / epsilon).floor() as i64,
                (p[2] / epsilon).floor() as i64,
            )
        };
        let mut cells: std::collections::HashMap<(i64, i64, i64), Vec<u32>> =
            std::collections::HashMap::new();
        for (i, p) in doc.positions.iter().enumerate() {
            let (cx, cy, cz) = cell_of(*p);
            let mut candidates: Vec<u32> = Vec::new();
            for dx in -1..=1 {
                for dy in -1..=1 {
                    for dz in -1..=1 {
                        if let Some(list) = cells.get(&(cx + dx, cy + dy, cz + dz)) {
                            candidates.extend_from_slice(list);
                        }
                    }
                }
            }
            candidates.sort_unstable();
            let mut joined: Option<u32> = None;
            for &s in &candidates {
                let sp = doc.positions[s as usize];
                let d = crate::doc::dist(sp, *p);
                if d <= epsilon {
                    joined = Some(survivor_of[s as usize]);
                    break;
                }
            }
            match joined {
                Some(new_idx) => survivor_of[i] = new_idx,
                None => {
                    survivor_of[i] = survivors.len() as u32;
                    survivors.push(i as u32);
                    cells.entry((cx, cy, cz)).or_default().push(i as u32);
                }
            }
        }
    }
    let mut positions: Vec<[f32; 3]> = Vec::with_capacity(survivors.len());
    let mut uv: Vec<[f32; 2]> = Vec::with_capacity(survivors.len());
    let mut mask: Vec<f32> = Vec::with_capacity(survivors.len());
    let mut weights: Vec<Vec<crate::doc::SkinWeight>> = Vec::with_capacity(survivors.len());
    for &s in &survivors {
        let s = s as usize;
        positions.push(doc.positions[s]);
        uv.push(doc.uv[s]);
        mask.push(doc.mask[s]);
        weights.push(doc.weights[s].clone());
    }
    let uv_atlas: Vec<u32> = if doc.uv_atlas.len() == doc.positions.len() {
        survivors.iter().map(|&s| doc.uv_atlas[s as usize]).collect()
    } else {
        Vec::new()
    };
    let mut faces: Vec<Vec<u32>> = Vec::with_capacity(doc.faces.len());
    let mut dropped_faces = 0usize;
    let mut duplicate_faces = 0usize;
    // Weld's duplicate-face census: lookup-only set;
    // face order in the output comes from the scan.
    let mut seen_faces: std::collections::HashSet<Vec<u32>> =
        std::collections::HashSet::new();
    for face in &doc.faces {
        let mapped: Vec<u32> = face
            .iter()
            .map(|&idx| survivor_of[idx as usize])
            .collect();
        let mut degenerate = false;
        for (k, &idx) in mapped.iter().enumerate() {
            if mapped[..k].contains(&idx) {
                degenerate = true;
                break;
            }
        }
        if degenerate {
            dropped_faces += 1;
            continue;
        }
        if drop_duplicate_faces && !seen_faces.insert(mapped.clone()) {
            duplicate_faces += 1;
            continue;
        }
        faces.push(mapped);
    }
    // Seams remap through the merge; a seam that
    // collapses to a self-edge is dropped, and the
    // list is re-normalised.
    let mut seams: Vec<[u32; 2]> = Vec::new();
    for seam in &doc.seams {
        let a = survivor_of[seam[0] as usize];
        let b = survivor_of[seam[1] as usize];
        if a != b {
            seams.push([a.min(b), a.max(b)]);
        }
    }
    seams.sort_unstable();
    seams.dedup();
    // Provenance remaps through the merge like the
    // seams: an output vertex IS its survivor and
    // carries its survivor's weights, so it keeps
    // its survivor's donor.
    let donors: Vec<u32> = if doc.donors.is_empty() {
        Vec::new()
    } else {
        survivors.iter().map(|&s| doc.donors[s as usize]).collect()
    };
    let out = MeshDoc {
        format: doc.format.clone(),
        name: doc.name.clone(),
        level: doc.level,
        positions,
        faces,
        uv,
        uv_atlas,
        mask,
        weights,
        seams,
        donors,
    };
    out.validate()?;
    Ok((
        out,
        MergeStats {
            merged_vertices: n - survivors.len(),
            dropped_faces,
            duplicate_faces,
        },
    ))
}

/// `mesh.repair.merge_duplicates` (SPEC §6).
pub fn merge_duplicates(
    doc: &MeshDoc,
    payload: &MergeDuplicates,
) -> Result<(MeshDoc, MergeStats), MeshRefusal> {
    merge_core(doc, payload.epsilon, false)
}

/// `mesh.repair.weld` (SPEC §6): in this tree's
/// shared-index document model an unwelded segment
/// grid appears as duplicate-coordinate vertices with
/// faces split across them, so weld is the merge core
/// plus the stated extra — faces that become exact
/// duplicates of an earlier face through the weld are
/// dropped. The account of record states this
/// equivalence plainly.
pub fn weld(doc: &MeshDoc, payload: &Weld) -> Result<(MeshDoc, MergeStats), MeshRefusal> {
    merge_core(doc, payload.epsilon, true)
}

/// `mesh.repair.fill_holes` (SPEC §6): every boundary
/// loop is filled with a fan to its centroid; the
/// centroid vertex is appended in loop-discovery
/// order and inherits the loop vertices' averaged
/// attributes (the subdivision averaging rule). A
/// loop above the recorded bound refuses the whole
/// command before anything is built, as does a
/// boundary vertex whose chaining is ambiguous.
pub fn fill_holes(
    doc: &MeshDoc,
    payload: &FillHoles,
) -> Result<(MeshDoc, usize), MeshRefusal> {
    let (loops, ambiguous) = boundary_loops(doc);
    if let Some(&v) = ambiguous.first() {
        return Err(MeshRefusal::new(
            "AmbiguousBoundary",
            format!(
                "boundary vertex {v} does not have exactly two boundary edges; its loop cannot be chained deterministically"
            ),
        ));
    }
    for (li, lp) in loops.iter().enumerate() {
        if lp.len() > payload.max_loop {
            return Err(MeshRefusal::new(
                "FillLoopTooLarge",
                format!(
                    "boundary loop {li} has {} vertices, above the recorded bound of {}",
                    lp.len(),
                    payload.max_loop
                ),
            ));
        }
    }
    let mut out = doc.clone();
    let mut filled = 0usize;
    for lp in &loops {
        let centroid_idx = out.positions.len() as u32;
        let mut pos = [0.0f32; 3];
        let mut uv_acc = [0.0f32; 2];
        let mut mask_acc = 0.0f32;
        for &v in lp {
            let p = doc.positions[v as usize];
            pos[0] += p[0];
            pos[1] += p[1];
            pos[2] += p[2];
            let u = doc.uv[v as usize];
            uv_acc[0] += u[0];
            uv_acc[1] += u[1];
            mask_acc += doc.mask[v as usize];
        }
        let inv = 1.0 / lp.len() as f32;
        out.positions.push([pos[0] * inv, pos[1] * inv, pos[2] * inv]);
        out.uv.push([uv_acc[0] * inv, uv_acc[1] * inv]);
        out.mask.push(mask_acc * inv);
        let parents: Vec<&Vec<crate::doc::SkinWeight>> =
            lp.iter().map(|&v| &doc.weights[v as usize]).collect();
        out.weights.push(averaged_weights(&parents));
        if !out.donors.is_empty() {
            // The centroid's weights are the loop's
            // average — no single donor.
            out.donors.push(crate::doc::NO_DONOR);
        }
        // The loop is walked in the direction its
        // edges are traversed by their one face, so
        // the fan triangle for boundary edge
        // (v_i -> v_{i+1}) must traverse it oppositely:
        // (centroid, v_{i+1}, v_i).
        for k in 0..lp.len() {
            let a = lp[k];
            let b = lp[(k + 1) % lp.len()];
            out.faces.push(vec![centroid_idx, b, a]);
        }
        filled += 1;
    }
    out.validate()?;
    Ok((out, filled))
}

/// `mesh.repair.remove_degenerate` (SPEC §6): faces
/// with a repeated index, or fan area at or below the
/// recorded epsilon, are removed. The vertex buffer
/// is unchanged.
pub fn remove_degenerate(
    doc: &MeshDoc,
    payload: &RemoveDegenerate,
) -> Result<(MeshDoc, usize), MeshRefusal> {
    check_epsilon(payload.epsilon)?;
    let mut out = doc.clone();
    let before = out.faces.len();
    out.faces.retain(|face| {
        let mut repeated = false;
        for (k, &idx) in face.iter().enumerate() {
            if face[..k].contains(&idx) {
                repeated = true;
                break;
            }
        }
        !repeated && face_area(doc, face) > payload.epsilon
    });
    let removed = before - out.faces.len();
    out.validate()?;
    Ok((out, removed))
}

/// Whether every vertex's adjacent faces form one
/// fan component (faces linked through edges at that
/// vertex). The vertex half of the manifold census.
pub fn all_fans_connected(doc: &MeshDoc) -> bool {
    let (_, vertex_faces) = doc.adjacency();
    for (v, faces) in vertex_faces.iter().enumerate() {
        if faces.len() < 2 {
            continue;
        }
        // BFS over the fan from its lowest face.
        let mut seen: Vec<bool> = vec![false; faces.len()];
        let mut stack = vec![0usize];
        seen[0] = true;
        while let Some(i) = stack.pop() {
            let fa = &doc.faces[faces[i] as usize];
            for (j, &fj) in faces.iter().enumerate() {
                if seen[j] {
                    continue;
                }
                let fb = &doc.faces[fj as usize];
                if fa.iter().any(|&x| x != v as u32 && fb.contains(&x)) {
                    seen[j] = true;
                    stack.push(j);
                }
            }
        }
        if seen.iter().any(|&s| !s) {
            return false;
        }
    }
    true
}

/// Edges carrying more than two faces — the
/// non-manifold edge set, in sorted edge order. Used
/// by `fix_normals`' refusal, `make_manifold`'s work
/// list and `retopo.commit`'s shape checks.
pub fn overfull_edges(doc: &MeshDoc) -> Vec<(u32, u32)> {
    edge_faces(doc)
        .into_iter()
        .filter(|(_, faces)| faces.len() > 2)
        .map(|(edge, _)| edge)
        .collect()
}

/// `mesh.repair.make_manifold` (SPEC §6): split
/// non-manifold edges and vertices by duplication in
/// index order until no edge carries more than two
/// faces and every vertex's face fan is connected.
///
/// Edge rule: an edge's faces, in ascending face
/// order, are grouped into consecutive pairs; the
/// first pair keeps the edge's vertices and each
/// later pair (or a lone leftover face) receives
/// freshly appended duplicates of both endpoints, so
/// every copy of the edge carries at most two faces.
/// Vertex rule: a vertex whose adjacent faces form
/// more than one fan component (faces linked through
/// edges at that vertex) is duplicated per extra
/// component, components in order of their lowest
/// face index. Passes repeat until a pass changes
/// nothing; the result is verified against the edge
/// census before it is returned.
///
/// Boundary edges (one face) are untouched: splitting
/// cannot give a boundary edge a second face — closing
/// boundaries is `fill_holes`' job. Seams are kept
/// only where their edge survives on the original
/// vertex pair; the kept set is re-normalised.
pub fn make_manifold(doc: &MeshDoc) -> Result<MeshDoc, MeshRefusal> {
    let mut out = doc.clone();
    const MAX_PASSES: usize = 128;
    for _pass in 0..MAX_PASSES {
        let mut changed = false;
        // Edge pass.
        let census = edge_faces(&out);
        for ((a, b), faces) in census.iter().filter(|(_, f)| f.len() > 2) {
            let (a, b) = (*a, *b);
            // Groups after the first pair.
            let mut groups: Vec<&[u32]> = Vec::new();
            let mut rest = &faces[2..];
            while rest.len() >= 2 {
                groups.push(&rest[..2]);
                rest = &rest[2..];
            }
            if !rest.is_empty() {
                groups.push(rest);
            }
            for group in groups {
                let dup_a = out.positions.len() as u32;
                out.positions.push(out.positions[a as usize]);
                out.uv.push(out.uv[a as usize]);
                out.mask.push(out.mask[a as usize]);
                out.weights.push(out.weights[a as usize].clone());
                if !out.donors.is_empty() {
                    let d = out.donors[a as usize];
                    out.donors.push(d);
                }
                let dup_b = out.positions.len() as u32;
                out.positions.push(out.positions[b as usize]);
                out.uv.push(out.uv[b as usize]);
                out.mask.push(out.mask[b as usize]);
                out.weights.push(out.weights[b as usize].clone());
                if !out.donors.is_empty() {
                    let d = out.donors[b as usize];
                    out.donors.push(d);
                }
                for &fi in group {
                    let face = &mut out.faces[fi as usize];
                    for idx in face.iter_mut() {
                        if *idx == a {
                            *idx = dup_a;
                        } else if *idx == b {
                            *idx = dup_b;
                        }
                    }
                }
                changed = true;
            }
        }
        // Vertex pass.
        let (_, vertex_faces) = out.adjacency();
        for v in 0..out.positions.len() {
            let faces = &vertex_faces[v];
            if faces.len() < 2 {
                continue;
            }
            // Fan components: two faces are linked if
            // they share an edge through v (another
            // common vertex).
            let mut parent: Vec<usize> = (0..faces.len()).collect();
            fn find(parent: &mut [usize], mut x: usize) -> usize {
                while parent[x] != x {
                    parent[x] = parent[parent[x]];
                    x = parent[x];
                }
                x
            }
            for i in 0..faces.len() {
                for j in (i + 1)..faces.len() {
                    let fa = &out.faces[faces[i] as usize];
                    let fb = &out.faces[faces[j] as usize];
                    let linked = fa
                        .iter()
                        .any(|&x| x != v as u32 && fb.contains(&x));
                    if linked {
                        let (ri, rj) = (find(&mut parent, i), find(&mut parent, j));
                        if ri != rj {
                            parent[ri] = rj;
                        }
                    }
                }
            }
            let mut components: Vec<Vec<u32>> = Vec::new();
            let mut roots: Vec<usize> = Vec::new();
            for (i, &fi) in faces.iter().enumerate() {
                let root = find(&mut parent, i);
                match roots.iter().position(|&r| r == root) {
                    Some(ci) => components[ci].push(fi),
                    None => {
                        roots.push(root);
                        components.push(vec![fi]);
                    }
                }
            }
            if components.len() < 2 {
                continue;
            }
            // Components are in order of their first
            // (lowest) face by construction. The first
            // keeps v; each later one gets a duplicate.
            for component in &components[1..] {
                let dup = out.positions.len() as u32;
                out.positions.push(out.positions[v]);
                out.uv.push(out.uv[v]);
                out.mask.push(out.mask[v]);
                out.weights.push(out.weights[v].clone());
                if !out.donors.is_empty() {
                    let d = out.donors[v];
                    out.donors.push(d);
                }
                for &fi in component {
                    let face = &mut out.faces[fi as usize];
                    for idx in face.iter_mut() {
                        if *idx == v as u32 {
                            *idx = dup;
                        }
                    }
                }
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    if !overfull_edges(&out).is_empty() || !all_fans_connected(&out) {
        return Err(MeshRefusal::new(
            "MakeManifoldDidNotConverge",
            "non-manifold edges or split vertex fans remain after the bounded split passes"
                .to_string(),
        ));
    }
    // Seams survive only on edges that still exist on
    // the original vertex pair.
    let census = edge_faces(&out);
    out.seams.retain(|s| census.contains_key(&(s[0], s[1])));
    out.seams.sort_unstable();
    out.seams.dedup();
    out.validate()?;
    Ok(out)
}
