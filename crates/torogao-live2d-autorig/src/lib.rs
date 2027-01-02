//! torogao-live2d-autorig: the clean-room auto-rig front end.
//!
//! Mechanism source of record: the Anime2.5DRig grill record
//! (hatch `~/workspace/grill-intake-20261229/anime25drig/GRILL.md`
//! §1.5 a–f, §2 items 1–6). This crate is an independent Rust
//! implementation from that mechanism description, in torogao's
//! own tree, emitting torogao-live2d's existing flat-rig spec
//! form. It shares no code with any other engine tree's build
//! of the same mechanism.
//!
//! Pipeline: named RGBA layers → name normalisation + 29-slot
//! classification → alpha hygiene (connected-component dust
//! removal) → L/R splitting → measured anchors (named
//! fallbacks) → strand detection (physics-authoring INPUT DATA,
//! not physics3 documents — build decision (ii)) → outline
//! measurement → alpha-aware grid meshing → `Spec` emission.
//!
//! Input shape (build decision (i)): decoded named RGBA layers.
//! The in-memory API takes them directly; the CLI loads either
//! a directory of PNGs (file stem = layer name, full-canvas) or
//! a torogao-layerdecomp `layerset/1` package directory
//! (`layerset.json` + `layers/<id>.png` crops placed at their
//! manifest crop offsets) — the shape torogao's own
//! layer-decomposition output takes. PSD container decoding
//! stays with the estate's existing ingest line; this crate
//! contains no PSD reader.

#![forbid(unsafe_code)]

use std::collections::BTreeMap;

use serde::Serialize;
use torogao_live2d::spec::{
    BindingSpec, CanvasSpec, DrawOrderGroupSpec, DrawOrderObjectSpec, DrawableSpec, GroupsSpec,
    KeyformSpec, ParameterSpec, PartSpec, Spec,
};

// ---------------------------------------------------------------------------
// Input

/// One decoded named RGBA layer, full-canvas sized.
#[derive(Debug, Clone)]
pub struct LayerInput {
    pub name: String,
    pub width: u32,
    pub height: u32,
    /// Row-major RGBA, `width * height * 4` bytes.
    pub rgba: Vec<u8>,
}

impl LayerInput {
    pub fn new(name: &str, width: u32, height: u32, rgba: Vec<u8>) -> Self {
        assert_eq!(rgba.len(), (width * height * 4) as usize, "RGBA size");
        Self {
            name: name.to_string(),
            width,
            height,
            rgba,
        }
    }
}

// ---------------------------------------------------------------------------
// 1. Slot table (DATA) + name normalisation

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Group {
    Head,
    Body,
}

#[derive(Debug, Clone, Copy)]
pub struct Slot {
    pub id: &'static str,
    pub aliases: &'static [&'static str],
    pub depth: f32,
    pub group: Group,
    pub physics: Option<&'static str>,
    pub fade: Option<&'static str>,
    pub split: bool,
    /// Mesh cell size in px at the 1280 px canvas reference.
    pub cell: u32,
}

/// The 29-slot alias/prior table. Aliases are stored in their
/// squashed form (see `normalise_name`).
pub static SLOTS: &[Slot] = &[
    Slot {
        id: "wings",
        aliases: &["wings", "wing", "翼"],
        depth: 0.48,
        group: Group::Body,
        physics: Some("sway"),
        fade: None,
        split: false,
        cell: 26,
    },
    Slot {
        id: "backhair",
        aliases: &["backhair", "rearhair", "後ろ髪"],
        depth: 0.55,
        group: Group::Head,
        physics: Some("hair"),
        fade: None,
        split: false,
        cell: 22,
    },
    Slot {
        id: "body",
        aliases: &["body", "torso", "体"],
        depth: 0.60,
        group: Group::Body,
        physics: None,
        fade: None,
        split: false,
        cell: 26,
    },
    Slot {
        id: "shoes",
        aliases: &["shoes", "shoe", "靴"],
        depth: 0.62,
        group: Group::Body,
        physics: None,
        fade: None,
        split: true,
        cell: 26,
    },
    Slot {
        id: "bottomwear",
        aliases: &["bottomwear", "bottoms", "pants", "下着"],
        depth: 0.65,
        group: Group::Body,
        physics: None,
        fade: None,
        split: false,
        cell: 26,
    },
    Slot {
        id: "skirt",
        aliases: &["skirt", "スカート"],
        depth: 0.66,
        group: Group::Body,
        physics: Some("sway"),
        fade: None,
        split: false,
        cell: 26,
    },
    Slot {
        id: "topwear",
        aliases: &["topwear", "top", "shirt", "上着"],
        depth: 0.70,
        group: Group::Body,
        physics: None,
        fade: None,
        split: false,
        cell: 26,
    },
    Slot {
        id: "arms",
        aliases: &["arms", "arm", "腕"],
        depth: 0.72,
        group: Group::Body,
        physics: None,
        fade: None,
        split: true,
        cell: 26,
    },
    Slot {
        id: "hands",
        aliases: &["hands", "hand", "手"],
        depth: 0.74,
        group: Group::Body,
        physics: None,
        fade: None,
        split: true,
        cell: 26,
    },
    Slot {
        id: "tail",
        aliases: &["tail", "しっぽ"],
        depth: 0.50,
        group: Group::Body,
        physics: Some("sway"),
        fade: None,
        split: false,
        cell: 26,
    },
    Slot {
        id: "neck",
        aliases: &["neck", "首"],
        depth: 0.80,
        group: Group::Head,
        physics: None,
        fade: None,
        split: false,
        cell: 26,
    },
    Slot {
        id: "ears",
        aliases: &["ears", "ear", "耳"],
        depth: 0.95,
        group: Group::Head,
        physics: None,
        fade: None,
        split: true,
        cell: 26,
    },
    Slot {
        id: "face",
        aliases: &["face", "顔"],
        depth: 1.00,
        group: Group::Head,
        physics: None,
        fade: None,
        split: false,
        cell: 15,
    },
    Slot {
        id: "eyewhite",
        aliases: &["eyewhite", "whiteofeye", "白目"],
        depth: 1.02,
        group: Group::Head,
        physics: None,
        fade: Some("eyeOpen"),
        split: true,
        cell: 7,
    },
    Slot {
        id: "blush",
        aliases: &["blush", "頬"],
        depth: 1.02,
        group: Group::Head,
        physics: None,
        fade: None,
        split: false,
        cell: 26,
    },
    Slot {
        id: "facedetail",
        aliases: &["facedetail", "detail"],
        depth: 1.02,
        group: Group::Head,
        physics: None,
        fade: None,
        split: false,
        cell: 26,
    },
    Slot {
        id: "mouth_open",
        aliases: &["mouthopen", "openmouth", "口開"],
        depth: 1.03,
        group: Group::Head,
        physics: None,
        fade: Some("mouthOpen"),
        split: false,
        cell: 5,
    },
    Slot {
        id: "mouth_close",
        aliases: &["mouthclose", "closedmouth", "mouthclosed", "口閉"],
        depth: 1.03,
        group: Group::Head,
        physics: None,
        fade: Some("mouthClose"),
        split: false,
        cell: 5,
    },
    Slot {
        id: "nose",
        aliases: &["nose", "鼻"],
        depth: 1.03,
        group: Group::Head,
        physics: None,
        fade: None,
        split: false,
        cell: 26,
    },
    Slot {
        id: "irides",
        aliases: &["irides", "iris", "pupil", "瞳"],
        depth: 1.04,
        group: Group::Head,
        physics: None,
        fade: Some("eyeOpen"),
        split: true,
        cell: 7,
    },
    Slot {
        id: "eyebrow",
        aliases: &["eyebrow", "brow", "眉"],
        depth: 1.05,
        group: Group::Head,
        physics: None,
        fade: None,
        split: true,
        cell: 7,
    },
    Slot {
        id: "eyelash",
        aliases: &["eyelash", "lash", "lashes", "睫毛"],
        depth: 1.06,
        group: Group::Head,
        physics: None,
        fade: Some("eyeOpen"),
        split: true,
        cell: 7,
    },
    Slot {
        id: "eyeclose",
        aliases: &["eyeclose", "closedeye", "eyeclosed", "閉目"],
        depth: 1.06,
        group: Group::Head,
        physics: None,
        fade: Some("eyeClose"),
        split: true,
        cell: 7,
    },
    Slot {
        id: "earrings",
        aliases: &["earrings", "earring", "耳飾"],
        depth: 1.07,
        group: Group::Head,
        physics: Some("sway"),
        fade: None,
        split: true,
        cell: 26,
    },
    Slot {
        id: "sidehair",
        aliases: &["sidehair", "sidelocks", "横髪"],
        depth: 1.08,
        group: Group::Head,
        physics: Some("hair"),
        fade: None,
        split: true,
        cell: 22,
    },
    Slot {
        id: "ribbon",
        aliases: &["ribbon", "bow", "リボン"],
        depth: 1.09,
        group: Group::Head,
        physics: Some("sway"),
        fade: None,
        split: false,
        cell: 26,
    },
    Slot {
        id: "fronthair",
        aliases: &["fronthair", "bangs", "前髪"],
        depth: 1.10,
        group: Group::Head,
        physics: Some("hair"),
        fade: None,
        split: false,
        cell: 22,
    },
    Slot {
        id: "hairaccessory",
        aliases: &["hairaccessory", "hairornament", "髪飾"],
        depth: 1.12,
        group: Group::Head,
        physics: None,
        fade: None,
        split: false,
        cell: 26,
    },
    Slot {
        id: "ahoge",
        aliases: &["ahoge", "cowlick", "アホ毛"],
        depth: 1.30,
        group: Group::Head,
        physics: Some("hair"),
        fade: None,
        split: false,
        cell: 22,
    },
];

