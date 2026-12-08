//! UV unwrap stage — the vendored OptCuts binary, wrapped.
//!
//! The binary is upstream OptCuts (MIT) vendored under
//! `tools/optcuts` at the pinned commit, with Triangle excised and
//! replaced by the estate `meshfit-triangulate` crate (see
//! `tools/optcuts/PATCHES.md`, patch 3 — the runtime-need census
//! proved `igl::triangle::triangulate` is on the executed path, so
//! the replacement reproduces its `"qYQ"` semantics behind the
//! stage boundary).
//!
//! This module is the Rust port of the Study 1 prototype stage
//! (`optcuts_stage.py`, blender-plugins studies, 2026-12-05), and
//! keeps its observable contract exactly:
//!
//! - the input is validated before any work: degenerate
//!   (zero-area) faces refuse ([`MeshfitError::UnwrapDegenerate`],
//!   CLI exit 2) and non-manifold input — any edge with more than
//!   two incident faces — refuses
//!   ([`MeshfitError::UnwrapNonManifold`], CLI exit 3);
//! - the mesh is split into connected components and the binary
//!   runs per component (upstream OptCuts accepts a single
//!   component), with the study invocation
//!   `OptCuts_bin 100 <in.obj> 0.999 1 0 5.0 1 1 s1` (headless,
//!   λ=0.999, method MT_OPTCUTS, distortion bound 5.0,
//!   bijectivity on, farthest-point initial cut);
//! - per-component `*_mesh_normalizedUV.obj` outputs are merged
//!   into one OBJ. Packing across components is out of scope (each
//!   component's UVs occupy [0,1]²), as in the study. Components
//!   with fewer than 3 faces are skipped; if any face is left
//!   uncovered the run reports partial coverage (CLI exit 4).
//!
//! Numbers are written with C `%.9g` formatting ([`fmt_g9`]), the
//! study stage's formatting, so the stage's byte output is stable
//! and comparable across implementations.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::error::{MeshfitError, Result};
use crate::proc::run_bounded_in;

/// Environment override for the stage binary's location.
pub const OPTCUTS_BIN_ENV: &str = "TOROGAO_MESHFIT_OPTCUTS";

/// Per-component deadline, matching the study stage's 1200 s.
pub const COMPONENT_DEADLINE_MS: u64 = 20 * 60 * 1000;

/// A triangle mesh loaded from OBJ (positions + triangle faces).
#[derive(Debug, Clone, PartialEq)]
pub struct ObjMesh {
    /// Vertex positions.
    pub positions: Vec<[f64; 3]>,
    /// Triangle faces as 0-based position indices.
    pub faces: Vec<[usize; 3]>,
}

/// The outcome of an unwrap run.
#[derive(Debug)]
pub struct UnwrapReport {
    /// Connected components found in the input.
    pub components: usize,
    /// Faces per component, largest first (skipped components —
    /// fewer than 3 faces, or a failed binary run — included).
    pub component_faces: Vec<usize>,
    /// Faces covered by the merged output.
    pub covered_faces: usize,
    /// Faces in the input.
    pub total_faces: usize,
    /// The merged OBJ path.
    pub output: PathBuf,
}

impl UnwrapReport {
    /// True when every input face is covered by the output.
    pub fn coverage_complete(&self) -> bool {
        self.covered_faces == self.total_faces
    }
}

