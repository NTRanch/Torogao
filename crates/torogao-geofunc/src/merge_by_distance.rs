//! Merge by distance (Blender `GeometryNodeMergeByDistance`, mode All) —
//! native port of Blender 5.0.1's `mesh_merge_by_distance_all`
//! (`source/blender/geometry/intern/mesh_merge_by_distance.cc`) on top of
//! `BLI_kdtree_3d_calc_duplicates_fast`
//! (`source/blender/blenlib/intern/kdtree_impl.h`).
//!
//! Semantics established from the Blender source, confirmed by the
//! captured differentials in `tests/merge_by_distance_diff.rs`:
//!
//! * Grouping is NOT transitive closure and NOT single-linkage: source
//!   vertices are visited in index order; the first unclaimed vertex
//!   becomes a group root and claims every still-unclaimed vertex the
//!   balanced-KD-tree duplicate search reaches within `distance` of the
//!   root's ORIGINAL position. Claimed vertices never search, so a chain
//!   of points each within `distance` of the next merges as consecutive
//!   pairs, not as one group.
//! * The duplicate search prunes with `<=` / `>=` against the split
//!   plane, so a vertex exactly `distance` away along a split axis can
//!   be missed depending on tree shape. The KD-tree balance (quicksort
//!   median partition, slot-owned split axis, head-only swaps) is ported
//!   bit-for-bit so this edge behaviour matches.
//! * A kept vertex's position is the equal-weight average of its group:
//!   `sum(member * (1.0 / count))` accumulated in ascending member index
//!   order, in `f32` (Blender `CustomData_interp` for float3).
//! * Kept vertices (unmerged vertices and group roots) keep ascending
//!   original index order; the output index of a merged vertex is its
//!   root's output index.
//! * Faces/loops follow Blender's weld machinery: collapsed edges drop
//!   loops, a face whose loops repeat a vertex non-consecutively is
//!   split along the repeat (recursively), faces left with fewer than
//!   three loops die, and duplicate faces (same corner-edge set) are
//!   removed keeping the first.
//!
//! Selection is all-true (the corpus never exercises a selection field
//! on this node) and only vertex positions / face topology are carried;
//! corner data (normals, UVs) is the corner-normal stage's concern.

const OUT_OF_CONTEXT: i32 = -1;
const ELEM_COLLAPSED: i32 = -2;
const KD_NODE_UNSET: u32 = u32::MAX;

/// A merged mesh: the vertex/face view [`crate::export::ExportMesh`]
/// carries, minus corner data.
#[derive(Debug, Clone, PartialEq)]
pub struct MergedMesh {
    pub verts: Vec<[f32; 3]>,
    /// `(loop_start, loop_total)` per face.
    pub polys: Vec<(u32, u32)>,
    /// Vertex index per loop.
    pub loops: Vec<u32>,
}

/// Merge every vertex within `distance` of a group root (see module
/// docs). Pure function; inputs are the same views the export stage
/// consumes.
pub fn merge_by_distance(
    verts: &[[f32; 3]],
    polys: &[(u32, u32)],
    loops: &[u32],
    distance: f32,
) -> MergedMesh {
    let input = MergedMesh {
        verts: verts.to_vec(),
        polys: polys.to_vec(),
        loops: loops.to_vec(),
    };
    if verts.is_empty() {
        return input;
    }
    let mut dest_map = vec![OUT_OF_CONTEXT; verts.len()];
    let kill = calc_duplicates_fast(verts, distance, &mut dest_map);
    if kill == 0 {
        return input;
    }
    create_merged_mesh(verts, polys, loops, dest_map, kill)
}

/* ------------------------------------------------------------------ */
/* KD-tree (BLI_kdtree_3d): insert in index order, balance, dedupe.    */
/* ------------------------------------------------------------------ */

#[derive(Clone)]
struct KdNode {
    co: [f32; 3],
    index: i32,
    /// Split axis. Owned by the array slot, not the point: balance swaps
    /// move `co`/`index` only (the C `SWAP(KDTreeNode_head, ...)`), and
    /// a slot's `d` is written only when the slot becomes a median.
    /// Fresh slots start at 0.
    d: u32,
    left: u32,
    right: u32,
}

fn head_swap(nodes: &mut [KdNode], a: usize, b: usize) {
    if a == b {
        return;
    }
    let (lo, hi) = if a < b { (a, b) } else { (b, a) };
    let (head, tail) = nodes.split_at_mut(hi);
    std::mem::swap(&mut head[lo].co, &mut tail[0].co);
    std::mem::swap(&mut head[lo].index, &mut tail[0].index);
}

