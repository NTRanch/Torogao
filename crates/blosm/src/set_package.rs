//! The estate-native output model: an **`env-set/1`-shaped set
//! package** — named pieces of indexed geometry with declared
//! anchor points, composed by `level-record/1` records under the
//! set anchor profile `{space: "set", piece, point, offset}`
//! (level-record design of record, §2–§3).
//!
//! Why this shape (Owner steering, 2026-12-09 07:10 PT): the
//! estate's level construction composes *pieces with declared
//! points*; `env-set/1` is the design-of-record package for 3D set
//! geometry and, per the level-construction skill's census, no set
//! has ever been built and frozen for it — this crate is its first
//! geometry producer. Geometry is carried in the estate's glTF-
//! shaped indexed-mesh form (positions + index loops, the shape
//! torogao-render3d's `Model`/`Mesh` uses), in the projected TM
//! frame (x east, y north, z up, metres).
//!
//! The independence rule (level-record §3) binds: lumen-side and
//! torogao-side loaders are *separate implementations of the same
//! schema*, agreement proven by pinned hashes, never by a shared
//! runtime crate. This crate therefore depends on no estate crate;
//! it emits the schema-shaped data and its manifest hashes.
//!
//! Sinks sit behind the [`GeometrySink`] trait at equal rank: the
//! estate package sink is the primary consumer; the Blender adapter
//! (crate::blender) is one optional export/import target among
//! equals (Owner steering 2, 2026-12-09 07:12 PT).

use std::collections::BTreeMap;
use std::path::Path;

use crate::hash::sha256_hex;
use crate::json;
use crate::osm_model::Tags;

/// Indexed geometry: positions plus face loops and edge pairs.
/// A face loop with more than 3 indices is a ring/ngon fact (the
/// fill contract of `osm-geometry`); sinks that need triangles
/// triangulate — that conversion is the sink's job.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct IndexedMesh {
    pub positions: Vec<[f64; 3]>,
    pub faces: Vec<Vec<u32>>,
    pub edges: Vec<[u32; 2]>,
}

impl IndexedMesh {
    /// Total surface area of all faces (Newell's method per face).
    pub fn surface_area(&self) -> f64 {
        let mut total = 0.0;
        for face in &self.faces {
            if face.len() < 3 {
                continue;
            }
            let mut normal = [0.0f64; 3];
            for i in 0..face.len() {
                let a = self.positions[face[i] as usize];
                let b = self.positions[face[(i + 1) % face.len()] as usize];
                normal[0] += (a[1] - b[1]) * (a[2] + b[2]);
                normal[1] += (a[2] - b[2]) * (a[0] + b[0]);
                normal[2] += (a[0] - b[0]) * (a[1] + b[1]);
            }
            total += 0.5
                * (normal[0] * normal[0] + normal[1] * normal[1] + normal[2] * normal[2]).sqrt();
        }
        total
    }
}

/// A named anchor point declared by a piece — the `point` a
/// level-record set anchor names (§2 of the design of record).
#[derive(Debug, Clone, PartialEq)]
pub struct AnchorPoint {
    pub name: String,
    pub position: [f64; 3],
}

/// One named piece of the set package.
#[derive(Debug, Clone, PartialEq)]
pub struct SetPiece {
    /// Piece name — unique in the package, the name level-record
    /// anchors cite (e.g. `terrain`, `building/12345`).
    pub name: String,
    /// The dispatch layer that produced the piece (e.g.
    /// `buildings`, `water`, `road:residential`).
    pub layer: String,
    pub mesh: IndexedMesh,
    pub anchors: Vec<AnchorPoint>,
    /// Source tags (OSM tags verbatim) — provenance, carried as
    /// data.
    pub tags: Tags,
    /// The piece's height offset (terrain normalisation, §5.2);
    /// 0 for non-terrain pieces.
    pub height_offset: f64,
}

impl SetPiece {
    /// The piece's `origin` anchor, which every piece declares.
    pub fn origin(&self) -> Option<&AnchorPoint> {
        self.anchors.iter().find(|a| a.name == "origin")
    }
}

/// An `env-set/1`-shaped package: an id plus its pieces.
#[derive(Debug, Clone, PartialEq)]
pub struct EnvSetPackage {
    pub env_id: String,
    pub pieces: Vec<SetPiece>,
}

/// A sink for emitted pieces. Every sink is equal in rank behind
/// this boundary; no sink shapes the core's model.
pub trait GeometrySink {
    /// Consume one piece. Sinks own their failure modes; the core
    /// never retries on a sink's behalf.
    fn emit_piece(&mut self, piece: SetPiece) -> Result<(), SinkError>;
}

/// A typed sink failure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SinkError(pub String);

impl std::fmt::Display for SinkError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "sink: {}", self.0)
    }
}

