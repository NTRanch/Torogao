//! Port of `tools/foundry/template_to_spec.py`: the
//! proportion-template/1 + foundry-delta/1 -> foundry spec
//! converter. Pure function of its inputs; output is byte-identical
//! to the Python original under `pyjson::dumps` (the gate asserts
//! determinism by converting twice and comparing bytes).

use crate::pyjson::*;
use serde_json::Value;

pub const CANON_H: f64 = 1.68;

const TORSO_Z: [f64; 12] = [
    1.452, 1.44, 1.415, 1.375, 1.33, 1.28, 1.235, 1.185, 1.135, 1.08, 0.99, 0.94,
];
const PELVIS_Z: [f64; 7] = [0.97, 0.94, 0.91, 0.875, 0.845, 0.815, 0.782];
const HEAD_ZN: [(f64, i64); 13] = [
    (1.452, 24),
    (1.462, 32),
    (1.478, 32),
    (1.50, 32),
    (1.53, 32),
    (1.56, 32),
    (1.585, 32),
    (1.605, 32),
    (1.625, 32),
    (1.643, 32),
    (1.657, 32),
    (1.668, 32),
    (1.676, 32),
];
const LEG_Z: [f64; 13] = [
    0.9, 0.82, 0.74, 0.64, 0.55, 0.475, 0.4, 0.34, 0.26, 0.17, 0.095, 0.055, 0.03,
];
const HEAD_CAP_Z: f64 = 1.684;
const PELVIS_CAP_Z: f64 = 0.772;
const SHOE_BELOW_Z: f64 = 0.06;
const PHALANGE_SPLIT: [f64; 3] = [0.46, 0.31, 0.23];
const FINGER_MAP: [(&str, &str); 5] = [
    ("finger_01", "thumb"),
    ("finger_02", "index"),
    ("finger_03", "middle"),
    ("finger_04", "ring"),
    ("finger_05", "pinky"),
];

fn leg_foot_row(z: f64) -> (f64, f64, f64) {
    if z == 0.095 {
        (0.03, 0.032, 0.0)
    } else if z == 0.055 {
        (0.031, 0.045, -0.03)
    } else {
        (0.03, 0.058, -0.062)
    }
}

const FACE_JSON: &str = r#"{"brow_z": 1.604, "eye_x": 0.0325, "eye_z": 1.578, "eyeball_centre_y": -0.0414, "eyeball_r": 0.0128, "iris_r": 0.0062, "mouth_z": 1.514, "pupil_r": 0.003}"#;
const MORPHS_JSON: &str = r#"["Fac_Eye_Close", "Fac_Eye_L_Open", "Fac_Eye_R_Open", "Fac_Eye_L_Wink", "Fac_Eye_R_Wink", "Fac_Eye_HalfClose", "Fac_Eye_Sad", "Fac_Eye_Angry", "Fac_Eye_MidUp", "Fac_Eye_MidDown", "Fac_Eye_LowlidUp", "Fac_Ebr_Up", "Fac_Ebr_Down", "Fac_Ebr_Angry", "Fac_Ebr_Sad", "Fac_Ebr_Relax", "Fac_Mth_Aa", "Fac_Mth_Ii", "Fac_Mth_Uu", "Fac_Mth_Ee", "Fac_Mth_Oo", "Fac_Mth_Talk", "Fac_Mth_Laugh", "Fac_Mth_Shout", "Fac_Mth_Triangle", "Fac_Mth_Smile", "Fac_Mth_Open", "Fac_Mth_L_Up", "Fac_Mth_L_Down", "Fac_Mth_L_In", "Fac_Mth_L_Out", "Fac_Mth_R_Up", "Fac_Mth_R_Down", "Fac_Mth_R_In", "Fac_Mth_R_Out", "Fac_Pupil_Heart"]"#;
const PALETTE_JSON: &str = r#"{"Skin": [0.953, 0.851, 0.776, 1.0], "Lip": [0.72, 0.36, 0.42, 1.0], "Sclera": [0.949, 0.957, 1.0, 1.0], "Iris": [0.83, 0.07, 0.11, 1], "Pupil": [0.16, 0.02, 0.04, 1], "Lash": [0.1, 0.09, 0.12, 1], "Brow": [0.55, 0.52, 0.58, 1], "Teeth": [0.969, 0.969, 0.949, 1.0], "Mouth": [0.361, 0.141, 0.188, 1.0], "Hair": [0.905, 0.89, 0.94, 1], "Shoe": [0.063, 0.051, 0.078, 1.0]}"#;
const HAND_MECH_JSON: &str = r#"{"joint_curl_deg": [4.0, 5.0], "flare": 1.18, "wrist_ring_segments": 12, "finger_ring_segments": 12, "palm_length": 0.082, "palm_half_width": 0.036, "palm_half_thick": 0.013}"#;

