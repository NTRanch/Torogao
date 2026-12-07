//! `motion-clip-eval` — the sampling gate tool for
//! `torogao-motion-clip/2` documents: parse with the
//! evaluator of record ([`torogao_format::motion_clip_eval`])
//! and print a digest over the sampled channel values, so
//! two evaluators (or two builds of this one) can be compared
//! frame-for-frame without eyeballing numbers.
//!
//! Usage:
//!   motion-clip-eval <file>
//!       Digest over the integer frames of the clip's range.
//!   motion-clip-eval --step <f64> <file>
//!       Digest over samples from range start to range end at
//!       the given frame step (fractional sampling included).
//!   motion-clip-eval --dump <path> <file>
//!       Also write every sampled value (shortest-roundtrip
//!       decimal, one channel per line) to <path> for exact
//!       diffing.
//!
//! Digest spec: SHA-256 over frames in ascending order; per
//! frame, per channel in file order, per value component,
//! the component quantized as `(v * 1e6).round() as i64` in
//! little-endian bytes — the delivery lanes' pose-digest
//! quantization, applied to channel values.
//!
//! Part-set channels (Decision 23, 2026-11-30) carry names,
//! not numbers, so they digest separately: when a clip
//! carries any, the OK line gains `selections=<hex>` —
//! SHA-256 over the same frame sweep; per frame, per
//! part-set channel in file order, the bytes of
//! `{collection}={set}` plus a newline. The numeric digest
//! above is unchanged by their presence.
//!
//! Exposure tracks (wired 2026-12-01) carry asset names the
//! same way: when a clip carries any, the OK line gains
//! `exposure=<hex>` — SHA-256 over the same frame sweep;
//! per frame, per exposure track in file order, the bytes
//! of `{column}={asset}` plus a newline. The numeric and
//! selections digests are unchanged by their presence.
//!
//! Surface residuals (wired 2026-12-07) carry vectors the
//! same way: when a clip carries a surface layer, the OK
//! line gains `surface=<hex>` — SHA-256 over the integer
//! frames of the range; per frame, per surface point in
//! file order, per residual component, the component
//! quantized as `(v * 1e6).round() as i64` in little-endian
//! bytes. The layer is integer-frame data, so the digest
//! sweeps the range's integer frames regardless of
//! `--step`; `--dump` writes each frame's residual vectors
//! at integer frames. The numeric digest is unchanged by
//! the layer's presence.

use std::io::Write as _;
use std::process::ExitCode;

use sha2::{Digest, Sha256};
use torogao_format::motion_clip_eval::parse_clip2;