/// Port of `kdtree_balance`: quicksort-style partition around the
/// median, pivot = last element's coordinate on `axis`.
fn kdtree_balance(nodes: &mut [KdNode], axis: u32, ofs: u32) -> u32 {
    let nodes_len = nodes.len();
    if nodes_len == 0 {
        return KD_NODE_UNSET;
    }
    if nodes_len == 1 {
        return ofs;
    }
    let mut left: i64 = 0;
    let mut right: i64 = nodes_len as i64 - 1;
    let median: i64 = nodes_len as i64 / 2;
    while right > left {
        let co = nodes[right as usize].co[axis as usize];
        let mut i: i64 = left - 1;
        let mut j: i64 = right;
        loop {
            loop {
                i += 1;
                if nodes[i as usize].co[axis as usize] >= co {
                    break;
                }
            }
            loop {
                j -= 1;
                if nodes[j as usize].co[axis as usize] <= co || j <= left {
                    break;
                }
            }
            if i >= j {
                break;
            }
            head_swap(nodes, i as usize, j as usize);
        }
        head_swap(nodes, i as usize, right as usize);
        if i >= median {
            right = i - 1;
        }
        if i <= median {
            left = i + 1;
        }
    }
    let median = median as usize;
    nodes[median].d = axis;
    let next_axis = (axis + 1) % 3;
    let left_child = kdtree_balance(&mut nodes[..median], next_axis, ofs);
    let right_child = kdtree_balance(&mut nodes[median + 1..], next_axis, median as u32 + 1 + ofs);
    nodes[median].left = left_child;
    nodes[median].right = right_child;
    median as u32 + ofs
}

struct Dedupe<'a> {
    nodes: &'a [KdNode],
    range: f32,
    range_sq: f32,
    duplicates: &'a mut [i32],
    found: i32,
    search_co: [f32; 3],
    search: i32,
}

impl Dedupe<'_> {
    fn recursive(&mut self, slot: u32) {
        let node = &self.nodes[slot as usize];
        let (co, d, index, left, right) = (
            node.co,
            node.d as usize,
            node.index,
            node.left,
            node.right,
        );
        if self.search_co[d] + self.range <= co[d] {
            if left != KD_NODE_UNSET {
                self.recursive(left);
            }
        } else if self.search_co[d] - self.range >= co[d] {
            if right != KD_NODE_UNSET {
                self.recursive(right);
            }
        } else {
            if self.search != index && self.duplicates[index as usize] == -1 {
                let dx = co[0] - self.search_co[0];
                let dy = co[1] - self.search_co[1];
                let dz = co[2] - self.search_co[2];
                if dx * dx + dy * dy + dz * dz <= self.range_sq {
                    self.duplicates[index as usize] = self.search;
                    self.found += 1;
                }
            }
            if left != KD_NODE_UNSET {
                self.recursive(left);
            }
            if right != KD_NODE_UNSET {
                self.recursive(right);
            }
        }
    }
}

/// Port of `BLI_kdtree_3d_calc_duplicates_fast` with
/// `use_index_order = true`. Fills `duplicates` (the vert dest map) and
/// returns the number of merged-away vertices.
fn calc_duplicates_fast(positions: &[[f32; 3]], range: f32, duplicates: &mut [i32]) -> i32 {
    let mut nodes: Vec<KdNode> = positions
        .iter()
        .enumerate()
        .map(|(i, co)| KdNode {
            co: *co,
            index: i as i32,
            d: 0,
            left: KD_NODE_UNSET,
            right: KD_NODE_UNSET,
        })
        .collect();
    let root = kdtree_balance(&mut nodes, 0, 0);
    if root == KD_NODE_UNSET {
        return 0;
    }
    // kdtree_order: slot per point index.
    let mut order = vec![-1i32; positions.len()];
    for (slot, node) in nodes.iter().enumerate() {
        order[node.index as usize] = slot as i32;
    }
    let mut dedupe = Dedupe {
        nodes: &nodes,
        range,
        range_sq: range * range,
        duplicates,
        found: 0,
        search_co: [0.0; 3],
        search: -1,
    };
    for i in 0..positions.len() as i32 {
        let node_index = order[i as usize];
        if node_index == -1 {
            continue;
        }
        if dedupe.duplicates[i as usize] == -1 || dedupe.duplicates[i as usize] == i {
            dedupe.search = i;
            dedupe.search_co = nodes[node_index as usize].co;
            let found_prev = dedupe.found;
            dedupe.recursive(root);
            if dedupe.found != found_prev {
                dedupe.duplicates[i as usize] = i;
            }
        }
    }
    dedupe.found
}

/* ------------------------------------------------------------------ */
/* Weld mesh machinery (mesh_merge_by_distance.cc).                    */
/* ------------------------------------------------------------------ */

#[derive(Clone, Copy, Default)]
struct WeldEdge {
    edge_orig: i32,
    vert_a: i32,
    vert_b: i32,
}

#[derive(Clone, Copy, Default)]
struct WeldLoop {
    /// Aliases `flag` in C (union): ELEM_COLLAPSED lives here.
    edge: i32,
    vert: i32,
    loop_orig: i32,
    loop_next: i32,
}

#[derive(Clone, Copy, Default)]
struct WeldPoly {
    /// Aliases `flag` in C (union): ELEM_COLLAPSED lives here.
    poly_dst: i32,
    poly_orig: i32,
    loop_start: i32,
    loop_end: i32,
    loop_ctx_start: i32,
    loop_ctx_len: i32,
}

#[derive(Default)]
struct WeldMesh {
    vert_dest_map: Vec<i32>,
    edge_dest_map: Vec<i32>,
    wloop: Vec<WeldLoop>,
    wpoly: Vec<WeldPoly>,
    wpoly_new_len: usize,
    loop_map: Vec<i32>,
    face_map: Vec<i32>,
    loop_kill_len: usize,
    face_kill_len: usize,
}

