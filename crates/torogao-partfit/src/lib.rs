//! torogao-partfit — registration of AI-split illustration parts.
//!
//! When an image model's layer split breaks an illustration into
//! parts, the parts arrive mis-scaled and mis-registered (in the
//! census example that named this seam, fitted scales ran
//! 0.53x–1.08x). This crate recovers each part's placement — a
//! similarity transform of scale, rotation and translation onto
//! the source illustration — and measures the residual error of
//! the placement, per part.
//!
//! Pipeline, clean-room from the method description in the
//! Live2D-like census (hatch `live2d-like-census-20261225`); this
//! implementation was written for torogao's own tree and shares no
//! code with lumen's equivalent crate:
//!
//! 1. An **FFT error map** scores every translation at which the
//!    part lies fully inside the source, in one pass, from the
//!    expansion `|s - p|^2 = |s|^2 + |p|^2 - 2 s.p` with the two
//!    non-constant terms evaluated as FFT cross-correlations
//!    (alpha-weighted, per colour channel). It is evaluated over
//!    a ladder of part scales (0.5x–2.0x), over a source padded
//!    by the scaled part's own size, so placements whose frame
//!    sticks out of the source are scored too; every rung's best
//!    translation is a candidate seed for stage 2.
//! 2. A **median-error coordinate descent** refines all four
//!    placement parameters against the median capped per-pixel
//!    error, run from every candidate seed. The median prices
//!    the visible majority of the part's pixels and lets a
//!    corrupted minority (siblings painted over it, an
//!    occluder) go entirely; the reported residual adds a
//!    silhouette-boundary term beside the median, so a part
//!    parked inside a flat region of the source cannot fake a
//!    clean fit. Steps are anchored at the sample centroid,
//!    translations move in the eight compass directions, and a
//!    stalled sweep tries whole-period jumps before halving —
//!    periodic texture aliases by whole periods, and no small
//!    step leaves such a basin.
//! 3. A **landmark placement** (closed-form similarity
//!    least squares) covers parts whose pixel evidence is mostly
//!    occluded — the face under the hair, placed from both eyes
//!    and the mouth.
//!
//! Deterministic throughout: no randomness, no time, fixed step
//! schedules. Failures are typed errors, never defaults.

use std::fmt;

/// RGBA raster, row-major, 8-bit channels.
#[derive(Debug, Clone, PartialEq)]
pub struct Image {
    pub w: u32,
    pub h: u32,
    pub data: Vec<[u8; 4]>,
}

impl Image {
    pub fn build(w: u32, h: u32, mut f: impl FnMut(u32, u32) -> [u8; 4]) -> Image {
        let mut data = Vec::with_capacity((w * h) as usize);
        for y in 0..h {
            for x in 0..w {
                data.push(f(x, y));
            }
        }
        Image { w, h, data }
    }

    #[inline]
    pub fn px(&self, x: u32, y: u32) -> [u8; 4] {
        self.data[(y * self.w + x) as usize]
    }

    /// Bilinear colour sample at a fractional position; `None`
    /// when the position is outside the raster.
    pub fn bilinear(&self, x: f64, y: f64) -> Option<[f64; 3]> {
        if x < 0.0 || y < 0.0 || x > f64::from(self.w - 1) || y > f64::from(self.h - 1) {
            return None;
        }
        let (x0, y0) = (x.floor() as u32, y.floor() as u32);
        let (x1, y1) = ((x0 + 1).min(self.w - 1), (y0 + 1).min(self.h - 1));
        let (fx, fy) = (x - f64::from(x0), y - f64::from(y0));
        let mut out = [0.0; 3];
        for (c, o) in out.iter_mut().enumerate() {
            let top =
                f64::from(self.px(x0, y0)[c]) * (1.0 - fx) + f64::from(self.px(x1, y0)[c]) * fx;
            let bot =
                f64::from(self.px(x0, y1)[c]) * (1.0 - fx) + f64::from(self.px(x1, y1)[c]) * fx;
            *o = top * (1.0 - fy) + bot * fy;
        }
        Some(out)
    }
}

/// A part placement: `source = scale * R(angle) * part + (dx, dy)`.
/// `angle` is radians; image y grows downward, so positive angles
/// turn clockwise on screen. One convention, used consistently.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placement {
    pub scale: f64,
    pub angle: f64,
    pub dx: f64,
    pub dy: f64,
}

impl Placement {
    pub const IDENTITY: Placement = Placement {
        scale: 1.0,
        angle: 0.0,
        dx: 0.0,
        dy: 0.0,
    };

    pub fn map(&self, x: f64, y: f64) -> [f64; 2] {
        let (s, c) = self.angle.sin_cos();
        [
            self.scale * (c * x - s * y) + self.dx,
            self.scale * (s * x + c * y) + self.dy,
        ]
    }

