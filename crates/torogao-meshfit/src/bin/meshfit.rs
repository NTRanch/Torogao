//! meshfit — the conversion middle's command line.
//!
//! Subcommands:
//! - `intake <file.glb> [variance-note]` — S0 freeze record as
//!   JSON on stdout.
//! - `remesh <donor.glb> --cell-mm 2.4 --out-dir DIR` — the
//!   remesh stage (route C + sheet-split): writes body.glb
//!   (the remeshed body), whole.glb (the whole-donor remesh,
//!   cured), donor-body.glb (the donor's body class) and
//!   sheets.glb (the carried sheet class, one mesh per
//!   component) into DIR, and prints the stage report as JSON
//!   (censuses, sheet preservation, M1/M2 of the body against
//!   the donor's body class, output hashes).
//! - `quadretopo <donor.glb> [--target-faces N] --out
//!   <out.glb>` — the quad retopo stage (Charakuru G2): a
//!   quad-dominant remesh of a generator-density donor at a
//!   face budget (default 100,000), chained after `generate`.
//!   Writes the triangulated GLB (quads split on the
//!   extraction diagonal) and prints the stage report as
//!   JSON (quad fraction, face count, M1/M2 against the
//!   donor, output hash).
//! - `cas-compare <prediction.glb> <reference.glb>` — the
//!   M2-CAS comparison instrument on two GLB files: the CAS
//!   Chamfer readout as JSON (all parts of each file merged).
//!   Comparison only — no gate is judged by this subcommand,
//!   and the readout carries no verdict.
//! - `run --donor D --base B --anchors A.json --plan P.json
//!   [--conformed C] [--m2-reference R] [--units-per-metre 1.0]
//!   [--correspondence <version> [--correspondence-sha256 <sha256>]]
//!   [--twin] --out export.glb --manifest m.json --gates g.json`
//!   — the full S0–S6 pass; writes the export, manifest, and
//!   gate record. Exit code 2 when any gate FAILs (the
//!   artefacts are still written — a failed gate is a record,
//!   not a crash). `--correspondence` names the one-import
//!   correspondence version this run imports through; it is
//!   recorded verbatim in both the manifest and the gates
//!   record (with `--correspondence-sha256` when supplied).
//!   There is no default version: with the flag absent both
//!   records state `correspondence: not-named` explicitly.
//!   The flag is provenance only — it never changes the
//!   export bytes.
//! - `run-target --donor D --rig R --plan P.json
//!   [--conformed C] [--donor-body B] [--registration REG.json]
//!   [--separation S.json] [--ceiling C.json]
//!   [--units-per-metre 1.0]
//!   [--correspondence <version> [--correspondence-sha256 <sha256>]]
//!   [--twin] --out export.glb --manifest m.json --gates g.json`
//!   — the Phase 2 (per-character target-set) pass; same
//!   outputs, exit-code rule, and `--correspondence` provenance
//!   recording as `run`.
//! - `segment --input <glb|obj> --target-parts K
//!   [--sdf-weight f] [--concavity-weight f]
//!   [--min-part-faces n] --out <partmap.json>` — S1
//!   segmentation stage: writes the `partmap/1` document and
//!   prints a human-readable record (mesh identity,
//!   parameters, per-part face counts and mean SDF). The
//!   library surface is `torogao_meshfit::segmentation`
//!   with the same parameters.
//! - `lod <file.glb> [--out-dir DIR] [--atlas-size 1024|2048]`
//!   — automatic LOD chain: writes `<name>_LOD1.glb`,
//!   `<name>_LOD2.glb`, and `<name>_mobile.glb` beside the
//!   output directory and prints the chain report (triangle
//!   counts, provenance error figures, bake material count).
//! - `separate --donor D --rig R --out-dir DIR` — Phase 4
//!   part separation + body-composition registration: writes
//!   the separated part GLBs (donor native space), the
//!   registered full donor, the W-2-seated full donor (the
//!   before/after evidence pair), separation.json,
//!   separation-summary.json, and registration.json.
//! - `ceiling --rig R --donor-body B [--donor D]
//!   [--registration REG.json] --out ceiling.json` — M1-C, the
//!   mandatory pre-conform donor ceiling diagnostic: the donor
//!   body in the rig's frame, read aligned against the rig
//!   body, judged on the ratified screen floors. Writes the
//!   ceiling record either way; exit 2 when refused.
//! - `review-init --anchors A.json --plan P.json --out R.json`
//!   — wrap code-authored S1/S2 inputs in a hash-bound fitting
//!   record (`fitting-record/1`).
//! - `review-show --record R.json [--height H]` — present the
//!   fit in progress: current anchors, dispositions, the
//!   adjustment stack, and (with `--height`) the S2 fit
//!   recomputed against the anchors as they now stand.
//! - `review-adjust --record R.json --command C.json
//!   [--surface hand|code] [--actor NAME] [--at ISO] [--out R2]`
//!   — execute one named review command (data payload, e.g.
//!   `{"command":"set-anchor","joint":"LeftHand","position":[…]}`
//!   on the record's command stack; writes back in place
//!   unless `--out` says otherwise.
//! - `review-undo --record R.json [--out R2]` — undo the most
//!   recent adjustment, restoring the state it replaced.
//! - `review-verify --record R.json` — verify the record's
//!   hash chain end to end; an out-of-record edit refuses by
//!   name.
//! - `review-export --record R.json --anchors-out A.json
//!   --plan-out P.json` — verify, then write the anchor set
//!   and plan documents the pipeline consumes, byte-identical
//!   in shape to the code-authored files.
//! - `frames <dir> --select N` — video route 1 frame census +
//!   selection record as JSON.
//! - `meshroom-probe` — video route 2 install state as JSON.
//! - `generate --trellis2-runner PATH --image PATH
//!   [--trellis2-python PATH] [--cond-fixture P.pt |
//!   --dinov3-dir DIR] --seed-structure N --seed-shape N
//!   --prefix P --out file.glb` — torogao-owned TRELLIS.2
//!   generation through the native runner (trellis2-native/1);
//!   the output is written raw and its S0 freeze record
//!   printed. (`--comfy` is refused with a pointer here: the
//!   ComfyUI transport was retired in the Tier B re-point.)
//! - `genstudio --trellis2-runner PATH --image PATH
//!   [--trellis2-python PATH] [--cond-fixture P.pt |
//!   --dinov3-dir DIR] [--seed-structure N] [--seed-shape N]
//!   [--target-faces N] [--texture-size N] --out file.glb
//!   [--report report.json]` — the estate generation pipeline
//!   (see [`torogao_meshfit::genstudio`]): generate, face
//!   budget, and texture in one run; the `genstudio/1` report
//!   is printed and, with `--report`, also written.
//! - `trellis-intake --glb <file.glb> --record <record.json>
//!   [--runner <trellis2_runner.py>] [--out <intake.json>]`
//!   -- the standalone intake for runner output produced
//!   outside `generate` (a hand run, a banked run): the
//!   (GLB, run record) pair is verified against the pinned
//!   generation definition and the trellis-intake/1
//!   document (definition, provenance, S0 freeze) printed;
//!   with `--out` it is also written there. `--runner`
//!   additionally binds the record's runner hash to that
//!   file. A pair that does not verify is refused by name
//!   and nothing is printed but the refusal.
//! - `derive-anchors --input file.glb --part NAME --out A.json
//!   --derivation-out D.json [--method pivot|centroid]
//!   [--name SET]` — TG-4 anchor derivation from one skinned
//!   part of the input: pivot-grade anchors (blend-product
//!   centroids) by default, the pre-TG-4 skin-weight centroids
//!   under `--method centroid`. Writes the anchor set and its
//!   derivation record.
//! - `retopo <mesh.obj> <strokes.json> <out.obj>` — the
//!   guided-retopo patch fill: prints the output census as
//!   JSON; on a contract violation prints
//!   `REFUSE <CODE>: <detail>` to stderr, exits 2, and
//!   writes no output file.
//! - `unwrap --in in.obj --out out.obj [--work DIR]
//!   [--bin PATH]` — the OptCuts UV unwrap stage: validates the
//!   input (exit 2 on degenerate faces, 3 on non-manifold
//!   input), unwraps per connected component with the vendored
//   binary (`tools/optcuts`), and merges the results; exit 4
//   on partial coverage. Prints the coverage record as JSON.
//! - `ops <boolean <union|cut|intersect> <a.glb> <b.glb>
//   <out.glb> | bevel <width> <segments> <in.glb> <out.glb>
//   [selector-expr] | solidify <thickness> <in.glb>
//   <out.glb> | array <count> <dx> <dy> <dz> <in.glb>
//   <out.glb> | stats <in.glb>>` — the construction ops
//   over GLB files (node world transforms baked, parts
//!   merged). Bevel targets sharp edges (>= 30 degrees) by
//!   default, or the given selector expression. Every
//!   output is B1-certified in the library before it is
//!   written, or the op refuses and no file is written.
//!   `ops stats` prints the welded census and measures as
//!   JSON (the bench checker's vocabulary).

use std::collections::HashMap;
use std::process::ExitCode;

use torogao_meshfit::anchors::{AnchorMethod, canonical_parents, derive_anchors};
use torogao_meshfit::census::{self, FrozenInput};
use torogao_meshfit::csg::{BooleanOp, boolean};
use torogao_meshfit::disposition::DispositionPlan;
use torogao_meshfit::error::MeshfitError;
use torogao_meshfit::frameselect;
use torogao_meshfit::generate::{GenerationRequest, RunnerClient};
use torogao_meshfit::hash::geometry_hash;
use torogao_meshfit::ops::{
    ArraySpec, BevelSpec, EdgeTarget, SolidifySpec, array, bevel, solidify,
};
use torogao_meshfit::photogrammetry;
use torogao_meshfit::pipeline::{PipelineInputs, RefineRequest, run_pipeline, twin_check};
use torogao_meshfit::quadretopo::{QuadRetopoOptions, run_quadretopo};
use torogao_meshfit::refine::{
    ProtocolConfig, RefineConfig, RefineDisposition, RefineInput, RefineJoint, RefinementRecord,
    binding_for, influences_from_rows, refine as run_refine, rows_from_influences,
};
use torogao_meshfit::remesh::{RemeshOptions, run_stage, subsets_glb_bytes};
use torogao_meshfit::review::{AdjustmentSurface, FittingRecord, ReviewCommand, ReviewSession};
use torogao_meshfit::selector::Selector;
use torogao_meshfit::skeleton::AnchorSet;
use torogao_meshfit::unwrap;

type CliResult<T> = Result<T, String>;

fn io_read(path: &str) -> CliResult<Vec<u8>> {
    std::fs::read(path).map_err(|err| format!("read {path}: {err}"))
}

fn io_write(path: &str, bytes: &[u8]) -> CliResult<()> {
    std::fs::write(path, bytes).map_err(|err| format!("write {path}: {err}"))
}

fn intake_file(path: &str, note: &str) -> CliResult<FrozenInput> {
    let bytes = io_read(path)?;
    census::intake(&bytes, path, note).map_err(|err| err.to_string())
}

fn parse_flags(args: &[String]) -> HashMap<String, String> {
    let mut flags = HashMap::new();
    let mut index = 0;
    while index < args.len() {
        if args[index].starts_with("--") {
            let next = args.get(index + 1);
            match next {
                Some(value) if !value.starts_with("--") => {
                    flags.insert(args[index].clone(), value.clone());
                    index += 2;
                }
                _ => {
                    // Boolean flag (e.g. --twin): present, no value.
                    flags.insert(args[index].clone(), String::new());
                    index += 1;
                }
            }
        } else {
            index += 1;
        }
    }
    flags
}

