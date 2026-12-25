//! Spine texture-atlas support: parse of the `.atlas` text
//! format (Spine 4.2), region lookup, the runtime's
//! region-UV → page-UV mapping, and decoded page images with
//! filtered sampling.
//!
//! The mapping is a faithful port of the Spine 4.2 runtime's
//! own arithmetic — `TextureAtlas` region UV derivation and
//! `MeshAttachment.updateRegion` / the `RegionAttachment`
//! corner mapping (spine-runtimes 4.2, TextureAtlas.ts,
//! MeshAttachment.ts, RegionAttachment.ts, read firsthand
//! 2026-12-24) — reimplemented clean-room from the published
//! runtime behaviour, not copied code.
//!
//! UV convention: page UVs are image-space — `u` right, `v`
//! DOWN from the page's top-left — matching the runtime
//! formulas when page rows are stored top-first (as PNG files
//! and this module's [`PageImage`] are). Region UVs (the
//! `DrawItem::uvs` space) are the runtime's `regionUVs`: `s`
//! right, `t` down from the top of the region's *original*
//! (untrimmed) image.

/// One atlas page: a single texture image plus its regions.
#[derive(Debug, Clone, PartialEq)]
pub struct AtlasPage {
    pub name: String,
    pub width: u32,
    pub height: u32,
    /// Page `filter:` first entry (minification) is `Linear`.
    pub min_linear: bool,
    /// Page `filter:` second entry (magnification) is `Linear`.
    pub mag_linear: bool,
    /// Page `pma:true` (premultiplied alpha).
    pub pma: bool,
}

/// One named region of a page. `x`/`y`/`width`/`height` are
/// the packed `bounds:` rect in page pixels (for 90°/270°
/// regions these are the *packed* dimensions, as the runtime
/// stores them); `original_width`/`original_height` are the
/// untrimmed image size from `offsets:` (defaulting to the
/// bounds size when no `offsets:` line is present).
#[derive(Debug, Clone, PartialEq)]
pub struct AtlasRegion {
    /// Index into `Atlas::pages`.
    pub page: usize,
    pub name: String,
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub offset_x: u32,
    pub offset_y: u32,
    pub original_width: u32,
    pub original_height: u32,
    /// Packing rotation in degrees: 0, 90, 180 or 270.
    pub degrees: i32,
    pub index: i32,
    /// Page-normalized UV rect, derived exactly as the
    /// runtime derives it (the far corner swaps width/height
    /// only at 90°).
    pub u: f32,
    pub v: f32,
    pub u2: f32,
    pub v2: f32,
}

impl AtlasRegion {
    /// The region's trimmed (unpacked) size in original-image
    /// orientation: the bounds dimensions, swapped at 90°/270°.
    pub fn trimmed_size(&self) -> (u32, u32) {
        if self.degrees == 90 || self.degrees == 270 {
            (self.height, self.width)
        } else {
            (self.width, self.height)
        }
    }

    /// Whether a region UV lies inside the packed (trimmed)
    /// sub-rect of the original image. Points in the trim
    /// margin have no texel in the page and must render
    /// transparent. A hair of epsilon keeps authored boundary
    /// vertices (which sit exactly on the sub-rect edge)
    /// inside.
    pub fn packed_contains(&self, region_uv: [f32; 2]) -> bool {
        let (tw, th) = self.trimmed_size();
        let ow = self.original_width.max(1) as f32;
        let oh = self.original_height.max(1) as f32;
        let eps = 1e-4;
        let s0 = self.offset_x as f32 / ow - eps;
        let s1 = (self.offset_x + tw) as f32 / ow + eps;
        // Region-UV `t` runs down from the top; `offset_y` is
        // the bottom trim in editor space.
        let t1 = (self.original_height - self.offset_y) as f32 / oh + eps;
        let t0 = t1 - th as f32 / oh - 2.0 * eps;
        region_uv[0] >= s0 && region_uv[0] <= s1 && region_uv[1] >= t0 && region_uv[1] <= t1
    }