fn digest_hex(digest: &[u8]) -> String {
    let mut hex = String::with_capacity(64);
    for byte in digest {
        hex.push_str(&format!("{byte:02x}"));
    }
    hex
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut step: Option<f64> = None;
    let mut dump: Option<String> = None;
    let mut path: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--step" => {
                i += 1;
                step = args.get(i).and_then(|v| v.parse::<f64>().ok());
                if step.is_none() {
                    eprintln!("usage: motion-clip-eval [--step <f64>] [--dump <path>] <file>");
                    return ExitCode::from(2);
                }
            }
            "--dump" => {
                i += 1;
                dump = args.get(i).cloned();
                if dump.is_none() {
                    eprintln!("usage: motion-clip-eval [--step <f64>] [--dump <path>] <file>");
                    return ExitCode::from(2);
                }
            }
            other => path = Some(other.to_string()),
        }
        i += 1;
    }
    let Some(path) = path else {
        eprintln!("usage: motion-clip-eval [--step <f64>] [--dump <path>] <file>");
        return ExitCode::from(2);
    };
    let bytes = match std::fs::read(&path) {
        Ok(bytes) => bytes,
        Err(error) => {
            println!("ERR {path} TG-CLIP-EVAL-READ: {error}");
            return ExitCode::FAILURE;
        }
    };
    let clip = match parse_clip2(&bytes) {
        Ok(clip) => clip,
        Err(error) => {
            println!("ERR {path} {error}");
            return ExitCode::FAILURE;
        }
    };
    // Sample times: integer frames of the range, or a fixed
    // step sweep from range start to range end inclusive.
    let mut times: Vec<f64> = Vec::new();
    match step {
        None => {
            for frame in clip.range.start..=clip.range.end {
                times.push(frame as f64);
            }
        }
        Some(s) => {
            if s <= 0.0 || !s.is_finite() {
                eprintln!("--step must be a positive finite number");
                return ExitCode::from(2);
            }
            let mut t = clip.range.start as f64;
            let end = clip.range.end as f64;
            while t <= end {
                times.push(t);
                t += s;
            }
        }
    }
    let mut hasher = Sha256::new();
    let mut dump_text = String::new();
    let mut keys_total = 0_usize;
    for channel in &clip.channels {
        keys_total += channel.keys.len();
    }
    for channel in &clip.part_set_channels {
        keys_total += channel.keys.len();
    }
    let mut sel_hasher = Sha256::new();
    let mut exp_hasher = Sha256::new();
    for &t in &times {
        if dump.is_some() {
            dump_text.push_str(&format!("frame {t:?}\n"));
        }
        for (ci, channel) in clip.channels.iter().enumerate() {
            let value = channel.sample(t);
            for component in &value {
                let q = (component * 1e6).round() as i64;
                hasher.update(q.to_le_bytes());
            }
            if dump.is_some() {
                let kind = match channel.target.kind {
                    torogao_format::motion_clip_eval::TargetKind::Joint => "joint",
                    torogao_format::motion_clip_eval::TargetKind::Morph => "morph",
                    torogao_format::motion_clip_eval::TargetKind::Parameter => "parameter",
                    // Part-set channels are carried separately
                    // (Clip2::part_set_channels) and never
                    // reach this numeric dump; the arm exists
                    // for exhaustiveness.
                    torogao_format::motion_clip_eval::TargetKind::PartSet => "part_set",
                };
                dump_text.push_str(&format!(
                    "  {ci} {kind}:{}:{} {:?}\n",
                    channel.target.name, channel.target.property, value
                ));
            }
        }
        for (collection, set) in clip.part_set_selections(t) {
            sel_hasher.update(format!("{collection}={set}\n").as_bytes());
            if dump.is_some() {
                dump_text.push_str(&format!("  part_set:{collection}:set {set}\n"));
            }
        }
        for (column, asset) in clip.exposure_selections(t) {
            exp_hasher.update(format!("{column}={asset}\n").as_bytes());
            if dump.is_some() {
                dump_text.push_str(&format!("  exposure:{column}:asset {asset}\n"));
            }
        }
        if dump.is_some() {
            if let Some(layer) = &clip.surface {
                if t.fract() == 0.0 {
                    if let Some(residuals) = layer.residuals_at(t as i64) {
                        for (point, residual) in layer.points.iter().zip(residuals.iter()) {
                            dump_text.push_str(&format!(
                                "  surface:{}:residual {:?}\n",
                                point.name, residual
                            ));
                        }
                    }
                }
            }
        }
    }
    let mut surf_hasher = Sha256::new();
    if let Some(layer) = &clip.surface {
        for frame in clip.range.start..=clip.range.end {
            if let Some(residuals) = layer.residuals_at(frame) {
                for residual in residuals {
                    for component in residual {
                        let q = (component * 1e6).round() as i64;
                        surf_hasher.update(q.to_le_bytes());
                    }
                }
            }
        }
    }
    if let Some(dump_path) = &dump {
        let mut file = match std::fs::File::create(dump_path) {
            Ok(file) => file,
            Err(error) => {
                eprintln!("ERR {dump_path} write: {error}");
                return ExitCode::FAILURE;
            }
        };
        if file.write_all(dump_text.as_bytes()).is_err() {
            eprintln!("ERR {dump_path} write failed");
            return ExitCode::FAILURE;
        }
    }
    let digest = hasher.finalize();
    let selections = if clip.part_set_channels.is_empty() {
        String::new()
    } else {
        format!(" selections={}", digest_hex(&sel_hasher.finalize()))
    };
    let exposure = if clip.exposure.is_empty() {
        String::new()
    } else {
        format!(" exposure={}", digest_hex(&exp_hasher.finalize()))
    };
    let surface = if clip.surface.is_none() {
        String::new()
    } else {
        format!(" surface={}", digest_hex(&surf_hasher.finalize()))
    };
    println!(
        "OK {path} name={} channels={} keys={} samples={} digest={}{}{}{}",
        clip.name,
        clip.channels.len() + clip.part_set_channels.len(),
        keys_total,
        times.len(),
        digest_hex(&digest),
        selections,
        exposure,
        surface
    );
    ExitCode::SUCCESS
}