    pub fn inverted(&self) -> Placement {
        let k = 1.0 / self.scale;
        let (s, c) = self.angle.sin_cos();
        Placement {
            scale: k,
            angle: -self.angle,
            dx: -k * (c * self.dx + s * self.dy),
            dy: -k * (c * self.dy - s * self.dx),
        }
    }

    /// `self ∘ inner`: apply `inner`, then `self`.
    pub fn compose(&self, inner: &Placement) -> Placement {
        let (s, c) = self.angle.sin_cos();
        Placement {
            scale: self.scale * inner.scale,
            angle: self.angle + inner.angle,
            dx: self.scale * (c * inner.dx - s * inner.dy) + self.dx,
            dy: self.scale * (s * inner.dx + c * inner.dy) + self.dy,
        }
    }
}

/// A finished registration: placement plus its measured residual
/// (the median capped per-pixel squared channel error, colours
/// in `[0, 1]`, plus a silhouette-boundary term weighted by the
/// cap — see `boundary_flat_fraction`) and the number of part
/// pixels that carried it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Registration {
    pub placement: Placement,
    pub residual: f64,
    pub points: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub enum RegisterError {
    /// The part has no opaque pixel to register.
    NoVisiblePixels,
    /// The part is larger than the source; the all-inside error
    /// map does not exist. (`register` still works: it starts the
    /// descent centred. Only `error_map` reports this.)
    LargerThanSource,
    /// Landmark placement needs two or more correspondences with
    /// distinct part-side points.
    BadLandmarks,
}

impl fmt::Display for RegisterError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RegisterError::NoVisiblePixels => write!(f, "part has no opaque pixels"),
            RegisterError::LargerThanSource => {
                write!(f, "part is larger than the source on some axis")
            }
            RegisterError::BadLandmarks => {
                write!(
                    f,
                    "landmarks need >= 2 correspondences with distinct part points"
                )
            }
        }
    }
}

impl std::error::Error for RegisterError {}

// ----------------------------------------------------------------
// FFT: recursive Cooley–Tukey over separate re/im planes.
// ----------------------------------------------------------------

fn fft_rec(re: &mut [f64], im: &mut [f64], invert: bool) {
    let n = re.len();
    debug_assert!(n.is_power_of_two() && im.len() == n);
    if n <= 1 {
        return;
    }
    let (mut er, mut ei) = (vec![0.0; n / 2], vec![0.0; n / 2]);
    let (mut or, mut oi) = (vec![0.0; n / 2], vec![0.0; n / 2]);
    for i in 0..n / 2 {
        er[i] = re[2 * i];
        ei[i] = im[2 * i];
        or[i] = re[2 * i + 1];
        oi[i] = im[2 * i + 1];
    }
    fft_rec(&mut er, &mut ei, invert);
    fft_rec(&mut or, &mut oi, invert);
    let dir = if invert { 1.0 } else { -1.0 };
    for k in 0..n / 2 {
        let ang = dir * 2.0 * std::f64::consts::PI * k as f64 / n as f64;
        let (wr, wi) = (ang.cos(), ang.sin());
        let tr = wr * or[k] - wi * oi[k];
        let ti = wr * oi[k] + wi * or[k];
        re[k] = er[k] + tr;
        im[k] = ei[k] + ti;
        re[k + n / 2] = er[k] - tr;
        im[k + n / 2] = ei[k] - ti;
    }
    // No scaling here: the 2D wrapper scales once, on the inverse.
}

fn pow2_at_least(n: usize) -> usize {
    n.next_power_of_two()
}

/// Cross-correlation of a source field with a kernel field at
/// every fully-inside shift, by FFT convolution with the flipped
/// kernel. Output grid is `(sw-kw+1) x (sh-kh+1)`, row-major.
fn correlate(src: &[f64], sw: usize, sh: usize, ker: &[f64], kw: usize, kh: usize) -> Vec<f64> {
    let (w, h) = (pow2_at_least(sw + kw), pow2_at_least(sh + kh));
    let mut a = vec![0.0; w * h];
    for y in 0..sh {
        a[y * w..y * w + sw].copy_from_slice(&src[y * sw..(y + 1) * sw]);
    }
    let mut ai = vec![0.0; w * h];
    let mut b = vec![0.0; w * h];
    for y in 0..kh {
        for x in 0..kw {
            b[y * w + x] = ker[(kh - 1 - y) * kw + (kw - 1 - x)];
        }
    }
    let mut bi = vec![0.0; w * h];
    fft2_complex(&mut a, &mut ai, w, h, false);
    fft2_complex(&mut b, &mut bi, w, h, false);
    // Pointwise complex product of the two spectra.
    let mut pr = vec![0.0; w * h];
    let mut pi = vec![0.0; w * h];
    for i in 0..w * h {
        pr[i] = a[i] * b[i] - ai[i] * bi[i];
        pi[i] = a[i] * bi[i] + ai[i] * b[i];
    }
    fft2_complex(&mut pr, &mut pi, w, h, true);
    let (ow, oh) = (sw - kw + 1, sh - kh + 1);
    let mut out = vec![0.0; ow * oh];
    for dy in 0..oh {
        for dx in 0..ow {
            // The convolution peak for shift (dx, dy) sits at the
            // flipped kernel's far corner.
            out[dy * ow + dx] = pr[(dy + kh - 1) * w + (dx + kw - 1)];
        }
    }
    out
}

