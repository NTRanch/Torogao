//! Synthetic-fixture tests: hand-built packs, settings files,
//! binary resources and scenes. Every fixture is constructed
//! byte-by-byte in this file so the expected values are known
//! independently of the reader under test.

use godot_player::ecfg::{self, CfgValue};
use godot_player::pck::{Pack, Vfs};
use godot_player::scene;
use godot_player::variant::Variant;
use godot_player::{md5, play, rsrc};

// ---------- byte builders ----------

fn w32(b: &mut Vec<u8>, v: u32) {
    b.extend_from_slice(&v.to_le_bytes());
}
fn w64(b: &mut Vec<u8>, v: u64) {
    b.extend_from_slice(&v.to_le_bytes());
}
fn padded_path(path: &str) -> Vec<u8> {
    let mut p = path.as_bytes().to_vec();
    while p.len() % 4 != 0 {
        p.push(0);
    }
    if p.len() == path.len() {
        // Godot's writer always includes at least the NUL in the
        // padded length when the path is already 4-aligned.
        p.extend_from_slice(&[0, 0, 0, 0]);
    }
    p
}

/// Build a standalone PCK of the given format with plain entries
/// (path, payload). Flags default to 0.
fn build_pack(format: u32, engine: [u32; 3], files: &[(&str, &[u8])]) -> Vec<u8> {
    build_pack_flagged(format, engine, 0, files)
}

fn build_pack_flagged(
    format: u32,
    engine: [u32; 3],
    pack_flags: u32,
    files: &[(&str, &[u8])],
) -> Vec<u8> {
    let entry_flags_bytes = if format >= 2 { 4 } else { 0 };
    let dir_size = 4 + files
        .iter()
        .map(|(p, _)| 4 + padded_path(p).len() + 8 + 8 + 16 + entry_flags_bytes)
        .sum::<usize>();
    let header_size = match format {
        1 => 4 + 4 + 12 + 64,
        2 => 4 + 4 + 12 + 4 + 8 + 64,
        _ => 4 + 4 + 12 + 4 + 8 + 8 + 64,
    };
    let dir_start = header_size;
    let payload_start = dir_start + dir_size;
    let file_base = payload_start as u64;

    let mut out = Vec::new();
    out.extend_from_slice(b"GDPC");
    w32(&mut out, format);
    for e in engine {
        w32(&mut out, e);
    }
    match format {
        1 => {}
        2 => {
            w32(&mut out, pack_flags);
            w64(&mut out, file_base);
        }
        _ => {
            w32(&mut out, pack_flags);
            w64(&mut out, file_base);
            w64(&mut out, dir_start as u64); // directory_offset
        }
    }
    out.extend_from_slice(&[0u8; 64]);
    assert_eq!(out.len(), dir_start);
    // Directory, with payload offsets computed up front.
    let mut dir = Vec::new();
    w32(&mut dir, files.len() as u32);
    let mut cursor = payload_start;
    let mut payloads = Vec::new();
    for (path, payload) in files {
        let pp = padded_path(path);
        w32(&mut dir, pp.len() as u32);
        dir.extend_from_slice(&pp);
        let stored_offset = if format == 1 {
            cursor as u64
        } else {
            (cursor - payload_start) as u64
        };
        w64(&mut dir, stored_offset);
        w64(&mut dir, payload.len() as u64);
        dir.extend_from_slice(&md5::md5(payload));
        if format >= 2 {
            w32(&mut dir, 0);
        }
        payloads.extend_from_slice(payload);
        cursor += payload.len();
    }
    assert_eq!(dir.len(), dir_size);
    out.extend_from_slice(&dir);
    out.extend_from_slice(&payloads);
    out
}

fn g4_string_frame(s: &str) -> Vec<u8> {
    let mut f = Vec::new();
    w32(&mut f, 4); // STRING
    w32(&mut f, s.len() as u32);
    f.extend_from_slice(s.as_bytes());
    while f.len() % 4 != 0 {
        f.push(0);
    }
    // frame layout: header(4) + len(4) + bytes+pad — recompute:
    // the padding above pads the whole frame, which matches the
    // writer (string bytes padded to 4 after the length word).
    f
}