fn weld_vert_ctx_alloc_and_setup(vert_dest_map: &mut [i32], vert_kill_len: i32) -> Vec<i32> {
    let mut wvert =
        Vec::with_capacity((2 * vert_kill_len).min(vert_dest_map.len() as i32).max(0) as usize);
    for i in 0..vert_dest_map.len() as i32 {
        if vert_dest_map[i as usize] != OUT_OF_CONTEXT {
            let vert_dest = vert_dest_map[i as usize];
            wvert.push(i);
            if vert_dest_map[vert_dest as usize] != vert_dest {
                vert_dest_map[vert_dest as usize] = vert_dest;
                wvert.push(vert_dest);
            }
        }
    }
    wvert
}

fn weld_edge_ctx_alloc_and_find_collapsed(
    edges: &[(i32, i32)],
    vert_dest_map: &[i32],
    r_edge_dest_map: &mut [i32],
) -> (Vec<WeldEdge>, i32) {
    let mut edge_collapsed_len = 0;
    let mut wedge = Vec::with_capacity(edges.len());
    for (i, &(v1, v2)) in edges.iter().enumerate() {
        let i = i as i32;
        let v_dest_1 = vert_dest_map[v1 as usize];
        let v_dest_2 = vert_dest_map[v2 as usize];
        if v_dest_1 == OUT_OF_CONTEXT && v_dest_2 == OUT_OF_CONTEXT {
            r_edge_dest_map[i as usize] = OUT_OF_CONTEXT;
            continue;
        }
        let vert_a = if v_dest_1 == OUT_OF_CONTEXT { v1 } else { v_dest_1 };
        let vert_b = if v_dest_2 == OUT_OF_CONTEXT { v2 } else { v_dest_2 };
        if vert_a == vert_b {
            r_edge_dest_map[i as usize] = ELEM_COLLAPSED;
            edge_collapsed_len += 1;
        } else {
            wedge.push(WeldEdge {
                edge_orig: i,
                vert_a,
                vert_b,
            });
            r_edge_dest_map[i as usize] = i;
        }
    }
    (wedge, edge_collapsed_len)
}

fn weld_edge_find_doubles(
    weld_edges: &[WeldEdge],
    mvert_num: usize,
    r_edge_dest_map: &mut [i32],
) -> i32 {
    let mut edge_double_kill_len = 0;
    if weld_edges.is_empty() {
        return 0;
    }
    let mut v_links = vec![0i32; mvert_num + 1];
    for we in weld_edges {
        v_links[we.vert_a as usize] += 1;
        v_links[we.vert_b as usize] += 1;
    }
    let mut link_len = 0;
    for v in v_links.iter_mut().take(mvert_num) {
        link_len += *v;
        *v = link_len;
    }
    v_links[mvert_num] = link_len;
    let mut link_edge_buffer = vec![0i32; link_len as usize];
    for i in (0..weld_edges.len()).rev() {
        let we = &weld_edges[i];
        v_links[we.vert_a as usize] -= 1;
        link_edge_buffer[v_links[we.vert_a as usize] as usize] = i as i32;
        v_links[we.vert_b as usize] -= 1;
        link_edge_buffer[v_links[we.vert_b as usize] as usize] = i as i32;
    }
    for i in 0..weld_edges.len() {
        let we = weld_edges[i];
        if r_edge_dest_map[we.edge_orig as usize] != we.edge_orig {
            continue; // Already a duplicate.
        }
        let dst_vert_a = we.vert_a;
        let dst_vert_b = we.vert_b;
        let link_a = v_links[dst_vert_a as usize];
        let link_b = v_links[dst_vert_b as usize];
        let mut edges_len_a = v_links[dst_vert_a as usize + 1] - link_a;
        let mut edges_len_b = v_links[dst_vert_b as usize + 1] - link_b;
        let edge_orig = we.edge_orig;
        if edges_len_a <= 1 || edges_len_b <= 1 {
            r_edge_dest_map[edge_orig as usize] = OUT_OF_CONTEXT;
            continue;
        }
        let mut edges_ctx_a = link_a as usize;
        let mut edges_ctx_b = link_b as usize;
        let edge_double_len_prev = edge_double_kill_len;
        while edges_len_a > 0 {
            let e_ctx_a = link_edge_buffer[edges_ctx_a];
            edges_ctx_a += 1;
            edges_len_a -= 1;
            if e_ctx_a == i as i32 {
                continue;
            }
            while edges_len_b > 0 && link_edge_buffer[edges_ctx_b] < e_ctx_a {
                edges_ctx_b += 1;
                edges_len_b -= 1;
            }
            if edges_len_b == 0 {
                break;
            }
            let e_ctx_b = link_edge_buffer[edges_ctx_b];
            if e_ctx_a == e_ctx_b {
                let we_b = &weld_edges[e_ctx_b as usize];
                r_edge_dest_map[we_b.edge_orig as usize] = edge_orig;
                edge_double_kill_len += 1;
            }
        }
        if edge_double_len_prev == edge_double_kill_len {
            r_edge_dest_map[edge_orig as usize] = OUT_OF_CONTEXT;
        }
    }
    edge_double_kill_len
}