/// 2D FFT over separate re/im planes, row-major `w * h`. The
/// inverse scales by `1 / (w * h)` once, here; `fft_rec` itself
/// never scales.
fn fft2_complex(re: &mut [f64], im: &mut [f64], w: usize, h: usize, invert: bool) {
    let mut rr = vec![0.0; w];
    let mut ri = vec![0.0; w];
    for y in 0..h {
        rr.copy_from_slice(&re[y * w..(y + 1) * w]);
        ri.copy_from_slice(&im[y * w..(y + 1) * w]);
        fft_rec(&mut rr, &mut ri, invert);
        re[y * w..(y + 1) * w].copy_from_slice(&rr);
        im[y * w..(y + 1) * w].copy_from_slice(&ri);
    }
    let mut cr = vec![0.0; h];
    let mut ci = vec![0.0; h];
    for x in 0..w {
        for y in 0..h {
            cr[y] = re[y * w + x];
            ci[y] = im[y * w + x];
        }
        fft_rec(&mut cr, &mut ci, invert);
        for y in 0..h {
            re[y * w + x] = cr[y];
            im[y * w + x] = ci[y];
        }
    }
    if invert {
        let k = 1.0 / (w * h) as f64;
        for v in re.iter_mut().chain(im.iter_mut()) {
            *v *= k;
        }
    }
}

// ----------------------------------------------------------------
// Stage 1: the FFT error map.
// ----------------------------------------------------------------

/// Squared-error map of the part over the source at every
/// translation where the part lies fully inside the source.
/// Returns the map, its width and its height, row-major over
/// `(dx, dy)`. The value at a translation is the sum over the
/// part's pixels and the three colour channels of
/// `alpha * (source - part)^2`, colours in `[0, 1]` — a weighted
/// sum, so maps of different parts are not comparable with each
/// other; `register` reports the per-part residual.
pub fn error_map(source: &Image, part: &Image) -> Result<(Vec<f64>, usize, usize), RegisterError> {
    if part.w > source.w || part.h > source.h {
        return Err(RegisterError::LargerThanSource);
    }
    if !part.data.iter().any(|p| p[3] > 0) {
        return Err(RegisterError::NoVisiblePixels);
    }
    let (sw, sh) = (source.w as usize, source.h as usize);
    let (pw, ph) = (part.w as usize, part.h as usize);
    let (ow, oh) = (sw - pw + 1, sh - ph + 1);
    let mut map = vec![0.0; ow * oh];
    let mut energy = 0.0f64;
    for c in 0..3 {
        let field: Vec<f64> = source
            .data
            .iter()
            .map(|p| f64::from(p[c]) / 255.0)
            .collect();
        let field_sq: Vec<f64> = field.iter().map(|v| v * v).collect();
        let mask: Vec<f64> = part.data.iter().map(|p| f64::from(p[3]) / 255.0).collect();
        let weighted: Vec<f64> = part
            .data
            .iter()
            .map(|p| f64::from(p[3]) / 255.0 * f64::from(p[c]) / 255.0)
            .collect();
        let s2 = correlate(&field_sq, sw, sh, &mask, pw, ph);
        let cross = correlate(&field, sw, sh, &weighted, pw, ph);
        for i in 0..ow * oh {
            map[i] += s2[i] - 2.0 * cross[i];
        }
        energy += weighted
            .iter()
            .zip(part.data.iter())
            .map(|(m, p)| m * f64::from(p[c]) / 255.0)
            .sum::<f64>();
    }
    for v in map.iter_mut() {
        *v += energy;
        // A sum of squares cannot be negative; correlation
        // arithmetic can leave a residue a hair below zero at an
        // exact match.
        if *v < 0.0 && *v > -1e-6 {
            *v = 0.0;
        }
    }
    Ok((map, ow, oh))
}

/// Position of the smallest value in a row-major map.
fn argmin(map: &[f64], w: usize) -> (usize, usize) {
    let mut best = 0usize;
    for (i, v) in map.iter().enumerate() {
        if *v < map[best] {
            best = i;
        }
    }
    (best % w, best / w)
}