fn ecfg(entries: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(b"ECFG");
    w32(&mut out, entries.len() as u32);
    for (key, frame) in entries {
        w32(&mut out, key.len() as u32);
        out.extend_from_slice(key.as_bytes());
        w32(&mut out, frame.len() as u32);
        out.extend_from_slice(frame);
    }
    out
}

fn g4_project_binary(name: &str, main_scene: &str) -> Vec<u8> {
    ecfg(&[
        ("application/config/name", g4_string_frame(name)),
        ("application/run/main_scene", g4_string_frame(main_scene)),
    ])
}

// ---------- PCK ----------

#[test]
fn pck_v1_roundtrip() {
    let bytes = build_pack(
        1,
        [3, 5, 2],
        &[("a.txt", b"hello"), ("dir/b.bin", &[1, 2, 3])],
    );
    let pack = Pack::load(&bytes, "v1").unwrap();
    assert_eq!(pack.format_version, 1);
    assert_eq!(pack.engine, [3, 5, 2]);
    assert_eq!(pack.entries.len(), 2);
    assert_eq!(pack.verified_count(&bytes), (2, 0));
    let e = pack.find("dir/b.bin").unwrap();
    assert_eq!(pack.payload(&bytes, e).unwrap(), &[1, 2, 3]);
}

#[test]
fn pck_v2_v3_v4_roundtrip() {
    for format in [2, 3, 4] {
        let bytes = build_pack(format, [4, 3, 0], &[("x.txt", b"xyz")]);
        let pack = Pack::load(&bytes, "v").unwrap();
        assert_eq!(pack.format_version, format);
        assert_eq!(pack.entries.len(), 1);
        assert_eq!(pack.verified_count(&bytes), (1, 0));
    }
}

#[test]
fn pck_bad_magic_refused() {
    let mut bytes = build_pack(2, [4, 3, 0], &[("x", b"y")]);
    bytes[0] = b'X';
    assert!(Pack::load(&bytes, "bad").is_err());
}

#[test]
fn pck_truncated_directory_refused() {
    let bytes = build_pack(2, [4, 3, 0], &[("x.txt", b"xyz"), ("y.txt", b"abc")]);
    // Cut inside the directory (header is 96 bytes for v2).
    let cut = &bytes[..110];
    assert!(Pack::load(cut, "cut").is_err());
}

#[test]
fn pck_entry_out_of_bounds_refused() {
    let mut bytes = build_pack(2, [4, 3, 0], &[("x.txt", b"xyz")]);
    // Corrupt the entry size in the directory: v2 header = 96,
    // dir = count(4) + path_len(4) + path(8) -> size at 96+4+4+8+8.
    let size_at = 96 + 4 + 4 + 8 + 8;
    bytes[size_at..size_at + 8].copy_from_slice(&u64::MAX.to_le_bytes());
    let err = Pack::load(&bytes, "oob").unwrap_err();
    assert!(
        err.contains("exceeds") || err.contains("overflows"),
        "{err}"
    );
}

#[test]
fn pck_entry_count_beyond_bound_refused() {
    let mut bytes = build_pack(2, [4, 3, 0], &[("x", b"y")]);
    let count_at = 96;
    bytes[count_at..count_at + 4].copy_from_slice(&u32::MAX.to_le_bytes());
    let err = Pack::load(&bytes, "many").unwrap_err();
    assert!(err.contains("beyond"), "{err}");
}

#[test]
fn pck_encrypted_directory_inventory_ends_at_header() {
    // PACK_FLAG_DIR_ENCRYPTED = 1.
    let bytes = build_pack_flagged(3, [4, 5, 0], 1, &[("x.txt", b"xyz")]);
    let pack = Pack::load(&bytes, "enc-dir").unwrap();
    assert!(pack.directory_encrypted);
    assert!(pack.entries.is_empty());
}

