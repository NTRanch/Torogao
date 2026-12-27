//! A10 provenance machinery (Owner ruling 2026-12-26,
//! closing-grill item 2, option 3): the retopo transfer
//! records per-vertex provenance (`MeshDoc::donors`);
//! the A10.1 leak leg in provenance form decomposes
//! the positional reading into source-carried and
//! transfer-introduced; planted controls prove the leg
//! both ways — a planted transfer smear is caught at
//! its planted value, and planted source displacement
//! is attributed to the source, never to the transfer.

use torogao_phase3::bench::{leak_decomposition, run_head_sculpt, run_retopo};
use torogao_phase3::core::{Command, MeshStack};
use torogao_phase3::doc::{MeshDoc, NO_DONOR, SkinWeight};
use torogao_phase3::retopo;

const HEAD_BONE: u32 = 1;
const LINE: f32 = -0.55;

fn head_mass(doc: &MeshDoc, v: usize) -> f32 {
    doc.weights[v]
        .iter()
        .filter(|w| w.bone == HEAD_BONE)
        .map(|w| w.weight)
        .sum()
}

/// The gate-(b) chain of record, with the source
/// captured before the retopo replaces the stack.
fn gate_chain() -> (MeshDoc, MeshDoc) {
    let (mut stack, _head) = run_head_sculpt().unwrap();
    let source = stack.level_document(2).unwrap().clone();
    let (out, _report) = run_retopo(&mut stack).unwrap();
    (source, out)
}

/// (c) The sculpted gate-(b) source of record:
/// transfer-introduced reads exactly 0.0, the whole
/// positional reading is source-carried, and the
/// output's paint is the faithful transfer's —
/// verbatim donor weights at every vertex (the mass
/// census: nothing stripped, nothing added).
#[test]
#[allow(clippy::excessive_precision)] // the literal is the pinned artefact's value
fn gate_chain_leak_is_wholly_source_carried() {
    let (mut stack, _head) = run_head_sculpt().unwrap();
    let source = stack.level_document(2).unwrap().clone();
    let (out, report) = run_retopo(&mut stack).unwrap();

    // The positional reading is the pinned artefact's.
    // (Regenerated 2026-12-26: the relax donor-carry
    // cure moved it 0.011662522330880165 -> 0.011544575.
    // The chain's paint is the same transfer with the
    // correspondence carried through relax instead of
    // re-derived per iteration; the transfer-introduced
    // reading below still stands at exactly 0.0.)
    assert_eq!(report.a10_leak_fraction, 0.011544575f32);
    // The bar in provenance form: the transfer
    // introduced nothing.
    assert_eq!(report.a10_leak_transfer_introduced, 0.0);
    // Every fraction of the reading is source-carried.
    assert_eq!(report.a10_leak_source_carried, report.a10_leak_fraction);
    // The source's own reading, for reference.
    let decomp = leak_decomposition(&out, &source, HEAD_BONE, LINE);
    assert!((decomp.source_reading - 0.00933829).abs() < 1e-6);
    // The donor-position split matches the
    // investigation's census (class B 22.2713 mass,
    // class A 4.9543 mass, of 27.2256 below the line).
    assert!((decomp.carried_donor_below - 0.009541).abs() < 2e-4);
    assert!((decomp.carried_donor_above - 0.002122).abs() < 2e-4);
    assert!(
        (decomp.carried_donor_below + decomp.carried_donor_above - decomp.source_carried).abs()
            < 1e-6
    );

    // Provenance is complete on the committed
    // artefact, and the paint is verbatim: every
    // output vertex carries exactly its donor's
    // weight list.
    assert_eq!(out.donors.len(), out.positions.len());
    for (v, w) in out.weights.iter().enumerate() {
        let d = out.donors[v];
        assert_ne!(d, NO_DONOR, "vertex {v} has no recorded donor");
        assert!((d as usize) < source.positions.len());
        assert_eq!(
            w,
            &source.weights[d as usize],
            "vertex {v}'s weights are not its donor's"
        );
    }
}