/// Bilinear sample of all four channels at a fractional
/// position; fully transparent outside the raster.
fn sample_rgba(img: &Image, x: f64, y: f64) -> [f64; 4] {
    if x < 0.0 || y < 0.0 || x > f64::from(img.w - 1) || y > f64::from(img.h - 1) {
        return [0.0; 4];
    }
    let (x0, y0) = (x.floor() as u32, y.floor() as u32);
    let (x1, y1) = ((x0 + 1).min(img.w - 1), (y0 + 1).min(img.h - 1));
    let (fx, fy) = (x - f64::from(x0), y - f64::from(y0));
    let mut out = [0.0; 4];
    for (c, o) in out.iter_mut().enumerate() {
        let top = f64::from(img.px(x0, y0)[c]) * (1.0 - fx) + f64::from(img.px(x1, y0)[c]) * fx;
        let bot = f64::from(img.px(x0, y1)[c]) * (1.0 - fx) + f64::from(img.px(x1, y1)[c]) * fx;
        *o = top * (1.0 - fy) + bot * fy;
    }
    out
}

/// The part resampled at `s` times its native size (bilinear,
/// alpha included) — the ladder's view of the part at one rung.
fn rescaled(part: &Image, s: f64) -> Image {
    let w = ((f64::from(part.w) * s).round() as u32).max(1);
    let h = ((f64::from(part.h) * s).round() as u32).max(1);
    Image::build(w, h, |x, y| {
        let v = sample_rgba(
            part,
            (f64::from(x) + 0.5) / s - 0.5,
            (f64::from(y) + 0.5) / s - 0.5,
        );
        [
            v[0].round() as u8,
            v[1].round() as u8,
            v[2].round() as u8,
            v[3].round() as u8,
        ]
    })
}

/// Stage 1 as registration uses it: the error map evaluated over
/// a ladder of part scales, over a source padded by the scaled
/// part's own size on every side. The padding extends the
/// translation domain to placements whose frame sticks out of
/// the source — at the true placement only the part's
/// transparent margin can overlap the pad, and transparent
/// pixels contribute nothing to the map, so it stays exact where
/// it matters. Returns every rung's best `(scale, dx, dy)` as a
/// candidate seed, in ladder order. The rungs are not ranked
/// against each other here: the raw map score does not compare
/// across scales — sibling parts painted over this one in the
/// source, and resampling error, inflate the true scale's score
/// above a small scale parked on smooth background — so the
/// descent runs from every candidate and the reported residual
/// does the ranking.
fn seed_candidates(source: &Image, part: &Image) -> Vec<(f64, f64, f64)> {
    const LADDER: [f64; 7] = [0.5, 0.625, 0.8, 1.0, 1.25, 1.6, 2.0];
    let mut out = Vec::new();
    for s in LADDER {
        let scaled = rescaled(part, s);
        let (pw, ph) = (scaled.w as usize, scaled.h as usize);
        let (sw, sh) = (source.w as usize, source.h as usize);
        let padded = Image::build((sw + 2 * pw) as u32, (sh + 2 * ph) as u32, |x, y| {
            if x >= pw as u32 && x < (pw + sw) as u32 && y >= ph as u32 && y < (ph + sh) as u32 {
                source.px(x - pw as u32, y - ph as u32)
            } else {
                [0, 0, 0, 255]
            }
        });
        let Ok((map, mw, _)) = error_map(&padded, &scaled) else {
            continue;
        };
        let (bx, by) = argmin(&map, mw);
        out.push((s, bx as f64 - pw as f64, by as f64 - ph as f64));
    }
    out
}

// ----------------------------------------------------------------
// Stage 2: median-error coordinate descent.
// ----------------------------------------------------------------

/// The part's visible pixel coordinates, strided down to at most
/// `max` points on a fixed stride, so the descent's cost is
/// bounded and its point set is the same on every run.
fn visible_points(part: &Image, max: usize) -> Vec<(u32, u32)> {
    let mut pts = Vec::new();
    for y in 0..part.h {
        for x in 0..part.w {
            if part.px(x, y)[3] > 0 {
                pts.push((x, y));
            }
        }
    }
    if pts.len() > max {
        let stride = pts.len() as f64 / max as f64;
        let mut kept = Vec::with_capacity(max);
        let mut i = 0.0f64;
        while (i as usize) < pts.len() {
            kept.push(pts[i as usize]);
            i += stride;
        }
        pts = kept;
    }
    pts
}

