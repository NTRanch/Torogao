//! Spine stage data — residual R2 of the Delilah closure,
//! discharged 2026-12-21.
//!
//! The title's 18 Spine 4.2.43 skeletons (36 recovered
//! TextAssets: 18 `.skel` binaries + 18 `.atlas` texts) are
//! embedded here as recovered data and parsed at load time by
//! the fleet binary reader
//! (`torogao_spine_pose::read_binary`) into the estate
//! `SkeletonData` model — bones, slots, skins with attachments,
//! IK / transform / path / physics constraints, events, and the
//! full animation timeline set — which the estate pose evaluator
//! and compositor consume directly. The reader refuses any
//! stream it cannot consume exactly, so a successful load is a
//! byte-exact parse of the whole skeleton.
//!
//! The atlases are carried as text next to the skeletons, and
//! (since the 2026-12-24 atlas-texturing build-out) each
//! skeleton's atlas page image is embedded beside them as a
//! PNG recovered from the original's Texture2Ds: the
//! compositor's atlas model binds regions to page UVs and the
//! renderers sample the page, so figures render textured.
//! Region counts are pinned by the
//! tests below (one `bounds:` entry per region in this atlas
//! format). Note the Leg-A census figure of 4,162 "regions"
//! counted atlas text lines under a fallback regex, not
//! regions; the verified region total is 1,769 (see the R2
//! addendum in the title's CLOSURE.md).

use torogao_spine_pose::model::{Animation, SkeletonData};
use torogao_spine_pose::read_binary;

/// One embedded skeleton + its atlas text + its atlas
/// page image (the page PNG recovered from the original's
/// Texture2D of the same name in sharedassets, 2026-12-24 —
/// the texture half of the R2 recovery, landed with atlas
/// texturing).
pub struct SpineAsset {
    pub name: &'static str,
    pub skel: &'static [u8],
    pub atlas: &'static str,
    pub page_png: &'static [u8],
}

macro_rules! asset {
    ($name:literal) => {
        SpineAsset {
            name: $name,
            skel: include_bytes!(concat!("../assets/spine/", $name, ".skel")),
            atlas: include_str!(concat!("../assets/spine/", $name, ".atlas")),
            page_png: include_bytes!(concat!("../assets/spine/", $name, ".png")),
        }
    };
}

/// All 18 recovered skeletons, in census order.
pub static SPINE_ASSETS: [SpineAsset; 18] = [
    asset!("Belladonna"),
    asset!("CG01"),
    asset!("CG02"),
    asset!("CG03"),
    asset!("CG_00_00"),
    asset!("CG_04"),
    asset!("CG_05"),
    asset!("CG_06"),
    asset!("CG_07"),
    asset!("Delilah"),
    asset!("Delilah_Main"),
    asset!("Eliza"),
    asset!("John"),
    asset!("John_Hentai"),
    asset!("Manelle"),
    asset!("OberonVII"),
    asset!("Salome"),
    asset!("Shalumi"),
];

/// Look up an embedded asset by skeleton name.
pub fn asset(name: &str) -> Option<&'static SpineAsset> {
    SPINE_ASSETS.iter().find(|a| a.name == name)
}

/// Parse one skeleton into playable animation data. The parse
/// is exact-consumption: any trailing or missing byte fails.
pub fn load(name: &str) -> Result<SkeletonData, String> {
    let a = asset(name).ok_or_else(|| format!("no spine asset named {name}"))?;
    read_binary(a.skel)
}

/// Parse one skeleton's atlas text into the compositor's
/// atlas model (pages + regions with runtime UV mapping).
pub fn atlas(name: &str) -> Result<torogao_spine_compositor::Atlas, String> {
    let a = asset(name).ok_or_else(|| format!("no spine asset named {name}"))?;
    torogao_spine_compositor::Atlas::parse(a.atlas)
}

/// Decode one skeleton's atlas page image (every recovered
/// atlas here has exactly one page).
pub fn page_image(name: &str) -> Result<torogao_spine_compositor::PageImage, String> {
    let a = asset(name).ok_or_else(|| format!("no spine asset named {name}"))?;
    torogao_spine_compositor::PageImage::decode_png(a.page_png)
}

