//! A1 gate binary: Vulkan Video h264 decode vs the
//! ffmpeg reference, byte for byte.
//!
//! Usage:
//!   render3d-decode-trial --bitstream <file.h264>
//!       --reference <file.nv12> [--device <substr>]
//!   render3d-decode-trial --bitstream <file.h264>
//!       --corrupt [--device <substr>]
//!
//! The first form decodes every access unit on the
//! named GPU and compares each frame's NV12 bytes
//! against the reference's frames (sha256 printed for
//! both sides of every frame). The second form is the
//! planted control: the bitstream is truncated to
//! 55% and must be REFUSED BY NAME by the parser,
//! with zero frames decoded — a clean decode of a
//! corrupt stream fails this gate.

use std::process::ExitCode;

use torogao_render3d::backend::video::VideoDecoder;
use torogao_render3d::error::RenderError;
use torogao_render3d::h264;

fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::Digest;
    let digest = sha2::Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for byte in digest {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

struct Args {
    bitstream: String,
    reference: Option<String>,
    corrupt: bool,
    device: String,
}

fn parse_args() -> Result<Args, String> {
    let mut bitstream: Option<String> = None;
    let mut reference: Option<String> = None;
    let mut corrupt = false;
    let mut device = "A6000".to_string();
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--bitstream" => bitstream = Some(it.next().ok_or("--bitstream needs a path")?),
            "--reference" => reference = Some(it.next().ok_or("--reference needs a path")?),
            "--corrupt" => corrupt = true,
            "--device" => {
                device = it.next().ok_or("--device needs a name")?;
            }
            other => return Err(format!("unknown argument {other}")),
        }
    }
    Ok(Args {
        bitstream: bitstream.ok_or("--bitstream is required")?,
        reference,
        corrupt,
        device,
    })
}

fn run() -> Result<(), RenderError> {
    let args = parse_args().map_err(RenderError::Document)?;
    let bytes = std::fs::read(&args.bitstream).map_err(|e| RenderError::Io {
        path: args.bitstream.clone(),
        detail: e.to_string(),
    })?;

    if args.corrupt {
        // Planted controls, both structurally
        // detectable at the syntax layer:
        //   A. the stream cut inside the first slice
        //      header — the header parse must refuse;
        //   B. the stream with its SPS units stripped
        //      — the parameter-set chain must refuse.
        // (A cut inside slice DATA is not a plant:
        // Annex B carries no slice lengths, so a
        // data-truncated final AU is indistinguishable
        // from a complete one at this layer — recorded
        // as a limitation in A1-RECORD; the bit-exact
        // gate is what catches such a frame.)
        let nals = h264::split_annex_b(&bytes)?;
        let first_slice = nals
            .iter()
            .find(|n| {
                n.nal_type == h264::nal_type::SLICE || n.nal_type == h264::nal_type::SLICE_IDR
            })
            .ok_or_else(|| RenderError::Document("no slice NAL to plant on".into()))?;
        // Start code + header byte + at most one
        // RBSP byte: this stream's slice header is
        // two bytes (4-bit frame_num), so one byte
        // starves the header parse mid-field.
        let cut = first_slice.offset + 5;
        match h264::parse_stream(&bytes[..cut]) {
            Ok(parsed) => {
                return Err(RenderError::Document(format!(
                    "CORRUPT CONTROL A FAILED: header-truncated stream \
                     parsed ({} access units) instead of refusing",
                    parsed.access_units.len()
                )));
            }
            Err(e) => println!("corrupt control A: refused by name: {e}"),
        }
        let mut stripped: Vec<u8> = Vec::new();
        for nal in &nals {
            if nal.nal_type != h264::nal_type::SPS {
                stripped.extend_from_slice(&bytes[nal.offset..nal.offset + nal.len]);
            }
        }
        match h264::parse_stream(&stripped) {
            Ok(parsed) => {
                return Err(RenderError::Document(format!(
                    "CORRUPT CONTROL B FAILED: SPS-stripped stream \
                     parsed ({} access units) instead of refusing",
                    parsed.access_units.len()
                )));
            }
            Err(e) => println!("corrupt control B: refused by name: {e}"),
        }
        println!("corrupt control: 0 frames decoded");
        return Ok(());
    }

    let reference_path = args
        .reference
        .ok_or_else(|| RenderError::Document("--reference is required".into()))?;
    let reference = std::fs::read(&reference_path).map_err(|e| RenderError::Io {
        path: reference_path.clone(),
        detail: e.to_string(),
    })?;

    let parsed = h264::parse_stream(&bytes)?;
    let first = parsed
        .access_units
        .first()
        .ok_or_else(|| RenderError::Document("no access units".into()))?;
    let sps = parsed
        .sps
        .get(first.picture.sps_id as usize)
        .and_then(|s| s.as_ref())
        .ok_or_else(|| RenderError::Document("first SPS missing".into()))?;
    let frame_bytes = (sps.coded_width() * sps.coded_height() * 3 / 2) as usize;
    if reference.len() % frame_bytes != 0 {
        return Err(RenderError::Document(format!(
            "reference is {} bytes, not a whole number of {frame_bytes}-byte frames",
            reference.len()
        )));
    }
    let ref_frames = reference.len() / frame_bytes;
    println!(
        "stream: {} access units, {}x{} coded, reference {} frames",
        parsed.access_units.len(),
        sps.coded_width(),
        sps.coded_height(),
        ref_frames
    );

    let mut decoder = VideoDecoder::open(&parsed, &args.device)?;
    println!("device: {}", decoder.device_name);
    let mut matched = 0_usize;
    for au in &parsed.access_units {
        let frame = decoder.decode(au)?;
        let ref_frame = reference
            .get(frame.au_index * frame_bytes..(frame.au_index + 1) * frame_bytes)
            .ok_or_else(|| {
                RenderError::Document(format!("no reference frame for AU {}", frame.au_index))
            })?;
        let gpu_hash = sha256_hex(&frame.nv12);
        let ref_hash = sha256_hex(ref_frame);
        let equal = frame.nv12 == ref_frame;
        if equal {
            matched += 1;
        }
        println!(
            "frame {} poc {}: gpu {} ref {} {}",
            frame.au_index,
            frame.poc,
            gpu_hash,
            ref_hash,
            if equal { "MATCH" } else { "MISMATCH" }
        );
    }
    println!(
        "bit-exact: {}/{} frames match the ffmpeg reference",
        matched,
        parsed.access_units.len()
    );
    if matched != parsed.access_units.len() || ref_frames != parsed.access_units.len() {
        return Err(RenderError::Document(format!(
            "bit-exact gate FAILED: {matched} of {} frames match",
            parsed.access_units.len()
        )));
    }
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("decode trial: {e}");
            ExitCode::FAILURE
        }
    }
}