/// Per-point capped errors of `part` placed by `pl`: per sampled
/// pixel, the mean squared channel error against the source,
/// capped at `cap`, weighted by the pixel's alpha. A pixel that
/// lands outside the source contributes the full cap — occluded
/// and off-canvas pixels count against the placement at the cap.
fn point_errors(
    source: &Image,
    part: &Image,
    pts: &[(u32, u32)],
    pl: &Placement,
    cap: f64,
) -> Vec<f64> {
    pts.iter()
        .map(|&(x, y)| {
            let p = part.px(x, y);
            let a = f64::from(p[3]) / 255.0;
            let [sx, sy] = pl.map(f64::from(x), f64::from(y));
            let e = match source.bilinear(sx, sy) {
                Some(sc) => {
                    let mut sq = 0.0f64;
                    for c in 0..3 {
                        let d = sc[c] / 255.0 - f64::from(p[c]) / 255.0;
                        sq += d * d;
                    }
                    (sq / 3.0).min(cap)
                }
                None => cap,
            };
            a * e
        })
        .collect()
}

/// The registration statistic: the median per-point capped error
/// of the part placed by `pl` — the descent's objective and the
/// core of the reported residual. The median prices the visible
/// majority of the part's pixels and lets a corrupted minority
/// (siblings painted over the part, an occluder) go entirely;
/// the mean prices the corruption in, and on a source where a
/// third of the part is painted over it prefers a smooth wrong
/// region whose every pixel is a little wrong to the true
/// placement whose visible pixels are exact (measured on the
/// proof set: at the true placement the median is ~0 and the
/// mean 0.033; at the mean's preferred placement the median is
/// 0.008).
fn median_error(source: &Image, part: &Image, pts: &[(u32, u32)], pl: &Placement, cap: f64) -> f64 {
    if pts.is_empty() {
        return cap;
    }
    let mut es = point_errors(source, part, pts, pl, cap);
    let k = es.len() / 2;
    es.select_nth_unstable_by(k, |a, b| a.partial_cmp(b).unwrap());
    es[k]
}

/// One descent: median-error coordinate descent from `start`,
/// returning the placement and its median capped error. Scale
/// and angle steps are anchored at the points' centroid — a step
/// keeps the centroid placed, so the four parameters stay
/// separable; anchored at the part origin instead, a scale step
/// drags the content by `step * centroid`, and the coupled move
/// to the true placement cannot be made one parameter at a time.
fn descend(
    source: &Image,
    part: &Image,
    pts: &[(u32, u32)],
    start: Placement,
    cap: f64,
) -> (Placement, f64) {
    let (mut cx, mut cy) = (0.0f64, 0.0f64);
    for &(x, y) in pts {
        cx += f64::from(x);
        cy += f64::from(y);
    }
    if !pts.is_empty() {
        cx /= pts.len() as f64;
        cy /= pts.len() as f64;
    }
    let anchor = |cur: &Placement, cand: &Placement| -> Placement {
        let (s0, c0) = cur.angle.sin_cos();
        let (s1, c1) = cand.angle.sin_cos();
        let ax = cur.scale * (c0 * cx - s0 * cy);
        let ay = cur.scale * (s0 * cx + c0 * cy);
        let bx = cand.scale * (c1 * cx - s1 * cy);
        let by = cand.scale * (s1 * cx + c1 * cy);
        Placement {
            scale: cand.scale,
            angle: cand.angle,
            dx: cur.dx + ax - bx,
            dy: cur.dy + ay - by,
        }
    };
    const DIRS: [(f64, f64); 8] = [
        (1.0, 0.0),
        (-1.0, 0.0),
        (0.0, 1.0),
        (0.0, -1.0),
        (1.0, 1.0),
        (1.0, -1.0),
        (-1.0, 1.0),
        (-1.0, -1.0),
    ];
    let mut cur = start;
    let mut cur_err = median_error(source, part, pts, &cur, cap);
    // Fixed step schedule: a full sweep that improves nothing
    // halves every step; a descent ends when the translation
    // step reaches 0.02 px or the sweep budget runs out.
    // Translation moves are king moves (the eight compass
    // directions, diagonals included): a placement one texture
    // period off on both axes at once is invisible to axis-only
    // steps, each of which anti-aligns one axis while the other
    // stays aliased.
    //
    // Period jumps are tried only once a descent has fully
    // converged, never mid-descent: a part with periodic texture
    // aliases by whole periods, and a converged placement in an
    // alias basin has every periodic sample re-aligned, so no
    // small step leaves it — but a jump accepted mid-descent can
    // also divert a descent that was still walking to the true
    // placement. At convergence a true placement (median ~0)
    // cannot be beaten by any jump, so the escape only ever
    // fires from a genuine alias.
    let mut restarts = 0usize;
    'descend: loop {
        let mut steps = [0.08f64, 0.06f64, 8.0f64]; // scale, angle, translation
        let mut sweeps = 0usize;
        while steps[2] > 0.02 && sweeps < 400 {
            sweeps += 1;
            let mut moved = false;
            for sign in [1.0f64, -1.0] {
                let mut cand = cur;
                cand.scale = (cur.scale + sign * steps[0]).max(0.05);
                cand = anchor(&cur, &cand);
                let e = median_error(source, part, pts, &cand, cap);
                if e < cur_err - 1e-12 {
                    cur = cand;
                    cur_err = e;
                    moved = true;
                }
            }
            for sign in [1.0f64, -1.0] {
                let mut cand = cur;
                cand.angle = cur.angle + sign * steps[1];
                cand = anchor(&cur, &cand);
                let e = median_error(source, part, pts, &cand, cap);
                if e < cur_err - 1e-12 {
                    cur = cand;
                    cur_err = e;
                    moved = true;
                }
            }
            for (mx, my) in DIRS {
                let mut cand = cur;
                cand.dx = cur.dx + mx * steps[2];
                cand.dy = cur.dy + my * steps[2];
                let e = median_error(source, part, pts, &cand, cap);
                if e < cur_err - 1e-12 {
                    cur = cand;
                    cur_err = e;
                    moved = true;
                }
            }
            if !moved {
                for s in steps.iter_mut() {
                    *s *= 0.5;
                }
            }
        }
        if restarts >= 4 {
            break 'descend;
        }
        // Period-jump escape from the converged placement:
        // offsets of one to three periods of the 6–7 px textures
        // this method is used on, on each axis independently,
        // since the two axes can alias by different counts.
        let mut jumped = false;
        for jx in [
            -21.0f64, -18.0, -14.0, -7.0, -6.0, 0.0, 6.0, 7.0, 14.0, 18.0, 21.0,
        ] {
            for jy in [
                -21.0f64, -18.0, -14.0, -7.0, -6.0, 0.0, 6.0, 7.0, 14.0, 18.0, 21.0,
            ] {
                if jx == 0.0 && jy == 0.0 {
                    continue;
                }
                let mut cand = cur;
                cand.dx = cur.dx + jx;
                cand.dy = cur.dy + jy;
                let e = median_error(source, part, pts, &cand, cap);
                if e < cur_err - 1e-12 {
                    cur = cand;
                    cur_err = e;
                    jumped = true;
                }
            }
        }
        if !jumped {
            break 'descend;
        }
        restarts += 1;
    }
    (cur, cur_err)
}