/// (a) Planted transfer leak: a rule variant that
/// smears Head paint onto below-line vertices whose
/// donors are clean (the donors supply none of it).
/// The provenance leg catches the smear at its
/// planted value as transfer-introduced, while the
/// carried mass is untouched.
#[test]
fn planted_transfer_smear_is_caught_at_its_planted_value() {
    let (source, out) = gate_chain();
    let base = leak_decomposition(&out, &source, HEAD_BONE, LINE);
    assert_eq!(base.transfer_introduced, 0.0);

    // The plant: the first 10 below-line output
    // vertices (index order) whose donors carry no
    // Head weight get +0.25 Head weight their donors
    // do not supply.
    let eps = 0.25f32;
    let mut smeared = out.clone();
    let mut planted = 0usize;
    for v in 0..smeared.positions.len() {
        if planted >= 10 {
            break;
        }
        if smeared.positions[v][1] >= LINE {
            continue;
        }
        let d = smeared.donors[v];
        if d == NO_DONOR || head_mass(&source, d as usize) != 0.0 {
            continue;
        }
        match smeared.weights[v].iter_mut().find(|w| w.bone == HEAD_BONE) {
            Some(w) => w.weight += eps,
            None => smeared.weights[v].push(SkinWeight {
                bone: HEAD_BONE,
                weight: eps,
            }),
        }
        planted += 1;
    }
    assert_eq!(planted, 10, "the plant needs 10 clean-donor vertices");

    // The expectation, computed independently of the
    // instrument: the planted mass over the smeared
    // document's total Head mass.
    let total_after: f32 = (0..smeared.positions.len())
        .map(|v| head_mass(&smeared, v))
        .sum();
    let expected = eps * planted as f32 / total_after;

    let decomp = leak_decomposition(&smeared, &source, HEAD_BONE, LINE);
    assert!(
        (decomp.transfer_introduced - expected).abs() < 1e-6,
        "introduced {} vs planted {}",
        decomp.transfer_introduced,
        expected
    );
    // The decomposition stays an identity on the
    // planted document, and the carried mass (not
    // fraction) is the honest run's.
    assert!(
        (decomp.source_carried + decomp.transfer_introduced - decomp.positional).abs() < 1e-6
    );
    let carried_mass = decomp.source_carried * total_after;
    let base_total: f32 = (0..out.positions.len()).map(|v| head_mass(&out, v)).sum();
    let base_carried_mass = base.source_carried * base_total;
    assert!((carried_mass - base_carried_mass).abs() < 1e-3);
}

/// (b) Planted source displacement: painted source
/// vertices are moved below the line (positions only;
/// weights and the transfer rule untouched). The
/// source's own reading rises — the plant took — and
/// the leg attributes the output's whole reading to
/// the source: transfer-introduced stays 0.0.
#[test]
fn planted_source_displacement_is_attributed_to_the_source() {
    let (stack, _head) = run_head_sculpt().unwrap();
    let mut source = stack.level_document(2).unwrap().clone();
    let honest = leak_decomposition(&source, &source, HEAD_BONE, LINE);
    assert!((honest.source_reading - 0.00933829).abs() < 1e-6);

    // Displace every painted source vertex in a
    // thin ring band just above the line down by
    // 0.25: Head material the source itself now holds
    // below the line, before any transfer runs.
    let mut displaced = 0usize;
    for v in 0..source.positions.len() {
        let y = source.positions[v][1];
        if (-0.42..=-0.38).contains(&y) && head_mass(&source, v) > 0.0 {
            source.positions[v][1] -= 0.25;
            displaced += 1;
        }
    }
    assert!(displaced > 100, "the plant displaced {displaced} vertices");
    let planted = leak_decomposition(&source, &source, HEAD_BONE, LINE);
    assert!(
        planted.source_reading > honest.source_reading + 0.001,
        "the plant must raise the source's own reading: {} vs {}",
        planted.source_reading,
        honest.source_reading
    );

    // The unchanged transfer rule over the displaced
    // source (the gate-(b) script at level 0; the
    // displaced document is installed as a fresh
    // stack's base, so its level field is reset —
    // the transfer reads positions, faces and
    // weights only).
    let mut installed = source.clone();
    installed.level = 0;
    let mut stack = MeshStack::new();
    stack.execute(&Command::MeshNew(installed)).unwrap();
    for cmd in [
        Command::RetopoBegin(retopo::Begin {
            source_level: Some(0),
            name: None,
        }),
        Command::RetopoQuadPatch(retopo::QuadPatch {
            cols: 80,
            rows: 45,
            open: false,
        }),
        Command::RetopoRelax(retopo::Relax {
            iterations: 2,
            strength: 1.0,
        }),
        Command::RetopoCommit(retopo::Commit {
            max_verts: None,
            min_quad_ratio: None,
        }),
    ] {
        stack.execute(&cmd).unwrap();
    }
    let out = stack.document().unwrap().clone();
    let decomp = leak_decomposition(&out, &source, HEAD_BONE, LINE);
    assert_eq!(decomp.transfer_introduced, 0.0);
    assert_eq!(decomp.source_carried, decomp.positional);
    assert!(decomp.positional > 0.0, "the displaced paint reaches the output");
    // And it is still verbatim donor paint.
    for (v, w) in out.weights.iter().enumerate() {
        let d = out.donors[v];
        assert_eq!(w, &source.weights[d as usize]);
    }
}

