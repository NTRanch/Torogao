// SPDX-License-Identifier: BSD-2-Clause
// Copyright (c) 2026, Nice Thoughts Ranch

//! The brush-spec CLI (Grill Build 5 dual-usability
//! surface, code side): print the canonical JSON of a
//! stroke spec built through the torogao-paint API. The
//! ardor inspection crate's `spec` verb emits the
//! identical bytes for the identical stroke — that
//! byte-identity is the dual-usability gate.
//!
//! Usage: brush-spec [--brush NAME] [--seed N]
//!        [--color R,G,B,A] [--line X1,Y1,X2,Y2]
//! Exit codes: 0 ok, 2 usage, 3 failure.

use std::process::ExitCode;

use torogao_paint::brush::{PathPiece, StrokeSpec, spec_to_canonical_json, standard_brush};

fn main() -> ExitCode {
    match run() {
        Ok(text) => {
            println!("{text}");
            ExitCode::SUCCESS
        }
        Err((code, message)) => {
            eprintln!("brush-spec: {message}");
            ExitCode::from(code)
        }
    }
}

fn run() -> Result<String, (u8, String)> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut brush_name = "pen".to_string();
    let mut seed: u64 = 7;
    let mut color: [u8; 4] = [0, 0, 0, 255];
    let mut line: [f64; 4] = [10.0, 10.0, 90.0, 10.0];
    let mut i = 0;
    while i < args.len() {
        let value = |i: &mut usize| -> Result<String, (u8, String)> {
            *i += 1;
            args.get(*i)
                .cloned()
                .ok_or_else(|| (2u8, "missing value".to_string()))
        };
        match args[i].as_str() {
            "--brush" => brush_name = value(&mut i)?,
            "--seed" => {
                seed = value(&mut i)?
                    .parse()
                    .map_err(|_| (2u8, "seed is not a u64".to_string()))?
            }
            "--color" => {
                let text = value(&mut i)?;
                let parts: Vec<&str> = text.split(',').collect();
                if parts.len() != 4 {
                    return Err((2, "color wants R,G,B,A".to_string()));
                }
                for (slot, part) in color.iter_mut().zip(parts) {
                    *slot = part
                        .parse()
                        .map_err(|_| (2u8, "color channel is not a u8".to_string()))?;
                }
            }
            "--line" => {
                let text = value(&mut i)?;
                let parts: Vec<&str> = text.split(',').collect();
                if parts.len() != 4 {
                    return Err((2, "line wants X1,Y1,X2,Y2".to_string()));
                }
                for (slot, part) in line.iter_mut().zip(parts) {
                    *slot = part
                        .parse()
                        .map_err(|_| (2u8, "line coordinate is not a number".to_string()))?;
                }
            }
            other => return Err((2, format!("unknown argument {other}"))),
        }
        i += 1;
    }
    let brush = standard_brush(&brush_name)
        .ok_or_else(|| (3u8, format!("unknown standard brush {brush_name}")))?;
    let spec = StrokeSpec {
        pieces: vec![PathPiece::Line {
            from: [line[0], line[1]],
            to: [line[2], line[3]],
            pressure_start: 1.0,
            pressure_end: 1.0,
        }],
        brush,
        seed,
        color,
        transform: None,
    };
    spec_to_canonical_json(&spec).map_err(|err| (3u8, err.to_string()))
}