    /// Map a region UV to a page UV, following the runtime's
    /// `MeshAttachment.updateRegion` per-degree formulas
    /// (including their trim-offset shifts). `page_w`/`page_h`
    /// are the owning page's pixel dimensions.
    pub fn page_uv(&self, page_w: u32, page_h: u32, region_uv: [f32; 2]) -> [f32; 2] {
        let tw = page_w.max(1) as f32;
        let th = page_h.max(1) as f32;
        let (s, t) = (region_uv[0], region_uv[1]);
        let (w, h) = (self.width as f32, self.height as f32);
        let (ox, oy) = (self.offset_x as f32, self.offset_y as f32);
        let (ow, oh) = (
            self.original_width.max(1) as f32,
            self.original_height.max(1) as f32,
        );
        let (mut u, mut v) = (self.u, self.v);
        match self.degrees {
            90 => {
                u -= (oh - oy - h) / tw;
                v -= (ow - ox - w) / th;
                let width = oh / tw;
                let height = ow / th;
                [u + t * width, v + (1.0 - s) * height]
            }
            180 => {
                u -= (ow - ox - w) / tw;
                v -= oy / th;
                let width = ow / tw;
                let height = oh / th;
                [u + (1.0 - s) * width, v + (1.0 - t) * height]
            }
            270 => {
                u -= oy / tw;
                v -= ox / th;
                let width = oh / tw;
                let height = ow / th;
                [u + (1.0 - t) * width, v + s * height]
            }
            _ => {
                u -= ox / tw;
                v -= (oh - oy - h) / th;
                let width = ow / tw;
                let height = oh / th;
                [u + s * width, v + t * height]
            }
        }
    }
}

/// A parsed texture atlas: pages plus all their regions, in
/// file order.
#[derive(Debug, Clone, PartialEq)]
pub struct Atlas {
    pub pages: Vec<AtlasPage>,
    pub regions: Vec<AtlasRegion>,
}