/// Fraction of the part's silhouette-boundary points whose
/// landing point in the source sits on locally flat source (3x3
/// channel range at most 16/255), over the boundary points that
/// land inside the source at all. A placement that parks the
/// part inside a flat region of the source — the occluded-face
/// proof's failure, where the pixel route parked the face at
/// half scale on its own flat cheek and the median colour error
/// was exactly zero — leaves its whole boundary on flat ground.
/// A true placement's boundary lies on the source's own edges
/// and texture. Colour error alone cannot see the difference
/// (the parked part's colour errors stochastically dominate the
/// true placement's), so the reported residual carries this term
/// beside the median, weighted by the caller's cap: a placement
/// whose boundary lies entirely on flat source reports a
/// residual on the order of the cap itself.
fn boundary_flat_fraction(source: &Image, part: &Image, pl: &Placement) -> f64 {
    let mut total = 0usize;
    let mut flat = 0usize;
    for y in 0..part.h {
        for x in 0..part.w {
            if part.px(x, y)[3] == 0 {
                continue;
            }
            let boundary = [(1i32, 0i32), (-1, 0), (0, 1), (0, -1)]
                .iter()
                .any(|&(dx, dy)| {
                    let nx = x as i32 + dx;
                    let ny = y as i32 + dy;
                    nx < 0
                        || ny < 0
                        || nx >= part.w as i32
                        || ny >= part.h as i32
                        || part.px(nx as u32, ny as u32)[3] == 0
                });
            if !boundary {
                continue;
            }
            let [sx, sy] = pl.map(f64::from(x), f64::from(y));
            let (cx, cy) = (sx.round() as i32, sy.round() as i32);
            if cx < 0 || cy < 0 || cx >= source.w as i32 || cy >= source.h as i32 {
                continue; // off-canvas: no evidence either way
            }
            total += 1;
            let (mut lo, mut hi) = ([255u8; 3], [0u8; 3]);
            for dy in -1i32..=1 {
                for dx in -1i32..=1 {
                    let px = (cx + dx).clamp(0, source.w as i32 - 1) as u32;
                    let py = (cy + dy).clamp(0, source.h as i32 - 1) as u32;
                    let p = source.px(px, py);
                    for c in 0..3 {
                        lo[c] = lo[c].min(p[c]);
                        hi[c] = hi[c].max(p[c]);
                    }
                }
            }
            if (0..3).all(|c| hi[c] - lo[c] <= 16) {
                flat += 1;
            }
        }
    }
    if total == 0 {
        0.0
    } else {
        flat as f64 / total as f64
    }
}