fn weld_poly_loop_ctx_alloc(
    faces: &[(u32, u32)],
    corner_verts: &[u32],
    corner_edges: &[i32],
    wm: &mut WeldMesh,
) {
    let mut loop_map = vec![0i32; corner_verts.len()];
    let mut face_map = vec![0i32; faces.len()];
    let mut wloop: Vec<WeldLoop> = Vec::with_capacity(corner_verts.len());
    let mut wpoly: Vec<WeldPoly> = Vec::with_capacity(faces.len());
    let mut maybe_new_poly = 0i32;
    for (i, &(start, total)) in faces.iter().enumerate() {
        let loopstart = start as i32;
        let totloop = total as i32;
        let loop_end = loopstart + totloop - 1;
        let v_first = corner_verts[loopstart as usize] as i32;
        let v_dest_first = wm.vert_dest_map[v_first as usize];
        let is_vert_first_ctx = v_dest_first != OUT_OF_CONTEXT;
        let mut v_next = v_first;
        let mut v_dest_next = v_dest_first;
        let mut is_vert_next_ctx = is_vert_first_ctx;
        let prev_wloop_len = wloop.len() as i32;
        for loop_orig in loopstart..=loop_end {
            let v = v_next;
            let v_dest = v_dest_next;
            let is_vert_ctx = is_vert_next_ctx;
            let loop_next;
            if loop_orig != loop_end {
                loop_next = loop_orig + 1;
                v_next = corner_verts[loop_next as usize] as i32;
                v_dest_next = wm.vert_dest_map[v_next as usize];
                is_vert_next_ctx = v_dest_next != OUT_OF_CONTEXT;
            } else {
                loop_next = loopstart;
                v_next = v_first;
                v_dest_next = v_dest_first;
                is_vert_next_ctx = is_vert_first_ctx;
            }
            if is_vert_ctx || is_vert_next_ctx {
                let e = corner_edges[loop_orig as usize];
                let e_dest = wm.edge_dest_map[e as usize];
                let is_edge_ctx = e_dest != OUT_OF_CONTEXT;
                wloop.push(WeldLoop {
                    edge: if is_edge_ctx { e_dest } else { e },
                    vert: if is_vert_ctx { v_dest } else { v },
                    loop_orig,
                    loop_next,
                });
                loop_map[loop_orig as usize] = wloop.len() as i32 - 1;
            } else {
                loop_map[loop_orig as usize] = OUT_OF_CONTEXT;
            }
        }
        if wloop.len() as i32 != prev_wloop_len {
            let loop_ctx_len = wloop.len() as i32 - prev_wloop_len;
            wpoly.push(WeldPoly {
                poly_dst: OUT_OF_CONTEXT,
                poly_orig: i as i32,
                loop_start: loopstart,
                loop_end,
                loop_ctx_start: prev_wloop_len,
                loop_ctx_len,
            });
            face_map[i] = wpoly.len() as i32 - 1;
            if totloop > 5 && loop_ctx_len > 1 {
                maybe_new_poly += (totloop / 3).min(loop_ctx_len) - 1;
            }
        } else {
            face_map[i] = OUT_OF_CONTEXT;
        }
    }
    if maybe_new_poly > 0 {
        wpoly.reserve(maybe_new_poly as usize);
    }
    wm.wloop = wloop;
    wm.wpoly = wpoly;
    wm.wpoly_new_len = 0;
    wm.loop_map = loop_map;
    wm.face_map = face_map;
}

