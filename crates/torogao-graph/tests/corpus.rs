//! The golden-corpus battery: manifest validation
//! (including the adversarial refusals), the coverage
//! rule's teeth at unit scale, image statistics against
//! hand-computed ground truth, band derivation
//! arithmetic, and the date conversion. GPU rendering is
//! exercised by the gate's own proof runs, not here —
//! these tests pin the logic the proof runs rest on.

use std::path::{Path, PathBuf};

use torogao_graph::Graph;
use torogao_graph::corpus::{
    ChannelStats, CorpusEntry, CorpusManifest, ReferenceKind, civil_from_days, coverage_drift,
    coverage_missing, derive_bands, graph_classes, graph_seed, image_stats, stats_violations,
};
use torogao_graph::exec::IMPLEMENTED_CLASSES;

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "torogao-graph-corpus-test-{}-{tag}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

fn unpinned(name: &str, covers: &[&str]) -> CorpusEntry {
    CorpusEntry {
        name: name.to_string(),
        graph: "graphs/g.json".to_string(),
        graph_sha256: "0".repeat(64),
        seed: 1,
        output_file: "g_00001_.png".to_string(),
        covers: covers.iter().map(|s| s.to_string()).collect(),
        reference_kind: ReferenceKind::Unpinned,
        output_sha256: None,
        repeat_runs: None,
        identical_runs: None,
        pinned_reason: None,
        pinned_date: None,
        stats: None,
    }
}

fn manifest(entries: Vec<CorpusEntry>) -> CorpusManifest {
    CorpusManifest {
        version: 1,
        pinned_device: "test".to_string(),
        entry: entries,
    }
}

fn write_manifest(dir: &Path, text: &str) {
    std::fs::write(dir.join("corpus.toml"), text).expect("write manifest");
}

#[test]
fn manifest_roundtrip_through_toml() {
    let dir = temp_dir("roundtrip");
    let mut sha_entry = unpinned("sha", &["KSampler"]);
    sha_entry.reference_kind = ReferenceKind::Sha256;
    sha_entry.output_sha256 = Some("a".repeat(64));
    sha_entry.repeat_runs = Some(4);
    sha_entry.identical_runs = Some(4);
    let mut band_entry = unpinned("band", &["VAEDecode"]);
    band_entry.reference_kind = ReferenceKind::StatsBand;
    band_entry.repeat_runs = Some(3);
    band_entry.identical_runs = Some(1);
    let band = torogao_graph::corpus::ChannelBand {
        mean_lo: 1.5,
        mean_hi: 4.5,
        std_lo: 0.25,
        std_hi: 0.75,
        measured_mean_min: 2.5,
        measured_mean_max: 3.5,
        measured_std_min: 0.4,
        measured_std_max: 0.6,
    };
    band_entry.stats = Some(torogao_graph::corpus::BandSet {
        r: band.clone(),
        g: band.clone(),
        b: band,
    });
    let m = manifest(vec![
        sha_entry,
        band_entry,
        unpinned("plain", &["SaveImage"]),
    ]);
    m.save(&dir).expect("save manifest");
    let loaded = CorpusManifest::load(&dir).expect("load manifest");
    assert_eq!(loaded.entry.len(), 3);
    assert_eq!(loaded.entry[0].reference_kind, ReferenceKind::Sha256);
    assert_eq!(
        loaded.entry[0].output_sha256.as_deref(),
        Some("a".repeat(64).as_str())
    );
    assert_eq!(loaded.entry[1].reference_kind, ReferenceKind::StatsBand);
    let stats = loaded.entry[1]
        .stats
        .as_ref()
        .expect("bands survive the roundtrip");
    assert_eq!(stats.g.measured_mean_max, 3.5);
    assert_eq!(loaded.entry[2].reference_kind, ReferenceKind::Unpinned);
}

#[test]
fn manifest_refuses_a_hash_pin_without_its_evidence() {
    let dir = temp_dir("pin-evidence");
    // A sha256 pin whose runs were not all identical is
    // a contradiction: the measurement rule would have
    // pinned bands instead.
    write_manifest(
        &dir,
        r#"
version = 1
pinned_device = "test"

[[entry]]
name = "bad"
graph = "graphs/g.json"
graph_sha256 = "0000000000000000000000000000000000000000000000000000000000000000"
seed = 1
output_file = "g_00001_.png"
covers = ["KSampler"]
reference_kind = "sha256"
output_sha256 = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
repeat_runs = 4
identical_runs = 3
"#,
    );
    let err = CorpusManifest::load(&dir).expect_err("contradictory pin must refuse");
    assert!(err.to_string().contains("identical"), "{err}");
}