fn flag<'a>(flags: &'a HashMap<String, String>, name: &str) -> CliResult<&'a str> {
    flags
        .get(&format!("--{name}"))
        .map(String::as_str)
        .ok_or_else(|| format!("missing --{name}"))
}

fn print_json<T: serde::Serialize>(value: &T) -> CliResult<()> {
    let text = serde_json::to_string_pretty(value).map_err(|err| err.to_string())?;
    println!("{text}");
    Ok(())
}

fn cmd_intake(args: &[String]) -> CliResult<()> {
    let path = args
        .first()
        .ok_or("usage: meshfit intake <file.glb> [variance-note]")?;
    let note = args
        .get(1)
        .map(String::as_str)
        .unwrap_or("not a generator output");
    let frozen = intake_file(path, note)?;
    print_json(&frozen.record)
}

/// M2-CAS comparison: the CAS Chamfer readout for a
/// prediction GLB against a reference GLB, each read as the
/// merge of all its parts. Comparison only (Owner ruling
/// 2026-12-08) — this subcommand judges nothing; it prints
/// the independent instrument's numbers so they can be set
/// beside the estate M2 gate's, never as them.
fn cmd_cas_compare(args: &[String]) -> CliResult<()> {
    let usage = "usage: meshfit cas-compare <prediction.glb> <reference.glb>";
    let prediction_path = args.first().ok_or(usage)?;
    let reference_path = args.get(1).ok_or(usage)?;
    let load_merged = |path: &str| -> CliResult<(Vec<[f32; 3]>, Vec<u32>)> {
        let bytes = io_read(path)?;
        let doc =
            torogao_meshfit::glb::GlbDocument::parse(&bytes).map_err(|err| err.to_string())?;
        let parts = torogao_meshfit::geom::extract_parts(&doc).map_err(|err| err.to_string())?;
        let sets: Vec<(&[[f32; 3]], &[u32])> = parts
            .iter()
            .map(|part| (part.data.positions.as_slice(), part.data.indices.as_slice()))
            .collect();
        Ok(torogao_meshfit::cas_chamfer::merged_geometry(&sets))
    };
    let (pred_positions, pred_indices) = load_merged(prediction_path)?;
    let (ref_positions, ref_indices) = load_merged(reference_path)?;
    let measurement = torogao_meshfit::cas_chamfer::measure_cas_chamfer(
        (&pred_positions, &pred_indices),
        (&ref_positions, &ref_indices),
    );
    print_json(&measurement)
}

/// Read the `--correspondence` / `--correspondence-sha256`
/// flags into the run record's correspondence provenance.
/// Absent flag = explicitly not named (never a default
/// version); a supplied version is recorded verbatim. A
/// `--correspondence-sha256` without a version, or an empty
/// version, is a CLI error — provenance is never half-named
/// or silently dropped.
/// The `--refine <config.json> [--refine-required]` flags as
/// a pipeline request.
fn refine_from_flags(flags: &HashMap<String, String>) -> CliResult<Option<RefineRequest>> {
    match flags.get("--refine") {
        None => Ok(None),
        Some(path) => {
            let config: RefineConfig = serde_json::from_slice(&io_read(path)?)
                .map_err(|err| format!("refine config JSON: {err}"))?;
            Ok(Some(RefineRequest {
                config,
                required: flags.contains_key("--refine-required"),
            }))
        }
    }
}

fn correspondence_from_flags(
    flags: &HashMap<String, String>,
) -> CliResult<torogao_meshfit::gates::CorrespondenceProvenance> {
    use torogao_meshfit::gates::CorrespondenceProvenance;
    match flags.get("--correspondence") {
        None => {
            if flags.contains_key("--correspondence-sha256") {
                return Err(
                    "--correspondence-sha256 requires --correspondence <version>".to_string(),
                );
            }
            Ok(CorrespondenceProvenance::not_named())
        }
        Some(version) if version.trim().is_empty() => {
            Err("--correspondence requires a version value".to_string())
        }
        Some(version) => Ok(CorrespondenceProvenance::named(
            version.clone(),
            flags.get("--correspondence-sha256").cloned(),
        )),
    }
}

/// Read an optional `--ceiling` flag into an M1-C record.
/// Absent flag = no record carried (the gate record will say
/// so); a present flag must parse — a malformed record is a
/// CLI error, never a silent skip.
fn ceiling_from_flags(
    flags: &HashMap<String, String>,
) -> CliResult<Option<torogao_meshfit::ceiling::CeilingRecord>> {
    match flags.get("--ceiling") {
        None => Ok(None),
        Some(path) => {
            let record: torogao_meshfit::ceiling::CeilingRecord =
                serde_json::from_slice(&io_read(path)?)
                    .map_err(|err| format!("ceiling JSON: {err}"))?;
            Ok(Some(record))
        }
    }
}

/// M1-C: measure a donor's ceiling and write its record.
/// The mandatory pre-conform diagnostic (2026-11-30): the
/// donor body, in the rig's frame (under `--registration`
/// when separated, bounds-min otherwise), read aligned
/// against the rig body and judged on the ratified screen
/// floors. Exit 0 = accepted, 2 = refused; the record is
/// written either way — a refusal is a record, not a crash.
fn cmd_ceiling(args: &[String]) -> CliResult<u8> {
    let flags = parse_flags(args);
    let rig = intake_file(flag(&flags, "rig")?, "not a generator output")?;
    let donor_body_input = intake_file(
        flag(&flags, "donor-body")?,
        "generator output (frozen at intake)",
    )?;
    // The record names the donor it was measured for: the
    // full donor's freeze when `--donor` is supplied (the
    // Phase 4 shape — body separated from a frozen donor),
    // else the donor-body artefact's own freeze.
    let donor_sha256 = match flags.get("--donor") {
        Some(path) => {
            intake_file(path, "generator output (frozen at intake)")?
                .record
                .sha256
        }
        None => donor_body_input.record.sha256.clone(),
    };
    let (rig_positions, rig_indices) = reference_geometry(&rig, true)?;
    let donor_body = donor_body_input
        .parts
        .iter()
        .max_by_key(|part| part.data.positions.len())
        .ok_or("donor body has no parts")?;
    let record = match flags.get("--registration") {
        Some(path) => {
            let registration: torogao_meshfit::register::RegistrationRecord =
                serde_json::from_slice(&io_read(path)?)
                    .map_err(|err| format!("registration JSON: {err}"))?;
            torogao_meshfit::ceiling::CeilingRecord::measure_registered(
                (&rig_positions, &rig_indices),
                (&donor_body.data.positions, &donor_body.data.indices),
                &registration,
                &donor_sha256,
                &rig.record.sha256,
            )
        }
        None => torogao_meshfit::ceiling::CeilingRecord::measure_bounds_min(
            (&rig_positions, &rig_indices),
            (&donor_body.data.positions, &donor_body.data.indices),
            &donor_sha256,
            &rig.record.sha256,
        ),
    };
    io_write(
        flag(&flags, "out")?,
        serde_json::to_string_pretty(&record)
            .map_err(|err| err.to_string())?
            .as_bytes(),
    )?;
    print_json(&record)?;
    Ok(if record.accepted { 0 } else { 2 })
}

fn cmd_run(args: &[String]) -> CliResult<u8> {
    let flags = parse_flags(args);
    let donor = intake_file(
        flag(&flags, "donor")?,
        "generator output (frozen at intake)",
    )?;
    let base = intake_file(flag(&flags, "base")?, "not a generator output")?;
    let conformed = match flags.get("--conformed") {
        Some(path) => Some(intake_file(path, "Blender conform stage output")?),
        None => None,
    };
    let m2_reference = match flags.get("--m2-reference") {
        Some(path) => Some(intake_file(path, "registered donor body (M2 reference)")?),
        None => None,
    };
    let anchors: AnchorSet = serde_json::from_slice(&io_read(flag(&flags, "anchors")?)?)
        .map_err(|err| format!("anchors JSON: {err}"))?;
    let plan: DispositionPlan = serde_json::from_slice(&io_read(flag(&flags, "plan")?)?)
        .map_err(|err| format!("plan JSON: {err}"))?;
    let units_per_metre = flags
        .get("--units-per-metre")
        .map(|value| value.parse::<f32>())
        .transpose()
        .map_err(|_| "--units-per-metre is not a number".to_string())?
        .unwrap_or(1.0);
    let inputs = PipelineInputs {
        donor,
        base,
        plan,
        anchors,
        conformed,
        m2_reference,
        ceiling: ceiling_from_flags(&flags)?,
        units_per_metre,
        correspondence: correspondence_from_flags(&flags)?,
        refine: refine_from_flags(&flags)?,
    };
    let output = if flags.contains_key("--twin") {
        twin_check(&inputs)
    } else {
        run_pipeline(&inputs)
    }
    .map_err(|err| err.to_string())?;
    io_write(flag(&flags, "out")?, &output.export_bytes)?;
    io_write(
        flag(&flags, "manifest")?,
        serde_json::to_string_pretty(&output.manifest)
            .map_err(|err| err.to_string())?
            .as_bytes(),
    )?;
    io_write(
        flag(&flags, "gates")?,
        serde_json::to_string_pretty(&output.gates)
            .map_err(|err| err.to_string())?
            .as_bytes(),
    )?;
    print_json(&output.gates)?;
    Ok(if output.gates.no_failures() { 0 } else { 2 })
}

/// Read a fitting record and open a verified review session
/// over it. A record whose hash chain does not verify is a
/// CLI error carrying the chain's own refusal — the surface
/// never edits evidence it cannot account for.
fn review_session(path: &str) -> CliResult<ReviewSession> {
    let record: FittingRecord = serde_json::from_slice(&io_read(path)?)
        .map_err(|err| format!("fitting record JSON: {err}"))?;
    ReviewSession::open(record).map_err(|err| err.to_string())
}

fn write_record(path: &str, record: &FittingRecord) -> CliResult<()> {
    io_write(
        path,
        serde_json::to_string_pretty(record)
            .map_err(|err| err.to_string())?
            .as_bytes(),
    )
}

/// Current UTC as an ISO-8601 string, for adjustment
/// timestamps (civil-from-days conversion; the tree carries
/// no clock crate).
fn utc_now_iso() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0);
    let days = (secs / 86_400) as i64;
    let day_secs = secs % 86_400;
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { y + 1 } else { y };
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        day_secs / 3600,
        (day_secs % 3600) / 60,
        day_secs % 60
    )
}

fn cmd_review_init(args: &[String]) -> CliResult<()> {
    let flags = parse_flags(args);
    let anchors: AnchorSet = serde_json::from_slice(&io_read(flag(&flags, "anchors")?)?)
        .map_err(|err| format!("anchors JSON: {err}"))?;
    let plan: DispositionPlan = serde_json::from_slice(&io_read(flag(&flags, "plan")?)?)
        .map_err(|err| format!("plan JSON: {err}"))?;
    let record = FittingRecord::new(anchors, plan);
    write_record(flag(&flags, "out")?, &record)?;
    print_json(&serde_json::json!({
        "format": record.format,
        "record_hash": record.record_hash,
        "anchors": record.anchor_set.anchors.len(),
        "dispositions": record.plan.parts.len(),
    }))
}

fn cmd_review_show(args: &[String]) -> CliResult<()> {
    let flags = parse_flags(args);
    let session = review_session(flag(&flags, "record")?)?;
    let height = flags
        .get("--height")
        .map(|value| value.parse::<f32>())
        .transpose()
        .map_err(|_| "--height is not a number".to_string())?;
    let view = session.view(height).map_err(|err| err.to_string())?;
    print_json(&view)
}