pub fn slot_by_id(id: &str) -> Option<&'static Slot> {
    SLOTS.iter().find(|s| s.id == id)
}

/// NFKC-lite normalisation per the grill record: fullwidth
/// ASCII folds to ASCII, lower-case, "のコピー" and " copy N"
/// suffixes stripped, then spaces/`_`/`-`/dots removed.
/// Returns (squashed base, numbered variant if any).
pub fn normalise_name(raw: &str) -> (String, Option<u32>) {
    let mut s: String = raw
        .chars()
        .map(|c| {
            let u = c as u32;
            if (0xFF01..=0xFF5E).contains(&u) {
                char::from_u32(u - 0xFEE0).unwrap_or(c)
            } else if c == '\u{3000}' {
                ' '
            } else {
                c
            }
        })
        .collect::<String>()
        .to_lowercase();
    if let Some(pos) = s.find("のコピー") {
        s.truncate(pos);
    }
    // " copy" / " copy N" suffix (Photoshop-style duplicates).
    if let Some(pos) = s.rfind(" copy") {
        let tail = &s[pos + 5..];
        if tail.is_empty() || tail.trim().chars().all(|c| c.is_ascii_digit()) {
            s.truncate(pos);
        }
    }
    let squashed: String = s
        .chars()
        .filter(|c| !matches!(c, ' ' | '_' | '-' | '.'))
        .collect();
    // Numbered variant: trailing digits on a known base.
    let digits: String = squashed
        .chars()
        .rev()
        .take_while(|c| c.is_ascii_digit())
        .collect::<String>()
        .chars()
        .rev()
        .collect();
    if !digits.is_empty() && digits.len() < squashed.len() {
        let base = &squashed[..squashed.len() - digits.len()];
        if SLOTS
            .iter()
            .any(|slot| slot.aliases.contains(&base) || slot.id == base)
        {
            return (base.to_string(), digits.parse().ok());
        }
    }
    (squashed, None)
}

/// Classify one layer name. `hair` bare and `mouth` bare are
/// the record's special cases (hair needs draw order, resolved
/// by the caller; bare `mouth` → `mouth_open`).
pub fn classify_name(raw: &str) -> Option<(&'static Slot, Option<u32>)> {
    let (base, variant) = normalise_name(raw);
    if base == "mouth" {
        return slot_by_id("mouth_open").map(|s| (s, variant));
    }
    if base == "hair" {
        return None; // caller resolves front/back by draw order vs face
    }
    for slot in SLOTS {
        if slot.id == base || slot.aliases.contains(&base.as_str()) {
            return Some((slot, variant));
        }
    }
    None
}

/// (bbox, centroid) of the cleaned face layer, when present.
type FaceRef = ((u32, u32, u32, u32), (f64, f64));

// ---------------------------------------------------------------------------
// 2. Alpha hygiene + components

pub const DUST_ALPHA: u8 = 16;
pub const DUST_MIN_PX: usize = 40;
pub const OUTLINE_ALPHA: u8 = 48;