#[test]
fn manifest_refuses_duplicate_names_and_escaping_paths() {
    let dir = temp_dir("dup-names");
    let mut text = String::from("version = 1\npinned_device = \"test\"\n");
    for _ in 0..2 {
        text.push_str(
            "\n[[entry]]\nname = \"same\"\ngraph = \"graphs/g.json\"\n\
             graph_sha256 = \"0000000000000000000000000000000000000000000000000000000000000000\"\n\
             seed = 1\noutput_file = \"g_00001_.png\"\nreference_kind = \"unpinned\"\n",
        );
    }
    write_manifest(&dir, &text);
    let err = CorpusManifest::load(&dir).expect_err("duplicate names must refuse");
    assert!(err.to_string().contains("duplicated"), "{err}");

    let dir = temp_dir("escape-path");
    write_manifest(
        &dir,
        "version = 1\npinned_device = \"test\"\n\n[[entry]]\nname = \"esc\"\n\
         graph = \"../outside.json\"\n\
         graph_sha256 = \"0000000000000000000000000000000000000000000000000000000000000000\"\n\
         seed = 1\noutput_file = \"g_00001_.png\"\nreference_kind = \"unpinned\"\n",
    );
    let err = CorpusManifest::load(&dir).expect_err("escaping path must refuse");
    assert!(err.to_string().contains("escapes"), "{err}");
}

#[test]
fn coverage_names_every_uncovered_class() {
    // An empty corpus covers nothing: every implemented
    // class is missing, by name, in registry order.
    let m = manifest(vec![]);
    assert_eq!(
        coverage_missing(&m),
        IMPLEMENTED_CLASSES
            .iter()
            .map(|s| s.to_string())
            .collect::<Vec<_>>()
    );
    // Full coverage leaves no gap.
    let m = manifest(vec![unpinned("all", &IMPLEMENTED_CLASSES)]);
    assert!(coverage_missing(&m).is_empty());
    assert!(coverage_drift(&m).is_empty());
    // A class the tree does not implement is drift.
    let m = manifest(vec![unpinned("ghost", &["FrobnicateNode"])]);
    assert_eq!(
        coverage_drift(&m),
        vec![("ghost".to_string(), "FrobnicateNode".to_string())]
    );
}

#[test]
fn graph_classes_and_seed_come_from_the_document() {
    let text = include_str!("fixtures/wai-manga-panel.json");
    let graph = Graph::parse(text).expect("graph parses");
    assert_eq!(
        graph_classes(&graph),
        vec![
            "CLIPTextEncode",
            "CheckpointLoaderSimple",
            "EmptyLatentImage",
            "KSampler",
            "SaveImage",
            "VAEDecode",
        ]
    );
    assert_eq!(graph_seed(&graph), Some(2026112802));
}

#[test]
fn image_stats_match_hand_computed_truth() {
    let dir = temp_dir("stats");
    // 2x1 image: pixels (0, 10, 20) and (100, 110, 120).
    // Means are (50, 60, 70); population stds are all 50.
    let mut img = image::RgbImage::new(2, 1);
    img.put_pixel(0, 0, image::Rgb([0, 10, 20]));
    img.put_pixel(1, 0, image::Rgb([100, 110, 120]));
    let path = dir.join("known.png");
    img.save(&path).expect("write png");
    let stats = image_stats(&path).expect("stats");
    assert_eq!(stats.pixels, 2);
    for c in 0..3 {
        let want_mean = 50.0 + 10.0 * c as f64;
        assert!((stats.mean[c] - want_mean).abs() < 1e-9, "mean channel {c}");
        assert!((stats.std[c] - 50.0).abs() < 1e-9, "std channel {c}");
    }
}

#[test]
fn bands_are_the_measured_range_widened_by_itself() {
    let measured = vec![
        ChannelStats {
            mean: [10.0, 20.0, 30.0],
            std: [5.0, 6.0, 7.0],
            pixels: 4,
        },
        ChannelStats {
            mean: [12.0, 20.0, 33.0],
            std: [5.5, 6.0, 9.0],
            pixels: 4,
        },
    ];
    let bands = derive_bands(&measured);
    // Red mean: observed [10, 12], width 2 -> band [8, 14].
    assert_eq!((bands.r.mean_lo, bands.r.mean_hi), (8.0, 14.0));
    // Green mean never varied: width 0 -> the band is the point.
    assert_eq!((bands.g.mean_lo, bands.g.mean_hi), (20.0, 20.0));
    // Blue std: observed [7, 9], width 2 -> band [5, 11].
    assert_eq!((bands.b.std_lo, bands.b.std_hi), (5.0, 11.0));
    assert_eq!(bands.r.measured_mean_min, 10.0);
    assert_eq!(bands.r.measured_mean_max, 12.0);
    // A measurement at the observed centre is within;
    // one past the widened edge is named.
    let inside = ChannelStats {
        mean: [11.0, 20.0, 31.0],
        std: [5.2, 6.0, 8.0],
        pixels: 4,
    };
    assert!(stats_violations(&inside, &bands).is_empty());
    let outside = ChannelStats {
        mean: [15.0, 20.0, 31.0],
        std: [5.2, 6.0, 8.0],
        pixels: 4,
    };
    let violations = stats_violations(&outside, &bands);
    assert_eq!(violations.len(), 1);
    assert!(violations[0].contains("channel r mean"), "{violations:?}");
}

#[test]
fn civil_dates_match_known_days() {
    assert_eq!(civil_from_days(0), (1970, 1, 1));
    assert_eq!(civil_from_days(10_957), (2000, 1, 1));
    assert_eq!(civil_from_days(20_800), (2026, 12, 13));
    // Leap day: 2024-02-29 is day 19782.
    assert_eq!(civil_from_days(19_782), (2024, 2, 29));
}