fn jget<'a>(v: &'a Value, key: &str) -> &'a Value {
    v.as_object().unwrap().get(key).unwrap()
}

fn jf(v: &Value, key: &str) -> f64 {
    as_f64(jget(v, key))
}

/// Linear interp over rows sorted by row[0]; clamps at the ends.
/// Returns the interpolated values for the given column indices.
pub fn interp(rows: &[Vec<f64>], x: f64, cols: &[usize]) -> Vec<f64> {
    if x <= rows[0][0] {
        return cols.iter().map(|c| rows[0][*c]).collect();
    }
    if x >= rows[rows.len() - 1][0] {
        return cols.iter().map(|c| rows[rows.len() - 1][*c]).collect();
    }
    for i in 0..rows.len() - 1 {
        let (a, b) = (&rows[i], &rows[i + 1]);
        if a[0] <= x && x <= b[0] {
            let t = if b[0] == a[0] {
                0.0
            } else {
                (x - a[0]) / (b[0] - a[0])
            };
            return cols.iter().map(|c| a[*c] + t * (b[*c] - a[*c])).collect();
        }
    }
    unreachable!("interp: no bracket")
}

pub fn ellipse_perimeter(a: f64, b: f64) -> f64 {
    if a <= 0.0 || b <= 0.0 {
        return 0.0;
    }
    std::f64::consts::PI * (3.0 * (a + b) - ((3.0 * a + b) * (a + 3.0 * b)).sqrt())
}

fn rot_x_neg(v: [f64; 3], ang: f64) -> [f64; 3] {
    let ax = [-1.0, 0.0, 0.0];
    let (c, s) = (ang.cos(), ang.sin());
    let dot = ax[0] * v[0] + ax[1] * v[1] + ax[2] * v[2];
    let cross = [
        ax[1] * v[2] - ax[2] * v[1],
        ax[2] * v[0] - ax[0] * v[2],
        ax[0] * v[1] - ax[1] * v[0],
    ];
    [
        v[0] * c + cross[0] * s + ax[0] * dot * (1.0 - c),
        v[1] * c + cross[1] * s + ax[1] * dot * (1.0 - c),
        v[2] * c + cross[2] * s + ax[2] * dot * (1.0 - c),
    ]
}

fn finger_tip(base: &[f64; 3], axis: [f64; 3], lengths: [f64; 3], curl_deg: &[f64]) -> [f64; 3] {
    let d0 = axis;
    let d1 = rot_x_neg(d0, curl_deg[0].to_radians());
    let d2 = rot_x_neg(d1, curl_deg[1].to_radians());
    let mut tip = *base;
    for (d, ln) in [(d0, lengths[0]), (d1, lengths[1]), (d2, lengths[2])] {
        for i in 0..3 {
            tip[i] += d[i] * ln;
        }
    }
    tip
}