fn cmd_review_adjust(args: &[String]) -> CliResult<()> {
    let flags = parse_flags(args);
    let record_path = flag(&flags, "record")?;
    let mut session = review_session(record_path)?;
    let command: ReviewCommand = serde_json::from_slice(&io_read(flag(&flags, "command")?)?)
        .map_err(|err| format!("command JSON: {err}"))?;
    let surface = match flags.get("--surface").map(String::as_str) {
        None | Some("hand") => AdjustmentSurface::Hand,
        Some("code") => AdjustmentSurface::Code,
        Some(other) => {
            return Err(format!("--surface must be hand or code, not {other}"));
        }
    };
    let actor = flags
        .get("--actor")
        .map(String::as_str)
        .unwrap_or("hand-reviewer");
    let at = flags.get("--at").cloned().unwrap_or_else(utc_now_iso);
    let adjustment = session
        .execute(surface, actor, Some(at), command)
        .map_err(|err| err.to_string())?
        .clone();
    let out = flags
        .get("--out")
        .map(String::as_str)
        .unwrap_or(record_path);
    write_record(out, session.record())?;
    print_json(&adjustment)
}

fn cmd_review_undo(args: &[String]) -> CliResult<()> {
    let flags = parse_flags(args);
    let record_path = flag(&flags, "record")?;
    let mut session = review_session(record_path)?;
    let undone = session.undo().map_err(|err| err.to_string())?;
    let out = flags
        .get("--out")
        .map(String::as_str)
        .unwrap_or(record_path);
    write_record(out, session.record())?;
    print_json(&undone)
}

fn cmd_review_verify(args: &[String]) -> CliResult<()> {
    let flags = parse_flags(args);
    let session = review_session(flag(&flags, "record")?)?;
    print_json(&serde_json::json!({
        "verified": true,
        "record_hash": session.record().record_hash,
        "adjustments": session.stack().len(),
    }))
}

fn cmd_review_export(args: &[String]) -> CliResult<()> {
    let flags = parse_flags(args);
    let session = review_session(flag(&flags, "record")?)?;
    let record = session.record();
    io_write(
        flag(&flags, "anchors-out")?,
        serde_json::to_string_pretty(record.anchor_set())
            .map_err(|err| err.to_string())?
            .as_bytes(),
    )?;
    io_write(
        flag(&flags, "plan-out")?,
        serde_json::to_string_pretty(record.plan())
            .map_err(|err| err.to_string())?
            .as_bytes(),
    )?;
    print_json(&serde_json::json!({
        "record_hash": record.record_hash,
        "anchors": record.anchor_set().anchors.len(),
        "dispositions": record.plan().parts.len(),
    }))
}

fn cmd_targetset(args: &[String]) -> CliResult<()> {
    let path = args.first().ok_or("usage: meshfit targetset <rig.glb>")?;
    let frozen = intake_file(path, "not a generator output")?;
    let set =
        torogao_meshfit::targetset::TargetSet::from_rig(&frozen).map_err(|err| err.to_string())?;
    print_json(&set)
}

fn merged_geometry(frozen: &torogao_meshfit::census::FrozenInput) -> (Vec<[f32; 3]>, Vec<u32>) {
    let mut positions = Vec::new();
    let mut indices = Vec::new();
    for part in &frozen.parts {
        let base = positions.len() as u32;
        positions.extend_from_slice(&part.data.positions);
        indices.extend(part.data.indices.iter().map(|index| index + base));
    }
    (positions, indices)
}

/// The reference geometry for region/proportion reads: the
/// merged rig, or — with `--rig-body-only` (Phase 4) — the
/// rig's body part alone, so merged-artefact geometry (hair
/// mass, garment shells) never enters a body measurement.
fn reference_geometry(
    frozen: &torogao_meshfit::census::FrozenInput,
    body_only: bool,
) -> CliResult<(Vec<[f32; 3]>, Vec<u32>)> {
    if !body_only {
        return Ok(merged_geometry(frozen));
    }
    let roles =
        torogao_meshfit::separate::RigPartRoles::from_rig(frozen).map_err(|err| err.to_string())?;
    Ok((roles.body.positions.clone(), roles.body.indices.clone()))
}

/// Serialize one part's geometry as a single-part GLB.
fn write_part_glb(
    path: &str,
    name: &str,
    data: &torogao_meshfit::geom::PrimitiveData,
) -> CliResult<()> {
    let mut sink = torogao_meshfit::glb_build::BinSink::new();
    let position_accessor = sink.accessor_vec3(&data.positions);
    let normal_accessor = data
        .normals
        .as_ref()
        .map(|normals| sink.accessor_vec3(normals));
    let uv_accessor = data.uvs.as_ref().map(|uvs| sink.accessor_vec2(uvs));
    let index_accessor = sink.accessor_indices(&data.indices);
    let mut attributes = serde_json::json!({ "POSITION": position_accessor });
    if let Some(accessor) = normal_accessor {
        attributes["NORMAL"] = serde_json::json!(accessor);
    }
    if let Some(accessor) = uv_accessor {
        attributes["TEXCOORD_0"] = serde_json::json!(accessor);
    }
    let bin_length = sink.bin().len();
    let document = serde_json::json!({
        "asset": { "version": "2.0", "generator": "torogao-meshfit" },
        "scene": 0,
        "scenes": [{ "nodes": [0] }],
        "nodes": [{ "name": name, "mesh": 0 }],
        "meshes": [{
            "name": name,
            "primitives": [{ "attributes": attributes, "indices": index_accessor }],
        }],
        "buffers": [{ "byteLength": bin_length.div_ceil(4) * 4 }],
        "bufferViews": sink.buffer_views(),
        "accessors": sink.accessors(),
    });
    let glb = torogao_meshfit::glb::GlbDocument {
        json: document,
        bin: sink.bin().to_vec(),
    };
    io_write(path, &glb.to_bytes())
}

fn cmd_proportions(args: &[String]) -> CliResult<()> {
    let flags = parse_flags(args);
    let rig = intake_file(flag(&flags, "rig")?, "not a generator output")?;
    let donor = intake_file(
        flag(&flags, "donor")?,
        "generator output (frozen at intake)",
    )?;
    let set =
        torogao_meshfit::targetset::TargetSet::from_rig(&rig).map_err(|err| err.to_string())?;
    let fraction = |suffix: &str| -> CliResult<f32> {
        set.joints
            .iter()
            .find(|joint| joint.name == suffix || joint.name.ends_with(&format!(":{suffix}")))
            .map(|joint| joint.height_fraction)
            .ok_or_else(|| format!("rig has no joint *:{suffix}"))
    };
    let fractions = torogao_meshfit::measure::JointFractions {
        shoulder: (fraction("LeftShoulder")? + fraction("RightShoulder")?) / 2.0,
        hip: fraction("Hips")?,
        bust: fraction("Spine2")?,
        hand: (fraction("LeftHand")? + fraction("RightHand")?) / 2.0,
    };
    let (rig_positions, rig_indices) =
        reference_geometry(&rig, flags.contains_key("--rig-body-only"))?;
    let (donor_positions, donor_indices) = merged_geometry(&donor);
    let proportions = torogao_meshfit::measure::measure_proportions(
        (&donor_positions, &donor_indices),
        (&rig_positions, &rig_indices),
        &fractions,
    );
    // --aligned: the donor already stands in the rig's frame
    // (a registered donor body); the identity read must not
    // re-seat it (the Phase 4 ceiling diagnostic).
    let identity = if flags.contains_key("--aligned") {
        torogao_meshfit::measure::measure_identity_aligned(
            (&donor_positions, &donor_indices),
            (&rig_positions, &rig_indices),
            &[],
        )
    } else {
        torogao_meshfit::measure::measure_identity(
            (&donor_positions, &donor_indices),
            (&rig_positions, &rig_indices),
            &[],
        )
    };
    print_json(&serde_json::json!({
        "joint_fractions_used": {
            "shoulder": fractions.shoulder, "hip": fractions.hip,
            "bust": fractions.bust, "hand": fractions.hand,
        },
        "identity_mode": if flags.contains_key("--aligned") { "aligned" } else { "independent" },
        "identity_iou": {
            "front": identity.front_iou, "side": identity.side_iou, "back": identity.back_iou,
        },
        "proportions": proportions,
    }))
}

fn parse_kv_f32(text: &str) -> CliResult<std::collections::HashMap<String, f32>> {
    let mut map = std::collections::HashMap::new();
    for pair in text.split(',') {
        let (key, value) = pair
            .split_once('=')
            .ok_or_else(|| format!("expected k=v pair, got {pair}"))?;
        map.insert(
            key.to_string(),
            value
                .parse::<f32>()
                .map_err(|_| format!("{value} is not a number"))?,
        );
    }
    Ok(map)
}

fn stage1_from_flags(
    flags: &std::collections::HashMap<String, String>,
) -> CliResult<torogao_meshfit::regions::ViewStage1> {
    match flags.get("--stage1") {
        None => Ok(torogao_meshfit::regions::ViewStage1::default()),
        Some(text) => {
            let map = parse_kv_f32(text)?;
            Ok(torogao_meshfit::regions::ViewStage1 {
                shoulder: map.get("shoulder").copied(),
                bust: map.get("bust").copied(),
                hip: map.get("hip").copied(),
            })
        }
    }
}

fn joint_fractions(
    set: &torogao_meshfit::targetset::TargetSet,
) -> CliResult<torogao_meshfit::measure::JointFractions> {
    let fraction = |suffix: &str| -> CliResult<f32> {
        set.joints
            .iter()
            .find(|joint| joint.name == suffix || joint.name.ends_with(&format!(":{suffix}")))
            .map(|joint| joint.height_fraction)
            .ok_or_else(|| format!("rig has no joint *:{suffix}"))
    };
    Ok(torogao_meshfit::measure::JointFractions {
        shoulder: (fraction("LeftShoulder")? + fraction("RightShoulder")?) / 2.0,
        hip: fraction("Hips")?,
        bust: fraction("Spine2")?,
        hand: (fraction("LeftHand")? + fraction("RightHand")?) / 2.0,
    })
}

fn cmd_regions(args: &[String]) -> CliResult<()> {
    let flags = parse_flags(args);
    let rig = intake_file(flag(&flags, "rig")?, "not a generator output")?;
    let donor = intake_file(
        flag(&flags, "donor")?,
        "generator output (frozen at intake)",
    )?;
    let set =
        torogao_meshfit::targetset::TargetSet::from_rig(&rig).map_err(|err| err.to_string())?;
    let fractions = joint_fractions(&set)?;
    let (rig_positions, rig_indices) =
        reference_geometry(&rig, flags.contains_key("--rig-body-only"))?;
    let (donor_positions, donor_indices) = merged_geometry(&donor);
    let proportions = torogao_meshfit::measure::measure_proportions(
        (&donor_positions, &donor_indices),
        (&rig_positions, &rig_indices),
        &fractions,
    );
    let (front, back, side) = match flags.get("--iou") {
        Some(text) => {
            let map = parse_kv_f32(text)?;
            (
                *map.get("front").ok_or("--iou needs front=")?,
                *map.get("back").ok_or("--iou needs back=")?,
                *map.get("side").ok_or("--iou needs side=")?,
            )
        }
        None => {
            let identity = torogao_meshfit::measure::measure_identity(
                (&donor_positions, &donor_indices),
                (&rig_positions, &rig_indices),
                &[],
            );
            (identity.front_iou, identity.back_iou, identity.side_iou)
        }
    };
    let screen = torogao_meshfit::regions::screen_donor(front, back, side);
    let regions =
        torogao_meshfit::regions::disposition_regions(&proportions, &stage1_from_flags(&flags)?);
    print_json(&serde_json::json!({
        "screen": screen,
        "regions": regions,
        "proportions": proportions,
    }))
}

