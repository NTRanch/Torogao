//! The split driver itself: part assignment, occlusion
//! completion, artefact writing. A faithful port of the Python
//! driver's claim order and zone model.

use crate::sha256_hex;
use crate::split::producer::*;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub struct Args {
    pub input: PathBuf,
    pub out_dir: PathBuf,
    pub isnet: Option<PathBuf>,
    pub cascade: Option<PathBuf>,
    pub gate_cmd: Option<String>,
    pub cascade_source: String,
}

#[allow(clippy::too_many_arguments)]
pub fn split(a: &Args) -> Result<(), String> {
    std::fs::create_dir_all(&a.out_dir).map_err(|e| e.to_string())?;
    let raw = std::fs::read(&a.input).map_err(|e| format!("cannot read input: {e}"))?;
    let input_sha = sha256_hex(&raw);
    let dynimg = image::load_from_memory(&raw).map_err(|e| format!("cannot decode input: {e}"))?;
    let rgba = dynimg.to_rgba8();
    let (w, h) = (rgba.width() as usize, rgba.height() as usize);
    let n = w * h;
    let mut img = Img {
        w,
        h,
        rgb: vec![[0; 3]; n],
        alpha: vec![0; n],
    };
    for (i, p) in rgba.pixels().enumerate() {
        img.rgb[i] = [p[0], p[1], p[2]];
        img.alpha[i] = p[3];
    }
    let (w, h) = (img.w, img.h);

    let fg: Mask = img
        .alpha
        .iter()
        .map(|v| *v as i32 > ALPHA_THRESHOLD)
        .collect();
    let fg_any = fg.iter().any(|b| *b);
    let fg_all = fg.iter().all(|b| *b);
    let (sil, sil_source, mut model_block): (Mask, &str, Option<serde_json::Value>);
    if fg_any && !fg_all {
        sil = fg;
        sil_source = "alpha";
        model_block = None;
    } else {
        let mp = a
            .isnet
            .as_ref()
            .ok_or("input has no usable alpha and no --isnet model given")?;
        let (s, verdict, digest) = isnet_silhouette(&img, mp, &a.gate_cmd)?;
        sil = s;
        sil_source = "isnet";
        model_block = Some(serde_json::json!({
            "name": mp.file_name().unwrap().to_string_lossy(),
            "source": "https://huggingface.co/skytnt/anime-seg/resolve/main/isnetis.onnx",
            "sha256": digest, "gate": "model-gate v1.7", "gate_verdict": verdict,
            "used_for": "silhouette",
        }));
    }
    if let Some(mp) = &a.isnet {
        if model_block.is_none() && mp.exists() {
            let digest = sha256_hex(&std::fs::read(mp).map_err(|e| e.to_string())?);
            model_block = Some(serde_json::json!({
                "name": mp.file_name().unwrap().to_string_lossy(),
                "source": "https://huggingface.co/skytnt/anime-seg/resolve/main/isnetis.onnx",
                "sha256": digest, "gate": "model-gate v1.7",
                "gate_verdict": "PASS (recorded at intake; not loaded on the alpha route)",
                "used_for": "none (alpha silhouette)",
            }));
        }
    }
    if !sil.iter().any(|b| *b) {
        return Err("empty silhouette".into());
    }
    let (bx, by, bw, bh) = mask_bbox(&sil, w, h).unwrap();
    let cx = bx as f64 + bw as f64 / 2.0;
    let shoulder_y = by as f64 + HEAD_FRAC * bh as f64;
    let hem_y = by as f64 + HEM_FRAC * bh as f64;
    let mut head_zone = mnew(n);
    for y in by..(by as f64 + HEAD_FRAC * bh as f64) as i32 {
        if y >= 0 && (y as usize) < h {
            for x in 0..w {
                let i = (y as usize) * w + x;
                head_zone[i] = sil[i];
            }
        }
    }
    // Face box: layout prior (see producer module note on the cascade).
    let (fx, fy, fw, fh) = {
        let fw = (bw as f64 * FACE_W_FRAC) as i32;
        let fh = (bh as f64 * HEAD_FRAC) as i32;
        let cxp = bx + bw / 2;
        (cxp - fw / 2, by, fw, fh)
    };
    let fsource = "prior";
    let mut face_rect = mnew(n);
    for y in fy.max(0)..(fy + fh).min(h as i32) {
        for x in fx.max(0)..(fx + fw).min(w as i32) {
            face_rect[(y as usize) * w + x as usize] = true;
        }
    }
    let lum: Vec<f64> = img
        .rgb
        .iter()
        .map(|p| (p[0] as f64 + p[1] as f64 + p[2] as f64) / 3.0)
        .collect();
    let sat: Vec<f64> = img
        .rgb
        .iter()
        .map(|p| *p.iter().max().unwrap() as f64 - *p.iter().min().unwrap() as f64)
        .collect();
    let lab: Vec<[f32; 3]> = img
        .rgb
        .iter()
        .map(|p| rgb_to_lab_u8(p[0], p[1], p[2]))
        .collect();

    let mut owner = vec![-1i32; n];
    for i in 0..n {
        if sil[i] {
            owner[i] = -2;
        }
    }
    let claim = |owner: &mut Vec<i32>, mask: &Mask, name: &str| {
        let z = z_of(name);
        for i in 0..n {
            if mask[i] && owner[i] == -2 {
                owner[i] = z;
            }
        }
    };

    // ---- features inside the face box ----
    let mut feat_all = mnew(n);
    for i in 0..n {
        feat_all[i] =
            sil[i] && face_rect[i] && (lum[i] < DARK_LUM || (sat[i] > SAT_HI && lum[i] < 170.0));
    }
    let mut feat_comps: Vec<Comp> = Vec::new();
    for c in components(&feat_all, w, h) {
        let cb = c.bbox;
        let touches = cb.0 <= fx + 1
            || cb.1 <= fy + 1
            || cb.0 + cb.2 >= fx + fw - 1
            || cb.1 + cb.3 >= fy + fh - 1;
        if touches
            || c.area < FEAT_MIN_AREA
            || c.area as f64 > FEAT_MAX_FRAC * fw as f64 * fh as f64
        {
            continue;
        }
        feat_comps.push(c);
    }
    let band = |c: &Comp, lo: f64, hi: f64| {
        let cy = (c.cent.1 - fy as f64) / fh.max(1) as f64;
        cy >= lo && cy < hi
    };
    let mut eyes: Vec<&Comp> = feat_comps
        .iter()
        .filter(|c| band(c, EYE_BAND.0, EYE_BAND.1) && c.area >= FEAT_MIN_AREA_EYE)
        .collect();
    eyes.sort_by_key(|c| std::cmp::Reverse(c.area));
    eyes.truncate(2);
    for c in &eyes {
        let m = &c.mask;
        claim(
            &mut owner,
            m,
            if c.cent.0 < fx as f64 + fw as f64 / 2.0 {
                "eye_l"
            } else {
                "eye_r"
            },
        );
    }
    let mut brows: Vec<&Comp> = feat_comps
        .iter()
        .filter(|c| band(c, BROW_BAND.0, BROW_BAND.1) && c.bbox.3 <= BROW_MAX_H && c.bbox.2 >= 10)
        .collect();
    brows.sort_by_key(|c| std::cmp::Reverse(c.area));
    brows.truncate(2);
    for c in &brows {
        let m = &c.mask;
        claim(
            &mut owner,
            m,
            if c.cent.0 < fx as f64 + fw as f64 / 2.0 {
                "brow_l"
            } else {
                "brow_r"
            },
        );
    }
    let mouths: Vec<&Comp> = feat_comps
        .iter()
        .filter(|c| band(c, MOUTH_BAND.0, MOUTH_BAND.1))
        .collect();
    if !mouths.is_empty() {
        let m = mouths
            .iter()
            .min_by(|x, y| {
                (x.cent.0 - (fx as f64 + fw as f64 / 2.0))
                    .abs()
                    .partial_cmp(&(y.cent.0 - (fx as f64 + fw as f64 / 2.0)).abs())
                    .unwrap()
            })
            .unwrap();
        let mm = &m.mask;
        claim(&mut owner, mm, "mouth");
    }
    let mut feat_leftover = mnew(n);
    for i in 0..n {
        feat_leftover[i] = feat_all[i] && owner[i] == -2;
    }

    // ---- skin sample ----
    let face_sil: Mask = (0..n).map(|i| face_rect[i] && sil[i]).collect();
    let interior0 = erode(&face_sil, w, h, 2);
    let mut pool_mask: Mask = (0..n)
        .map(|i| interior0[i] && !feat_all[i] && lum[i] > SKIN_MIN_LUM)
        .collect();
    if pool_mask.iter().filter(|b| **b).count() < 40 {
        pool_mask = (0..n).map(|i| interior0[i] && !feat_all[i]).collect();
    }
    let skin_sample = dominant_sample(&img, &pool_mask);
    let skin: Mask = match skin_sample {
        Some(s) => {
            let d = lab_dist_field(&lab, s);
            (0..n)
                .map(|i| sil[i] && (d[i] as f64) < SKIN_LAB_DIST)
                .collect()
        }
        None => mnew(n),
    };
    let mut neck = mnew(n);
    for y in (fy + fh)..((shoulder_y as i32) + 8) {
        if y >= 0 && (y as usize) < h {
            for x in fx.max(0)..(fx + fw).min(w as i32) {
                neck[(y as usize) * w + x as usize] = true;
            }
        }
    }
    let face_claim: Mask = (0..n)
        .map(|i| skin[i] && (head_zone[i] || neck[i]))
        .collect();
    claim(&mut owner, &face_claim, "face");

    // ---- hair ----
    let hair_seed: Mask = (0..n).map(|i| head_zone[i] && owner[i] == -2).collect();
    let mut hair = mnew(n);
    if hair_seed.iter().any(|b| *b) {
        let mut groups: BTreeMap<i64, Vec<[u8; 3]>> = BTreeMap::new();
        for i in 0..n {
            if hair_seed[i] {
                let p = img.rgb[i];
                groups
                    .entry(
                        (p[0] / 32) as i64 * 65536 + (p[1] / 32) as i64 * 256 + (p[2] / 32) as i64,
                    )
                    .or_default()
                    .push(p);
            }
        }
        let mut matched = mnew(n);
        // Python iterates np.unique keys in sorted order; BTreeMap matches.
        for pxs in groups.values() {
            if pxs.len() < HAIR_MIN_CLUSTER {
                continue;
            }
            let centre = median_of(pxs);
            if (centre[0] as f64 + centre[1] as f64 + centre[2] as f64) / 3.0 < HAIR_MIN_LUM {
                continue;
            }
            let d = lab_dist_field(&lab, centre);
            for i in 0..n {
                if sil[i] && (d[i] as f64) < HAIR_LAB_DIST {
                    matched[i] = true;
                }
            }
        }
        for c in components(&matched, w, h) {
            if (0..n).any(|i| c.mask[i] && hair_seed[i]) {
                for i in 0..n {
                    if c.mask[i] {
                        hair[i] = true;
                    }
                }
            }
        }
    }
    let face_d6 = dilate(&face_rect, w, h, 6);
    let hair_front_m: Mask = (0..n)
        .map(|i| hair[i] && (face_d6[i] || feat_leftover[i]))
        .collect();
    claim(&mut owner, &hair_front_m, "hair_front");
    let hair_rest: Mask = (0..n).map(|i| hair[i] && owner[i] == -2).collect();
    claim(&mut owner, &hair_rest, "hair_back");
    claim(&mut owner, &feat_leftover, "hair_front");

    // ---- accessory ----
    let rest: Mask = (0..n).map(|i| owner[i] == -2).collect();
    if rest.iter().any(|b| *b) {
        let mut comps = components(&rest, w, h);
        comps.sort_by_key(|c| std::cmp::Reverse(c.area));
        for (idx, c) in comps.iter().enumerate() {
            if idx == 0 {
                continue;
            }
            if c.area >= ACC_MIN_AREA {
                let m = &c.mask;
                claim(&mut owner, m, "accessory");
            }
        }
    }

    // ---- arms / clothes / legs ----
    let torso_l = cx - TORSO_HALF_FRAC * bw as f64;
    let torso_r = cx + TORSO_HALF_FRAC * bw as f64;
    let mut arm_band = mnew(n);
    let mut yyv = vec![0i32; n];
    let mut xxv = vec![0i32; n];
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            yyv[i] = y as i32;
            xxv[i] = x as i32;
            let side = (x as f64) < torso_l || (x as f64) > torso_r;
            arm_band[i] = side
                && (y as f64) >= shoulder_y - ARM_TOP_SLACK as f64
                && (y as f64) < hem_y + ARM_BELOW_HEM as f64;
        }
    }
    let arm_claim: Mask = (0..n)
        .map(|i| arm_band[i] && (yyv[i] as f64) < hem_y)
        .collect();
    claim(&mut owner, &arm_claim, "arm_l");
    let zl = z_of("arm_l");
    let zr = z_of("arm_r");
    for i in 0..n {
        if owner[i] == zl && (xxv[i] as f64) >= cx {
            owner[i] = zr;
        }
    }
    for i in 0..n {
        if arm_band[i] && (yyv[i] as f64) >= hem_y && skin[i] && owner[i] == -2 {
            owner[i] = if (xxv[i] as f64) < cx { zl } else { zr };
        }
    }
    let legs_claim: Mask = (0..n)
        .map(|i| (yyv[i] as f64) >= hem_y && owner[i] == -2)
        .collect();
    claim(&mut owner, &legs_claim, "legs");
    let clothes_claim: Mask = (0..n).map(|i| owner[i] == -2).collect();
    claim(&mut owner, &clothes_claim, "clothes");
    for i in 0..n {
        if owner[i] == -2 {
            if (yyv[i] as f64) >= hem_y {
                owner[i] = z_of("legs");
            } else if (yyv[i] as f64) < shoulder_y {
                owner[i] = z_of("hair_back");
            } else {
                owner[i] = z_of("clothes");
            }
        }
    }

    let visible: BTreeMap<&str, Mask> = crate::TAXONOMY
        .iter()
        .map(|name| {
            (
                *name,
                (0..n).map(|i| owner[i] == z_of(name)).collect::<Mask>(),
            )
        })
        .collect();

    // ---- occlusion completion zones ----
    let owner_z: Vec<i32> = owner
        .iter()
        .map(|o| if *o >= 0 { *o } else { -1 })
        .collect();
    let or = |a: &Mask, b: &Mask| -> Mask { (0..n).map(|i| a[i] || b[i]).collect() };
    let mut zones: BTreeMap<&str, Mask> = BTreeMap::new();
    {
        let hb_hf: Mask = (0..n)
            .map(|i| visible["hair_back"][i] || visible["hair_front"][i])
            .collect();
        zones.insert(
            "hair_back",
            or(&head_zone, &dilate(&hb_hf, w, h, zone_pad("hair_back"))),
        );
    }
    {
        let mut lz = mnew(n);
        if let Some(bb) = mask_bbox(&visible["legs"], w, h) {
            let lx0 = (bb.0 - 70).max(0);
            let lx1 = (bb.0 + bb.2 + 70).min(w as i32);
            for y in (shoulder_y as i32)..(h as i32) {
                if y >= 0 {
                    for x in lx0..lx1 {
                        lz[(y as usize) * w + x as usize] = true;
                    }
                }
            }
        }
        let hem_band: Mask = (0..n).map(|i| (yyv[i] as f64) >= hem_y - 24.0).collect();
        let z1 = or(&lz, &hem_band);
        zones.insert(
            "legs",
            or(&z1, &dilate(&visible["legs"], w, h, zone_pad("legs"))),
        );
    }
    for s in ["arm_l", "arm_r"] {
        zones.insert(s, dilate_bbox(&visible[s], zone_pad(s), w, h));
    }
    {
        let mut cz = mnew(n);
        for y in (fy + fh - 8).max(0)..((hem_y as i32) + 40).min(h as i32) {
            for x in bx..(bx + bw).min(w as i32) {
                cz[(y as usize) * w + x as usize] = true;
            }
        }
        zones.insert(
            "clothes",
            or(&cz, &dilate(&visible["clothes"], w, h, zone_pad("clothes"))),
        );
    }
    {
        let z1 = or(&head_zone, &dilate(&face_rect, w, h, zone_pad("face")));
        zones.insert(
            "face",
            or(&z1, &dilate(&visible["face"], w, h, zone_pad("face"))),
        );
    }
    for f in ["eye_l", "eye_r", "brow_l", "brow_r", "mouth"] {
        zones.insert(f, dilate(&face_rect, w, h, zone_pad(f)));
    }
    {
        let z1 = or(
            &head_zone,
            &dilate(&visible["hair_front"], w, h, zone_pad("hair_front")),
        );
        zones.insert("hair_front", or(&z1, &dilate(&face_rect, w, h, 16)));
    }
    {
        let z1 = or(
            &head_zone,
            &dilate(&visible["accessory"], w, h, zone_pad("accessory")),
        );
        let z2 = or(&z1, &dilate_bbox(&visible["arm_l"], 36, w, h));
        zones.insert(
            "accessory",
            or(&z2, &dilate_bbox(&visible["arm_r"], 36, w, h)),
        );
    }

    // ---- write layers ----
    let mut layers_json = Vec::new();
    for name in crate::TAXONOMY {
        let z = z_of(name);
        let vis = &visible[name];
        let mut comp_mask = mnew(n);
        for i in 0..n {
            comp_mask[i] = vis[i] || (sil[i] && zones[name][i] && owner_z[i] > z);
        }
        let mut out_rgb: Vec<[u8; 3]> = vec![[0; 3]; n];
        for i in 0..n {
            if vis[i] {
                out_rgb[i] = img.rgb[i];
            }
        }
        let only: Mask = (0..n).map(|i| comp_mask[i] && !vis[i]).collect();
        if vis.iter().any(|b| *b) && only.iter().any(|b| *b) {
            if let Some(med) = median_of_pixels(&img, vis) {
                for i in 0..n {
                    if only[i] {
                        out_rgb[i] = med;
                    }
                }
                diffusion_fill(&mut out_rgb, &only, w, h);
            }
        }
        let comp_file = format!("{name}.png");
        let vis_file = format!("{name}.visible.png");
        write_rgba(&a.out_dir.join(&comp_file), w, h, &out_rgb, &comp_mask)?;
        let vis_rgb: Vec<[u8; 3]> = (0..n)
            .map(|i| if vis[i] { img.rgb[i] } else { [0; 3] })
            .collect();
        write_rgba(&a.out_dir.join(&vis_file), w, h, &vis_rgb, vis)?;
        let bb = mask_bbox(vis, w, h);
        layers_json.push(serde_json::json!({
            "name": name, "z": z, "file": comp_file,
            "sha256": sha256_hex(&std::fs::read(a.out_dir.join(&comp_file)).map_err(|e| e.to_string())?),
            "visible_file": vis_file,
            "visible_sha256": sha256_hex(&std::fs::read(a.out_dir.join(&vis_file)).map_err(|e| e.to_string())?),
            "visible_px": vis.iter().filter(|b| **b).count(),
            "completed_px": comp_mask.iter().filter(|b| **b).count(),
            "bbox": bb.map(|b| vec![b.0, b.1, b.2, b.3]),
        }));
    }
    std::fs::copy(&a.input, a.out_dir.join("input.png")).map_err(|e| e.to_string())?;
    let cascade_sha = match &a.cascade {
        Some(c) if c.exists() => Some(sha256_hex(&std::fs::read(c).map_err(|e| e.to_string())?)),
        _ => None,
    };
    let mut manifest = serde_json::json!({
        "format": "layersplit/1",
        "input": {"file": "input.png", "sha256": input_sha, "width": w, "height": h},
        "silhouette_source": sil_source,
        "face_source": fsource,
        "model": model_block,
        "cascade": {"name": "lbpcascade_animeface.xml", "source": a.cascade_source, "sha256": cascade_sha},
        "constants": constants_json(),
        "layers": layers_json,
        "audit": null,
    });
    if sil_source == "isnet" {
        let mut simg_rgb = vec![[0u8; 3]; n];
        let _ = &mut simg_rgb;
        write_rgba(
            &a.out_dir.join("silhouette.png"),
            w,
            h,
            &vec![[0; 3]; n],
            &sil,
        )?;
        manifest["silhouette_file"] = serde_json::json!("silhouette.png");
        manifest["silhouette_sha256"] = serde_json::json!(sha256_hex(
            &std::fs::read(a.out_dir.join("silhouette.png")).map_err(|e| e.to_string())?
        ));
    }
    std::fs::write(
        a.out_dir.join("layersplit.json"),
        serde_json::to_string_pretty(&manifest).unwrap(),
    )
    .map_err(|e| e.to_string())?;
    println!(
        "split: silhouette_source={sil_source} face_source={fsource} silhouette_px={} canvas={w}x{h}",
        sil.iter().filter(|b| **b).count()
    );
    Ok(())
}