/// Format a float as C `printf("%.9g")` does — the study stage's
/// OBJ number formatting.
pub fn fmt_g9(x: f64) -> String {
    if x == 0.0 {
        return "0".to_string();
    }
    if !x.is_finite() {
        return x.to_string();
    }
    let exp = x.abs().log10().floor() as i32;
    if (-4..9).contains(&exp) {
        let decimals = (8 - exp).max(0) as usize;
        let s = format!("{x:.decimals$}");
        let int_digits = s
            .trim_start_matches('-')
            .split('.')
            .next()
            .map_or(0, |head| head.len());
        if int_digits <= 9 {
            return if s.contains('.') {
                s.trim_end_matches('0').trim_end_matches('.').to_string()
            } else {
                s
            };
        }
        // Rounding carried the value to 10 integer digits; %.9g
        // switches to scientific at that point.
    }
    let raw = format!("{x:.8e}");
    let (mantissa, exponent) = raw.split_once('e').expect("scientific form has e");
    let mantissa = if mantissa.contains('.') {
        mantissa.trim_end_matches('0').trim_end_matches('.')
    } else {
        mantissa
    };
    let exponent: i32 = exponent.parse().expect("exponent parses");
    format!("{mantissa}e{exponent:+03}")
}

fn parse_index(token: &str) -> Option<usize> {
    token
        .split('/')
        .next()?
        .parse::<i64>()
        .ok()
        .filter(|&i| i >= 1)
        .map(|i| (i - 1) as usize)
}

/// Load the position/triangle subset of an OBJ file (the study
/// stage's reader: `v` lines and the first three corners of `f`
/// lines; faces must be triangles after that truncation).
pub fn load_obj(path: &Path) -> Result<ObjMesh> {
    let text = std::fs::read_to_string(path).map_err(|err| MeshfitError::Io {
        path: path.to_string_lossy().into_owned(),
        detail: err.to_string(),
    })?;
    let mut positions = Vec::new();
    let mut faces = Vec::new();
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("v ") {
            let mut parts = rest.split_whitespace();
            let mut next = || {
                parts
                    .next()
                    .and_then(|token| token.parse::<f64>().ok())
                    .ok_or_else(|| MeshfitError::Io {
                        path: path.to_string_lossy().into_owned(),
                        detail: format!("malformed vertex line: {line}"),
                    })
            };
            positions.push([next()?, next()?, next()?]);
        } else if let Some(rest) = line.strip_prefix("f ") {
            let tokens: Vec<&str> = rest.split_whitespace().take(3).collect();
            if tokens.len() < 3 {
                return Err(MeshfitError::Io {
                    path: path.to_string_lossy().into_owned(),
                    detail: format!("face with fewer than 3 corners: {line}"),
                });
            }
            let mut face = [0usize; 3];
            for (slot, token) in face.iter_mut().zip(&tokens) {
                *slot = parse_index(token).ok_or_else(|| MeshfitError::Io {
                    path: path.to_string_lossy().into_owned(),
                    detail: format!("malformed face index: {token}"),
                })?;
            }
            faces.push(face);
        }
    }
    if let Some(face) = faces
        .iter()
        .find(|face| face.iter().any(|&i| i >= positions.len()))
    {
        return Err(MeshfitError::Io {
            path: path.to_string_lossy().into_owned(),
            detail: format!("face index out of range: {face:?}"),
        });
    }
    Ok(ObjMesh { positions, faces })
}

fn write_obj(path: &Path, text: &str) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|err| MeshfitError::Io {
            path: path.to_string_lossy().into_owned(),
            detail: err.to_string(),
        })?;
    }
    std::fs::write(path, text).map_err(|err| MeshfitError::Io {
        path: path.to_string_lossy().into_owned(),
        detail: err.to_string(),
    })
}

/// Locate the stage binary: an explicit path first, then
/// `$TOROGAO_MESHFIT_OPTCUTS`, then the in-tree build output
/// (`tools/optcuts/build/OptCuts_bin`), then PATH.
pub fn resolve_binary(explicit: Option<&Path>) -> Option<PathBuf> {
    if let Some(path) = explicit {
        if path.exists() {
            return Some(path.to_path_buf());
        }
    }
    if let Ok(path) = std::env::var(OPTCUTS_BIN_ENV) {
        let path = PathBuf::from(path);
        if path.exists() {
            return Some(path);
        }
    }
    let in_tree = Path::new(env!("CARGO_MANIFEST_DIR")).join("tools/optcuts/build/OptCuts_bin");
    if in_tree.exists() {
        return Some(in_tree);
    }
    for directory in std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()) {
        let path = directory.join("OptCuts_bin");
        if path.exists() {
            return Some(path);
        }
    }
    None
}