fn weld_poly_split_recursive(
    poly_loop_len_in: i32,
    wm: &mut WeldMesh,
    wp_idx: usize,
    r_poly_kill: &mut i32,
    r_loop_kill: &mut i32,
) {
    let mut poly_loop_len = poly_loop_len_in;
    if poly_loop_len < 3 {
        return;
    }
    let mut loop_kill = 0i32;
    let mut loop_end = wm.wpoly[wp_idx].loop_end;
    let ctx_end = wm.loop_map[loop_end as usize];
    let mut wla_prev: Option<usize> = if ctx_end == OUT_OF_CONTEXT {
        None
    } else {
        Some(ctx_end as usize)
    };
    let mut la = wm.wpoly[wp_idx].loop_start;
    let mut wla_idx: usize;
    'outer: loop {
        // do { ... } while (la != loop_end); `continue` lands here.
        let loop_ctx_a = wm.loop_map[la as usize];
        if loop_ctx_a == OUT_OF_CONTEXT {
            la += 1;
            wla_prev = None;
            if la == loop_end {
                break 'outer;
            }
            continue 'outer;
        }
        wla_idx = loop_ctx_a as usize;
        let vert_a = wm.wloop[wla_idx].vert;
        if wm.vert_dest_map[vert_a as usize] == OUT_OF_CONTEXT {
            // Only test vertices that will be merged.
            la = wm.wloop[wla_idx].loop_next;
            wla_prev = Some(wla_idx);
            if la == loop_end {
                break 'outer;
            }
            continue 'outer;
        }
        let mut dist_a = 1i32;
        let mut lb_prev = la;
        let mut wlb_prev: Option<usize> = Some(wla_idx);
        let mut lb = wm.wloop[wla_idx].loop_next;
        let mut wlb_idx: usize;
        'inner: loop {
            // do { ... } while (lb_prev != loop_end);
            let loop_ctx_b = wm.loop_map[lb as usize];
            if loop_ctx_b == OUT_OF_CONTEXT {
                dist_a += 1;
                lb_prev = lb;
                wlb_prev = None;
                lb += 1;
                if lb_prev == loop_end {
                    break 'inner;
                }
                continue 'inner;
            }
            wlb_idx = loop_ctx_b as usize;
            let vert_b = wm.wloop[wlb_idx].vert;
            if vert_a != vert_b {
                dist_a += 1;
                lb_prev = lb;
                wlb_prev = Some(wlb_idx);
                lb = wm.wloop[wlb_idx].loop_next;
                if lb_prev == loop_end {
                    break 'inner;
                }
                continue 'inner;
            }
            // Found a repeated vertex: the face splits at (la, lb).
            let dist_b = poly_loop_len - dist_a;
            if dist_a == 1 || dist_b == 1 {
                // Release-build no-op in C (asserts only).
            } else if dist_a == 2 && dist_b == 2 {
                // All loops collapsed; killing the face is enough.
                loop_kill += 4;
                wm.wpoly[wp_idx].poly_dst = ELEM_COLLAPSED;
                *r_poly_kill += 1;
                *r_loop_kill += loop_kill;
                return;
            } else {
                let wla_prev_i = wla_prev.expect("weld split: wla_prev set");
                let wlb_prev_i = wlb_prev.expect("weld split: wlb_prev set");
                wm.wloop[wla_prev_i].loop_next = lb;
                wm.wloop[wlb_prev_i].loop_next = la;
                if wm.wpoly[wp_idx].loop_start == la {
                    wm.wpoly[wp_idx].loop_start = lb;
                }
                if dist_a == 2 {
                    wm.wloop[wla_idx].edge = ELEM_COLLAPSED;
                    wm.wloop[wlb_prev_i].edge = ELEM_COLLAPSED;
                    loop_kill += 2;
                } else if dist_b == 2 {
                    wm.wloop[wlb_idx].edge = ELEM_COLLAPSED;
                    wm.wloop[wla_prev_i].edge = ELEM_COLLAPSED;
                    loop_kill += 2;
                    wm.wpoly[wp_idx].loop_start = la;
                    wm.wpoly[wp_idx].loop_end = lb_prev;
                    loop_end = lb_prev;
                    poly_loop_len = dist_a;
                    break 'inner;
                } else {
                    let src = wm.wpoly[wp_idx];
                    wm.wpoly.push(WeldPoly {
                        poly_dst: OUT_OF_CONTEXT,
                        poly_orig: src.poly_orig,
                        loop_start: la,
                        loop_end: lb_prev,
                        loop_ctx_start: src.loop_ctx_start,
                        loop_ctx_len: src.loop_ctx_len,
                    });
                    wm.wpoly_new_len += 1;
                    let new_idx = wm.wpoly.len() - 1;
                    weld_poly_split_recursive(dist_a, wm, new_idx, r_poly_kill, r_loop_kill);
                }
                la = lb;
                wla_idx = wlb_idx;
                poly_loop_len = dist_b;
                dist_a = 1;
            }
            wlb_prev = Some(wlb_idx);
            lb_prev = lb;
            lb = wm.wloop[wlb_idx].loop_next;
            if lb_prev == loop_end {
                break 'inner;
            }
        }
        wla_prev = Some(wla_idx);
        if la == loop_end {
            break 'outer;
        }
        la = wm.wloop[wla_idx].loop_next;
        if la == loop_end {
            break 'outer;
        }
    }
    *r_loop_kill += loop_kill;
}

fn weld_poly_loop_ctx_setup_collapsed_and_split(remain_edge_ctx_len: usize, wm: &mut WeldMesh) {
    if remain_edge_ctx_len == 0 {
        wm.face_kill_len = wm.wpoly.len();
        wm.loop_kill_len = wm.wloop.len();
        for wp in wm.wpoly.iter_mut() {
            wp.poly_dst = ELEM_COLLAPSED;
        }
        return;
    }
    let mut face_kill_len = 0i32;
    let mut loop_kill_len = 0i32;
    let wpoly_original_len = wm.wpoly.len();
    for i in 0..wpoly_original_len {
        let mut poly_loop_len = (wm.wpoly[i].loop_end - wm.wpoly[i].loop_start) + 1;
        let mut wl_prev: Option<usize> = None;
        let mut chang_loop_start = false;
        let mut l = wm.wpoly[i].loop_start;
        loop {
            // do { ... } while (l++ != wp.loop_end);
            let loop_end_i = wm.wpoly[i].loop_end;
            let loop_ctx = wm.loop_map[l as usize];
            if loop_ctx != OUT_OF_CONTEXT {
                let wl_idx = loop_ctx as usize;
                if wm.wloop[wl_idx].edge == ELEM_COLLAPSED {
                    if poly_loop_len == 3 {
                        wm.wpoly[i].poly_dst = ELEM_COLLAPSED;
                        face_kill_len += 1;
                        loop_kill_len += 3;
                        poly_loop_len = 0;
                        break;
                    }
                    if l == wm.wpoly[i].loop_start {
                        chang_loop_start = true;
                    }
                    loop_kill_len += 1;
                    poly_loop_len -= 1;
                } else {
                    if chang_loop_start {
                        wm.wpoly[i].loop_start = l;
                        chang_loop_start = false;
                    }
                    if let Some(p) = wl_prev {
                        wm.wloop[p].loop_next = l;
                    }
                    wl_prev = Some(wl_idx);
                }
            } else {
                wl_prev = None;
            }
            if l == loop_end_i {
                break;
            }
            l += 1;
        }
        if poly_loop_len != 0 {
            if let Some(p) = wl_prev {
                let ls = wm.wpoly[i].loop_start;
                wm.wloop[p].loop_next = ls;
                wm.wpoly[i].loop_end = wm.wloop[p].loop_orig;
            }
            weld_poly_split_recursive(poly_loop_len, wm, i, &mut face_kill_len, &mut loop_kill_len);
        }
    }
    wm.face_kill_len = face_kill_len as usize;
    wm.loop_kill_len = loop_kill_len as usize;
}

