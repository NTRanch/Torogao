//! `motion-clip-inplace` — the by-hand surface for the
//! `torogao-motion-clip/2` in-place conversion
//! ([`torogao_format::motion_clip_inplace`]): per-axis
//! root-motion removal re-authored from the In Placer
//! add-on (run-2 walk ADAPT ruling, 2026-12-10). Reads a
//! frozen or working clip, writes the re-frozen in-place
//! clip, and prints the conversion report.
//!
//! Usage:
//!   motion-clip-inplace --root <joint>
//!       --variant <forward|lateral|upward|forward-and-lateral>
//!       --space <object|root-bone>
//!       [--pin-frame <frame>] [--session <name>]
//!       [--compiler <string>] [--band <string>]
//!       <in-file> <out-file>
//!
//! `--pin-frame` is meaningful only for
//! `--variant upward --space object` (the original read
//! the playhead frame); it defaults to the clip's range
//! start. Defaults: session `motion-clip-inplace`,
//! compiler `torogao-format motion-clip-inplace`,
//! band `tier2-1e-6` (the freeze band of record).

use std::process::ExitCode;

use torogao_format::motion_clip::canonical_bytes;
use torogao_format::motion_clip_inplace::{
    InPlaceOptions, InPlaceSpace, InPlaceVariant, in_place_document,
};

const USAGE: &str = "usage: motion-clip-inplace --root <joint> \
    --variant <forward|lateral|upward|forward-and-lateral> \
    --space <object|root-bone> [--pin-frame <frame>] \
    [--session <name>] [--compiler <string>] [--band <string>] \
    <in-file> <out-file>";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(line) => {
            println!("{line}");
            ExitCode::SUCCESS
        }
        Err(line) => {
            eprintln!("{line}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: &[String]) -> Result<String, String> {
    let mut root: Option<String> = None;
    let mut variant: Option<InPlaceVariant> = None;
    let mut space: Option<InPlaceSpace> = None;
    let mut pin_frame: Option<i64> = None;
    let mut session = "motion-clip-inplace".to_string();
    let mut compiler = "torogao-format motion-clip-inplace".to_string();
    let mut band = "tier2-1e-6".to_string();
    let mut paths: Vec<String> = Vec::new();

    let mut i = 0;
    while i < args.len() {
        let arg = &args[i];
        let take = |i: &mut usize| -> Result<String, String> {
            *i += 1;
            args.get(*i)
                .cloned()
                .ok_or_else(|| format!("ERR {arg} needs a value\n{USAGE}"))
        };
        match arg.as_str() {
            "--root" => root = Some(take(&mut i)?),
            "--variant" => {
                variant = Some(match take(&mut i)?.as_str() {
                    "forward" => InPlaceVariant::Forward,
                    "lateral" => InPlaceVariant::Lateral,
                    "upward" => InPlaceVariant::Upward,
                    "forward-and-lateral" => InPlaceVariant::ForwardAndLateral,
                    other => return Err(format!("ERR unknown variant {other:?}\n{USAGE}")),
                });
            }
            "--space" => {
                space = Some(match take(&mut i)?.as_str() {
                    "object" => InPlaceSpace::Object,
                    "root-bone" => InPlaceSpace::RootBone,
                    other => return Err(format!("ERR unknown space {other:?}\n{USAGE}")),
                });
            }
            "--pin-frame" => {
                let text = take(&mut i)?;
                pin_frame =
                    Some(text.parse::<i64>().map_err(|_| {
                        format!("ERR --pin-frame {text:?} is not an integer frame")
                    })?);
            }
            "--session" => session = take(&mut i)?,
            "--compiler" => compiler = take(&mut i)?,
            "--band" => band = take(&mut i)?,
            _ => paths.push(arg.clone()),
        }
        i += 1;
    }

    let (Some(root_joint), Some(variant), Some(space)) = (root, variant, space) else {
        return Err(format!(
            "ERR --root, --variant, and --space are all required\n{USAGE}"
        ));
    };
    if paths.len() != 2 {
        return Err(format!("ERR expected an input and an output file\n{USAGE}"));
    }
    let (in_path, out_path) = (&paths[0], &paths[1]);

    let bytes =
        std::fs::read(in_path).map_err(|error| format!("ERR {in_path} TG-CLIP-READ: {error}"))?;
    let doc: serde_json::Value = serde_json::from_slice(&bytes)
        .map_err(|error| format!("ERR {in_path} TG-CLIP-NOT-JSON: {error}"))?;

    let options = InPlaceOptions {
        root_joint,
        variant,
        space,
        pin_frame,
        session,
        compiler,
        band,
    };
    let (frozen, report) =
        in_place_document(&doc, &options).map_err(|error| format!("ERR {in_path} {error}"))?;

    let text = canonical_bytes(&frozen);
    std::fs::write(out_path, format!("{text}\n"))
        .map_err(|error| format!("ERR {out_path} TG-CLIP-WRITE: {error}"))?;

    let mut pinned: Vec<String> = Vec::new();
    for (component, value) in report.pinned_values.iter().enumerate() {
        if let Some(value) = value {
            pinned.push(format!("{}={value:.6}", ["x", "y", "z"][component]));
        }
    }
    Ok(format!(
        "OK {in_path} -> {out_path} root={} keys_rewritten={} pinned={} freeze={}",
        report.root_joint,
        report.keys_rewritten,
        pinned.join(","),
        report.freeze_sha256
    ))
}
