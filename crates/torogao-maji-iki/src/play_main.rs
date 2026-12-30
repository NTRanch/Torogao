//! maji-iki-play: the Maji_Iki player front-end (S4 item 1 of
//! the play-prep record, hatch maji-iki-play-prep-20261220).
//!
//! What was missing, per that record §3: the title shipped
//! harness binaries only (smoke / replay / playthrough); the
//! core's PresentationEngine produces presentation *state*
//! (lines, cues, composed part transforms), not pixels, and no
//! renderer + input loop existed for this title. This binary is
//! that front-end: it drives the same PresentationEngine the
//! playthrough battery drives, renders its frames, and takes
//! real keyboard/mouse input a person plays with.
//!
//! Renderer route: winit 0.30 (the workspace's window layer —
//! torogao-app, torogao-companion, the coin-android spike) +
//! softbuffer CPU framebuffer + the `image` crate's PNG reader
//! (the workspace's png-only convention). No GPU: the workload
//! is 2D cell/window compositing, stills, and text, and a CPU
//! surface is the route that behaves identically on a desktop
//! and under the isolated Xvfb display the staged play session
//! captures (wgpu under Xvfb would be a second, unproven
//! surface for zero visual gain at this fidelity).
//!
//! Rendering model, per surface (the reductions are named,
//! never silent):
//! - Stills: the frame's still texture, cover-fit to the
//!   window (the CameraCoverFit effect as a scaler).
//! - Sex-room parts: each composed part is drawn from its
//!   own mesh geometry, folded into the pose document's
//!   part_bindings (`sprite-part-mesh/1`, the mesh-geometry
//!   amendment of 2026-12-21): the part's actual triangles,
//!   each vertex carrying its own UV into the bound body
//!   texture, shifted by the composed UV cell (whole 64-px
//!   cell intervals, per the S1 binding semantics:
//!   `Tex.SetAdv2` offset = cell * 64 / 2048). The folded
//!   geometry is the mesh's XY plane — vertex z (at most
//!   ~0.009 world units over the folded set) is projected
//!   away — and the full Euler (X/Y tilts included) and
//!   scale are honoured: a planar part under an X/Y tilt
//!   foreshortens by the tilt's cosine, projected
//!   orthographically (cure CG-8a, 2026-12-25). The frozen
//!   poses compose zero X/Y tilt on every part (the lane's
//!   composed-level census), so the tilt path is exactness
//!   insurance for the data, not a change to shipped frames. A pose frozen
//!   before the amendment carries no geometry: its parts
//!   fall back to the mesh-bounds sidecar's AABB quads, and
//!   a part with neither falls back to a window-sized quad;
//!   the fallback in use is named at load. Part positions
//!   are the frozen milli values read as texture pixels
//!   (pos_milli / 1000), the only reading under which the
//!   parts assemble (proof: the lane's Python compose of
//!   pose-8602, 2026-12-20).
//!   A composed scale of exactly 0 hides the part (the
//!   source's own hide state); negative scale mirrors.
//! - Text: IBM Plex Sans JP via ab_glyph (system font; the
//!   fallback chain is named at startup), dialogue in a
//!   bottom balloon box (the Fukidashi layer).
//! - Audio: the core's AudioEngine resolves cues; this
//!   surface sounds them (CG-1, 2026-12-25). The backend is
//!   the estate's landed playback substrate — cpal with the
//!   native PipeWire host, the route torogao-succubus's
//!   player proved — fed by the cue->clip map of record
//!   (`cue-map.json` in MAJI_IKI_AUDIO_DIR) and decoding the
//!   holdings' PCM WAV artefacts (a WAV ships beside every
//!   OGG, so no codec crate is added). BGM loops on its
//!   slot, voice one-shots ride an exclusive channel, loop
//!   channels loop, SE one-shots mix in a pool — the
//!   original's source-level semantics per the S6 census.
//!   Named reductions, never silent: MAJI_IKI_AUDIO_DIR
//!   unset, or no output device in the session, means
//!   cues are logged, not sounded (the reason is printed
//!   at startup). One cue-path fix rides with this leg:
//!   `Player::act` used to drop the cues `apply()` drained
//!   into its returned frame, so step-generated cues never
//!   reached even the log; act() now harvests them into an
//!   outbox the render drain sounds in order.
//!
//! Input map (keyboard + mouse; Enter is what the staged
//! session's scripted xdotool input sends):
//! - Title: Enter/click starts the campaign — continuing the
//!   save in MAJI_IKI_SAVE_DIR when one exists; N starts a
//!   new game instead.
//! - Home (the hub): Up/Down + Enter, or keys 1-5, choose the
//!   activity (STORY / SCHOOL / FIELD / SEX ROOM / REST);
//!   click confirms. Activities consume the day's time
//!   slices; ending the day runs the core loop machine's
//!   day-end sequence (dream events on the dream nights,
//!   the day-6 forced battle and the leap at cycle end).
//! - Field/Dungeon: the phase's battle runs in real time —
//!   hands auto-deploy as they cool down, keys 1-4 deploy a
//!   hand directly; the battle's resolution returns Home.
//! - ADV / Classroom: Enter/click advances the line; at the
//!   script's end, Enter hands control back to the campaign
//!   driver, which sequences the full adopted script set.
//! - SexRoom: B = next boy clip, E = next event track,
//!   R = next reaction trigger, P = next pose (8602..8605,
//!   restarting the session), Enter = return Home (charging
//!   the activity's time cost).
//! - Esc / Q quits, from anywhere.
//!
//! The campaign wiring (campaign cure, 2026-12-25): the
//! core's `Campaign` driver owns the loop machine, the
//! story/school/dream scene queues over ALL adopted ADV and
//! SADV scenes, the battle encounters, and persistence
//! through the core save system. This surface applies the
//! driver's events to the presentation engine and reports
//! completions back. Campaign state transitions are logged
//! to stdout as `[campaign] ...` lines.
//!
//! Session adoption (GT23 follow-on, 2026-12-29): the
//! campaign is driven through torogao-runtime's `Session`
//! over the core's `CampaignCore` adapter — this surface
//! sends the campaign's verbs as commands and applies the
//! events the steps report, in place of the bespoke
//! apply-loop the campaign cure wired. Persistence still
//! goes through the core save system (the title's on-disk
//! save format is a data-format compatibility artefact);
//! the session owns the driving discipline — op log, hash
//! chain, save envelope — around it.
//!
//! Env: MAJI_IKI_CSV_DIR + MAJI_IKI_S1_DIR (required, the S5
//! CSVs and S1 frozen docs of record); MAJI_IKI_TEX_DIR (the
//! decoded texture set; default the estate holding
//! /mnt/bulk2/_preservation/p-mnt-bulk2-originals-maji-iki-art-0551-decoded/sprites-0551,
//! scanned recursively for PNGs); MAJI_IKI_LANG = en|ja|zh
//! (default en — the estate's shipped-text rule; the tables
//! carry all three); MAJI_IKI_AUDIO_DIR (the decoded audio
//! holding: `cue-map.json` + the decoded WAV set; unset
//! means cues are logged, not sounded);
//! MAJI_IKI_SPRITE_DIR (the sprite-record holding;
//! default MAJI_IKI_TEX_DIR — the records drive still
//! resolution by rect/texture, parity row 7);
//! MAJI_IKI_MESH_DIR (the mesh catalog holding; default
//! the `meshes-0551` sibling of the sprite holding, row 9);
//! MAJI_IKI_SCENE_DIR (a level0 extractor payload root;
//! when set, the recovered scene graph is loaded and its
//! phase roots checked, row 5); MAJI_IKI_BOUNDS_DIR (the mesh-bounds
//! sidecar home, consulted only as the fallback for a pose
//! frozen before the mesh-geometry amendment; default the
//! `mesh-bounds` sibling of the S1 dir); MAJI_IKI_SAVE_DIR
//! (the campaign save slot, written through the core save
//! system; default the `save` sibling of the CSV dir).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use ab_glyph::{Font, FontRef, Glyph, PxScale, point};
use torogao_maji_iki_core::audio::{AudioCue, Channel};
use torogao_maji_iki_core::battle::Battle;
use torogao_maji_iki_core::campaign::{Activity, Campaign, CampaignEvent};
use torogao_maji_iki_core::campaign_host::{
    CampaignCore, act_command, begin_new_game_command, notify_battle_finished_command,
    notify_script_finished_command, notify_sex_room_exited_command, parse_event_line,
};
use torogao_maji_iki_core::characters::{CharacterProfile, bind_characters};
use torogao_maji_iki_core::data::{Lang, Tables, load_tables};
use torogao_maji_iki_core::mesh_catalog::MeshCatalog;
use torogao_maji_iki_core::part_rig::{ComposedPart, Json, Pose, parse_json};
use torogao_maji_iki_core::phase::Phase;
use torogao_maji_iki_core::presentation::{
    LOVE_COLOUR_RED, PresentationEngine, Step, adv_scene, apply_presentation_effect,
    effects_for_phase, fx_blur, fx_fade_to_black, fx_flash_to_white, sadv_scene,
};
use torogao_maji_iki_core::scene_graph::SceneGraph;
use torogao_maji_iki_core::sprite_records::SpriteCatalog;
use torogao_maji_iki_core::stills::{
    StillFamily, letter_motion, parse_fadv_sequence, parse_letter_effects,
};
use torogao_runtime::{Command, Session};
use winit::application::ApplicationHandler;
use winit::event::{ElementState, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{Window, WindowAttributes, WindowId};

const CANVAS_W: u32 = 1280;
const CANVAS_H: u32 = 720;
const TICK: Duration = Duration::from_micros(33_333); // 30 Hz logic (the pose clocks' nominal rate)
const POSE_IDS: [u32; 4] = [8602, 8603, 8604, 8605];
const DEFAULT_TEX_DIR: &str =
    "/mnt/bulk2/_preservation/p-mnt-bulk2-originals-maji-iki-art-0551-decoded/sprites-0551";

// ---------------------------------------------------------------------------
// Textures
// ---------------------------------------------------------------------------

/// One decoded RGBA texture.
struct Texture {
    w: u32,
    h: u32,
    px: Vec<u8>, // RGBA8, row-major, top-down (PNG order)
}

impl Texture {
    fn sample(&self, x: i32, y: i32) -> Option<[u8; 4]> {
        if x < 0 || y < 0 || x >= self.w as i32 || y >= self.h as i32 {
            return None;
        }
        let i = ((y as u32 * self.w + x as u32) * 4) as usize;
        Some([self.px[i], self.px[i + 1], self.px[i + 2], self.px[i + 3]])
    }
}

/// One texture slot: indexed by path at startup, decoded on
/// first use. (Eagerly decoding the whole set at startup —
/// 395 PNGs, many 2048x2048 — stalled the first window by
/// ~20 s in a debug build; the index is instant and each
/// texture decodes exactly once, when a frame first names it.)
/// The path is kept after decoding: name resolution needs it
/// (the payload a file came from is the disambiguator — see
/// `resolve_key`).
struct TextureSlot {
    path: PathBuf,
    tex: Option<Texture>,
}

fn decode_texture(path: &Path) -> Option<Texture> {
    let img = image::open(path).ok()?;
    let rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    Some(Texture {
        w,
        h,
        px: rgba.into_raw(),
    })
}

/// The texture set, keyed by file stem
/// (`EroSurv07_1_47.png` -> `EroSurv07_1_47`). Two files can
/// share a stem across the resources/sharedassets0 payloads
/// (the same texture extracted twice); the first one wins and
/// the collision is counted, not hidden.
struct TextureStore {
    map: HashMap<String, TextureSlot>,
    collisions: usize,
}

impl TextureStore {
    fn load(root: &Path) -> TextureStore {
        let mut store = TextureStore {
            map: HashMap::new(),
            collisions: 0,
        };
        let mut stack = vec![root.to_path_buf()];
        while let Some(dir) = stack.pop() {
            let Ok(entries) = std::fs::read_dir(&dir) else {
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    stack.push(path);
                } else if path.extension().is_some_and(|e| e == "png") {
                    let Some(stem) = path.file_stem().map(|s| s.to_string_lossy().into_owned())
                    else {
                        continue;
                    };
                    if store.map.contains_key(&stem) {
                        store.collisions += 1;
                        continue;
                    }
                    store.map.insert(stem, TextureSlot { path, tex: None });
                }
            }
        }
        store
    }

    /// Resolve a source texture name (`EroSurv_1_3`,
    /// `EroSurv07_1`) to its file stem. Decoded files carry a
    /// `_<path_id>` suffix the source name lacks, so an exact
    /// hit wins, else a `<name>_<digits>` file does. The same
    /// texture is often extracted from several payloads (the
    /// resources payload repeats the sharedassets0 textures
    /// under new path ids), so a bare suffix match can be
    /// ambiguous across payloads: the sharedassets0 payload —
    /// the one the S1 pose docs were frozen from — wins; a
    /// unique candidate anywhere else is used; anything still
    /// ambiguous refuses rather than guesses.
    fn resolve_key(&self, name: &str) -> Option<String> {
        if self.map.contains_key(name) {
            return Some(name.to_string());
        }
        let prefix = format!("{name}_");
        let mut shared: Option<String> = None;
        let mut other: Option<String> = None;
        let mut other_ambiguous = false;
        for (stem, slot) in &self.map {
            if !(stem.starts_with(&prefix)
                && !stem[prefix.len()..].is_empty()
                && stem[prefix.len()..].chars().all(|c| c.is_ascii_digit()))
            {
                continue;
            }
            if slot.path.to_string_lossy().contains("sharedassets0.assets") {
                if shared.is_some() {
                    return None; // ambiguous inside the payload of record
                }
                shared = Some(stem.clone());
            } else if other.is_none() {
                other = Some(stem.clone());
            } else {
                other_ambiguous = true;
            }
        }
        if shared.is_some() {
            return shared;
        }
        if other_ambiguous {
            return None;
        }
        other
    }

    /// The texture for a source name, decoding it on first use.
    /// A file that fails to decode becomes a 1x1 transparent
    /// placeholder (the part still draws as absent rather than
    /// stalling every frame on the same failure).
    fn get(&mut self, name: &str) -> Option<&Texture> {
        let key = self.resolve_key(name)?;
        let slot = self.map.get_mut(&key)?;
        if slot.tex.is_none() {
            slot.tex = Some(decode_texture(&slot.path).unwrap_or(Texture {
                w: 1,
                h: 1,
                px: vec![0, 0, 0, 0],
            }));
        }
        slot.tex.as_ref()
    }

    /// The texture for a Unity path id: decoded files carry
    /// the id as their `_<path_id>` stem suffix. The
    /// sharedassets0 payload wins on a tie (the payload of
    /// record, as in `resolve_key`); a still-ambiguous id
    /// refuses rather than guesses.
    /// The file stem a Unity path id resolves to, under the
    /// same preference rules as `get_by_path_id`.
    fn path_id_key(&self, path_id: i64) -> Option<String> {
        let suffix = format!("_{path_id}");
        let mut shared: Option<String> = None;
        let mut other: Option<String> = None;
        let mut ambiguous = false;
        for (stem, slot) in &self.map {
            if !stem.ends_with(&suffix) {
                continue;
            }
            if slot.path.to_string_lossy().contains("sharedassets0.assets") {
                if shared.is_some() {
                    return None;
                }
                shared = Some(stem.clone());
            } else if other.is_none() {
                other = Some(stem.clone());
            } else {
                ambiguous = true;
            }
        }
        match (shared, other, ambiguous) {
            (Some(s), _, _) => Some(s),
            (None, Some(o), false) => Some(o),
            _ => None,
        }
    }

    fn get_by_path_id(&mut self, path_id: i64) -> Option<&Texture> {
        let key = self.path_id_key(path_id)?;
        let slot = self.map.get_mut(&key)?;
        if slot.tex.is_none() {
            slot.tex = Some(decode_texture(&slot.path).unwrap_or(Texture {
                w: 1,
                h: 1,
                px: vec![0, 0, 0, 0],
            }));
        }
        slot.tex.as_ref()
    }

    fn len(&self) -> usize {
        self.map.len()
    }
}

// ---------------------------------------------------------------------------
// Part bindings (the S1 part_bindings block: per-part UV windows)
// ---------------------------------------------------------------------------

/// One part's UV window in its bound texture (Unity UV space:
/// v measured from the bottom), plus the texture's name.
#[derive(Clone, Debug)]
struct PartBinding {
    u: [f64; 2],
    v: [f64; 2],
    texture: String,
}

fn json_f64(value: &Json) -> Option<f64> {
    match value {
        Json::Float(f) => Some(*f),
        Json::Int(i) => Some(*i as f64),
        _ => None,
    }
}

fn json_pair_f64(value: &Json) -> Option<[f64; 2]> {
    let arr = value.as_arr()?;
    if arr.len() != 2 {
        return None;
    }
    Some([json_f64(&arr[0])?, json_f64(&arr[1])?])
}