/// Intersection of two sorted, non-repeating face-index lists,
/// skipping faces already marked double (the C `intersect` lambda).
fn poly_intersect(
    buffer_a: &[i32],
    buffer_b: &[i32],
    is_double: &[bool],
    r_buffer: &mut [i32],
) -> usize {
    let mut result_num = 0;
    let mut index_a = 0;
    let mut index_b = 0;
    while index_a < buffer_a.len() && index_b < buffer_b.len() {
        let value_a = buffer_a[index_a];
        let value_b = buffer_b[index_b];
        if value_a < value_b {
            index_a += 1;
        } else if value_b < value_a {
            index_b += 1;
        } else {
            if !is_double[value_a as usize] {
                r_buffer[result_num] = value_a;
                result_num += 1;
            }
            index_a += 1;
            index_b += 1;
        }
    }
    result_num
}

fn poly_find_doubles(
    poly_offs: &[i32],
    poly_num: usize,
    corners: &[i32],
    corner_index_max: usize,
) -> (Vec<i32>, Vec<i32>, i32) {
    let mut linked_faces_offset = vec![0i32; corner_index_max + 1];
    for &elem_index in corners {
        linked_faces_offset[elem_index as usize] += 1;
    }
    let mut link_faces_buffer_len = 0;
    for v in linked_faces_offset.iter_mut().take(corner_index_max) {
        link_faces_buffer_len += *v;
        *v = link_faces_buffer_len;
    }
    linked_faces_offset[corner_index_max] = link_faces_buffer_len;
    if link_faces_buffer_len == 0 {
        return (vec![0], Vec::new(), 0);
    }
    let mut linked_faces_buffer = vec![0i32; link_faces_buffer_len as usize];
    for face_index in (0..poly_num).rev() {
        let first = poly_offs[face_index];
        let last = poly_offs[face_index + 1] - 1;
        if last < first {
            continue;
        }
        for corner_index in (first..=last).rev() {
            let elem_index = corners[corner_index as usize];
            linked_faces_offset[elem_index as usize] -= 1;
            linked_faces_buffer[linked_faces_offset[elem_index as usize] as usize] =
                face_index as i32;
        }
    }
    let mut doubles_buffer = vec![0i32; poly_num];
    let mut doubles_offsets: Vec<i32> = Vec::with_capacity(poly_num / 2 + 1);
    doubles_offsets.push(0);
    let mut is_double = vec![false; poly_num];
    let mut doubles_buffer_num = 0i32;
    let mut doubles_num = 0i32;
    // Scratch for intersection results (C writes into doubles_buffer at
    // doubles_buffer_num + 1; a separate scratch keeps borrows simple —
    // the values and their order are identical).
    let mut isect_scratch = vec![0i32; poly_num];
    for face_index in 0..poly_num as i32 {
        if is_double[face_index as usize] {
            continue;
        }
        let corner_first = poly_offs[face_index as usize];
        let corner_num = poly_offs[face_index as usize + 1] - corner_first;
        if corner_num == 0 {
            continue;
        }
        doubles_buffer[doubles_buffer_num as usize] = face_index;
        let mut elem_index = corners[corner_first as usize];
        let mut link_offs = linked_faces_offset[elem_index as usize];
        let mut faces_a_num = linked_faces_offset[elem_index as usize + 1] - link_offs;
        if faces_a_num == 1 {
            continue;
        }
        let mut faces_a_off = link_offs as usize;
        // Skip polygons with lower index (already checked).
        loop {
            let poly_to_test = linked_faces_buffer[faces_a_off];
            faces_a_off += 1;
            faces_a_num -= 1;
            if poly_to_test == face_index {
                break;
            }
        }
        let mut faces_a: Vec<i32> = linked_faces_buffer
            [faces_a_off..faces_a_off + faces_a_num as usize]
            .to_vec();
        for corner_index in (corner_first + 1)..(corner_first + corner_num) {
            elem_index = corners[corner_index as usize];
            link_offs = linked_faces_offset[elem_index as usize];
            let mut faces_b_num = linked_faces_offset[elem_index as usize + 1] - link_offs;
            let mut faces_b_off = link_offs as usize;
            loop {
                let poly_to_test = linked_faces_buffer[faces_b_off];
                faces_b_off += 1;
                faces_b_num -= 1;
                if poly_to_test == face_index {
                    break;
                }
            }
            let faces_b = &linked_faces_buffer[faces_b_off..faces_b_off + faces_b_num as usize];
            doubles_num = poly_intersect(&faces_a, faces_b, &is_double, &mut isect_scratch) as i32;
            if doubles_num == 0 {
                break;
            }
            faces_a = isect_scratch[..doubles_num as usize].to_vec();
        }
        if doubles_num != 0 {
            for k in 0..doubles_num as usize {
                let poly_double = faces_a[k];
                is_double[poly_double as usize] = true;
                doubles_buffer[doubles_buffer_num as usize + 1 + k] = poly_double;
            }
            doubles_buffer_num += doubles_num;
            doubles_buffer_num += 1;
            doubles_offsets.push(doubles_buffer_num);
            if doubles_buffer_num + 1 == poly_num as i32 {
                break;
            }
        }
    }
    let total = doubles_buffer_num - (doubles_offsets.len() as i32 - 1);
    (doubles_offsets, doubles_buffer, total)
}