fn cmd_conform(args: &[String]) -> CliResult<()> {
    let flags = parse_flags(args);
    let rig = intake_file(flag(&flags, "rig")?, "not a generator output")?;
    let donor = intake_file(
        flag(&flags, "donor")?,
        "generator output (frozen at intake)",
    )?;
    let set =
        torogao_meshfit::targetset::TargetSet::from_rig(&rig).map_err(|err| err.to_string())?;
    let fractions = joint_fractions(&set)?;
    let (rig_positions, rig_indices) =
        reference_geometry(&rig, flags.contains_key("--rig-body-only"))?;
    let (donor_positions, donor_indices) = merged_geometry(&donor);
    let proportions = torogao_meshfit::measure::measure_proportions(
        (&donor_positions, &donor_indices),
        (&rig_positions, &rig_indices),
        &fractions,
    );
    // --regions (Phase 4): take the dispositions from a
    // record of record instead of deriving them from this
    // donor read. The separated body part's own proportions
    // read is cap-clipped by construction (its surface is
    // the within-cap subset, so its widths regress to the
    // rig's and every region reads lock-only — an instrument
    // artefact, measured in the Phase 4 record); the D-1
    // dispositions of record for a donor are not re-derived
    // from the clipped subset.
    let (regions, regions_source) = match flags.get("--regions") {
        Some(path) => {
            let value: serde_json::Value = serde_json::from_slice(&io_read(path)?)
                .map_err(|err| format!("regions JSON: {err}"))?;
            let rows = value
                .get("regions")
                .cloned()
                .ok_or("regions file carries no \"regions\" array")?;
            let parsed: Vec<torogao_meshfit::regions::RegionDisposition> =
                serde_json::from_value(rows).map_err(|err| format!("regions rows: {err}"))?;
            (parsed, format!("record of record: {path}"))
        }
        None => (
            torogao_meshfit::regions::disposition_regions(
                &proportions,
                &stage1_from_flags(&flags)?,
            ),
            "derived from this donor read".to_string(),
        ),
    };
    let rig_body = rig
        .parts
        .iter()
        .filter(|part| part.data.joints.is_some())
        .max_by_key(|part| part.data.positions.len())
        .ok_or("rig has no skinned part to conform")?;
    let donor_body = donor
        .parts
        .iter()
        .max_by_key(|part| part.data.positions.len())
        .ok_or("donor has no parts")?;
    // M1-C (mandatory, 2026-11-30): the conform refuses to
    // run without a ceiling record — the flag itself is
    // required here, and the library verifies the record
    // binds to this donor and accepted.
    let ceiling: torogao_meshfit::ceiling::CeilingRecord =
        serde_json::from_slice(&io_read(flag(&flags, "ceiling")?)?)
            .map_err(|err| format!("ceiling JSON: {err}"))?;
    // --registration (Phase 4): the donor input is the
    // separated body part and the pre-alignment is its
    // body-composition registration, not bounds-min.
    let (conformed, record) = match flags.get("--registration") {
        Some(path) => {
            let registration: torogao_meshfit::register::RegistrationRecord =
                serde_json::from_slice(&io_read(path)?)
                    .map_err(|err| format!("registration JSON: {err}"))?;
            torogao_meshfit::conform::proportion_locked_conform_registered(
                &rig_body.data,
                &donor_body.data,
                &set,
                &regions,
                &registration,
                &ceiling,
            )
            .map_err(|err| err.to_string())?
        }
        None => torogao_meshfit::conform::proportion_locked_conform(
            &rig_body.data,
            &donor_body.data,
            &set,
            &regions,
            &ceiling,
        )
        .map_err(|err| err.to_string())?,
    };
    write_part_glb(flag(&flags, "out")?, "conformed-body", &conformed)?;
    io_write(
        flag(&flags, "record-out")?,
        serde_json::to_string_pretty(&serde_json::json!({
            "conform": record,
            "regions": regions,
            "regions_source": regions_source,
            "proportions": proportions,
        }))
        .map_err(|err| err.to_string())?
        .as_bytes(),
    )?;
    print_json(&record)
}

/// S1 segmentation: segment one mesh into a `partmap/1`
/// part map. The hand surface of the segmentation stage —
/// the same exact parameters as the library API
/// (`segmentation::Params`): `--target-parts`,
/// `--sdf-weight`, `--concavity-weight`, `--min-part-faces`.
/// Writes the deterministic part-map document to `--out`
/// and prints a human-readable record of the run.
fn cmd_segment(args: &[String]) -> CliResult<()> {
    use torogao_meshfit::segmentation::{self, Params};
    let flags = parse_flags(args);
    let input = flag(&flags, "input")?;
    let out = flag(&flags, "out")?;
    let mut params = Params::default();
    if let Some(value) = flags.get("--target-parts") {
        params.target_parts = value.parse().map_err(|_| "bad --target-parts")?;
    }
    if let Some(value) = flags.get("--sdf-weight") {
        params.sdf_weight = value.parse().map_err(|_| "bad --sdf-weight")?;
    }
    if let Some(value) = flags.get("--concavity-weight") {
        params.concavity_weight = value.parse().map_err(|_| "bad --concavity-weight")?;
    }
    if let Some(value) = flags.get("--min-part-faces") {
        params.min_part_faces = value.parse().map_err(|_| "bad --min-part-faces")?;
    }
    let mesh = segmentation::load(std::path::Path::new(input))?;
    let seg = segmentation::segment(&mesh, &params)?;
    for warning in &seg.warnings {
        eprintln!("meshfit segment: warning: {warning}");
    }
    let name = std::path::Path::new(input)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("mesh")
        .to_string();
    let json = segmentation::partmap::to_json(&mesh, &name, &params, &seg);
    io_write(out, json.as_bytes())?;
    println!("segment: {input} -> {out}");
    println!(
        "mesh: {} vertices, {} faces, id {}",
        mesh.vertex_count(),
        mesh.face_count(),
        mesh.id()
    );
    println!(
        "params: target_parts={} sdf_weight={} concavity_weight={} min_part_faces={}",
        params.target_parts, params.sdf_weight, params.concavity_weight, params.min_part_faces
    );
    println!("parts: {}", seg.part_count);
    let mut counts = vec![0usize; seg.part_count];
    for &part in &seg.face_parts {
        counts[part as usize] += 1;
    }
    for part in 0..seg.part_count {
        println!(
            "  part {part}: {} faces, mean_sdf {:.6}",
            counts[part], seg.mean_sdf[part]
        );
    }
    Ok(())
}

/// Automatic LOD chain + mobile bake for one GLB: writes
/// `<name>_LOD1.glb`, `<name>_LOD2.glb`, and
/// `<name>_mobile.glb` into `--out-dir` (default: the input's
/// directory) and prints the chain report as JSON.
fn cmd_lod(args: &[String]) -> CliResult<()> {
    let input = args
        .first()
        .ok_or("usage: meshfit lod <file.glb> [--out-dir DIR] [--atlas-size 1024|2048]")?;
    let flags = parse_flags(&args[1..]);
    let atlas_size: usize = match flags.get("--atlas-size") {
        Some(value) => value.parse().map_err(|_| "bad --atlas-size")?,
        None => 1024,
    };
    let bytes = io_read(input)?;
    let doc = torogao_meshfit::glb::GlbDocument::parse(&bytes).map_err(|err| err.to_string())?;
    let chain = torogao_meshfit::lod::lod_chain(&doc, atlas_size).map_err(|err| err.to_string())?;
    let path = std::path::Path::new(input);
    let stem = path
        .file_stem()
        .and_then(|name| name.to_str())
        .ok_or("input file name is not valid UTF-8")?;
    let out_dir = match flags.get("--out-dir") {
        Some(dir) => std::path::PathBuf::from(dir),
        None => path
            .parent()
            .map(std::path::Path::to_path_buf)
            .unwrap_or_else(|| std::path::PathBuf::from(".")),
    };
    std::fs::create_dir_all(&out_dir)
        .map_err(|err| format!("create {}: {err}", out_dir.display()))?;
    for (suffix, bytes) in [
        ("LOD1", &chain.lod1_bytes),
        ("LOD2", &chain.lod2_bytes),
        ("mobile", &chain.mobile_bytes),
    ] {
        let out = out_dir.join(format!("{stem}_{suffix}.glb"));
        io_write(out.to_str().ok_or("output path is not valid UTF-8")?, bytes)?;
        println!("lod: wrote {}", out.display());
    }
    print_json(&chain.report)
}

fn cmd_separate(args: &[String]) -> CliResult<()> {
    let flags = parse_flags(args);
    let donor = intake_file(
        flag(&flags, "donor")?,
        "generator output (frozen at intake)",
    )?;
    let rig = intake_file(flag(&flags, "rig")?, "not a generator output")?;
    let out_dir = flag(&flags, "out-dir")?;
    std::fs::create_dir_all(out_dir).map_err(|err| format!("create {out_dir}: {err}"))?;
    let set =
        torogao_meshfit::targetset::TargetSet::from_rig(&rig).map_err(|err| err.to_string())?;
    let roles =
        torogao_meshfit::separate::RigPartRoles::from_rig(&rig).map_err(|err| err.to_string())?;
    let donor_part = donor
        .parts
        .iter()
        .max_by_key(|part| part.data.positions.len())
        .ok_or("donor has no parts")?;
    let (mut record, parts) = torogao_meshfit::separate::separate_donor(donor_part, &roles, &set)
        .map_err(|err| err.to_string())?;
    if donor.parts.len() > 1 {
        record.notes.push(format!(
            "donor carries {} parts; separation ran on the largest ({}); the remaining \
             parts are outside this tranche's single-part donor contract",
            donor.parts.len(),
            donor_part.name
        ));
    }
    let registration = record.registration.clone();
    for part in &parts {
        let filename = match part.label {
            "body" => "donor-body.glb",
            "hair" => "donor-hair.glb",
            _ => "donor-unassigned.glb",
        };
        if !part.data.indices.is_empty() {
            write_part_glb(&format!("{out_dir}/{filename}"), &part.name, &part.data)?;
        }
    }
    // The registered body part alone (rig space) — the
    // ceiling diagnostic's input.
    if let Some(body) = parts.iter().find(|part| part.label == "body") {
        let registered = torogao_meshfit::geom::PrimitiveData {
            positions: body
                .data
                .positions
                .iter()
                .map(|point| registration.apply(*point))
                .collect(),
            ..body.data.clone()
        };
        write_part_glb(
            &format!("{out_dir}/donor-body-registered.glb"),
            &body.name,
            &registered,
        )?;
    }
    // The full donor under both registrations (the
    // before/after evidence pair): body-composition and the
    // legacy W-2 bounds-min seating onto the rig body.
    let full_registered = torogao_meshfit::geom::PrimitiveData {
        positions: donor_part
            .data
            .positions
            .iter()
            .map(|point| registration.apply(*point))
            .collect(),
        ..donor_part.data.clone()
    };
    write_part_glb(
        &format!("{out_dir}/donor-registered.glb"),
        &donor_part.name,
        &full_registered,
    )?;
    let (rig_min, rig_max) = torogao_meshfit::geom::bounds(&roles.body.positions);
    let (donor_min, donor_max) = torogao_meshfit::geom::bounds(&donor_part.data.positions);
    let w2_scale = (rig_max[1] - rig_min[1]).max(1e-9) / (donor_max[1] - donor_min[1]).max(1e-9);
    let full_w2 = torogao_meshfit::geom::PrimitiveData {
        positions: donor_part
            .data
            .positions
            .iter()
            .map(|point| {
                [
                    rig_min[0] + (point[0] - donor_min[0]) * w2_scale,
                    rig_min[1] + (point[1] - donor_min[1]) * w2_scale,
                    rig_min[2] + (point[2] - donor_min[2]) * w2_scale,
                ]
            })
            .collect(),
        ..donor_part.data.clone()
    };
    write_part_glb(
        &format!("{out_dir}/donor-w2.glb"),
        &donor_part.name,
        &full_w2,
    )?;
    io_write(
        &format!("{out_dir}/separation.json"),
        serde_json::to_string_pretty(&record)
            .map_err(|err| err.to_string())?
            .as_bytes(),
    )?;
    io_write(
        &format!("{out_dir}/separation-summary.json"),
        serde_json::to_string_pretty(&record.summary())
            .map_err(|err| err.to_string())?
            .as_bytes(),
    )?;
    io_write(
        &format!("{out_dir}/registration.json"),
        serde_json::to_string_pretty(&registration)
            .map_err(|err| err.to_string())?
            .as_bytes(),
    )?;
    print_json(&record.summary())
}