/// Register the part onto the source: the FFT error map's best
/// translation at each of a ladder of scales seeds a
/// median-error coordinate descent over (scale, angle, dx, dy);
/// the winner is ranked by the reported residual (median plus
/// the boundary term — see `boundary_flat_fraction`).
///
/// `cap` is the per-pixel error cap in mean-squared-channel units
/// (colours in `[0, 1]`); it bounds occluded pixels' influence
/// and weights the residual's boundary term. `0.10` suits
/// photographic parts; exact-colour line art can take a smaller
/// cap.
pub fn register(source: &Image, part: &Image, cap: f64) -> Result<Registration, RegisterError> {
    let pts = visible_points(part, 20_000);
    if pts.is_empty() {
        return Err(RegisterError::NoVisiblePixels);
    }
    let mut candidates = seed_candidates(source, part);
    if candidates.is_empty() {
        // Part larger than the source at every ladder scale:
        // start scale 1, centred.
        candidates.push((
            1.0,
            (f64::from(source.w) - f64::from(part.w)) / 2.0,
            (f64::from(source.h) - f64::from(part.h)) / 2.0,
        ));
    }
    let mut best: Option<(Placement, f64)> = None;
    for (scale0, dx0, dy0) in candidates {
        let (pl, e) = descend(
            source,
            part,
            &pts,
            Placement {
                scale: scale0,
                angle: 0.0,
                dx: dx0,
                dy: dy0,
            },
            cap,
        );
        let full = e + cap * boundary_flat_fraction(source, part, &pl);
        if best.is_none_or(|(_, be)| full < be) {
            best = Some((pl, full));
        }
    }
    let (placement, residual) = best.expect("at least the fallback candidate runs");
    Ok(Registration {
        placement,
        residual,
        points: pts.len(),
    })
}

// ----------------------------------------------------------------
// Stage 3: landmark placement (closed-form similarity least
// squares).
// ----------------------------------------------------------------

/// Place a part from point correspondences alone:
/// `pairs` are `(part point, source point)`. Two distinct pairs
/// determine the placement exactly; more pairs give the
/// least-squares optimum. This is the route for a part whose
/// pixels are mostly occluded in the source — the face under the
/// hair, placed from both eyes and the mouth.
pub fn place_from_landmarks(pairs: &[([f64; 2], [f64; 2])]) -> Result<Placement, RegisterError> {
    if pairs.len() < 2 {
        return Err(RegisterError::BadLandmarks);
    }
    let n = pairs.len() as f64;
    let (mut pc, mut qc) = ([0.0f64; 2], [0.0f64; 2]);
    for (p, q) in pairs {
        pc[0] += p[0] / n;
        pc[1] += p[1] / n;
        qc[0] += q[0] / n;
        qc[1] += q[1] / n;
    }
    // With centred points, the optimal rotation+scale is the
    // closed form in the two cross-moments a and b.
    let (mut a, mut b, mut spread) = (0.0f64, 0.0f64, 0.0f64);
    for (p, q) in pairs {
        let (px, py) = (p[0] - pc[0], p[1] - pc[1]);
        let (qx, qy) = (q[0] - qc[0], q[1] - qc[1]);
        a += px * qx + py * qy;
        b += px * qy - py * qx;
        spread += px * px + py * py;
    }
    if spread <= 0.0 || (a == 0.0 && b == 0.0) {
        return Err(RegisterError::BadLandmarks);
    }
    let scale = (a * a + b * b).sqrt() / spread;
    let angle = b.atan2(a);
    let (s, c) = angle.sin_cos();
    Ok(Placement {
        scale,
        angle,
        dx: qc[0] - scale * (c * pc[0] - s * pc[1]),
        dy: qc[1] - scale * (s * pc[0] + c * pc[1]),
    })
}

