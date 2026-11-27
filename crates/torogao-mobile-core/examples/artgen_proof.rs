//! Headless end-to-end proof for the mobile art-gen lane
//! (Commission B): attests in a scratch session, originates
//! one Prima candidate through the facade → wai seat, then
//! edits it (faithful, fixed seed) through the facade →
//! edit engine → edit-local.py, and prints the filed
//! provenance for both artefacts.
//!
//! Usage (on primo, with a facade and an edit engine up):
//!   cargo run -p torogao-mobile-core --example artgen_proof -- \
//!       --facade http://127.0.0.1:8195 --dir /tmp/artgen-proof-data
//!
//! The directory must be fresh (the facade URL is the
//! session's first-run default seat). Exits non-zero on any
//! failure; each job is bounded by the client's own poll
//! deadline plus margin. No audio anywhere: this harness is
//! silent by construction.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use torogao_mobile_core::Session;
use torogao_mobile_core::edit::{EditMode, MaskSpec};
use torogao_mobile_core::queue::{Job, JobStatus};

fn wait_done(session: &Session, id: u64, what: &str) -> Job {
    let deadline = Instant::now() + Duration::from_secs(1500);
    loop {
        let jobs = session.jobs();
        if let Some(job) = jobs.iter().find(|j| j.id == id) {
            match &job.status {
                JobStatus::Done => return job.clone(),
                JobStatus::Failed(msg) => {
                    eprintln!("FAIL: {what} job #{id} failed: {msg}");
                    std::process::exit(1);
                }
                JobStatus::Cancelled => {
                    eprintln!("FAIL: {what} job #{id} was cancelled");
                    std::process::exit(1);
                }
                _ => {}
            }
        }
        if Instant::now() > deadline {
            eprintln!("FAIL: {what} job #{id} did not finish in time");
            std::process::exit(1);
        }
        std::thread::sleep(Duration::from_secs(2));
    }
}

fn main() {
    let mut facade = "http://127.0.0.1:8195".to_string();
    let mut dir = PathBuf::from("/tmp/artgen-proof-data");
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--facade" => facade = args.next().expect("--facade value"),
            "--dir" => dir = PathBuf::from(args.next().expect("--dir value")),
            other => {
                eprintln!("unknown arg {other}");
                std::process::exit(2);
            }
        }
    }
    let session = Session::open(&dir, &facade, "Proof facade").expect("session opens");
    session.attest().expect("attest");
    let seat = session
        .settings()
        .active_seat()
        .map(|s| s.base_url.clone())
        .unwrap_or_default();
    println!("proof seat (facade): {seat}");

    let records = session.records().expect("records list");
    let prima = records
        .iter()
        .find(|r| r.id == "prima")
        .expect("prima record migrated");
    println!(
        "prima record: revision {} hash {}",
        prima.revision,
        prima.record_hash()
    );

    // 1. Origination through the wai seat.
    let gen_id = session
        .enqueue("prima", "standing portrait, soft window light", Some(2701))
        .expect("enqueue generation");
    println!("generation job #{gen_id} queued");
    let gen_job = wait_done(&session, gen_id, "generation");
    let generated = gen_job.entry.expect("generation filed an entry");
    let gen_path = session.gallery().path_of(&generated);
    let gen_len = std::fs::metadata(&gen_path).map(|m| m.len()).unwrap_or(0);
    println!(
        "ORIGINATED {} ({} bytes) route={} class={} seed={} revision={:?}",
        generated.file,
        gen_len,
        generated.route,
        generated.class,
        generated.seed,
        generated.record_revision
    );
    println!("  full_prompt: {}", generated.full_prompt);
    println!("  params: {}", generated.params);
    if gen_len == 0 || generated.route != "origination" || generated.class != "candidate" {
        eprintln!("FAIL: origination artefact/provenance wrong");
        std::process::exit(1);
    }

    // 2. A faithful edit of the candidate through the edit route.
    let edit_id = session
        .enqueue_edit(
            &generated,
            "make the light warmer, golden hour tones",
            EditMode::Faithful,
            Some(2702),
            MaskSpec::default(),
        )
        .expect("enqueue edit");
    println!("edit job #{edit_id} queued");
    let edit_job = wait_done(&session, edit_id, "edit");
    let edited = edit_job.entry.expect("edit filed an entry");
    let edit_path = session.gallery().path_of(&edited);
    let edit_len = std::fs::metadata(&edit_path).map(|m| m.len()).unwrap_or(0);
    println!(
        "EDITED {} ({} bytes) route={} class={} seed={} parent={:?} mode={:?}",
        edited.file,
        edit_len,
        edited.route,
        edited.class,
        edited.seed,
        edited.parent_file,
        edited.edit_mode
    );
    println!("  instruction: {}", edited.full_prompt);
    println!("  params: {}", edited.params);
    if edit_len == 0
        || edited.route != "edit"
        || edited.class != "candidate"
        || edited.parent_file.as_deref() != Some(generated.file.as_str())
    {
        eprintln!("FAIL: edit artefact/provenance wrong");
        std::process::exit(1);
    }
    println!("PROOF OK");
}