fn cmd_run_target(args: &[String]) -> CliResult<u8> {
    let flags = parse_flags(args);
    let donor = intake_file(
        flag(&flags, "donor")?,
        "generator output (frozen at intake)",
    )?;
    let rig = intake_file(flag(&flags, "rig")?, "not a generator output")?;
    let conformed = match flags.get("--conformed") {
        Some(path) => Some(intake_file(path, "proportion-locked conform output")?),
        None => None,
    };
    let donor_body = match flags.get("--donor-body") {
        Some(path) => Some(intake_file(path, "separated donor body (Phase 4)")?),
        None => None,
    };
    let registration = match flags.get("--registration") {
        Some(path) => Some(
            serde_json::from_slice::<torogao_meshfit::register::RegistrationRecord>(&io_read(
                path,
            )?)
            .map_err(|err| format!("registration JSON: {err}"))?,
        ),
        None => None,
    };
    let separation = match flags.get("--separation") {
        Some(path) => Some(
            serde_json::from_slice::<torogao_meshfit::separate::SeparationSummary>(&io_read(path)?)
                .map_err(|err| format!("separation summary JSON: {err}"))?,
        ),
        None => None,
    };
    let plan: DispositionPlan = serde_json::from_slice(&io_read(flag(&flags, "plan")?)?)
        .map_err(|err| format!("plan JSON: {err}"))?;
    let units_per_metre = flags
        .get("--units-per-metre")
        .map(|value| value.parse::<f32>())
        .transpose()
        .map_err(|_| "--units-per-metre is not a number".to_string())?
        .unwrap_or(1.0);
    let target_set =
        torogao_meshfit::targetset::TargetSet::from_rig(&rig).map_err(|err| err.to_string())?;
    let inputs = torogao_meshfit::pipeline::TargetPipelineInputs {
        donor,
        rig,
        target_set,
        plan,
        conformed,
        units_per_metre,
        donor_body,
        registration,
        separation,
        ceiling: ceiling_from_flags(&flags)?,
        correspondence: correspondence_from_flags(&flags)?,
        refine: refine_from_flags(&flags)?,
    };
    let output = if flags.contains_key("--twin") {
        torogao_meshfit::pipeline::twin_check_target(&inputs)
    } else {
        torogao_meshfit::pipeline::run_pipeline_target(&inputs)
    }
    .map_err(|err| err.to_string())?;
    io_write(flag(&flags, "out")?, &output.export_bytes)?;
    io_write(
        flag(&flags, "manifest")?,
        serde_json::to_string_pretty(&output.manifest)
            .map_err(|err| err.to_string())?
            .as_bytes(),
    )?;
    io_write(
        flag(&flags, "gates")?,
        serde_json::to_string_pretty(&output.gates)
            .map_err(|err| err.to_string())?
            .as_bytes(),
    )?;
    print_json(&output.gates)?;
    Ok(if output.gates.no_failures() { 0 } else { 2 })
}

fn cmd_retopo(args: &[String]) -> CliResult<u8> {
    if args.len() != 3 {
        eprintln!("usage: meshfit retopo <mesh.obj> <strokes.json> <out.obj>");
        return Ok(64);
    }
    let (mesh_path, strokes_path, out_path) = (&args[0], &args[1], &args[2]);
    let mesh_text =
        String::from_utf8(io_read(mesh_path)?).map_err(|err| format!("read {mesh_path}: {err}"))?;
    let strokes_text = String::from_utf8(io_read(strokes_path)?)
        .map_err(|err| format!("read {strokes_path}: {err}"))?;
    let outcome = torogao_meshfit::retopo::parse_obj(&mesh_text, mesh_path).and_then(|mesh| {
        torogao_meshfit::retopo::load_document(&strokes_text)
            .and_then(|doc| torogao_meshfit::retopo::fill(&mesh, &doc))
    });
    let output = match outcome {
        Ok(output) => output,
        Err(refusal) => {
            eprintln!("{refusal}");
            return Ok(2);
        }
    };
    let census = output.census();
    io_write(out_path, output.to_obj().as_bytes())?;
    println!(
        "{{\"edges\": {}, \"quads\": {}, \"uvs\": {}, \"vertices\": {}}}",
        census.edges, census.quads, census.uvs, census.vertices
    );
    Ok(0)
}

fn cmd_battery(args: &[String]) -> CliResult<()> {
    let flags = parse_flags(args);
    let rig_path = flag(&flags, "rig")?;
    let rig = intake_file(rig_path, "not a generator output")?;
    let set =
        torogao_meshfit::targetset::TargetSet::from_rig(&rig).map_err(|err| err.to_string())?;
    let record = torogao_meshfit::battery::run_battery(
        std::path::Path::new(rig_path),
        std::path::Path::new(flag(&flags, "out-dir")?),
        std::path::Path::new(flag(&flags, "sidecar")?),
        &set,
    )
    .map_err(|err| err.to_string())?;
    match flags.get("--envelope") {
        None => print_json(&record),
        Some(envelope_path) => {
            let envelope: torogao_meshfit::battery::BatteryRecord =
                serde_json::from_slice(&io_read(envelope_path)?)
                    .map_err(|err| format!("envelope JSON: {err}"))?;
            let entry = torogao_meshfit::battery::judge_battery(&record, &envelope);
            print_json(&serde_json::json!({ "battery": record, "m3": entry }))
        }
    }
}


/// Write one native stage's GLB + sidecar, stamping the
/// file hashes the stage sidecars carry (`sha256:<hex>`).
fn write_stage(
    out_path: &str,
    sidecar_path: &str,
    doc: &torogao_meshfit::glb::GlbDocument,
    mut sidecar: serde_json::Value,
    inputs: serde_json::Value,
) -> CliResult<()> {
    let bytes = doc.to_bytes();
    std::fs::write(out_path, &bytes).map_err(|err| format!("write {out_path}: {err}"))?;
    sidecar["inputs"] = inputs;
    sidecar["output"] = serde_json::json!(format!(
        "sha256:{}",
        torogao_meshfit::hash::sha256_hex(&bytes)
    ));
    let text = serde_json::to_string_pretty(&sidecar).map_err(|err| err.to_string())?;
    std::fs::write(sidecar_path, text + "\n")
        .map_err(|err| format!("write {sidecar_path}: {err}"))?;
    print_json(&sidecar)
}

fn read_glb(path: &str) -> Result<torogao_meshfit::glb::GlbDocument, String> {
    let bytes = io_read(path)?;
    torogao_meshfit::glb::GlbDocument::parse(&bytes).map_err(|err| err.to_string())
}

fn file_hash(path: &str) -> Result<String, String> {
    Ok(format!(
        "sha256:{}",
        torogao_meshfit::hash::sha256_hex(&io_read(path)?)
    ))
}

/// S2 armature construction (native stage route).
fn cmd_stage_fit(args: &[String]) -> CliResult<()> {
    let flags = parse_flags(args);
    let skeleton_path = flag(&flags, "skeleton")?;
    let skeleton: torogao_meshfit::stages::SkeletonDoc =
        serde_json::from_slice(&io_read(skeleton_path)?)
            .map_err(|err| format!("skeleton JSON: {err}"))?;
    let (doc, mut sidecar) =
        torogao_meshfit::stages::build_armature(&skeleton).map_err(|err| err.to_string())?;
    sidecar["input"] = serde_json::json!(file_hash(skeleton_path)?);
    // build_armature's sidecar has no "inputs" slot; the stage
    // record carries input/output as siblings.
    let bytes = doc.to_bytes();
    let out_path = flag(&flags, "out")?;
    std::fs::write(out_path, &bytes).map_err(|err| format!("write {out_path}: {err}"))?;
    sidecar["output"] = serde_json::json!(format!(
        "sha256:{}",
        torogao_meshfit::hash::sha256_hex(&bytes)
    ));
    let text = serde_json::to_string_pretty(&sidecar).map_err(|err| err.to_string())?;
    let sidecar_path = flag(&flags, "sidecar")?;
    std::fs::write(sidecar_path, text + "\n")
        .map_err(|err| format!("write {sidecar_path}: {err}"))?;
    print_json(&sidecar)
}

/// S1 shrinkwrap conform (native stage route).
fn cmd_stage_conform(args: &[String]) -> CliResult<()> {
    let flags = parse_flags(args);
    let base_path = flag(&flags, "base")?;
    let donor_path = flag(&flags, "donor")?;
    let base = read_glb(base_path)?;
    let donor = read_glb(donor_path)?;
    let (doc, sidecar) = torogao_meshfit::stages::conform_shrinkwrap(
        &base,
        &donor,
        flag(&flags, "part")?,
    )
    .map_err(|err| err.to_string())?;
    write_stage(
        flag(&flags, "out")?,
        flag(&flags, "sidecar")?,
        &doc,
        sidecar,
        serde_json::json!({ "base": file_hash(base_path)?, "donor": file_hash(donor_path)? }),
    )
}

/// S3 weight transfer + bind (native stage route).
fn cmd_stage_transfer(args: &[String]) -> CliResult<()> {
    let flags = parse_flags(args);
    let base_path = flag(&flags, "base")?;
    let target_path = flag(&flags, "target")?;
    let base = read_glb(base_path)?;
    let target = read_glb(target_path)?;
    let (doc, sidecar) = torogao_meshfit::stages::transfer_weights_stage(
        &base,
        &target,
        flag(&flags, "part")?,
        flag(&flags, "armature")?,
    )
    .map_err(|err| err.to_string())?;
    write_stage(
        flag(&flags, "out")?,
        flag(&flags, "sidecar")?,
        &doc,
        sidecar,
        serde_json::json!({ "base": file_hash(base_path)?, "target": file_hash(target_path)? }),
    )
}

/// S4 morph carry-over (native stage route).
fn cmd_stage_morphs(args: &[String]) -> CliResult<()> {
    let flags = parse_flags(args);
    let base_path = flag(&flags, "base")?;
    let target_path = flag(&flags, "target")?;
    let base = read_glb(base_path)?;
    let target = read_glb(target_path)?;
    let (doc, sidecar) = torogao_meshfit::stages::carry_morphs_stage(
        &base,
        flag(&flags, "face-part")?,
        &target,
        flag(&flags, "body-part")?,
    )
    .map_err(|err| err.to_string())?;
    write_stage(
        flag(&flags, "out")?,
        flag(&flags, "sidecar")?,
        &doc,
        sidecar,
        serde_json::json!({ "base": file_hash(base_path)?, "target": file_hash(target_path)? }),
    )
}