#[test]
fn pck_encrypted_entry_payload_refused_by_name() {
    // Build a v3 pack, then set the entry flags word to
    // ENTRY_FLAG_ENCRYPTED (1) in the directory.
    let mut bytes = build_pack(3, [4, 5, 0], &[("secret.txt", b"data")]);
    // v3 header = 104; dir = count(4) + plen(4) + path(12) +
    // off(8) + size(8) + md5(16) -> flags at 104+4+4+12+8+8+16.
    let flags_at = 104 + 4 + 4 + 12 + 8 + 8 + 16;
    bytes[flags_at..flags_at + 4].copy_from_slice(&1u32.to_le_bytes());
    let pack = Pack::load(&bytes, "enc-entry").unwrap();
    let e = pack.find("secret.txt").unwrap();
    assert!(e.encrypted());
    let err = pack.payload(&bytes, e).unwrap_err();
    assert!(err.contains("encrypted"), "{err}");
}

#[test]
fn pck_md5_mismatch_counts_bad() {
    let mut bytes = build_pack(2, [4, 3, 0], &[("x.txt", b"xyz")]);
    let last = bytes.len() - 1;
    bytes[last] ^= 0xFF;
    let pack = Pack::load(&bytes, "tampered").unwrap();
    assert_eq!(pack.verified_count(&bytes), (0, 1));
}

#[test]
fn vfs_later_pack_shadows_earlier() {
    let a = build_pack(2, [4, 3, 0], &[("same.txt", b"old")]);
    let b = build_pack(2, [4, 3, 0], &[("same.txt", b"new!")]);
    let pa = Pack::load(&a, "a").unwrap();
    let pb = Pack::load(&b, "b").unwrap();
    let vfs = Vfs::new(vec![pa, pb]);
    let (idx, entry) = vfs.find("same.txt").unwrap();
    assert_eq!(idx, 1);
    assert_eq!(entry.size, 4);
}

#[test]
fn embedded_host_footer_route() {
    // Embedded packs carry the RELATIVE_BASE flag (2): their
    // stored offsets resolve against the header's position in
    // the host.
    let pack = build_pack_flagged(2, [4, 3, 0], 2, &[("x.txt", b"xyz")]);
    let mut host = b"FAKE-EXECUTABLE".to_vec();
    let pack_at = host.len() as u64;
    host.extend_from_slice(&pack);
    w64(&mut host, pack_at);
    host.extend_from_slice(b"GDPC");
    let found = Pack::load_host(&host, "host").unwrap();
    assert_eq!(found.base, pack_at);
    assert_eq!(found.entries.len(), 1);
}

#[test]
fn embedded_host_scan_route_when_footer_lies() {
    // The ChannelFight shape: the footer's offset does not point
    // at the header; the validating scan must find it.
    let pack = build_pack_flagged(2, [4, 3, 0], 2, &[("x.txt", b"xyz")]);
    let mut host = b"FAKE-EXECUTABLE".to_vec();
    host.extend_from_slice(&pack);
    w64(&mut host, 7); // wrong on purpose
    host.extend_from_slice(b"GDPC");
    let found = Pack::load_host(&host, "host").unwrap();
    assert_eq!(found.entries.len(), 1);
    assert_eq!(found.verified_count(&host), (1, 0));
}

// ---------- ECFG ----------

#[test]
fn ecfg_g4_walk_parses() {
    let bytes = g4_project_binary("Synthetic", "res://main.tscn");
    let s = ecfg::parse_project_binary(&bytes, 4);
    assert_eq!(s.class, "parsed");
    assert_eq!(s.entries.len(), 2);
    assert_eq!(s.main_scene(), Some("res://main.tscn"));
    assert_eq!(
        s.get("application/config/name").and_then(|v| v.as_str()),
        Some("Synthetic")
    );
}

