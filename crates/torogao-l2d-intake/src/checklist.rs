//! The M1 intake-suitability checklist as a scored gate.
//!
//! The image-to-Live2D evaluation's intake checklist — **full body,
//! both eyes open, plain background, arms lowered** — exists because
//! the decomposition that follows assumes all four. This module
//! measures them classically (no model, no network, deterministic):
//! a border-ring background model segments the subject, and each
//! criterion is scored `0..=100` with a named failure when it does
//! not pass. The gate's verdict routes the pipeline: pass, and the
//! illustration goes to part cutting; fail, and it goes to the
//! A-pose redraw leg ([`crate::generate`]) — a failure is a routing
//! decision, never a rejection of the character.
//!
//! The measurements are heuristics over pixels, and the report says
//! so by carrying the measured numbers with every failure. A
//! borderline illustration gets a named, numeric failure a human
//! can overrule; the keeper verdict stays the Owner's either way.
//! Known heuristic limits: the arms check treats head-zone subject
//! mass detached from the head component as a raised arm, so an
//! arm (or a prop, or a detached hair mass) touching the head can
//! evade it and a detached accessory can trip it; and eyes are
//! found as dark clusters, so pale or closed-style eye art can
//! read as not found. Both limits are named in the lane record.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::image::{RgbaImage, channel_distance, luminance};

/// Per-channel distance from the border's modal colour under which
/// a pixel still counts as background.
pub const BACKGROUND_TOLERANCE: u32 = 24;
/// Alpha at or below which a pixel counts as background regardless
/// of colour (transparent canvas margins).
pub const BACKGROUND_ALPHA_MAX: u8 = 16;
/// Minimum border coverage, percent, for the background to be plain.
pub const PLAIN_COVERAGE_MIN_PERCENT: u32 = 97;
/// Minimum subject height as a percent of the frame for full body.
pub const FULL_BODY_SPAN_MIN_PERCENT: u32 = 92;
/// Height of the frame-edge bands (percent of frame height) the
/// subject must reach into at both ends for full body.
pub const EDGE_BAND_PERCENT: u32 = 3;
/// The head zone is the top this percent of the subject's height.
pub const HEAD_ZONE_PERCENT: u32 = 18;
/// Eyes are searched in this vertical span of the head zone.
pub const EYE_BAND_TOP_PERCENT: u32 = 20;
/// See [`EYE_BAND_TOP_PERCENT`].
pub const EYE_BAND_BOTTOM_PERCENT: u32 = 70;
/// Luminance at or below which a pixel counts as eye-dark.
pub const EYE_DARK_LUMINANCE_MAX: u32 = 70;
/// An eye cluster narrower than this percent of the subject width
/// or wider than the max is not an eye candidate.
pub const EYE_WIDTH_MIN_PERCENT: u32 = 1;
/// See [`EYE_WIDTH_MIN_PERCENT`].
pub const EYE_WIDTH_MAX_PERCENT: u32 = 12;
/// Mirror-symmetry tolerance for the eye pair, percent of subject
/// width: the two eyes' distances from the centreline may differ
/// by at most this much.
pub const EYE_MIRROR_TOLERANCE_PERCENT: u32 = 12;
/// An eye cluster shorter than this percent of the head-zone
/// height (and under the pixel floor) reads as a closed eye line.
pub const EYE_OPEN_HEIGHT_MIN_PERCENT: u32 = 3;
/// Pixel floor for the open-eye height test.
pub const EYE_OPEN_HEIGHT_MIN_PX: u32 = 2;
/// Per-side subject mass above the shoulder line that is not
/// connected to the head, as a percent of head-zone subject
/// pixels, at or above which an arm reads as raised. Hair counts
/// only when it hangs detached from the head mass; hair connected
/// to the head is part of the head (see [`check_arms`]).
pub const ARM_RAISED_MASS_MAX_PERCENT: u32 = 8;
/// Connected-component caps for the eye search: components beyond
/// the cap are ignored, so a noisy head zone cannot loop forever.
pub const EYE_COMPONENTS_MAX: usize = 4_096;