fn cmd_facestate(args: &[String]) -> CliResult<()> {
    let flags = parse_flags(args);
    let rig = intake_file(flag(&flags, "rig")?, "not a generator output")?;
    let set =
        torogao_meshfit::targetset::TargetSet::from_rig(&rig).map_err(|err| err.to_string())?;
    let report = torogao_meshfit::facestate::measure_facestate(&rig, &set);
    match flags.get("--compare") {
        None => print_json(&report),
        Some(other_path) => {
            let other = intake_file(other_path, "not a generator output")?;
            let other_set = torogao_meshfit::targetset::TargetSet::from_rig(&other)
                .map_err(|err| err.to_string())?;
            let other_report = torogao_meshfit::facestate::measure_facestate(&other, &other_set);
            let findings =
                torogao_meshfit::facestate::compare_facestate(&report, &other_report, 0.25);
            print_json(&serde_json::json!({
                "report": report,
                "compared_against": other_report.artefact_sha256,
                "findings": findings,
            }))
        }
    }
}

fn cmd_frames(args: &[String]) -> CliResult<()> {
    let flags = parse_flags(args);
    let directory = args
        .first()
        .ok_or("usage: meshfit frames <dir> --select N")?;
    let select: usize = flag(&flags, "select")?
        .parse()
        .map_err(|_| "--select is not a number".to_string())?;
    let mut names: Vec<String> = std::fs::read_dir(directory)
        .map_err(|err| format!("read dir {directory}: {err}"))?
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.to_ascii_lowercase().ends_with(".png"))
        .collect();
    names.sort();
    let mut census_rows = Vec::new();
    for name in &names {
        let bytes = io_read(&format!("{directory}/{name}"))?;
        census_rows.push(frameselect::census_frame(name, &bytes).map_err(|err| err.to_string())?);
    }
    let record = frameselect::select_frames(census_rows, select).map_err(|err| err.to_string())?;
    print_json(&record)
}

fn cmd_generate(args: &[String]) -> CliResult<()> {
    let flags = parse_flags(args);
    if flags.contains_key("--comfy") {
        return Err("the ComfyUI generation transport was retired in the \
                    trellis2-native/1 re-point (Tier B Phase 4); use \
                    --trellis2-runner <path to trellis2_runner.py>"
            .to_string());
    }
    let mut client =
        RunnerClient::new(flag(&flags, "trellis2-runner")?).map_err(|err| err.to_string())?;
    if let Ok(python) = flag(&flags, "trellis2-python") {
        client = client.with_python(python);
    }
    if let Ok(fixture) = flag(&flags, "cond-fixture") {
        client = client.with_cond_fixture(fixture);
    }
    if let Ok(dir) = flag(&flags, "dinov3-dir") {
        client = client.with_dinov3_dir(dir);
    }
    let request = GenerationRequest {
        input_image: flag(&flags, "image")?.to_string(),
        seed_structure: flag(&flags, "seed-structure")?
            .parse()
            .map_err(|_| "--seed-structure is not a number".to_string())?,
        seed_shape: flag(&flags, "seed-shape")?
            .parse()
            .map_err(|_| "--seed-shape is not a number".to_string())?,
        output_prefix: flag(&flags, "prefix")?.to_string(),
    };
    let output =
        torogao_meshfit::generate::generate(&client, &request).map_err(|err| err.to_string())?;
    io_write(flag(&flags, "out")?, &output.glb_bytes)?;
    let frozen = census::intake(
        &output.glb_bytes,
        &output.output_filename,
        &torogao_meshfit::generate::variance_note(&output.definition),
    )
    .map_err(|err| err.to_string())?;
    print_json(&serde_json::json!({
        "definition_version": output.definition.version,
        "definition_sha256": output.definition.definition_sha256,
        "runner_sha256": output.definition.runner_sha256,
        "weights_manifest_sha256": output.definition.weights_manifest_sha256,
        "trellis2_commit": output.definition.trellis2_commit,
        "freeze": frozen.record,
    }))
}

/// The genstudio pipeline (see [`torogao_meshfit::genstudio`]):
/// generate -> face budget -> texture, one image in, one textured
/// GLB out, the `genstudio/1` report on stdout (and at `--report`
/// when given).
fn cmd_genstudio(args: &[String]) -> CliResult<()> {
    let flags = parse_flags(args);
    let mut client =
        RunnerClient::new(flag(&flags, "trellis2-runner")?).map_err(|err| err.to_string())?;
    if let Ok(python) = flag(&flags, "trellis2-python") {
        client = client.with_python(python);
    }
    if let Ok(fixture) = flag(&flags, "cond-fixture") {
        client = client.with_cond_fixture(fixture);
    }
    if let Ok(dir) = flag(&flags, "dinov3-dir") {
        client = client.with_dinov3_dir(dir);
    }
    let image_path = flag(&flags, "image")?.to_string();
    let image_bytes = std::fs::read(&image_path).map_err(|err| err.to_string())?;
    let seed_structure: u64 = match flag(&flags, "seed-structure") {
        Ok(value) => value
            .parse()
            .map_err(|_| "--seed-structure is not a number".to_string())?,
        Err(_) => 56,
    };
    let seed_shape: u64 = match flag(&flags, "seed-shape") {
        Ok(value) => value
            .parse()
            .map_err(|_| "--seed-shape is not a number".to_string())?,
        Err(_) => 42,
    };
    let target_faces: usize = match flag(&flags, "target-faces") {
        Ok(value) => value
            .parse()
            .map_err(|_| "--target-faces is not a number".to_string())?,
        Err(_) => 200_000,
    };
    let texture_size: usize = match flag(&flags, "texture-size") {
        Ok(value) => value
            .parse()
            .map_err(|_| "--texture-size is not a number".to_string())?,
        Err(_) => 2048,
    };
    let request = torogao_meshfit::genstudio::GenstudioRequest {
        input_image: image_path,
        image_bytes,
        seed_structure,
        seed_shape,
        output_prefix: "genstudio".to_string(),
        target_faces,
        texture_size,
        part_name: "genstudio".to_string(),
    };
    let output =
        torogao_meshfit::genstudio::run(&client, &request).map_err(|err| err.to_string())?;
    io_write(flag(&flags, "out")?, &output.glb_bytes)?;
    if let Ok(report_path) = flag(&flags, "report") {
        let text = serde_json::to_string_pretty(&output.report).map_err(|err| err.to_string())?;
        io_write(report_path, text.as_bytes())?;
    }
    print_json(&output.report)
}

/// Admit one native-runner output produced outside `generate`
/// (a hand run of the runner, a banked run being re-admitted):
/// verify the (GLB, run record) pair against the pinned
/// generation definition and print the trellis-intake/1
/// document. `--out` also writes the document there.
fn cmd_trellis_intake(args: &[String]) -> CliResult<()> {
    let flags = parse_flags(args);
    let record_bytes = io_read(flag(&flags, "record")?)?;
    let record: serde_json::Value =
        serde_json::from_slice(&record_bytes).map_err(|err| err.to_string())?;
    let glb_bytes = io_read(flag(&flags, "glb")?)?;
    let runner = flags.get("--runner").map(std::path::Path::new);
    let intake = torogao_meshfit::generate::intake_run_output(&glb_bytes, &record, runner)
        .map_err(|err| err.to_string())?;
    let document = torogao_meshfit::generate::trellis_intake_document(&intake);
    if let Ok(out) = flag(&flags, "out") {
        let text = serde_json::to_string_pretty(&document).map_err(|err| err.to_string())?;
        io_write(out, text.as_bytes())?;
    }
    print_json(&document)
}

/// TG-4: derive an anchor set from one skinned part of a GLB,
/// writing the anchor set and its derivation record. The
/// part's skin joint names come from the document's first
/// skin, in slot order; the hierarchy is the canonical one.
fn cmd_derive_anchors(args: &[String]) -> CliResult<()> {
    let flags = parse_flags(args);
    let path = flag(&flags, "input")?;
    let part_name = flag(&flags, "part")?;
    let out = flag(&flags, "out")?;
    let derivation_out = flag(&flags, "derivation-out")?;
    let method = match flags.get("--method").map(String::as_str) {
        None | Some("pivot") => AnchorMethod::Pivot,
        Some("centroid") => AnchorMethod::Centroid,
        Some(other) => {
            return Err(format!("unknown --method {other} (pivot|centroid)"));
        }
    };
    let set_name = flags
        .get("--name")
        .cloned()
        .unwrap_or_else(|| "derived".to_string());
    let frozen = intake_file(path, "not a generator output")?;
    let part = frozen
        .parts
        .iter()
        .find(|part| part.name == part_name)
        .ok_or_else(|| format!("no part named {part_name:?} in {path}"))?;
    let json = &frozen.doc.json;
    let nodes = json
        .get("nodes")
        .and_then(serde_json::Value::as_array)
        .ok_or("document carries no nodes array")?;
    let joint_slots = json
        .get("skins")
        .and_then(serde_json::Value::as_array)
        .and_then(|skins| skins.first())
        .and_then(|skin| skin.get("joints"))
        .and_then(serde_json::Value::as_array)
        .ok_or("document carries no skin joints")?;
    let mut joint_names: Vec<String> = Vec::with_capacity(joint_slots.len());
    for slot in joint_slots {
        let node_index = slot
            .as_u64()
            .ok_or("skin joint entry is not a node index")? as usize;
        let name = nodes
            .get(node_index)
            .and_then(|node| node.get("name"))
            .and_then(serde_json::Value::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| format!("joint{node_index}"));
        joint_names.push(name);
    }
    let hash = geometry_hash(&part.data.positions, &part.data.indices);
    let derivation = derive_anchors(
        &part.data,
        &joint_names,
        &canonical_parents(),
        method,
        &set_name,
        &hash,
    )
    .map_err(|err| err.to_string())?;
    let anchors_text =
        serde_json::to_string_pretty(&derivation.anchor_set).map_err(|err| err.to_string())?;
    io_write(out, anchors_text.as_bytes())?;
    let record_text =
        serde_json::to_string_pretty(&derivation.record).map_err(|err| err.to_string())?;
    io_write(derivation_out, record_text.as_bytes())?;
    print_json(&serde_json::json!({
        "part": part.name,
        "method": if method == AnchorMethod::Pivot { "pivot" } else { "centroid" },
        "anchors": derivation.anchor_set.anchors.len(),
        "out": out,
        "derivation_out": derivation_out,
    }))
}

fn cmd_unwrap(args: &[String]) -> CliResult<u8> {
    let flags = parse_flags(args);
    let input = flag(&flags, "in")?;
    let output = flag(&flags, "out")?;
    let work = flags.get("--work").map(std::path::PathBuf::from);
    let explicit = flags.get("--bin").map(std::path::PathBuf::from);
    let binary = unwrap::resolve_binary(explicit.as_deref()).ok_or_else(|| {
        format!(
            "OptCuts stage binary not found: build tools/optcuts (build.sh) or set ${}",
            unwrap::OPTCUTS_BIN_ENV
        )
    })?;
    match unwrap::unwrap(
        &binary,
        std::path::Path::new(input),
        std::path::Path::new(output),
        work.as_deref(),
    ) {
        Ok(report) => {
            print_json(&serde_json::json!({
                "components": report.components,
                "component_faces": report.component_faces,
                "covered_faces": report.covered_faces,
                "total_faces": report.total_faces,
                "output": report.output.to_string_lossy(),
            }))?;
            Ok(if report.coverage_complete() { 0 } else { 4 })
        }
        Err(err @ MeshfitError::UnwrapDegenerate { .. }) => {
            eprintln!("meshfit: {err}");
            Ok(2)
        }
        Err(err @ MeshfitError::UnwrapNonManifold { .. }) => {
            eprintln!("meshfit: {err}");
            Ok(3)
        }
        Err(err) => Err(err.to_string()),
    }
}