impl Atlas {
    /// Parse Spine 4.2 `.atlas` text. The reader mirrors the
    /// runtime's: header entries before the first page are
    /// ignored, a line without a `:` opens a page or region,
    /// `key:value` lines fill fields, unknown region fields
    /// are tolerated. Fails loudly on a region with no page,
    /// a malformed numeric field, or a page with no size.
    pub fn parse(text: &str) -> Result<Atlas, String> {
        let mut pages: Vec<AtlasPage> = Vec::new();
        let mut regions: Vec<AtlasRegion> = Vec::new();
        let mut lines = text.lines().peekable();
        // Skip leading blank lines, then ignore header entries
        // (lines with a `:` before the first page name).
        let mut line: Option<String> = None;
        loop {
            match lines.next() {
                None => break,
                Some(l) => {
                    let l = l.trim_end().to_string();
                    if l.trim().is_empty() {
                        continue;
                    }
                    if l.contains(':') {
                        continue; // header entry, ignored
                    }
                    line = Some(l);
                    break;
                }
            }
        }
        let mut cur_page: Option<usize> = None;
        while let Some(name_line) = line.take() {
            // A name line: page if no page is open, else region.
            if cur_page.is_none() {
                pages.push(AtlasPage {
                    name: name_line.trim().to_string(),
                    width: 0,
                    height: 0,
                    min_linear: false,
                    mag_linear: false,
                    pma: false,
                });
                cur_page = Some(pages.len() - 1);
                // Consume this page's field lines.
                line = consume_fields(&mut lines, |key, vals| {
                    let page = pages.last_mut().expect("page just pushed");
                    match key {
                        "size" => {
                            page.width = parse_u32(vals, 0, "page size")?;
                            page.height = parse_u32(vals, 1, "page size")?;
                        }
                        "filter" => {
                            page.min_linear = vals.first().map(|v| v == "Linear").unwrap_or(false);
                            page.mag_linear = vals.get(1).map(|v| v == "Linear").unwrap_or(false);
                        }
                        "pma" => page.pma = vals.first().map(|v| v == "true").unwrap_or(false),
                        _ => {}
                    }
                    Ok(())
                })?;
            } else {
                let page_idx = cur_page.expect("page open");
                let mut region = AtlasRegion {
                    page: page_idx,
                    name: name_line.trim().to_string(),
                    x: 0,
                    y: 0,
                    width: 0,
                    height: 0,
                    offset_x: 0,
                    offset_y: 0,
                    original_width: 0,
                    original_height: 0,
                    degrees: 0,
                    index: -1,
                    u: 0.0,
                    v: 0.0,
                    u2: 0.0,
                    v2: 0.0,
                };
                line = consume_fields(&mut lines, |key, vals| {
                    match key {
                        "bounds" => {
                            region.x = parse_u32(vals, 0, "bounds")?;
                            region.y = parse_u32(vals, 1, "bounds")?;
                            region.width = parse_u32(vals, 2, "bounds")?;
                            region.height = parse_u32(vals, 3, "bounds")?;
                        }
                        "xy" => {
                            region.x = parse_u32(vals, 0, "xy")?;
                            region.y = parse_u32(vals, 1, "xy")?;
                        }
                        "size" => {
                            region.width = parse_u32(vals, 0, "region size")?;
                            region.height = parse_u32(vals, 1, "region size")?;
                        }
                        "offsets" => {
                            region.offset_x = parse_u32(vals, 0, "offsets")?;
                            region.offset_y = parse_u32(vals, 1, "offsets")?;
                            region.original_width = parse_u32(vals, 2, "offsets")?;
                            region.original_height = parse_u32(vals, 3, "offsets")?;
                        }
                        "offset" => {
                            region.offset_x = parse_u32(vals, 0, "offset")?;
                            region.offset_y = parse_u32(vals, 1, "offset")?;
                        }
                        "orig" => {
                            region.original_width = parse_u32(vals, 0, "orig")?;
                            region.original_height = parse_u32(vals, 1, "orig")?;
                        }
                        "rotate" => {
                            let v = vals.first().map(|s| s.as_str()).unwrap_or("false");
                            region.degrees = match v {
                                "true" => 90,
                                "false" => 0,
                                other => other
                                    .parse::<i32>()
                                    .map_err(|_| format!("bad rotate value {other:?}"))?,
                            };
                        }
                        "index" => {
                            region.index = vals
                                .first()
                                .ok_or("index: missing value")?
                                .parse::<i32>()
                                .map_err(|_| "bad index value".to_string())?;
                        }
                        _ => {}
                    }
                    Ok(())
                })?;
                if region.original_width == 0 && region.original_height == 0 {
                    region.original_width = region.width;
                    region.original_height = region.height;
                }
                let page = &pages[page_idx];
                if page.width == 0 || page.height == 0 {
                    return Err(format!(
                        "atlas page {:?} has no size before region {:?}",
                        page.name, region.name
                    ));
                }
                region.u = region.x as f32 / page.width as f32;
                region.v = region.y as f32 / page.height as f32;
                if region.degrees == 90 {
                    region.u2 = (region.x + region.height) as f32 / page.width as f32;
                    region.v2 = (region.y + region.width) as f32 / page.height as f32;
                } else {
                    region.u2 = (region.x + region.width) as f32 / page.width as f32;
                    region.v2 = (region.y + region.height) as f32 / page.height as f32;
                }
                regions.push(region);
            }
            // A blank line closes the current page.
            if let Some(next) = &line {
                if next.trim().is_empty() {
                    cur_page = None;
                    line = lines.next().map(|l| l.trim_end().to_string());
                    // Skip any further blank lines.
                    while let Some(l) = &line {
                        if l.trim().is_empty() {
                            line = lines.next().map(|l| l.trim_end().to_string());
                        } else {
                            break;
                        }
                    }
                }
            }
        }
        Ok(Atlas { pages, regions })
    }

    /// First region with this name, as the runtime's
    /// `findRegion` returns it.
    pub fn find_region(&self, name: &str) -> Option<&AtlasRegion> {
        self.regions.iter().find(|r| r.name == name)
    }
}

fn parse_u32(vals: &[String], idx: usize, field: &str) -> Result<u32, String> {
    vals.get(idx)
        .ok_or_else(|| format!("{field}: missing value {idx}"))?
        .parse::<u32>()
        .map_err(|_| format!("{field}: bad integer {:?}", vals[idx]))
}

/// Consume `key:value` field lines until a line without a
/// `:` (a name line or blank), which is returned unconsumed
/// (as the next line to process).
fn consume_fields(
    lines: &mut std::iter::Peekable<std::str::Lines>,
    mut f: impl FnMut(&str, &[String]) -> Result<(), String>,
) -> Result<Option<String>, String> {
    loop {
        match lines.next() {
            None => return Ok(None),
            Some(raw) => {
                let l = raw.trim_end().to_string();
                if l.trim().is_empty() {
                    return Ok(Some(l));
                }
                let Some(colon) = l.find(':') else {
                    return Ok(Some(l));
                };
                let key = l[..colon].trim();
                let vals: Vec<String> = l[colon + 1..]
                    .split(',')
                    .map(|v| v.trim().to_string())
                    .collect();
                f(key, &vals)?;
            }
        }
    }
}