/// Which of the four checklist criteria an outcome reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CheckId {
    /// Plain background.
    PlainBackground,
    /// Full body in frame.
    FullBody,
    /// Both eyes open.
    EyesOpen,
    /// Arms lowered.
    ArmsLowered,
}

/// A side of the subject, from the viewer's perspective.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Side {
    /// The viewer's left.
    Left,
    /// The viewer's right.
    Right,
}

/// A named checklist failure, carrying the measured numbers that
/// produced it so a human can judge an overrule.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "failure", rename_all = "kebab-case")]
pub enum CheckFailure {
    /// The border ring is not one plain colour.
    BackgroundNotPlain {
        /// Percent of border pixels matching the modal colour.
        border_coverage_percent: u32,
    },
    /// No subject could be segmented from the background.
    SubjectMissing,
    /// The subject does not span the frame head-to-feet.
    NotFullBody {
        /// Subject height as a percent of frame height.
        span_percent: u32,
        /// Subject reaches the frame's top band.
        touches_top: bool,
        /// Subject reaches the frame's bottom band.
        touches_bottom: bool,
    },
    /// No eye candidate was found on this side.
    EyeNotFound {
        /// The side with no eye.
        side: Side,
    },
    /// The eye on this side is a thin line: present but closed.
    EyeClosed {
        /// The closed eye's side.
        side: Side,
        /// The eye cluster's height in pixels.
        height_px: u32,
    },
    /// Both eyes exist but do not mirror about the centreline.
    EyesAsymmetric {
        /// The mirror offset as a percent of subject width.
        offset_percent: u32,
    },
    /// Subject mass above the shoulder line on this side, not
    /// connected to the head, reads as a raised arm.
    ArmRaised {
        /// The side carrying the mass.
        side: Side,
        /// The mass as a percent of head-zone subject pixels.
        mass_percent: u32,
    },
}

/// One criterion's outcome.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CheckOutcome {
    /// The criterion.
    pub id: CheckId,
    /// Score, `0..=100`.
    pub score_percent: u32,
    /// Whether the criterion passed.
    pub passed: bool,
    /// The named failure, when it did not pass.
    pub failure: Option<CheckFailure>,
}

/// The subject's bounding box, in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bbox {
    /// Left edge (inclusive).
    pub left: u32,
    /// Top edge (inclusive).
    pub top: u32,
    /// Right edge (inclusive).
    pub right: u32,
    /// Bottom edge (inclusive).
    pub bottom: u32,
}

impl Bbox {
    /// Box width in pixels.
    pub fn width(&self) -> u32 {
        self.right - self.left + 1
    }

    /// Box height in pixels.
    pub fn height(&self) -> u32 {
        self.bottom - self.top + 1
    }
}

/// The full checklist report: one outcome per criterion, in
/// checklist order, plus the overall verdict.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChecklistReport {
    /// Outcomes in checklist order (background, body, eyes, arms).
    pub outcomes: Vec<CheckOutcome>,
    /// True only when every criterion passed.
    pub passed: bool,
    /// The segmented subject's bounding box, when one was found.
    pub subject_bbox: Option<Bbox>,
    /// Total segmented subject pixels.
    pub subject_pixels: u64,
}

/// The segmented subject: a per-pixel mask plus its census.
struct Subject {
    mask: Vec<bool>,
    bbox: Bbox,
    pixels: u64,
}

/// Evaluate the whole checklist against one image. Pure and
/// deterministic; cost is linear in the pixel count.
pub fn evaluate_checklist(image: &RgbaImage) -> ChecklistReport {
    let (background, coverage_percent) = background_model(image);
    let background_outcome = CheckOutcome {
        id: CheckId::PlainBackground,
        score_percent: coverage_percent,
        passed: coverage_percent >= PLAIN_COVERAGE_MIN_PERCENT,
        failure: if coverage_percent >= PLAIN_COVERAGE_MIN_PERCENT {
            None
        } else {
            Some(CheckFailure::BackgroundNotPlain {
                border_coverage_percent: coverage_percent,
            })
        },
    };
    let subject = segment_subject(image, background);
    let (bbox, subject_pixels) = match &subject {
        Some(subject) => (Some(subject.bbox), subject.pixels),
        None => (None, 0),
    };
    let body_outcome = check_full_body(image, subject.as_ref());
    let eyes_outcome = check_eyes(image, subject.as_ref());
    let arms_outcome = check_arms(image, subject.as_ref());
    let outcomes = vec![background_outcome, body_outcome, eyes_outcome, arms_outcome];
    let passed = outcomes.iter().all(|outcome| outcome.passed);
    ChecklistReport {
        outcomes,
        passed,
        subject_bbox: bbox,
        subject_pixels,
    }
}