/// Connected components (4-connectivity) over `alpha > thr`.
/// Returns label map (0 = none) and per-component pixel lists'
/// sizes/centroids in label order (label = index + 1).
pub struct Components {
    pub labels: Vec<u32>,
    pub sizes: Vec<usize>,
    pub centroids: Vec<(f64, f64)>,
    pub boxes: Vec<(u32, u32, u32, u32)>, // x, y, w, h
}

pub fn components(alpha: &[u8], w: u32, h: u32, thr: u8) -> Components {
    let n = (w * h) as usize;
    let mut labels = vec![0u32; n];
    let mut sizes = Vec::new();
    let mut centroids = Vec::new();
    let mut boxes = Vec::new();
    let mut stack: Vec<usize> = Vec::new();
    for start in 0..n {
        if alpha[start] <= thr || labels[start] != 0 {
            continue;
        }
        let label = (sizes.len() + 1) as u32;
        let (mut sx, mut sy, mut count) = (0f64, 0f64, 0usize);
        let (mut minx, mut miny, mut maxx, mut maxy) = (w, h, 0u32, 0u32);
        stack.push(start);
        labels[start] = label;
        while let Some(i) = stack.pop() {
            let (x, y) = ((i as u32) % w, (i as u32) / w);
            sx += x as f64;
            sy += y as f64;
            count += 1;
            minx = minx.min(x);
            miny = miny.min(y);
            maxx = maxx.max(x);
            maxy = maxy.max(y);
            let neighbours = [
                (x > 0).then(|| i - 1),
                (x + 1 < w).then(|| i + 1),
                (y > 0).then(|| i - w as usize),
                (y + 1 < h).then(|| i + w as usize),
            ];
            for nb in neighbours.into_iter().flatten() {
                if alpha[nb] > thr && labels[nb] == 0 {
                    labels[nb] = label;
                    stack.push(nb);
                }
            }
        }
        sizes.push(count);
        centroids.push((sx / count as f64, sy / count as f64));
        boxes.push((minx, miny, maxx - minx + 1, maxy - miny + 1));
    }
    Components {
        labels,
        sizes,
        centroids,
        boxes,
    }
}

/// Dust removal: keep components ≥40 px (alpha >16), dilate
/// the keep-mask by 3 px, zero everything else. Returns the
/// cleaned alpha map.
pub fn clean_alpha(alpha: &[u8], w: u32, h: u32) -> Vec<u8> {
    let comps = components(alpha, w, h, DUST_ALPHA);
    let n = (w * h) as usize;
    let mut keep = vec![false; n];
    for (li, &size) in comps.sizes.iter().enumerate() {
        if size >= DUST_MIN_PX {
            let label = (li + 1) as u32;
            for (i, &l) in comps.labels.iter().enumerate() {
                if l == label {
                    keep[i] = true;
                }
            }
        }
    }
    // Dilate keep-mask by 3 px (Chebyshev, 3 passes).
    for _ in 0..3 {
        let prev = keep.clone();
        for y in 0..h {
            for x in 0..w {
                let i = (y * w + x) as usize;
                if prev[i] {
                    continue;
                }
                let mut any = false;
                for dy in -1i32..=1 {
                    for dx in -1i32..=1 {
                        let (nx, ny) = (x as i32 + dx, y as i32 + dy);
                        if nx >= 0
                            && ny >= 0
                            && nx < w as i32
                            && ny < h as i32
                            && prev[(ny * w as i32 + nx) as usize]
                        {
                            any = true;
                        }
                    }
                }
                keep[i] = any;
            }
        }
    }
    alpha
        .iter()
        .zip(keep.iter())
        .map(|(a, k)| if *k { *a } else { 0 })
        .collect()
}

fn alpha_map(layer: &LayerInput) -> Vec<u8> {
    (0..layer.width * layer.height)
        .map(|i| layer.rgba[(i * 4 + 3) as usize])
        .collect()
}

fn bbox_of(alpha: &[u8], w: u32, h: u32, thr: u8) -> Option<(u32, u32, u32, u32)> {
    let (mut minx, mut miny, mut maxx, mut maxy) = (w, h, 0u32, 0u32);
    let mut any = false;
    for y in 0..h {
        for x in 0..w {
            if alpha[(y * w + x) as usize] > thr {
                any = true;
                minx = minx.min(x);
                miny = miny.min(y);
                maxx = maxx.max(x);
                maxy = maxy.max(y);
            }
        }
    }
    any.then_some((minx, miny, maxx - minx + 1, maxy - miny + 1))
}

fn centroid_of(alpha: &[u8], w: u32, h: u32, thr: u8) -> Option<(f64, f64)> {
    let (mut sx, mut sy, mut sw) = (0f64, 0f64, 0f64);
    for y in 0..h {
        for x in 0..w {
            let a = alpha[(y * w + x) as usize] as f64;
            if a > thr as f64 {
                sx += x as f64 * a;
                sy += y as f64 * a;
                sw += a;
            }
        }
    }
    (sw > 0.0).then_some((sx / sw, sy / sw))
}

// ---------------------------------------------------------------------------
// Report types

