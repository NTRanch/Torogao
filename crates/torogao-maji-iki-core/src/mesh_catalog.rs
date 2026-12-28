//! Mesh catalog (parity row 9): consumption of the full held
//! mesh set — all 493 `fathom-unity-mesh/1` OBJ payloads — not
//! only the 55 pose-rig parts folded into the frozen pose
//! documents.
//!
//! Measurement (2026-12-27, Lane D, over Bank 1's
//! `meshes-0551/`): 493 OBJ payloads, 9,224 vertices / 9,290
//! faces in total; file names carry the source path id as a
//! `_<path_id>` suffix, which is the join key the scene's
//! MeshFilters use (see [`crate::scene_graph`]): level0's
//! 1,179 MeshFilters reference 389 distinct meshes, and the
//! prefab payloads' 576 MeshFilters reference 480 distinct
//! path ids — the scene-referenced union is what the player's
//! scene presentation consumes; the rest of the catalog is
//! loaded and reconciled by name in the gate, held with a
//! disposition (unreferenced by any surviving scene/prefab
//! filter), not silently dropped.

use std::collections::BTreeMap;
use std::path::Path;

/// One decoded OBJ mesh payload.
#[derive(Clone, Debug, PartialEq)]
pub struct MeshEntry {
    pub name: String,
    pub path_id: i64,
    pub vertex_count: usize,
    pub face_count: usize,
    /// Axis-aligned bounds over all vertices, [min, max].
    pub bounds: [[f64; 3]; 2],
}

/// The full mesh catalog, keyed by source path id.
#[derive(Clone, Debug, Default)]
pub struct MeshCatalog {
    pub entries: Vec<MeshEntry>,
    by_path_id: BTreeMap<i64, usize>,
}

impl MeshCatalog {
    /// Load every `.obj` under `root` (the holdings'
    /// `meshes-0551` directory, payloads grouped per source
    /// file). A payload whose name carries no `_<path_id>`
    /// suffix is an error — the join key is the contract.
    pub fn load(root: &Path) -> Result<MeshCatalog, String> {
        let mut files: Vec<std::path::PathBuf> = Vec::new();
        collect_obj(root, &mut files)?;
        files.sort();
        let mut catalog = MeshCatalog::default();
        for file in files {
            let text = std::fs::read_to_string(&file)
                .map_err(|e| format!("mesh {}: {e}", file.display()))?;
            let entry = parse_obj(&text, &file)?;
            if catalog.by_path_id.contains_key(&entry.path_id) {
                return Err(format!(
                    "mesh catalog: duplicate path_id {} ({})",
                    entry.path_id, entry.name
                ));
            }
            catalog
                .by_path_id
                .insert(entry.path_id, catalog.entries.len());
            catalog.entries.push(entry);
        }
        Ok(catalog)
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    #[must_use]
    pub fn get(&self, path_id: i64) -> Option<&MeshEntry> {
        self.by_path_id.get(&path_id).map(|&i| &self.entries[i])
    }

    /// The subset of the catalog a set of scene mesh
    /// references consumes, in reference order.
    #[must_use]
    pub fn referenced<'a>(&'a self, refs: &[i64]) -> Vec<&'a MeshEntry> {
        refs.iter().filter_map(|&id| self.get(id)).collect()
    }
}

fn collect_obj(dir: &Path, out: &mut Vec<std::path::PathBuf>) -> Result<(), String> {
    let entries = std::fs::read_dir(dir).map_err(|e| format!("mesh dir {}: {e}", dir.display()))?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_obj(&path, out)?;
        } else if path.extension().is_some_and(|e| e == "obj") {
            out.push(path);
        }
    }
    Ok(())
}

/// Parse one OBJ payload: counts + bounds only — the player's
/// scene presentation needs the catalog facts; the pose-rig
/// geometry path (frozen documents) stays the renderer's
/// vertex source for the 55 folded parts.
pub fn parse_obj(text: &str, file: &Path) -> Result<MeshEntry, String> {
    let stem = file
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .ok_or_else(|| "mesh: no file stem".to_string())?;
    let (name, id_text) = stem
        .rsplit_once('_')
        .ok_or_else(|| format!("mesh {stem}: no path_id suffix"))?;
    let path_id: i64 = id_text
        .parse()
        .map_err(|_| format!("mesh {stem}: path_id suffix not numeric"))?;
    let mut vertex_count = 0usize;
    let mut face_count = 0usize;
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("v ") {
            let mut it = rest.split_whitespace();
            let mut v = [0.0f64; 3];
            for slot in &mut v {
                *slot = it
                    .next()
                    .and_then(|t| t.parse().ok())
                    .ok_or_else(|| format!("mesh {stem}: bad vertex line"))?;
            }
            vertex_count += 1;
            for i in 0..3 {
                min[i] = min[i].min(v[i]);
                max[i] = max[i].max(v[i]);
            }
        } else if line.starts_with("f ") {
            face_count += 1;
        }
    }
    if vertex_count == 0 {
        return Err(format!("mesh {stem}: no vertices"));
    }
    Ok(MeshEntry {
        name: name.to_string(),
        path_id,
        vertex_count,
        face_count,
        bounds: [min, max],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_obj_counts_and_bounds() {
        let e = parse_obj(
            "# fathom-unity-mesh/1\no part\nv 0 0 0\nv 1 2 3\nf 1 1 1\n",
            Path::new("part_42.obj"),
        )
        .unwrap();
        assert_eq!(e.path_id, 42);
        assert_eq!(e.vertex_count, 2);
        assert_eq!(e.face_count, 1);
        assert_eq!(e.bounds, [[0.0, 0.0, 0.0], [1.0, 2.0, 3.0]]);
    }
}
