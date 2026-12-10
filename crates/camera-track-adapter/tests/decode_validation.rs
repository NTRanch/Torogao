//! Validation tests: genuine-shape fixtures decode to exactly
//! the values they state, and the emitted clip carries the
//! independently computed ground truth (tests/gen_fixtures.py).

use camera_track_adapter::dialect::decode_auto;
use camera_track_adapter::djson::{Value, parse};
use camera_track_adapter::emit::{Rate, emit};

fn fixture(name: &str) -> String {
    let path = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {path}: {e}"))
}

fn approx(a: f64, b: f64, tol: f64) -> bool {
    (a - b).abs() <= tol
}

#[test]
fn specimen_frames_decode_verbatim() {
    let track = decode_auto(&fixture("specimen_frames.py"), "specimen_frames")
        .expect("the specimen fixture decodes");
    assert_eq!(track.dialect, "voodoo");
    assert_eq!(track.frames.len(), 2);
    assert_eq!(track.frames[0].frame, 0);
    assert_eq!(track.frames[1].frame, 1);
    assert!(approx(track.frames[0].lens, 42.927190, 1e-12));
    assert!(approx(track.frames[1].lens, 42.927190, 1e-12));
    // The verbatim matrices from the 2010 specimen.
    assert_eq!(
        track.frames[0].matrix_rows[3],
        [0.268443, -0.906921, -0.898772, 1.0]
    );
    assert_eq!(
        track.frames[1].matrix_rows[3],
        [0.078954, -0.888576, -0.821536, 1.0]
    );
    assert!(approx(track.frames[0].matrix_rows[0][0], 0.999458, 1e-12));
    // Helper: euler x is the exporter's -3.141593/2 expression.
    // The truncated pi literal is the exporter's own, not an
    // approximation of the constant — hence the allow.
    let helper = track.helper.expect("helper present");
    #[allow(clippy::approx_constant)]
    let exporter_pi = 3.141593_f64;
    assert!(approx(helper.rotation_euler[0], -exporter_pi / 2.0, 1e-12));
    assert_eq!(helper.scale, [0.2, 0.2, 0.2]);
    // Statics.
    assert!(approx(track.statics.lens, 35.0, 1e-12));
    assert!(approx(track.statics.clip_start, 0.1, 1e-12));
    assert!(approx(track.statics.clip_end, 1000.0, 1e-12));
    // Cloud: 3 appended vertices, parsed and hashed.
    assert!(track.cloud.present);
    assert!(track.cloud.parsed);
    assert_eq!(track.cloud.vertices.len(), 3);
    assert_eq!(track.cloud.vertices[1], [-0.5, 0.25, 1.0]);
    assert_eq!(track.cloud.sha256.len(), 64);
    // The non-carried prologue fields are named in the notes.
    assert!(
        track
            .header_notes
            .iter()
            .any(|n| n.contains("dof_distance")),
        "dof_distance must be named as not carried: {:?}",
        track.header_notes
    );
}

#[test]
fn synthetic_track_matches_independent_ground_truth() {
    let track = decode_auto(&fixture("track_synthetic.py"), "track_synthetic")
        .expect("the synthetic fixture decodes");
    let truth = parse(&fixture("track_synthetic.truth.json")).expect("truth parses");
    let (doc, report) = emit(&track, Rate { num: 24, den: 1 }).expect("emits");
    assert_eq!(report.frames, 5);
    assert_eq!(report.channels, 8);
    assert!(
        report.max_reconstruction_error < 1e-5,
        "reconstruction error {}",
        report.max_reconstruction_error
    );

    let channels = match doc.get("channels") {
        Some(Value::Arr(c)) => c.clone(),
        _ => panic!("no channels"),
    };
    let channel = |kind: &str, name: &str, property: &str| -> Vec<Value> {
        for c in &channels {
            let t = c.get("target").expect("target");
            let g = |k: &str| match t.get(k) {
                Some(Value::Str(s)) => s.clone(),
                _ => String::new(),
            };
            if g("kind") == kind && g("name") == name && g("property") == property {
                return match c.get("keys") {
                    Some(Value::Arr(keys)) => keys.clone(),
                    _ => panic!("no keys"),
                };
            }
        }
        panic!("channel {kind}/{name}/{property} missing");
    };
    let key_value = |keys: &[Value], i: usize| -> Vec<f64> {
        match keys[i].get("value") {
            Some(Value::Arr(items)) => items.iter().map(|v| v.as_f64().unwrap()).collect(),
            Some(v) => vec![v.as_f64().unwrap()],
            None => panic!("key {i} has no value"),
        }
    };

    let truth_frames = match truth.get("frames") {
        Some(Value::Arr(f)) => f.clone(),
        _ => panic!("no truth frames"),
    };
    let t_keys = channel("joint", "camera", "translation");
    let r_keys = channel("joint", "camera", "rotation");
    let lens_keys = channel("parameter", "lens", "value");
    assert_eq!(t_keys.len(), 5);
    for (i, tf) in truth_frames.iter().enumerate() {
        let want_t = match tf.get("translation") {
            Some(Value::Arr(items)) => items
                .iter()
                .map(|v| v.as_f64().unwrap())
                .collect::<Vec<_>>(),
            _ => panic!("truth translation"),
        };
        let got_t = key_value(&t_keys, i);
        for j in 0..3 {
            assert!(
                approx(got_t[j], want_t[j], 2e-6),
                "frame {i} translation[{j}]: got {} want {}",
                got_t[j],
                want_t[j]
            );
        }
        let want_q = match tf.get("rotation_xyzw") {
            Some(Value::Arr(items)) => items
                .iter()
                .map(|v| v.as_f64().unwrap())
                .collect::<Vec<_>>(),
            _ => panic!("truth rotation"),
        };
        let got_q = key_value(&r_keys, i);
        // Quaternion double cover: compare up to sign via |dot|.
        let dot: f64 = (0..4).map(|j| got_q[j] * want_q[j]).sum();
        assert!(
            dot.abs() > 1.0 - 1e-5,
            "frame {i} quaternion dot {} (got {:?} want {:?})",
            dot,
            got_q,
            want_q
        );
        let want_lens = tf.get("lens").and_then(|v| v.as_f64()).unwrap();
        let got_lens = key_value(&lens_keys, i);
        assert!(approx(got_lens[0], want_lens, 2e-6), "frame {i} lens");
    }

    // Statics ride as single step keys.
    let shift = channel("parameter", "shift_x", "value");
    assert_eq!(shift.len(), 1);
    assert!(approx(key_value(&shift, 0)[0], 0.01, 1e-12));
    // Format invariants: final keys are step; range and rate set.
    for keys in [&t_keys, &r_keys, &lens_keys] {
        let last = keys.last().unwrap();
        match last.get("interp") {
            Some(Value::Str(s)) => assert_eq!(s, "step"),
            _ => panic!("final key interp"),
        }
    }
    match doc.get("format") {
        Some(Value::Str(s)) => assert_eq!(s, "torogao-motion-clip/2"),
        _ => panic!("format"),
    }
    match doc.get("freeze").and_then(|f| f.get("sha256")) {
        Some(Value::Str(s)) => assert_eq!(s, &report.freeze_sha256),
        _ => panic!("freeze"),
    }
}
