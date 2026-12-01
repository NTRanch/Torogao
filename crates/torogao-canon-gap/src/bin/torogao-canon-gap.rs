//! `torogao-canon-gap` — census and governed fills for torogao
//! character canon specs. See the library docs for the governance;
//! this binary is the hand/code dual surface over it.
//!
//! Commands:
//!   census            --spec <path> [--fac <path>] [--surface <path>] [--out <path>]
//!   fill-palette      --spec <path> [--lane <id>] [--record <path>]
//!   fill-palette-values --spec <path> --slot <name> --value r,g,b,a
//!                     --class <MEASURED|DERIVED|AUTHORED> --source <text> --note <text>
//!   fill-morph        --spec <path> --name <Fac_...> (--artefact <json> | --artefact-file <path>)
//!   fill-block        --spec <path> --name <block> --content-file <path> --note <text>
//!   fill-measurement  --spec <path> --name <measurement>   (always refused, by name)
//!   fill-measurement-evidence --spec <path> --evidence-file <path>
//!   fill-cup-bindings --spec <path> --bindings-file <path>
//!   reconcile-cup     --spec <path> --reconciliation-file <path>
//!   unbind-cup        --spec <path> --unbind-file <path>
//!   remove-fills      --spec <path>

use std::process::ExitCode;

use serde_json::Value;
use torogao_canon_gap::pyjson;
use torogao_canon_gap::{
    census, fill_block, fill_cup_bindings, fill_measurement, fill_measurement_evidence,
    fill_morph, fill_palette, fill_palette_values, reconcile_cup, remove_fills,
    unbind_cup,
    sha256_hex, surface, DEFAULT_LANE, DEFAULT_RECORD,
};

struct Args(Vec<String>);

impl Args {
    fn get(&self, flag: &str) -> Option<String> {
        self.0
            .windows(2)
            .find(|w| w[0] == flag)
            .map(|w| w[1].clone())
    }
    fn has(&self, flag: &str) -> bool {
        self.0.iter().any(|a| a == flag)
    }
}

fn load_spec(path: &str) -> Result<(Vec<u8>, Value), String> {
    let raw = std::fs::read(path).map_err(|e| format!("read {path}: {e}"))?;
    let spec = serde_json::from_slice(&raw).map_err(|e| format!("parse {path}: {e}"))?;
    Ok((raw, spec))
}

fn write_spec(path: &str, spec: &Value) -> Result<String, String> {
    let bytes = pyjson::dumps(spec).into_bytes();
    let hash = sha256_hex(&bytes);
    std::fs::write(path, &bytes).map_err(|e| format!("write {path}: {e}"))?;
    Ok(hash)
}

fn py_list(names: &[String]) -> String {
    let inner: Vec<String> = names.iter().map(|n| format!("'{n}'")).collect();
    format!("[{}]", inner.join(", "))
}

fn parse_rgba(text: &str) -> Result<Value, String> {
    let mut parts = Vec::new();
    for tok in text.split(',') {
        let tok = tok.trim();
        if !tok.contains(['.', 'e', 'E']) {
            if let Ok(i) = tok.parse::<i64>() {
                parts.push(Value::from(i));
                continue;
            }
        }
        let f: f64 = tok
            .parse()
            .map_err(|_| format!("bad colour component {tok}"))?;
        parts.push(serde_json::json!(f));
    }
    if parts.len() != 4 {
        return Err(format!("colour needs 4 components, got {}", parts.len()));
    }
    Ok(Value::Array(parts))
}

