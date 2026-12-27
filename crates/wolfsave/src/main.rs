use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("verify") => verify(&args[2..]),
        Some("key") => {
            let hex: String = wolfsave::KEY.iter().map(|b| format!("{b:02x}")).collect();
            println!("{hex}");
            ExitCode::SUCCESS
        }
        _ => {
            eprintln!("usage: wolfsave verify --data <SaveDir> --out <OutDir> | wolfsave key");
            ExitCode::FAILURE
        }
    }
}

fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.windows(2).find(|w| w[0] == name).map(|w| w[1].clone())
}

fn verify(args: &[String]) -> ExitCode {
    let (Some(data), Some(out)) = (arg_value(args, "--data"), arg_value(args, "--out")) else {
        eprintln!("verify requires --data and --out");
        return ExitCode::FAILURE;
    };
    let mut entries: Vec<_> = match std::fs::read_dir(&data) {
        Ok(rd) => rd.filter_map(Result::ok).collect(),
        Err(e) => {
            eprintln!("cannot read {data}: {e}");
            return ExitCode::FAILURE;
        }
    };
    entries.sort_by_key(|e| e.file_name());
    if let Err(e) = std::fs::create_dir_all(&out) {
        eprintln!("cannot create {out}: {e}");
        return ExitCode::FAILURE;
    }
    let mut ok = 0usize;
    let mut failed = 0usize;
    for entry in entries {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        let cipher = match std::fs::read(&path) {
            Ok(c) => c,
            Err(e) => {
                eprintln!("{name}: read failed: {e}");
                failed += 1;
                continue;
            }
        };
        match wolfsave::parse_save(&cipher) {
            Ok(parsed) => {
                // Round-trip gate: decode -> section map -> reassemble
                // -> re-encode must reproduce the input byte-for-byte.
                let plain = wolfsave::apply_keystream(&cipher);
                let rt = wolfsave::reassemble(&parsed.sections, &plain)
                    .map(|back| wolfsave::apply_keystream(&back) == cipher)
                    .unwrap_or(false);
                if !rt {
                    eprintln!("{name}: round-trip mismatch");
                    failed += 1;
                    continue;
                }
                let doc = serde_json::json!({
                    "format": "wolf_pro_save",
                    "source_file": name,
                    "source_len": parsed.source_len,
                    "zero_bytes": parsed.zero_bytes,
                    "small_i32_words": parsed.small_i32_words,
                    "total_i32_words": parsed.total_i32_words,
                    "round_trip": "byte_identical",
                    "sections": parsed.sections,
                });
                let out_path = format!("{out}/{name}.json");
                match serde_json::to_string_pretty(&doc)
                    .ok()
                    .and_then(|s| std::fs::write(&out_path, s).ok())
                {
                    Some(()) => {
                        println!(
                            "OK {name} ({} bytes, {} sections)",
                            parsed.source_len,
                            parsed.sections.len()
                        );
                        ok += 1;
                    }
                    None => {
                        eprintln!("{name}: cannot write {out_path}");
                        failed += 1;
                    }
                }
            }
            Err(e) => {
                eprintln!("{name}: {e}");
                failed += 1;
            }
        }
    }
    println!("{ok} ok, {failed} failed");
    if failed == 0 && ok > 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