/// A decoded atlas page image: RGBA8, rows top-first.
#[derive(Debug, Clone, PartialEq)]
pub struct PageImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl PageImage {
    /// Decode a PNG (the atlas pages' format) to RGBA8.
    pub fn decode_png(bytes: &[u8]) -> Result<PageImage, String> {
        let decoder = png::Decoder::new(std::io::Cursor::new(bytes));
        let mut reader = decoder
            .read_info()
            .map_err(|e| format!("png decode: {e}"))?;
        let size = reader
            .output_buffer_size()
            .ok_or("png decode: unknown output buffer size")?;
        let mut buf = vec![0u8; size];
        let info = reader
            .next_frame(&mut buf)
            .map_err(|e| format!("png decode: {e}"))?;
        buf.truncate(info.buffer_size());
        let rgba = match info.color_type {
            png::ColorType::Rgba => buf,
            png::ColorType::Rgb => {
                let mut out = Vec::with_capacity(info.width as usize * info.height as usize * 4);
                for px in buf.as_chunks::<3>().0 {
                    out.extend_from_slice(px);
                    out.push(255);
                }
                out
            }
            other => return Err(format!("png decode: unsupported colour type {other:?}")),
        };
        Ok(PageImage {
            width: info.width,
            height: info.height,
            rgba,
        })
    }

    /// Texel at integer page coordinates (clamped to edge).
    pub fn texel(&self, x: i32, y: i32) -> [f32; 4] {
        let x = x.clamp(0, self.width.max(1) as i32 - 1) as usize;
        let y = y.clamp(0, self.height.max(1) as i32 - 1) as usize;
        let i = (y * self.width as usize + x) * 4;
        [
            self.rgba[i] as f32 / 255.0,
            self.rgba[i + 1] as f32 / 255.0,
            self.rgba[i + 2] as f32 / 255.0,
            self.rgba[i + 3] as f32 / 255.0,
        ]
    }

    /// Bilinear sample at a page UV (image-space: v down
    /// from the top), clamp-to-edge — the sampling the
    /// pages' `filter:Linear,Linear` declares.
    pub fn sample_bilinear(&self, uv: [f32; 2]) -> [f32; 4] {
        let fx = uv[0] * self.width.max(1) as f32 - 0.5;
        let fy = uv[1] * self.height.max(1) as f32 - 0.5;
        let x0 = fx.floor() as i32;
        let y0 = fy.floor() as i32;
        let tx = fx - x0 as f32;
        let ty = fy - y0 as f32;
        let c00 = self.texel(x0, y0);
        let c10 = self.texel(x0 + 1, y0);
        let c01 = self.texel(x0, y0 + 1);
        let c11 = self.texel(x0 + 1, y0 + 1);
        let mut out = [0.0f32; 4];
        for ch in 0..4 {
            out[ch] = (c00[ch] * (1.0 - tx) + c10[ch] * tx) * (1.0 - ty)
                + (c01[ch] * (1.0 - tx) + c11[ch] * tx) * ty;
        }
        out
    }

