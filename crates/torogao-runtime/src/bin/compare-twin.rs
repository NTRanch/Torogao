//! compare-twin: the twin gate's comparison instrument
//! (runtime plan Rung R2). Rust port of gates/compare_twin.py;
//! verdicts and printed output are byte-identical to the
//! Python original on every ground-truth case (seat gt/).
//!
//! Reads `runtime-twin` / `loop-twin` emit reports and judges
//! them in the plan's two tiers:
//!
//! - `tier1 <file...>`: the identity lines (core, corpus hash,
//!   genesis, the per-tick `t1` chain, the checkpoint save hash,
//!   the replay verdict) must be identical in every file. Tier 1
//!   admits no tolerance.
//! - `band <abs> <rel> <file...>`: the Tier 2 numeric check.
//!   Every gauge value (carried as raw bit patterns on `t2v`
//!   lines) is compared across files; the largest absolute and
//!   relative differences are printed as the measurement of
//!   record, and the verdict is PASS when the measured distance
//!   sits inside the band on either leg (the combined-tolerance
//!   rule `torogao_runtime::BandReport::within` implements).
//!   Per-tick digest mismatches are counted and printed as
//!   information: across architectures a digest difference is
//!   the expected shape of a passing band comparison, never the
//!   verdict itself.
//!
//! Exit codes: 0 = verdict PASS; 1 = verdict FAIL, a malformed
//! input line, or a file failure (the Python original exited 1
//! with a traceback for the latter two); 2 = usage.

use std::process::ExitCode;

const IDENT_PREFIXES: [&str; 7] = [
    "core ",
    "corpus-sha ",
    "genesis ",
    "t1 ",
    "save-at ",
    "save-sha ",
    "replay ",
];

const DOC: &str = "compare_twin.py — the twin gate's comparison instrument
(runtime plan Rung R2).

Reads `runtime-twin` / `loop-twin` emit reports and judges
them in the plan's two tiers:

- `tier1 <file...>`: the identity lines (core, corpus hash,
  genesis, the per-tick `t1` chain, the checkpoint save hash,
  the replay verdict) must be identical in every file. Tier 1
  admits no tolerance.
- `band <abs> <rel> <file...>`: the Tier 2 numeric check.
  Every gauge value (carried as raw bit patterns on `t2v`
  lines) is compared across files; the largest absolute and
  relative differences are printed as the measurement of
  record, and the verdict is PASS when the measured distance
  sits inside the band on either leg (the combined-tolerance
  rule `torogao_runtime::BandReport::within` implements).
  Per-tick digest mismatches are counted and printed as
  information: across architectures a digest difference is
  the expected shape of a passing band comparison, never the
  verdict itself.
";

struct Loaded {
    ident: Vec<String>,
    // Insertion-ordered gauge values, mirroring the Python dict.
    values: Vec<((i64, String), f64)>,
    digests: Vec<(i64, String)>,
}

fn load(path: &str) -> Result<Loaded, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
    let mut out = Loaded {
        ident: Vec::new(),
        values: Vec::new(),
        digests: Vec::new(),
    };
    for line in text.split('\n') {
        // Python read().splitlines() drops a trailing empty piece;
        // an empty line matches no branch below, so iterating the
        // extra piece from split('\n') is equivalent.
        if IDENT_PREFIXES.iter().any(|p| line.starts_with(p)) {
            out.ident.push(line.to_string());
        }
        let parts: Vec<&str> = line.split(' ').collect();
        if parts[0] == "t2v" && parts.len() == 4 {
            let tick: i64 = parts[1]
                .parse()
                .map_err(|_| format!("{path}: bad t2v tick in {line:?}"))?;
            let bits = u64::from_str_radix(parts[3], 16)
                .map_err(|_| format!("{path}: bad t2v bits in {line:?}"))?;
            // Python: struct.unpack(">d", bytes.fromhex(h)) — the
            // hex is the big-endian byte form of the f64 bits.
            let value = f64::from_bits(bits);
            let key = (tick, parts[2].to_string());
            match out.values.iter_mut().find(|(k, _)| *k == key) {
                Some(slot) => slot.1 = value,
                None => out.values.push((key, value)),
            }
        } else if parts[0] == "t2" && parts.len() == 3 {
            let tick: i64 = parts[1]
                .parse()
                .map_err(|_| format!("{path}: bad t2 tick in {line:?}"))?;
            match out.digests.iter_mut().find(|(t, _)| *t == tick) {
                Some(slot) => slot.1 = parts[2].to_string(),
                None => out.digests.push((tick, parts[2].to_string())),
            }
        }
    }
    Ok(out)
}