#[test]
fn ecfg_g3_walk_parses_int_and_string() {
    // G3 STRING (4): header + len + bytes + pad.
    let mut name_frame = Vec::new();
    w32(&mut name_frame, 4);
    w32(&mut name_frame, 4);
    name_frame.extend_from_slice(b"Game");
    // G3 INT (2): header + i32, no flag word.
    let mut int_frame = Vec::new();
    w32(&mut int_frame, 2);
    w32(&mut int_frame, 60);
    let bytes = ecfg(&[
        ("application/config/name", name_frame),
        ("application/run/main_scene", {
            let mut f = Vec::new();
            w32(&mut f, 4);
            let s = "res://Run.tscn";
            w32(&mut f, s.len() as u32);
            f.extend_from_slice(s.as_bytes());
            while (f.len() - 8) % 4 != 0 {
                f.push(0);
            }
            f
        }),
        ("debug/settings/fps/force_fps", int_frame),
    ]);
    let s = ecfg::parse_project_binary(&bytes, 3);
    assert_eq!(s.class, "parsed");
    assert_eq!(s.main_scene(), Some("res://Run.tscn"));
    match s.get("debug/settings/fps/force_fps") {
        Some(CfgValue::Int(v)) => assert_eq!(*v, 60),
        other => panic!("expected Int(60), got {other:?}"),
    }
}

#[test]
fn ecfg_g4_object_walks_as_opaque_token() {
    // G4 OBJECT (24): class string, prop count, (name, value).
    let mut frame = Vec::new();
    w32(&mut frame, 24);
    w32(&mut frame, 13);
    frame.extend_from_slice(b"InputEventKey");
    frame.extend_from_slice(&[0, 0, 0]); // pad to 4
    w32(&mut frame, 1); // one property
    w32(&mut frame, 6);
    frame.extend_from_slice(b"device");
    frame.extend_from_slice(&[0, 0]); // pad
    w32(&mut frame, 2); // INT header
    w32(&mut frame, 0); // i32 value (enc flag clear)
    let bytes = ecfg(&[("input/ui_accept", frame)]);
    let s = ecfg::parse_project_binary(&bytes, 4);
    assert_eq!(s.class, "parsed");
    match s.get("input/ui_accept") {
        Some(CfgValue::Object { class, properties }) => {
            assert_eq!(class, "InputEventKey");
            assert_eq!(properties, &vec![("device".to_string(), CfgValue::Int(0))]);
        }
        other => panic!("expected object value, got {other:?}"),
    }
}

#[test]
fn ecfg_truncated_is_partial_not_panic() {
    let bytes = g4_project_binary("Synthetic", "res://main.tscn");
    let cut = &bytes[..bytes.len() - 3];
    let s = ecfg::parse_project_binary(cut, 4);
    assert_ne!(s.class, "parsed");
}

// ---------- UID ----------

#[test]
fn uid_codec_corpus_pairs() {
    // Pairs cross-checked between .import files and uid_cache.bin
    // during the G-T16 census.
    assert_eq!(
        ecfg::uid_text_to_id("dl01c2652l514").unwrap(),
        7984532455767894161
    );
    assert_eq!(ecfg::uid_id_to_text(7984532455767894161), "dl01c2652l514");
    for bad in ["z", "9", "uid://zz"] {
        assert!(ecfg::uid_text_to_id(bad).is_err(), "{bad}");
    }
}

#[test]
fn uid_cache_exact_walk() {
    let mut bytes = Vec::new();
    w32(&mut bytes, 2);
    w64(&mut bytes, 12345);
    let p = "res://a.tscn";
    w32(&mut bytes, p.len() as u32);
    bytes.extend_from_slice(p.as_bytes());
    w64(&mut bytes, 6789);
    let p2 = "res://b.gd";
    w32(&mut bytes, p2.len() as u32);
    bytes.extend_from_slice(p2.as_bytes());
    let entries = ecfg::parse_uid_cache(&bytes).unwrap();
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0], (12345, "res://a.tscn".to_string()));
    let mut trailed = bytes.clone();
    trailed.push(0);
    assert!(ecfg::parse_uid_cache(&trailed).is_err());
}