/// The border ring's modal colour (bucketed 16-per-channel, the
/// representative being the bucket members' mean) and the percent
/// of border pixels that match it within tolerance.
fn background_model(image: &RgbaImage) -> ([u8; 4], u32) {
    let (width, height) = (image.width(), image.height());
    let mut buckets: HashMap<(u8, u8, u8), (u64, [u64; 3])> = HashMap::new();
    let mut border_pixels: u64 = 0;
    for_each_border(image, |pixel| {
        border_pixels += 1;
        let key = (pixel[0] >> 4, pixel[1] >> 4, pixel[2] >> 4);
        let entry = buckets.entry(key).or_insert((0, [0; 3]));
        entry.0 += 1;
        for channel in 0..3 {
            entry.1[channel] += u64::from(pixel[channel]);
        }
    });
    let mut representative = [0u8, 0, 0, 255];
    if let Some((_, (count, sums))) = buckets.iter().max_by_key(|(_, (count, _))| *count) {
        for channel in 0..3 {
            representative[channel] = (sums[channel] / count) as u8;
        }
    }
    let mut matching: u64 = 0;
    for_each_border(image, |pixel| {
        if is_background(pixel, representative) {
            matching += 1;
        }
    });
    let _ = (width, height);
    let coverage = (matching * 100)
        .checked_div(border_pixels)
        .map(|percent| percent as u32)
        .unwrap_or(0);
    (representative, coverage)
}

fn for_each_border(image: &RgbaImage, mut visit: impl FnMut([u8; 4])) {
    let (width, height) = (image.width(), image.height());
    for x in 0..width {
        visit(image.pixel(x, 0));
        if height > 1 {
            visit(image.pixel(x, height - 1));
        }
    }
    for y in 1..height.saturating_sub(1) {
        visit(image.pixel(0, y));
        if width > 1 {
            visit(image.pixel(width - 1, y));
        }
    }
}

fn is_background(pixel: [u8; 4], representative: [u8; 4]) -> bool {
    pixel[3] <= BACKGROUND_ALPHA_MAX
        || channel_distance(pixel, representative) <= BACKGROUND_TOLERANCE
}

fn segment_subject(image: &RgbaImage, background: [u8; 4]) -> Option<Subject> {
    let (width, height) = (image.width(), image.height());
    let mut mask = vec![false; (u64::from(width) * u64::from(height)) as usize];
    let (mut left, mut top) = (width, height);
    let (mut right, mut bottom) = (0u32, 0u32);
    let mut pixels: u64 = 0;
    for y in 0..height {
        for x in 0..width {
            if !is_background(image.pixel(x, y), background) {
                mask[(u64::from(y) * u64::from(width) + u64::from(x)) as usize] = true;
                pixels += 1;
                left = left.min(x);
                right = right.max(x);
                top = top.min(y);
                bottom = bottom.max(y);
            }
        }
    }
    if pixels == 0 {
        return None;
    }
    Some(Subject {
        mask,
        bbox: Bbox {
            left,
            top,
            right,
            bottom,
        },
        pixels,
    })
}

impl Subject {
    fn at(&self, width: u32, x: u32, y: u32) -> bool {
        self.mask[(u64::from(y) * u64::from(width) + u64::from(x)) as usize]
    }
}

fn missing_subject(id: CheckId) -> CheckOutcome {
    CheckOutcome {
        id,
        score_percent: 0,
        passed: false,
        failure: Some(CheckFailure::SubjectMissing),
    }
}