impl std::error::Error for SinkError {}

/// The primary sink: collects pieces into an [`EnvSetPackage`].
#[derive(Debug)]
pub struct PackageSink {
    package: EnvSetPackage,
}

impl PackageSink {
    pub fn new(env_id: impl Into<String>) -> PackageSink {
        PackageSink {
            package: EnvSetPackage {
                env_id: env_id.into(),
                pieces: Vec::new(),
            },
        }
    }

    pub fn finish(self) -> EnvSetPackage {
        self.package
    }
}

impl GeometrySink for PackageSink {
    fn emit_piece(&mut self, piece: SetPiece) -> Result<(), SinkError> {
        if self.package.pieces.iter().any(|p| p.name == piece.name) {
            return Err(SinkError(format!("duplicate piece name {:?}", piece.name)));
        }
        self.package.pieces.push(piece);
        Ok(())
    }
}

impl EnvSetPackage {
    /// The package document (`pieces.json` content): deterministic
    /// key order, pieces in emission order.
    pub fn pieces_json(&self) -> String {
        let mut out = String::new();
        out.push_str("{\n  \"format\": \"env-set/1\",\n  \"env_id\": ");
        out.push_str(&json::escape(&self.env_id));
        out.push_str(",\n  \"pieces\": [");
        for (i, piece) in self.pieces.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str("\n    ");
            out.push_str(&piece_json(piece));
        }
        if !self.pieces.is_empty() {
            out.push_str("\n  ");
        }
        out.push_str("]\n}\n");
        out
    }

    /// The manifest (`manifest.json` content): the file table with
    /// SHA-256 per file — the catalogue a level-record load
    /// resolves against (founding rule, design of record §4).
    pub fn manifest_json(&self) -> String {
        let pieces = self.pieces_json();
        let mut out = String::new();
        out.push_str("{\n  \"format\": \"env-set-manifest/1\",\n  \"env_id\": ");
        out.push_str(&json::escape(&self.env_id));
        out.push_str(",\n  \"files\": {\n    \"pieces.json\": ");
        out.push_str(&json::escape(&sha256_hex(pieces.as_bytes())));
        out.push_str("\n  },\n  \"pieces\": [");
        for (i, piece) in self.pieces.iter().enumerate() {
            if i > 0 {
                out.push_str(", ");
            }
            out.push_str(&json::escape(&piece.name));
        }
        out.push_str("]\n}\n");
        out
    }

    /// The manifest hash a level-record cites
    /// (`environment.package.manifest_sha256`).
    pub fn manifest_sha256(&self) -> String {
        sha256_hex(self.manifest_json().as_bytes())
    }

    /// Write the package directory: `pieces.json` + `manifest.json`.
    pub fn write_to(&self, dir: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(dir)?;
        std::fs::write(dir.join("pieces.json"), self.pieces_json())?;
        std::fs::write(dir.join("manifest.json"), self.manifest_json())?;
        Ok(())
    }
}

fn vec3_json(v: &[f64; 3]) -> String {
    format!(
        "[{}, {}, {}]",
        json::number(v[0]),
        json::number(v[1]),
        json::number(v[2])
    )
}

fn piece_json(piece: &SetPiece) -> String {
    let mut out = String::new();
    out.push_str("{\"name\": ");
    out.push_str(&json::escape(&piece.name));
    out.push_str(", \"layer\": ");
    out.push_str(&json::escape(&piece.layer));
    out.push_str(", \"height_offset\": ");
    out.push_str(&json::number(piece.height_offset));
    out.push_str(", \"positions\": [");
    for (i, position) in piece.mesh.positions.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        out.push_str(&vec3_json(position));
    }
    out.push_str("], \"faces\": [");
    for (i, face) in piece.mesh.faces.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        out.push('[');
        for (j, index) in face.iter().enumerate() {
            if j > 0 {
                out.push_str(", ");
            }
            out.push_str(&index.to_string());
        }
        out.push(']');
    }
    out.push_str("], \"edges\": [");
    for (i, edge) in piece.mesh.edges.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        out.push_str(&format!("[{}, {}]", edge[0], edge[1]));
    }
    out.push_str("], \"anchors\": [");
    for (i, anchor) in piece.anchors.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        out.push_str("{\"name\": ");
        out.push_str(&json::escape(&anchor.name));
        out.push_str(", \"position\": ");
        out.push_str(&vec3_json(&anchor.position));
        out.push('}');
    }
    out.push_str("], \"tags\": {");
    let tags: &BTreeMap<String, String> = &piece.tags;
    for (i, (key, value)) in tags.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        out.push_str(&json::escape(key));
        out.push_str(": ");
        out.push_str(&json::escape(value));
    }
    out.push_str("}}");
    out
}