// ---------- RSRC ----------

fn unicode_string(b: &mut Vec<u8>, s: &str) {
    w32(b, (s.len() + 1) as u32);
    b.extend_from_slice(s.as_bytes());
    b.push(0);
}

fn build_rsrc_fixture() -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(b"RSRC");
    w32(&mut out, 0); // little-endian
    w32(&mut out, 0); // real32
    w32(&mut out, 4); // engine major
    w32(&mut out, 3); // engine minor
    w32(&mut out, 6); // format
    unicode_string(&mut out, "Animation");
    w64(&mut out, 0); // importmd offset
    w32(&mut out, 0); // flags
    w64(&mut out, 0); // uid
    for _ in 0..11 {
        w32(&mut out, 0);
    }
    w32(&mut out, 1); // string table: one entry
    unicode_string(&mut out, "length");
    w32(&mut out, 0); // ext count
    w32(&mut out, 1); // int count
    unicode_string(&mut out, "res://fixture.res::1");
    let body_at = out.len() + 8; // after the offset u64 itself
    w64(&mut out, body_at as u64);
    assert_eq!(out.len(), body_at);
    unicode_string(&mut out, "Animation");
    w32(&mut out, 1); // one property
    w32(&mut out, 0); // name = string table index 0
    w32(&mut out, 3); // Variant INT (i32)
    w32(&mut out, 7);
    out
}

#[test]
fn rsrc_fixture_decodes() {
    let bytes = build_rsrc_fixture();
    let doc = rsrc::parse(&bytes).unwrap();
    assert_eq!(doc.resource_type, "Animation");
    assert_eq!(doc.resources.len(), 1);
    assert_eq!(doc.resources[0].class, "Animation");
    assert_eq!(doc.resources[0].get("length"), Some(&Variant::Int(7)));
}

#[test]
fn rsrc_rscc_refused_by_name() {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(b"RSCC");
    w64(&mut bytes, 100); // original length
    w32(&mut bytes, 1); // mode
    let err = rsrc::parse(&bytes).unwrap_err();
    assert!(err.contains("RSCC"), "{err}");
}

#[test]
fn rsrc_truncated_errors_not_panics() {
    let bytes = build_rsrc_fixture();
    assert!(rsrc::parse(&bytes[..30]).is_err());
    assert!(rsrc::parse(b"XXXX....").is_err());
    assert!(rsrc::parse(b"").is_err());
}

// ---------- PackedScene _bundled ----------

fn bundled_dict(nodes: Vec<i32>, conns: Vec<i32>, node_count: i32, conn_count: i32) -> Variant {
    Variant::Dict(vec![
        (
            Variant::Str("names".into()),
            Variant::PackedStrings(vec![
                "Root".into(),
                "Node2D".into(),
                "Kid".into(),
                "Sprite2D".into(),
                "timeout".into(),
                "_on_t".into(),
                "position".into(),
            ]),
        ),
        (
            Variant::Str("variants".into()),
            Variant::Array(vec![Variant::Vector2([3.0, 4.0])]),
        ),
        (
            Variant::Str("node_count".into()),
            Variant::Int(node_count.into()),
        ),
        (Variant::Str("nodes".into()), Variant::PackedI32(nodes)),
        (
            Variant::Str("conn_count".into()),
            Variant::Int(conn_count.into()),
        ),
        (Variant::Str("conns".into()), Variant::PackedI32(conns)),
        (
            Variant::Str("node_paths".into()),
            Variant::PackedStrings(vec![]),
        ),
        (
            Variant::Str("editable_instances".into()),
            Variant::Array(vec![]),
        ),
        (Variant::Str("version".into()), Variant::Int(3)),
    ])
}