/// Region count of an atlas text: one `bounds:` line per
/// region in the Spine 4.2 atlas format these files use.
pub fn atlas_region_count(atlas: &str) -> usize {
    atlas.lines().filter(|l| l.starts_with("bounds:")).count()
}

/// Total attachments across all skins (default skin first).
pub fn attachment_count(skel: &SkeletonData) -> usize {
    skel.skins.iter().map(|s| s.attachments.len()).sum()
}

/// Timeline entries of one animation, counted the way the
/// census tooling counts them: per-target bone/slot timelines
/// plus the constraint, deform, sequence, draw-order and event
/// streams.
pub fn timeline_count(anim: &Animation) -> usize {
    anim.bones.values().map(|v| v.len()).sum::<usize>()
        + anim.slots.values().map(|v| v.len()).sum::<usize>()
        + anim.ik.len()
        + anim.transform.len()
        + anim.path.len()
        + anim.physics.len()
        + anim.deform.len()
        + anim.sequences.len()
        + anim.draw_order.len()
        + anim.events.len()
}

/// Total timeline entries across a skeleton's animations.
pub fn total_timelines(skel: &SkeletonData) -> usize {
    skel.animations.iter().map(timeline_count).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// (name, bones, slots, skins, attachments, animations,
    /// atlas regions) — bones from the Leg-A census of record;
    /// the rest from the R2 parse of record (2026-12-21).
    const EXPECTED: [(&str, usize, usize, usize, usize, usize, usize); 18] = [
        ("Belladonna", 116, 45, 1, 53, 5, 52),
        ("CG01", 177, 192, 1, 190, 8, 182),
        ("CG02", 204, 210, 1, 206, 6, 204),
        ("CG03", 239, 196, 1, 194, 9, 188),
        ("CG_00_00", 214, 95, 1, 95, 2, 95),
        ("CG_04", 134, 173, 1, 169, 9, 168),
        ("CG_05", 186, 209, 1, 206, 5, 203),
        ("CG_06", 123, 69, 1, 68, 1, 68),
        ("CG_07", 205, 74, 1, 73, 1, 75),
        ("Delilah", 121, 62, 2, 104, 8, 90),
        ("Delilah_Main", 157, 73, 3, 73, 4, 71),
        ("Eliza", 125, 57, 1, 69, 6, 69),
        ("John", 91, 53, 1, 54, 5, 52),
        ("John_Hentai", 61, 48, 1, 56, 9, 57),
        ("Manelle", 78, 44, 1, 55, 6, 55),
        ("OberonVII", 46, 27, 1, 27, 4, 27),
        ("Salome", 125, 72, 1, 72, 7, 64),
        ("Shalumi", 79, 39, 1, 48, 5, 49),
    ];

    #[test]
    fn all_eighteen_parse_and_reconcile() {
        let mut bones_total = 0usize;
        let mut anims_total = 0usize;
        let mut timelines_total = 0usize;
        let mut regions_total = 0usize;
        for (name, bones, slots, skins, attachments, anims, regions) in EXPECTED {
            let skel = load(name).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert_eq!(skel.version, "4.2.43", "{name} version");
            assert_eq!(skel.bones.len(), bones, "{name} bones");
            assert_eq!(skel.bones[0].name, "root", "{name} first bone");
            assert_eq!(skel.slots.len(), slots, "{name} slots");
            assert_eq!(skel.skins.len(), skins, "{name} skins");
            assert_eq!(skel.skins[0].name, "default", "{name} default skin");
            assert_eq!(attachment_count(&skel), attachments, "{name} attachments");
            assert_eq!(skel.animations.len(), anims, "{name} animations");
            let a = asset(name).expect("asset");
            assert_eq!(atlas_region_count(a.atlas), regions, "{name} regions");
            bones_total += skel.bones.len();
            anims_total += skel.animations.len();
            timelines_total += total_timelines(&skel);
            regions_total += regions;
        }
        // Census reconciliation of record: 2,481 bones across
        // the 18 skeletons; 100 animations; 34,425 timeline
        // entries; 1,769 atlas regions.
        assert_eq!(bones_total, 2481);
        assert_eq!(anims_total, 100);
        assert_eq!(timelines_total, 34425);
        assert_eq!(regions_total, 1769);
    }

    #[test]
    fn delilah_main_idle_is_a_full_loop() {
        let skel = load("Delilah_Main").expect("parse");
        let idle = skel
            .animations
            .iter()
            .find(|a| a.name == "Idle")
            .expect("Idle animation");
        assert!((idle.duration() - 4.666667).abs() < 1e-4);
        // 259 bone timelines, 26 slot timelines, 2 deform
        // timelines — the full cast of the main character's loop.
        assert_eq!(idle.bones.values().map(|v| v.len()).sum::<usize>(), 259);
        assert_eq!(idle.slots.values().map(|v| v.len()).sum::<usize>(), 26);
        assert_eq!(idle.deform.len(), 2);
    }

    #[test]
    fn atlases_parse_pages_match_and_regions_resolve() {
        use torogao_spine_pose::model::Attachment;
        let mut regions_total = 0usize;
        let mut attachments_total = 0usize;
        for a in SPINE_ASSETS.iter() {
            let atlas = atlas(a.name).unwrap_or_else(|e| panic!("{}: {e}", a.name));
            assert_eq!(atlas.pages.len(), 1, "{} pages", a.name);
            // Parsed region count reconciles with the pinned
            // bounds-line census of record.
            assert_eq!(
                atlas.regions.len(),
                atlas_region_count(a.atlas),
                "{} regions",
                a.name
            );
            regions_total += atlas.regions.len();
            // The decoded page image is proportional to the
            // size the atlas declares: nine of the original's
            // pages ship at exactly half scale (2048 against a
            // declared 4096), which normalized UV sampling
            // absorbs — the mapping is by page fraction, not
            // by pixel.
            let img = page_image(a.name).unwrap_or_else(|e| panic!("{}: {e}", a.name));
            assert_eq!(
                img.width * atlas.pages[0].height,
                img.height * atlas.pages[0].width,
                "{} page proportions",
                a.name
            );
            assert!(
                img.width <= atlas.pages[0].width && img.height <= atlas.pages[0].height,
                "{} page larger than declared",
                a.name
            );
            assert_eq!(
                atlas.pages[0].name,
                format!("{}.png", a.name),
                "{} page name",
                a.name
            );
            // Every attachment in every skin resolves to an
            // atlas region by the runtime's rule (path when
            // present, else the skin-entry name) — sequences
            // resolve to their base attachment here; numbered
            // frames are draw-time names.
            let skel = load(a.name).expect("parse");
            for skin in &skel.skins {
                for (slot, _placeholder, att_name, att) in &skin.attachments {
                    let path = match att {
                        Attachment::Region { path, .. }
                        | Attachment::Mesh { path, .. }
                        | Attachment::LinkedMesh { path, .. } => path.clone(),
                        _ => None,
                    };
                    let Some(region_name) = path.or_else(|| Some(att_name.clone())) else {
                        continue;
                    };
                    // Only textured attachment kinds carry a
                    // region; other kinds are skipped by the
                    // path match above returning their path
                    // field only for Region/Mesh/LinkedMesh —
                    // guard by kind:
                    if !matches!(
                        att,
                        Attachment::Region { .. }
                            | Attachment::Mesh { .. }
                            | Attachment::LinkedMesh { .. }
                    ) {
                        continue;
                    }
                    assert!(
                        atlas.find_region(&region_name).is_some(),
                        "{}: attachment {att_name:?} (slot {slot}) has no atlas region {region_name:?}",
                        a.name
                    );
                    attachments_total += 1;
                }
            }
        }
        assert_eq!(regions_total, 1769);
        assert!(attachments_total > 0);
    }

    #[test]
    fn parse_is_deterministic() {
        let a = load("Delilah_Main").expect("parse a");
        let b = load("Delilah_Main").expect("parse b");
        assert_eq!(a.hash, b.hash);
        assert_eq!(a.bones.len(), b.bones.len());
        assert_eq!(total_timelines(&a), total_timelines(&b));
        let names_a: Vec<&str> = a.animations.iter().map(|x| x.name.as_str()).collect();
        let names_b: Vec<&str> = b.animations.iter().map(|x| x.name.as_str()).collect();
        assert_eq!(names_a, names_b);
    }
}