/// Parse the part_bindings block out of a frozen pose
/// document. Parts without a mesh UV window (the additive
/// offset pseudo-part) are absent from the result — they have
/// no pixels of their own.
fn parse_bindings(pose_text: &str) -> Result<HashMap<i64, PartBinding>, String> {
    let doc = parse_json(pose_text)?;
    let mut out = HashMap::new();
    let Some(parts) = doc
        .get("part_bindings")
        .and_then(|b| b.get("parts"))
        .and_then(|p| p.as_arr())
    else {
        return Ok(out);
    };
    for part in parts {
        let Some(part_id) = part.get("part_id").and_then(|v| v.as_int()) else {
            continue;
        };
        let Some(window) = part.get("mesh").and_then(|m| m.get("uv_window")) else {
            continue;
        };
        let (Some(u), Some(v)) = (
            window.get("u").and_then(json_pair_f64),
            window.get("v").and_then(json_pair_f64),
        ) else {
            continue;
        };
        let texture = part
            .get("texture")
            .and_then(|t| t.get("name"))
            .and_then(|n| n.as_str())
            .unwrap_or("")
            .to_string();
        out.insert(part_id, PartBinding { u, v, texture });
    }
    Ok(out)
}

/// One part's folded mesh geometry (`sprite-part-mesh/1` in
/// the binding's mesh block, the mesh-geometry amendment of
/// 2026-12-21): the mesh's own vertices (XY plane, local
/// world units), per-vertex UVs, and triangle indices —
/// everything the renderer needs to draw the part as the
/// mesh it is, instead of one quad stretched over its AABB.
#[derive(Clone, Debug)]
struct MeshGeometry {
    vertices: Vec<[f64; 2]>,
    uvs: Vec<[f64; 2]>,
    triangles: Vec<[usize; 3]>,
}

/// The geometry block's own format tag: a block carrying any
/// other tag is refused by name, never reinterpreted.
const MESH_GEOMETRY_FORMAT: &str = "sprite-part-mesh/1";

fn json_tri(value: &Json) -> Option<[usize; 3]> {
    let arr = value.as_arr()?;
    if arr.len() != 3 {
        return None;
    }
    let mut out = [0usize; 3];
    for (slot, item) in out.iter_mut().zip(arr.iter()) {
        *slot = usize::try_from(item.as_int()?).ok()?;
    }
    Some(out)
}

fn json_pairs(value: &Json) -> Option<Vec<[f64; 2]>> {
    value
        .as_arr()?
        .iter()
        .map(json_pair_f64)
        .collect::<Option<Vec<_>>>()
}

/// Parse the folded mesh geometry out of a frozen pose
/// document's part_bindings. A part whose mesh block carries
/// no geometry block is absent (a pre-amendment freeze; the
/// sidecar fallback covers it). A geometry block with an
/// unknown format tag, missing or mismatched arrays, or an
/// out-of-range triangle index is an error — the freeze is
/// hash-pinned, so a malformed block is corruption, not a
/// degrade.
fn parse_mesh_geometry(pose_text: &str) -> Result<HashMap<i64, MeshGeometry>, String> {
    let doc = parse_json(pose_text)?;
    let mut out = HashMap::new();
    let Some(parts) = doc
        .get("part_bindings")
        .and_then(|b| b.get("parts"))
        .and_then(|p| p.as_arr())
    else {
        return Ok(out);
    };
    for part in parts {
        let Some(part_id) = part.get("part_id").and_then(|v| v.as_int()) else {
            continue;
        };
        let Some(geo) = part.get("mesh").and_then(|m| m.get("geometry")) else {
            continue;
        };
        let format = geo.get("format").and_then(|f| f.as_str()).unwrap_or("");
        if format != MESH_GEOMETRY_FORMAT {
            return Err(format!(
                "part {part_id}: mesh geometry format `{format}` is not {MESH_GEOMETRY_FORMAT}"
            ));
        }
        let vertices = geo
            .get("vertices")
            .and_then(json_pairs)
            .ok_or_else(|| format!("part {part_id}: geometry vertices missing or malformed"))?;
        let uvs = geo
            .get("uvs")
            .and_then(json_pairs)
            .ok_or_else(|| format!("part {part_id}: geometry uvs missing or malformed"))?;
        if vertices.len() != uvs.len() || vertices.is_empty() {
            return Err(format!(
                "part {part_id}: geometry carries {} vertices but {} uvs",
                vertices.len(),
                uvs.len()
            ));
        }
        let raw_tris = geo
            .get("triangles")
            .and_then(|t| t.as_arr())
            .ok_or_else(|| format!("part {part_id}: geometry triangles missing"))?;
        let mut triangles = Vec::with_capacity(raw_tris.len());
        for raw in raw_tris {
            let tri =
                json_tri(raw).ok_or_else(|| format!("part {part_id}: bad geometry triangle"))?;
            if tri.iter().any(|&i| i >= vertices.len()) {
                return Err(format!(
                    "part {part_id}: geometry triangle {tri:?} indexes past {} vertices",
                    vertices.len()
                ));
            }
            triangles.push(tri);
        }
        out.insert(
            part_id,
            MeshGeometry {
                vertices,
                uvs,
                triangles,
            },
        );
    }
    Ok(out)
}

/// A geometry's vertex AABB — the same bounds the sidecar
/// carried, now derived from the freeze itself.
fn geometry_bounds(geometry: &MeshGeometry) -> MeshBounds {
    let mut min = [f64::MAX; 2];
    let mut max = [f64::MIN; 2];
    for v in &geometry.vertices {
        for axis in 0..2 {
            min[axis] = min[axis].min(v[axis]);
            max[axis] = max[axis].max(v[axis]);
        }
    }
    MeshBounds { min, max }
}

/// One part's mesh vertex bounds in local world units.
/// Normally derived from the part's folded mesh geometry
/// (see MeshGeometry); for a pose document frozen before
/// the mesh-geometry amendment, they come from the optional
/// `pose-<id>-mesh-bounds.json` sidecar instead: the fathom
/// mesh extraction's per-mesh vertex AABB, matched to the
/// part through its binding UV window. The frozen pose
/// document originally carried UV windows but not vertex
/// bounds, and the window alone does not say where on the
/// stage a part's quad sits — the bounds do.
#[derive(Clone, Copy, Debug)]
struct MeshBounds {
    min: [f64; 2],
    max: [f64; 2],
}

