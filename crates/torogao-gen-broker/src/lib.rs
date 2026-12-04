//! torogao-gen-broker — the contract core of the gen-seat
//! broker (character-pipeline PLAN.md recommendation #1,
//! Phase 1).
//!
//! One primo service fronts BOTH generation seats: wai
//! origination (the torogao-gen seat, txt2img) and the Qwen
//! edit route — the edit side by WRAPPING the T2 broker
//! (`torogao-edit-broker`, the edit engine of record), not
//! replacing it. This library is the pure half: the unified
//! job document's validation, the VRAM sizing model, and the
//! sidecar the broker writes for every job. All of it is
//! testable without a GPU or an upstream. The binary
//! (`src/main.rs`) owns the sockets, the queue, and the
//! upstream calls.
//!
//! The friction this broker exists to kill (PLAN #1): one
//! serial seat, VRAM-contended, hand-driven — the recipe size
//! was found by 10 consecutive OOMs and lanes rebuilt queue
//! drivers per lane. So jobs declare size + VRAM class, the
//! broker probes headroom and picks the largest size that
//! fits, and a job that cannot fit is refused BY NAME — at
//! submit when it could never fit on the card at all, at run
//! time when the card is currently too full — instead of
//! OOMing inside a route where the failure is
//! indistinguishable from a broker defect.
//!
//! Job document (the `POST /jobs` body):
//!
//! ```json
//! {
//!   "route": "origination" | "edit" | "comfy",
//!   "canon_pin": "<64 hex chars — the canon snapshot hash>",
//!   "vram_class": "standard" | "large",
//!   "origination": {
//!     "positive": "...", "negative": "...", "seed": 271101,
//!     "steps": 30, "cfg": 6.0,
//!     "width": 832, "height": 1216,
//!     "sampler": "dpmpp_2m", "scheduler": "karras",
//!     "allow_downscale": true
//!   },
//!   "edit": { ...the torogao-edit-broker job document,
//!              verbatim... }
//! }
//! ```
//!
//! - Exactly one route block, matching `route`. A block for
//!   the other route is refused, not ignored: a silently
//!   ignored block is a silent no-op.
//! - `canon_pin` is required (PLAN #2's broker half): the
//!   hash of the canon snapshot the run is pinned to. The
//!   broker records it verbatim in the job's sidecar; it
//!   does not interpret it.
//! - `vram_class` is an optional declared expectation. The
//!   broker checks the job's cold need against the class
//!   ceiling at submit and refuses a mis-declared job by
//!   name, before it can OOM a route.
//! - Origination recipe fields default to the recipe of
//!   record (30 steps, cfg 6.0, dpmpp_2m/karras — the wai
//!   origination recipe the regen sets ran). `seed` has NO
//!   default: a generation without a named seed is
//!   unrepeatable, so it is refused by name. Size bounds
//!   mirror the gen seat's own validation (axis ≤ 2048 in
//!   steps of 8, ≤ 2,097,152 total pixels, steps 1..=60,
//!   cfg 0..=30), so a document the broker accepts is a
//!   document the seat accepts.
//! - The edit block is validated by the T2 broker's own
//!   parser (`torogao_edit_broker::parse_job_document`):
//!   the wrap is literal. Its refusals — Omni by name with
//!   its proof verdict, unknown fields, mask discipline —
//!   are this broker's refusals, unchanged.
//! - The comfy block is validated by the C1 driver's own
//!   parser (`torogao_comfy::parse_declaration`) — the
//!   same wrap shape as the edit route's. Its refusals
//!   (the C1 contract's §8 vocabulary) are this broker's
//!   refusals, unchanged. The declaration's own canon pin,
//!   when it carries one, must agree with the document's:
//!   one job, one pin.
//!
//! Bounds are named constants below; every one is enforced
//! at submit, before any file is written or any job queued.

#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

pub mod lane;

use torogao_edit_broker::{
    JobDocument as EditJobDocument, parse_job_document as parse_edit_document,
};
pub use torogao_edit_broker::{base64_decode, base64_encode, sha256_hex};

/// Largest `POST /jobs` body accepted, in bytes. Edit jobs
/// carry a PNG canvas (and optionally a mask) inline as
/// base64, so the gen seat's 256 KiB cap cannot apply here;
/// this mirrors the T2 broker's bound. Beyond → 413.
pub const BODY_BYTES_MAX: usize = 64 * 1024 * 1024;

/// Largest origination prompt (positive or negative)
/// accepted, in characters — the T2 broker's prompt bound,
/// applied to both seats for one contract.
pub const PROMPT_CHARS_MAX: usize = 16_384;

/// Free VRAM the broker always holds back, in MiB: a job is
/// only placed when its need fits with this much still free
/// afterwards, so a placed job never takes the card to zero
/// against another tenant's growth.
pub const HEADROOM_MARGIN_MIB: u64 = 2_048;

/// The wai model's resident cost on the A6000, in MiB —
/// weights plus runtime, charged only when the seat reports
/// its model NOT loaded (a loaded seat's residency is
/// already missing from the free reading). Measured basis:
/// the seat process held 17,368 MiB total during the
/// 2026-11-27 regen runs at 832×1216; minus the activation
/// term below at that size leaves ≈8,474 MiB, rounded up.
pub const ORIGINATION_MODEL_MIB: u64 = 8_704;

/// Origination activation/workspace cost per pixel, in
/// bytes. Fitted to the same measured point (see
/// [`ORIGINATION_MODEL_MIB`]) and deliberately conservative:
/// at the seat's 2,097,152-pixel ceiling it charges
/// 18,432 MiB.
pub const ORIGINATION_BYTES_PER_PIXEL: u64 = 9_216;

/// The edit route's resident cost, in MiB — ComfyUI plus the
/// Qwen-Image-2.1 model load — charged only when ComfyUI is
/// not already alive (its residency is then already missing
/// from the free reading). Basis: the primo-local edit
/// route's record (≈17 GiB to load) and the Phase 0 live-fire
/// measurement (26,210 MiB used during a faithful run on a
/// 2,048,000-pixel canvas, from an empty card).
pub const EDIT_BASE_MIB: u64 = 17_408;

/// Edit activation cost per canvas pixel, in bytes. Fitted
/// to the Phase 0 measurement above: (26,210 − 17,408) MiB
/// over 2,048,000 pixels ≈ 4,504 B/px, rounded up.
pub const EDIT_BYTES_PER_PIXEL: u64 = 4_608;

/// The origination size ladder: scale factors applied to
/// the requested size, largest first. The rungs step by
/// 1/√2 in linear size (halving the pixel count) with a
/// 0.85 shoulder rung, so the activation term falls quickly
/// while the aspect and the composition survive.
pub const SIZE_LADDER_SCALES: [f64; 5] = [
    1.0,
    0.85,
    std::f64::consts::FRAC_1_SQRT_2,
    0.5,
    std::f64::consts::FRAC_1_SQRT_2 * 0.5,
];

/// Smallest axis a ladder rung may take, in pixels. Below
/// this the broker refuses by name rather than delivering a
/// thumbnail the lane did not ask for.
pub const AXIS_MIN_PX: u32 = 256;

/// The gen seat's own size bounds, mirrored so the broker
/// refuses at submit what the seat would refuse at run time
/// (torogao-gen `limits.rs`: AXIS_MAX_PX, TOTAL_MAX_PX).
pub const AXIS_MAX_PX: u32 = 2_048;
pub const TOTAL_MAX_PX: u64 = 2_097_152;

/// The gen seat's steps bounds, mirrored (STEPS_MIN/MAX).
pub const STEPS_MIN: u64 = 1;
pub const STEPS_MAX: u64 = 60;