fn check_full_body(image: &RgbaImage, subject: Option<&Subject>) -> CheckOutcome {
    let Some(subject) = subject else {
        return missing_subject(CheckId::FullBody);
    };
    let frame_height = image.height();
    let span_percent = subject.bbox.height() * 100 / frame_height;
    let band = (frame_height * EDGE_BAND_PERCENT / 100).max(1);
    let touches_top = subject.bbox.top < band;
    let touches_bottom = subject.bbox.bottom >= frame_height - band;
    let passed = span_percent >= FULL_BODY_SPAN_MIN_PERCENT && touches_top && touches_bottom;
    CheckOutcome {
        id: CheckId::FullBody,
        score_percent: span_percent.min(100),
        passed,
        failure: if passed {
            None
        } else {
            Some(CheckFailure::NotFullBody {
                span_percent,
                touches_top,
                touches_bottom,
            })
        },
    }
}

/// One dark connected component in the eye band.
#[derive(Debug, Clone, Copy)]
struct EyeCluster {
    left: u32,
    right: u32,
    top: u32,
    bottom: u32,
    pixels: u64,
}

impl EyeCluster {
    fn width(&self) -> u32 {
        self.right - self.left + 1
    }

    fn height(&self) -> u32 {
        self.bottom - self.top + 1
    }

    fn center_x2(&self) -> u32 {
        self.left + self.right
    }
}

fn check_eyes(image: &RgbaImage, subject: Option<&Subject>) -> CheckOutcome {
    let Some(subject) = subject else {
        return missing_subject(CheckId::EyesOpen);
    };
    let bbox = subject.bbox;
    let head_height = (bbox.height() * HEAD_ZONE_PERCENT / 100).max(1);
    let band_top = bbox.top + head_height * EYE_BAND_TOP_PERCENT / 100;
    let band_bottom = bbox.top + (head_height * EYE_BAND_BOTTOM_PERCENT / 100).max(1);
    let clusters = eye_clusters(image, subject, band_top, band_bottom.min(bbox.bottom));
    let width_min = (bbox.width() * EYE_WIDTH_MIN_PERCENT / 100).max(1);
    let width_max = (bbox.width() * EYE_WIDTH_MAX_PERCENT / 100).max(width_min);
    let candidates: Vec<EyeCluster> = clusters
        .into_iter()
        .filter(|c| c.width() >= width_min && c.width() <= width_max && c.pixels >= 2)
        .collect();
    let center_x2 = bbox.left + bbox.right;
    let (mut left_eye, mut right_eye): (Option<EyeCluster>, Option<EyeCluster>) = (None, None);
    for cluster in &candidates {
        let target = if cluster.center_x2() < center_x2 {
            &mut left_eye
        } else {
            &mut right_eye
        };
        if target
            .map(|current| current.pixels < cluster.pixels)
            .unwrap_or(true)
        {
            *target = Some(*cluster);
        }
    }
    let (Some(left), Some(right)) = (left_eye, right_eye) else {
        let side = if left_eye.is_none() {
            Side::Left
        } else {
            Side::Right
        };
        return CheckOutcome {
            id: CheckId::EyesOpen,
            score_percent: 25,
            passed: false,
            failure: Some(CheckFailure::EyeNotFound { side }),
        };
    };
    let open_min = (head_height * EYE_OPEN_HEIGHT_MIN_PERCENT / 100).max(EYE_OPEN_HEIGHT_MIN_PX);
    for (side, eye) in [(Side::Left, left), (Side::Right, right)] {
        if eye.height() < open_min {
            return CheckOutcome {
                id: CheckId::EyesOpen,
                score_percent: 40,
                passed: false,
                failure: Some(CheckFailure::EyeClosed {
                    side,
                    height_px: eye.height(),
                }),
            };
        }
    }
    let mirror_offset = (center_x2 - left.center_x2()).abs_diff(right.center_x2() - center_x2);
    let offset_percent = mirror_offset * 100 / (2 * bbox.width()).max(1);
    let passed = offset_percent <= EYE_MIRROR_TOLERANCE_PERCENT;
    CheckOutcome {
        id: CheckId::EyesOpen,
        score_percent: 100 - offset_percent.min(50),
        passed,
        failure: if passed {
            None
        } else {
            Some(CheckFailure::EyesAsymmetric { offset_percent })
        },
    }
}