/// Port of `WeldLoopOfPolyIter` (without the corner-data group, which
/// only feeds attribute mixing in C).
struct LoopIter<'a> {
    loop_iter: i32,
    loop_end: i32,
    v: i32,
    e: i32,
    wm: &'a WeldMesh,
    corner_verts: &'a [u32],
    corner_edges: &'a [i32],
}

impl<'a> LoopIter<'a> {
    fn begin(
        wp: &WeldPoly,
        wm: &'a WeldMesh,
        corner_verts: &'a [u32],
        corner_edges: &'a [i32],
    ) -> Option<Self> {
        if wp.poly_dst == ELEM_COLLAPSED {
            return None;
        }
        let mut iter = LoopIter {
            loop_iter: wp.loop_start,
            loop_end: wp.loop_end,
            v: 0,
            e: 0,
            wm,
            corner_verts,
            corner_edges,
        };
        if iter.next() {
            Some(iter)
        } else {
            None
        }
    }

    fn next(&mut self) -> bool {
        if self.loop_iter > self.loop_end {
            return false;
        }
        let l = self.loop_iter;
        let mut l_next = l + 1;
        let loop_ctx = self.wm.loop_map[l as usize];
        if loop_ctx != OUT_OF_CONTEXT {
            let wl = &self.wm.wloop[loop_ctx as usize];
            self.v = wl.vert;
            self.e = wl.edge;
            if wl.loop_next > l {
                l_next = wl.loop_next;
            }
        } else {
            self.v = self.corner_verts[l as usize] as i32;
            self.e = self.corner_edges[l as usize];
        }
        self.loop_iter = l_next;
        true
    }
}

fn weld_poly_find_doubles(
    corner_verts: &[u32],
    corner_edges: &[i32],
    medge_len: usize,
    wm: &mut WeldMesh,
) {
    if wm.face_kill_len == wm.wpoly.len() {
        return;
    }
    let face_len = wm.wpoly.len();
    let mut poly_offs = vec![0i32; face_len + 1];
    let mut new_corner_edges: Vec<i32> = Vec::new();
    for (face_index, wp) in wm.wpoly.iter().enumerate() {
        poly_offs[face_index] = new_corner_edges.len() as i32;
        let Some(mut iter) = LoopIter::begin(wp, wm, corner_verts, corner_edges) else {
            continue;
        };
        if wp.poly_dst != OUT_OF_CONTEXT {
            continue;
        }
        loop {
            new_corner_edges.push(iter.e);
            if !iter.next() {
                break;
            }
        }
    }
    poly_offs[face_len] = new_corner_edges.len() as i32;
    let (doubles_offsets, doubles_buffer, doubles_num) =
        poly_find_doubles(&poly_offs, face_len, &new_corner_edges, medge_len);
    if doubles_num != 0 {
        let mut loop_kill_num = 0usize;
        for g in 0..doubles_offsets.len() - 1 {
            let group_start = doubles_offsets[g] as usize;
            let group_end = doubles_offsets[g + 1] as usize;
            let poly_dst = wm.wpoly[doubles_buffer[group_start] as usize].poly_orig;
            for &db in &doubles_buffer[group_start + 1..group_end] {
                let wpoly_index = db as usize;
                wm.wpoly[wpoly_index].poly_dst = poly_dst;
                loop_kill_num +=
                    (poly_offs[wpoly_index + 1] - poly_offs[wpoly_index]) as usize;
            }
        }
        wm.face_kill_len += doubles_num as usize;
        wm.loop_kill_len += loop_kill_num;
    }
}

/// Mesh edges as Blender derives them for a face-only mesh
/// (`BKE_mesh_calc_edges`): first-encounter order over loops in face
/// order, each loop's edge being `(vert, next_vert)`.
fn calc_edges(faces: &[(u32, u32)], corner_verts: &[u32]) -> (Vec<(i32, i32)>, Vec<i32>) {
    use std::collections::HashMap;
    let mut map: HashMap<(u32, u32), i32> = HashMap::new();
    let mut edges: Vec<(i32, i32)> = Vec::new();
    let mut corner_edges = vec![0i32; corner_verts.len()];
    for &(start, total) in faces {
        for k in 0..total {
            let l = start + k;
            let v = corner_verts[l as usize];
            let nv = corner_verts[(start + (k + 1) % total) as usize];
            let key = if v < nv { (v, nv) } else { (nv, v) };
            let id = *map.entry(key).or_insert_with(|| {
                edges.push((key.0 as i32, key.1 as i32));
                edges.len() as i32 - 1
            });
            corner_edges[l as usize] = id;
        }
    }
    (edges, corner_edges)
}

