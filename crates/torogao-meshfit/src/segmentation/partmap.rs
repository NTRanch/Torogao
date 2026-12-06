//! `partmap/1` serialization (PARTMAP-CONTRACT §4): fixed key
//! order, no insignificant whitespace, one trailing newline.

use crate::segmentation::mesh::Mesh;
use crate::segmentation::segment::{Params, Segmentation};

pub fn to_json(mesh: &Mesh, source_name: &str, params: &Params, seg: &Segmentation) -> String {
    let mut out = String::new();
    out.push_str("{\n");
    out.push_str("\"format\": \"partmap/1\",\n");
    out.push_str(&format!(
        "\"mesh\": {{\"id\": \"{}\", \"source_name\": \"{}\", \"vertex_count\": {}, \"face_count\": {}}},\n",
        mesh.id(),
        escape(source_name),
        mesh.vertex_count(),
        mesh.face_count()
    ));
    out.push_str(&format!(
        "\"params\": {{\"target_parts\": {}, \"sdf_weight\": {}, \"concavity_weight\": {}, \"min_part_faces\": {}}},\n",
        params.target_parts,
        fmt_f64(params.sdf_weight),
        fmt_f64(params.concavity_weight),
        params.min_part_faces
    ));
    out.push_str(&format!("\"part_count\": {},\n", seg.part_count));
    out.push_str("\"parts\": [");
    let mut counts = vec![0usize; seg.part_count];
    for &p in &seg.face_parts {
        counts[p as usize] += 1;
    }
    for p in 0..seg.part_count {
        if p > 0 {
            out.push_str(", ");
        }
        out.push_str(&format!(
            "{{\"id\": {}, \"face_count\": {}, \"mean_sdf\": {:.6}}}",
            p, counts[p], seg.mean_sdf[p]
        ));
    }
    out.push_str("],\n");
    out.push_str("\"face_parts\": [");
    for (i, p) in seg.face_parts.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        out.push_str(&p.to_string());
    }
    out.push_str("]\n}\n");
    out
}

fn fmt_f64(v: f64) -> String {
    if v == v.trunc() && v.abs() < 1e15 {
        format!("{v:.1}")
    } else {
        format!("{v}")
    }
}

fn escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}