fn solve_finger(
    base: &[f64; 3],
    axis: [f64; 3],
    length_total: f64,
    tip_target: f64,
    curl_deg: &[f64],
) -> Vec<f64> {
    let dist = |scale: f64| -> f64 {
        let lengths = [
            PHALANGE_SPLIT[0] * length_total * scale,
            PHALANGE_SPLIT[1] * length_total * scale,
            PHALANGE_SPLIT[2] * length_total * scale,
        ];
        let tip = finger_tip(base, axis, lengths, curl_deg);
        (tip[0] * tip[0] + tip[1] * tip[1] + tip[2] * tip[2]).sqrt()
    };
    let (mut lo, mut hi) = (0.0f64, 4.0f64);
    for _ in 0..60 {
        let mid = (lo + hi) / 2.0;
        if dist(mid) < tip_target {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    let scale = (lo + hi) / 2.0;
    PHALANGE_SPLIT
        .iter()
        .map(|s| round5(s * length_total * scale))
        .collect()
}

fn rows_of(v: &Value) -> Vec<Vec<f64>> {
    rows_f64(v)
}

/// Python `sorted(rows, key=lambda r: r[0])` — stable, key-only.
fn sorted_rows(mut rows: Vec<Vec<f64>>) -> Vec<Vec<f64>> {
    rows.sort_by(|a, b| a[0].partial_cmp(&b[0]).unwrap());
    rows
}

/// Python `sorted(rows)` on rows — full lexicographic row order.
fn sorted_rows_full(mut rows: Vec<Vec<f64>>) -> Vec<Vec<f64>> {
    rows.sort_by(|a, b| {
        for (x, y) in a.iter().zip(b.iter()) {
            match x.partial_cmp(y).unwrap() {
                std::cmp::Ordering::Equal => continue,
                o => return o,
            }
        }
        a.len().cmp(&b.len())
    });
    rows
}

pub fn convert(template: &Value, delta: &Value) -> Value {
    let sex = jget(template, "sex").as_str().unwrap().to_string();
    let stature = jf(delta, "stature_m");
    let zs = stature / CANON_H;
    let rs = delta
        .as_object()
        .unwrap()
        .get("radial_scale")
        .map(as_f64)
        .unwrap_or(zs);
    let ratios = jget(template, "ratios");
    let joints = jget(template, "joints");
    let ratio = |k: &str| jf(ratios, k);
    let mut notes: Vec<Value> = Vec::new();

    // ---- torso table z-warp
    let traw = sorted_rows(rows_of(jget(template, "torso_sections")));
    let table_perim = |row: &Vec<f64>| ellipse_perimeter(row[1], row[2]);
    let extremum = |rows: &[Vec<f64>], lo: f64, hi: f64, mode_max: bool| -> f64 {
        let mut best: Option<&Vec<f64>> = None;
        for r in rows {
            if lo <= r[0] && r[0] <= hi {
                best = Some(match best {
                    None => r,
                    Some(b) => {
                        if (mode_max && table_perim(r) > table_perim(b))
                            || (!mode_max && table_perim(r) < table_perim(b))
                        {
                            r
                        } else {
                            b
                        }
                    }
                });
            }
        }
        best.unwrap()[0]
    };
    let mut warp_pts: Vec<Vec<f64>> = vec![
        vec![traw[0][0], traw[0][0]],
        vec![extremum(&traw, 0.48, 0.60, true), ratio("hip_station")],
        vec![extremum(&traw, 0.58, 0.72, false), ratio("waist_station")],
        vec![extremum(&traw, 0.70, 0.83, true), ratio("bust_station")],
        vec![traw[traw.len() - 1][0], traw[traw.len() - 1][0]],
    ];
    warp_pts.sort_by(|a, b| {
        a[0].partial_cmp(&b[0])
            .unwrap()
            .then(a[1].partial_cmp(&b[1]).unwrap())
    });
    let mono = (0..warp_pts.len() - 1).all(|i| warp_pts[i + 1][1] > warp_pts[i][1]);
    let (tsec, torso_z_warp): (Vec<Vec<f64>>, Value) = if mono {
        let warp_z = |z: f64| interp(&warp_pts, z, &[1])[0];
        let warped: Vec<Vec<f64>> = traw
            .iter()
            .map(|r| {
                let mut nr = vec![warp_z(r[0])];
                nr.extend_from_slice(&r[1..]);
                nr
            })
            .collect();
        (
            sorted_rows(warped),
            arr(warp_pts
                .iter()
                .map(|p| farr(&[round5(p[0]), round5(p[1])]))
                .collect()),
        )
    } else {
        notes.push(strv(
            "torso z-warp skipped: control points not monotonic for this template",
        ));
        (traw.clone(), Value::Null)
    };

    let torso_at = |z_c: f64| -> Vec<f64> {
        let v = interp(&tsec, z_c / CANON_H, &[1, 2, 4]);
        vec![
            round5(z_c),
            round5(v[0] * CANON_H),
            round5(v[1] * CANON_H),
            round5(v[2] * CANON_H),
        ]
    };
    let mut torso: Vec<Vec<f64>> = TORSO_Z.iter().map(|z| torso_at(*z)).collect();
    let nb = jget(template, "neck_band");
    let neck_factor = ratio("neck_girth") / ellipse_perimeter(jf(nb, "rx"), jf(nb, "ry"));
    torso[0] = vec![
        round5(TORSO_Z[0]),
        round5(jf(nb, "rx") * CANON_H * neck_factor),
        round5(jf(nb, "ry") * CANON_H * neck_factor),
        torso[0][3],
    ];
    notes.push(strv(&format!(
        "torso top row radii from the template neck_band (station z={:.4}); torso/pelvis cy from the template y_off (canonical specs carry cy=0)",
        jf(nb, "z")
    )));
    let mut pelvis: Vec<Vec<f64>> = PELVIS_Z.iter().map(|z| torso_at(*z)).collect();

    // ---- station anchoring
    let table_girth_at = |torso: &[Vec<f64>], pelvis: &[Vec<f64>], station_frac: f64| -> f64 {
        let z_c = station_frac * CANON_H;
        let mut rows: Vec<Vec<f64>> = torso.iter().chain(pelvis.iter()).cloned().collect();
        rows.sort_by(|a, b| a[0].partial_cmp(&b[0]).unwrap());
        let v = interp(&rows, z_c, &[1, 2]);
        ellipse_perimeter(v[0], v[1]) / CANON_H
    };
    let mut anchors_pairs: Vec<(&str, Value)> = Vec::new();
    let mut bust_contrib: Option<f64> = None;
    for (name, skey, gkey) in [
        ("bust", "bust_station", "bust_girth"),
        ("waist", "waist_station", "waist_girth"),
        ("hip", "hip_station", "hip_girth"),
    ] {
        let sf = ratio(skey);
        let mut target = ratio(gkey);
        if name == "bust" {
            let amp_f = ratios
                .as_object()
                .unwrap()
                .get("breast_amp_depth")
                .map(as_f64)
                .unwrap_or(0.0);
            if amp_f > 0.0 {
                let v = interp(&tsec, sf, &[1, 2]);
                let contrib = 0.8
                    * (ellipse_perimeter(v[0], v[1] + amp_f / 2.0) - ellipse_perimeter(v[0], v[1]));
                target -= contrib;
                bust_contrib = Some(round5(contrib));
            }
        }
        let factor = target / table_girth_at(&torso, &pelvis, sf);
        if name == "bust" {
            if let Some(c) = bust_contrib {
                anchors_pairs.push(("bust_displacement_contribution", fnum(c)));
            }
        }
        anchors_pairs.push((
            name,
            obj(vec![
                ("station_frac", fnum(round5(sf))),
                ("factor", fnum(round5(factor))),
            ]),
        ));
        for rows in [&mut torso, &mut pelvis] {
            for row in rows.iter_mut() {
                let d = (row[0] / CANON_H - sf).abs();
                if d < 0.045 {
                    let w = (std::f64::consts::PI / 2.0 * d / 0.045).cos().powi(2);
                    let f = 1.0 + (factor - 1.0) * w;
                    row[1] = round5(row[1] * f);
                    row[2] = round5(row[2] * f);
                }
            }
        }
    }
    anchors_pairs.push((
        "neck",
        obj(vec![
            ("station_frac", fnum(round5(jf(nb, "z")))),
            ("factor", fnum(round5(neck_factor))),
        ]),
    ));
    let station_anchors = obj(anchors_pairs);

    // ---- limb profile anchoring
    let ls = jget(template, "limb_stations");
    let bandmax_perim = |stations: &[Vec<f64>], t0: f64, t1: f64| -> f64 {
        let ss = sorted_rows_full(stations.to_vec());
        let mut best = f64::NEG_INFINITY;
        for i in 0..26 {
            let t = t0 + (t1 - t0) * (i as f64) / 25.0;
            let v = interp(&ss, t, &[1, 2]);
            best = best.max(ellipse_perimeter(v[0], v[1]));
        }
        best
    };
    let band_argmax = |stations: &[Vec<f64>], t0: f64, t1: f64| -> f64 {
        let ss = sorted_rows_full(stations.to_vec());
        let mut best: Option<(f64, f64)> = None;
        for i in 0..26 {
            let t = t0 + (t1 - t0) * (i as f64) / 25.0;
            let v = interp(&ss, t, &[1, 2]);
            let p = ellipse_perimeter(v[0], v[1]);
            best = Some(match best {
                None => (p, t),
                Some(b) => {
                    if (p, t) > b {
                        (p, t)
                    } else {
                        b
                    }
                }
            });
        }
        best.unwrap().1
    };
    let anchor_profile =
        |stations: &[Vec<f64>], factor: f64, t_star: f64, hw: f64| -> Vec<Vec<f64>> {
            stations
                .iter()
                .map(|row| {
                    let (t, ru, rw) = (row[0], row[1], row[2]);
                    let d = (t - t_star).abs();
                    let f = if d < hw {
                        let w = (std::f64::consts::PI / 2.0 * d / hw).cos().powi(2);
                        1.0 + (factor - 1.0) * w
                    } else {
                        1.0
                    };
                    vec![t, ru * f, rw * f]
                })
                .collect()
        };
    let mut anchored: std::collections::HashMap<String, Vec<Vec<f64>>> =
        std::collections::HashMap::new();
    let mut prof_anchor_pairs: Vec<(&str, Value)> = Vec::new();
    for (seg, gkey, band, hw) in [
        ("upper_arm", "upper_arm_girth", (0.35, 0.65), 0.35),
        ("forearm", "forearm_girth", (0.35, 0.65), 0.35),
        ("thigh", "thigh_girth", (0.35, 0.6), 0.30),
    ] {
        let stations = rows_of(jget(ls, seg));
        let f = ratio(gkey) / bandmax_perim(&stations, band.0, band.1);
        let t_star = band_argmax(&stations, band.0, band.1);
        anchored.insert(seg.to_string(), anchor_profile(&stations, f, t_star, hw));
        prof_anchor_pairs.push((
            seg,
            obj(vec![
                ("factor", fnum(round5(f))),
                ("t_star", fnum(round5(t_star))),
            ]),
        ));
    }
    let sh = sorted_rows_full(rows_of(jget(ls, "shank")));
    let f_calf = ratio("calf_girth") / bandmax_perim(&sh, 0.1, 0.6);
    let f_ankle = ratio("ankle_girth") / bandmax_perim(&sh, 0.85, 1.0);
    let f_pts: Vec<Vec<f64>> = vec![
        vec![0.0, 1.0],
        vec![0.3, f_calf],
        vec![0.925, f_ankle],
        vec![1.0, f_ankle],
    ];
    anchored.insert(
        "shank".to_string(),
        sh.iter()
            .map(|row| {
                let f = interp(&f_pts, row[0], &[1])[0];
                vec![row[0], row[1] * f, row[2] * f]
            })
            .collect(),
    );
    prof_anchor_pairs.push((
        "shank",
        obj(vec![
            ("calf_factor", fnum(round5(f_calf))),
            ("ankle_factor", fnum(round5(f_ankle))),
        ]),
    ));
    let profile_anchors = obj(prof_anchor_pairs);

    // ---- head
    let hsec = sorted_rows(rows_of(jget(template, "head_sections")));
    let mut head: Vec<Value> = Vec::new();
    for (z_c, n) in HEAD_ZN {
        let v = interp(&hsec, z_c / CANON_H, &[1, 2, 4]);
        head.push(arr(vec![
            fnum(round5(z_c)),
            fnum(round5(v[0] * CANON_H)),
            fnum(round5(v[1] * CANON_H)),
            fnum(round5(v[2] * CANON_H)),
            Value::from(n),
        ]));
    }

    // ---- legs
    let j3 = |k: &str| -> [f64; 3] {
        let v = vec_f64(jget(joints, k));
        [v[0], v[1], v[2]]
    };
    let (hip_j, knee_j, ankle_j) = (j3("hip_L"), j3("knee_L"), j3("ankle_L"));
    let z_profile = |a: [f64; 3], b: [f64; 3], stations: &[Vec<f64>]| -> Vec<Vec<f64>> {
        let mut pts: Vec<Vec<f64>> = stations
            .iter()
            .map(|row| vec![a[2] + row[0] * (b[2] - a[2]), row[1], row[2]])
            .collect();
        pts.sort_by(|x, y| {
            x[0].partial_cmp(&y[0])
                .unwrap()
                .then(x[1].partial_cmp(&y[1]).unwrap())
                .then(x[2].partial_cmp(&y[2]).unwrap())
        });
        pts
    };
    let mut leg_profile = z_profile(hip_j, knee_j, &anchored["thigh"]);
    leg_profile.extend(z_profile(knee_j, ankle_j, &anchored["shank"]));
    // Python: leg_profile.sort(key=lambda p: p[0]) — stable, key-only
    leg_profile.sort_by(|x, y| x[0].partial_cmp(&y[0]).unwrap());
    let mut leg_secs: Vec<Value> = Vec::new();
    for z_c in LEG_Z {
        let f = z_c / CANON_H;
        if f >= ankle_j[2] {
            let v = interp(&leg_profile, f, &[1, 2]);
            leg_secs.push(farr(&[
                round5(z_c),
                round5(v[0] * CANON_H),
                round5(v[1] * CANON_H),
                0.0,
            ]));
        } else {
            let (rx, ry, cy) = leg_foot_row(z_c);
            leg_secs.push(farr(&[round5(z_c), round5(rx), round5(ry), round5(cy)]));
        }
    }
    notes.push(strv(
        "leg rows below the template ankle station carry the canonical foot rows (factory-fixed foot geometry; see fixed deltas)",
    ));
    let leg = obj(vec![
        ("hip_x", fnum(round5(hip_j[0].abs() * CANON_H))),
        ("ring_segments", Value::from(16)),
        ("sections", arr(leg_secs)),
        ("shoe_below_z", fnum(SHOE_BELOW_Z)),
        ("toe_cap", arr(vec![fnum(0.02), fnum(-0.1)])),
    ]);

    // ---- arms
    let station_radius = |stations: &[Vec<f64>], t: f64| -> f64 {
        let ss = sorted_rows_full(stations.to_vec());
        let v = interp(&ss, t, &[1, 2]);
        ellipse_perimeter(v[0], v[1]) / (2.0 * std::f64::consts::PI) * CANON_H
    };
    let mut radii: Vec<f64> = Vec::new();
    for t in [0.0, 1.0 / 3.0, 2.0 / 3.0, 1.0] {
        radii.push(round5(station_radius(&anchored["upper_arm"], t)));
    }
    for t in [0.25, 0.5, 0.75, 1.0] {
        radii.push(round5(station_radius(&anchored["forearm"], t)));
    }
    let joint_canon =
        |k: &str| -> Vec<Value> { j3(k).iter().map(|v| fnum(round5(v * CANON_H))).collect() };
    let arm = obj(vec![
        ("shoulder", arr(joint_canon("shoulder_L"))),
        ("elbow", arr(joint_canon("elbow_L"))),
        ("wrist", arr(joint_canon("wrist_L"))),
        ("radii", farr(&radii)),
        ("ring_segments", Value::from(12)),
    ]);
    notes.push(strv(
        "arm radii are girth-equivalent circle radii of the template elliptical stations (the factory arm is a circular tube)",
    ));

    // ---- hand
    let hand_mech: Value = serde_json::from_str(HAND_MECH_JSON).unwrap();
    let curl_deg = vec_f64(jget(&hand_mech, "joint_curl_deg"));
    let wrist_f = j3("wrist_L");
    let mut finger_pairs: Vec<(&str, Value)> = Vec::new();
    for (tkey, fname) in FINGER_MAP {
        let fd = jget(jget(jget(template, "hand"), "fingers"), tkey);
        let axis0 = vec_f64(jget(fd, "axis"));
        let n = (axis0[0] * axis0[0] + axis0[1] * axis0[1] + axis0[2] * axis0[2]).sqrt();
        let axis = [axis0[0] / n, axis0[1] / n, axis0[2] / n];
        let centroid = vec_f64(jget(fd, "centroid"));
        let flen = jf(fd, "length");
        let base_f = [
            centroid[0] - axis[0] * flen / 2.0,
            centroid[1] - axis[1] * flen / 2.0,
            centroid[2] - axis[2] * flen / 2.0,
        ];
        let base = [
            (base_f[0] - wrist_f[0]) * stature,
            (base_f[1] - wrist_f[1]) * stature,
            (base_f[2] - wrist_f[2]) * stature,
        ];
        let lengths = solve_finger(
            &base,
            axis,
            flen * stature,
            jf(fd, "tip_dist") * stature,
            &curl_deg,
        );
        finger_pairs.push((
            fname,
            obj(vec![
                (
                    "base",
                    farr(&base.iter().map(|v| round5(*v)).collect::<Vec<_>>()),
                ),
                (
                    "dir",
                    farr(&axis.iter().map(|v| round5(*v)).collect::<Vec<_>>()),
                ),
                ("lengths", farr(&lengths)),
                ("radius", fnum(round5(jf(fd, "radius") * stature))),
            ]),
        ));
    }
    let mut hand_map = hand_mech.as_object().unwrap().clone();
    hand_map.insert("fingers".into(), obj(finger_pairs));
    let hand = Value::Object(hand_map);
    notes.push(strv(
        "hand emitted in metres at the target stature (the builder does not scale the hand); phalange lengths solved per finger so the curled tip lands on the template tip_dist",
    ));

    // ---- bust
    let amp_depth = ratios
        .as_object()
        .unwrap()
        .get("breast_amp_depth")
        .map(as_f64)
        .unwrap_or(0.0);
    let bust_amp_scale = delta
        .as_object()
        .unwrap()
        .get("bust_amp_scale")
        .map(as_f64)
        .unwrap_or(1.0);
    let bust_sigma = delta
        .as_object()
        .unwrap()
        .get("bust_sigma")
        .map(as_f64)
        .unwrap_or(0.05);
    let bust_amp = round5(amp_depth * stature * bust_amp_scale);
    let bust = obj(vec![
        ("amp", fnum(bust_amp)),
        ("sigma", fnum(round5(bust_sigma))),
        ("z", fnum(round5(ratio("bust_station") * CANON_H))),
    ]);
    let bust_param = obj(vec![
        ("amp_canon", fnum(bust_amp)),
        ("m_min", fnum(0.5)),
        ("m_max", fnum(1.5)),
    ]);

    // ---- fixed-frame deltas
    let dist3 = |a: [f64; 3], b: [f64; 3]| -> f64 {
        ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
    };
    let mut fixed_pairs: Vec<(&str, Value)> = Vec::new();
    let frac_delta = |pairs: &mut Vec<(&str, Value)>, name: &'static str, tf: f64, cf: f64| {
        pairs.push((
            name,
            obj(vec![
                ("template", fnum(round5(tf))),
                ("factory_frame", fnum(round5(cf))),
                ("delta_frac", fnum(round5(tf - cf))),
            ]),
        ));
    };
    frac_delta(
        &mut fixed_pairs,
        "head_height",
        ratio("head_height"),
        (1.676 - 1.452 + 0.010) / CANON_H,
    );
    frac_delta(
        &mut fixed_pairs,
        "hip_height",
        ratio("hip_height"),
        0.885 / CANON_H,
    );
    frac_delta(
        &mut fixed_pairs,
        "knee_height",
        ratio("knee_height"),
        0.475 / CANON_H,
    );
    frac_delta(
        &mut fixed_pairs,
        "ankle_height",
        ratio("ankle_height"),
        0.095 / CANON_H,
    );
    frac_delta(
        &mut fixed_pairs,
        "crotch_y",
        ratio("crotch"),
        PELVIS_Z[6] / CANON_H,
    );
    frac_delta(
        &mut fixed_pairs,
        "hip_breadth",
        2.0 * hip_j[0].abs(),
        2.0 * 0.088 / CANON_H,
    );
    let thigh_c = dist3([0.088, 0.0, 0.885], [0.096, 0.0, 0.475]) / CANON_H;
    let shank_c = dist3([0.096, 0.0, 0.475], [0.100, 0.004, 0.095]) / CANON_H;
    frac_delta(&mut fixed_pairs, "thigh_len", ratio("thigh_len"), thigh_c);
    frac_delta(&mut fixed_pairs, "shank_len", ratio("shank_len"), shank_c);
    let foot = jget(template, "foot");
    frac_delta(
        &mut fixed_pairs,
        "foot_len",
        jf(foot, "length"),
        0.152 / CANON_H,
    );
    frac_delta(
        &mut fixed_pairs,
        "foot_height",
        jf(foot, "height"),
        (0.095 + 0.045) / CANON_H,
    );
    notes.push(strv(
        "fixed_frame_deltas: landmarks the canonical skeleton/frame governs (bone pivots and lengths, hip joint breadth, head vertical extent, pelvis bottom row, factory foot). The gate checks these against the canonical frame (control build), with the template delta named here — the factory foot in particular is a shorter proportion system than the template's (foot_len delta ~-0.033 frac); forcing it would slab the loft foot. The foot_len factory value above is derived from the canonical foot rows; the gate's control build carries the measured value.",
    ));
    let definition_notes = obj(vec![
        (
            "shoulder_breadth",
            obj(vec![
                (
                    "template_ratio_part_centroid",
                    fnum(round5(ratio("shoulder_breadth"))),
                ),
                (
                    "gate_joint_breadth",
                    fnum(round5(2.0 * j3("shoulder_L")[0].abs())),
                ),
                (
                    "note",
                    strv(
                        "the template ratio is the distance between the oracle's deltoid part centroids; the factory has no deltoid part — the gate uses the joint breadth, the quantity the converter transfers",
                    ),
                ),
            ]),
        ),
        (
            "hip_breadth",
            obj(vec![
                (
                    "template_ratio_part_centroid",
                    fnum(round5(ratio("hip_breadth"))),
                ),
                ("gate_joint_breadth", fnum(round5(2.0 * hip_j[0].abs()))),
                (
                    "note",
                    strv(
                        "same treatment; for the hip the two definitions nearly coincide (hip part centroid sits at the joint)",
                    ),
                ),
            ]),
        ),
    ]);

    let proj = obj(vec![
        ("template_format", jget(template, "format").clone()),
        ("template_sex", strv(&sex)),
        ("canonical_frame_m", fnum(CANON_H)),
        ("z_scale", fnum(round5(zs))),
        ("radial_scale", fnum(rs)),
        ("notes", arr(notes)),
        ("torso_z_warp", torso_z_warp),
        ("station_anchors", station_anchors),
        ("profile_anchors", profile_anchors),
        ("fixed_frame_deltas", obj(fixed_pairs)),
        ("definition_notes", definition_notes),
    ]);

    let mut palette = serde_json::from_str::<Value>(PALETTE_JSON)
        .unwrap()
        .as_object()
        .unwrap()
        .clone();
    if let Some(p) = delta.as_object().unwrap().get("palette") {
        for (k, v) in p.as_object().unwrap() {
            palette.insert(k.clone(), v.clone());
        }
    }
    let garment = |key: &str| -> Value {
        let mut g = serde_json::Map::new();
        g.insert("bodice".into(), strv("Skin"));
        g.insert("sleeves".into(), strv("none"));
        if let Some(dg) = delta.as_object().unwrap().get(key) {
            for (k, v) in dg.as_object().unwrap() {
                g.insert(k.clone(), v.clone());
            }
        }
        Value::Object(g)
    };

    let torso_v: Vec<Value> = torso.iter().map(|r| farr(r)).collect();
    let pelvis_v: Vec<Value> = pelvis.iter().map(|r| farr(r)).collect();
    let mut spec = obj(vec![
        ("character", jget(delta, "character").clone()),
        (
            "record",
            strv(
                "foundry-spec/1 derived by template_to_spec.py (proportion-template/1 + foundry-delta/1)",
            ),
        ),
        (
            "units",
            strv("metres, Blender Z-up, front = -Y, character-left = +X"),
        ),
        ("height", fnum(stature)),
        ("z_scale", fnum(round5(zs))),
        ("radial_scale", fnum(rs)),
        ("torso_sections", arr(torso_v)),
        ("pelvis_sections", arr(pelvis_v)),
        ("head_sections", arr(head)),
        ("head_cap_z", fnum(HEAD_CAP_Z)),
        ("pelvis_cap_z", fnum(PELVIS_CAP_Z)),
        ("leg", leg),
        ("arm", arm),
        ("hand", hand),
        ("face", serde_json::from_str(FACE_JSON).unwrap()),
        ("bust", bust),
        ("bust_param", bust_param),
        ("morphs", serde_json::from_str(MORPHS_JSON).unwrap()),
        ("palette", Value::Object(palette)),
        ("garment1", garment("garment1")),
        ("garment2", garment("garment2")),
        (
            "hair_style",
            delta
                .as_object()
                .unwrap()
                .get("hair_style")
                .cloned()
                .unwrap_or_else(|| strv("waves")),
        ),
        (
            "weld_rings",
            obj(vec![("neck", Value::from(24)), ("wrist", Value::from(12))]),
        ),
        ("proportion_projection", proj),
    ]);
    if let Some(phys) = delta.as_object().unwrap().get("physics") {
        spec.as_object_mut()
            .unwrap()
            .insert("physics".into(), phys.clone());
    }
    spec
}