#[derive(Debug, Clone, Serialize)]
pub struct ClassifiedLayer {
    pub source_name: String,
    pub slot: Option<String>,
    pub variant: Option<u32>,
    pub group: Option<String>,
    pub depth: Option<f32>,
    pub physics: Option<String>,
    pub fade: Option<String>,
    pub split: bool,
    pub unknown: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct PartOut {
    pub id: String,
    pub slot: String,
    pub side: Option<String>, // "L" | "R" | None
    pub group: String,
    pub depth: f32,
    pub bbox: [u32; 4],
    pub centroid: [f64; 2],
    pub painted_px: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct Anchors {
    pub face_box: [f64; 4],
    pub face_centroid: [f64; 2],
    pub face_scale: f64,
    pub eye_l: Option<EyeAnchor>,
    pub eye_r: Option<EyeAnchor>,
    pub mouth_box: Option<[f64; 4]>,
    pub mouth_centroid: Option<[f64; 2]>,
    pub neck_pivot: [f64; 2],
    pub body_pivot: [f64; 2],
    /// Every fallback taken, by name.
    pub fallbacks: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct EyeAnchor {
    pub box_: [f64; 4],
    pub iris_centroid: [f64; 2],
    pub closed_line_y: f64,
}

/// Physics-authoring INPUT DATA (decision (ii)): a strand path
/// a physics authoring step consumes. Not a physics3 document.
#[derive(Debug, Clone, Serialize)]
pub struct Strand {
    pub part: String,
    pub root: [f64; 2],
    pub tip: [f64; 2],
    /// Centre-line points, root → tip.
    pub path: Vec<[f64; 2]>,
    /// Polyline length of , px — the length field a
    /// physics authoring step consumes.
    pub length: f64,
    /// `along` parameter per path point, 0 at root, 1 at tip.
    pub along: Vec<f64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Outline {
    pub part: String,
    /// Per-column (x, top, bottom, alpha-weighted centre).
    pub columns: Vec<[f64; 4]>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Report {
    pub format: &'static str,
    pub canvas: [u32; 2],
    pub classification: Vec<ClassifiedLayer>,
    pub parts: Vec<PartOut>,
    pub anchors: Anchors,
    pub strands: Vec<Strand>,
    pub outlines: Vec<Outline>,
    pub mesh: MeshStats,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct MeshStats {
    pub vertices_total: usize,
    pub cap: usize,
    pub painted_cells_dropped: usize,
}

pub const VERTEX_CAP: usize = 65_000;
/// torogao-live2d's own per-drawable bound (moc3 i16 indices).
pub const DRAWABLE_VERTEX_MAX: usize = 32_767;

// ---------------------------------------------------------------------------
// Internal part after hygiene/split

struct WorkPart {
    id: String,
    slot: &'static Slot,
    side: Option<&'static str>,
    group: Group,
    alpha: Vec<u8>, // full-canvas, cleaned (+ split-masked)
    bbox: (u32, u32, u32, u32),
    centroid: (f64, f64),
    painted: usize,
}

// ---------------------------------------------------------------------------
// 5. Strand detection

fn box_smooth(values: &[f64], k: usize) -> Vec<f64> {
    let half = (k / 2) as i32;
    values
        .iter()
        .enumerate()
        .map(|(i, _)| {
            let (mut sum, mut n) = (0f64, 0f64);
            for d in -half..=half {
                let j = i as i32 + d;
                if j >= 0 && (j as usize) < values.len() {
                    sum += values[j as usize];
                    n += 1.0;
                }
            }
            sum / n
        })
        .collect()
}

/// Strands for one part: per-column silhouette bottom profile,
/// box-smoothed (k=41), prominence peaks (≤6), centre-line
/// trace upward (3 px steps, ≤16 points).
fn detect_strands(part: &WorkPart, w: u32, h: u32) -> Vec<Strand> {
    let (bx, by, bw, bh) = part.bbox;
    let _ = h;
    let mut bottom = vec![f64::NEG_INFINITY; bw as usize];
    for cx in 0..bw {
        let x = bx + cx;
        for y in (by..by + bh).rev() {
            if part.alpha[(y * w + x) as usize] > OUTLINE_ALPHA {
                bottom[cx as usize] = y as f64;
                break;
            }
        }
    }
    let finite: Vec<f64> = bottom.iter().copied().filter(|v| v.is_finite()).collect();
    if finite.is_empty() {
        return Vec::new();
    }
    let floor = finite.iter().copied().fold(f64::INFINITY, f64::min);
    let filled: Vec<f64> = bottom
        .iter()
        .map(|v| if v.is_finite() { *v } else { floor })
        .collect();
    let smooth = box_smooth(&filled, 41);
    // Prominence peaks on the smoothed bottom profile. True
    // prominence: scan each side until a higher value or the
    // profile edge; the peak must rise >= 2 px over the higher
    // of the two side minima. (A fixed +-20 window is smaller
    // than the k=41 smoothing plateau and reads 0 on real
    // peaks - measured on the gate specimen.)
    let mut peaks: Vec<(usize, f64)> = Vec::new();
    for i in 1..smooth.len().saturating_sub(1) {
        if smooth[i] >= smooth[i - 1] && smooth[i] > smooth[i + 1] {
            let v = smooth[i];
            let mut lo = v;
            for j in (0..i).rev() {
                if smooth[j] > v {
                    break;
                }
                lo = lo.min(smooth[j]);
            }
            let mut ro = v;
            for val in &smooth[i + 1..] {
                if *val > v {
                    break;
                }
                ro = ro.min(*val);
            }
            let prominence = v - lo.max(ro);
            if prominence >= 2.0 {
                peaks.push((i, prominence));
            }
        }
    }
    peaks.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    // Grill §1.5d: ≤6 strands for hair, fewer for sway parts.
    peaks.truncate(if part.slot.physics == Some("sway") {
        3
    } else {
        6
    });
    peaks.sort_by_key(|p| p.0);
    let mut out = Vec::new();
    for (ci, _) in peaks {
        // Tip localisation: walk downhill from the smoothed
        // peak to its basin (valley-bounded), then take the
        // unsmoothed profile's deepest columns in the basin -
        // their mean x and depth are the measured tip. (The
        // smoothed peak position itself is shifted by the
        // k=41 window and its height is damped.)
        let (mut bl, mut br) = (ci, ci);
        while bl > 0 && smooth[bl - 1] <= smooth[bl] {
            bl -= 1;
        }
        while br + 1 < smooth.len() && smooth[br + 1] <= smooth[br] {
            br += 1;
        }
        let deepest = filled[bl..=br].iter().copied().fold(f64::MIN, f64::max);
        let cols: Vec<usize> = (bl..=br).filter(|&c| filled[c] == deepest).collect();
        let tip = [
            bx as f64 + cols.iter().sum::<usize>() as f64 / cols.len() as f64,
            deepest,
        ];
        // Centre-line trace upward from the tip.
        let mut path = Vec::new();
        let (mut cx, mut cy) = (tip[0], tip[1]);
        for _ in 0..200 {
            path.push([cx, cy]);
            if path.len() >= 16 || cy <= by as f64 + 3.0 {
                break;
            }
            cy -= 3.0;
            // Recentre on the painted run at this row.
            let row = cy.round() as u32;
            let (mut sx, mut n) = (0f64, 0f64);
            for x in bx..bx + bw {
                if row < h && part.alpha[(row * w + x) as usize] > OUTLINE_ALPHA {
                    // Only the run nearest the current centre.
                    if (x as f64 - cx).abs() <= 24.0 {
                        sx += x as f64;
                        n += 1.0;
                    }
                }
            }
            if n > 0.0 {
                cx = sx / n;
            }
        }
        path.reverse();
        let m = path.len();
        let along: Vec<f64> = (0..m)
            .map(|i| {
                if m > 1 {
                    i as f64 / (m - 1) as f64
                } else {
                    0.0
                }
            })
            .collect();
        let length = path
            .windows(2)
            .map(|w| ((w[1][0] - w[0][0]).powi(2) + (w[1][1] - w[0][1]).powi(2)).sqrt())
            .sum();
        out.push(Strand {
            part: part.id.clone(),
            root: *path.first().unwrap_or(&tip),
            tip: *path.last().unwrap_or(&tip),
            path,
            along,
            length,
        });
    }
    out
}

// ---------------------------------------------------------------------------
// 6. Outline measurement

fn measure_outline(part: &WorkPart, w: u32) -> Outline {
    let (bx, by, bw, bh) = part.bbox;
    let mut tops = Vec::new();
    let mut bottoms = Vec::new();
    let mut centres = Vec::new();
    for cx in 0..bw {
        let x = bx + cx;
        let (mut top, mut bottom, mut sw, mut sy) = (f64::NAN, f64::NAN, 0f64, 0f64);
        for y in by..by + bh {
            let a = part.alpha[(y * w + x) as usize];
            if a >= OUTLINE_ALPHA {
                if top.is_nan() {
                    top = y as f64;
                }
                bottom = y as f64;
                sw += a as f64;
                sy += y as f64 * a as f64;
            }
        }
        tops.push(top);
        bottoms.push(bottom);
        centres.push(if sw > 0.0 { sy / sw } else { f64::NAN });
    }
    let fill = |v: &Vec<f64>| -> Vec<f64> {
        let first = v.iter().copied().find(|x| x.is_finite()).unwrap_or(0.0);
        v.iter()
            .map(|x| if x.is_finite() { *x } else { first })
            .collect()
    };
    let tops = box_smooth(&fill(&tops), 5);
    let bottoms = box_smooth(&fill(&bottoms), 5);
    let centres = box_smooth(&fill(&centres), 5);
    Outline {
        part: part.id.clone(),
        columns: (0..bw as usize)
            .map(|i| [bx as f64 + i as f64, tops[i], bottoms[i], centres[i]])
            .collect(),
    }
}

// ---------------------------------------------------------------------------
// 6 (cont). Alpha-aware grid meshing

struct Mesh {
    /// Grid points in canvas px: (x, y).
    points: Vec<(f64, f64)>,
    uvs: Vec<(f64, f64)>, // atlas-normalised, filled by caller
    indices: Vec<i32>,
    painted_dropped: usize,
}

/// Grid over the part bbox; cell size by role scaled from the
/// 1280 px reference; painted-cell culling with 1 px bleed;
/// midline-mirrored diagonal; vertex cap enforced by growing
/// the cell size.
fn build_mesh(part: &WorkPart, w: u32, canvas_w: u32) -> Mesh {
    let (bx, by, bw, bh) = part.bbox;
    let scale = canvas_w as f64 / 1280.0;
    let mut cell = (part.slot.cell as f64 * scale).max(2.0);
    loop {
        let cols = ((bw as f64) / cell).ceil() as usize;
        let rows = ((bh as f64) / cell).ceil() as usize;
        let mut kept_cells: Vec<(usize, usize)> = Vec::new();
        let mut dropped = 0usize;
        for r in 0..rows {
            for c in 0..cols {
                let (x0, y0) = (bx as f64 + c as f64 * cell, by as f64 + r as f64 * cell);
                let (x1, y1) = (
                    (x0 + cell).min((bx + bw) as f64),
                    (y0 + cell).min((by + bh) as f64),
                );
                // Painted check with 1 px bleed.
                let (px0, py0) = ((x0 as i32 - 1).max(0) as u32, (y0 as i32 - 1).max(0) as u32);
                let (px1, py1) = (
                    ((x1 as i32 + 1).min(w as i32)) as u32,
                    ((y1 as i32 + 1).min(part.alpha.len() as i32 / w as i32)) as u32,
                );
                let mut painted = false;
                'scan: for y in py0..py1 {
                    for x in px0..px1 {
                        if part.alpha[(y * w + x) as usize] > DUST_ALPHA {
                            painted = true;
                            break 'scan;
                        }
                    }
                }
                if painted {
                    kept_cells.push((c, r));
                } else {
                    dropped += 1;
                }
            }
        }
        // Vertices = grid points touched by kept cells.
        let mut index_of: BTreeMap<(usize, usize), i32> = BTreeMap::new();
        let mut points = Vec::new();
        let mut indices = Vec::new();
        let mid_x = bx as f64 + bw as f64 / 2.0;
        for (c, r) in &kept_cells {
            let corners = [(*c, *r), (*c + 1, *r), (*c, *r + 1), (*c + 1, *r + 1)];
            let mut idx = [0i32; 4];
            for (k, corner) in corners.iter().enumerate() {
                let id = *index_of.entry(*corner).or_insert_with(|| {
                    let (gx, gy) = *corner;
                    let x = (bx as f64 + gx as f64 * cell).min((bx + bw) as f64);
                    let y = (by as f64 + gy as f64 * cell).min((by + bh) as f64);
                    points.push((x, y));
                    (points.len() - 1) as i32
                });
                idx[k] = id;
            }
            // Diagonal mirrored across the part midline.
            let cell_cx = bx as f64 + (*c as f64 + 0.5) * cell;
            if cell_cx < mid_x {
                indices.extend([idx[0], idx[1], idx[2], idx[1], idx[3], idx[2]]);
            } else {
                indices.extend([idx[0], idx[1], idx[3], idx[0], idx[3], idx[2]]);
            }
        }
        if points.len() <= DRAWABLE_VERTEX_MAX || cell >= bw.max(bh) as f64 {
            return Mesh {
                points,
                uvs: Vec::new(),
                indices,
                painted_dropped: dropped,
            };
        }
        cell *= 1.5;
    }
}

// ---------------------------------------------------------------------------
// The front end

pub struct Rigged {
    pub spec: Spec,
    pub report: Report,
    /// Atlas RGBA (all parts' crops stacked vertically).
    pub atlas: LayerInput,
}

/// Run the whole front end over full-canvas named layers
/// (draw order = slice order, back → front).
pub fn autorig(name: &str, layers: &[LayerInput]) -> Rigged {
    let (cw, ch) = layers
        .first()
        .map(|l| (l.width, l.height))
        .unwrap_or((1, 1));
    let mut warnings: Vec<String> = Vec::new();
    let mut classification: Vec<ClassifiedLayer> = Vec::new();

    // Face reference first (for split + unknown-group guess):
    // the face slot's cleaned bbox/centroid if present.
    let mut face_ref: Option<FaceRef> = None;
    for layer in layers {
        if let Some((slot, _)) = classify_name(&layer.name)
            && slot.id == "face"
        {
            let a = clean_alpha(&alpha_map(layer), cw, ch);
            if let (Some(b), Some(c)) = (
                bbox_of(&a, cw, ch, DUST_ALPHA),
                centroid_of(&a, cw, ch, DUST_ALPHA),
            ) {
                face_ref = Some((b, c));
            }
        }
    }
    let face_cx = face_ref
        .map(|(b, _)| b.0 as f64 + b.2 as f64 / 2.0)
        .unwrap_or(cw as f64 / 2.0);

    // Bare `hair` resolution by draw order vs face.
    let face_index = layers
        .iter()
        .position(|l| classify_name(&l.name).is_some_and(|(s, _)| s.id == "face"));

    let mut parts: Vec<WorkPart> = Vec::new();
    for (li, layer) in layers.iter().enumerate() {
        let (base, _) = normalise_name(&layer.name);
        let classified = if base == "hair" {
            let slot = match face_index {
                Some(fi) if li < fi => slot_by_id("backhair"),
                _ => slot_by_id("fronthair"),
            };
            slot.map(|s| (s, None))
        } else {
            classify_name(&layer.name)
        };
        let cleaned = clean_alpha(&alpha_map(layer), cw, ch);
        let painted = cleaned.iter().filter(|a| **a > DUST_ALPHA).count();
        match classified {
            Some((slot, variant)) => {
                classification.push(ClassifiedLayer {
                    source_name: layer.name.clone(),
                    slot: Some(slot.id.to_string()),
                    variant,
                    group: Some(format!("{:?}", slot.group).to_lowercase()),
                    depth: Some(slot.depth),
                    physics: slot.physics.map(str::to_string),
                    fade: slot.fade.map(str::to_string),
                    split: slot.split,
                    unknown: false,
                });
                if painted == 0 {
                    warnings.push(format!(
                        "EMPTY_LAYER: layer '{}' (slot {}) has no paint after alpha hygiene; no part emitted",
                        layer.name, slot.id
                    ));
                    continue;
                }
                if slot.split {
                    let comps = components(&cleaned, cw, ch, DUST_ALPHA);
                    let mut sides: BTreeMap<&'static str, Vec<u8>> = BTreeMap::new();
                    for (ci, cent) in comps.centroids.iter().enumerate() {
                        if comps.sizes[ci] < DUST_MIN_PX {
                            continue;
                        }
                        let side = if cent.0 < face_cx { "L" } else { "R" };
                        let mask = sides
                            .entry(side)
                            .or_insert_with(|| vec![0u8; (cw * ch) as usize]);
                        let label = (ci + 1) as u32;
                        for (i, &l) in comps.labels.iter().enumerate() {
                            if l == label {
                                mask[i] = cleaned[i];
                            }
                        }
                    }
                    for (side, alpha) in sides {
                        if let (Some(b), Some(c)) = (
                            bbox_of(&alpha, cw, ch, DUST_ALPHA),
                            centroid_of(&alpha, cw, ch, DUST_ALPHA),
                        ) {
                            let n = alpha.iter().filter(|a| **a > DUST_ALPHA).count();
                            parts.push(WorkPart {
                                id: format!("{}_{}", slot.id, side),
                                slot,
                                side: Some(side),
                                group: slot.group,
                                alpha,
                                bbox: b,
                                centroid: c,
                                painted: n,
                            });
                        }
                    }
                } else if let (Some(b), Some(c)) = (
                    bbox_of(&cleaned, cw, ch, DUST_ALPHA),
                    centroid_of(&cleaned, cw, ch, DUST_ALPHA),
                ) {
                    parts.push(WorkPart {
                        id: slot.id.to_string(),
                        slot,
                        side: None,
                        group: slot.group,
                        alpha: cleaned,
                        bbox: b,
                        centroid: c,
                        painted,
                    });
                }
            }
            None => {
                // Unknown: REPORTED, never silently placed. It
                // still loads (grill §1.5a) with its group
                // guessed from the alpha centroid vs the face
                // box, and a diagnostic warning.
                let cent = centroid_of(&cleaned, cw, ch, DUST_ALPHA);
                let guessed = match (cent, face_ref) {
                    (Some((_, cy)), Some((fb, _))) => {
                        if cy < (fb.1 + fb.3) as f64 {
                            Group::Head
                        } else {
                            Group::Body
                        }
                    }
                    _ => Group::Body,
                };
                warnings.push(format!(
                    "UNKNOWN_LAYER: layer '{}' matches no slot; reported, never silently placed — it loads in guessed group {:?} with the face slot's mesh role and depth prior",
                    layer.name, guessed
                ));
                classification.push(ClassifiedLayer {
                    source_name: layer.name.clone(),
                    slot: None,
                    variant: None,
                    group: Some(format!("{guessed:?}").to_lowercase()),
                    depth: Some(1.00),
                    physics: None,
                    fade: None,
                    split: false,
                    unknown: true,
                });
                if painted > 0
                    && let (Some(b), Some(c)) = (
                        bbox_of(&cleaned, cw, ch, DUST_ALPHA),
                        centroid_of(&cleaned, cw, ch, DUST_ALPHA),
                    )
                {
                    // Unknown parts ride the face slot's mesh
                    // role at the guessed depth.
                    parts.push(WorkPart {
                        id: format!("unknown_{li}"),
                        slot: slot_by_id("face").expect("face slot"),
                        side: None,
                        group: guessed,
                        alpha: cleaned,
                        bbox: b,
                        centroid: c,
                        painted,
                    });
                }
            }
        }
    }

    // --- Anchors (measured, named fallbacks) ---
    let mut fallbacks: Vec<String> = Vec::new();
    let find = |id: &str| parts.iter().find(|p| p.id == id);
    let (face_box, face_centroid) = match find("face") {
        Some(p) => (
            [
                p.bbox.0 as f64,
                p.bbox.1 as f64,
                p.bbox.2 as f64,
                p.bbox.3 as f64,
            ],
            [p.centroid.0, p.centroid.1],
        ),
        None => {
            fallbacks.push("face_from_head_union".to_string());
            let head: Vec<&WorkPart> = parts.iter().filter(|p| p.group == Group::Head).collect();
            if head.is_empty() {
                fallbacks.push("face_canvas_centre".to_string());
                (
                    [0.0, 0.0, cw as f64, ch as f64],
                    [cw as f64 / 2.0, ch as f64 / 2.0],
                )
            } else {
                let minx = head.iter().map(|p| p.bbox.0).min().unwrap_or(0) as f64;
                let miny = head.iter().map(|p| p.bbox.1).min().unwrap_or(0) as f64;
                let maxx = head.iter().map(|p| p.bbox.0 + p.bbox.2).max().unwrap_or(0) as f64;
                let maxy = head.iter().map(|p| p.bbox.1 + p.bbox.3).max().unwrap_or(0) as f64;
                (
                    [minx, miny, maxx - minx, maxy - miny],
                    [(minx + maxx) / 2.0, (miny + maxy) / 2.0],
                )
            }
        }
    };
    let face_scale = face_box[2] / 333.0;
    let mut eye = |side: &str| -> Option<EyeAnchor> {
        let white = find(&format!("eyewhite_{side}"))?;
        let box_ = [
            white.bbox.0 as f64,
            white.bbox.1 as f64,
            white.bbox.2 as f64,
            white.bbox.3 as f64,
        ];
        let iris_centroid = match find(&format!("irides_{side}")) {
            Some(iris) => [iris.centroid.0, iris.centroid.1],
            None => {
                fallbacks.push(format!("iris_from_eyewhite_centroid_{side}"));
                [white.centroid.0, white.centroid.1]
            }
        };
        let closed_line_y = match find(&format!("eyeclose_{side}")) {
            Some(close) => close.centroid.1,
            None => {
                fallbacks.push(format!("closed_line_62pct_{side}"));
                box_[1] + 0.62 * box_[3]
            }
        };
        Some(EyeAnchor {
            box_,
            iris_centroid,
            closed_line_y,
        })
    };
    let eye_l = eye("L");
    let eye_r = eye("R");
    let (mouth_box, mouth_centroid) = match find("mouth_open").or_else(|| {
        let m = find("mouth_close");
        if m.is_some() {
            fallbacks.push("mouth_from_mouth_close".to_string());
        }
        m
    }) {
        Some(m) => (
            Some([
                m.bbox.0 as f64,
                m.bbox.1 as f64,
                m.bbox.2 as f64,
                m.bbox.3 as f64,
            ]),
            Some([m.centroid.0, m.centroid.1]),
        ),
        None => (None, None),
    };
    let neck_pivot = match find("neck") {
        Some(n) => [n.centroid.0, n.bbox.1 as f64 + 0.85 * n.bbox.3 as f64],
        None => {
            fallbacks.push("neck_from_face_bottom".to_string());
            [face_centroid[0], face_box[1] + face_box[3]]
        }
    };
    let body_pivot = [face_centroid[0], ch as f64];
    let anchors = Anchors {
        face_box,
        face_centroid,
        face_scale,
        eye_l,
        eye_r,
        mouth_box,
        mouth_centroid,
        neck_pivot,
        body_pivot,
        fallbacks: fallbacks.clone(),
    };

    // --- Strands + outlines ---
    let mut strands = Vec::new();
    for p in &parts {
        if p.slot.physics.is_some() {
            strands.extend(detect_strands(p, cw, ch));
        }
    }
    let mut outlines = Vec::new();
    for p in &parts {
        if matches!(
            p.slot.id,
            "eyewhite" | "mouth_open" | "eyeclose" | "mouth_close"
        ) {
            outlines.push(measure_outline(p, cw));
        }
    }

    // --- Atlas: stack part crops vertically ---
    let atlas_w = parts.iter().map(|p| p.bbox.2).max().unwrap_or(1);
    let atlas_h: u32 = parts.iter().map(|p| p.bbox.3 + 2).sum();
    let mut atlas_rgba = vec![0u8; (atlas_w * atlas_h * 4) as usize];
    let mut atlas_y = 0u32;
    let mut placements: Vec<(u32, u32)> = Vec::new(); // per part: (x=0, y)
    // Source colour comes from the originating layer by part
    // position: parts were derived from layers in order; for
    // colour we composite all layers in order (draw order) and
    // take pixels where the part alpha is painted.
    let mut composite = vec![0u8; (cw * ch * 4) as usize];
    for layer in layers {
        for i in 0..(cw * ch) as usize {
            let a = layer.rgba[i * 4 + 3] as u32;
            if a > 0 {
                for chn in 0..4 {
                    let dst = composite[i * 4 + chn] as u32;
                    let src = layer.rgba[i * 4 + chn] as u32;
                    composite[i * 4 + chn] = ((src * a + dst * (255 - a)) / 255) as u8;
                }
            }
        }
    }
    for p in &parts {
        placements.push((0, atlas_y));
        let (bx, by, bw, bh) = p.bbox;
        for y in 0..bh {
            for x in 0..bw {
                let src_i = ((by + y) * cw + (bx + x)) as usize;
                let dst_i = ((atlas_y + y) * atlas_w + x) as usize;
                atlas_rgba[dst_i * 4..dst_i * 4 + 4]
                    .copy_from_slice(&composite[src_i * 4..src_i * 4 + 4]);
                atlas_rgba[dst_i * 4 + 3] = p.alpha[src_i];
            }
        }
        atlas_y += bh + 2;
    }

    // --- Mesh + spec emission ---
    let ppu = ch as f32; // canvas height = 1.0 model unit
    let to_model = |px: f64, py: f64| -> (f32, f32) {
        (
            (px - cw as f64 / 2.0) as f32 / ppu,
            (ch as f64 / 2.0 - py) as f32 / ppu,
        )
    };
    let params = vec![
        ParameterSpec {
            id: "ParamAngleX".into(),
            min: -30.0,
            max: 30.0,
            default: 0.0,
        },
        ParameterSpec {
            id: "ParamAngleY".into(),
            min: -30.0,
            max: 30.0,
            default: 0.0,
        },
        ParameterSpec {
            id: "ParamEyeLOpen".into(),
            min: 0.0,
            max: 1.0,
            default: 1.0,
        },
        ParameterSpec {
            id: "ParamEyeROpen".into(),
            min: 0.0,
            max: 1.0,
            default: 1.0,
        },
        ParameterSpec {
            id: "ParamMouthOpenY".into(),
            min: 0.0,
            max: 1.0,
            default: 0.0,
        },
    ];
    let param_index = |id: &str| params.iter().position(|p| p.id == id).expect("param");
    let spec_parts = vec![
        PartSpec {
            id: "PartBody".into(),
            parent: -1,
        },
        PartSpec {
            id: "PartHead".into(),
            parent: 0,
        },
    ];
    let mut drawables: Vec<DrawableSpec> = Vec::new();
    let mut bindings: Vec<BindingSpec> = Vec::new();
    let mut vertices_total = 0usize;
    let mut dropped_total = 0usize;
    // Depth order: ascending depth = drawn first.
    let mut order: Vec<usize> = (0..parts.len()).collect();
    order.sort_by(|a, b| {
        parts[*a]
            .slot
            .depth
            .partial_cmp(&parts[*b].slot.depth)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    for &pi in &order {
        let p = &parts[pi];
        let mut mesh = build_mesh(p, cw, cw);
        dropped_total += mesh.painted_dropped;
        let (ax, ay) = placements[pi];
        mesh.uvs = mesh
            .points
            .iter()
            .map(|(px, py)| {
                (
                    (ax as f64 + (px - p.bbox.0 as f64)) / atlas_w as f64,
                    1.0 - (ay as f64 + (py - p.bbox.1 as f64)) / atlas_h as f64,
                )
            })
            .collect();
        vertices_total += mesh.points.len();
        let rest: Vec<(f32, f32)> = mesh.points.iter().map(|(x, y)| to_model(*x, *y)).collect();
        // Bindings: AngleX for every drawable; eye-open for
        // eyeOpen-fade parts by side; mouth-open for mouth_open.
        let di = drawables.len();
        let mut axes: Vec<(usize, Vec<f32>)> =
            vec![(param_index("ParamAngleX"), vec![-30.0, 30.0])];
        if p.slot.fade == Some("eyeOpen") {
            let id = match p.side {
                Some("R") => "ParamEyeROpen",
                _ => "ParamEyeLOpen",
            };
            axes.push((param_index(id), vec![0.0, 1.0]));
        }
        if p.slot.id == "mouth_open" {
            axes.push((param_index("ParamMouthOpenY"), vec![0.0, 1.0]));
        }
        for (param, keys) in &axes {
            bindings.push(BindingSpec {
                parameter: *param,
                drawable: di,
                keys: keys.clone(),
            });
        }
        // Keyforms: product of axes, first axis slowest.
        let mut combos: Vec<Vec<f32>> = vec![Vec::new()];
        for (_, keys) in &axes {
            let mut next = Vec::new();
            for combo in &combos {
                for k in keys {
                    let mut c = combo.clone();
                    c.push(*k);
                    next.push(c);
                }
            }
            combos = next;
        }
        let closed_y_l = anchors.eye_l.as_ref().map(|e| e.closed_line_y);
        let closed_y_r = anchors.eye_r.as_ref().map(|e| e.closed_line_y);
        let keyforms: Vec<KeyformSpec> = combos
            .iter()
            .map(|combo| {
                let mut positions = Vec::with_capacity(rest.len() * 2);
                for (vi, (mx, my)) in rest.iter().enumerate() {
                    let (mut x, mut y) = (*mx, *my);
                    // AngleX: relief-style shift scaled by depth.
                    let ang = combo[0];
                    x += (ang / 30.0) * 0.03 * p.slot.depth;
                    if axes.len() > 1 {
                        let v = combo[1];
                        if p.slot.fade == Some("eyeOpen") {
                            // v=1 rest; v=0 collapse toward the
                            // measured closed line.
                            let closed_px = match p.side {
                                Some("R") => closed_y_r.or(closed_y_l),
                                _ => closed_y_l.or(closed_y_r),
                            };
                            if let Some(cy) = closed_px {
                                let (_, closed_model) = to_model(0.0, cy);
                                y = closed_model + (y - closed_model) * (0.15 + 0.85 * v);
                            }
                        } else if p.slot.id == "mouth_open" {
                            // v=0: near-closed (30% height about
                            // the mouth centroid); v=1: rest.
                            if let Some(mc) = anchors.mouth_centroid {
                                let (_, mc_model) = to_model(0.0, mc[1]);
                                y = mc_model + (y - mc_model) * (0.3 + 0.7 * v);
                            }
                        }
                    }
                    let _ = vi;
                    positions.push(x);
                    positions.push(y);
                }
                KeyformSpec {
                    positions,
                    opacity: 1.0,
                    draw_order: 500.0 + p.slot.depth * 100.0,
                }
            })
            .collect();
        drawables.push(DrawableSpec {
            id: format!("ArtMesh_{}", p.id),
            part: match p.group {
                Group::Body => 0,
                Group::Head => 1,
            },
            texture: 0,
            flags: 0,
            // Stage 1 API: parent deformer index, -1 for
            // none — this builder authors no deformers.
            parent_deformer: -1,
            uvs: mesh
                .uvs
                .iter()
                .flat_map(|(u, v)| [*u as f32, *v as f32])
                .collect(),
            indices: mesh.indices.clone(),
            masks: Vec::new(),
            keyforms,
        });
    }
    let draw_order_groups = vec![DrawOrderGroupSpec {
        min: 0,
        max: 1000,
        objects: (0..drawables.len())
            .map(|i| DrawOrderObjectSpec {
                kind: "drawable".to_string(),
                index: i as i32,
            })
            .collect(),
    }];
    let spec = Spec {
        name: name.to_string(),
        canvas: CanvasSpec {
            pixels_per_unit: ppu,
            width: cw as f32,
            height: ch as f32,
        },
        textures: vec!["autorig_atlas.png".to_string()],
        parts: spec_parts,
        parameters: params,
        drawables,
        bindings,
        draw_order_groups,
        groups: GroupsSpec {
            eye_blink: vec!["ParamEyeLOpen".into(), "ParamEyeROpen".into()],
            lip_sync: vec!["ParamMouthOpenY".into()],
        },
        physics: None,
        motions: Vec::new(),
        expressions: Vec::new(),
        deformers: Vec::new(),
        glues: Vec::new(),
    };
    let report = Report {
        format: "torogao-autorig-report/1",
        canvas: [cw, ch],
        classification,
        parts: parts
            .iter()
            .map(|p| PartOut {
                id: p.id.clone(),
                slot: p.slot.id.to_string(),
                side: p.side.map(str::to_string),
                group: format!("{:?}", p.group).to_lowercase(),
                depth: p.slot.depth,
                bbox: [p.bbox.0, p.bbox.1, p.bbox.2, p.bbox.3],
                centroid: [p.centroid.0, p.centroid.1],
                painted_px: p.painted,
            })
            .collect(),
        anchors,
        strands,
        outlines,
        mesh: MeshStats {
            vertices_total,
            cap: VERTEX_CAP,
            painted_cells_dropped: dropped_total,
        },
        warnings,
    };
    Rigged {
        spec,
        report,
        atlas: LayerInput::new("autorig_atlas", atlas_w, atlas_h, atlas_rgba),
    }
}