fn create_merged_mesh(
    verts: &[[f32; 3]],
    polys: &[(u32, u32)],
    loops: &[u32],
    mut dest_map: Vec<i32>,
    vert_kill_len: i32,
) -> MergedMesh {
    let (edges, corner_edges) = calc_edges(polys, loops);
    let double_verts = weld_vert_ctx_alloc_and_setup(&mut dest_map, vert_kill_len);
    let mut edge_dest_map = vec![0i32; edges.len()];
    let (wedge, _edge_collapsed_len) =
        weld_edge_ctx_alloc_and_find_collapsed(&edges, &dest_map, &mut edge_dest_map);
    let edge_double_kill_len = weld_edge_find_doubles(&wedge, verts.len(), &mut edge_dest_map);

    let mut wm = WeldMesh {
        vert_dest_map: dest_map,
        edge_dest_map,
        ..Default::default()
    };
    weld_poly_loop_ctx_alloc(polys, loops, &corner_edges, &mut wm);
    let remain = wedge.len() - edge_double_kill_len as usize;
    weld_poly_loop_ctx_setup_collapsed_and_split(remain, &mut wm);
    weld_poly_find_doubles(loops, &corner_edges, edges.len(), &mut wm);

    // Vertex groups (merge_groups_create): members per root, ascending.
    let n = verts.len();
    let mut groups_offs = vec![0i32; n + 1];
    for &elem_orig in &double_verts {
        let elem_dest = wm.vert_dest_map[elem_orig as usize];
        groups_offs[elem_dest as usize] += 1;
    }
    let mut offs = 0;
    for v in groups_offs.iter_mut().take(n) {
        offs += *v;
        *v = offs;
    }
    groups_offs[n] = offs;
    let mut groups_buffer = vec![0i32; offs as usize];
    for i in (0..double_verts.len()).rev() {
        let elem_orig = double_verts[i];
        let elem_dest = wm.vert_dest_map[elem_orig as usize];
        groups_offs[elem_dest as usize] -= 1;
        groups_buffer[groups_offs[elem_dest as usize] as usize] = elem_orig;
    }

    // Final vertex map + mixed positions, kept verts in ascending order.
    let mut final_map = vec![0i32; n];
    let mut out_verts: Vec<[f32; 3]> = Vec::with_capacity(n - vert_kill_len as usize);
    for i in 0..n {
        let d = wm.vert_dest_map[i];
        if d == OUT_OF_CONTEXT || d == i as i32 {
            final_map[i] = out_verts.len() as i32;
            if d == OUT_OF_CONTEXT {
                out_verts.push(verts[i]);
            } else {
                let g_start = groups_offs[i] as usize;
                let g_end = groups_offs[i + 1] as usize;
                let members = &groups_buffer[g_start..g_end];
                if members.len() == 1 {
                    out_verts.push(verts[i]);
                } else {
                    let w = 1.0f32 / members.len() as f32;
                    let mut acc = [0.0f32; 3];
                    for &m in members {
                        for c in 0..3 {
                            acc[c] += verts[m as usize][c] * w;
                        }
                    }
                    out_verts.push(acc);
                }
            }
        }
    }
    for i in 0..n {
        let d = wm.vert_dest_map[i];
        if d != OUT_OF_CONTEXT && d != i as i32 {
            final_map[i] = final_map[d as usize];
        }
    }

    // Faces: originals in order, then split-created polys.
    let mut out_polys: Vec<(u32, u32)> = Vec::new();
    let mut out_loops: Vec<u32> = Vec::new();
    let emit = |wp: &WeldPoly, wm: &WeldMesh, out_polys: &mut Vec<(u32, u32)>, out_loops: &mut Vec<u32>| {
        if wp.poly_dst != OUT_OF_CONTEXT {
            return;
        }
        let Some(mut iter) = LoopIter::begin(wp, wm, loops, &corner_edges) else {
            return;
        };
        let start = out_loops.len() as u32;
        let mut count = 0u32;
        loop {
            out_loops.push(final_map[iter.v as usize] as u32);
            count += 1;
            if !iter.next() {
                break;
            }
        }
        out_polys.push((start, count));
    };
    for (i, &(start, total)) in polys.iter().enumerate() {
        let poly_ctx = wm.face_map[i];
        if poly_ctx == OUT_OF_CONTEXT {
            let s = out_loops.len() as u32;
            for l in start..start + total {
                out_loops.push(final_map[loops[l as usize] as usize] as u32);
            }
            out_polys.push((s, total));
        } else {
            let wp = wm.wpoly[poly_ctx as usize];
            emit(&wp, &wm, &mut out_polys, &mut out_loops);
        }
    }
    let new_start = wm.wpoly.len() - wm.wpoly_new_len;
    for idx in new_start..wm.wpoly.len() {
        let wp = wm.wpoly[idx];
        emit(&wp, &wm, &mut out_polys, &mut out_loops);
    }

    MergedMesh {
        verts: out_verts,
        polys: out_polys,
        loops: out_loops,
    }
}