fn parse_mesh_bounds(text: &str) -> Result<HashMap<i64, MeshBounds>, String> {
    let doc = parse_json(text)?;
    let mut out = HashMap::new();
    let Some(Json::Obj(entries)) = doc.get("parts") else {
        return Ok(out);
    };
    for (key, entry) in entries {
        let Ok(part_id) = key.parse::<i64>() else {
            continue;
        };
        let (Some(min), Some(max)) = (
            entry.get("min").and_then(json_pair_f64),
            entry.get("max").and_then(json_pair_f64),
        ) else {
            continue;
        };
        out.insert(part_id, MeshBounds { min, max });
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// Framebuffer + blitter (softbuffer words are 0x00RRGGBB)
// ---------------------------------------------------------------------------

fn pack(r: u8, g: u8, b: u8) -> u32 {
    ((r as u32) << 16) | ((g as u32) << 8) | b as u32
}

fn blend_over(dst: u32, src: [u8; 4]) -> u32 {
    let a = src[3] as u32;
    if a == 0 {
        return dst;
    }
    if a == 255 {
        return pack(src[0], src[1], src[2]);
    }
    let inv = 255 - a;
    let r = ((src[0] as u32 * a + ((dst >> 16) & 0xff) * inv) / 255) as u8;
    let g = ((src[1] as u32 * a + ((dst >> 8) & 0xff) * inv) / 255) as u8;
    let b = ((src[2] as u32 * a + (dst & 0xff) * inv) / 255) as u8;
    pack(r, g, b)
}

struct Fb {
    w: u32,
    h: u32,
    buf: Vec<u32>,
}

impl Fb {
    fn new(w: u32, h: u32) -> Fb {
        Fb {
            w,
            h,
            buf: vec![0; (w * h) as usize],
        }
    }

    fn fill(&mut self, colour: u32) {
        self.buf.fill(colour);
    }

    fn fill_rect(&mut self, x: i32, y: i32, w: i32, h: i32, colour: u32) {
        let x0 = x.max(0);
        let y0 = y.max(0);
        let x1 = (x + w).min(self.w as i32);
        let y1 = (y + h).min(self.h as i32);
        for yy in y0..y1 {
            let row = (yy as u32 * self.w) as usize;
            for xx in x0..x1 {
                self.buf[row + xx as usize] = colour;
            }
        }
    }

    /// Alpha-blended rect fill (for the dialogue box).
    fn fill_rect_alpha(&mut self, x: i32, y: i32, w: i32, h: i32, rgb: [u8; 3], alpha: u8) {
        let x0 = x.max(0);
        let y0 = y.max(0);
        let x1 = (x + w).min(self.w as i32);
        let y1 = (y + h).min(self.h as i32);
        let src = [rgb[0], rgb[1], rgb[2], alpha];
        for yy in y0..y1 {
            let row = (yy as u32 * self.w) as usize;
            for xx in x0..x1 {
                let i = row + xx as usize;
                self.buf[i] = blend_over(self.buf[i], src);
            }
        }
    }

    fn set(&mut self, x: i32, y: i32, src: [u8; 4]) {
        if x < 0 || y < 0 || x >= self.w as i32 || y >= self.h as i32 {
            return;
        }
        let i = (y as u32 * self.w + x as u32) as usize;
        self.buf[i] = blend_over(self.buf[i], src);
    }

    /// Blit a source rect of `tex` into a destination rect,
    /// nearest-neighbour (the stills' cover-fit scaler and the
    /// non-rotated part path).
    fn blit(&mut self, tex: &Texture, src: (f64, f64, f64, f64), dst: (f64, f64, f64, f64)) {
        let (sx0, sy0, sw, sh) = src;
        let (dx0, dy0, dw, dh) = dst;
        if dw <= 0.0 || dh <= 0.0 || sw <= 0.0 || sh <= 0.0 {
            return;
        }
        let x_start = dx0.floor().max(0.0) as i32;
        let y_start = dy0.floor().max(0.0) as i32;
        let x_end = (dx0 + dw).ceil().min(self.w as f64) as i32;
        let y_end = (dy0 + dh).ceil().min(self.h as f64) as i32;
        for y in y_start..y_end {
            let v = (y as f64 + 0.5 - dy0) / dh;
            let ty = sy0 + v * sh;
            for x in x_start..x_end {
                let u = (x as f64 + 0.5 - dx0) / dw;
                let tx = sx0 + u * sw;
                if let Some(px) = tex.sample(tx.floor() as i32, ty.floor() as i32) {
                    self.set(x, y, px);
                }
            }
        }
    }
}

/// The cover-fit source/dest pair: scale the texture to cover
/// the window, cropping the overflow (CameraCoverFit).
/// An (x, y, w, h) rectangle in pixels.
type Rect = (f64, f64, f64, f64);

fn cover_fit(tex_w: u32, tex_h: u32, win_w: u32, win_h: u32) -> (Rect, Rect) {
    let scale = (win_w as f64 / tex_w as f64).max(win_h as f64 / tex_h as f64);
    let sw = win_w as f64 / scale;
    let sh = win_h as f64 / scale;
    let sx = (tex_w as f64 - sw) / 2.0;
    let sy = (tex_h as f64 - sh) / 2.0;
    ((sx, sy, sw, sh), (0.0, 0.0, win_w as f64, win_h as f64))
}

// ---------------------------------------------------------------------------
// Text (ab_glyph over a system font)
// ---------------------------------------------------------------------------

struct Text {
    font: FontRef<'static>,
}

impl Text {
    /// Load the first available font of the named chain:
    /// IBM Plex Sans JP, Droid Sans Japanese, Droid Sans
    /// Fallback, DejaVu Sans. Returns the path used so the
    /// startup line can name it.
    fn load() -> Option<(Text, &'static str)> {
        // ANDROID PORT HOOK (seat-only porting change for the
        // torogao-maji-iki-android shell crate): when
        // MAJI_IKI_FONT names a readable font file it wins over
        // the chain below. The variable is never set on
        // desktop, where the chain runs exactly as before.
        if let Ok(font_path) = std::env::var("MAJI_IKI_FONT") {
            if let Ok(bytes) = std::fs::read(&font_path) {
                let leaked: &'static [u8] = Box::leak(bytes.into_boxed_slice());
                if let Ok(font) = FontRef::try_from_slice(leaked) {
                    let name: &'static str = Box::leak(font_path.into_boxed_str());
                    return Some((Text { font }, name));
                }
            }
        }
        const CANDIDATES: [&str; 4] = [
            "/usr/share/fonts/TTF/IBMPlexSansJP-Regular.ttf",
            "/usr/share/fonts/droid/DroidSansJapanese.ttf",
            "/usr/share/fonts/droid/DroidSansFallbackFull.ttf",
            "/usr/share/fonts/TTF/DejaVuSans.ttf",
        ];
        for path in CANDIDATES {
            if let Ok(bytes) = std::fs::read(path) {
                let leaked: &'static [u8] = Box::leak(bytes.into_boxed_slice());
                if let Ok(font) = FontRef::try_from_slice(leaked) {
                    return Some((Text { font }, path));
                }
            }
        }
        None
    }

    fn advance(&self, c: char, scale: PxScale) -> f32 {
        use ab_glyph::ScaleFont;
        let id = self.font.glyph_id(c);
        self.font.as_scaled(scale).h_advance(id)
    }

    /// Draw one line of text at (x, baseline_y); returns the
    /// advance width drawn.
    fn draw_line(
        &self,
        fb: &mut Fb,
        text: &str,
        x: f32,
        baseline_y: f32,
        size: f32,
        colour: [u8; 3],
    ) -> f32 {
        let scale = PxScale::from(size);
        let mut cursor = x;
        for c in text.chars() {
            let id = self.font.glyph_id(c);
            let glyph: Glyph = Glyph {
                id,
                scale,
                position: point(cursor, baseline_y),
            };
            if let Some(outlined) = self.font.outline_glyph(glyph) {
                let bounds = outlined.px_bounds();
                outlined.draw(|gx, gy, coverage| {
                    let px = bounds.min.x as i32 + gx as i32;
                    let py = bounds.min.y as i32 + gy as i32;
                    let a = (coverage.clamp(0.0, 1.0) * 255.0) as u8;
                    fb.set(px, py, [colour[0], colour[1], colour[2], a]);
                });
            }
            cursor += self.advance(c, scale);
        }
        cursor - x
    }

    /// Greedy char wrap to `max_width` px (Japanese text has
    /// no spaces to break on; the source wraps per character
    /// too). Bounded: at most `max_lines` lines, the last one
    /// truncated with an ellipsis marker when text remains.
    fn wrap(&self, text: &str, size: f32, max_width: f32, max_lines: usize) -> Vec<String> {
        let scale = PxScale::from(size);
        let mut lines: Vec<String> = Vec::new();
        let mut current = String::new();
        let mut width = 0.0f32;
        for c in text.chars() {
            let adv = self.advance(c, scale);
            if width + adv > max_width && !current.is_empty() {
                lines.push(std::mem::take(&mut current));
                width = 0.0;
                if lines.len() >= max_lines {
                    break;
                }
            }
            current.push(c);
            width += adv;
        }
        if !current.is_empty() && lines.len() < max_lines {
            lines.push(current);
        }
        if lines.len() == max_lines {
            let consumed: usize = lines.iter().map(|l| l.chars().count()).sum();
            if consumed < text.chars().count() {
                if let Some(last) = lines.last_mut() {
                    last.push('…');
                }
            }
        }
        lines
    }
}

// ---------------------------------------------------------------------------
// Sex-room view fitting + part drawing
// ---------------------------------------------------------------------------

/// The fitted view for the sex-room composition: world px
/// (frozen pos quanta read as texture px, +y up) -> screen px.
#[derive(Clone, Copy)]
struct View {
    cx: f64,
    cy: f64,
    scale: f64,
    rect_cx: f64,
    rect_cy: f64,
}

impl View {
    fn to_screen(self, wx: f64, wy: f64) -> (f64, f64) {
        (
            self.rect_cx + (wx - self.cx) * self.scale,
            self.rect_cy - (wy - self.cy) * self.scale,
        )
    }
    fn to_world(self, sx: f64, sy: f64) -> (f64, f64) {
        (
            self.cx + (sx - self.rect_cx) / self.scale,
            self.cy - (sy - self.rect_cy) / self.scale,
        )
    }
}

/// A part's window size in texture px, from its binding.
fn window_px(binding: &PartBinding, tex: &Texture) -> (f64, f64) {
    (
        (binding.u[1] - binding.u[0]).abs() * tex.w as f64,
        (binding.v[1] - binding.v[0]).abs() * tex.h as f64,
    )
}

/// Rotate one vector about one axis (right-handed, radians).
fn rot_axis(v: [f64; 3], axis: usize, ang: f64) -> [f64; 3] {
    let (c, s) = (ang.cos(), ang.sin());
    match axis {
        0 => [v[0], v[1] * c - v[2] * s, v[1] * s + v[2] * c],
        1 => [v[0] * c + v[2] * s, v[1], -v[0] * s + v[2] * c],
        _ => [v[0] * c - v[1] * s, v[0] * s + v[1] * c, v[2]],
    }
}

/// The composed Euler as a rotation of a part-local point,
/// in the source's composition order (Unity `localEulerAngles`:
/// the quaternion applies Z, then X, then Y). The folded mesh
/// geometry is planar (z = 0, max |z| 0.00915 in the source
/// meshes — the mesh-fold record's measured reduction), so a
/// part under an X/Y Euler tilt foreshortens exactly as the
/// rotation carries its XY plane; the rotated z is projected
/// away (orthographic, the surface's projection of record).
/// With X/Y = 0 this reduces to the plain Z rotation the
/// renderer always did — bit-for-bit, since a zero-angle axis
/// rotation is the identity in floating point too (cure CG-8a).
fn euler_rotate(euler_millirad: [i64; 3], lx: f64, ly: f64) -> (f64, f64) {
    let e = [
        euler_millirad[0] as f64 / 1000.0,
        euler_millirad[1] as f64 / 1000.0,
        euler_millirad[2] as f64 / 1000.0,
    ];
    let v = rot_axis([lx, ly, 0.0], 2, e[2]);
    let v = rot_axis(v, 0, e[0]);
    let v = rot_axis(v, 1, e[1]);
    (v[0], v[1])
}

/// The inverse of `euler_rotate`'s projection, for the quad
/// path's inverse sampling. The projection is a 2x2 linear
/// map (the rotation's top-left block, since local z = 0);
/// this inverts that block. It is NOT the 3D transpose —
/// foreshortening discards the rotated z, so the transpose
/// would not invert the projected map. Edge-on tilts
/// (determinant ~ 0: the part's plane perpendicular to the
/// view) have no inverse; the part is invisible then anyway,
/// and (0, 0) is returned.
fn euler_unrotate(euler_millirad: [i64; 3], wx: f64, wy: f64) -> (f64, f64) {
    let (a, b) = euler_rotate(euler_millirad, 1.0, 0.0);
    let (c, d) = euler_rotate(euler_millirad, 0.0, 1.0);
    let det = a * d - c * b;
    if det.abs() < 1e-9 {
        return (0.0, 0.0);
    }
    ((d * wx - c * wy) / det, (-b * wx + a * wy) / det)
}

/// Fit a view over the composed parts' AABB into the stage
/// rect (the canvas less the top banner and dialogue band).
/// Parts with a zero or absurd composed scale do not vote
/// (a hidden part must not shrink the stage; the Back part's
/// outlier scale must not blow it up). Parts whose AABB
/// centre sits far from the voters' median centre do not
/// vote either: the unselected boy rigs park their anchor
/// parts at the rigs' scene offsets (tens of world units
/// out, against the figure's ~1 unit), and a parked anchor
/// must not blow the stage up any more than an outlier scale
/// must. The guard's reach is relative — eight times the
/// median voter's span — so it follows the world the fit is
/// in (mesh units or texture px) instead of naming a unit.
fn fit_view(
    parts: &std::collections::BTreeMap<i64, ComposedPart>,
    bindings: &HashMap<i64, PartBinding>,
    bounds: &HashMap<i64, MeshBounds>,
    store: &mut TextureStore,
    _pose: &Pose,
) -> View {
    let bounds_mode = !bounds.is_empty();
    // One voter's stage AABB: (minx, miny, maxx, maxy).
    let mut votes: Vec<(f64, f64, f64, f64)> = Vec::new();
    for (part_id, composed) in parts {
        let Some(binding) = bindings.get(part_id) else {
            continue;
        };
        let Some(tex) = store.get(&binding.texture) else {
            continue;
        };
        let scx = composed.scale_milli_pct[0] as f64 / 100_000.0;
        let scy = composed.scale_milli_pct[1] as f64 / 100_000.0;
        if scx.abs() < 0.01 || scy.abs() < 0.01 || scx.abs() > 8.0 || scy.abs() > 8.0 {
            continue;
        }
        let px = composed.pos_milli[0] as f64 / 1000.0;
        let py = composed.pos_milli[1] as f64 / 1000.0;
        if bounds_mode {
            // World space is the mesh's own: the part's
            // stage footprint is its vertex AABB carried by
            // the composed TRS (position + full Euler +
            // scale). Vote with the four transformed
            // corners.
            let Some(b) = bounds.get(part_id) else {
                continue;
            };
            let (mut vx0, mut vy0, mut vx1, mut vy1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
            for (lx, ly) in [
                (b.min[0], b.min[1]),
                (b.max[0], b.min[1]),
                (b.min[0], b.max[1]),
                (b.max[0], b.max[1]),
            ] {
                let (rx, ry) = euler_rotate(composed.euler_millirad, lx * scx, ly * scy);
                let wx = px + rx;
                let wy = py + ry;
                vx0 = vx0.min(wx);
                vx1 = vx1.max(wx);
                vy0 = vy0.min(wy);
                vy1 = vy1.max(wy);
            }
            votes.push((vx0, vy0, vx1, vy1));
        } else {
            let (lw, lh) = window_px(binding, tex);
            votes.push((
                px - lw * scx.abs() / 2.0,
                py - lh * scy.abs() / 2.0,
                px + lw * scx.abs() / 2.0,
                py + lh * scy.abs() / 2.0,
            ));
        }
    }
    if votes.is_empty() {
        return View {
            cx: 0.0,
            cy: 0.0,
            scale: 1.0,
            rect_cx: CANVAS_W as f64 / 2.0,
            rect_cy: (CANVAS_H - 200) as f64 / 2.0,
        };
    }
    // The parked-anchor guard: the median voter's centre is
    // the figure's neighbourhood; a voter whose centre is
    // more than eight median spans away is a parked anchor,
    // not part of the figure. If the guard would exclude
    // every voter (a degenerate spread), all votes stand.
    let median = |mut xs: Vec<f64>| {
        xs.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        xs[xs.len() / 2]
    };
    let centres: Vec<(f64, f64)> = votes
        .iter()
        .map(|v| ((v.0 + v.2) / 2.0, (v.1 + v.3) / 2.0))
        .collect();
    let (mcx, mcy) = (
        median(centres.iter().map(|c| c.0).collect()),
        median(centres.iter().map(|c| c.1).collect()),
    );
    let mspan = median(votes.iter().map(|v| (v.2 - v.0).max(v.3 - v.1)).collect());
    let reach = 8.0 * mspan;
    let kept: Vec<&(f64, f64, f64, f64)> = if reach > 0.0 {
        let near: Vec<&(f64, f64, f64, f64)> = votes
            .iter()
            .zip(centres.iter())
            .filter(|(_, c)| (c.0 - mcx).abs() <= reach && (c.1 - mcy).abs() <= reach)
            .map(|(v, _)| v)
            .collect();
        if near.is_empty() {
            votes.iter().collect()
        } else {
            near
        }
    } else {
        votes.iter().collect()
    };
    let (mut minx, mut miny, mut maxx, mut maxy) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
    for v in kept {
        minx = minx.min(v.0);
        miny = miny.min(v.1);
        maxx = maxx.max(v.2);
        maxy = maxy.max(v.3);
    }
    // CG-8b framing (2026-12-25): the stage rect is the full
    // canvas width less a small margin, and the full height
    // less the top banner and the dialogue band — the fitted
    // figure stands ~570 px tall on the 720 canvas instead of
    // the ~460 the earlier rect (H - 260) allowed, which read
    // as a sparse central composition in the play of record.
    // The dialogue box overlays the stage's bottom band, as
    // it does over the stills backdrop.
    let rect_w = CANVAS_W as f64 - 24.0;
    let rect_h = CANVAS_H as f64 - 150.0;
    // The legacy world is texture px (a few hundred across);
    // the bounds world is mesh units (about one across), so
    // the fitted scale differs by orders of magnitude.
    let cap = if bounds_mode { 8192.0 } else { 4.0 };
    let scale = (rect_w / (maxx - minx).max(1.0))
        .min(rect_h / (maxy - miny).max(1.0))
        .min(cap);
    View {
        cx: (minx + maxx) / 2.0,
        cy: (miny + maxy) / 2.0,
        scale,
        rect_cx: CANVAS_W as f64 / 2.0,
        rect_cy: 30.0 + rect_h / 2.0,
    }
}

/// Draw one composed part, shifted by the composed UV cell
/// in whole cell intervals (the S1 SetAdv2 semantics). With
/// folded mesh geometry the part is its own triangle mesh
/// (draw_part_mesh); without it, an affine quad sampling its
/// bound UV window — over its mesh bounds when they are
/// known, else window-sized. Rotation is about the part
/// centre plus its frozen pivot offset.
/// Everything needed to draw one composed part.
struct PartDraw<'a> {
    tex: &'a Texture,
    binding: &'a PartBinding,
    bounds: Option<&'a MeshBounds>,
    geometry: Option<&'a MeshGeometry>,
    composed: &'a ComposedPart,
    flip: bool,
    cell_px: (f64, f64),
}

fn draw_part(fb: &mut Fb, part: &PartDraw<'_>, view: &View) {
    let tex = part.tex;
    let binding = part.binding;
    let bounds = part.bounds;
    let composed = part.composed;
    let flip = part.flip;
    let cell_px = part.cell_px;
    let scx_raw = composed.scale_milli_pct[0] as f64 / 100_000.0;
    let scy_raw = composed.scale_milli_pct[1] as f64 / 100_000.0;
    if scx_raw == 0.0 || scy_raw == 0.0 {
        return; // scale 0 is the source's hide state
    }
    let flip_x = flip ^ (scx_raw < 0.0);
    let flip_y = scy_raw < 0.0;
    // With mesh bounds the part's own scale is meaningful
    // at any magnitude (the Back backdrop is authored at
    // 900x over a sliver mesh); without them the legacy
    // clamp keeps an outlier scale from filling the stage.
    let clamp = if bounds.is_some() { 4096.0 } else { 8.0 };
    let scx = scx_raw.abs().min(clamp);
    let scy = scy_raw.abs().min(clamp);

    // Source window in texture px (PNG rows run top-down;
    // Unity v runs bottom-up).
    let (lw, lh) = window_px(binding, tex);
    let mut sx0 = binding.u[0].min(binding.u[1]) * tex.w as f64;
    let mut sy0 = (1.0 - binding.v[0].max(binding.v[1])) * tex.h as f64;
    if let Some((cell_x, cell_y)) = composed.uv_cell {
        sx0 += cell_x as f64 * cell_px.0;
        sy0 -= cell_y as f64 * cell_px.1;
    }
    // Folded mesh geometry supersedes the AABB quad: the
    // part's own triangles, each vertex sampling its own UV.
    if let Some(geometry) = part.geometry {
        draw_part_mesh(
            fb,
            &MeshDraw {
                tex,
                geometry,
                binding,
                composed,
                flip_x,
                flip_y,
                cell_px,
            },
            view,
        );
        return;
    }
    // The part's local frame: with mesh bounds, the mesh's
    // vertex AABB in world units (its corners carry the
    // window's UVs); without, a window-sized quad centred
    // on the part origin in texture px.
    let (lox, loy, hix, hiy) = match bounds {
        Some(b) => (b.min[0], b.min[1], b.max[0], b.max[1]),
        None => (-lw / 2.0, -lh / 2.0, lw / 2.0, lh / 2.0),
    };
    let pos = (
        composed.pos_milli[0] as f64 / 1000.0,
        composed.pos_milli[1] as f64 / 1000.0,
    );
    // Screen AABB of the rotated quad (full Euler, CG-8a).
    let (mut bx0, mut by0, mut bx1, mut by1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
    for (lx, ly) in [(lox, loy), (hix, loy), (lox, hiy), (hix, hiy)] {
        let (rx, ry) = euler_rotate(composed.euler_millirad, lx * scx, ly * scy);
        let wx = pos.0 + rx;
        let wy = pos.1 + ry;
        let (sx, sy) = view.to_screen(wx, wy);
        bx0 = bx0.min(sx);
        bx1 = bx1.max(sx);
        by0 = by0.min(sy);
        by1 = by1.max(sy);
    }
    let x_start = bx0.floor().max(0.0) as i32;
    let y_start = by0.floor().max(0.0) as i32;
    let x_end = bx1.ceil().min(fb.w as f64) as i32;
    let y_end = by1.ceil().min(fb.h as f64) as i32;
    let span_x = hix - lox;
    let span_y = hiy - loy;
    if span_x <= 0.0 || span_y <= 0.0 {
        return;
    }
    for y in y_start..y_end {
        for x in x_start..x_end {
            let (wx, wy) = view.to_world(x as f64 + 0.5, y as f64 + 0.5);
            let dx = wx - pos.0;
            let dy = wy - pos.1;
            // Undo rotation, then scale: local coordinates
            // in the part's own frame.
            let (ux, uy) = euler_unrotate(composed.euler_millirad, dx, dy);
            let lx = ux / scx;
            let ly = uy / scy;
            if lx < lox || lx > hix || ly < loy || ly > hiy {
                continue;
            }
            let mut u_frac = (lx - lox) / span_x;
            let mut v_frac = (ly - loy) / span_y;
            if flip_x {
                u_frac = 1.0 - u_frac;
            }
            if flip_y {
                v_frac = 1.0 - v_frac;
            }
            // In both frames the local fractions are the
            // window's UV fractions: the legacy quad is the
            // window itself, and the mesh's UVs span exactly
            // its window across its vertex AABB.
            let tx = sx0 + u_frac * lw;
            let ty = sy0 + (1.0 - v_frac) * lh;
            if let Some(px) = tex.sample(tx.floor() as i32, ty.floor() as i32) {
                fb.set(x, y, px);
            }
        }
    }
}

/// Everything needed to draw one composed part from its
/// folded mesh geometry.
struct MeshDraw<'a> {
    tex: &'a Texture,
    geometry: &'a MeshGeometry,
    binding: &'a PartBinding,
    composed: &'a ComposedPart,
    flip_x: bool,
    flip_y: bool,
    cell_px: (f64, f64),
}

/// Draw one composed part from its folded mesh geometry:
/// every triangle of the part's own mesh, carried by the
/// composed TRS (position + full Euler rotation + scale,
/// as for the quad path) and
/// rasterised with barycentric UV interpolation. Each
/// vertex samples its own UV — shifted by the composed UV
/// cell (SetAdv2) and mirrored about the binding window by
/// the part's flips — so a subdivided part deforms as its
/// mesh does instead of stretching one quad across its
/// AABB, and its silhouette is the mesh's outline, not the
/// AABB's rectangle.
fn draw_part_mesh(fb: &mut Fb, part: &MeshDraw<'_>, view: &View) {
    let tex = part.tex;
    let geometry = part.geometry;
    let binding = part.binding;
    let composed = part.composed;
    // Same clamp contract as the bounds path in draw_part.
    let scx = (composed.scale_milli_pct[0] as f64 / 100_000.0)
        .abs()
        .min(4096.0);
    let scy = (composed.scale_milli_pct[1] as f64 / 100_000.0)
        .abs()
        .min(4096.0);
    let pos = (
        composed.pos_milli[0] as f64 / 1000.0,
        composed.pos_milli[1] as f64 / 1000.0,
    );
    // The composed UV cell as a UV-space shift (SetAdv2:
    // cell * cell_size / texture_size, per axis).
    let (du, dv) = match composed.uv_cell {
        Some((cell_x, cell_y)) => (
            cell_x as f64 * part.cell_px.0 / tex.w as f64,
            cell_y as f64 * part.cell_px.1 / tex.h as f64,
        ),
        None => (0.0, 0.0),
    };
    // Per-vertex screen positions and sampling UVs (Unity
    // space: v from the bottom; flips mirror about the
    // binding window, as the quad path mirrors its fractions).
    let n = geometry.vertices.len();
    let mut screen: Vec<(f64, f64)> = Vec::with_capacity(n);
    let mut uvs: Vec<(f64, f64)> = Vec::with_capacity(n);
    for i in 0..n {
        let [lx, ly] = geometry.vertices[i];
        let (rx, ry) = euler_rotate(composed.euler_millirad, lx * scx, ly * scy);
        let wx = pos.0 + rx;
        let wy = pos.1 + ry;
        screen.push(view.to_screen(wx, wy));
        let [mut u, mut v] = geometry.uvs[i];
        if part.flip_x {
            u = binding.u[0] + binding.u[1] - u;
        }
        if part.flip_y {
            v = binding.v[0] + binding.v[1] - v;
        }
        uvs.push((u + du, v + dv));
    }
    for tri in &geometry.triangles {
        let (a, b, c) = (tri[0], tri[1], tri[2]);
        let (ax, ay) = screen[a];
        let (bx, by) = screen[b];
        let (cx, cy) = screen[c];
        let area = (bx - ax) * (cy - ay) - (by - ay) * (cx - ax);
        if area.abs() < 1e-9 {
            continue; // degenerate on screen; nothing to fill
        }
        let x_start = ax.min(bx).min(cx).floor().max(0.0) as i32;
        let x_end = ax.max(bx).max(cx).ceil().min(fb.w as f64) as i32;
        let y_start = ay.min(by).min(cy).floor().max(0.0) as i32;
        let y_end = ay.max(by).max(cy).ceil().min(fb.h as f64) as i32;
        for y in y_start..y_end {
            for x in x_start..x_end {
                let px = x as f64 + 0.5;
                let py = y as f64 + 0.5;
                let w0 = ((bx - px) * (cy - py) - (by - py) * (cx - px)) / area;
                let w1 = ((cx - px) * (ay - py) - (cy - py) * (ax - px)) / area;
                let w2 = 1.0 - w0 - w1;
                if w0 < -1e-9 || w1 < -1e-9 || w2 < -1e-9 {
                    continue;
                }
                let u = w0 * uvs[a].0 + w1 * uvs[b].0 + w2 * uvs[c].0;
                let v = w0 * uvs[a].1 + w1 * uvs[b].1 + w2 * uvs[c].1;
                let tx = u * tex.w as f64;
                let ty = (1.0 - v) * tex.h as f64;
                if let Some(pixel) = tex.sample(tx.floor() as i32, ty.floor() as i32) {
                    fb.set(x, y, pixel);
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// The player: engine + input mapping + phase entry hooks
// ---------------------------------------------------------------------------

/// The Home hub menu: the campaign activities, in display
/// order (campaign cure — the hub drives the campaign, not
/// the bare phase machine).
const MENU: [(&str, Activity); 5] = [
    ("STORY", Activity::Story),
    ("SCHOOL", Activity::School),
    ("FIELD / DUNGEON", Activity::Field),
    ("SEX ROOM", Activity::SexRoom),
    ("REST · END DAY", Activity::Rest),
];

fn phase_name(phase: Phase) -> &'static str {
    match phase {
        Phase::Title => "TITLE",
        Phase::Home => "HOME",
        Phase::FieldDungeon => "FIELD / DUNGEON",
        Phase::Adv => "ADV",
        Phase::Classroom => "CLASSROOM",
        Phase::SexRoom => "SEX ROOM",
    }
}

fn phase_colour(phase: Phase) -> u32 {
    match phase {
        Phase::Title => pack(16, 14, 28),
        Phase::Home => pack(18, 28, 38),
        Phase::FieldDungeon => pack(26, 22, 14),
        Phase::Adv => pack(14, 18, 24),
        Phase::Classroom => pack(16, 30, 26),
        Phase::SexRoom => pack(30, 14, 24),
    }
}

struct PosePack {
    id: u32,
    pose: Pose,
    bindings: HashMap<i64, PartBinding>,
    geometry: HashMap<i64, MeshGeometry>,
    bounds: HashMap<i64, MeshBounds>,
}

struct Player {
    engine: PresentationEngine,
    profiles: Vec<CharacterProfile>,
    poses: Vec<PosePack>,
    /// The campaign session (GT23 follow-on): the runtime
    /// session over the campaign core. The surface sends the
    /// campaign's verbs as commands and applies the events
    /// the steps report; the wrapped campaign is read through
    /// the session's core, never mutated directly.
    session: Session<CampaignCore>,
    /// The adopted tables, kept whole: the campaign's scene
    /// scripts are extracted from them on demand.
    tables: Tables,
    lang: Lang,
    /// The campaign save slot directory.
    save_dir: PathBuf,
    /// A readable save existed at startup (Title offers
    /// Continue).
    save_found: bool,
    /// N was pressed at Title: start fresh even if a save
    /// exists.
    force_new_game: bool,
    /// The campaign has begun (Title confirm starts it).
    campaign_started: bool,
    /// The live battle in the Field phase, if any.
    battle: Option<Battle>,
    home_sel: usize,
    pose_idx: usize,
    sex_started: bool,
    boy_idx: usize,
    track_idx: usize,
    reaction_idx: usize,
    view: Option<View>,
    adv_still_started: bool,
    /// Whether the most recently rendered frame carried a
    /// dialogue line (the script-finished signal for the
    /// confirm action; kept here so input handling never has
    /// to call `frame()` itself — that call drains cues).
    line_present: bool,
    last_phase: Phase,
    /// Last still name handed to the renderer (diagnostic log).
    last_still: Option<String>,
    /// Last still name that resolved in the texture store
    /// (the held still — see `still_display`).
    held_still: Option<String>,
    /// Still name the missing-texture warning was last
    /// printed for (the original warns once per page).
    still_warned: Option<String>,
    /// Last composed-part count handed to the renderer.
    last_parts_len: usize,
    /// Part count the fitted view was computed from.
    view_parts_len: usize,
    /// Phase the effect layer last rendered (CG-7): a change
    /// restarts the phase-entry effect counters.
    fx_phase: Option<Phase>,
    /// Renders since the current phase was entered (drives
    /// the Opening fade and the EyeCatch flash).
    fx_renders: u64,
    ticks: u64,
    status: String,
    /// Cues harvested from stepped actions, in resolution
    /// order, until the render drain sounds them. (Without
    /// this outbox the cues `apply()` drains into its
    /// returned frame were dropped by `act()` and never
    /// reached the log or any backend.)
    cue_outbox: Vec<AudioCue>,
}

impl Player {
    fn act(&mut self, step: Step) {
        match self.engine.apply(step) {
            Ok(frame) => self.cue_outbox.extend(frame.audio_cues),
            Err(e) => self.status = e,
        }
    }

    /// Move the presentation phase machine to `target`,
    /// routing through Home when the direct transition is
    /// not in the flow table (the phase machine refuses
    /// illegal moves; the campaign's sequencing is legal by
    /// construction once routed).
    fn goto_phase(&mut self, target: Phase) {
        let now = self.engine.current_phase();
        if now == target {
            return;
        }
        if now.can_transition_to(target) {
            self.act(Step::EnterPhase(target));
        } else {
            if now != Phase::Home {
                self.act(Step::EnterPhase(Phase::Home));
            }
            if self.engine.current_phase() != target {
                self.act(Step::EnterPhase(target));
            }
        }
    }

    /// Begin the campaign: continue the save when one is
    /// offered and N was not pressed, else a new game. The
    /// intro (or a re-queued dream) plays first.
    fn start_campaign(&mut self, fresh: bool) {
        if !fresh && self.save_found {
            match Campaign::load(&self.save_dir, &self.tables) {
                Ok(campaign) => {
                    let status = campaign.status_line();
                    println!("[campaign] continue · {status}");
                    self.status = format!("continued · {status}");
                    // Host the loaded campaign: the session
                    // opens on the wrapper core, so its genesis
                    // binds to the continued state.
                    self.session =
                        Session::new(CampaignCore::from_campaign(campaign, self.tables.clone()));
                    self.campaign_started = true;
                    // The load re-queued any armed dream scene
                    // (Campaign::from_game_state); an empty
                    // tick drains it into the surface.
                    self.campaign_step(Command::Advance);
                    return;
                }
                Err(e) => {
                    println!("[campaign] save load failed ({e}); starting a new game");
                }
            }
        } else {
            println!("[campaign] new game");
        }
        self.campaign_started = true;
        self.campaign_step(begin_new_game_command());
    }

    /// Drive the campaign by one command through the
    /// session: the step applies the command and drains the
    /// campaign's events into its report; this surface
    /// applies each reported event to the presentation
    /// engine. The state is persisted through the title's
    /// own save stack whenever a step settles with the
    /// campaign started.
    fn campaign_step(&mut self, command: Command) {
        let report = self.session.step(&[command]);
        for line in &report.events {
            match parse_event_line(line) {
                Some(ev) => self.apply_campaign_event(ev),
                None => println!("[campaign] unparsed event line: {line}"),
            }
        }
        if self.campaign_started {
            if let Err(e) = self.session.core().campaign().save(&self.save_dir) {
                println!("[campaign] save failed: {e}");
            }
        }
    }

    /// Apply one campaign event to the presentation surface.
    fn apply_campaign_event(&mut self, ev: CampaignEvent) {
        match ev {
            CampaignEvent::PlayAdv { id } => {
                let lines = adv_scene(&self.tables, self.lang, &id);
                println!("[campaign] ADV {id} ({} lines)", lines.len());
                self.status = format!("ADV {id}");
                self.act(Step::LoadAdvScript { id, lines });
                self.goto_phase(Phase::Adv);
            }
            CampaignEvent::PlaySadv { id } => {
                let lines = sadv_scene(&self.tables, self.lang, &id);
                println!("[campaign] SADV {id} ({} lines)", lines.len());
                self.status = format!("SADV {id}");
                self.act(Step::LoadClassroomScript(lines));
                self.goto_phase(Phase::Classroom);
            }
            CampaignEvent::EnterSexRoom => {
                println!("[campaign] sex room");
                self.goto_phase(Phase::SexRoom);
            }
            CampaignEvent::EnterField { kind } => {
                println!("[campaign] field battle: {kind:?}");
                self.status = format!("battle: {kind:?}");
                self.battle = Some(self.session.core().campaign().make_battle(kind));
                self.goto_phase(Phase::FieldDungeon);
            }
            CampaignEvent::GoHome => {
                self.goto_phase(Phase::Home);
            }
            CampaignEvent::DayEnded { day } => {
                println!(
                    "[campaign] day {day} begins · {}",
                    self.session.core().campaign().status_line()
                );
                self.status = format!("— day {day} —");
            }
            CampaignEvent::Dream {
                scene_num,
                event_id,
            } => {
                println!("[campaign] dream event {event_id}: scene {scene_num}");
                self.status = format!("a dream… (scene {scene_num})");
            }
            CampaignEvent::Leaped { loop_counter } => {
                println!("[campaign] TIME LEAP — loop {loop_counter}");
                self.status = format!("TIME LEAP — loop {loop_counter} begins");
            }
            CampaignEvent::StoryExhausted => {
                println!("[campaign] story exhausted — rest or explore until the next leap");
                self.status = "the story waits for a later loop".to_string();
            }
            CampaignEvent::CampaignCleared => {
                println!("[campaign] CAMPAIGN CLEAR");
                self.status = "CAMPAIGN CLEAR — the ending is reached".to_string();
            }
        }
    }

    fn on_enter(&mut self, phase: Phase) {
        match phase {
            Phase::FieldDungeon => {
                let seed = (self.ticks as u32).wrapping_mul(2_654_435_761) | 1;
                self.act(Step::GenerateDungeon { seed });
                self.status = format!("floor generated (seed {seed:#x})");
            }
            Phase::Adv => {
                if !self.adv_still_started {
                    self.adv_still_started = true;
                    self.act(Step::PlayStill {
                        family: StillFamily::Timed(2),
                        sequence: parse_fadv_sequence("1|2|2|2|ONCE"),
                    });
                    // Clip 00101: the first VoiceOneShot of
                    // record. (The play-prep lane's 100 could
                    // never sound: SE 00100 does not exist in
                    // either version's inventory — 00100 is a
                    // BGM clip; the SE voice block starts at
                    // 00101 in both the S6 census table and
                    // the 0.551 cue map. Cured 2026-12-25.)
                    self.act(Step::PlayVoiceSe(101));
                }
            }
            Phase::SexRoom if !self.sex_started => {
                self.start_sex_room();
            }
            _ => {}
        }
    }

    fn start_sex_room(&mut self) {
        let (pose, character, label) = {
            let pack = &self.poses[self.pose_idx];
            (
                pack.pose.clone(),
                self.profiles[1].clone(),
                pack_id_label(pack),
            )
        };
        self.act(Step::StartSexRoom {
            pose: Box::new(pose),
            character,
        });
        let (first_track, first_boy) = {
            let pack = &self.poses[self.pose_idx];
            (
                pack.pose.event_tracks.first().map(|t| t.label.clone()),
                pack.pose
                    .clips
                    .iter()
                    .find(|c| c.clock.kind == torogao_maji_iki_core::part_rig::ClockKind::BoyLoop)
                    .map(|c| c.name.clone()),
            )
        };
        if let Some(label) = first_track {
            self.track_idx = 0;
            self.act(Step::SelectEventTrack(label));
        }
        if let Some(name) = first_boy {
            self.boy_idx = 0;
            self.act(Step::SelectBoyClip(name));
        }
        self.sex_started = true;
        self.view = None;
        self.view_parts_len = 0;
        self.status = format!("sex-room session: pose {label}");
    }

    /// One logic tick (30 Hz) + phase-entry hooks + the
    /// field battle's real-time resolution.
    fn tick(&mut self) {
        self.ticks += 1;
        self.act(Step::Tick(1));
        let now = self.engine.current_phase();
        if now != self.last_phase {
            self.last_phase = now;
            self.on_enter(now);
        }
        if let Some(battle) = &mut self.battle {
            // Auto-deploy: every cooled hand, in deck order
            // (keys 1-4 deploy a chosen hand between ticks).
            for i in 0..battle.hands().len() {
                let _ = battle.deploy_hand(i);
            }
            let fired_before = battle.hands_fired();
            battle.tick();
            // LoveMark (MAP B-12): the source's battle caller
            // (Chara) fires LoveStart((1 + atk/10) * mult,
            // C_red) when an enemy survives a hit. The estate
            // battle exposes fired-hand counts, not per-hit
            // atk, at this surface: one burst per newly fired
            // hand while the battle is undecided, sized by
            // the same (1 + fired/10) shape.
            if !battle.is_over() {
                for fired in fired_before..battle.hands_fired() {
                    self.engine
                        .love_start(1 + (fired / 10) as i64, LOVE_COLOUR_RED);
                }
            }
            if battle.is_over() {
                let victory = battle.is_victory();
                let hp = battle.player_hp();
                println!(
                    "[campaign] battle {} · your HP {hp} · {} hands fired",
                    if victory { "won" } else { "lost" },
                    battle.hands_fired()
                );
                self.status = if victory {
                    "battle won".to_string()
                } else {
                    "battle lost".to_string()
                };
                self.battle = None;
                self.campaign_step(notify_battle_finished_command(victory, hp));
            }
        }
    }

    /// The confirm action (Enter / Space / click).
    fn confirm(&mut self) {
        // The original's UI-selection system SE (CLICK =
        // clip 03004, S6 census §4): every confirm sounds it
        // through the same cue path as every other cue.
        self.act(Step::PlaySystemSe("CLICK".to_string()));
        match self.engine.current_phase() {
            Phase::Title => {
                if self.campaign_started {
                    self.act(Step::EnterPhase(Phase::Home));
                } else {
                    self.start_campaign(self.force_new_game);
                }
            }
            Phase::Home => {
                if self.campaign_started {
                    let activity = MENU[self.home_sel].1;
                    self.campaign_step(act_command(activity));
                }
            }
            Phase::FieldDungeon => {
                // A live battle resolves on ticks, not on
                // confirm; with no battle the phase is a
                // walk-through (the pre-campaign flow).
                if self.battle.is_none() && !self.campaign_started {
                    self.act(Step::EnterPhase(Phase::Adv));
                }
            }
            Phase::Adv | Phase::Classroom => {
                if !self.line_present {
                    // The script ran out: hand control back
                    // to the campaign driver.
                    self.campaign_step(notify_script_finished_command());
                } else {
                    self.act(Step::AdvanceLine);
                }
            }
            Phase::SexRoom => {
                self.act(Step::EnterPhase(Phase::Home));
                self.campaign_step(notify_sex_room_exited_command());
            }
        }
    }

    fn back(&mut self) {
        let now = self.engine.current_phase();
        if self.session.core().campaign().awaiting_completion() {
            // The campaign owns the surface until the
            // current scene/battle/session completes.
            self.status = "finish the current scene first".to_string();
            return;
        }
        if now != Phase::Title && now != Phase::Home {
            self.act(Step::EnterPhase(Phase::Home));
        }
    }

    fn sex_key(&mut self, key: KeyCode) {
        if self.engine.current_phase() != Phase::SexRoom || !self.sex_started {
            return;
        }
        // Snapshot the pose's selectable names first, so no
        // borrow of the pose is alive across `act`.
        let (boys, tracks, reactions) = {
            let pack = &self.poses[self.pose_idx];
            (
                pack.pose
                    .clips
                    .iter()
                    .filter(|c| c.clock.kind == torogao_maji_iki_core::part_rig::ClockKind::BoyLoop)
                    .map(|c| c.name.clone())
                    .collect::<Vec<String>>(),
                pack.pose
                    .event_tracks
                    .iter()
                    .map(|t| t.label.clone())
                    .collect::<Vec<String>>(),
                pack.pose
                    .reactions
                    .iter()
                    .map(|(trigger, _)| trigger.clone())
                    .collect::<Vec<String>>(),
            )
        };
        match key {
            KeyCode::KeyB => {
                if !boys.is_empty() {
                    self.boy_idx = (self.boy_idx + 1) % boys.len();
                    let name = boys[self.boy_idx].clone();
                    self.status = format!("boy clip: {name}");
                    self.act(Step::SelectBoyClip(name));
                }
            }
            KeyCode::KeyE => {
                if !tracks.is_empty() {
                    self.track_idx = (self.track_idx + 1) % tracks.len();
                    let label = tracks[self.track_idx].clone();
                    self.status = format!("event track: {label}");
                    self.act(Step::SelectEventTrack(label));
                }
            }
            KeyCode::KeyR => {
                if !reactions.is_empty() {
                    self.reaction_idx = (self.reaction_idx + 1) % reactions.len();
                    let trigger = reactions[self.reaction_idx].clone();
                    self.status = format!("reaction: {trigger}");
                    self.act(Step::TriggerReaction(trigger));
                }
            }
            KeyCode::KeyP => {
                self.pose_idx = (self.pose_idx + 1) % self.poses.len();
                self.sex_started = false;
                self.start_sex_room();
            }
            _ => {}
        }
    }
}

fn pack_id_label(pack: &PosePack) -> String {
    format!("{} ({})", pack.id, pack.pose.name)
}

// ---------------------------------------------------------------------------
// Rendering (one frame() drain per redraw; cues logged)
// ---------------------------------------------------------------------------

fn measure(text: &Text, s: &str, size: f32) -> f32 {
    let scale = PxScale::from(size);
    s.chars().map(|c| text.advance(c, scale)).sum()
}

/// The DropSeishi droplet (MAP B-12): stacked rows widening
/// then narrowing, `scale_milli` over the default size
/// (18 px wide, 46 px tall at 1000). Pure framebuffer work,
/// so the raster is unit-gated without a font.
fn draw_drop(fb: &mut Fb, cx: i32, top: i32, scale_milli: i64) {
    let h = (46 * scale_milli / 1000).max(1) as i32;
    let w_max = (18 * scale_milli / 1000).max(1) as i32;
    for row in 0..h {
        let t = row as f32 / h as f32;
        // Teardrop profile: pointed top, round bottom.
        let frac = (t * std::f32::consts::PI * 0.82).sin().max(0.04);
        let w = (w_max as f32 * frac) as i32;
        fb.fill_rect_alpha(cx - w / 2, top + row, w.max(1), 1, [208, 226, 255], 205);
    }
}

fn draw_centered(text: &Text, fb: &mut Fb, s: &str, y: f32, size: f32, colour: [u8; 3]) {
    let w = measure(text, s, size);
    text.draw_line(fb, s, (CANVAS_W as f32 - w) / 2.0, y, size, colour);
}

/// Which still the renderer displays for the frame's still
/// name, and whether to log the missing-texture warning —
/// the original's missing-texture behaviour, recovered from
/// the 0.551 decompile (`AdvFadvClip.Draw()`): when the
/// frame's texture page does not exist, the original logs
/// "[AdvFadvClip] texture not found", leaves the quad's
/// current texture in place, and still advances its
/// loaded-page marker, so it warns once per missing name
/// and holds the previous texture. (The shipped case of
/// record is `EroSurv_2_2`: a page neither original ships
/// and no shipped FADV row requests — parity-of-absence;
/// hatch `~/workspace/maji-iki-parity-close-20261227/LANE-C-ROW8.md`.)
/// Returns the name to display: the frame's own name when
/// it resolves, else the held name.
fn still_display(
    current: &str,
    resolves: bool,
    held: &mut Option<String>,
    warned: &mut Option<String>,
) -> (Option<String>, bool) {
    if resolves {
        *held = Some(current.to_string());
        *warned = None;
        (Some(current.to_string()), false)
    } else {
        let warn = warned.as_deref() != Some(current);
        if warn {
            *warned = Some(current.to_string());
        }
        (held.clone(), warn)
    }
}

/// Draw one still: cover-fit blit with the letter-effect
/// placement (MAP B-9 shake / B-10 breathe) applied to the
/// destination rect. No re-render: shake is a placement
/// oscillation, and breathe rides the same dst-rect scale.
fn blit_still(
    fb: &mut Fb,
    tex: &Texture,
    src: Rect,
    mut dst: Rect,
    still_effects: &str,
    ticks: u64,
) {
    if !still_effects.is_empty() {
        let fx = parse_letter_effects(still_effects);
        if !fx.is_empty() {
            let m = letter_motion(&fx, ticks as f64, ticks as f64);
            let (cx, cy) = (dst.0 + dst.2 / 2.0, dst.1 + dst.3 / 2.0);
            let (nw, nh) = (dst.2 * m.scale_x, dst.3 * m.scale_y);
            dst = (
                cx - nw / 2.0 + m.offset_x * fb.h as f64,
                cy - nh / 2.0 + m.offset_y * fb.h as f64,
                nw,
                nh,
            );
        }
    }
    fb.blit(tex, src, dst);
}

fn render(
    player: &mut Player,
    store: &mut TextureStore,
    sprites: Option<&SpriteCatalog>,
    text: Option<&Text>,
    fb: &mut Fb,
    audio: &mut SoundBackend,
) {
    let frame = player.engine.frame();
    // The frame's own cues plus every cue harvested from
    // stepped actions since the last drain, in resolution
    // order: log each (the session evidence) and sound it.
    let mut cues = std::mem::take(&mut player.cue_outbox);
    cues.extend(frame.audio_cues.iter().copied());
    for cue in &cues {
        println!("maji-iki-play: cue {cue:?}");
    }
    audio.drain(&cues);
    // Presentation diagnostics: name the still whenever it
    // changes, and the composed-part count when it changes,
    // so a session log shows what the renderer was handed.
    // With MAJI_IKI_DEBUG_PARTS set, also dump the still's
    // resolution result and every composed part's transform
    // + binding, for composition debugging.
    let debug = std::env::var_os("MAJI_IKI_DEBUG_PARTS").is_some();
    if frame.still_texture != player.last_still {
        println!("maji-iki-play: still {:?}", frame.still_texture);
        if debug {
            if let Some(name) = &frame.still_texture {
                match store.get(name) {
                    Some(tex) => println!("maji-iki-play:   -> resolved {}x{}", tex.w, tex.h),
                    None => println!("maji-iki-play:   -> UNRESOLVED"),
                }
            }
        }
        player.last_still = frame.still_texture.clone();
    }
    let parts_len = frame.parts.as_ref().map_or(0, |p| p.len());
    if parts_len != player.last_parts_len {
        println!("maji-iki-play: composed parts {parts_len}");
        player.last_parts_len = parts_len;
        if debug {
            if let Some(parts) = &frame.parts {
                let pack = &player.poses[player.pose_idx];
                for (part_id, composed) in parts {
                    let binding = pack.bindings.get(part_id);
                    let tex_desc = match binding {
                        Some(b) => match store.get(&b.texture) {
                            Some(t) => format!("{} {}x{}", b.texture, t.w, t.h),
                            None => format!("{} UNRESOLVED", b.texture),
                        },
                        None => "NO-BINDING".to_string(),
                    };
                    println!(
                        "maji-iki-play:   part {part_id} pos_milli={:?} scale_milli_pct={:?} cell={:?} tex={tex_desc}",
                        composed.pos_milli, composed.scale_milli_pct, composed.uv_cell
                    );
                }
            }
        }
    }
    player.line_present = frame.line.is_some();
    let phase = frame.phase;
    fb.fill(phase_colour(phase));

    // Stills backdrop (cover-fit — the CameraCoverFit policy,
    // MAP B-6, realised as placement, as the MAP rules it).
    if let Some(name) = &frame.still_texture {
        // Row 8 (parity-of-absence) decides WHICH still is
        // displayed: a name that resolves neither by texture
        // name nor by sprite record warns once and holds the
        // previous still. Row 7 then drives the displayed
        // still's draw from its sprite record when one
        // resolves (texture by path id, texture_rect crop);
        // where the record covers the whole texture the draw
        // is identical to the name path, and where it does
        // not, the record corrects it.
        let record_resolves = sprites.is_some_and(|cat| {
            cat.resolve(name, Some("sharedassets0"))
                .is_some_and(|rec| store.path_id_key(rec.texture_path_id).is_some())
        });
        let (display, warn) = still_display(
            name,
            record_resolves || store.resolve_key(name).is_some(),
            &mut player.held_still,
            &mut player.still_warned,
        );
        if warn {
            println!("maji-iki-play: still texture not found: {name} (holding previous still)");
        }
        if let Some(display) = display {
            let record_draw = sprites.and_then(|cat| {
                let rec = cat.resolve(&display, Some("sharedassets0"))?;
                let crop = {
                    let tex = store.get_by_path_id(rec.texture_path_id)?;
                    rec.crop_px(tex.w, tex.h)
                };
                Some((rec.texture_path_id, crop))
            });
            let drawn = match record_draw {
                Some((tex_id, crop)) => match store.get_by_path_id(tex_id) {
                    Some(tex) => {
                        let (rel, dst) = cover_fit(crop[2], crop[3], fb.w, fb.h);
                        Some((
                            tex,
                            (rel.0 + crop[0] as f64, rel.1 + crop[1] as f64, rel.2, rel.3),
                            dst,
                        ))
                    }
                    None => None,
                },
                None => None,
            };
            if let Some((tex, src, dst)) = drawn {
                blit_still(fb, tex, src, dst, &frame.still_effects, player.ticks);
            } else if let Some(tex) = store.get(&display) {
                let (src, dst) = cover_fit(tex.w, tex.h, fb.w, fb.h);
                blit_still(fb, tex, src, dst, &frame.still_effects, player.ticks);
            }
        }
    }

    // Sex-room composed parts.
    if phase == Phase::SexRoom {
        if let Some(parts) = &frame.parts {
            // The composed set grows as the session starts
            // (the first frame carries a subset); refit the
            // view whenever the part count changes so the fit
            // is taken from the full figure, not the subset
            // that happened to be composed first.
            if parts.len() != player.view_parts_len {
                player.view = None;
                player.view_parts_len = parts.len();
            }
            if player.view.is_none() {
                let fitted = {
                    let pack = &player.poses[player.pose_idx];
                    fit_view(parts, &pack.bindings, &pack.bounds, store, &pack.pose)
                };
                player.view = Some(fitted);
            }
            let pack = &player.poses[player.pose_idx];
            let view = player.view.expect("view fitted above");
            let mut ordered: Vec<&torogao_maji_iki_core::part_rig::SheetPart> =
                pack.pose.sheet.parts.iter().collect();
            ordered.sort_by_key(|p| p.draw_order);
            for sheet_part in ordered {
                let Some(composed) = parts.get(&sheet_part.part_id) else {
                    continue;
                };
                if composed.scale_milli_pct[0] == 0 || composed.scale_milli_pct[1] == 0 {
                    continue;
                }
                let binding = pack.bindings.get(&sheet_part.part_id);
                let tex = binding.and_then(|b| store.get(&b.texture));
                match (binding, tex) {
                    (Some(binding), Some(tex)) => {
                        let cell_px = (
                            pack.pose.sheet.cell_size.0 as f64 * tex.w as f64
                                / pack.pose.sheet.texture_size.0 as f64,
                            pack.pose.sheet.cell_size.1 as f64 * tex.h as f64
                                / pack.pose.sheet.texture_size.1 as f64,
                        );
                        draw_part(
                            fb,
                            &PartDraw {
                                tex,
                                binding,
                                bounds: pack.bounds.get(&sheet_part.part_id),
                                geometry: pack.geometry.get(&sheet_part.part_id),
                                composed,
                                flip: sheet_part.flip_of.is_some(),
                                cell_px,
                            },
                            &view,
                        );
                    }
                    _ => {
                        // Placeholder mode: a named-colour box
                        // at the part's stage position, so a
                        // missing texture set never reads as a
                        // missing part.
                        let (sx, sy) = view.to_screen(
                            composed.pos_milli[0] as f64 / 1000.0,
                            composed.pos_milli[1] as f64 / 1000.0,
                        );
                        let s = (24.0 * view.scale).max(8.0) as i32;
                        let hash = sheet_part.name.bytes().fold(0u8, |a, b| a ^ b);
                        fb.fill_rect_alpha(
                            sx as i32 - s / 2,
                            sy as i32 - s / 2,
                            s,
                            s,
                            [80 + hash % 120, 90, 140],
                            150,
                        );
                    }
                }
            }
        }
    }

    // Presentation effects, pixel arm (CG-7): the phase's
    // cued effects from the core's state table, realised by
    // the core's MAP §B image-space functions over the
    // composed frame (backdrop + parts), under the HUD. The
    // seed is the session tick, so a given tick renders the
    // same frame on every run. CameraCoverFit has no pixel
    // arm (it is the stills' placement policy, above);
    // EyeCatch / Opening are content, realised here as the
    // title's entry flash and fade-in (MAP B-7/B-8 + B-11).
    if player.fx_phase != Some(phase) {
        player.fx_phase = Some(phase);
        player.fx_renders = 0;
    }
    player.fx_renders += 1;
    for effect in effects_for_phase(phase) {
        apply_presentation_effect(
            *effect,
            &mut fb.buf,
            fb.w as usize,
            fb.h as usize,
            0x5eed_u32.wrapping_add(player.ticks as u32),
        );
    }
    // Blur (MAP B-1, row-18 cue wiring): the ADV row's own
    // #N cue, ramped by the core's AdvBgBlur at the source's
    // STEP 0.1/tick toward 0..12. The estate mapping from
    // the shader's tap spacing to the box radius is thirds
    // of the range: radius 1 below 4, 2 below 8, 3 above.
    if frame.bg_blur_milli >= 500 {
        let radius = (frame.bg_blur_milli / 4000 + 1).clamp(1, 3) as usize;
        fx_blur(&mut fb.buf, fb.w as usize, fb.h as usize, radius);
    }
    // Glitch (MAP B-2, row-18 cue wiring): the chara-camera
    // trio the source switches together
    // (UI.SetCharaCameraEffectOn: Glitch + Scanline +
    // VignetteNoise) for an ADV scene whose linked FADV
    // scene is all-noise, gated in the core.
    if frame.chara_camera_fx {
        for effect in [
            torogao_maji_iki_core::presentation::PresentationEffect::Glitch,
            torogao_maji_iki_core::presentation::PresentationEffect::Scanline,
            torogao_maji_iki_core::presentation::PresentationEffect::VignetteNoise,
        ] {
            apply_presentation_effect(
                effect,
                &mut fb.buf,
                fb.w as usize,
                fb.h as usize,
                0x5eed_u32.wrapping_add(player.ticks as u32),
            );
        }
    }
    if phase == Phase::Title {
        // EyeCatch flash: 600 milli decaying over 12 renders.
        if player.fx_renders <= 12 {
            fx_flash_to_white(&mut fb.buf, (600 - (player.fx_renders - 1) * 50) as u32);
        }
        // Opening fade-in from black over 45 renders (B-11).
        if player.fx_renders < 45 {
            fx_fade_to_black(&mut fb.buf, (1000 - player.fx_renders * 1000 / 45) as u32);
        }
    }

    let Some(text) = text else {
        return;
    };

    // Session event surface (MAP B-12, row-18 frame
    // contract): the effects layer draws UI text here, over
    // the composed frame and under the HUD. Placement is
    // the estate's mapping of the source's UI units onto
    // the canvas, named at each draw.
    // KaikanMoji: a vertical glyph stack — each character
    // drawn as 8 outline copies (the class's Offset table
    // shape, at +/-2 px) under the main glyph, advancing
    // downward at moji_scale spacing (small kana at 0.7x).
    for moji in &frame.moji {
        let size = 15.0 * moji.scale_milli as f32 / 1000.0;
        let cx = CANVAS_W as f32 / 2.0 + moji.x as f32 * 3.0;
        let mut cy = 150.0 + moji.y as f32;
        for c in moji.text.chars() {
            let s = c.to_string();
            for (ox, oy) in [
                (-2.0, 0.0),
                (2.0, 0.0),
                (0.0, -2.0),
                (0.0, 2.0),
                (-2.0, -2.0),
                (2.0, -2.0),
                (-2.0, 2.0),
                (2.0, 2.0),
            ] {
                text.draw_line(fb, &s, cx + ox, cy + oy, size, [43, 16, 54]);
            }
            // The source rotates `…`/`ー` glyphs 90 degrees;
            // the estate font route has no per-glyph
            // rotation, so they draw upright — a named
            // reduction of this surface.
            text.draw_line(fb, &s, cx, cy, size, moji.colour);
            let small = "っゃゅょぁぃぅぇぉッャュョァィゥェォ".contains(c);
            cy += size * if small { 0.7 } else { 1.0 };
        }
    }
    // LoveMark: heart glyphs rising over the frame; the
    // view's brightness scales the base colour.
    for mark in &frame.love_marks {
        let size = 34.0 * mark.scale_milli as f32 / 1000.0;
        let colour = [
            (mark.colour[0] as i64 * mark.brightness_milli / 1000).min(255) as u8,
            (mark.colour[1] as i64 * mark.brightness_milli / 1000).min(255) as u8,
            (mark.colour[2] as i64 * mark.brightness_milli / 1000).min(255) as u8,
        ];
        let x = CANVAS_W as f32 / 2.0 + mark.x as f32 * 6.0;
        let y = CANVAS_H as f32 * 0.62 - mark.y_milli as f32 / 1000.0 * 1.1;
        text.draw_line(fb, "♡", x, y, size, colour);
    }
    // DropSeishi: the drip, drawn as a droplet of stacked
    // rows at the stage's lower centre, scaled and fallen
    // by the core's phase machine.
    if let Some(drop) = &frame.drop {
        if drop.visible {
            draw_drop(
                fb,
                CANVAS_W as i32 / 2,
                CANVAS_H as i32 - 260 - (drop.fall_milli / 10) as i32,
                drop.scale_milli,
            );
        }
    }
    let ink = [238, 236, 228];
    let accent = [255, 212, 121];
    let muted = [154, 163, 178];

    // HUD.
    text.draw_line(
        fb,
        &format!("MAJI_IKI — {}", phase_name(phase)),
        24.0,
        34.0,
        20.0,
        ink,
    );
    if player.campaign_started {
        text.draw_line(
            fb,
            &player.session.core().campaign().status_line(),
            24.0,
            60.0,
            15.0,
            muted,
        );
    }
    let done = player.engine.completed_phases().len();
    let progress = format!("phases complete: {done}/6");
    let pw = measure(text, &progress, 16.0);
    text.draw_line(
        fb,
        &progress,
        CANVAS_W as f32 - 24.0 - pw,
        32.0,
        16.0,
        muted,
    );

    match phase {
        Phase::Title => {
            draw_centered(text, fb, "Maji_Iki", 300.0, 76.0, ink);
            draw_centered(
                text,
                fb,
                "clean-room build · native Linux player",
                348.0,
                22.0,
                muted,
            );
            if player.save_found && !player.campaign_started {
                draw_centered(
                    text,
                    fb,
                    "save found — Enter: continue · N: new game",
                    400.0,
                    20.0,
                    accent,
                );
            }
        }
        Phase::Home => {
            text.draw_line(fb, "Where to?", 90.0, 130.0, 28.0, ink);
            for (i, (label, _activity)) in MENU.iter().enumerate() {
                let y = 190.0 + i as f32 * 44.0;
                let marker = if i == player.home_sel { ">" } else { " " };
                let colour = if i == player.home_sel { accent } else { ink };
                text.draw_line(
                    fb,
                    &format!("{marker} {}. {}", i + 1, label),
                    110.0,
                    y,
                    26.0,
                    colour,
                );
            }
        }
        Phase::FieldDungeon => {
            if let Some(battle) = &player.battle {
                draw_centered(
                    text,
                    fb,
                    &format!("BATTLE — your HP {}", battle.player_hp()),
                    240.0,
                    30.0,
                    ink,
                );
                for (i, enemy) in battle.enemies().iter().enumerate() {
                    let label = if enemy.active {
                        format!("enemy {} — HP {}", i + 1, enemy.hp)
                    } else {
                        format!("enemy {} — down", i + 1)
                    };
                    draw_centered(text, fb, &label, 300.0 + i as f32 * 40.0, 24.0, muted);
                }
                draw_centered(
                    text,
                    fb,
                    &format!(
                        "hands on field: {} · fired: {}",
                        battle.active_hands(),
                        battle.hands_fired()
                    ),
                    520.0,
                    20.0,
                    muted,
                );
            } else {
                draw_centered(text, fb, "A dungeon floor stretches out.", 300.0, 28.0, ink);
            }
        }
        Phase::SexRoom => {
            if let Some(session) = player.engine.sex_room() {
                let pack = &player.poses[player.pose_idx];
                let info = format!(
                    "pose {} · reactions complete: {}",
                    pack.pose.name,
                    session.completed_reactions()
                );
                text.draw_line(fb, &info, 24.0, 62.0, 16.0, muted);
            }
        }
        _ => {}
    }

    // Dialogue balloon (the Fukidashi layer).
    if frame.line.is_some() || phase == Phase::Adv || phase == Phase::Classroom {
        let box_y = CANVAS_H as i32 - 196;
        fb.fill_rect_alpha(36, box_y, CANVAS_W as i32 - 72, 156, [6, 6, 12], 205);
        fb.fill_rect(36, box_y, CANVAS_W as i32 - 72, 2, pack(107, 111, 138));
        if let Some(line) = &frame.line {
            let speaker = frame
                .balloon_speaker
                .as_deref()
                .filter(|s| !s.is_empty())
                .unwrap_or(&line.speaker);
            if !speaker.is_empty() {
                text.draw_line(fb, speaker, 60.0, box_y as f32 + 36.0, 20.0, accent);
            }
            let lines = text.wrap(&line.text, 24.0, CANVAS_W as f32 - 168.0, 3);
            for (i, l) in lines.iter().enumerate() {
                text.draw_line(
                    fb,
                    l,
                    60.0,
                    box_y as f32 + 76.0 + i as f32 * 36.0,
                    24.0,
                    ink,
                );
            }
        } else {
            text.draw_line(fb, "— end —", 60.0, box_y as f32 + 76.0, 22.0, muted);
        }
    }

    // Status + hints.
    if !player.status.is_empty() {
        text.draw_line(
            fb,
            &player.status,
            24.0,
            CANVAS_H as f32 - 44.0,
            16.0,
            accent,
        );
    }
    let hint = match phase {
        Phase::Title => "Enter / click: start · N: new game · Esc: quit",
        Phase::Home => "Up/Down + Enter, or 1-5: choose · Esc: quit",
        Phase::FieldDungeon => "1-4: deploy hand · the battle resolves in real time",
        Phase::Adv | Phase::Classroom => "Enter / click: next line",
        Phase::SexRoom => "B: boy clip · E: event track · R: reaction · P: pose · Enter: home",
    };
    text.draw_line(fb, hint, 24.0, CANVAS_H as f32 - 16.0, 16.0, muted);
}

// ---------------------------------------------------------------------------
// winit application
// ---------------------------------------------------------------------------

struct App {
    player: Player,
    audio: SoundBackend,
    store: TextureStore,
    sprites: Option<SpriteCatalog>,
    text: Option<Text>,
    window: Option<Rc<Window>>,
    context: Option<softbuffer::Context<Rc<Window>>>,
    surface: Option<softbuffer::Surface<Rc<Window>, Rc<Window>>>,
    fb: Fb,
    last_tick: Instant,
}

impl App {
    fn handle_key(&mut self, event_loop: &ActiveEventLoop, code: KeyCode) {
        match code {
            KeyCode::Escape | KeyCode::KeyQ => event_loop.exit(),
            KeyCode::Enter | KeyCode::Space => self.player.confirm(),
            KeyCode::Backspace => self.player.back(),
            KeyCode::ArrowUp | KeyCode::KeyW => {
                self.player.home_sel = (self.player.home_sel + MENU.len() - 1) % MENU.len();
            }
            KeyCode::ArrowDown | KeyCode::KeyS => {
                self.player.home_sel = (self.player.home_sel + 1) % MENU.len();
            }
            KeyCode::Digit1
            | KeyCode::Digit2
            | KeyCode::Digit3
            | KeyCode::Digit4
            | KeyCode::Digit5 => {
                let idx = match code {
                    KeyCode::Digit1 => 0,
                    KeyCode::Digit2 => 1,
                    KeyCode::Digit3 => 2,
                    KeyCode::Digit4 => 3,
                    _ => 4,
                };
                if self.player.engine.current_phase() == Phase::Home {
                    self.player.home_sel = idx;
                    self.player.confirm();
                } else if self.player.engine.current_phase() == Phase::FieldDungeon {
                    // Deploy the chosen hand in the live
                    // battle (the auto-deploy covers the rest).
                    if let Some(battle) = &mut self.player.battle {
                        let _ = battle.deploy_hand(idx);
                    }
                }
            }
            KeyCode::KeyN => {
                // New game, even when a save exists.
                if self.player.engine.current_phase() == Phase::Title
                    && !self.player.campaign_started
                {
                    self.player.force_new_game = true;
                    self.player.start_campaign(true);
                }
            }
            KeyCode::KeyB | KeyCode::KeyE | KeyCode::KeyR | KeyCode::KeyP => {
                self.player.sex_key(code);
            }
            _ => {}
        }
        if let Some(window) = &self.window {
            window.request_redraw();
        }
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        event_loop.set_control_flow(ControlFlow::Poll);
        let attrs = WindowAttributes::default()
            .with_title("Maji_Iki")
            .with_inner_size(winit::dpi::LogicalSize::new(
                CANVAS_W as f64,
                CANVAS_H as f64,
            ));
        let window = Rc::new(
            event_loop
                .create_window(attrs)
                .expect("maji-iki-play: window creates"),
        );
        let context = softbuffer::Context::new(window.clone()).expect("softbuffer context");
        let surface =
            softbuffer::Surface::new(&context, window.clone()).expect("softbuffer surface");
        self.context = Some(context);
        self.surface = Some(surface);
        self.window = Some(window);
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::KeyboardInput {
                event:
                    winit::event::KeyEvent {
                        physical_key: PhysicalKey::Code(code),
                        state: ElementState::Pressed,
                        ..
                    },
                ..
            } => self.handle_key(event_loop, code),
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } => {
                self.player.confirm();
                if let Some(window) = &self.window {
                    window.request_redraw();
                }
            }
            WindowEvent::RedrawRequested => {
                let (Some(window), Some(surface)) = (&self.window, &mut self.surface) else {
                    return;
                };
                let size = window.inner_size();
                let (Some(width), Some(height)) = (
                    std::num::NonZeroU32::new(size.width.max(1)),
                    std::num::NonZeroU32::new(size.height.max(1)),
                ) else {
                    return;
                };
                if surface.resize(width, height).is_err() {
                    return;
                }
                render(
                    &mut self.player,
                    &mut self.store,
                    self.sprites.as_ref(),
                    self.text.as_ref(),
                    &mut self.fb,
                    &mut self.audio,
                );
                if let Ok(mut buffer) = surface.buffer_mut() {
                    // Scale the fixed 1280x720 canvas onto the
                    // window (nearest neighbour).
                    let (dw, dh) = (width.get(), height.get());
                    for y in 0..dh {
                        let sy = (y as u64 * CANVAS_H as u64 / dh as u64) as u32;
                        for x in 0..dw {
                            let sx = (x as u64 * CANVAS_W as u64 / dw as u64) as u32;
                            buffer[(y * dw + x) as usize] =
                                self.fb.buf[(sy * CANVAS_W + sx) as usize];
                        }
                    }
                    let _ = buffer.present();
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, _event_loop: &ActiveEventLoop) {
        if self.last_tick.elapsed() >= TICK {
            self.last_tick = Instant::now();
            self.player.tick();
            if let Some(window) = &self.window {
                window.request_redraw();
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Audio output (CG-1): the resolved cue stream, sounded
// ---------------------------------------------------------------------------

/// One decoded clip held as interleaved f32 samples. The
/// decoded holdings ship a PCM WAV beside every OGG; the
/// WAV is the decode route, so no codec crate is added.
struct SampleBuf {
    channels: u16,
    rate: u32,
    samples: Vec<f32>,
}

/// Read a 16-bit PCM WAV (the decoded holdings' shape; the
/// same reader shape the succubus player landed).
fn read_wav(path: &Path) -> Result<(u16, u32, Vec<f32>), String> {
    let data = std::fs::read(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    if data.len() < 44 || &data[0..4] != b"RIFF" || &data[8..12] != b"WAVE" {
        return Err(format!("{}: not a RIFF/WAVE file", path.display()));
    }
    let mut fmt: Option<(u16, u16, u32, u16)> = None;
    let mut pcm: Option<&[u8]> = None;
    let mut off = 12usize;
    while off + 8 <= data.len() {
        let id = &data[off..off + 4];
        let size = u32::from_le_bytes(data[off + 4..off + 8].try_into().unwrap()) as usize;
        let body = &data[off + 8..(off + 8 + size).min(data.len())];
        match id {
            b"fmt " => {
                let format = u16::from_le_bytes(body[0..2].try_into().unwrap());
                let channels = u16::from_le_bytes(body[2..4].try_into().unwrap());
                let rate = u32::from_le_bytes(body[4..8].try_into().unwrap());
                let bits = u16::from_le_bytes(body[14..16].try_into().unwrap());
                fmt = Some((format, channels, rate, bits));
            }
            b"data" => pcm = Some(body),
            _ => {}
        }
        off += 8 + size + (size % 2);
    }
    let (format, channels, rate, bits) = fmt.ok_or("no fmt chunk")?;
    if format != 1 || bits != 16 || !(1..=2).contains(&channels) {
        return Err(format!(
            "unsupported WAV shape: format {format}, {bits} bits, {channels} channels"
        ));
    }
    let pcm = pcm.ok_or("no data chunk")?;
    let samples = pcm
        .chunks_exact(2)
        .map(|c| i16::from_le_bytes([c[0], c[1]]) as f32 / 32_768.0)
        .collect();
    Ok((channels, rate, samples))
}

/// The cue->clip library: the audio dir's `cue-map.json`
/// (the decoded holdings' map of record) resolved to WAV
/// paths by (namespace, numeric ID). The two
/// underscore-prefixed clips are counted and skipped: no
/// route addresses them, in the original or here (the
/// core's `UNREACHABLE_CLIPS`).
struct ClipLibrary {
    clips: HashMap<(bool, u32), PathBuf>,
    unreachable: usize,
}

impl ClipLibrary {
    fn load(dir: &Path) -> Result<ClipLibrary, String> {
        let text = std::fs::read_to_string(dir.join("cue-map.json"))
            .map_err(|e| format!("read {}: {e}", dir.join("cue-map.json").display()))?;
        let doc = parse_json(&text)?;
        let arr = doc
            .get("clips")
            .and_then(Json::as_arr)
            .ok_or("cue-map.json: no clips array")?;
        let mut clips = HashMap::new();
        let mut unreachable = 0usize;
        for entry in arr {
            let ns = entry.get("namespace").and_then(Json::as_str).unwrap_or("");
            let name = entry.get("name").and_then(Json::as_str).unwrap_or("");
            let Some(id) = entry.get("id").and_then(Json::as_int) else {
                continue;
            };
            let Some(wav) = entry.get("wav").and_then(Json::as_str) else {
                continue;
            };
            if name.starts_with('_') {
                unreachable += 1;
                continue;
            }
            clips.insert((ns == "bgm", id as u32), dir.join(wav));
        }
        Ok(ClipLibrary { clips, unreachable })
    }

    fn get(&self, bgm: bool, id: u32) -> Option<&Path> {
        self.clips.get(&(bgm, id)).map(PathBuf::as_path)
    }
}

/// The mixer slot a cue's channel sounds on. System SE
/// rides the SE pool (the original round-robins it over
/// its own sources; the pool is the same behaviour class).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Slot {
    Bgm,
    VoiceOneShot,
    VoiceLoop,
    SeLoop,
    SePool,
}

fn slot_for(channel: Channel) -> (Slot, bool) {
    match channel {
        Channel::Bgm => (Slot::Bgm, true),
        Channel::VoiceOneShot => (Slot::VoiceOneShot, false),
        Channel::VoiceLoop => (Slot::VoiceLoop, false),
        Channel::SeLoop => (Slot::SeLoop, false),
        Channel::SeOneShot | Channel::SystemSe => (Slot::SePool, false),
    }
}

/// Playback commands handed to the output callback. The
/// player's thread owns cue policy; the callback owns only
/// mixing.
enum AudioCmd {
    Play {
        slot: Slot,
        src: std::sync::Arc<SampleBuf>,
        looped: bool,
        gain: f32,
        start_frame: f64,
    },
    Stop {
        slot: Slot,
    },
}

/// One sounding source in the mixer.
struct Source {
    src: std::sync::Arc<SampleBuf>,
    phase: f64,
    looped: bool,
    gain: f32,
}

struct Mixer {
    bgm: Option<Source>,
    voice: Option<Source>,
    voice_loop: Option<Source>,
    se_loop: Option<Source>,
    se_pool: Vec<Source>,
}

impl Mixer {
    fn new() -> Mixer {
        Mixer {
            bgm: None,
            voice: None,
            voice_loop: None,
            se_loop: None,
            se_pool: Vec::new(),
        }
    }

    /// Pull one source frame at its phase, advancing by the
    /// source/device rate ratio. Mono duplicates to both
    /// ears. A phase past the end wraps to the start (the
    /// caller decides whether a source may wrap: looping is
    /// source-level, never clip loop points — S6 census §5).
    fn pull(src: &SampleBuf, phase: &mut f64, ratio: f64, out: &mut [f32; 2]) {
        let frames = src.samples.len() / src.channels as usize;
        if frames == 0 {
            return;
        }
        let mut idx = *phase as usize;
        if idx >= frames {
            idx = 0;
            *phase = 0.0;
        }
        if src.channels == 1 {
            let v = src.samples[idx];
            out[0] += v;
            out[1] += v;
        } else {
            out[0] += src.samples[idx * 2];
            out[1] += src.samples[idx * 2 + 1];
        }
        *phase += ratio;
    }

    fn mix_slot(slot: &mut Option<Source>, rate: u32, mix: &mut [f32; 2]) {
        let mut done = false;
        if let Some(source) = slot.as_mut() {
            let ratio = source.src.rate as f64 / rate as f64;
            let mut v = [0.0f32; 2];
            let frames = source.src.samples.len() / source.src.channels as usize;
            if !source.looped && source.phase as usize >= frames {
                done = true;
            } else {
                Self::pull(&source.src, &mut source.phase, ratio, &mut v);
                mix[0] += v[0] * source.gain;
                mix[1] += v[1] * source.gain;
            }
        }
        if done {
            *slot = None;
        }
    }

    fn render(&mut self, cmds: &mut Vec<AudioCmd>, out: &mut [f32], channels: u16, rate: u32) {
        for cmd in cmds.drain(..) {
            match cmd {
                AudioCmd::Play {
                    slot,
                    src,
                    looped,
                    gain,
                    start_frame,
                } => {
                    let source = Source {
                        src,
                        phase: start_frame,
                        looped,
                        gain,
                    };
                    match slot {
                        Slot::Bgm => self.bgm = Some(source),
                        Slot::VoiceOneShot => self.voice = Some(source),
                        Slot::VoiceLoop => self.voice_loop = Some(source),
                        Slot::SeLoop => self.se_loop = Some(source),
                        Slot::SePool => {
                            if self.se_pool.len() < 16 {
                                self.se_pool.push(source);
                            }
                        }
                    }
                }
                AudioCmd::Stop { slot } => match slot {
                    Slot::Bgm => self.bgm = None,
                    Slot::VoiceOneShot => self.voice = None,
                    Slot::VoiceLoop => self.voice_loop = None,
                    Slot::SeLoop => self.se_loop = None,
                    Slot::SePool => self.se_pool.clear(),
                },
            }
        }
        let frames = out.len() / channels as usize;
        for i in 0..frames {
            let mut mix = [0.0f32; 2];
            Self::mix_slot(&mut self.bgm, rate, &mut mix);
            Self::mix_slot(&mut self.voice, rate, &mut mix);
            Self::mix_slot(&mut self.voice_loop, rate, &mut mix);
            Self::mix_slot(&mut self.se_loop, rate, &mut mix);
            self.se_pool.retain_mut(|source| {
                let ratio = source.src.rate as f64 / rate as f64;
                let frames = source.src.samples.len() / source.src.channels as usize;
                if source.phase as usize >= frames {
                    return false;
                }
                let mut v = [0.0f32; 2];
                Self::pull(&source.src, &mut source.phase, ratio, &mut v);
                mix[0] += v[0] * source.gain;
                mix[1] += v[1] * source.gain;
                true
            });
            for c in 0..channels as usize {
                let v = if channels == 1 {
                    (mix[0] + mix[1]) * 0.5
                } else {
                    mix[c.min(1)]
                };
                out[i * channels as usize + c] = v.clamp(-1.0, 1.0);
            }
        }
    }
}

/// The sounded backend: cue stream in, device output out,
/// over cpal with the native PipeWire host (the estate's
/// landed playback substrate — torogao-succubus's player).
/// Absent an audio dir or a device, cues are logged only
/// and the reason is in `status_line`.
/// The live device stream's handle. Without the
/// `device-audio` feature (the Android shell, which
/// includes this file whole but is not rebuilt against
/// cpal - Lane C residual) the handle is a unit
/// placeholder and the backend stays in its logged-only
/// degradation, exactly as when no device is present.
#[cfg(feature = "device-audio")]
type DeviceStream = cpal::Stream;
#[cfg(not(feature = "device-audio"))]
type DeviceStream = ();

struct SoundBackend {
    library: Option<ClipLibrary>,
    cache: HashMap<(bool, u32), Option<std::sync::Arc<SampleBuf>>>,
    cmds: std::sync::Arc<std::sync::Mutex<Vec<AudioCmd>>>,
    _stream: Option<DeviceStream>,
    device_ok: bool,
    status: String,
    warned: std::collections::HashSet<String>,
}

impl SoundBackend {
    fn new(dir: Option<PathBuf>) -> SoundBackend {
        #[cfg(feature = "device-audio")]
        use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
        let mut status: String;
        let library = match &dir {
            None => {
                status =
                    "modelled only: MAJI_IKI_AUDIO_DIR unset; cues logged, not sounded".to_string();
                None
            }
            Some(dir) => match ClipLibrary::load(dir) {
                Ok(lib) => {
                    status = format!(
                        "{} clips mapped from {} (+{} accounted-unreachable)",
                        lib.clips.len(),
                        dir.display(),
                        lib.unreachable
                    );
                    Some(lib)
                }
                Err(e) => {
                    status = format!("cue map unavailable ({e}); cues logged, not sounded");
                    None
                }
            },
        };
        let cmds: std::sync::Arc<std::sync::Mutex<Vec<AudioCmd>>> =
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let mut stream: Option<DeviceStream> = None;
        let mut device_ok = false;
        #[cfg(feature = "device-audio")]
        match cpal::default_host().default_output_device() {
            Some(device) => match device.default_output_config() {
                Ok(config) => {
                    let channels = config.channels();
                    let rate = config.sample_rate();
                    let format = config.sample_format();
                    let stream_config: cpal::StreamConfig = config.into();
                    let mixer = std::sync::Arc::new(std::sync::Mutex::new(Mixer::new()));
                    let built = match format {
                        cpal::SampleFormat::F32 => {
                            let cmds_cb = cmds.clone();
                            device.build_output_stream(
                                stream_config,
                                move |out: &mut [f32], _: &cpal::OutputCallbackInfo| {
                                    let mut pending = cmds_cb.lock().unwrap();
                                    let mut m = mixer.lock().unwrap();
                                    m.render(&mut pending, out, channels, rate);
                                },
                                |e| eprintln!("maji-iki-play: audio stream error: {e}"),
                                None,
                            )
                        }
                        cpal::SampleFormat::I16 => {
                            let cmds_cb = cmds.clone();
                            let mut scratch: Vec<f32> = Vec::new();
                            device.build_output_stream(
                                stream_config,
                                move |out: &mut [i16], _: &cpal::OutputCallbackInfo| {
                                    scratch.clear();
                                    scratch.resize(out.len(), 0.0);
                                    let mut pending = cmds_cb.lock().unwrap();
                                    let mut m = mixer.lock().unwrap();
                                    m.render(&mut pending, &mut scratch, channels, rate);
                                    for (o, v) in out.iter_mut().zip(scratch.iter()) {
                                        *o = (v.clamp(-1.0, 1.0) * 32_767.0) as i16;
                                    }
                                },
                                |e| eprintln!("maji-iki-play: audio stream error: {e}"),
                                None,
                            )
                        }
                        other => {
                            eprintln!(
                                "maji-iki-play: unsupported device sample format {other:?}; cues logged, not sounded"
                            );
                            Err(cpal::Error::new(cpal::ErrorKind::UnsupportedConfig))
                        }
                    };
                    match built {
                        Ok(s) => match s.play() {
                            Ok(()) => {
                                device_ok = true;
                                stream = Some(s);
                            }
                            Err(e) => {
                                status = format!("{status}; stream start failed ({e})");
                            }
                        },
                        Err(e) => {
                            if format == cpal::SampleFormat::F32
                                || format == cpal::SampleFormat::I16
                            {
                                status = format!("{status}; output stream unavailable ({e})");
                            }
                        }
                    }
                }
                Err(e) => {
                    status = format!("{status}; no output config ({e})");
                }
            },
            None => {
                status = format!("{status}; no output device in this session");
            }
        }
        #[cfg(not(feature = "device-audio"))]
        {
            stream = None;
            device_ok = false;
            status = format!("{status}; no device backend in this build; cues logged, not sounded");
        }
        if device_ok {
            status = format!("{status}; device live");
        } else if library.is_some() {
            status = format!("{status}; cues logged, not sounded");
        }
        SoundBackend {
            library,
            cache: HashMap::new(),
            cmds,
            _stream: stream,
            device_ok,
            status,
            warned: std::collections::HashSet::new(),
        }
    }

    fn status_line(&self) -> &str {
        &self.status
    }

    fn warn_once(&mut self, msg: String) {
        if self.warned.insert(msg.clone()) {
            eprintln!("maji-iki-play: {msg}");
        }
    }

    fn load(&mut self, bgm: bool, id: u32) -> Option<std::sync::Arc<SampleBuf>> {
        if let Some(cached) = self.cache.get(&(bgm, id)) {
            return cached.clone();
        }
        let path = self
            .library
            .as_ref()
            .and_then(|lib| lib.get(bgm, id).map(Path::to_path_buf));
        let loaded = path.and_then(|path| match read_wav(&path) {
            Ok((channels, rate, samples)) => Some(std::sync::Arc::new(SampleBuf {
                channels,
                rate,
                samples,
            })),
            Err(e) => {
                self.warn_once(format!("audio load failed: {e}"));
                None
            }
        });
        if loaded.is_none() && self.library.is_some() {
            self.warn_once(format!(
                "audio clip {} {id:05} not in the cue map; cue logged, not sounded",
                if bgm { "BGM" } else { "SE" }
            ));
        }
        self.cache.insert((bgm, id), loaded.clone());
        loaded
    }

    fn push(&self, cmd: AudioCmd) {
        self.cmds.lock().unwrap().push(cmd);
    }

    /// Sound one drained cue batch, in resolution order.
    /// A cue with no device or no clip map is a log-only
    /// cue (the caller logs every cue regardless).
    fn drain(&mut self, cues: &[AudioCue]) {
        if !self.device_ok || self.library.is_none() {
            return;
        }
        for cue in cues {
            match *cue {
                AudioCue::Play {
                    channel,
                    clip_id,
                    looped,
                    volume_milli,
                    start_offset_milli,
                } => {
                    let (slot, bgm) = slot_for(channel);
                    if let Some(src) = self.load(bgm, clip_id) {
                        let start_frame = start_offset_milli as f64 / 1000.0 * src.rate as f64;
                        self.push(AudioCmd::Play {
                            slot,
                            src,
                            looped,
                            gain: volume_milli as f32 / 1000.0,
                            start_frame,
                        });
                    }
                }
                AudioCue::Stop { channel } => {
                    let (slot, _) = slot_for(channel);
                    self.push(AudioCmd::Stop { slot });
                }
                AudioCue::NoOp => {}
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Startup
// ---------------------------------------------------------------------------

fn env_dir(name: &str) -> Result<PathBuf, String> {
    std::env::var(name)
        .map(PathBuf::from)
        .map_err(|_| format!("{name} is unset (the data dir of record is required)"))
}

fn load_pose_pack(s1_dir: &Path, bounds_dir: &Path, id: u32) -> Result<PosePack, String> {
    let pose_text = std::fs::read_to_string(s1_dir.join(format!("pose-{id}.json")))
        .map_err(|e| format!("read pose {id}: {e}"))?;
    let reactions_text = std::fs::read_to_string(s1_dir.join(format!("reactions-{id}.json")))
        .map_err(|e| format!("read reactions {id}: {e}"))?;
    let pose = Pose::from_json(&pose_text, Some(&reactions_text))?;
    let bindings = parse_bindings(&pose_text)?;
    let geometry = parse_mesh_geometry(&pose_text)?;
    // Stage bounds come from the folded geometry when the
    // freeze carries it. The mesh-bounds sidecar is consulted
    // only for a pose whose freeze carries no geometry at all
    // (a pre-amendment freeze), and its use is named in the
    // log; a present-but-unparseable sidecar is an error,
    // never a silent degrade.
    let bounds = if geometry.is_empty() {
        let sidecar =
            match std::fs::read_to_string(bounds_dir.join(format!("pose-{id}-mesh-bounds.json"))) {
                Ok(text) => parse_mesh_bounds(&text)
                    .map_err(|e| format!("parse mesh bounds for pose {id}: {e}"))?,
                Err(_) => HashMap::new(),
            };
        if !sidecar.is_empty() {
            println!(
                "maji-iki-play: pose {id}: no mesh geometry in the freeze; \
                 mesh-bounds sidecar fallback in use ({} entries)",
                sidecar.len()
            );
        }
        sidecar
    } else {
        println!(
            "maji-iki-play: pose {id}: {} mesh-geometry parts from the freeze",
            geometry.len()
        );
        geometry
            .iter()
            .map(|(part_id, g)| (*part_id, geometry_bounds(g)))
            .collect()
    };
    Ok(PosePack {
        id,
        pose,
        bindings,
        geometry,
        bounds,
    })
}

fn run() -> Result<(), String> {
    let csv_dir = env_dir("MAJI_IKI_CSV_DIR")?;
    let s1_dir = env_dir("MAJI_IKI_S1_DIR")?;
    let tex_dir = std::env::var("MAJI_IKI_TEX_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from(DEFAULT_TEX_DIR));
    let lang = match std::env::var("MAJI_IKI_LANG").as_deref() {
        Ok("ja") => Lang::Ja,
        Ok("zh") => Lang::Zh,
        Ok("en") | Err(_) => Lang::En,
        Ok(other) => return Err(format!("MAJI_IKI_LANG={other}: expected en|ja|zh")),
    };

    let tables: Tables = load_tables(&csv_dir).map_err(|e| format!("load tables: {e:?}"))?;
    if tables.adv.is_empty() || tables.sadv.is_empty() {
        return Err("tables carry no ADV/SADV rows".to_string());
    }
    let adv_lines = adv_scene(&tables, lang, &tables.adv[0].id.clone());
    let class_lines = sadv_scene(&tables, lang, &tables.sadv[0].id.clone());
    if adv_lines.is_empty() || class_lines.is_empty() {
        return Err("ADV/classroom scripts are empty in the chosen language".to_string());
    }
    let profiles = bind_characters(&tables).map_err(|e| format!("bind characters: {e}"))?;
    if profiles.len() < 2 {
        return Err("fewer than two character profiles bound".to_string());
    }
    // The mesh-bounds sidecars live OUTSIDE the S1 dir:
    // the core's prove gate censuses that dir as a frozen
    // asset registry, so a new file in it fails the census.
    // Since the mesh-geometry amendment the geometry ships
    // inside the freeze itself; the sidecar remains only as
    // the fallback for a pre-amendment freeze.
    // MAJI_IKI_BOUNDS_DIR names the sidecar home; the
    // default is the `mesh-bounds` sibling of the S1 dir.
    let bounds_dir = std::env::var("MAJI_IKI_BOUNDS_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| s1_dir.join("..").join("mesh-bounds"));
    let mut poses = Vec::new();
    for id in POSE_IDS {
        poses.push(load_pose_pack(&s1_dir, &bounds_dir, id)?);
    }
    let store = TextureStore::load(&tex_dir);
    // Rows 7/9/5 consumption (Lane D): the sprite records,
    // the full mesh catalog, and the recovered scene graphs
    // load at startup; failures are logged by name and the
    // player falls back to the name path, never silently.
    let sprite_dir = std::env::var("MAJI_IKI_SPRITE_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| tex_dir.clone());
    let sprites = match SpriteCatalog::load(&sprite_dir) {
        Ok(cat) => {
            println!(
                "maji-iki-play: sprite records: {} loaded from {}",
                cat.len(),
                sprite_dir.display()
            );
            Some(cat)
        }
        Err(e) => {
            eprintln!("maji-iki-play: sprite records unavailable: {e}");
            None
        }
    };
    let mesh_dir = std::env::var("MAJI_IKI_MESH_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| {
            sprite_dir
                .parent()
                .map(|p| p.join("meshes-0551"))
                .unwrap_or_else(|| PathBuf::from("meshes-0551"))
        });
    let mut scene_mesh_refs: Vec<i64> = Vec::new();
    for payload in ["payloads-resources", "payloads-sharedassets0"] {
        match SceneGraph::load(&sprite_dir.join(payload)) {
            Ok(graph) => {
                scene_mesh_refs.extend(graph.mesh_refs());
                println!(
                    "maji-iki-play: scene graph {payload}: {} nodes, {} mesh refs",
                    graph.len(),
                    graph.mesh_refs().len()
                );
            }
            Err(e) => eprintln!("maji-iki-play: scene graph {payload}: {e}"),
        }
    }
    if let Ok(scene_dir) = std::env::var("MAJI_IKI_SCENE_DIR") {
        match SceneGraph::load(&PathBuf::from(&scene_dir)) {
            Ok(graph) => {
                let roots: Vec<&str> = graph.roots().iter().map(|n| n.name.as_str()).collect();
                scene_mesh_refs.extend(graph.mesh_refs());
                println!(
                    "maji-iki-play: level0 scene: {} nodes, roots {roots:?}, {} mesh refs",
                    graph.len(),
                    graph.mesh_refs().len()
                );
            }
            Err(e) => eprintln!("maji-iki-play: level0 scene: {e}"),
        }
    }
    match MeshCatalog::load(&mesh_dir) {
        Ok(catalog) => {
            scene_mesh_refs.sort_unstable();
            scene_mesh_refs.dedup();
            let resolved = catalog.referenced(&scene_mesh_refs).len();
            println!(
                "maji-iki-play: mesh catalog: {} meshes from {}; scene-referenced {resolved}/{}",
                catalog.len(),
                mesh_dir.display(),
                scene_mesh_refs.len()
            );
        }
        Err(e) => eprintln!("maji-iki-play: mesh catalog unavailable: {e}"),
    }
    let (text, font_name) = match Text::load() {
        Some((t, path)) => (Some(t), path),
        None => (None, "none (text layer off)"),
    };
    println!(
        "maji-iki-play: csv={} s1={} tex={} ({} textures, {} stem collisions) lang={lang:?} font={font_name}",
        csv_dir.display(),
        s1_dir.display(),
        tex_dir.display(),
        store.len(),
        store.collisions,
    );

    // The campaign save slot (campaign cure): written
    // through the core save system; Title offers Continue
    // when a readable slot exists.
    let save_dir = std::env::var("MAJI_IKI_SAVE_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| csv_dir.join("..").join("save"));
    let save_found = Campaign::save_exists(&save_dir);
    println!(
        "maji-iki-play: campaign save slot {} ({})",
        save_dir.display(),
        if save_found { "save found" } else { "no save" }
    );

    let mut player = Player {
        engine: PresentationEngine::new(adv_lines, class_lines),
        profiles,
        poses,
        session: Session::new(CampaignCore::new(tables.clone())),
        tables,
        lang,
        save_dir,
        save_found,
        force_new_game: false,
        campaign_started: false,
        battle: None,
        home_sel: 0,
        pose_idx: 0,
        sex_started: false,
        boy_idx: 0,
        track_idx: 0,
        reaction_idx: 0,
        view: None,
        adv_still_started: false,
        line_present: false,
        last_phase: Phase::Title,
        last_still: None,
        held_still: None,
        still_warned: None,
        last_parts_len: 0,
        view_parts_len: 0,
        fx_phase: None,
        fx_renders: 0,
        ticks: 0,
        status: String::new(),
        cue_outbox: Vec::new(),
    };
    player.act(Step::PlayBgm("00074".to_string()));

    let audio = SoundBackend::new(std::env::var("MAJI_IKI_AUDIO_DIR").ok().map(PathBuf::from));
    println!("maji-iki-play: audio: {}", audio.status_line());

    let event_loop = build_event_loop()?;
    let mut app = App {
        player,
        audio,
        store,
        sprites,
        text,
        window: None,
        context: None,
        surface: None,
        fb: Fb::new(CANVAS_W, CANVAS_H),
        last_tick: Instant::now(),
    };
    event_loop
        .run_app(&mut app)
        .map_err(|e| format!("event loop run: {e}"))?;
    Ok(())
}

/// Event-loop construction. Desktop is exactly the stock
/// `EventLoop::new()`. Android (the torogao-maji-iki-android
/// shell crate's port) must hand winit the `AndroidApp` the
/// android-activity runtime gave `android_main`; the shell
/// stashes it in `MAJI_ANDROID_APP` and enters through
/// `android_run`. Both Android items are cfg-gated out of
/// every desktop build.
#[cfg(not(target_os = "android"))]
fn build_event_loop() -> Result<EventLoop<()>, String> {
    EventLoop::new().map_err(|e| format!("event loop: {e}"))
}

#[cfg(target_os = "android")]
fn build_event_loop() -> Result<EventLoop<()>, String> {
    use winit::platform::android::EventLoopBuilderExtAndroid;
    let app = MAJI_ANDROID_APP
        .lock()
        .map_err(|_| "android app slot poisoned".to_string())?
        .take()
        .ok_or("android_main did not stash an AndroidApp")?;
    EventLoop::builder()
        .with_android_app(app)
        .build()
        .map_err(|e| format!("event loop: {e}"))
}

/// The AndroidApp slot the hosting shell crate fills before
/// calling `android_run` (see build_event_loop).
#[cfg(target_os = "android")]
pub static MAJI_ANDROID_APP: std::sync::Mutex<
    Option<winit::platform::android::activity::AndroidApp>,
> = std::sync::Mutex::new(None);

/// Entry for the Android shell crate: identical to `main`
/// minus the process exit (the activity owns the process).
#[cfg(target_os = "android")]
pub fn android_run() -> Result<(), String> {
    run()
}

fn main() {
    match run() {
        Ok(()) => {}
        Err(e) => {
            eprintln!("maji-iki-play: {e}");
            std::process::exit(2);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn still_display_holds_previous_on_missing_texture() {
        let mut held = None;
        let mut warned = None;
        // A resolving frame displays itself and becomes held.
        let (d, w) = still_display("EroSurv_2_1", true, &mut held, &mut warned);
        assert_eq!(d.as_deref(), Some("EroSurv_2_1"));
        assert!(!w);
        // The missing page (EroSurv_2_2: shipped by neither
        // original, requested by no shipped FADV row) holds
        // the previous still and warns exactly once.
        let (d, w) = still_display("EroSurv_2_2", false, &mut held, &mut warned);
        assert_eq!(d.as_deref(), Some("EroSurv_2_1"));
        assert!(w);
        let (d, w) = still_display("EroSurv_2_2", false, &mut held, &mut warned);
        assert_eq!(d.as_deref(), Some("EroSurv_2_1"));
        assert!(!w);
        // A later resolving frame replaces the held still.
        let (d, w) = still_display("EroSurv_2_3", true, &mut held, &mut warned);
        assert_eq!(d.as_deref(), Some("EroSurv_2_3"));
        assert!(!w);
    }

    #[test]
    fn still_display_missing_first_still_displays_nothing_but_warns() {
        let mut held = None;
        let mut warned = None;
        let (d, w) = still_display("EroSurv_2_2", false, &mut held, &mut warned);
        assert_eq!(d, None);
        assert!(w);
    }

    #[test]
    fn drop_droplet_rasterises_and_scales() {
        // The B-12 DropSeishi droplet: drawn pixels form a
        // bounded droplet, and the source's 1.49x gate scale
        // draws measurably more than the 0.3 entry scale.
        let mut small = Fb::new(64, 64);
        draw_drop(&mut small, 32, 4, 300);
        let n_small = small.buf.iter().filter(|&&px| px != 0).count();
        let mut big = Fb::new(64, 64);
        draw_drop(&mut big, 32, 4, 1490);
        let n_big = big.buf.iter().filter(|&&px| px != 0).count();
        assert!(n_small > 10, "droplet at entry scale: {n_small} px");
        assert!(
            n_big > n_small * 3,
            "droplet grows with scale: {n_small} -> {n_big}"
        );
        // Twin renders are byte-identical.
        let mut twin = Fb::new(64, 64);
        draw_drop(&mut twin, 32, 4, 1490);
        assert_eq!(twin.buf, big.buf);
    }

    #[test]
    fn cover_fit_covers_and_crops() {
        // A square texture into a wide window crops top/bottom.
        let (src, dst) = cover_fit(100, 100, 1280, 720);
        assert_eq!(dst, (0.0, 0.0, 1280.0, 720.0));
        assert!((src.2 - 100.0).abs() < 0.01, "full width used: {src:?}");
        assert!(src.3 < 100.0, "height cropped: {src:?}");
    }

    #[test]
    fn bindings_parse_windows_and_skip_the_meshless_part() {
        let doc = r#"{
          "format": "sprite-part/1", "kind": "pose",
          "part_bindings": { "parts": [
            { "part_id": 2, "name": "Face",
              "mesh": { "uv_window": { "u": [0.25, 0.5], "v": [0.75, 1.0] } },
              "texture": { "name": "EroSurv07_1" } },
            { "part_id": 0, "name": "offset-pseudo-part" }
          ] }
        }"#;
        let bindings = parse_bindings(doc).unwrap();
        assert_eq!(bindings.len(), 1);
        let face = &bindings[&2];
        assert_eq!(face.u, [0.25, 0.5]);
        assert_eq!(face.v, [0.75, 1.0]);
        assert_eq!(face.texture, "EroSurv07_1");
    }

    #[test]
    fn texture_resolution_prefers_exact_then_unique_suffixed() {
        let mut store = TextureStore {
            map: HashMap::new(),
            collisions: 0,
        };
        let slot = |path: &str, px: [u8; 4]| TextureSlot {
            path: PathBuf::from(path),
            tex: Some(Texture {
                w: 1,
                h: 1,
                px: px.to_vec(),
            }),
        };
        store.map.insert(
            "EroSurv07_1_47".to_string(),
            slot(
                "payloads/textures/sharedassets0.assets/x.png",
                [0, 0, 0, 255],
            ),
        );
        assert!(store.get("EroSurv07_1").is_some(), "unique suffix resolves");
        assert!(store.get("EroSurv07_2").is_none(), "absent stays absent");
        // The same texture extracted again in the resources
        // payload: the sharedassets0 copy (path id 47) still
        // wins over the resources copy (path id 573).
        store.map.insert(
            "EroSurv07_1_573".to_string(),
            slot("payloads/textures/resources.assets/y.png", [7, 7, 7, 255]),
        );
        assert_eq!(
            store.get("EroSurv07_1").unwrap().px[0],
            0,
            "sharedassets0 payload wins over resources"
        );
        let tex2 = Texture {
            w: 1,
            h: 1,
            px: vec![9, 9, 9, 255],
        };
        store.map.insert(
            "EroSurv07_1".to_string(),
            TextureSlot {
                path: PathBuf::from("exact.png"),
                tex: Some(tex2),
            },
        );
        assert_eq!(
            store.get("EroSurv07_1").unwrap().px[0],
            9,
            "exact name wins over the suffixed file"
        );
    }

    #[test]
    fn mesh_bounds_parse_entries_and_skip_bad_ones() {
        let doc = r#"{
          "format": "maji-iki-mesh-bounds/1", "pose": 8602,
          "parts": {
            "2": { "min": [-0.09, -0.06], "max": [0.09, 0.07], "mesh": "obj1_69.obj" },
            "x": { "min": [0.0, 0.0], "max": [1.0, 1.0] },
            "7": { "min": [0.0, 0.0] }
          }
        }"#;
        let bounds = parse_mesh_bounds(doc).unwrap();
        assert_eq!(bounds.len(), 1);
        let face = bounds[&2];
        assert_eq!(face.min, [-0.09, -0.06]);
        assert_eq!(face.max, [0.09, 0.07]);
    }

    #[test]
    fn mesh_geometry_parse_reads_the_folded_block() {
        let doc = r#"{
          "part_bindings": { "parts": [
            { "part_id": 2, "name": "Face", "mesh": {
                "uv_window": { "u": [0.25, 0.5], "v": [0.75, 1.0] },
                "geometry": {
                  "format": "sprite-part-mesh/1",
                  "source": "obj1_69.obj",
                  "vertices": [[-0.09, -0.06], [0.09, -0.06], [0.0, 0.07]],
                  "uvs": [[0.25, 0.75], [0.5, 0.75], [0.375, 1.0]],
                  "triangles": [[0, 1, 2]]
                } },
              "texture": { "name": "EroSurv07_1" } },
            { "part_id": 0, "name": "offset-pseudo-part" }
          ] }
        }"#;
        let geometry = parse_mesh_geometry(doc).unwrap();
        assert_eq!(geometry.len(), 1);
        let face = &geometry[&2];
        assert_eq!(face.vertices.len(), 3);
        assert_eq!(face.triangles, [[0, 1, 2]]);
        let bounds = geometry_bounds(face);
        assert_eq!(bounds.min, [-0.09, -0.06]);
        assert_eq!(bounds.max, [0.09, 0.07]);
    }

    #[test]
    fn mesh_geometry_parse_refuses_unknown_format_by_name() {
        let doc = r#"{
          "part_bindings": { "parts": [
            { "part_id": 2, "mesh": { "geometry": {
                "format": "sprite-part-mesh/99",
                "vertices": [[0.0, 0.0]], "uvs": [[0.0, 0.0]], "triangles": []
            } } }
          ] }
        }"#;
        let err = parse_mesh_geometry(doc).unwrap_err();
        assert!(
            err.contains("sprite-part-mesh/99"),
            "the refusal names the format it met: {err}"
        );
    }

    #[test]
    fn mesh_geometry_parse_refuses_malformed_blocks() {
        // Vertex/UV count mismatch.
        let doc = r#"{
          "part_bindings": { "parts": [
            { "part_id": 2, "mesh": { "geometry": {
                "format": "sprite-part-mesh/1",
                "vertices": [[0.0, 0.0], [1.0, 0.0]],
                "uvs": [[0.0, 0.0]],
                "triangles": []
            } } }
          ] }
        }"#;
        assert!(parse_mesh_geometry(doc).is_err());
        // Triangle index past the vertex count.
        let doc = r#"{
          "part_bindings": { "parts": [
            { "part_id": 2, "mesh": { "geometry": {
                "format": "sprite-part-mesh/1",
                "vertices": [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]],
                "uvs": [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]],
                "triangles": [[0, 1, 3]]
            } } }
          ] }
        }"#;
        assert!(parse_mesh_geometry(doc).is_err());
    }

    #[test]
    fn mesh_geometry_rasterises_the_mesh_not_its_aabb() {
        // One right triangle over the AABB [0,2]x[0,2]: the
        // quad path would fill the whole AABB; the mesh path
        // must leave the AABB's empty corner untouched.
        let tex = Texture {
            w: 4,
            h: 4,
            px: [200, 30, 30, 255].repeat(16),
        };
        let binding = PartBinding {
            u: [0.0, 1.0],
            v: [0.0, 1.0],
            texture: String::new(),
        };
        let geometry = MeshGeometry {
            vertices: vec![[0.0, 0.0], [2.0, 0.0], [0.0, 2.0]],
            uvs: vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]],
            triangles: vec![[0, 1, 2]],
        };
        let composed = ComposedPart {
            pos_milli: [0, 0, 0],
            euler_millirad: [0, 0, 0],
            scale_milli_pct: [100_000, 100_000, 100_000],
            uv_cell: None,
        };
        let view = View {
            cx: 1.0,
            cy: 1.0,
            scale: 10.0,
            rect_cx: 50.0,
            rect_cy: 50.0,
        };
        let mut fb = Fb::new(100, 100);
        draw_part(
            &mut fb,
            &PartDraw {
                tex: &tex,
                binding: &binding,
                bounds: Some(&geometry_bounds(&geometry)),
                geometry: Some(&geometry),
                composed: &composed,
                flip: false,
                cell_px: (64.0, 64.0),
            },
            &view,
        );
        // World (0.5, 0.5) is inside the triangle -> screen
        // (45, 55) carries the texture colour.
        assert_eq!(fb.buf[55 * 100 + 45], pack(200, 30, 30));
        // World (1.8, 1.8) is inside the AABB but outside
        // every triangle -> screen (58, 42) stays background.
        assert_eq!(fb.buf[42 * 100 + 58], 0);
    }

    #[test]
    fn blend_over_respects_alpha() {
        assert_eq!(
            blend_over(pack(10, 20, 30), [200, 100, 50, 0]),
            pack(10, 20, 30)
        );
        assert_eq!(
            blend_over(pack(10, 20, 30), [200, 100, 50, 255]),
            pack(200, 100, 50)
        );
        let mid = blend_over(pack(0, 0, 0), [255, 255, 255, 128]);
        assert_eq!(mid, pack(128, 128, 128));
    }

    #[test]
    fn euler_rotate_zero_xy_is_plain_z_rotation() {
        for (lx, ly, ez) in [(1.0, 0.0, 300), (0.3, -1.7, -1200), (-2.0, 2.0, 0)] {
            let (x, y) = euler_rotate([0, 0, ez], lx, ly);
            let t = ez as f64 / 1000.0;
            assert!((x - (lx * t.cos() - ly * t.sin())).abs() < 1e-12);
            assert!((y - (lx * t.sin() + ly * t.cos())).abs() < 1e-12);
        }
    }

    #[test]
    fn euler_rotate_honours_x_and_y_tilts() {
        // 60 degrees about Y: x foreshortens by cos(60) = 0.5.
        let (x, y) = euler_rotate([0, 1047, 0], 2.0, 0.0);
        assert!((x - 1.0).abs() < 0.01, "x {x}");
        assert!(y.abs() < 1e-9);
        // 60 degrees about X: y foreshortens by cos(60) = 0.5.
        let (x, y) = euler_rotate([1047, 0, 0], 0.0, 2.0);
        assert!(x.abs() < 1e-9);
        assert!((y - 1.0).abs() < 0.01, "y {y}");
        // Unrotate inverts rotate on a fully-tilted point.
        let e = [300, -500, 900];
        let (x, y) = euler_rotate(e, 0.7, -1.3);
        let (lx, ly) = euler_unrotate(e, x, y);
        assert!((lx - 0.7).abs() < 1e-9, "lx {lx}");
        assert!((ly + 1.3).abs() < 1e-9, "ly {ly}");
    }

    #[test]
    fn tilted_mesh_rasterises_the_tilted_triangle() {
        // The mesh-fold raster fixture, tilted 60 degrees
        // about Y: the triangle's x-extent halves, so a point
        // inside the untilted triangle but past the tilted
        // extent stays background, and a point inside the
        // tilted triangle draws.
        let tex = Texture {
            w: 4,
            h: 4,
            px: [200, 30, 30, 255].repeat(16),
        };
        let binding = PartBinding {
            u: [0.0, 1.0],
            v: [0.0, 1.0],
            texture: String::new(),
        };
        let geometry = MeshGeometry {
            vertices: vec![[0.0, 0.0], [2.0, 0.0], [0.0, 2.0]],
            uvs: vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]],
            triangles: vec![[0, 1, 2]],
        };
        let view = View {
            cx: 1.0,
            cy: 1.0,
            scale: 10.0,
            rect_cx: 50.0,
            rect_cy: 50.0,
        };
        let draw = |euler: [i64; 3]| {
            let composed = ComposedPart {
                pos_milli: [0, 0, 0],
                euler_millirad: euler,
                scale_milli_pct: [100_000, 100_000, 100_000],
                uv_cell: None,
            };
            let mut fb = Fb::new(100, 100);
            draw_part(
                &mut fb,
                &PartDraw {
                    tex: &tex,
                    binding: &binding,
                    bounds: Some(&geometry_bounds(&geometry)),
                    geometry: Some(&geometry),
                    composed: &composed,
                    flip: false,
                    cell_px: (64.0, 64.0),
                },
                &view,
            );
            fb
        };
        // World (0.5, 0.5) -> screen (45, 55): inside both.
        assert_eq!(draw([0, 1047, 0]).buf[55 * 100 + 45], pack(200, 30, 30));
        // World (1.5, 0.2) -> screen (55, 58): inside the
        // untilted triangle (draws), outside the Y-tilted one
        // (x extent now ends at 1.0; stays background).
        assert_eq!(draw([0, 0, 0]).buf[58 * 100 + 55], pack(200, 30, 30));
        assert_eq!(draw([0, 1047, 0]).buf[58 * 100 + 55], 0);
    }
}
