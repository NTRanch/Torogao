use std::process::ExitCode;
fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    if args.len() != 3 { eprintln!("usage: wave1 <check|census|roundtrip> <file>"); return ExitCode::from(2); }
    let text = match std::fs::read_to_string(&args[2]) { Ok(t) => t, Err(e) => { eprintln!("read: {}", e); return ExitCode::from(2); } };
    let enc = match wave1::parse(&text) { Ok(e) => e, Err(e) => { eprintln!("parse: {}", e); return ExitCode::from(1); } };
    match args[1].as_str() {
        "check" => match enc.validate() { Ok(()) => { println!("ok {}", enc.name); ExitCode::SUCCESS }, Err(e) => { eprintln!("refused: {}", e); ExitCode::from(1) } },
        "census" => match wave1::census(&enc) { Ok(c) => { print!("{}", c); ExitCode::SUCCESS }, Err(e) => { eprintln!("refused: {}", e); ExitCode::from(1) } },
        "roundtrip" => { let c = enc.to_canonical(); if c == text { println!("byte-identical"); ExitCode::SUCCESS } else { eprintln!("differs"); ExitCode::from(1) } }
        _ => { eprintln!("unknown command"); ExitCode::from(2) }
    }
}