/// Flood-fill the eye band's dark subject pixels into components.
/// Bounded: at most [`EYE_COMPONENTS_MAX`] components are
/// collected, and each component's frontier is an explicit stack
/// over the band's pixels.
fn eye_clusters(
    image: &RgbaImage,
    subject: &Subject,
    band_top: u32,
    band_bottom: u32,
) -> Vec<EyeCluster> {
    let width = image.width();
    let bbox = subject.bbox;
    let mut dark: Vec<bool> = vec![false; (u64::from(width) * u64::from(image.height())) as usize];
    for y in band_top..=band_bottom {
        for x in bbox.left..=bbox.right {
            let dark_pixel =
                subject.at(width, x, y) && luminance(image.pixel(x, y)) <= EYE_DARK_LUMINANCE_MAX;
            dark[(u64::from(y) * u64::from(width) + u64::from(x)) as usize] = dark_pixel;
        }
    }
    let mut clusters = Vec::new();
    let mut stack: Vec<(u32, u32)> = Vec::new();
    for y in band_top..=band_bottom {
        for x in bbox.left..=bbox.right {
            let index = (u64::from(y) * u64::from(width) + u64::from(x)) as usize;
            if !dark[index] {
                continue;
            }
            if clusters.len() >= EYE_COMPONENTS_MAX {
                return clusters;
            }
            let mut cluster = EyeCluster {
                left: x,
                right: x,
                top: y,
                bottom: y,
                pixels: 0,
            };
            dark[index] = false;
            stack.push((x, y));
            while let Some((cx, cy)) = stack.pop() {
                cluster.left = cluster.left.min(cx);
                cluster.right = cluster.right.max(cx);
                cluster.top = cluster.top.min(cy);
                cluster.bottom = cluster.bottom.max(cy);
                cluster.pixels += 1;
                for (nx, ny) in [
                    (cx.wrapping_sub(1), cy),
                    (cx + 1, cy),
                    (cx, cy.wrapping_sub(1)),
                    (cx, cy + 1),
                ] {
                    if nx < bbox.left || nx > bbox.right || ny < band_top || ny > band_bottom {
                        continue;
                    }
                    let n_index = (u64::from(ny) * u64::from(width) + u64::from(nx)) as usize;
                    if dark[n_index] {
                        dark[n_index] = false;
                        stack.push((nx, ny));
                    }
                }
            }
            clusters.push(cluster);
        }
    }
    clusters
}

fn check_arms(image: &RgbaImage, subject: Option<&Subject>) -> CheckOutcome {
    let Some(subject) = subject else {
        return missing_subject(CheckId::ArmsLowered);
    };
    let bbox = subject.bbox;
    let head_height = (bbox.height() * HEAD_ZONE_PERCENT / 100).max(1);
    let shoulder_y = (bbox.top + head_height).min(bbox.bottom + 1);
    let center_x = (bbox.left + bbox.right) / 2;
    let width = image.width();
    // The head is the subject component that contains the face
    // centre. Hair connected to it is head, however wide it falls;
    // subject mass in the head zone belonging to any other
    // component, split by side, is what a raised arm looks like.
    let head = head_component(image, subject, shoulder_y, center_x);
    let mut head_zone_pixels: u64 = 0;
    let mut detached = [0u64; 2];
    for y in bbox.top..shoulder_y {
        for x in bbox.left..=bbox.right {
            if !subject.at(width, x, y) {
                continue;
            }
            head_zone_pixels += 1;
            if !head[(u64::from(y) * u64::from(width) + u64::from(x)) as usize] {
                detached[if x < center_x { 0 } else { 1 }] += 1;
            }
        }
    }
    let percents = [
        (detached[0] * 100 / head_zone_pixels.max(1)) as u32,
        (detached[1] * 100 / head_zone_pixels.max(1)) as u32,
    ];
    let worst = if percents[0] >= percents[1] { 0 } else { 1 };
    let passed = percents
        .iter()
        .all(|percent| *percent < ARM_RAISED_MASS_MAX_PERCENT);
    CheckOutcome {
        id: CheckId::ArmsLowered,
        score_percent: 100u32.saturating_sub(percents[worst] * 4).min(100),
        passed,
        failure: if passed {
            None
        } else {
            Some(CheckFailure::ArmRaised {
                side: if worst == 0 { Side::Left } else { Side::Right },
                mass_percent: percents[worst],
            })
        },
    }
}