/// The recipe of record's defaults, resolved at parse and
/// always reported: a job's behaviour never depends on an
/// upstream default drifting.
pub const STEPS_DEFAULT: u64 = 30;
pub const CFG_DEFAULT: f64 = 6.0;
pub const SAMPLER_DEFAULT: &str = "dpmpp_2m";
pub const SCHEDULER_DEFAULT: &str = "karras";

/// A submit-time refusal: the job document is invalid (or
/// can never be served) and no job was created. The message
/// is part of the contract — callers (and tests) read the
/// named reason out of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal(pub String);

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Refusal {}

fn refuse(message: impl Into<String>) -> Refusal {
    Refusal(message.into())
}

/// Which seat a job runs on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Route {
    /// wai txt2img origination on the torogao-gen seat.
    Origination,
    /// A Qwen instruction edit, wrapped through the T2
    /// broker.
    Edit,
    /// A C1 ComfyUI job, driven by the torogao-comfy
    /// driver (M2 of the ComfyUI→torogao migration).
    Comfy,
}

impl Route {
    /// The wire name, as submitted and as recorded in the
    /// sidecar.
    pub fn name(&self) -> &'static str {
        match self {
            Self::Origination => "origination",
            Self::Edit => "edit",
            Self::Comfy => "comfy",
        }
    }
}

/// A declared VRAM expectation. The broker checks the job's
/// cold need (nothing resident) against the class ceiling at
/// submit; a job whose need exceeds its own declaration is
/// refused by name — the declaration was wrong, and catching
/// that at submit is cheaper than an OOM inside a route.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VramClass {
    /// A job that fits in half the A6000.
    Standard,
    /// A job that may take nearly the whole A6000.
    Large,
}

impl VramClass {
    /// The wire name.
    pub fn name(&self) -> &'static str {
        match self {
            Self::Standard => "standard",
            Self::Large => "large",
        }
    }

    /// The cold-need ceiling for the class, in MiB.
    pub fn ceiling_mib(&self) -> u64 {
        match self {
            Self::Standard => 24_576,
            Self::Large => 45_056,
        }
    }
}

/// A validated origination request, with the recipe of
/// record's defaults resolved.
#[derive(Debug, Clone, PartialEq)]
pub struct OriginationDocument {
    /// The positive prompt, exactly as submitted.
    pub positive: String,
    /// The negative prompt (empty when unnamed).
    pub negative: String,
    /// The named seed. Required at parse: an unnamed seed
    /// would make the strike unrepeatable.
    pub seed: u64,
    /// Sampler steps, 1..=60.
    pub steps: u64,
    /// CFG scale, 0..=30.
    pub cfg: f64,
    /// The requested width in pixels.
    pub width: u32,
    /// The requested height in pixels.
    pub height: u32,
    /// The sampler name the seat runs (`dpmpp_2m` or
    /// `euler_ancestral` — the seat's whole vocabulary).
    pub sampler: String,
    /// The scheduler name the seat runs (`karras` or
    /// `normal`).
    pub scheduler: String,
    /// Whether the broker may choose a smaller ladder rung
    /// when the requested size does not fit. Default true.
    pub allow_downscale: bool,
}

impl OriginationDocument {
    /// The requested pixel count.
    pub fn pixels(&self) -> u64 {
        u64::from(self.width) * u64::from(self.height)
    }

    /// The exact JSON body the gen seat's `POST /jobs`
    /// accepts, at the given (possibly downscaled) size.
    /// Every recipe field is sent explicitly.
    pub fn seat_body(&self, width: u32, height: u32) -> Value {
        json!({
            "positive": self.positive,
            "negative": self.negative,
            "seed": self.seed,
            "steps": self.steps,
            "cfg": self.cfg,
            "width": width,
            "height": height,
            "sampler": self.sampler,
            "scheduler": self.scheduler,
        })
    }
}

/// A validated comfy request: the C1 declaration as the
/// torogao-comfy parser produced it, plus the block exactly
/// as submitted — the driver re-parses it at submit time
/// against the live registry, so the broker forwards the
/// lane's own bytes, mirroring the edit route's `edit_body`.
#[derive(Debug, Clone, PartialEq)]
pub struct ComfyDocument {
    /// The parsed C1 declaration.
    pub declaration: torogao_comfy::Declaration,
    /// The comfy block exactly as submitted.
    pub body: Value,
}

/// A validated gen-broker job: one route block, the canon
/// pin, the declared VRAM class, and the declared content
/// class where one is declared. Produced only by
/// [`parse_job_document`].
#[derive(Debug, Clone, PartialEq)]
pub struct GenJobDocument {
    /// Which seat this job runs on.
    pub route: Route,
    /// The canon snapshot hash, verbatim (lowercased).
    pub canon_pin: String,
    /// The declared VRAM class, if any.
    pub vram_class: Option<VramClass>,
    /// The job's declared content class, where one is
    /// declared: the top-level `lane` for the seat routes, the
    /// comfy declaration's lane for a comfy job.
    pub lane: Option<lane_gate::ContentClass>,
    /// The origination request (route = Origination).
    pub origination: Option<OriginationDocument>,
    /// The edit request, validated by the T2 broker's own
    /// parser (route = Edit).
    pub edit: Option<EditJobDocument>,
    /// The edit block exactly as submitted, kept so the
    /// broker forwards to the T2 broker the document the
    /// lane wrote — byte for byte — rather than a
    /// re-serialisation of the parsed form.
    pub edit_body: Option<Value>,
    /// The comfy request (route = Comfy).
    pub comfy: Option<ComfyDocument>,
}

impl GenJobDocument {
    /// The job's VRAM need with NOTHING resident, in MiB —
    /// the worst case the class ceiling and the
    /// can-never-fit check are judged against.
    pub fn cold_need_mib(&self) -> u64 {
        match self.route {
            Route::Origination => {
                let doc = self.origination.as_ref().expect("origination block");
                origination_need_mib(doc.pixels(), false)
            }
            Route::Edit => {
                let doc = self.edit.as_ref().expect("edit block");
                let (w, h) = png_dimensions(&doc.canvas_png).unwrap_or((0, 0));
                edit_need_mib(u64::from(w) * u64::from(h), false)
            }
            // The comfy cold need is class-shaped and the
            // class is the registry's to name, so submit
            // judges the conservative maximum over classes;
            // the worker re-checks the job's own class
            // against the live probe before placing it.
            Route::Comfy => torogao_comfy::custody::comfy_cold_need_max_mib(),
        }
    }
}

/// The VRAM an origination job needs beyond what is already
/// resident, in MiB: the activation term always, plus the
/// model term when the seat's model is not yet loaded.
pub fn origination_need_mib(pixels: u64, model_resident: bool) -> u64 {
    let activation = pixels.saturating_mul(ORIGINATION_BYTES_PER_PIXEL) / (1024 * 1024);
    if model_resident {
        activation
    } else {
        activation + ORIGINATION_MODEL_MIB
    }
}

/// The VRAM an edit job needs beyond what is already
/// resident, in MiB: the canvas activation term always, plus
/// the route's base load when ComfyUI is not yet alive.
pub fn edit_need_mib(canvas_pixels: u64, comfy_resident: bool) -> u64 {
    let activation = canvas_pixels.saturating_mul(EDIT_BYTES_PER_PIXEL) / (1024 * 1024);
    if comfy_resident {
        activation
    } else {
        activation + EDIT_BASE_MIB
    }
}

/// Whether a need can EVER be served on a card of
/// `total_mib`: need plus the held-back margin must fit.
pub fn can_never_fit(need_mib: u64, total_mib: u64) -> bool {
    need_mib.saturating_add(HEADROOM_MARGIN_MIB) > total_mib
}

/// Whether `need_mib` fits in `free_mib` with the margin
/// held back.
pub fn fits(need_mib: u64, free_mib: u64) -> bool {
    need_mib.saturating_add(HEADROOM_MARGIN_MIB) <= free_mib
}

