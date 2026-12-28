//! Port of `palette_census.py`: median-RGB anchors sampled from the
//! keeper portrait inside recorded probe boxes with recorded filters.

use std::io::Write;
use std::path::Path;

use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

use crate::pyjson;
use crate::{AlbedoError, Result, np_mean, np_median, np_percentile, py_round_i64};

/// (name, (x, y, w, h), filter) probe box.
type Probe<'a> = (&'a str, (usize, usize, usize, usize), &'a str);

/// (name, (x, y, w, h), filter) — the Python `PROBES`, in order.
const PROBES: [Probe<'static>; 17] = [
    ("skin", (196, 96, 10, 8), "all"),
    ("skin_thigh", (162, 340, 12, 20), "all"),
    ("hair", (200, 52, 18, 10), "all"),
    ("hair_shade", (155, 200, 12, 16), "all"),
    ("hair_top", (196, 58, 22, 12), "all"),
    ("iris", (192, 78, 42, 9), "violet2"),
    ("lip", (204, 101, 18, 8), "red"),
    ("cloth_white", (196, 168, 20, 14), "all"),
    ("veil_white", (163, 70, 9, 20), "all"),
    ("garment_black", (206, 380, 16, 30), "all"),
    ("belt_black", (180, 211, 14, 8), "all"),
    ("stocking", (158, 490, 12, 24), "all"),
    ("iron", (128, 252, 14, 20), "all"),
    ("iron_cross", (209, 131, 10, 9), "dark"),
    ("sandal", (128, 572, 16, 10), "dark"),
    ("teeth", (206, 101, 14, 7), "bright"),
    ("lip_deep", (204, 101, 18, 8), "redtop"),
];

fn filt(px: &[[i32; 3]], name: &str) -> Result<Vec<[i32; 3]>> {
    if name == "all" {
        return Ok(px.to_vec());
    }
    let keep: Vec<bool> = match name {
        "violet2" => px
            .iter()
            .map(|p| p[2] >= p[0] && (p[2] - p[1]) >= 4)
            .collect(),
        "violet" => px
            .iter()
            .map(|p| p[2] > p[0] && (p[2] - p[0].min(p[1])) > 25)
            .collect(),
        "redtop" => {
            let d: Vec<f64> = px.iter().map(|p| f64::from(p[0] - p[2])).collect();
            let p75 = np_percentile(&d, 75.0);
            px.iter()
                .zip(d.iter())
                .map(|(p, &dv)| dv >= p75 && p[0] > p[2])
                .collect()
        }
        "dark" => px.iter().map(|p| p[0].max(p[1]).max(p[2]) < 100).collect(),
        "red" => px.iter().map(|p| p[0] > p[2] + 15 && p[0] > p[1]).collect(),
        "bright" => px
            .iter()
            .map(|p| p[0] > 200 && p[1] > 190 && p[2] > 180 && (p[0] - p[2]).abs() < 25)
            .collect(),
        _ => return crate::invalid(format!("unknown filter {name}")),
    };
    let sel: Vec<[i32; 3]> = px
        .iter()
        .zip(keep.iter())
        .filter(|t| *t.1)
        .map(|(p, _)| *p)
        .collect();
    Ok(if sel.is_empty() { px.to_vec() } else { sel })
}

/// Port of `palette_census.py` (module-level script; argv SRC OUT).
pub fn palette_run(src_p: &Path, out_p: &Path, out: &mut dyn Write) -> Result<()> {
    let bytes = std::fs::read(src_p).map_err(|e| crate::io(src_p, &e))?;
    let sha = format!("{:x}", Sha256::digest(&bytes));
    let (wdt, hgt, px) = crate::glb::decode_png_rgb(&bytes)?;
    let pxv: Vec<[i32; 3]> = px
        .chunks_exact(3)
        .map(|c| [i32::from(c[0]), i32::from(c[1]), i32::from(c[2])])
        .collect();
    let w = |s: String, out: &mut dyn Write| -> Result<()> {
        writeln!(out, "{s}").map_err(|e| AlbedoError::Invalid(e.to_string()))
    };
    w(format!("portrait ({wdt}, {hgt}) sha256 {sha}"), out)?;
    let mut anchors = Map::new();
    for (name, (x, y, bw, bh), fname) in PROBES {
        let mut box_px: Vec<[i32; 3]> = Vec::with_capacity(bw * bh);
        for row in y..y + bh {
            for col in x..x + bw {
                box_px.push(pxv[row * wdt + col]);
            }
        }
        let sel = filt(&box_px, fname)?;
        let med: Vec<f64> = (0..3)
            .map(|c| np_median(&sel.iter().map(|p| f64::from(p[c])).collect::<Vec<_>>()))
            .collect();
        let mean: Vec<f64> = (0..3)
            .map(|c| np_mean(&sel.iter().map(|p| f64::from(p[c])).collect::<Vec<_>>()))
            .collect();
        let hex = format!(
            "#{:02X}{:02X}{:02X}",
            py_round_i64(med[0]),
            py_round_i64(med[1]),
            py_round_i64(med[2])
        );
        // Python print(name, hex, 'n=', used, '/', box) spacing.
        w(
            format!("{name} {hex} n= {} / {}", sel.len(), box_px.len()),
            out,
        )?;
        let mut a = Map::new();
        a.insert("hex".into(), json!(hex));
        a.insert("median_rgb".into(), json!(med));
        a.insert("mean_rgb".into(), json!(mean));
        a.insert("box_xywh".into(), json!([x, y, bw, bh]));
        a.insert("filter".into(), json!(fname));
        a.insert("pixels_used".into(), json!(sel.len()));
        a.insert("pixels_box".into(), json!(box_px.len()));
        a.insert("sampleable".into(), json!(sel.len() >= 8));
        a.insert("panel".into(), json!("c1 (top-left), seed 271101"));
        anchors.insert(name.into(), Value::Object(a));
    }
    let mut doc = Map::new();
    doc.insert("source".into(), json!(src_p.display().to_string()));
    doc.insert("anchors".into(), Value::Object(anchors));
    std::fs::write(out_p, pyjson::dumps_indent(&Value::Object(doc), 1, true))
        .map_err(|e| crate::io(out_p, &e))?;
    w(format!("wrote {}", out_p.display()), out)?;
    Ok(())
}