/// Flood-fill the head component: the subject pixels in the head
/// zone (rows `bbox.top..shoulder_y`) connected to the face-centre
/// seed. When the seed pixel is not subject, the nearest subject
/// pixel on the seed row stands in; when the head zone holds no
/// subject on that row at all, every head-zone pixel counts as
/// head (degenerate input passes the arms check rather than
/// inventing a raised arm).
fn head_component(
    image: &RgbaImage,
    subject: &Subject,
    shoulder_y: u32,
    center_x: u32,
) -> Vec<bool> {
    let (width, height) = (image.width(), image.height());
    let bbox = subject.bbox;
    let mut head = vec![false; (u64::from(width) * u64::from(height)) as usize];
    let seed_y = bbox.top + (shoulder_y - bbox.top) / 2;
    let mut seed: Option<(u32, u32)> = None;
    for dx in 0..=bbox.width() {
        for candidate in [center_x.wrapping_sub(dx), center_x + dx] {
            if candidate >= bbox.left
                && candidate <= bbox.right
                && subject.at(width, candidate, seed_y)
            {
                seed = Some((candidate, seed_y));
                break;
            }
        }
        if seed.is_some() {
            break;
        }
    }
    let Some((seed_x, seed_y)) = seed else {
        for y in bbox.top..shoulder_y {
            for x in bbox.left..=bbox.right {
                if subject.at(width, x, y) {
                    head[(u64::from(y) * u64::from(width) + u64::from(x)) as usize] = true;
                }
            }
        }
        return head;
    };
    let mut stack = vec![(seed_x, seed_y)];
    head[(u64::from(seed_y) * u64::from(width) + u64::from(seed_x)) as usize] = true;
    while let Some((cx, cy)) = stack.pop() {
        for (nx, ny) in [
            (cx.wrapping_sub(1), cy),
            (cx + 1, cy),
            (cx, cy.wrapping_sub(1)),
            (cx, cy + 1),
        ] {
            if nx < bbox.left || nx > bbox.right || ny < bbox.top || ny >= shoulder_y {
                continue;
            }
            let index = (u64::from(ny) * u64::from(width) + u64::from(nx)) as usize;
            if subject.at(width, nx, ny) && !head[index] {
                head[index] = true;
                stack.push((nx, ny));
            }
        }
    }
    head
}

#[cfg(test)]
mod tests {
    use super::*;

    const BG: [u8; 4] = [238, 238, 238, 255];
    const SKIN: [u8; 4] = [232, 190, 160, 255];
    const HAIR: [u8; 4] = [70, 50, 40, 255];
    const SHIRT: [u8; 4] = [90, 120, 200, 255];
    const PANTS: [u8; 4] = [60, 60, 70, 255];
    const EYE: [u8; 4] = [25, 20, 20, 255];

    /// A suitable figure on a 200x400 canvas: full body, plain
    /// background, two open eyes, arms hanging beside the torso.
    fn suitable_figure() -> RgbaImage {
        let mut image = RgbaImage::solid(200, 400, BG).expect("canvas");
        // Legs to the bottom band, torso, arms alongside.
        image.fill_rect(80, 210, 97, 397, PANTS);
        image.fill_rect(103, 210, 120, 397, PANTS);
        image.fill_rect(78, 66, 122, 212, SHIRT);
        image.fill_rect(62, 70, 76, 200, SKIN);
        image.fill_rect(124, 70, 138, 200, SKIN);
        // Hair cap behind the face, then the face.
        image.fill_disc(100, 38, 28, HAIR);
        image.fill_disc(100, 46, 24, SKIN);
        // Two open eyes.
        image.fill_rect(86, 48, 92, 54, EYE);
        image.fill_rect(108, 48, 114, 54, EYE);
        image
    }

    fn outcome(report: &ChecklistReport, id: CheckId) -> &CheckOutcome {
        report
            .outcomes
            .iter()
            .find(|o| o.id == id)
            .expect("outcome present")
    }