fn run() -> Result<(), String> {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let cmd = argv.first().cloned().unwrap_or_default();
    let args = Args(argv.into_iter().skip(1).collect());
    let lane = args
        .get("--lane")
        .unwrap_or_else(|| DEFAULT_LANE.to_string());
    let record = args
        .get("--record")
        .unwrap_or_else(|| DEFAULT_RECORD.to_string());
    let surf = match args.get("--surface") {
        Some(path) => {
            let raw = std::fs::read(&path).map_err(|e| format!("read {path}: {e}"))?;
            serde_json::from_slice(&raw).map_err(|e| format!("parse {path}: {e}"))?
        }
        None => surface(),
    };

    match cmd.as_str() {
        "census" => {
            let spec = match args.get("--spec") {
                Some(p) => Some(load_spec(&p)?.1),
                None => None,
            };
            let fac: Option<Vec<String>> = match args.get("--fac") {
                Some(p) => {
                    let raw = std::fs::read(&p).map_err(|e| format!("read {p}: {e}"))?;
                    let v: Value =
                        serde_json::from_slice(&raw).map_err(|e| format!("parse {p}: {e}"))?;
                    Some(
                        v.as_array()
                            .map(|a| {
                                a.iter()
                                    .filter_map(|x| x.as_str().map(|s| s.to_string()))
                                    .collect()
                            })
                            .unwrap_or_default(),
                    )
                }
                None => None,
            };
            let out = census(spec.as_ref(), fac.as_ref(), &surf);
            let text = pyjson::dumps(&out);
            if let Some(p) = args.get("--out") {
                std::fs::write(&p, format!("{text}\n"))
                    .map_err(|e| format!("write {p}: {e}"))?;
            }
            println!("{text}");
        }
        "fill-palette" => {
            let path = args.get("--spec").ok_or("--spec required")?;
            let (raw, mut spec) = load_spec(&path)?;
            let pre = sha256_hex(&raw);
            let done = fill_palette(&mut spec, &surf, &pre, &lane, &record)?;
            let hash = write_spec(&path, &spec)?;
            println!("filled: {} | new sha256: {hash}", py_list(&done));
        }
        "fill-palette-values" => {
            let path = args.get("--spec").ok_or("--spec required")?;
            let slot = args.get("--slot").ok_or("--slot required")?;
            let value = parse_rgba(&args.get("--value").ok_or("--value required")?)?;
            let class = args.get("--class").ok_or("--class required")?;
            let source = args.get("--source").ok_or("--source required")?;
            let note = args.get("--note").ok_or("--note required")?;
            let (raw, mut spec) = load_spec(&path)?;
            let pre = sha256_hex(&raw);
            let done = fill_palette_values(
                &mut spec, &pre, &lane, &record, &slot, value, &class, &source, &note,
            )?;
            let hash = write_spec(&path, &spec)?;
            println!("filled: {} | new sha256: {hash}", py_list(&done));
        }
        "fill-morph" => {
            let path = args.get("--spec").ok_or("--spec required")?;
            let name = args.get("--name").ok_or("--name required")?;
            let artefact: Value = if let Some(s) = args.get("--artefact") {
                serde_json::from_str(&s).map_err(|e| format!("parse --artefact: {e}"))?
            } else if let Some(p) = args.get("--artefact-file") {
                let raw = std::fs::read(&p).map_err(|e| format!("read {p}: {e}"))?;
                serde_json::from_slice(&raw).map_err(|e| format!("parse {p}: {e}"))?
            } else {
                return Err("--artefact or --artefact-file required".to_string());
            };
            let (raw, mut spec) = load_spec(&path)?;
            let pre = sha256_hex(&raw);
            let done = fill_morph(&mut spec, &pre, &lane, &record, &name, artefact)?;
            let hash = write_spec(&path, &spec)?;
            println!("filled: {} | new sha256: {hash}", py_list(&done));
        }
        "fill-block" => {
            let path = args.get("--spec").ok_or("--spec required")?;
            let name = args.get("--name").ok_or("--name required")?;
            let content_path = args.get("--content-file").ok_or("--content-file required")?;
            let note = args.get("--note").ok_or("--note required")?;
            let raw_c = std::fs::read(&content_path)
                .map_err(|e| format!("read {content_path}: {e}"))?;
            let content: Value = serde_json::from_slice(&raw_c)
                .map_err(|e| format!("parse {content_path}: {e}"))?;
            let (raw, mut spec) = load_spec(&path)?;
            let pre = sha256_hex(&raw);
            let done = fill_block(&mut spec, &surf, &pre, &lane, &record, &name, content, &note)?;
            let hash = write_spec(&path, &spec)?;
            println!("filled: {} | new sha256: {hash}", py_list(&done));
        }
        "fill-measurement" => {
            let name = args.get("--name").ok_or("--name required")?;
            fill_measurement(&name)?;
        }
        "fill-measurement-evidence" => {
            let path = args.get("--spec").ok_or("--spec required")?;
            let ev_path = args
                .get("--evidence-file")
                .ok_or("--evidence-file required")?;
            let raw_e = std::fs::read(&ev_path)
                .map_err(|e| format!("read {ev_path}: {e}"))?;
            let evidence: Value = serde_json::from_slice(&raw_e)
                .map_err(|e| format!("parse {ev_path}: {e}"))?;
            let (raw, mut spec) = load_spec(&path)?;
            let pre = sha256_hex(&raw);
            let done = fill_measurement_evidence(
                &mut spec, &pre, &lane, &record, evidence,
            )?;
            let hash = write_spec(&path, &spec)?;
            println!("filled: {} | new sha256: {hash}", py_list(&done));
        }
        "fill-cup-bindings" => {
            let path = args.get("--spec").ok_or("--spec required")?;
            let b_path = args
                .get("--bindings-file")
                .ok_or("--bindings-file required")?;
            let raw_b = std::fs::read(&b_path)
                .map_err(|e| format!("read {b_path}: {e}"))?;
            let bindings: Value = serde_json::from_slice(&raw_b)
                .map_err(|e| format!("parse {b_path}: {e}"))?;
            let (raw, mut spec) = load_spec(&path)?;
            let pre = sha256_hex(&raw);
            let done = fill_cup_bindings(&mut spec, &pre, &lane, &record, bindings)?;
            let hash = write_spec(&path, &spec)?;
            println!("filled: {} | new sha256: {hash}", py_list(&done));
        }
        "reconcile-cup" => {
            let path = args.get("--spec").ok_or("--spec required")?;
            let r_path = args
                .get("--reconciliation-file")
                .ok_or("--reconciliation-file required")?;
            let raw_r = std::fs::read(&r_path)
                .map_err(|e| format!("read {r_path}: {e}"))?;
            let rec: Value = serde_json::from_slice(&raw_r)
                .map_err(|e| format!("parse {r_path}: {e}"))?;
            let (raw, mut spec) = load_spec(&path)?;
            let pre = sha256_hex(&raw);
            let done = reconcile_cup(&mut spec, &pre, &lane, &record, rec)?;
            let hash = write_spec(&path, &spec)?;
            println!("filled: {} | new sha256: {hash}", py_list(&done));
        }
        "unbind-cup" => {
            let path = args.get("--spec").ok_or("--spec required")?;
            let u_path = args
                .get("--unbind-file")
                .ok_or("--unbind-file required")?;
            let raw_u = std::fs::read(&u_path)
                .map_err(|e| format!("read {u_path}: {e}"))?;
            let unb: Value = serde_json::from_slice(&raw_u)
                .map_err(|e| format!("parse {u_path}: {e}"))?;
            let (raw, mut spec) = load_spec(&path)?;
            let pre = sha256_hex(&raw);
            let done = unbind_cup(&mut spec, &pre, &lane, &record, unb)?;
            let hash = write_spec(&path, &spec)?;
            println!("filled: {} | new sha256: {hash}", py_list(&done));
        }
        "remove-fills" => {
            let path = args.get("--spec").ok_or("--spec required")?;
            let (_raw, mut spec) = load_spec(&path)?;
            let expect = remove_fills(&mut spec)?;
            let got = write_spec(&path, &spec)?;
            println!(
                "removed fills; sha256 now {got} | pre-fill recorded {expect} | \
                 BYTE-IDENTICAL RESTORE: {}",
                if got == expect { "True" } else { "False" }
            );
        }
        _ => {
            return Err(
                "usage: torogao-canon-gap <census|fill-palette|fill-palette-values|\
                 fill-morph|fill-block|fill-measurement|fill-measurement-evidence|\
                 fill-cup-bindings|reconcile-cup|unbind-cup|remove-fills> [args]"
                    .to_string(),
            );
        }
    }
    let _ = args.has("--help");
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