/// Snap a pixel axis DOWN to a multiple of 8 (the seat's
/// step), never below 0.
pub fn snap_axis(px: u32) -> u32 {
    px / 8 * 8
}

/// The ladder of sizes for a requested size, largest first:
/// each scale applied, axes snapped down to multiples of 8,
/// rungs below [`AXIS_MIN_PX`] on either axis dropped,
/// duplicates removed. The first rung is the requested size
/// itself whenever it is seat-valid.
pub fn size_ladder(width: u32, height: u32) -> Vec<(u32, u32)> {
    let mut rungs: Vec<(u32, u32)> = Vec::new();
    for scale in SIZE_LADDER_SCALES {
        let w = snap_axis((f64::from(width) * scale) as u32);
        let h = snap_axis((f64::from(height) * scale) as u32);
        if w < AXIS_MIN_PX || h < AXIS_MIN_PX {
            continue;
        }
        if u64::from(w) * u64::from(h) > TOTAL_MAX_PX {
            continue;
        }
        if !rungs.contains(&(w, h)) {
            rungs.push((w, h));
        }
    }
    rungs
}

/// The size the broker chose for an origination job.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SizeChoice {
    /// Chosen width in pixels.
    pub width: u32,
    /// Chosen height in pixels.
    pub height: u32,
    /// The need the choice was placed against, in MiB.
    pub need_mib: u64,
    /// Whether the choice is below the requested size.
    pub downscaled: bool,
}

/// Pick the largest ladder size whose need fits the probed
/// headroom. Refuses by name when nothing fits — the refusal
/// carries the smallest rung's need and the free reading, so
/// the lane sees the gap instead of an OOM.
pub fn pick_size(
    doc: &OriginationDocument,
    free_mib: u64,
    model_resident: bool,
) -> Result<SizeChoice, Refusal> {
    let rungs = size_ladder(doc.width, doc.height);
    let candidates: &[(u32, u32)] = if doc.allow_downscale {
        &rungs
    } else {
        &rungs[..1.min(rungs.len())]
    };
    for &(w, h) in candidates {
        let need = origination_need_mib(u64::from(w) * u64::from(h), model_resident);
        if fits(need, free_mib) {
            return Ok(SizeChoice {
                width: w,
                height: h,
                need_mib: need,
                downscaled: (w, h) != (doc.width, doc.height),
            });
        }
    }
    let smallest = candidates
        .last()
        .copied()
        .unwrap_or((doc.width, doc.height));
    let smallest_need = origination_need_mib(
        u64::from(smallest.0) * u64::from(smallest.1),
        model_resident,
    );
    Err(refuse(format!(
        "headroom: no size fits for a {}x{} origination: smallest {} size {}x{} needs \
         {smallest_need} MiB, {free_mib} MiB free ({} MiB margin held) — refused by name \
         rather than OOMing the seat",
        doc.width,
        doc.height,
        if doc.allow_downscale {
            "ladder"
        } else {
            "permitted (allow_downscale is false)"
        },
        smallest.0,
        smallest.1,
        HEADROOM_MARGIN_MIB,
    )))
}

/// Judge an edit job against probed headroom: the need when
/// it fits, a by-name refusal when it does not. An edit has
/// no size choice — the canvas IS the size — so the refusal
/// is the whole mechanism.
pub fn check_edit_fits(
    canvas_pixels: u64,
    free_mib: u64,
    comfy_resident: bool,
) -> Result<u64, Refusal> {
    let need = edit_need_mib(canvas_pixels, comfy_resident);
    if fits(need, free_mib) {
        Ok(need)
    } else {
        Err(refuse(format!(
            "headroom: this edit needs {need} MiB (canvas {canvas_pixels} px, ComfyUI {}), \
             {free_mib} MiB free ({} MiB margin held) — refused by name rather than \
             OOMing the edit route",
            if comfy_resident {
                "already resident"
            } else {
                "not yet loaded"
            },
            HEADROOM_MARGIN_MIB,
        )))
    }
}

/// The pixel dimensions of a PNG, read from its IHDR chunk
/// without decoding: `Some((width, height))` for a PNG with
/// an intact header, `None` otherwise.
pub fn png_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    const PNG_SIGNATURE: [u8; 8] = [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A];
    if bytes.len() < 24 || bytes[..8] != PNG_SIGNATURE || &bytes[12..16] != b"IHDR" {
        return None;
    }
    let width = u32::from_be_bytes(bytes[16..20].try_into().ok()?);
    let height = u32::from_be_bytes(bytes[20..24].try_into().ok()?);
    Some((width, height))
}

/// Validate a canon pin: exactly 64 hex characters (a
/// sha256). Returns the pin lowercased, so the sidecar's
/// ground truth is case-stable.
pub fn parse_canon_pin(value: Option<&Value>) -> Result<String, Refusal> {
    let Some(value) = value else {
        return Err(refuse(
            "missing string field canon_pin: a job carries the hash of the canon \
             snapshot it is pinned to (PLAN #2)",
        ));
    };
    let Some(text) = value.as_str() else {
        return Err(refuse("canon_pin must be a string"));
    };
    if text.len() == 64 && text.bytes().all(|b| b.is_ascii_hexdigit()) {
        Ok(text.to_ascii_lowercase())
    } else {
        Err(refuse(format!(
            "canon_pin {text:?} is not a sha256: expected exactly 64 hex characters"
        )))
    }
}