/// Mean squared reprojection error of a landmark placement, in
/// squared source pixels — the residual for the landmark route.
pub fn landmark_residual(pl: &Placement, pairs: &[([f64; 2], [f64; 2])]) -> f64 {
    if pairs.is_empty() {
        return 0.0;
    }
    let mut total = 0.0f64;
    for (p, q) in pairs {
        let r = pl.map(p[0], p[1]);
        total += (r[0] - q[0]).powi(2) + (r[1] - q[1]).powi(2);
    }
    total / pairs.len() as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Deterministic texture noise (the proof set's LCG), so the
    /// tests are the same on every run and machine.
    fn lcg(state: &mut u64) -> u8 {
        *state = state
            .wrapping_mul(2862933555777941757)
            .wrapping_add(3037000493);
        (*state >> 33) as u8
    }

    #[test]
    fn error_map_matches_direct_sum() {
        // Adversarial leg: the FFT map must equal a direct
        // per-shift sum on a small noisy pair with alpha holes.
        let mut st = 0x0BAD_5EEDu64;
        let (sw, sh, pw, ph) = (22usize, 18usize, 8usize, 6usize);
        let src = Image::build(sw as u32, sh as u32, |_, _| {
            [lcg(&mut st), lcg(&mut st), lcg(&mut st), 255]
        });
        let part = Image::build(pw as u32, ph as u32, |x, y| {
            let a = if (x + 2 * y) % 4 == 0 { 0 } else { 255 };
            [lcg(&mut st), lcg(&mut st), lcg(&mut st), a]
        });
        let (map, ow, oh) = error_map(&src, &part).unwrap();
        assert_eq!((ow, oh), (sw - pw + 1, sh - ph + 1));
        for dy in 0..oh {
            for dx in 0..ow {
                let mut expect = 0.0f64;
                for y in 0..ph {
                    for x in 0..pw {
                        let p = part.px(x as u32, y as u32);
                        let a = f64::from(p[3]) / 255.0;
                        let s = src.px((x + dx) as u32, (y + dy) as u32);
                        for c in 0..3 {
                            let d = f64::from(s[c]) / 255.0 - f64::from(p[c]) / 255.0;
                            expect += a * d * d;
                        }
                    }
                }
                let got = map[dy * ow + dx];
                assert!(
                    (got - expect).abs() < 1e-6 * expect.max(1.0),
                    "map mismatch at ({dx},{dy}): fft {got} vs direct {expect}"
                );
            }
        }
    }

    #[test]
    fn placement_inverse_undoes_map() {
        let pl = Placement {
            scale: 0.61,
            angle: -0.27,
            dx: 33.5,
            dy: -14.25,
        };
        let q = pl.map(23.0, 41.0);
        let back = pl.inverted().map(q[0], q[1]);
        assert!((back[0] - 23.0).abs() < 1e-9);
        assert!((back[1] - 41.0).abs() < 1e-9);
        let id = pl.compose(&pl.inverted());
        assert!((id.scale - 1.0).abs() < 1e-9);
        assert!(id.angle.abs() < 1e-9 && id.dx.abs() < 1e-9 && id.dy.abs() < 1e-9);
    }

    #[test]
    fn no_visible_pixels_is_a_typed_error() {
        let src = Image::build(16, 16, |_, _| [0, 0, 0, 255]);
        let part = Image::build(8, 8, |_, _| [0, 0, 0, 0]);
        assert_eq!(
            register(&src, &part, 0.1),
            Err(RegisterError::NoVisiblePixels)
        );
        assert_eq!(error_map(&src, &part), Err(RegisterError::NoVisiblePixels));
    }

    #[test]
    fn oversized_part_registers_from_centre() {
        // The error map does not exist for an oversized part, but
        // registration still runs, seeded centred.
        let mut st = 0x1234u64;
        let src = Image::build(22, 18, |_, _| {
            [lcg(&mut st), lcg(&mut st), lcg(&mut st), 255]
        });
        let part = Image::build(30, 24, |_, _| {
            [lcg(&mut st), lcg(&mut st), lcg(&mut st), 255]
        });
        assert_eq!(error_map(&src, &part), Err(RegisterError::LargerThanSource));
        let reg = register(&src, &part, 0.1).expect("register tolerates oversized parts");
        assert!(reg.points > 0);
    }

    #[test]
    fn landmarks_reject_bad_input() {
        assert_eq!(place_from_landmarks(&[]), Err(RegisterError::BadLandmarks));
        assert_eq!(
            place_from_landmarks(&[([1.0, 1.0], [2.0, 2.0])]),
            Err(RegisterError::BadLandmarks)
        );
        assert_eq!(
            place_from_landmarks(&[([1.0, 1.0], [2.0, 2.0]), ([1.0, 1.0], [5.0, 5.0])]),
            Err(RegisterError::BadLandmarks)
        );
    }

    #[test]
    fn landmark_fit_recovers_known_placement() {
        let truth = Placement {
            scale: 1.31,
            angle: 0.42,
            dx: -18.0,
            dy: 57.5,
        };
        let part_pts = [[10.0, 12.0], [70.0, 20.0], [38.0, 64.0]];
        let pairs: Vec<([f64; 2], [f64; 2])> = part_pts
            .iter()
            .map(|p| (*p, truth.map(p[0], p[1])))
            .collect();
        let fitted = place_from_landmarks(&pairs).expect("landmark fit");
        assert!((fitted.scale - truth.scale).abs() < 1e-9);
        assert!((fitted.angle - truth.angle).abs() < 1e-9);
        assert!((fitted.dx - truth.dx).abs() < 1e-9);
        assert!((fitted.dy - truth.dy).abs() < 1e-9);
        assert!(landmark_residual(&fitted, &pairs) < 1e-18);
    }
}