    /// Nearest sample at a page UV.
    pub fn sample_nearest(&self, uv: [f32; 2]) -> [f32; 4] {
        let x = (uv[0] * self.width.max(1) as f32).floor() as i32;
        let y = (uv[1] * self.height.max(1) as f32).floor() as i32;
        self.texel(x, y)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINI: &str = "page.png\n\
size:100,200\n\
format:RGBA8888\n\
filter:Linear,Linear\n\
repeat:none\n\
plain\n\
bounds:10,20,30,40\n\
trimmed\n\
bounds:50,60,20,10\n\
offsets:5,7,40,30\n\
spin\n\
bounds:0,100,10,20\n\
offsets:1,2,30,40\n\
rotate:90\n\
flip\n\
bounds:70,100,10,20\n\
offsets:1,2,30,40\n\
rotate:270\n";

    #[test]
    fn parses_pages_and_regions() {
        let atlas = Atlas::parse(MINI).expect("parse");
        assert_eq!(atlas.pages.len(), 1);
        assert_eq!(atlas.pages[0].name, "page.png");
        assert_eq!((atlas.pages[0].width, atlas.pages[0].height), (100, 200));
        assert!(atlas.pages[0].min_linear && atlas.pages[0].mag_linear);
        assert_eq!(atlas.regions.len(), 4);
        let plain = atlas.find_region("plain").expect("plain");
        assert_eq!(
            (plain.x, plain.y, plain.width, plain.height),
            (10, 20, 30, 40)
        );
        assert_eq!((plain.original_width, plain.original_height), (30, 40));
        assert_eq!(plain.degrees, 0);
        let trimmed = atlas.find_region("trimmed").expect("trimmed");
        assert_eq!(
            (
                trimmed.offset_x,
                trimmed.offset_y,
                trimmed.original_width,
                trimmed.original_height
            ),
            (5, 7, 40, 30)
        );
    }

    #[test]
    fn page_uv_degrees_zero_with_trim() {
        let atlas = Atlas::parse(MINI).expect("parse");
        let r = atlas.find_region("trimmed").expect("trimmed");
        // Packed rect's own corners in region space: s from
        // 5/40, t from (30-7-10)/30 .. (30-7)/30.
        let uv = r.page_uv(100, 200, [5.0 / 40.0, (30.0 - 7.0) / 30.0]);
        assert!((uv[0] - 0.50).abs() < 1e-6, "{uv:?}"); // x=50 -> u
        assert!((uv[1] - 0.35).abs() < 1e-6, "{uv:?}"); // (60+10)/200 -> v2
        let uv = r.page_uv(100, 200, [(5.0 + 20.0) / 40.0, (30.0 - 7.0 - 10.0) / 30.0]);
        assert!((uv[0] - 0.70).abs() < 1e-6, "{uv:?}");
        assert!((uv[1] - 0.30).abs() < 1e-6, "{uv:?}");
        // Trim margin is outside the packed sub-rect.
        assert!(!r.packed_contains([0.0, 0.0]));
        assert!(r.packed_contains([0.5, 0.5]));
    }

    #[test]
    fn page_uv_rotated_regions() {
        let atlas = Atlas::parse(MINI).expect("parse");
        let spin = atlas.find_region("spin").expect("spin");
        assert_eq!(spin.degrees, 90);
        // 90°: u2/v2 swap the bounds dimensions.
        assert!((spin.u2 - 0.20).abs() < 1e-6, "{} ", spin.u2); // (0+20)/100
        assert!((spin.v2 - 0.55).abs() < 1e-6, "{}", spin.v2); // (100+10)/200
                                                               // The runtime 90° formula maps region (0,0) off the
                                                               // packed corner by the trim shifts; check the packed
                                                               // sub-rect's near corner lands on (u, v2)-side values
                                                               // derived from the formula, not on intuition.
        let uv = spin.page_uv(100, 200, [0.0, 0.0]);
        let eu = spin.u - (40.0 - 2.0 - 20.0) / 100.0;
        let ev = spin.v - (30.0 - 1.0 - 10.0) / 200.0 + 30.0 / 200.0;
        assert!((uv[0] - eu).abs() < 1e-6, "{uv:?} vs {eu}");
        assert!((uv[1] - ev).abs() < 1e-6, "{uv:?} vs {ev}");
        let flip = atlas.find_region("flip").expect("flip");
        assert_eq!(flip.degrees, 270);
        let uv = flip.page_uv(100, 200, [1.0, 1.0]);
        let eu = flip.u - 2.0 / 100.0 + 0.0;
        let ev = flip.v - 1.0 / 200.0 + 30.0 / 200.0;
        assert!((uv[0] - eu).abs() < 1e-6, "{uv:?} vs {eu}");
        assert!((uv[1] - ev).abs() < 1e-6, "{uv:?} vs {ev}");
    }

    #[test]
    fn page_image_samples() {
        // 2x2 page: red, green / blue, white (rows top-first).
        let img = PageImage {
            width: 2,
            height: 2,
            rgba: vec![
                255, 0, 0, 255, 0, 255, 0, 255, //
                0, 0, 255, 255, 255, 255, 255, 255,
            ],
        };
        assert_eq!(img.sample_nearest([0.25, 0.25]), [1.0, 0.0, 0.0, 1.0]);
        assert_eq!(img.sample_nearest([0.75, 0.75]), [1.0, 1.0, 1.0, 1.0]);
        let mid = img.sample_bilinear([0.5, 0.5]);
        for ch in 0..3 {
            assert!((mid[ch] - 0.5).abs() < 1e-6, "{mid:?}");
        }
    }
}