/// Parse and validate a `POST /jobs` body into a
/// [`GenJobDocument`]. Rejection leaves no trace: no job, no
/// files, no queue entry. A job that declares a content class
/// — the top-level `lane`, or its comfy declaration's lane —
/// is checked by the lane-eligibility gate (`lane-eligibility/1`,
/// see [`lane`]) before the document is returned.
pub fn parse_job_document(body: &Value) -> Result<GenJobDocument, Refusal> {
    let object = body
        .as_object()
        .ok_or_else(|| refuse("job body must be a JSON object"))?;
    refuse_unknown_fields(
        object.keys().map(String::as_str),
        &[
            "route",
            "canon_pin",
            "vram_class",
            "lane",
            "origination",
            "edit",
            "comfy",
        ],
        "job",
    )?;
    let route = match object.get("route") {
        Some(Value::String(name)) => match name.as_str() {
            "origination" => Route::Origination,
            "edit" => Route::Edit,
            "comfy" => Route::Comfy,
            other => {
                return Err(refuse(format!(
                    "unknown route {other:?}: this broker fronts \"origination\", \"edit\" and \"comfy\""
                )));
            }
        },
        Some(_) => return Err(refuse("route must be a string")),
        None => return Err(refuse("missing string field route")),
    };
    let canon_pin = parse_canon_pin(object.get("canon_pin"))?;
    let vram_class = match object.get("vram_class") {
        None => None,
        Some(Value::String(name)) => match name.as_str() {
            "standard" => Some(VramClass::Standard),
            "large" => Some(VramClass::Large),
            other => {
                return Err(refuse(format!(
                    "unknown vram_class {other:?}: expected \"standard\" or \"large\""
                )));
            }
        },
        Some(_) => return Err(refuse("vram_class must be a string")),
    };

    let lane = match object.get("lane") {
        None => None,
        Some(Value::String(name)) => match lane_gate::ContentClass::parse(name) {
            Some(class) => Some(class),
            None => {
                return Err(refuse(format!(
                    "unknown lane {name:?}: expected \"sfw\" or \"nsfw\""
                )));
            }
        },
        Some(_) => return Err(refuse("lane must be a string")),
    };

    let (origination, edit, edit_body, comfy) = match route {
        Route::Origination => {
            if object.contains_key("edit") {
                return Err(refuse(
                    "an origination job carries no edit block: the other route's \
                     block is refused, not silently ignored",
                ));
            }
            if object.contains_key("comfy") {
                return Err(refuse(
                    "an origination job carries no comfy block: the other route's \
                     block is refused, not silently ignored",
                ));
            }
            let Some(block) = object.get("origination") else {
                return Err(refuse("missing object field origination"));
            };
            (Some(parse_origination(block)?), None, None, None)
        }
        Route::Edit => {
            if object.contains_key("origination") {
                return Err(refuse(
                    "an edit job carries no origination block: the other route's \
                     block is refused, not silently ignored",
                ));
            }
            if object.contains_key("comfy") {
                return Err(refuse(
                    "an edit job carries no comfy block: the other route's \
                     block is refused, not silently ignored",
                ));
            }
            let Some(block) = object.get("edit") else {
                return Err(refuse("missing object field edit"));
            };
            // The wrap is literal: the T2 broker's own parser
            // is the edit document's validator, and its
            // refusals are this broker's refusals, unchanged.
            let parsed = parse_edit_document(block).map_err(|e| refuse(e.to_string()))?;
            (None, Some(parsed), Some(block.clone()), None)
        }
        Route::Comfy => {
            if object.contains_key("origination") || object.contains_key("edit") {
                return Err(refuse(
                    "a comfy job carries no origination or edit block: the other \
                     routes' blocks are refused, not silently ignored",
                ));
            }
            let Some(block) = object.get("comfy") else {
                return Err(refuse("missing object field comfy"));
            };
            // The wrap mirrors the edit route's: the C1
            // driver's own parser validates the declaration,
            // and its refusals are this broker's refusals,
            // unchanged.
            let declaration =
                torogao_comfy::parse_declaration(block).map_err(|e| refuse(e.to_string()))?;
            if let Some(declared_pin) = &declaration.canon_pin {
                if !declared_pin.eq_ignore_ascii_case(&canon_pin) {
                    return Err(refuse(format!(
                        "canon_pin mismatch: the job document pins {canon_pin} but \
                         the comfy declaration pins {declared_pin} — one job, one pin"
                    )));
                }
            }
            (
                None,
                None,
                None,
                Some(ComfyDocument {
                    declaration,
                    body: block.clone(),
                }),
            )
        }
    };

    // The job's declared content class. A comfy job's class
    // is its declaration's (the C1 parser requires it there);
    // a top-level `lane` on a comfy job must agree with it —
    // one job, one lane, as with the canon pin.
    let declared_lane = match route {
        Route::Comfy => {
            let declaration = &comfy.as_ref().expect("comfy document").declaration;
            let declared = match declaration.lane {
                torogao_comfy::Lane::Sfw => lane_gate::ContentClass::Sfw,
                torogao_comfy::Lane::Nsfw => lane_gate::ContentClass::Nsfw,
            };
            if let Some(top) = lane {
                if top != declared {
                    return Err(refuse(format!(
                        "lane mismatch: the job document declares {:?} but the comfy \
                         declaration declares {:?} — one job, one lane",
                        top.as_str(),
                        declared.as_str()
                    )));
                }
            }
            Some(declared)
        }
        _ => lane,
    };

    let document = GenJobDocument {
        route,
        canon_pin,
        vram_class,
        lane: declared_lane,
        origination,
        edit,
        edit_body,
        comfy,
    };
    // The lane-eligibility gate (lane-eligibility/1): a job
    // with a declared class is checked against its route's
    // terms; a denial is refused with the gate's own reason. A
    // comfy graph with no table entry is not gate-decided —
    // the C1 driver refuses unregistered graphs against the
    // live registry at submit.
    if let Some(class) = declared_lane {
        let entry = match route {
            Route::Comfy => lane::comfy_entry(
                &document
                    .comfy
                    .as_ref()
                    .expect("comfy document")
                    .declaration
                    .workflow_sha256,
            ),
            _ => lane::seat_entry(route),
        };
        if let Some(entry) = entry {
            if let lane_gate::Decision::Deny { code, reason } = lane::check(&entry, class) {
                return Err(refuse(format!("lane gate ({code}): {reason}")));
            }
        }
    }
    if let Some(class) = vram_class {
        let need = document.cold_need_mib();
        if need > class.ceiling_mib() {
            return Err(refuse(format!(
                "vram_class {:?} declares a ceiling of {} MiB but this job needs \
                 {need} MiB cold — the declaration is refused by name; declare \
                 \"large\" or shrink the job",
                class.name(),
                class.ceiling_mib(),
            )));
        }
    }
    Ok(document)
}

fn parse_origination(block: &Value) -> Result<OriginationDocument, Refusal> {
    let object = block
        .as_object()
        .ok_or_else(|| refuse("origination must be a JSON object"))?;
    refuse_unknown_fields(
        object.keys().map(String::as_str),
        &[
            "positive",
            "negative",
            "seed",
            "steps",
            "cfg",
            "width",
            "height",
            "sampler",
            "scheduler",
            "allow_downscale",
        ],
        "origination",
    )?;
    let positive = parse_prompt_field(object, "positive", true)?;
    let negative = parse_prompt_field(object, "negative", false)?;
    let seed = match object.get("seed") {
        None => {
            return Err(refuse(
                "missing integer field seed: an origination without a named seed is \
                 unrepeatable, so the broker does not invent one",
            ));
        }
        Some(value) => value
            .as_u64()
            .ok_or_else(|| refuse("seed must be a non-negative integer"))?,
    };
    let steps = parse_bounded_u64(object, "steps", STEPS_DEFAULT, STEPS_MIN, STEPS_MAX)?;
    let cfg = match object.get("cfg") {
        None => CFG_DEFAULT,
        Some(value) => {
            let number = value
                .as_f64()
                .ok_or_else(|| refuse("cfg must be a number"))?;
            if !(0.0..=30.0).contains(&number) {
                return Err(refuse(format!("cfg is {number}, outside 0..=30")));
            }
            number
        }
    };
    let width = parse_axis(object, "width")?;
    let height = parse_axis(object, "height")?;
    if u64::from(width) * u64::from(height) > TOTAL_MAX_PX {
        return Err(refuse(format!(
            "size {width}x{height} is {} pixels, over the seat's {TOTAL_MAX_PX} pixel bound",
            u64::from(width) * u64::from(height)
        )));
    }
    let sampler = parse_choice(
        object,
        "sampler",
        SAMPLER_DEFAULT,
        &["dpmpp_2m", "euler_ancestral"],
    )?;
    let scheduler = parse_choice(
        object,
        "scheduler",
        SCHEDULER_DEFAULT,
        &["karras", "normal"],
    )?;
    let allow_downscale = match object.get("allow_downscale") {
        None => true,
        Some(Value::Bool(flag)) => *flag,
        Some(_) => return Err(refuse("allow_downscale must be a boolean")),
    };
    Ok(OriginationDocument {
        positive,
        negative,
        seed,
        steps,
        cfg,
        width,
        height,
        sampler,
        scheduler,
        allow_downscale,
    })
}

fn parse_prompt_field(
    object: &serde_json::Map<String, Value>,
    field: &str,
    required_nonempty: bool,
) -> Result<String, Refusal> {
    match object.get(field) {
        None => {
            if required_nonempty {
                Err(refuse(format!("missing string field {field}")))
            } else {
                Ok(String::new())
            }
        }
        Some(Value::String(text)) => {
            if required_nonempty && text.trim().is_empty() {
                return Err(refuse(format!("{field} must not be empty")));
            }
            if text.chars().count() > PROMPT_CHARS_MAX {
                return Err(refuse(format!(
                    "{field} is {} characters, over the {PROMPT_CHARS_MAX} character bound",
                    text.chars().count()
                )));
            }
            Ok(text.clone())
        }
        Some(_) => Err(refuse(format!("{field} must be a string"))),
    }
}