/// Provenance is document data under the seams rule:
/// a donor-free document's bytes and hash are the
/// pre-provenance ones (no `donors` key is emitted),
/// a document with donors hashes differently, and an
/// old payload without the key parses with an empty
/// list.
#[test]
fn donors_stay_out_of_donor_free_payloads() {
    let plain = torogao_phase3::bench::head_cage();
    assert!(plain.donors.is_empty());
    let bytes = plain.canonical_bytes();
    assert!(
        !bytes.windows(8).any(|w| w == "\"donors\"".as_bytes()),
        "a donor-free document emits no donors key"
    );
    let json = serde_json::to_string(&plain).unwrap();
    assert!(!json.contains("\"donors\""));
    let back: MeshDoc = serde_json::from_str(&json).unwrap();
    assert!(back.donors.is_empty());
    assert_eq!(back.hash(), plain.hash());

    let mut carried = plain.clone();
    carried.donors = vec![NO_DONOR; carried.positions.len()];
    assert_ne!(carried.hash(), plain.hash());
    // The incremental digest (the stack's) agrees
    // with the cold definition on a donor-carrying
    // document, through a command that refreshes a
    // later section (seam mark dirties only seams).
    let mut stack = MeshStack::new();
    stack.execute(&Command::MeshNew(carried)).unwrap();
    let face0 = stack.document().unwrap().faces[0].clone();
    stack
        .execute(&Command::UvSeamMark(torogao_phase3::uv::SeamMark {
            edges: vec![[face0[0], face0[1]]],
        }))
        .unwrap();
    assert_eq!(stack.doc_hash(), stack.document().unwrap().hash());
}

/// Subdivision keeps provenance honest: original
/// vertices keep their donors (their weights are
/// carried unchanged); minted vertices record
/// NO_DONOR (their weights are parent averages).
#[test]
fn subdivision_marks_minted_vertices_no_donor() {
    let mut doc = torogao_phase3::bench::head_cage();
    let n0 = doc.positions.len();
    doc.donors = (0..n0 as u32).collect();
    let sub = doc.subdivided().unwrap();
    assert_eq!(sub.donors.len(), sub.positions.len());
    for (v, &d) in sub.donors.iter().enumerate().take(n0) {
        assert_eq!(d, v as u32);
    }
    for &d in &sub.donors[n0..] {
        assert_eq!(d, NO_DONOR);
    }
    // A donor-free document subdivides donor-free.
    let plain = torogao_phase3::bench::head_cage().subdivided().unwrap();
    assert!(plain.donors.is_empty());
}