fn find(parent: &mut [usize], mut x: usize) -> usize {
    while parent[x] != x {
        parent[x] = parent[parent[x]];
        x = parent[x];
    }
    x
}

fn find_normalized_uv(dir: &Path, found: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            find_normalized_uv(&path, found);
        } else if path
            .file_name()
            .is_some_and(|name| name.to_string_lossy().ends_with("_mesh_normalizedUV.obj"))
        {
            found.push(path);
        }
    }
}

struct ComponentUv {
    positions: Vec<[f64; 3]>,
    uvs: Vec<[f64; 2]>,
    faces: Vec<[(usize, usize); 3]>,
}

fn load_component_output(path: &Path) -> Result<ComponentUv> {
    let text = std::fs::read_to_string(path).map_err(|err| MeshfitError::Io {
        path: path.to_string_lossy().into_owned(),
        detail: err.to_string(),
    })?;
    let mut out = ComponentUv {
        positions: Vec::new(),
        uvs: Vec::new(),
        faces: Vec::new(),
    };
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("v ") {
            let mut parts = rest.split_whitespace();
            let mut coords = [0.0f64; 3];
            for slot in &mut coords {
                *slot = parts
                    .next()
                    .and_then(|token| token.parse().ok())
                    .ok_or_else(|| MeshfitError::Io {
                        path: path.to_string_lossy().into_owned(),
                        detail: format!("malformed vertex line: {line}"),
                    })?;
            }
            out.positions.push(coords);
        } else if let Some(rest) = line.strip_prefix("vt ") {
            let mut parts = rest.split_whitespace();
            let mut coords = [0.0f64; 2];
            for slot in &mut coords {
                *slot = parts
                    .next()
                    .and_then(|token| token.parse().ok())
                    .ok_or_else(|| MeshfitError::Io {
                        path: path.to_string_lossy().into_owned(),
                        detail: format!("malformed uv line: {line}"),
                    })?;
            }
            out.uvs.push(coords);
        } else if let Some(rest) = line.strip_prefix("f ") {
            let tokens: Vec<&str> = rest.split_whitespace().collect();
            if tokens.len() != 3 {
                return Err(MeshfitError::Io {
                    path: path.to_string_lossy().into_owned(),
                    detail: format!("component-output face is not a triangle: {line}"),
                });
            }
            let mut face = [(0usize, 0usize); 3];
            for (slot, token) in face.iter_mut().zip(&tokens) {
                let mut parts = token.split('/');
                let v =
                    parse_index(parts.next().unwrap_or("")).ok_or_else(|| MeshfitError::Io {
                        path: path.to_string_lossy().into_owned(),
                        detail: format!("malformed face token: {token}"),
                    })?;
                let vt = parts
                    .next()
                    .and_then(|t| t.parse::<i64>().ok())
                    .filter(|&i| i >= 1)
                    .map(|i| (i - 1) as usize)
                    .ok_or_else(|| MeshfitError::Io {
                        path: path.to_string_lossy().into_owned(),
                        detail: format!("face token without uv index: {token}"),
                    })?;
                *slot = (v, vt);
            }
            out.faces.push(face);
        }
    }
    Ok(out)
}