fn parse_axis(object: &serde_json::Map<String, Value>, field: &str) -> Result<u32, Refusal> {
    let Some(value) = object.get(field) else {
        return Err(refuse(format!(
            "missing integer field {field}: a job declares its size"
        )));
    };
    let number = value
        .as_u64()
        .ok_or_else(|| refuse(format!("{field} must be a non-negative integer")))?;
    if number == 0 || number > u64::from(AXIS_MAX_PX) || number % 8 != 0 {
        return Err(refuse(format!(
            "{field} is {number}: the seat takes 8..={AXIS_MAX_PX} in steps of 8"
        )));
    }
    Ok(number as u32)
}

fn parse_bounded_u64(
    object: &serde_json::Map<String, Value>,
    field: &str,
    default: u64,
    min: u64,
    max: u64,
) -> Result<u64, Refusal> {
    match object.get(field) {
        None => Ok(default),
        Some(value) => {
            let number = value
                .as_u64()
                .ok_or_else(|| refuse(format!("{field} must be a non-negative integer")))?;
            if !(min..=max).contains(&number) {
                return Err(refuse(format!(
                    "{field} is {number}, outside {min}..={max}"
                )));
            }
            Ok(number)
        }
    }
}

fn parse_choice(
    object: &serde_json::Map<String, Value>,
    field: &str,
    default: &str,
    allowed: &[&str],
) -> Result<String, Refusal> {
    match object.get(field) {
        None => Ok(default.to_string()),
        Some(Value::String(name)) if allowed.contains(&name.as_str()) => Ok(name.clone()),
        Some(Value::String(name)) => Err(refuse(format!(
            "unknown {field} {name:?}: the seat runs {}",
            allowed.join(" and ")
        ))),
        Some(_) => Err(refuse(format!("{field} must be a string"))),
    }
}

fn refuse_unknown_fields<'a>(
    fields: impl Iterator<Item = &'a str>,
    allowed: &[&str],
    scope: &str,
) -> Result<(), Refusal> {
    for field in fields {
        if !allowed.contains(&field) {
            return Err(refuse(format!(
                "unknown field {field:?} in {scope}: the contract is explicit and a \
                 silently ignored field is a silent no-op"
            )));
        }
    }
    Ok(())
}

/// One artefact of a finished job, as the sidecar and the
/// poll response record it: the broker computed the sha256
/// itself, from the bytes it holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtefactRecord {
    /// The file name within the job's directory.
    pub name: String,
    /// The artefact kind: the seat's frame is
    /// `origination`; edit kinds are the T2 broker's
    /// (`raw_edit`, `composited`, `mask_alpha`).
    pub kind: String,
    /// Lowercase hex sha256 of the artefact's bytes.
    pub sha256: String,
    /// The artefact's length in bytes.
    pub bytes: u64,
}

/// The sidecar the broker writes for EVERY job at its
/// terminal state — the full provenance record of record,
/// written by the broker, not remembered by the lane
/// (PLAN #1/#5): route, prompts, seed, sizes, canon pin,
/// upstream identity, and every artefact's sha256. Failure
/// sidecars carry the error instead of artefacts, so a
/// failed job's provenance exists too.
#[derive(Debug, Clone, PartialEq)]
pub struct Sidecar {
    /// The broker's job id.
    pub job_id: String,
    /// The route the job ran (or was refused) on.
    pub route: Route,
    /// The terminal state: done / error / cancelled.
    pub state: String,
    /// The canon pin, verbatim from the job document.
    pub canon_pin: String,
    /// The declared VRAM class, if any.
    pub vram_class: Option<VramClass>,
    /// Origination: the positive prompt.
    pub positive: Option<String>,
    /// Origination: the negative prompt.
    pub negative: Option<String>,
    /// The resolved seed (both routes always resolve one).
    pub seed: Option<u64>,
    /// Origination: sampler name.
    pub sampler: Option<String>,
    /// Origination: scheduler name.
    pub scheduler: Option<String>,
    /// Origination: sampler steps.
    pub steps: Option<u64>,
    /// Origination: CFG scale.
    pub cfg: Option<f64>,
    /// Origination: the requested size.
    pub size_requested: Option<(u32, u32)>,
    /// Origination: the size the broker placed.
    pub size_chosen: Option<(u32, u32)>,
    /// Edit: the T2 config name.
    pub edit_config: Option<String>,
    /// Edit: the sha256 of the canvas the lane submitted.
    pub canvas_sha256: Option<String>,
    /// Edit: the canvas's pixel dimensions.
    pub canvas_dimensions: Option<(u32, u32)>,
    /// The upstream engine id (`torogao-gen` /
    /// `torogao-edit-broker`).
    pub upstream_engine: Option<String>,
    /// The upstream job id, once submitted.
    pub upstream_job_id: Option<String>,
    /// Origination: the seat's noise hash for the frame.
    pub noise_sha256: Option<String>,
    /// Comfy: the C1 job hash — the id of the driver's
    /// frozen job record for this broker job.
    pub comfy_job_hash: Option<String>,
    /// The uniform generation-record/1 provenance block,
    /// built at the terminal state from the job's own record.
    pub provenance: Value,
    /// The artefacts the broker holds, with their hashes.
    pub artefacts: Vec<ArtefactRecord>,
    /// The kind of the delivered artefact, if any.
    pub delivered_kind: Option<String>,
    /// The terminal error, if the job failed.
    pub error: Option<String>,
    /// Unix seconds at submit.
    pub submitted_unix: u64,
    /// Unix seconds at the terminal state.
    pub finished_unix: u64,
    /// Wall-clock run time, when the job ran.
    pub elapsed_ms: Option<u64>,
}

impl Sidecar {
    /// The sidecar as JSON — the exact value written to
    /// `sidecar.json` and reported on the poll response.
    pub fn to_value(&self) -> Value {
        let size = |pair: Option<(u32, u32)>| match pair {
            Some((w, h)) => json!({ "width": w, "height": h }),
            None => Value::Null,
        };
        json!({
            "job_id": self.job_id,
            "route": self.route.name(),
            "state": self.state,
            "canon_pin": self.canon_pin,
            "vram_class": self.vram_class.map(|c| c.name()),
            "positive": self.positive,
            "negative": self.negative,
            "seed": self.seed,
            "sampler": self.sampler,
            "scheduler": self.scheduler,
            "steps": self.steps,
            "cfg": self.cfg,
            "size_requested": size(self.size_requested),
            "size_chosen": size(self.size_chosen),
            "edit_config": self.edit_config,
            "canvas_sha256": self.canvas_sha256,
            "canvas_dimensions": size(self.canvas_dimensions),
            "upstream_engine": self.upstream_engine,
            "upstream_job_id": self.upstream_job_id,
            "noise_sha256": self.noise_sha256,
            "comfy_job_hash": self.comfy_job_hash,
            "provenance": self.provenance,
            "artefacts": self.artefacts.iter().map(|a| json!({
                "name": a.name,
                "kind": a.kind,
                "sha256": a.sha256,
                "bytes": a.bytes,
            })).collect::<Vec<_>>(),
            "delivered_kind": self.delivered_kind,
            "error": self.error,
            "submitted_unix": self.submitted_unix,
            "finished_unix": self.finished_unix,
            "elapsed_ms": self.elapsed_ms,
        })
    }
}

/// Write a job's sidecar into its directory as
/// `sidecar.json` (pretty-printed, newline-terminated) and
/// return the file's path and the sha256 of its bytes — the
/// hash the poll response reports, so a caller can verify
/// the file it later reads is the file the broker wrote.
pub fn write_sidecar(dir: &Path, sidecar: &Sidecar) -> std::io::Result<(PathBuf, String)> {
    let mut text = serde_json::to_string_pretty(&sidecar.to_value())
        .expect("a sidecar value always serialises");
    text.push('\n');
    let path = dir.join("sidecar.json");
    std::fs::write(&path, &text)?;
    Ok((path, sha256_hex(text.as_bytes())))
}