fn lookup<'a>(values: &'a [((i64, String), f64)], key: &(i64, String)) -> Option<&'a f64> {
    values.iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

/// Format like Python's `{:.3e}` / `{:.1e}`: mantissa with the
/// given precision, exponent signed and at least two digits.
fn sci(x: f64, prec: usize) -> String {
    let s = format!("{:.*e}", prec, x);
    let (mant, exp) = s.split_once('e').expect("LowerExp always contains e");
    let exp: i32 = exp.parse().expect("exponent is an integer");
    format!("{mant}e{exp:+03}")
}

fn tier1(paths: &[String]) -> Result<u8, String> {
    let reference = load(&paths[0])?.ident;
    let mut ok = true;
    for path in &paths[1..] {
        let ident = load(path)?.ident;
        if ident != reference {
            ok = false;
            println!("TIER1 MISMATCH: {path} differs from {}", paths[0]);
        }
    }
    println!("{}", if ok { "TIER1 PASS" } else { "TIER1 FAIL" });
    Ok(if ok { 0 } else { 1 })
}

fn band(abs_band: f64, rel_band: f64, paths: &[String]) -> Result<u8, String> {
    let reference = load(&paths[0])?;
    let mut max_abs = 0.0f64;
    let mut max_rel = 0.0f64;
    let mut compared = 0usize;
    let mut digest_mismatches = 0usize;
    for path in &paths[1..] {
        let other = load(path)?;
        for (tick, digest) in &reference.digests {
            let other_digest = other
                .digests
                .iter()
                .find(|(t, _)| t == tick)
                .map(|(_, d)| d.as_str());
            if other_digest != Some(digest.as_str()) {
                digest_mismatches += 1;
            }
        }
        for (key, ref_value) in &reference.values {
            let Some(other_value) = lookup(&other.values, key) else {
                println!(
                    "BAND FAIL: gauge ({}, '{}') missing from {path}",
                    key.0, key.1
                );
                return Ok(1);
            };
            let diff = (ref_value - other_value).abs();
            let scale = ref_value.abs().max(other_value.abs());
            let rel = if scale > 0.0 { diff / scale } else { 0.0 };
            compared += 1;
            if diff > max_abs {
                max_abs = diff;
            }
            if rel > max_rel {
                max_rel = rel;
            }
        }
    }
    let within = max_abs <= abs_band || max_rel <= rel_band;
    println!(
        "BAND gauges_compared={compared} digest_mismatch_ticks={digest_mismatches} max_abs={} max_rel={} band_abs={} band_rel={}",
        sci(max_abs, 3),
        sci(max_rel, 3),
        sci(abs_band, 1),
        sci(rel_band, 1)
    );
    println!("{}", if within { "BAND PASS" } else { "BAND FAIL" });
    Ok(if within { 0 } else { 1 })
}

fn run(argv: &[String]) -> Result<u8, String> {
    if argv.len() >= 3 && argv[1] == "tier1" {
        return tier1(&argv[2..]);
    }
    if argv.len() >= 5 && argv[1] == "band" {
        let abs_band: f64 = argv[2]
            .parse()
            .map_err(|_| format!("bad band abs {:?}", argv[2]))?;
        let rel_band: f64 = argv[3]
            .parse()
            .map_err(|_| format!("bad band rel {:?}", argv[3]))?;
        return band(abs_band, rel_band, &argv[4..]);
    }
    println!("{DOC}");
    Ok(2)
}

fn main() -> ExitCode {
    let argv: Vec<String> = std::env::args().collect();
    match run(&argv) {
        Ok(code) => ExitCode::from(code),
        Err(e) => {
            eprintln!("compare-twin: {e}");
            ExitCode::from(1)
        }
    }
}