fn median_of(pxs: &[[u8; 3]]) -> [u8; 3] {
    let mut out = [0u8; 3];
    for c in 0..3 {
        let mut v: Vec<u8> = pxs.iter().map(|p| p[c]).collect();
        v.sort_unstable();
        out[c] = if v.len() % 2 == 1 {
            v[v.len() / 2]
        } else {
            ((v[v.len() / 2 - 1] as f32 + v[v.len() / 2] as f32) / 2.0).round() as u8
        };
    }
    out
}
fn median_of_pixels(img: &Img, mask: &Mask) -> Option<[u8; 3]> {
    let pxs: Vec<[u8; 3]> = (0..mask.len())
        .filter(|i| mask[*i])
        .map(|i| img.rgb[i])
        .collect();
    if pxs.is_empty() {
        None
    } else {
        Some(median_of(&pxs))
    }
}
fn write_rgba(
    path: &Path,
    w: usize,
    h: usize,
    rgb: &[[u8; 3]],
    alpha_mask: &Mask,
) -> Result<(), String> {
    let mut buf = image::RgbaImage::new(w as u32, h as u32);
    for i in 0..w * h {
        buf.put_pixel(
            (i % w) as u32,
            (i / w) as u32,
            image::Rgba([
                rgb[i][0],
                rgb[i][1],
                rgb[i][2],
                if alpha_mask[i] { 255 } else { 0 },
            ]),
        );
    }
    buf.save(path)
        .map_err(|e| format!("write {}: {e}", path.display()))
}
fn constants_json() -> serde_json::Value {
    let mut z = serde_json::Map::new();
    for (i, name) in crate::TAXONOMY.iter().enumerate() {
        z.insert(name.to_string(), serde_json::json!(i));
    }
    let mut zp = serde_json::Map::new();
    for name in crate::TAXONOMY {
        zp.insert(name.to_string(), serde_json::json!(zone_pad(name)));
    }
    serde_json::json!({
        "ALPHA_THRESHOLD": ALPHA_THRESHOLD, "HEAD_FRAC": HEAD_FRAC, "FACE_W_FRAC": FACE_W_FRAC,
        "EYE_BAND": [EYE_BAND.0, EYE_BAND.1], "BROW_BAND": [BROW_BAND.0, BROW_BAND.1],
        "MOUTH_BAND": [MOUTH_BAND.0, MOUTH_BAND.1], "DARK_LUM": DARK_LUM, "SAT_HI": SAT_HI,
        "FEAT_MIN_AREA": FEAT_MIN_AREA, "FEAT_MAX_FRAC": FEAT_MAX_FRAC,
        "FEAT_MIN_AREA_EYE": FEAT_MIN_AREA_EYE, "BROW_MAX_H": BROW_MAX_H,
        "SKIN_MIN_LUM": SKIN_MIN_LUM, "SKIN_LAB_DIST": SKIN_LAB_DIST,
        "HAIR_LAB_DIST": HAIR_LAB_DIST, "HAIR_MIN_CLUSTER": HAIR_MIN_CLUSTER,
        "HAIR_MIN_LUM": HAIR_MIN_LUM, "HEM_FRAC": HEM_FRAC, "TORSO_HALF_FRAC": TORSO_HALF_FRAC,
        "ARM_TOP_SLACK": ARM_TOP_SLACK, "ARM_BELOW_HEM": ARM_BELOW_HEM, "ACC_MIN_AREA": ACC_MIN_AREA,
        "INPAINT_RADIUS": 3, "ZONE_PAD": zp, "ISNET_SIZE": ISNET_SIZE,
        "ISNET_MEAN": [ISNET_MEAN[0], ISNET_MEAN[1], ISNET_MEAN[2]], "Z": z,
    })
}