// ---------------------------------------------------------------------------
// Uniform generation provenance (generation-record/1, dual-usability
// rewrite #8, Owner ruling 2026-12-01): the same block lumen's
// generation manifest carries, written into every sidecar so a
// generation is inspectable and re-runnable to the limit its
// route allows, with the non-deterministic residue named on the
// artefact instead of implied by the system.

/// The uniform provenance format name, carried on every block.
pub const PROVENANCE_RECORD: &str = "generation-record/1";

/// The reproducibility statement for a route: the class the
/// seat can honestly claim and the residue that bounds it,
/// derived from the route that actually ran.
pub fn route_reproducibility(route: Route) -> (&'static str, Option<String>) {
    match route {
        Route::Origination => (
            "same_seat",
            Some(
                "the seat's noise is a seeded counter stream and the pipeline \
                 is deterministic on one device; candle CUDA kernels may \
                 differ across devices or driver versions, so byte equality \
                 of a re-run is guaranteed only on the same seat build, \
                 device and driver"
                    .to_string(),
            ),
        ),
        Route::Edit => (
            "external_engine",
            Some(
                "sampling runs in sd-cli (the estate's pinned sd.cpp fork) \
                 as a subprocess of the edit broker; its CUDA kernels are \
                 not bit-deterministic across devices or driver versions, \
                 so byte equality of a re-run is bounded to the same \
                 engine build and device — the record pins the weight \
                 files and their hashes, the seed and the full edit \
                 document"
                    .to_string(),
            ),
        ),
        Route::Comfy => (
            "external_engine",
            Some(
                "sampling runs in the ComfyUI engine; its GPU kernels are \
                 not bit-deterministic across devices or driver versions, \
                 so byte equality of a re-run is bounded to the same \
                 engine build and device — the C1 declaration pins the \
                 workflow, the models, the seeds and the parameters, and \
                 the driver's job record carries them"
                    .to_string(),
            ),
        ),
    }
}