#[test]
fn packed_scene_bundled_decodes() {
    // Root (Node2D) + Kid (Sprite2D, position = variants[0]);
    // one connection Kid.timeout -> Root._on_t.
    let nodes = vec![
        -1, -1, 1, 0, -1, 0, 0, // root
        0, 0, 3, 2, -1, 1, 6, 0, 0, // kid: 1 prop (position, variant 0), 0 groups
    ];
    let conns = vec![1, 0, 4, 5, 0, 0, 0];
    let doc = bundled_dict(nodes, conns, 2, 1);
    let sc = scene::from_bundled(&doc, vec![], vec![], "res://fixture.scn").unwrap();
    assert_eq!(sc.root.name, "Root");
    assert_eq!(sc.root.class.as_deref(), Some("Node2D"));
    assert_eq!(sc.root.children.len(), 1);
    let kid = &sc.root.children[0];
    assert_eq!(kid.name, "Kid");
    assert_eq!(kid.get("position"), Some(&Variant::Vector2([3.0, 4.0])));
    assert_eq!(sc.connections.len(), 1);
    let c = &sc.connections[0];
    assert_eq!(c.from_path, "Kid");
    assert_eq!(c.to_path, ".");
    assert_eq!(c.signal, "timeout");
    assert_eq!(c.method, "_on_t");
}

#[test]
fn packed_scene_stream_desync_refused() {
    let nodes = vec![-1, -1, 1, 0, -1, 0]; // one int short
    let doc = bundled_dict(nodes, vec![], 2, 0);
    assert!(scene::from_bundled(&doc, vec![], vec![], "res://bad.scn").is_err());
    // node_count beyond the stream
    let doc2 = bundled_dict(vec![-1, -1, 1, 0, -1, 0, 0], vec![], 5, 0);
    assert!(scene::from_bundled(&doc2, vec![], vec![], "res://bad.scn").is_err());
}

// ---------- tscn ----------

#[test]
fn tscn_detached_records_kept_not_failed() {
    // The Leaf record's parent path passes through the instanced
    // Inner placeholder into its interior (Inner/Panel exists
    // only inside interior.tscn), so the record is detached —
    // kept for post-expansion resolution, not a parse failure.
    let text = r#"[gd_scene load_steps=2 format=2]

[ext_resource path="res://interior.tscn" type="PackedScene" id=1]

[node name="Root" type="Node"]

[node name="Inner" parent="." instance=ExtResource( 1 )]

[node name="Leaf" parent="Inner/Panel"]
text = "overridden"
"#;
    let sc = godot_player::tscn::parse(text, "res://main.tscn").unwrap();
    assert_eq!(sc.detached.len(), 1);
    assert_eq!(sc.detached[0].parent_path, "Inner/Panel");
    assert_eq!(sc.detached[0].node.name, "Leaf");
}

// ---------- play (synthetic titles) ----------

fn title_pack(files: &[(&str, &[u8])]) -> Vec<u8> {
    build_pack(2, [4, 3, 0], files)
}

#[test]
fn play_timer_title_checkpoints_and_is_deterministic() {
    let pb = g4_project_binary("Synthetic", "res://main.tscn");
    let scene_text = r#"[gd_scene load_steps=1 format=3]

[node name="Root" type="Node"]

[node name="T" type="Timer" parent="."]
wait_time = 0.05
autostart = true
"#;
    let pack = title_pack(&[
        ("project.binary", &pb),
        ("main.tscn", scene_text.as_bytes()),
    ]);
    let hosts = vec![("synthetic.pck".to_string(), pack)];
    let out = play::play(hosts.clone(), 3600).unwrap();
    assert_eq!(out.main_scene, "res://main.tscn");
    assert_eq!(out.project_name.as_deref(), Some("Synthetic"));
    assert_eq!(out.node_count, 2);
    // wait_time 0.05 at 60 Hz: three accumulated DT steps land
    // at 0.049999999999999996 in f64, a hair under the threshold,
    // so the timeout fires on frame 4. The accumulation is the
    // mechanism (the engine accumulates the same way); the value
    // is pinned, not rounded away.
    assert_eq!(out.checkpoint_frame, 4);
    assert!(
        out.trace.iter().any(|l| l.contains("timeout")),
        "{:?}",
        out.trace
    );
    let out2 = play::play(hosts, 3600).unwrap();
    assert_eq!(out.state_hash, out2.state_hash);
}