/// Run the unwrap stage: validate `input`, unwrap it per connected
/// component with the binary at `binary`, and write the merged OBJ
/// to `output`. `work_root`, when given, is created and kept (the
/// study's debugging shape); when absent, a scratch directory
/// under the system temp dir is used and removed afterwards.
pub fn unwrap(
    binary: &Path,
    input: &Path,
    output: &Path,
    work_root: Option<&Path>,
) -> Result<UnwrapReport> {
    let mesh = load_obj(input)?;
    let total_faces = mesh.faces.len();

    // --- validation gate (the study's order: degenerate, then
    // non-manifold) -----------------------------------------------
    let mut degenerate = 0usize;
    for face in &mesh.faces {
        let (a, b, c) = (
            mesh.positions[face[0]],
            mesh.positions[face[1]],
            mesh.positions[face[2]],
        );
        let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let w = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
        let cross = [
            u[1] * w[2] - u[2] * w[1],
            u[2] * w[0] - u[0] * w[2],
            u[0] * w[1] - u[1] * w[0],
        ];
        if cross == [0.0, 0.0, 0.0] {
            degenerate += 1;
        }
    }
    if degenerate > 0 {
        return Err(MeshfitError::UnwrapDegenerate { count: degenerate });
    }
    let mut edge_count: HashMap<(usize, usize), usize> = HashMap::new();
    for face in &mesh.faces {
        for (x, y) in [(face[0], face[1]), (face[1], face[2]), (face[2], face[0])] {
            let key = if x < y { (x, y) } else { (y, x) };
            *edge_count.entry(key).or_insert(0) += 1;
        }
    }
    let non_manifold = edge_count.values().filter(|&&n| n > 2).count();
    if non_manifold > 0 {
        return Err(MeshfitError::UnwrapNonManifold {
            edges: non_manifold,
        });
    }
    if !binary.exists() {
        return Err(MeshfitError::UnwrapUnavailable {
            detail: format!(
                "stage binary {} not found — build tools/optcuts (build.sh) \
                 or set {OPTCUTS_BIN_ENV}",
                binary.display()
            ),
        });
    }

    // --- components ------------------------------------------------
    let mut parent: Vec<usize> = (0..mesh.positions.len()).collect();
    for face in &mesh.faces {
        for (x, y) in [(face[0], face[1]), (face[1], face[2])] {
            let (ra, rb) = (find(&mut parent, x), find(&mut parent, y));
            if ra != rb {
                parent[ra] = rb;
            }
        }
    }
    let mut comp_faces: Vec<Vec<usize>> = Vec::new();
    let mut comp_of_root: HashMap<usize, usize> = HashMap::new();
    for (fi, face) in mesh.faces.iter().enumerate() {
        let root = find(&mut parent, face[0]);
        match comp_of_root.get(&root) {
            Some(&ci) => comp_faces[ci].push(fi),
            None => {
                comp_of_root.insert(root, comp_faces.len());
                comp_faces.push(vec![fi]);
            }
        }
    }
    // Largest first; stable, so ties keep first-encounter order
    // (the study stage's order).
    comp_faces.sort_by_key(|faces| std::cmp::Reverse(faces.len()));
    let component_sizes: Vec<usize> = comp_faces.iter().map(Vec::len).collect();

    // --- workdir ---------------------------------------------------
    let mut scratch: Option<PathBuf> = None;
    let work_dir: &Path = match work_root {
        Some(dir) => dir,
        None => {
            // Unique per call: concurrent unwraps in one process
            // (e.g. parallel tests) must never share a scratch dir.
            static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            scratch = Some(
                std::env::temp_dir().join(format!("meshfit-unwrap-{}-{n}", std::process::id())),
            );
            scratch.as_deref().expect("just set")
        }
    };
    std::fs::create_dir_all(work_dir).map_err(|err| MeshfitError::Io {
        path: work_dir.to_string_lossy().into_owned(),
        detail: err.to_string(),
    })?;

    let result = run_components(binary, &mesh, &comp_faces, work_dir, output);
    if let Some(dir) = &scratch {
        let _ = std::fs::remove_dir_all(dir);
    }
    let covered_faces = result?;
    Ok(UnwrapReport {
        components: comp_faces.len(),
        component_faces: component_sizes,
        covered_faces,
        total_faces,
        output: output.to_path_buf(),
    })
}