/// S3b standalone: refine one rig GLB's largest skinned part
/// in place (weights only; JOINTS_0 is untouched because the
/// refinement preserves each vertex's support order). Writes
/// the refinement record to --record (or stdout) and, on an
/// M3-W pass with --out, the refined GLB. Exit 0 = refined,
/// 2 = refused / guard failed / no progress (the S3 weights
/// stand; no --out is written from a failed refinement).
fn cmd_refine(args: &[String]) -> CliResult<u8> {
    let flags = parse_flags(args);
    let bytes = io_read(flag(&flags, "rig")?)?;
    let config: RefineConfig = serde_json::from_slice(&io_read(flag(&flags, "config")?)?)
        .map_err(|err| format!("refine config JSON: {err}"))?;
    let doc = torogao_meshfit::glb::GlbDocument::parse(&bytes).map_err(|err| err.to_string())?;
    let parts = torogao_meshfit::geom::extract_parts(&doc).map_err(|err| err.to_string())?;
    let part = parts
        .iter()
        .filter(|part| part.data.joints.is_some() && part.data.weights.is_some())
        .max_by_key(|part| part.data.positions.len())
        .ok_or("the rig carries no skinned part")?;
    let skin = torogao_meshfit::geom::extract_skin(&doc, 0).map_err(|err| err.to_string())?;
    let nodes =
        torogao_meshfit::geom::node_world_transforms(&doc).map_err(|err| err.to_string())?;
    // Node -> parent node, from the document's children lists.
    let mut node_parent: std::collections::HashMap<usize, usize> = std::collections::HashMap::new();
    if let Some(node_list) = doc.json.get("nodes").and_then(|value| value.as_array()) {
        for (index, node) in node_list.iter().enumerate() {
            if let Some(children) = node.get("children").and_then(|value| value.as_array()) {
                for child in children {
                    if let Some(child) = child.as_u64() {
                        node_parent.insert(child as usize, index);
                    }
                }
            }
        }
    }
    let joints: Vec<RefineJoint> = skin
        .joint_nodes
        .iter()
        .enumerate()
        .map(|(index, &node)| {
            let world = &nodes[node].world;
            let parent = node_parent.get(&node).and_then(|parent_node| {
                skin.joint_nodes
                    .iter()
                    .position(|candidate| candidate == parent_node)
            });
            RefineJoint {
                name: skin.joint_names[index].clone(),
                parent,
                rest_position: [world[12], world[13], world[14]],
            }
        })
        .collect();
    let base_joints = part.data.joints.as_ref().expect("skinned");
    let base_weights = part.data.weights.as_ref().expect("skinned");
    let binding = binding_for(&part.data.positions, &part.data.indices, &joints);
    let input = RefineInput {
        positions: part.data.positions.clone(),
        indices: part.data.indices.clone(),
        joints,
        weights: influences_from_rows(base_joints, base_weights),
        binding: binding.clone(),
        disposition: RefineDisposition::Accepted,
        face_path: flags.contains_key("--face"),
    };
    let (record, refined_rows) = match run_refine(&input, &config, &ProtocolConfig::a10_battery()) {
        Ok(outcome) => {
            let rows = if outcome.record.status == "refined" {
                Some(rows_from_influences(&outcome.weights))
            } else {
                None
            };
            (outcome.record, rows)
        }
        Err(torogao_meshfit::error::MeshfitError::RefineRefused { code, detail }) => (
            RefinementRecord::refused(&config, &binding, code, &detail),
            None,
        ),
        Err(err) => return Err(err.to_string()),
    };
    let record_json = serde_json::to_string_pretty(&record).map_err(|err| err.to_string())?;
    match flags.get("--record") {
        Some(path) => io_write(path, record_json.as_bytes())?,
        None => println!("{record_json}"),
    }
    if let Some((_, weights)) = &refined_rows {
        if let Some(out_path) = flags.get("--out") {
            let mut out_doc = doc.clone();
            // Locate the part primitive's WEIGHTS_0 payload.
            let primitive = doc
                .json
                .get("meshes")
                .and_then(|value| value.as_array())
                .and_then(|meshes| meshes.get(part.mesh_index))
                .and_then(|mesh| mesh.get("primitives"))
                .and_then(|value| value.as_array())
                .and_then(|prims| prims.get(part.primitive_index))
                .ok_or("part primitive missing from the document")?;
            let accessor_index = primitive
                .get("attributes")
                .and_then(|attrs| attrs.get("WEIGHTS_0"))
                .and_then(|value| value.as_u64())
                .ok_or("part primitive has no WEIGHTS_0")?
                as usize;
            let accessor = doc
                .json
                .get("accessors")
                .and_then(|value| value.as_array())
                .and_then(|list| list.get(accessor_index))
                .ok_or("WEIGHTS_0 accessor missing")?;
            if accessor.get("componentType").and_then(|v| v.as_u64()) != Some(5126)
                || accessor.get("type").and_then(|v| v.as_str()) != Some("VEC4")
                || accessor.get("count").and_then(|v| v.as_u64()) != Some(weights.len() as u64)
            {
                return Err("WEIGHTS_0 accessor is not a float VEC4 over the part".to_string());
            }
            let view_index = accessor
                .get("bufferView")
                .and_then(|v| v.as_u64())
                .ok_or("WEIGHTS_0 accessor has no bufferView")?
                as usize;
            let view = doc
                .json
                .get("bufferViews")
                .and_then(|value| value.as_array())
                .and_then(|list| list.get(view_index))
                .ok_or("WEIGHTS_0 bufferView missing")?;
            let offset = view.get("byteOffset").and_then(|v| v.as_u64()).unwrap_or(0) as usize
                + accessor
                    .get("byteOffset")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0) as usize;
            for (row_index, row) in weights.iter().enumerate() {
                for (slot, value) in row.iter().enumerate() {
                    let at = offset + (row_index * 4 + slot) * 4;
                    out_doc.bin[at..at + 4].copy_from_slice(&value.to_le_bytes());
                }
            }
            io_write(out_path, &out_doc.to_bytes())?;
        }
    }
    Ok(if refined_rows.is_some() { 0 } else { 2 })
}

/// Load a GLB as one world-space primitive: every node's
/// mesh parts baked by the node's world transform and
/// merged. The construction ops' input shape (the bench
/// inputs carry their placement on nodes).
fn load_world_primitive(path: &str) -> CliResult<torogao_meshfit::geom::PrimitiveData> {
    let bytes = io_read(path)?;
    let doc = torogao_meshfit::glb::GlbDocument::parse(&bytes).map_err(|err| err.to_string())?;
    let parts = torogao_meshfit::geom::extract_parts(&doc).map_err(|err| err.to_string())?;
    let nodes =
        torogao_meshfit::geom::node_world_transforms(&doc).map_err(|err| err.to_string())?;
    let mut merged = torogao_meshfit::geom::PrimitiveData {
        positions: Vec::new(),
        normals: None,
        uvs: None,
        indices: Vec::new(),
        joints: None,
        weights: None,
        morph_names: Vec::new(),
        morph_positions: Vec::new(),
    };
    for node in &nodes {
        let Some(mesh_index) = node.mesh else {
            continue;
        };
        for part in parts.iter().filter(|part| part.mesh_index == mesh_index) {
            let base = merged.positions.len() as u32;
            merged.positions.extend(
                part.data
                    .positions
                    .iter()
                    .map(|point| torogao_meshfit::geom::transform_point(&node.world, *point)),
            );
            merged
                .indices
                .extend(part.data.indices.iter().map(|index| index + base));
        }
    }
    if merged.positions.is_empty() {
        return Err(format!("{path}: no node carries a mesh"));
    }
    Ok(merged)
}

fn parse_ops_f32(text: &str, what: &str) -> CliResult<f32> {
    text.parse::<f32>()
        .map_err(|_| format!("{what}: `{text}` is not a number"))
}

/// The welded census + measures of a primitive, in the
/// bench checker's vocabulary: vertex/face counts after
/// the weld, boundary and non-manifold edge counts,
/// signed volume, surface area, bounding box, and the B1
/// certificate state.
fn ops_stats(data: &torogao_meshfit::geom::PrimitiveData) -> CliResult<serde_json::Value> {
    let welded = torogao_meshfit::ops::weld(data).map_err(|err| err.to_string())?;
    let edges = torogao_meshfit::selector::derived_edges(&welded);
    let mut incidence: std::collections::BTreeMap<[u32; 2], usize> =
        std::collections::BTreeMap::new();
    for triangle in welded.indices.chunks_exact(3) {
        for corner in 0..3 {
            let (a, b) = (triangle[corner], triangle[(corner + 1) % 3]);
            *incidence
                .entry(if a < b { [a, b] } else { [b, a] })
                .or_default() += 1;
        }
    }
    let boundary = incidence.values().filter(|&&count| count == 1).count();
    let nonmanifold = incidence.values().filter(|&&count| count > 2).count();
    let positions: Vec<[f64; 3]> = welded
        .positions
        .iter()
        .map(|p| [f64::from(p[0]), f64::from(p[1]), f64::from(p[2])])
        .collect();
    let mut volume = 0.0f64;
    let mut area = 0.0f64;
    for triangle in welded.indices.chunks_exact(3) {
        let (a, b, c) = (
            positions[triangle[0] as usize],
            positions[triangle[1] as usize],
            positions[triangle[2] as usize],
        );
        let ab = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let ac = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
        let cross = [
            ab[1] * ac[2] - ab[2] * ac[1],
            ab[2] * ac[0] - ab[0] * ac[2],
            ab[0] * ac[1] - ab[1] * ac[0],
        ];
        volume += (a[0] * cross[0] + a[1] * cross[1] + a[2] * cross[2]) / 6.0;
        area += 0.5 * (cross[0] * cross[0] + cross[1] * cross[1] + cross[2] * cross[2]).sqrt();
    }
    let (min, max) = torogao_meshfit::geom::bounds(&welded.positions);
    let certificate = torogao_meshfit::cert::certify(&welded);
    Ok(serde_json::json!({
        "vertices": welded.positions.len(),
        "faces": welded.indices.len() / 3,
        "edges": edges.len(),
        "boundary_edges": boundary,
        "nonmanifold_edges": nonmanifold,
        "signed_volume": volume,
        "area": area,
        "bbox_min": min,
        "bbox_max": max,
        "certified": certificate.is_ok(),
        "fingerprint": certificate.ok().map(|cert| cert.fingerprint),
    }))
}

