//! Minimal OBJ reader (v/f lines; polygon faces fan-triangulated —
//! OBJ has no draw-mode concept, unlike GLB primitives).

use crate::segmentation::mesh::Mesh;

pub fn parse(text: &str) -> Result<Mesh, String> {
    let mut positions: Vec<[f32; 3]> = Vec::new();
    let mut faces: Vec<[u32; 3]> = Vec::new();
    for (ln, line) in text.lines().enumerate() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("v ") {
            let p: Vec<f32> = rest
                .split_whitespace()
                .filter_map(|s| s.parse::<f32>().ok())
                .collect();
            if p.len() < 3 {
                return Err(format!("obj line {}: bad vertex", ln + 1));
            }
            positions.push([p[0], p[1], p[2]]);
        } else if let Some(rest) = line.strip_prefix("f ") {
            let idx: Result<Vec<u32>, String> = rest
                .split_whitespace()
                .map(|tok| {
                    let first = tok.split('/').next().unwrap_or("");
                    let n: i64 = first
                        .parse()
                        .map_err(|_| format!("obj line {}: bad face index", ln + 1))?;
                    let z = if n > 0 {
                        n - 1
                    } else {
                        positions.len() as i64 + n
                    };
                    if z < 0 || z as usize >= positions.len() {
                        return Err(format!("obj line {}: face index out of range", ln + 1));
                    }
                    Ok(z as u32)
                })
                .collect();
            let idx = idx?;
            if idx.len() < 3 {
                return Err(format!("obj line {}: face with <3 vertices", ln + 1));
            }
            for i in 1..idx.len() - 1 {
                faces.push([idx[0], idx[i], idx[i + 1]]);
            }
        }
    }
    if faces.is_empty() {
        return Err("obj contains no faces".into());
    }
    Ok(Mesh { positions, faces })
}