/// Build the uniform `generation-record/1` block for a job.
/// `models` is the pre-shaped array of
/// `{id, role, version, sha256}` entries (sha256 is `null` only
/// where the seat cannot see the model's bytes, which
/// `residue_note` then names). `parameters` is the full
/// effective parameter set the generation ran with.
#[allow(clippy::too_many_arguments)]
pub fn build_provenance(
    route: Route,
    models: Value,
    workflow_id: &str,
    workflow_sha256: &str,
    seed: Option<u64>,
    parameters: Value,
    artefacts: &[ArtefactRecord],
    content_label: &str,
    residue_note: Option<&str>,
) -> Value {
    let (class, residue) = route_reproducibility(route);
    let residue = match (residue, residue_note) {
        (Some(base), Some(note)) => Some(format!("{base}; {note}")),
        (base, None) => base,
        (None, Some(note)) => Some(note.to_string()),
    };
    json!({
        "record": PROVENANCE_RECORD,
        "seat": "torogao-gen-broker",
        "models": models,
        "workflow": {
            "id": workflow_id,
            "sha256": workflow_sha256,
        },
        "seed": seed,
        "parameters": parameters,
        "reproducibility": {
            "class": class,
            "residue": residue,
        },
        "origin_lane": "NTRanch",
        "content_label": content_label,
        "artefacts": artefacts.iter().map(|a| json!({
            "name": a.name,
            "kind": a.kind,
            "sha256": a.sha256,
            "bytes": a.bytes,
        })).collect::<Vec<_>>(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const PIN: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    fn png(width: u32, height: u32, tag: &[u8]) -> Vec<u8> {
        // A header-honest PNG fixture: signature + IHDR with
        // the real dimensions + a payload tag. The brokers
        // check the signature and the IHDR only.
        let mut bytes = vec![0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A];
        bytes.extend_from_slice(&13u32.to_be_bytes());
        bytes.extend_from_slice(b"IHDR");
        bytes.extend_from_slice(&width.to_be_bytes());
        bytes.extend_from_slice(&height.to_be_bytes());
        bytes.extend_from_slice(tag);
        bytes
    }

    fn origination_body() -> Value {
        json!({
            "route": "origination",
            "canon_pin": PIN,
            "origination": {
                "positive": "a portrait",
                "negative": "blurry",
                "seed": 271101,
                "width": 832,
                "height": 1216,
            },
        })
    }

    fn edit_body() -> Value {
        json!({
            "route": "edit",
            "canon_pin": PIN,
            "edit": {
                "canvas_png_base64": base64_encode(&png(1600, 1000, b"canvas")),
                "prompt": "widen the straps",
            },
        })
    }

    // -- Canon pin ---------------------------------------------------------

    #[test]
    fn a_valid_pin_is_accepted_and_lowercased() {
        let upper = PIN.to_uppercase();
        let pin = parse_canon_pin(Some(&json!(upper))).expect("upper-case hex parses");
        assert_eq!(pin, PIN);
    }

    #[test]
    fn missing_short_and_non_hex_pins_are_refused() {
        assert!(parse_canon_pin(None).is_err());
        let refusal = parse_canon_pin(Some(&json!("abc123"))).expect_err("short pin refused");
        assert!(refusal.0.contains("64 hex"), "{refusal}");
        let not_hex = format!("{}g", "a".repeat(63));
        assert!(parse_canon_pin(Some(&json!(not_hex))).is_err());
        assert!(parse_canon_pin(Some(&json!(42))).is_err());
    }

    // -- Origination documents ----------------------------------------------

    #[test]
    fn origination_defaults_are_the_recipe_of_record() {
        let doc = parse_job_document(&origination_body()).expect("parses");
        let orig = doc.origination.expect("origination block");
        assert_eq!(orig.steps, STEPS_DEFAULT);
        assert_eq!(orig.cfg, CFG_DEFAULT);
        assert_eq!(orig.sampler, SAMPLER_DEFAULT);
        assert_eq!(orig.scheduler, SCHEDULER_DEFAULT);
        assert!(orig.allow_downscale);
        assert_eq!(orig.seed, 271101);
        assert_eq!(doc.canon_pin, PIN);
    }

    #[test]
    fn origination_without_a_seed_is_refused_by_name() {
        let mut body = origination_body();
        body["origination"].as_object_mut().unwrap().remove("seed");
        let refusal = parse_job_document(&body).expect_err("seedless refused");
        assert!(refusal.0.contains("seed"), "{refusal}");
        assert!(refusal.0.contains("unrepeatable"), "{refusal}");
    }

    #[test]
    fn origination_size_bounds_mirror_the_seat() {
        for (w, h) in [(2056, 1216), (830, 1216), (0, 1216), (2048, 2048)] {
            let mut body = origination_body();
            body["origination"]["width"] = json!(w);
            body["origination"]["height"] = json!(h);
            assert!(parse_job_document(&body).is_err(), "{w}x{h} refused");
        }
    }

    #[test]
    fn unknown_sampler_and_scheduler_are_refused() {
        let mut body = origination_body();
        body["origination"]["sampler"] = json!("ddim");
        let refusal = parse_job_document(&body).expect_err("sampler refused");
        assert!(refusal.0.contains("sampler"), "{refusal}");
        let mut body = origination_body();
        body["origination"]["scheduler"] = json!("exponential");
        assert!(parse_job_document(&body).is_err());
    }

    // -- Route discipline -----------------------------------------------------

    #[test]
    fn the_other_routes_block_is_refused_not_ignored() {
        let mut body = origination_body();
        body["edit"] = json!({ "canvas_png_base64": "x", "prompt": "y" });
        let refusal = parse_job_document(&body).expect_err("mixed routes refused");
        assert!(refusal.0.contains("edit block"), "{refusal}");
        let mut body = edit_body();
        body["origination"] = json!({});
        assert!(parse_job_document(&body).is_err());
    }

    #[test]
    fn unknown_route_and_unknown_fields_are_refused() {
        let mut body = origination_body();
        body["route"] = json!("video");
        assert!(parse_job_document(&body).is_err());
        let mut body = origination_body();
        body["priority"] = json!(1);
        let refusal = parse_job_document(&body).expect_err("unknown field refused");
        assert!(refusal.0.contains("unknown field"), "{refusal}");
    }

    // -- The edit wrap ---------------------------------------------------------

    #[test]
    fn an_edit_document_is_validated_by_the_t2_parser() {
        let doc = parse_job_document(&edit_body()).expect("parses");
        let edit = doc.edit.expect("edit block");
        assert_eq!(edit.seed, torogao_edit_broker::SEED_DEFAULT);
        assert_eq!(edit.config, torogao_edit_broker::EditConfig::Faithful);
        // The forwarded body is the submitted body, verbatim.
        assert_eq!(
            doc.edit_body.as_ref().unwrap()["prompt"],
            "widen the straps"
        );
    }

    #[test]
    fn omni_inside_the_edit_block_is_refused_with_the_t2_verdict() {
        let mut body = edit_body();
        body["edit"]["config"] = json!("omni");
        let refusal = parse_job_document(&body).expect_err("omni refused");
        assert!(refusal.0.contains("not offered"), "{refusal}");
        assert!(refusal.0.contains("re-composes"), "{refusal}");
    }

    // -- VRAM class --------------------------------------------------------------

    #[test]
    fn a_misdeclared_vram_class_is_refused_by_name() {
        // 2048x1024 cold need: 18,432 + 8,704 = 27,136 MiB,
        // over the standard ceiling of 24,576 MiB.
        let mut body = origination_body();
        body["origination"]["width"] = json!(2048);
        body["origination"]["height"] = json!(1024);
        body["vram_class"] = json!("standard");
        let refusal = parse_job_document(&body).expect_err("misdeclared refused");
        assert!(refusal.0.contains("vram_class"), "{refusal}");
        assert!(refusal.0.contains("27136"), "{refusal}");
        body["vram_class"] = json!("large");
        assert!(parse_job_document(&body).is_ok());
    }

    #[test]
    fn an_unknown_vram_class_is_refused() {
        let mut body = origination_body();
        body["vram_class"] = json!("huge");
        assert!(parse_job_document(&body).is_err());
    }

    // -- The sizing model -----------------------------------------------------------

    #[test]
    fn need_models_charge_residency_only_when_absent() {
        // 832x1216 = 1,011,712 px → activation:
        // 1,011,712 * 9216 / 2^20 = 8,892 MiB exactly.
        let pixels = 832 * 1216;
        assert_eq!(origination_need_mib(pixels, true), 8_892);
        assert_eq!(
            origination_need_mib(pixels, false),
            8_892 + ORIGINATION_MODEL_MIB
        );
        // Edit at the Phase 0 canvas: 2,048,000 px.
        assert_eq!(edit_need_mib(2_048_000, true), 9_000);
        assert_eq!(edit_need_mib(2_048_000, false), 9_000 + EDIT_BASE_MIB);
    }

    #[test]
    fn can_never_fit_counts_the_margin() {
        assert!(can_never_fit(45_056, 46_068 - 1_012));
        assert!(!can_never_fit(43_000, 46_068));
        assert!(!can_never_fit(44_020, 46_068));
        assert!(can_never_fit(44_021, 46_068));
    }

    #[test]
    fn the_ladder_snaps_dedupes_and_floors() {
        let ladder = size_ladder(832, 1216);
        assert_eq!(ladder[0], (832, 1216));
        for &(w, h) in &ladder {
            assert_eq!(w % 8, 0);
            assert_eq!(h % 8, 0);
            assert!(w >= AXIS_MIN_PX && h >= AXIS_MIN_PX);
        }
        let mut deduped = ladder.clone();
        deduped.dedup();
        assert_eq!(ladder, deduped);
        // A small request floors out quickly.
        assert_eq!(size_ladder(256, 256), vec![(256, 256)]);
    }

    #[test]
    fn pick_size_takes_the_full_size_when_it_fits() {
        let doc = parse_job_document(&origination_body())
            .expect("parses")
            .origination
            .unwrap();
        let choice = pick_size(&doc, 45_507, true).expect("fits");
        assert_eq!((choice.width, choice.height), (832, 1216));
        assert!(!choice.downscaled);
    }

    #[test]
    fn pick_size_downscales_to_the_largest_fitting_rung() {
        let doc = parse_job_document(&origination_body())
            .expect("parses")
            .origination
            .unwrap();
        // Resident model; free admits the 0.85 rung's
        // activation (7,? MiB) — compute from the model
        // instead of hardcoding: try free values until a
        // downscaled rung is chosen, then check it is the
        // FIRST fitting one.
        let ladder = size_ladder(doc.width, doc.height);
        let mut chosen = None;
        for free in (4_000..45_507).rev() {
            if let Ok(choice) = pick_size(&doc, free, true) {
                if choice.downscaled {
                    chosen = Some((free, choice));
                    break;
                }
            }
        }
        let (free, choice) = chosen.expect("some free value downscales");
        let rung_index = ladder
            .iter()
            .position(|&r| r == (choice.width, choice.height))
            .expect("choice is a ladder rung");
        assert!(rung_index >= 1);
        // Every larger rung needs more than this free reading.
        for &(w, h) in &ladder[..rung_index] {
            let need = origination_need_mib(u64::from(w) * u64::from(h), true);
            assert!(!fits(need, free), "rung {w}x{h} must not fit at {free}");
        }
        assert!(fits(choice.need_mib, free));
    }

    #[test]
    fn pick_size_refuses_by_name_when_nothing_fits() {
        let doc = parse_job_document(&origination_body())
            .expect("parses")
            .origination
            .unwrap();
        let refusal = pick_size(&doc, 3_000, false).expect_err("nothing fits");
        assert!(refusal.0.contains("headroom"), "{refusal}");
        assert!(refusal.0.contains("MiB free"), "{refusal}");
    }

    #[test]
    fn no_downscale_means_the_requested_size_or_a_refusal() {
        let mut body = origination_body();
        body["origination"]["allow_downscale"] = json!(false);
        let doc = parse_job_document(&body)
            .expect("parses")
            .origination
            .unwrap();
        // Free fits rung 2 but not the full size.
        let full_need = origination_need_mib(doc.pixels(), true);
        let refusal = pick_size(&doc, full_need + HEADROOM_MARGIN_MIB - 1, true)
            .expect_err("full size or nothing");
        assert!(refusal.0.contains("allow_downscale is false"), "{refusal}");
    }

    #[test]
    fn edit_fit_check_names_the_gap() {
        let refusal = check_edit_fits(2_048_000, 10_000, false).expect_err("does not fit");
        assert!(refusal.0.contains("headroom"), "{refusal}");
        assert!(refusal.0.contains("not yet loaded"), "{refusal}");
        assert_eq!(
            check_edit_fits(2_048_000, 45_507, false).expect("fits"),
            26_408
        );
    }

    // -- PNG dimensions -----------------------------------------------------------

    #[test]
    fn png_dimensions_reads_the_ihdr() {
        assert_eq!(png_dimensions(&png(1600, 1000, b"x")), Some((1600, 1000)));
        assert_eq!(png_dimensions(b"not a png at all........"), None);
        assert_eq!(png_dimensions(&png(1, 1, b"")[..20]), None);
    }

    // -- The sidecar -----------------------------------------------------------------

    // -- The comfy wrap -------------------------------------------------------

    fn comfy_body() -> Value {
        json!({
            "route": "comfy",
            "canon_pin": PIN,
            "comfy": {
                "workflow": "a".repeat(64),
                "lane": "nsfw",
                "requester": "test-suite",
                "idempotency_key": "comfy-1",
                "seeds": [7],
                "round_budget": 1,
                "models": [],
                "parameters": {}
            },
        })
    }

    #[test]
    fn a_comfy_document_parses_through_the_c1_parser() {
        let doc = parse_job_document(&comfy_body()).expect("parses");
        assert_eq!(doc.route, Route::Comfy);
        let comfy = doc.comfy.as_ref().expect("comfy block");
        assert_eq!(comfy.declaration.workflow_sha256, "a".repeat(64));
        assert_eq!(doc.cold_need_mib(), 20_480);
    }

    #[test]
    fn a_comfy_document_refuses_the_other_routes_blocks() {
        let mut body = comfy_body();
        body["edit"] = json!({});
        assert!(parse_job_document(&body).is_err());
        let mut body = origination_body();
        body["comfy"] = json!({});
        assert!(parse_job_document(&body).is_err());
    }

    #[test]
    fn a_comfy_declaration_refusal_passes_through_verbatim() {
        let mut body = comfy_body();
        body["comfy"]
            .as_object_mut()
            .unwrap()
            .remove("idempotency_key");
        let refusal = parse_job_document(&body).expect_err("missing key refused");
        assert!(refusal.0.contains("idempotency_key"), "{refusal}");
    }

    #[test]
    fn a_comfy_pin_mismatch_is_refused() {
        let mut body = comfy_body();
        body["comfy"]["canon_pin"] = json!("f".repeat(64));
        let refusal = parse_job_document(&body).expect_err("pin mismatch refused");
        assert!(refusal.0.contains("canon_pin mismatch"), "{refusal}");
    }

    // -- The lane gate ---------------------------------------------------

    #[test]
    fn a_declared_lane_is_parsed_onto_the_document() {
        let mut body = origination_body();
        body["lane"] = json!("nsfw");
        let doc = parse_job_document(&body).expect("a declared lane parses");
        assert_eq!(doc.lane, Some(lane_gate::ContentClass::Nsfw));
    }

    #[test]
    fn an_unknown_lane_is_refused_by_name() {
        let mut body = origination_body();
        body["lane"] = json!("adult");
        let refusal = parse_job_document(&body).expect_err("unknown lane refused");
        assert!(refusal.0.contains("unknown lane"), "{refusal}");
    }

    #[test]
    fn a_comfy_job_on_a_production_workflow_passes_the_gate() {
        let mut body = comfy_body();
        body["comfy"]["workflow"] =
            json!("75a650b4fa648eb4efbb77bb607c9a62009b1227fb0d198361289b823283ead5");
        let doc = parse_job_document(&body).expect("production workflow admitted");
        assert_eq!(doc.lane, Some(lane_gate::ContentClass::Nsfw));
    }

    #[test]
    fn a_comfy_job_on_an_evidence_graph_is_refused_by_the_gate() {
        let mut body = comfy_body();
        body["comfy"]["workflow"] =
            json!("810b98e2e9f628c320a63ac7566b83f84c2f9c82863acb9dfa23279e7df9a527");
        let refusal = parse_job_document(&body).expect_err("evidence graph refused");
        assert!(refusal.0.contains("route_disabled"), "{refusal}");
        assert!(refusal.0.contains("trials-20261103"), "{refusal}");
    }

    #[test]
    fn a_top_level_lane_disagreeing_with_the_declaration_is_refused() {
        let mut body = comfy_body();
        body["lane"] = json!("sfw");
        let refusal = parse_job_document(&body).expect_err("lane mismatch refused");
        assert!(refusal.0.contains("lane mismatch"), "{refusal}");
    }

    #[test]
    fn a_sidecar_round_trips_with_every_field_of_record() {
        let frame = ArtefactRecord {
            name: "frame.png".to_string(),
            kind: "origination".to_string(),
            // sha256("abc"), the published vector.
            sha256: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad".to_string(),
            bytes: 3,
        };
        let sidecar = Sidecar {
            job_id: "job-3".to_string(),
            route: Route::Origination,
            state: "done".to_string(),
            canon_pin: PIN.to_string(),
            vram_class: Some(VramClass::Standard),
            positive: Some("a portrait".to_string()),
            negative: Some("blurry".to_string()),
            seed: Some(271101),
            sampler: Some("dpmpp_2m".to_string()),
            scheduler: Some("karras".to_string()),
            steps: Some(30),
            cfg: Some(6.0),
            size_requested: Some((832, 1216)),
            size_chosen: Some((832, 1216)),
            edit_config: None,
            canvas_sha256: None,
            canvas_dimensions: None,
            upstream_engine: Some("torogao-gen".to_string()),
            upstream_job_id: Some("job-9".to_string()),
            noise_sha256: Some("ab".repeat(32)),
            comfy_job_hash: None,
            provenance: build_provenance(
                Route::Origination,
                json!([{
                    "id": "waiIllustriousSDXL_v170.safetensors",
                    "role": "checkpoint",
                    "version": Value::Null,
                    "sha256": "cd".repeat(32),
                }]),
                "torogao-gen/origination",
                &"ef".repeat(32),
                Some(271101),
                json!({"seed": 271101, "steps": 30}),
                std::slice::from_ref(&frame),
                "nsfw",
                None,
            ),
            artefacts: vec![frame],
            delivered_kind: Some("origination".to_string()),
            error: None,
            submitted_unix: 1_700_000_000,
            finished_unix: 1_700_000_100,
            elapsed_ms: Some(100_000),
        };
        let dir = std::env::temp_dir().join(format!(
            "torogao-gen-broker-lib-test-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let (path, sha) = write_sidecar(&dir, &sidecar).expect("writes");
        let bytes = std::fs::read(&path).expect("reads back");
        assert_eq!(sha, sha256_hex(&bytes), "reported sha is the file's sha");
        let value: Value = serde_json::from_slice(&bytes).expect("sidecar is json");
        assert_eq!(
            value,
            sidecar.to_value(),
            "file content is the sidecar value"
        );
        assert_eq!(value["canon_pin"], PIN);
        assert_eq!(value["artefacts"][0]["sha256"], sidecar.artefacts[0].sha256);
        assert_eq!(value["size_chosen"], json!({"width": 832, "height": 1216}));
        // The uniform provenance block rides the sidecar.
        let provenance = &value["provenance"];
        assert_eq!(provenance["record"], PROVENANCE_RECORD);
        assert_eq!(provenance["seat"], "torogao-gen-broker");
        assert_eq!(provenance["models"][0]["sha256"], "cd".repeat(32));
        assert_eq!(provenance["workflow"]["sha256"], "ef".repeat(32));
        assert_eq!(provenance["seed"], 271101);
        assert_eq!(provenance["reproducibility"]["class"], "same_seat");
        assert_eq!(provenance["origin_lane"], "NTRanch");
        assert_eq!(provenance["content_label"], "nsfw");
        assert_eq!(
            provenance["artefacts"][0]["sha256"],
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        std::fs::remove_dir_all(&dir).expect("cleanup");
    }

    #[test]
    fn provenance_residue_is_named_per_route() {
        // Origination is the deterministic seat: same-seat class.
        let (class, residue) = route_reproducibility(Route::Origination);
        assert_eq!(class, "same_seat");
        assert!(residue.expect("residue").contains("seeded counter stream"));
        // Both engine routes name their engine in the residue.
        for route in [Route::Edit, Route::Comfy] {
            let (class, residue) = route_reproducibility(route);
            assert_eq!(class, "external_engine");
            assert!(residue.expect("residue").contains("not bit-deterministic"));
        }
        // A residue note composes onto the route residue.
        let block = build_provenance(
            Route::Edit,
            json!([]),
            "torogao-edit-broker/edit",
            &"ab".repeat(32),
            Some(7),
            json!({}),
            &[],
            "nsfw",
            Some("the driver reported no weight hashes"),
        );
        let residue = block["reproducibility"]["residue"]
            .as_str()
            .expect("residue");
        assert!(residue.contains("sd-cli"), "{residue}");
        assert!(residue.contains("no weight hashes"), "{residue}");
    }
}