fn cmd_ops(args: &[String]) -> CliResult<u8> {
    let usage = "usage: meshfit ops <boolean <union|cut|intersect> <a.glb> <b.glb> <out.glb> | bevel <width> <segments> <in.glb> <out.glb> [selector-expr] | solidify <thickness> <in.glb> <out.glb> | array <count> <dx> <dy> <dz> <in.glb> <out.glb> | stats <in.glb>>";
    let sub = args.first().map(String::as_str).ok_or(usage)?;
    let rest = &args[1..];
    match sub {
        "boolean" => {
            let op = match rest.first().map(String::as_str) {
                Some("union") => BooleanOp::Union,
                Some("cut") => BooleanOp::Cut,
                Some("intersect") => BooleanOp::Intersect,
                _ => return Err(usage.to_string()),
            };
            let a = load_world_primitive(rest.get(1).ok_or(usage)?)?;
            let b = load_world_primitive(rest.get(2).ok_or(usage)?)?;
            let out = boolean(&a, &b, op).map_err(|err| err.to_string())?;
            write_part_glb(rest.get(3).ok_or(usage)?, "boolean", &out)?;
        }
        "bevel" => {
            let width = parse_ops_f32(rest.first().ok_or(usage)?, "bevel width")?;
            let segments: u32 = rest
                .get(1)
                .ok_or(usage)?
                .parse()
                .map_err(|_| "bevel segments: not a count".to_string())?;
            let data = load_world_primitive(rest.get(2).ok_or(usage)?)?;
            let target = match rest.get(4) {
                Some(expr) => {
                    EdgeTarget::Selector(Selector::parse(expr).map_err(|err| err.to_string())?)
                }
                None => EdgeTarget::Sharp {
                    min_angle_deg: 30.0,
                },
            };
            let out = bevel(
                &data,
                &BevelSpec {
                    width_m: width,
                    segments,
                    target,
                },
            )
            .map_err(|err| err.to_string())?;
            write_part_glb(rest.get(3).ok_or(usage)?, "bevel", &out)?;
        }
        "solidify" => {
            let thickness = parse_ops_f32(rest.first().ok_or(usage)?, "solidify thickness")?;
            let data = load_world_primitive(rest.get(1).ok_or(usage)?)?;
            let out = solidify(
                &data,
                &SolidifySpec {
                    thickness_m: thickness,
                },
            )
            .map_err(|err| err.to_string())?;
            write_part_glb(rest.get(2).ok_or(usage)?, "solidify", &out)?;
        }
        "array" => {
            let count: u32 = rest
                .first()
                .ok_or(usage)?
                .parse()
                .map_err(|_| "array count: not a count".to_string())?;
            let offset = [
                parse_ops_f32(rest.get(1).ok_or(usage)?, "array dx")?,
                parse_ops_f32(rest.get(2).ok_or(usage)?, "array dy")?,
                parse_ops_f32(rest.get(3).ok_or(usage)?, "array dz")?,
            ];
            let data = load_world_primitive(rest.get(4).ok_or(usage)?)?;
            let out = array(&data, &ArraySpec { count, offset }).map_err(|err| err.to_string())?;
            write_part_glb(rest.get(5).ok_or(usage)?, "array", &out)?;
        }
        "stats" => {
            let data = load_world_primitive(rest.first().ok_or(usage)?)?;
            print_json(&ops_stats(&data)?)?;
        }
        _ => return Err(usage.to_string()),
    }
    Ok(0)
}

/// Merge a document's parts into one world-space position /
/// index set (node world transforms applied per part; a mesh
/// instanced by several nodes takes its first node's
/// transform). The remesh stage works on merged world
/// geometry, as the spike harness did.
fn merged_world_geometry(
    doc: &torogao_meshfit::glb::GlbDocument,
) -> CliResult<(Vec<[f32; 3]>, Vec<u32>)> {
    let parts = torogao_meshfit::geom::extract_parts(doc).map_err(|err| err.to_string())?;
    let nodes = torogao_meshfit::geom::node_world_transforms(doc).map_err(|err| err.to_string())?;
    let mut world_by_mesh: HashMap<usize, [f32; 16]> = HashMap::new();
    for node in &nodes {
        if let Some(mesh_index) = node.mesh {
            world_by_mesh.entry(mesh_index).or_insert(node.world);
        }
    }
    let mut positions: Vec<[f32; 3]> = Vec::new();
    let mut indices: Vec<u32> = Vec::new();
    for part in &parts {
        let base = u32::try_from(positions.len())
            .map_err(|_| "merged vertex count overflows u32".to_string())?;
        let matrix = world_by_mesh.get(&part.mesh_index);
        for point in &part.data.positions {
            let placed = match matrix {
                Some(world) => torogao_meshfit::geom::transform_point(world, *point),
                None => *point,
            };
            positions.push(placed);
        }
        indices.extend(part.data.indices.iter().map(|index| index + base));
    }
    Ok((positions, indices))
}

fn cmd_remesh(args: &[String]) -> CliResult<()> {
    let flags = parse_flags(args);
    let donor_path = args
        .first()
        .ok_or("usage: meshfit remesh <donor.glb> --cell-mm 2.4 --out-dir DIR")?;
    let cell_mm: f32 = flag(&flags, "cell-mm")?
        .parse()
        .map_err(|_| "--cell-mm is not a number".to_string())?;
    let out_dir = flag(&flags, "out-dir")?;
    let bytes = io_read(donor_path)?;
    let doc = torogao_meshfit::glb::GlbDocument::parse(&bytes).map_err(|err| err.to_string())?;
    let (positions, indices) = merged_world_geometry(&doc)?;
    let output = run_stage(
        &positions,
        &indices,
        &RemeshOptions {
            cell_m: cell_mm / 1000.0,
            close: true,
        },
    )
    .map_err(|err| err.to_string())?;
    std::fs::create_dir_all(out_dir).map_err(|err| format!("create {out_dir}: {err}"))?;
    let body_bytes = subsets_glb_bytes(&[("body", &output.body)]);
    let whole_bytes = subsets_glb_bytes(&[("whole", &output.whole)]);
    let donor_body_bytes = subsets_glb_bytes(&[("donor-body", &output.donor_body)]);
    let sheet_refs: Vec<(String, &torogao_meshfit::remesh::SubsetMesh)> = output
        .sheet_parts
        .iter()
        .enumerate()
        .map(|(index, part)| (format!("sheet-{index:04}"), part))
        .collect();
    let sheet_part_refs: Vec<(&str, &torogao_meshfit::remesh::SubsetMesh)> = sheet_refs
        .iter()
        .map(|(name, part)| (name.as_str(), *part))
        .collect();
    let sheets_bytes = subsets_glb_bytes(&sheet_part_refs);
    io_write(&format!("{out_dir}/body.glb"), &body_bytes)?;
    io_write(&format!("{out_dir}/whole.glb"), &whole_bytes)?;
    io_write(&format!("{out_dir}/donor-body.glb"), &donor_body_bytes)?;
    io_write(&format!("{out_dir}/sheets.glb"), &sheets_bytes)?;
    let file_record = |bytes: &[u8], subset: &torogao_meshfit::remesh::SubsetMesh| {
        serde_json::json!({
            "bytes": bytes.len(),
            "sha256": torogao_meshfit::hash::sha256_hex(bytes),
            "geometry_hash": geometry_hash(&subset.positions, &subset.indices),
        })
    };
    print_json(&serde_json::json!({
        "report": output.report,
        "outputs": {
            "body": file_record(&body_bytes, &output.body),
            "whole": file_record(&whole_bytes, &output.whole),
            "donor_body": file_record(&donor_body_bytes, &output.donor_body),
            "sheets": {
                "bytes": sheets_bytes.len(),
                "sha256": torogao_meshfit::hash::sha256_hex(&sheets_bytes),
                "components": output.sheet_parts.len(),
            },
        },
    }))
}

fn cmd_quadretopo(args: &[String]) -> CliResult<()> {
    let flags = parse_flags(args);
    let donor_path = args
        .first()
        .ok_or("usage: meshfit quadretopo <donor.glb> [--target-faces N] --out <out.glb>")?;
    let target_faces: usize = match flag(&flags, "target-faces") {
        Ok(value) => value
            .parse()
            .map_err(|_| "--target-faces is not a number".to_string())?,
        Err(_) => torogao_meshfit::quadretopo::TARGET_FACES_DEFAULT,
    };
    let out_path = flag(&flags, "out")?;
    let bytes = io_read(donor_path)?;
    let doc = torogao_meshfit::glb::GlbDocument::parse(&bytes).map_err(|err| err.to_string())?;
    let (positions, indices) = merged_world_geometry(&doc)?;
    let output = run_quadretopo(&positions, &indices, &QuadRetopoOptions { target_faces })
        .map_err(|err| err.to_string())?;
    let triangulated = output.mesh.triangulated();
    let out_bytes = subsets_glb_bytes(&[("quadretopo", &triangulated)]);
    io_write(out_path, &out_bytes)?;
    print_json(&serde_json::json!({
        "report": output.report,
        "output": {
            "bytes": out_bytes.len(),
            "sha256": torogao_meshfit::hash::sha256_hex(&out_bytes),
            "geometry_hash": geometry_hash(&triangulated.positions, &triangulated.indices),
        },
    }))
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(command) = args.first() else {
        eprintln!(
            "usage: meshfit <intake|trellis-intake|remesh|quadretopo|cas-compare|derive-anchors|segment|lod|run|refine|run-target|targetset|proportions|regions|ceiling|conform|separate|battery|facestate|review-init|review-show|review-adjust|review-undo|review-verify|review-export|frames|meshroom-probe|generate|genstudio|retopo|unwrap|ops> ..."
        );
        return ExitCode::from(1);
    };
    let rest = &args[1..];
    let result: CliResult<u8> = match command.as_str() {
        "intake" => cmd_intake(rest).map(|()| 0),
        "remesh" => cmd_remesh(rest).map(|()| 0),
        "quadretopo" => cmd_quadretopo(rest).map(|()| 0),
        "cas-compare" => cmd_cas_compare(rest).map(|()| 0),
        "targetset" => cmd_targetset(rest).map(|()| 0),
        "proportions" => cmd_proportions(rest).map(|()| 0),
        "regions" => cmd_regions(rest).map(|()| 0),
        "ceiling" => cmd_ceiling(rest),
        "conform" => cmd_conform(rest).map(|()| 0),
        "segment" => cmd_segment(rest).map(|()| 0),
        "lod" => cmd_lod(rest).map(|()| 0),
        "separate" => cmd_separate(rest).map(|()| 0),
        "run-target" => cmd_run_target(rest),
        "battery" => cmd_battery(rest).map(|()| 0),
        "stage-fit" => cmd_stage_fit(rest).map(|()| 0),
        "stage-conform" => cmd_stage_conform(rest).map(|()| 0),
        "stage-transfer" => cmd_stage_transfer(rest).map(|()| 0),
        "stage-morphs" => cmd_stage_morphs(rest).map(|()| 0),
        "facestate" => cmd_facestate(rest).map(|()| 0),
        "run" => cmd_run(rest),
        "refine" => cmd_refine(rest),
        "review-init" => cmd_review_init(rest).map(|()| 0),
        "review-show" => cmd_review_show(rest).map(|()| 0),
        "review-adjust" => cmd_review_adjust(rest).map(|()| 0),
        "review-undo" => cmd_review_undo(rest).map(|()| 0),
        "review-verify" => cmd_review_verify(rest).map(|()| 0),
        "review-export" => cmd_review_export(rest).map(|()| 0),
        "frames" => cmd_frames(rest).map(|()| 0),
        "meshroom-probe" => print_json(&photogrammetry::probe()).map(|()| 0),
        "generate" => cmd_generate(rest).map(|()| 0),
        "genstudio" => cmd_genstudio(rest).map(|()| 0),
        "trellis-intake" => cmd_trellis_intake(rest).map(|()| 0),
        "derive-anchors" => cmd_derive_anchors(rest).map(|()| 0),
        "retopo" => cmd_retopo(rest),
        "unwrap" => cmd_unwrap(rest),
        "ops" => cmd_ops(rest),
        other => Err(format!("unknown subcommand {other}")),
    };
    match result {
        Ok(code) => ExitCode::from(code),
        Err(message) => {
            eprintln!("meshfit: {message}");
            ExitCode::from(1)
        }
    }
}
