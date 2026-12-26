//! Mesh intake: unrigged `.glb` / `.obj` character meshes.
//!
//! Multiple primitives are merged into one position/index soup.
//! Node world transforms of the source GLB are baked in. Any skin
//! already present in the source is ignored by construction — the
//! input contract is an *unrigged* mesh; if the source carries
//! JOINTS_0 the caller still gets a fresh rig built from geometry.

use crate::AutoRigError;
use crate::math::{Mat4, V3};

#[derive(Clone, Debug, Default)]
pub struct Mesh {
    pub positions: Vec<V3>,
    pub indices: Vec<u32>,
}

impl Mesh {
    pub fn vertex_count(&self) -> usize {
        self.positions.len()
    }
    pub fn bounds(&self) -> (V3, V3) {
        let mut lo = [f32::INFINITY; 3];
        let mut hi = [f32::NEG_INFINITY; 3];
        for p in &self.positions {
            for a in 0..3 {
                lo[a] = lo[a].min(p[a]);
                hi[a] = hi[a].max(p[a]);
            }
        }
        (lo, hi)
    }
    /// Smooth area-weighted vertex normals derived from the faces.
    pub fn compute_normals(&self) -> Vec<V3> {
        let mut n = vec![[0.0f32; 3]; self.positions.len()];
        for tri in self.indices.chunks_exact(3) {
            let (a, b, c) = (
                self.positions[tri[0] as usize],
                self.positions[tri[1] as usize],
                self.positions[tri[2] as usize],
            );
            let u = crate::math::sub(b, a);
            let v = crate::math::sub(c, a);
            let f = [
                u[1] * v[2] - u[2] * v[1],
                u[2] * v[0] - u[0] * v[2],
                u[0] * v[1] - u[1] * v[0],
            ];
            for &i in tri {
                let e = &mut n[i as usize];
                e[0] += f[0];
                e[1] += f[1];
                e[2] += f[2];
            }
        }
        for e in &mut n {
            let l = crate::math::len(*e);
            if l > 1e-12 {
                *e = crate::math::scale(*e, 1.0 / l);
            } else {
                *e = [0.0, 1.0, 0.0];
            }
        }
        n
    }
}

pub fn load_mesh(path: &std::path::Path) -> Result<Mesh, AutoRigError> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "glb" | "gltf" => load_glb(path),
        "obj" => {
            let text = std::fs::read_to_string(path)
                .map_err(|e| AutoRigError::Io(format!("{}: {e}", path.display())))?;
            parse_obj(&text)
        }
        // FBX is out of scope: no estate FBX reader exists. Named
        // residual, not a silent gap.
        "fbx" => Err(AutoRigError::UnsupportedFormat(
            "FBX input is out of scope (no estate FBX reader)".into(),
        )),
        other => Err(AutoRigError::UnsupportedFormat(format!(
            "extension .{other} (expected .glb/.gltf/.obj)"
        ))),
    }
}

fn load_glb(path: &std::path::Path) -> Result<Mesh, AutoRigError> {
    let (doc, buffers, _images) =
        gltf::import(path).map_err(|e| AutoRigError::Parse(format!("glTF import: {e}")))?;
    let mut out = Mesh::default();
    // Walk the default scene accumulating world transforms.
    let scene = doc
        .default_scene()
        .or_else(|| doc.scenes().next())
        .ok_or_else(|| AutoRigError::Parse("GLB has no scene".into()))?;
    let mut stack: Vec<(gltf::Node<'_>, Mat4)> = scene
        .nodes()
        .map(|n| (n, Mat4::IDENTITY))
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    while let Some((node, parent)) = stack.pop() {
        let (t, r, s) = node.transform().decomposed();
        let local = Mat4::translation(t)
            .compose(Mat4::from_quat(crate::math::Quat {
                x: r[0],
                y: r[1],
                z: r[2],
                w: r[3],
            }))
            .compose(Mat4([
                s[0], 0.0, 0.0, 0.0, 0.0, s[1], 0.0, 0.0, 0.0, 0.0, s[2], 0.0, 0.0, 0.0, 0.0, 1.0,
            ]));
        let world = parent.compose(local);
        if let Some(mesh) = node.mesh() {
            for prim in mesh.primitives() {
                let reader = prim.reader(|b| Some(&buffers[b.index()]));
                let pos: Vec<V3> = reader
                    .read_positions()
                    .ok_or_else(|| AutoRigError::Parse("primitive without POSITION".into()))?
                    .collect();
                let idx: Vec<u32> = match reader.read_indices() {
                    Some(it) => it.into_u32().collect(),
                    None => (0..pos.len() as u32).collect(),
                };
                let base = out.positions.len() as u32;
                out.positions
                    .extend(pos.iter().map(|p| world.transform_point(*p)));
                out.indices.extend(idx.iter().map(|i| i + base));
            }
        }
        for child in node.children() {
            stack.push((child, world));
        }
    }
    if out.positions.is_empty() {
        return Err(AutoRigError::Parse("GLB contains no mesh vertices".into()));
    }
    Ok(out)
}

/// Minimal Wavefront OBJ reader: `v` positions and `f` faces
/// (fan-triangulated; `a`, `a/b`, `a/b/c`, `a//c` forms; negative
/// indices relative to the end of the list, per the OBJ spec).
pub fn parse_obj(text: &str) -> Result<Mesh, AutoRigError> {
    let mut out = Mesh::default();
    for (ln, line) in text.lines().enumerate() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("v ") {
            let mut it = rest.split_whitespace();
            let mut p = [0.0f32; 3];
            for slot in p.iter_mut() {
                *slot = it
                    .next()
                    .and_then(|s| s.parse::<f32>().ok())
                    .ok_or_else(|| {
                        AutoRigError::Parse(format!("OBJ line {}: bad vertex", ln + 1))
                    })?;
            }
            out.positions.push(p);
        } else if let Some(rest) = line.strip_prefix("f ") {
            let n = out.positions.len() as i64;
            let mut face: Vec<u32> = Vec::new();
            for tok in rest.split_whitespace() {
                let head = tok.split('/').next().unwrap_or("");
                let raw: i64 = head
                    .parse()
                    .map_err(|_| AutoRigError::Parse(format!("OBJ line {}: bad face", ln + 1)))?;
                let idx = if raw < 0 { n + raw } else { raw - 1 };
                if idx < 0 || idx >= n {
                    return Err(AutoRigError::Parse(format!(
                        "OBJ line {}: face index out of range",
                        ln + 1
                    )));
                }
                face.push(idx as u32);
            }
            if face.len() < 3 {
                return Err(AutoRigError::Parse(format!(
                    "OBJ line {}: face with <3 vertices",
                    ln + 1
                )));
            }
            for k in 1..face.len() - 1 {
                out.indices
                    .extend_from_slice(&[face[0], face[k], face[k + 1]]);
            }
        }
    }
    if out.positions.is_empty() {
        return Err(AutoRigError::Parse("OBJ contains no vertices".into()));
    }
    Ok(out)
}