#[test]
fn play_animation_title_applies_tracks_and_finishes() {
    let pb = g4_project_binary("Synthetic", "res://main.tscn");
    let scene_text = r#"[gd_scene load_steps=2 format=2]

[sub_resource type="Animation" id=1]
length = 0.05
tracks/0/type = "value"
tracks/0/path = NodePath("Box:position")
tracks/0/interp = 1
tracks/0/keys = {
"times": PoolRealArray( 0, 0.05 ),
"transitions": PoolRealArray( 1, 1 ),
"update": 0,
"values": [ Vector2( 0, 0 ), Vector2( 10, 0 ) ]
}

[node name="Root" type="Node"]

[node name="Box" type="Node2D" parent="."]

[node name="P" type="AnimationPlayer" parent="."]
autoplay = "anim"
anims/anim = SubResource( 1 )
"#;
    let pack = title_pack(&[
        ("project.binary", &pb),
        ("main.tscn", scene_text.as_bytes()),
    ]);
    let out = play::play(vec![("synthetic.pck".to_string(), pack)], 3600).unwrap();
    assert_eq!(out.checkpoint_frame, 3);
    assert!(
        out.trace.iter().any(|l| l.contains("anim_finished")),
        "{:?}",
        out.trace
    );
    assert!(
        out.trace.iter().any(|l| l.contains("set Box:position")),
        "{:?}",
        out.trace
    );
}

#[test]
fn play_detached_override_and_addition_resolve() {
    let pb = g4_project_binary("Synthetic", "res://main.tscn");
    let interior = r#"[gd_scene load_steps=1 format=2]

[node name="Inner" type="Node2D"]

[node name="Panel" type="Panel" parent="."]

[node name="Leaf" type="Label" parent="Panel"]
text = "inner"
"#;
    let with_edits = r#"[gd_scene load_steps=2 format=2]

[ext_resource path="res://interior.tscn" type="PackedScene" id=1]

[node name="Root" type="Node"]

[node name="Inner" parent="." instance=ExtResource( 1 )]

[node name="Leaf" parent="Inner/Panel"]
text = "overridden"

[node name="Extra" type="Label" parent="Inner/Panel"]
text = "added"
"#;
    let without_edits = r#"[gd_scene load_steps=2 format=2]

[ext_resource path="res://interior.tscn" type="PackedScene" id=1]

[node name="Root" type="Node"]

[node name="Inner" parent="." instance=ExtResource( 1 )]
"#;
    let mk = |main: &str| {
        title_pack(&[
            ("project.binary", &pb),
            ("interior.tscn", interior.as_bytes()),
            ("main.tscn", main.as_bytes()),
        ])
    };
    let edited = play::play(vec![("t.pck".to_string(), mk(with_edits))], 60).unwrap();
    let plain = play::play(vec![("t.pck".to_string(), mk(without_edits))], 60).unwrap();
    // Root + Inner + Panel + Leaf + Extra vs Root + Inner +
    // Panel + Leaf.
    assert_eq!(edited.node_count, 5);
    assert_eq!(plain.node_count, 4);
    // The override changed a property value, so the state hash
    // (which covers the property snapshot) must differ.
    assert_ne!(edited.state_hash, plain.state_hash);
}

#[test]
fn play_refuses_title_without_project_binary() {
    let pack = title_pack(&[("main.tscn", b"[gd_scene format=3]\n")]);
    let err = play::play(vec![("t.pck".to_string(), pack)], 60).unwrap_err();
    assert!(err.contains("project.binary"), "{err}");
}