    #[test]
    fn suitable_figure_passes_every_check() {
        let report = evaluate_checklist(&suitable_figure());
        assert!(report.passed, "report: {report:?}");
        assert!(
            report
                .outcomes
                .iter()
                .all(|o| o.passed && o.failure.is_none())
        );
        let bbox = report.subject_bbox.expect("subject found");
        assert!(bbox.height() * 100 / 400 >= FULL_BODY_SPAN_MIN_PERCENT);
    }

    #[test]
    fn busy_background_trips_its_named_failure() {
        let mut image = suitable_figure();
        // Repaint everything outside the subject silhouette region
        // as a two-tone checkerboard: the border stops being plain.
        for y in 0..400 {
            for x in 0..200 {
                if !(55..=145).contains(&x) && (x / 10 + y / 10) % 2 == 0 {
                    image.set_pixel(x, y, [90, 90, 90, 255]);
                }
            }
        }
        let report = evaluate_checklist(&image);
        let background = outcome(&report, CheckId::PlainBackground);
        assert!(!background.passed);
        assert!(matches!(
            background.failure,
            Some(CheckFailure::BackgroundNotPlain { .. })
        ));
        assert!(!report.passed);
    }

    #[test]
    fn cropped_figure_trips_not_full_body() {
        let mut image = RgbaImage::solid(200, 400, BG).expect("canvas");
        // The same figure, but only head and torso: legs cut off,
        // nothing reaches the bottom band.
        image.fill_rect(78, 66, 122, 212, SHIRT);
        image.fill_rect(62, 70, 76, 200, SKIN);
        image.fill_rect(124, 70, 138, 200, SKIN);
        image.fill_disc(100, 38, 28, HAIR);
        image.fill_disc(100, 46, 24, SKIN);
        image.fill_rect(86, 48, 92, 54, EYE);
        image.fill_rect(108, 48, 114, 54, EYE);
        let report = evaluate_checklist(&image);
        let body = outcome(&report, CheckId::FullBody);
        assert!(!body.passed);
        match &body.failure {
            Some(CheckFailure::NotFullBody { touches_bottom, .. }) => {
                assert!(!touches_bottom);
            }
            other => panic!("expected NotFullBody, got {other:?}"),
        }
    }

    #[test]
    fn closed_eye_line_trips_eye_closed() {
        let mut image = suitable_figure();
        // Repaint the right eye as a one-pixel line (skin around it).
        image.fill_rect(108, 48, 114, 54, SKIN);
        image.fill_rect(108, 51, 114, 52, EYE);
        let report = evaluate_checklist(&image);
        let eyes = outcome(&report, CheckId::EyesOpen);
        assert!(!eyes.passed);
        assert!(matches!(
            eyes.failure,
            Some(CheckFailure::EyeClosed {
                side: Side::Right,
                height_px: 1
            })
        ));
    }

    #[test]
    fn raised_arm_trips_arm_raised() {
        let mut image = suitable_figure();
        // Left arm raised beside the head, clear of the hair.
        image.fill_rect(44, 14, 66, 95, SKIN);
        let report = evaluate_checklist(&image);
        let arms = outcome(&report, CheckId::ArmsLowered);
        assert!(!arms.passed);
        assert!(matches!(
            arms.failure,
            Some(CheckFailure::ArmRaised {
                side: Side::Left,
                ..
            })
        ));
    }

    #[test]
    fn missing_eye_trips_eye_not_found() {
        let mut image = suitable_figure();
        image.fill_rect(108, 48, 114, 54, SKIN);
        let report = evaluate_checklist(&image);
        let eyes = outcome(&report, CheckId::EyesOpen);
        assert!(matches!(
            eyes.failure,
            Some(CheckFailure::EyeNotFound { side: Side::Right })
        ));
    }

    #[test]
    fn report_serializes_for_the_candidate_manifest() {
        let report = evaluate_checklist(&suitable_figure());
        let json = serde_json::to_string(&report).expect("serialize");
        let parsed: ChecklistReport = serde_json::from_str(&json).expect("parse");
        assert_eq!(parsed, report);
    }
}
