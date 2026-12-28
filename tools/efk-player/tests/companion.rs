//! Synthetic-specimen tests for the Stage 2 companion formats
//! (`.efkmodel`, `.efkmat`). Specimens are built byte-by-byte in
//! the layouts the corpus files evidence; refusals are checked by
//! name (bad magic / truncated / unsupported version).

use efk_player::mat::parse_mat;
use efk_player::model::parse_model;

fn push_i32(v: &mut Vec<u8>, n: i32) {
    v.extend_from_slice(&n.to_le_bytes());
}
fn push_f32(v: &mut Vec<u8>, n: f32) {
    v.extend_from_slice(&n.to_le_bytes());
}
fn push_str(v: &mut Vec<u8>, s: &str) {
    push_i32(v, (s.len() + 1) as i32);
    v.extend_from_slice(s.as_bytes());
    v.push(0);
}
fn push_chunk(v: &mut Vec<u8>, tag: &[u8; 4], body: &[u8]) {
    v.extend_from_slice(tag);
    push_i32(v, body.len() as i32);
    v.extend_from_slice(body);
}

fn vertex_bytes() -> Vec<u8> {
    let mut v = Vec::new();
    for i in 0..3 {
        // position, normal, binormal, tangent (3 x f32), uv (2), color
        for k in 0..14 {
            push_f32(&mut v, (i * 14 + k) as f32 * 0.25);
        }
        v.extend_from_slice(&[255, 128, 0, 255]);
    }
    v
}

fn model_v3() -> Vec<u8> {
    let mut v = Vec::new();
    push_i32(&mut v, 3); // version
    push_i32(&mut v, 1); // model count
    push_i32(&mut v, 3); // vertex count
    v.extend_from_slice(&vertex_bytes());
    push_i32(&mut v, 1); // face count
    push_i32(&mut v, 0);
    push_i32(&mut v, 1);
    push_i32(&mut v, 2);
    push_f32(&mut v, 0.05); // trailing magnification
    v
}

fn model_v5() -> Vec<u8> {
    let mut v = Vec::new();
    push_i32(&mut v, 5); // version
    push_f32(&mut v, 0.1); // magnification
    push_i32(&mut v, 1); // model count
    push_i32(&mut v, 1); // extra word
    push_i32(&mut v, 3); // vertex count
    v.extend_from_slice(&vertex_bytes());
    push_i32(&mut v, 1); // face count
    push_i32(&mut v, 2);
    push_i32(&mut v, 1);
    push_i32(&mut v, 0);
    v
}

#[test]
fn model_v3_specimen_parses() {
    let m = parse_model(&model_v3()).expect("v3 specimen parses");
    assert_eq!(m.version, 3);
    assert_eq!(m.magnification, 0.05);
    assert_eq!(m.v5_extra, None);
    assert_eq!(m.vertex_total(), 3);
    assert_eq!(m.face_total(), 1);
    assert_eq!(m.models[0].faces[0], [0, 1, 2]);
    assert_eq!(m.models[0].vertices[1].position, [3.5, 3.75, 4.0]);
    assert_eq!(m.models[0].vertices[0].color, [255, 128, 0, 255]);
}

#[test]
fn model_v5_specimen_parses() {
    let m = parse_model(&model_v5()).expect("v5 specimen parses");
    assert_eq!(m.version, 5);
    assert_eq!(m.magnification, 0.1);
    assert_eq!(m.v5_extra, Some(1));
    assert_eq!(m.vertex_total(), 3);
    assert_eq!(m.models[0].faces[0], [2, 1, 0]);
}

#[test]
fn model_refusals_are_named() {
    // The format has no magic: a garbage first word is an
    // unsupported version, refused by name.
    let mut bad = model_v3();
    bad[0..4].copy_from_slice(&0x1234_5678_i32.to_le_bytes());
    let err = parse_model(&bad).unwrap_err();
    assert!(err.contains("unsupported efkmodel version"), "{err}");
    // Truncated mid-vertex-block.
    let full = model_v3();
    let err = parse_model(&full[..40]).unwrap_err();
    assert!(err.contains("truncated"), "{err}");
    // Face index out of range.
    let mut oor = model_v3();
    let n = oor.len();
    oor[n - 8..n - 4].copy_from_slice(&99_i32.to_le_bytes());
    let err = parse_model(&oor).unwrap_err();
    assert!(err.contains("out of range"), "{err}");
}

fn mat_specimen() -> Vec<u8> {
    let mut v = Vec::new();
    v.extend_from_slice(b"EFKM");
    push_i32(&mut v, 1610);
    v.extend_from_slice(&[1, 2, 3, 4, 5, 6, 7, 8]); // guid
    let mut desc = Vec::new();
    for w in [2, 0, 1, 256, 65536, 65536, 16777216, 0] {
        push_i32(&mut desc, w);
    }
    push_chunk(&mut v, b"DESC", &desc);
    let mut prm = Vec::new();
    for w in [1, 0, 0, 0, 0, 1] {
        push_i32(&mut prm, w);
    }
    push_str(&mut prm, "Sprite");
    push_str(&mut prm, "efk_texture_1");
    push_str(&mut prm, "../Texture/a.png");
    for w in [0, 1, 1, 0, 0] {
        push_i32(&mut prm, w);
    }
    push_i32(&mut prm, 1); // uniform count
    push_str(&mut prm, "Speed");
    push_str(&mut prm, "efk_uniform_1");
    for w in [0, 10, 1] {
        push_i32(&mut prm, w);
    }
    for f in [0.5, 0.25, 0.0, 0.0] {
        push_f32(&mut prm, f);
    }
    push_chunk(&mut v, b"PRM_", &prm);
    push_chunk(&mut v, b"PRM2", &[9, 9, 9, 9]);
    push_chunk(&mut v, b"E_CD", &[7, 7]);
    let code = "$F3$ baseColor = $F3$(0.0,0.0,0.0);\n\0";
    let mut gene = Vec::new();
    push_i32(&mut gene, code.len() as i32);
    gene.extend_from_slice(code.as_bytes());
    push_chunk(&mut v, b"GENE", &gene);
    push_chunk(&mut v, b"DATA", b"{\"Nodes\":[]}\0");
    v
}

#[test]
fn mat_specimen_parses() {
    let m = parse_mat(&mat_specimen()).expect("mat specimen parses");
    assert_eq!(m.version, 1610);
    assert_eq!(m.desc[0], 2);
    assert_eq!(m.textures.len(), 1);
    assert_eq!(m.textures[0].name, "Sprite");
    assert_eq!(m.textures[0].path, "../Texture/a.png");
    assert_eq!(m.uniforms.len(), 1);
    assert_eq!(m.uniforms[0].name, "Speed");
    assert_eq!(m.uniforms[0].default, [0.5, 0.25, 0.0, 0.0]);
    assert_eq!(m.opaque.len(), 2);
    assert!(m.gene_code.contains("baseColor"));
    assert_eq!(m.data_size, 13);
}

#[test]
fn mat_refusals_are_named() {
    let mut bad = mat_specimen();
    bad[0] = b'X';
    let err = parse_mat(&bad).unwrap_err();
    assert!(err.contains("bad magic"), "{err}");
    let mut ver = mat_specimen();
    ver[4..8].copy_from_slice(&1500_i32.to_le_bytes());
    let err = parse_mat(&ver).unwrap_err();
    assert!(err.contains("unsupported efkmat version 1500"), "{err}");
    let full = mat_specimen();
    let err = parse_mat(&full[..full.len() - 5]).unwrap_err();
    assert!(err.contains("truncated"), "{err}");
}