fn run_components(
    binary: &Path,
    mesh: &ObjMesh,
    comp_faces: &[Vec<usize>],
    work_root: &Path,
    output: &Path,
) -> Result<usize> {
    let binary_str = binary.to_string_lossy().into_owned();
    let mut out_positions: Vec<[f64; 3]> = Vec::new();
    let mut out_uvs: Vec<[f64; 2]> = Vec::new();
    let mut out_faces: Vec<[(usize, usize); 3]> = Vec::new();
    let mut covered = 0usize;

    for (ci, faces) in comp_faces.iter().enumerate() {
        if faces.len() < 3 {
            continue;
        }
        // Vertices used by this component, ascending (np.unique).
        let mut used: Vec<usize> = faces.iter().flat_map(|&fi| mesh.faces[fi]).collect();
        used.sort_unstable();
        used.dedup();
        let mut remap = vec![usize::MAX; mesh.positions.len()];
        for (new, &old) in used.iter().enumerate() {
            remap[old] = new;
        }
        let cdir = work_root.join(format!("comp{ci}"));
        std::fs::create_dir_all(&cdir).map_err(|err| MeshfitError::Io {
            path: cdir.to_string_lossy().into_owned(),
            detail: err.to_string(),
        })?;
        let cin = cdir.join("in.obj");
        let mut text = String::new();
        for &vi in &used {
            let p = mesh.positions[vi];
            text.push_str(&format!(
                "v {} {} {}\n",
                fmt_g9(p[0]),
                fmt_g9(p[1]),
                fmt_g9(p[2])
            ));
        }
        for &fi in faces {
            let f = mesh.faces[fi];
            text.push_str(&format!(
                "f {} {} {}\n",
                remap[f[0]] + 1,
                remap[f[1]] + 1,
                remap[f[2]] + 1
            ));
        }
        write_obj(&cin, &text)?;

        let argv: Vec<String> = vec![
            binary_str.clone(),
            "100".to_string(),
            cin.to_string_lossy().into_owned(),
            "0.999".to_string(),
            "1".to_string(),
            "0".to_string(),
            "5.0".to_string(),
            "1".to_string(),
            "1".to_string(),
            "s1".to_string(),
        ];
        let run = run_bounded_in("optcuts", &argv, COMPONENT_DEADLINE_MS, Some(&cdir))?;
        let mut found = Vec::new();
        find_normalized_uv(&cdir, &mut found);
        found.sort();
        let Some(cand) = found.into_iter().next() else {
            // The study stage records the failure and moves on;
            // the coverage count carries the loss.
            eprintln!(
                "meshfit unwrap: component {ci} ({} faces) failed: \
                 binary exit {:?}",
                faces.len(),
                run.exit_code
            );
            continue;
        };
        let comp = load_component_output(&cand)?;
        let base_v = out_positions.len();
        let base_t = out_uvs.len();
        out_positions.extend(comp.positions);
        out_uvs.extend(comp.uvs);
        for face in comp.faces {
            out_faces.push([
                (face[0].0 + base_v, face[0].1 + base_t),
                (face[1].0 + base_v, face[1].1 + base_t),
                (face[2].0 + base_v, face[2].1 + base_t),
            ]);
        }
        covered += faces.len();
    }

    let mut text = String::new();
    for p in &out_positions {
        text.push_str(&format!(
            "v {} {} {}\n",
            fmt_g9(p[0]),
            fmt_g9(p[1]),
            fmt_g9(p[2])
        ));
    }
    for t in &out_uvs {
        text.push_str(&format!("vt {} {}\n", fmt_g9(t[0]), fmt_g9(t[1])));
    }
    for face in &out_faces {
        text.push_str(&format!(
            "f {}/{} {}/{} {}/{}\n",
            face[0].0 + 1,
            face[0].1 + 1,
            face[1].0 + 1,
            face[1].1 + 1,
            face[2].0 + 1,
            face[2].1 + 1
        ));
    }
    write_obj(output, &text)?;
    Ok(covered)
}
