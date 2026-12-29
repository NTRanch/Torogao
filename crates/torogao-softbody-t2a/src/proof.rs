//! The proof driver: a line-for-line port of
//! `tools/softbody_t2a/proof_driver.py`. Measures the
//! production PSD morphs on the tranche-2 carrier with the
//! trials' method — apply the PSD weight law to the authored
//! morph fields, measure surface verts. Scenarios: seat
//! (plane to 25 mm, hold), press (sphere r45 to 25 mm),
//! press_probe on breast (40 mm, in-envelope by design) and on
//! upper_arm (40 mm against a 25 mm envelope: saturation must
//! clamp and REPORT), zero (control iii), and the planted
//! bone-falloff control morph through the seat gate (control
//! ii — its residual must stay large; the gate FAILS it by
//! design).

use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use sha2::{Digest, Sha256};

use crate::glb;
use crate::pyjson::{self, JVal};
use crate::pynum::{py_dist, py_sum};
use crate::{T2aError, home_dir, sha256_hex};

const D_SEAT: f64 = 0.025;

/// The binding's law, mirrored for measurement (the Python's
/// `psd_weight`): weight = clamp(depth / max_depth), excess
/// reported in mm.
fn psd_weight(depth_m: f64, max_depth_m: f64) -> (f64, f64) {
    let w = (0.0f64).max((1.0f64).min(depth_m / max_depth_m));
    let excess_mm = (0.0f64).max(depth_m - max_depth_m) * 1000.0;
    (w, excess_mm)
}

fn field<'a>(v: &'a JVal, key: &str) -> Result<&'a JVal, T2aError> {
    v.get(key)
        .ok_or_else(|| T2aError::Malformed(format!("missing key: {key}")))
}

fn field_f64(v: &JVal, key: &str) -> Result<f64, T2aError> {
    field(v, key)?
        .as_f64()
        .ok_or_else(|| T2aError::Malformed(format!("field {key} is not a number")))
}

fn as_indices(v: &JVal) -> Result<Vec<usize>, T2aError> {
    v.as_arr()
        .ok_or(T2aError::Missing("indices"))?
        .iter()
        .map(|x| x.as_usize().ok_or(T2aError::Missing("index")))
        .collect()
}

fn as_falloff(v: &JVal) -> Result<Vec<f64>, T2aError> {
    v.as_arr()
        .ok_or(T2aError::Missing("falloff"))?
        .iter()
        .map(|x| x.as_f64().ok_or(T2aError::Missing("falloff value")))
        .collect()
}

type Deformed = BTreeMap<usize, [f64; 3]>;

fn deform(
    deltas: &HashMap<String, Vec<[f64; 3]>>,
    pos: &[[f64; 3]],
    morph: &str,
    weight: f64,
    indices: &[usize],
) -> Result<Deformed, T2aError> {
    let d = deltas.get(morph).ok_or(T2aError::Missing("morph target"))?;
    let mut out = BTreeMap::new();
    for &i in indices {
        let p = pos[i];
        let dv = d[i];
        out.insert(
            i,
            [
                p[0] + weight * dv[0],
                p[1] + weight * dv[1],
                p[2] + weight * dv[2],
            ],
        );
    }
    Ok(out)
}

fn assert_finite(deformed: &Deformed) -> Result<(), T2aError> {
    for p in deformed.values() {
        if !p.iter().all(|v| v.is_finite()) {
            return Err(T2aError::Malformed(
                "non-finite deformed vertex".to_string(),
            ));
        }
    }
    Ok(())
}

struct SeatGate {
    morph: String,
    falloff: Vec<f64>,
    indices: Vec<usize>,
    patch_point: [f64; 3],
}

fn seat_gate(side: &JVal, region_name: &str, control: bool) -> Result<SeatGate, T2aError> {
    let regions = field(side, "regions")?;
    let entry = field(regions, region_name)?;
    let indices = as_indices(field(entry, "indices")?)?;
    if control {
        let control_obj = field(side, "control")?;
        Ok(SeatGate {
            morph: field(control_obj, "morph")?
                .as_str()
                .ok_or(T2aError::Missing("control.morph"))?
                .to_string(),
            falloff: as_falloff(field(control_obj, "falloff")?)?,
            indices,
            patch_point: field(field(entry, "seat")?, "patch_point")?
                .as_f64_array::<3>()
                .ok_or(T2aError::Missing("seat.patch_point"))?,
        })
    } else {
        let seat = field(entry, "seat")?;
        Ok(SeatGate {
            morph: field(seat, "morph")?
                .as_str()
                .ok_or(T2aError::Missing("seat.morph"))?
                .to_string(),
            falloff: as_falloff(field(seat, "falloff")?)?,
            indices,
            patch_point: field(seat, "patch_point")?
                .as_f64_array::<3>()
                .ok_or(T2aError::Missing("seat.patch_point"))?,
        })
    }
}

struct PressCtx<'a> {
    regions: &'a JVal,
    press_envelopes: &'a JVal,
    sphere_r: f64,
    deltas: &'a HashMap<String, Vec<[f64; 3]>>,
    pos: &'a [[f64; 3]],
}

fn press_scenario(
    ctx: &PressCtx,
    region_name: &str,
    depth_m: f64,
    traj: &mut Sha256,
) -> Result<JVal, T2aError> {
    let entry = field(ctx.regions, region_name)?;
    let kind = field(entry, "kind")?
        .as_str()
        .ok_or(T2aError::Missing("region kind"))?;
    let env = field_f64(ctx.press_envelopes, kind)?;
    let (w, excess) = psd_weight(depth_m, env);
    let pr = field(entry, "press")?;
    let dir = field(pr, "dir")?
        .as_f64_array::<3>()
        .ok_or(T2aError::Missing("press.dir"))?;
    let out_dir = [-dir[0], -dir[1], -dir[2]];
    let centre_rest = field(pr, "centre_rest")?
        .as_f64_array::<3>()
        .ok_or(T2aError::Missing("press.centre_rest"))?;
    let c = [
        centre_rest[0] - out_dir[0] * depth_m,
        centre_rest[1] - out_dir[1] * depth_m,
        centre_rest[2] - out_dir[2] * depth_m,
    ];
    let morph = field(pr, "morph")?
        .as_str()
        .ok_or(T2aError::Missing("press.morph"))?;
    let indices = as_indices(field(entry, "indices")?)?;
    let deformed = deform(ctx.deltas, ctx.pos, morph, w, &indices)?;
    let cv = field(pr, "contact_vert")?
        .as_usize()
        .ok_or(T2aError::Missing("press.contact_vert"))?;
    let cv_point = deformed[&cv];
    let indent = py_sum(&[
        (cv_point[0] - ctx.pos[cv][0]) * dir[0],
        (cv_point[1] - ctx.pos[cv][1]) * dir[1],
        (cv_point[2] - ctx.pos[cv][2]) * dir[2],
    ]);
    let mut resid_pen = 0.0f64;
    for &i in &indices {
        let pen = ctx.sphere_r - py_dist(deformed[&i], c);
        resid_pen = resid_pen.max(pen);
    }
    assert_finite(&deformed)?;
    for p in deformed.values() {
        traj.update(glb::pack_one_vec3_f32(*p));
    }
    Ok(JVal::obj(vec![
        ("weight", JVal::Float(w)),
        ("excess_mm", JVal::Float(excess)),
        ("indentation_mm", JVal::Float(indent * 1000.0)),
        (
            "indentation_err_mm",
            JVal::Float(indent * 1000.0 - depth_m * 1000.0),
        ),
        ("residual_penetration_mm", JVal::Float(resid_pen * 1000.0)),
        (
            "centre_residual_penetration_mm",
            JVal::Float((0.0f64).max(ctx.sphere_r - py_dist(cv_point, c)) * 1000.0),
        ),
    ]))
}

pub fn run(out_path: &Path) -> Result<(), T2aError> {
    let home = home_dir()?;
    let work = home.join(".local/share/pax/softbody-tranche2-20261129");
    let carrier_path = work.join("carrier-t2a.glb");
    let sidecar_path = work.join("carrier-t2a-regions.json");

    // --- load carrier ----------------------------------------------
    let raw = std::fs::read(&carrier_path).map_err(|e| T2aError::io(&carrier_path, e))?;
    let carrier = glb::parse_glb(&raw)?;
    let side_text =
        std::fs::read_to_string(&sidecar_path).map_err(|e| T2aError::io(&sidecar_path, e))?;
    let side = pyjson::parse(&side_text)?;

    let meshes = carrier
        .gltf
        .get("meshes")
        .and_then(JVal::as_arr)
        .ok_or(T2aError::Missing("meshes"))?;
    let mesh = meshes.first().ok_or(T2aError::Missing("mesh"))?;
    let prims = mesh
        .get("primitives")
        .and_then(JVal::as_arr)
        .ok_or(T2aError::Missing("primitives"))?;
    let prim = prims.first().ok_or(T2aError::Missing("primitive"))?;
    let pos_accessor = prim
        .get("attributes")
        .and_then(|a| a.get("POSITION"))
        .and_then(JVal::as_usize)
        .ok_or(T2aError::Missing("POSITION accessor"))?;
    let pos = glb::read_vec3(&carrier.gltf, &carrier.bin, pos_accessor)?;
    let names: Vec<String> = mesh
        .get("extras")
        .and_then(|e| e.get("targetNames"))
        .and_then(JVal::as_arr)
        .ok_or(T2aError::Missing("targetNames"))?
        .iter()
        .map(|n| {
            n.as_str()
                .ok_or(T2aError::Missing("target name"))
                .map(str::to_string)
        })
        .collect::<Result<_, _>>()?;
    let targets = prim
        .get("targets")
        .and_then(JVal::as_arr)
        .ok_or(T2aError::Missing("targets"))?;
    let mut deltas: HashMap<String, Vec<[f64; 3]>> = HashMap::new();
    for (name, target) in names.iter().zip(targets.iter()) {
        let acc = target
            .get("POSITION")
            .and_then(JVal::as_usize)
            .ok_or(T2aError::Missing("target POSITION"))?;
        deltas.insert(
            name.clone(),
            glb::read_vec3(&carrier.gltf, &carrier.bin, acc)?,
        );
    }

    let mut traj = Sha256::new();
    let feed = |deformed: &Deformed, traj: &mut Sha256| {
        for p in deformed.values() {
            traj.update(glb::pack_one_vec3_f32(*p));
        }
    };

    let regions = field(&side, "regions")?.clone();

    // --- seat: plane to 25 mm on both buttocks ----------------------
    let seat_env = field_f64(field(&side, "seat_envelope_m")?, "buttock")?;
    let (w_seat, excess_seat) = psd_weight(D_SEAT, seat_env);
    let mut seat_res: Vec<(String, JVal)> = Vec::new();
    for region_name in ["buttock_l", "buttock_r"] {
        let gate = seat_gate(&side, region_name, false)?;
        let plane_y = gate.patch_point[1] + D_SEAT;
        let deformed = deform(&deltas, &pos, &gate.morph, w_seat, &gate.indices)?;
        let core: Vec<usize> = gate
            .indices
            .iter()
            .copied()
            .filter(|&i| gate.falloff[i] >= 0.5)
            .collect();
        let mut residual = 0.0f64;
        for &i in &core {
            residual = residual.max((0.0f64).max(plane_y - deformed[&i][1]));
        }
        assert_finite(&deformed)?;
        feed(&deformed, &mut traj);
        seat_res.push((
            region_name.to_string(),
            JVal::obj(vec![
                ("weight", JVal::Float(w_seat)),
                ("excess_mm", JVal::Float(excess_seat)),
                ("core_verts", JVal::Int(core.len() as i64)),
                ("core_residual_mm", JVal::Float(residual * 1000.0)),
            ]),
        ));
    }

    // CONTROL (ii): bone-falloff morph through the same seat
    // gate. The residual must stay large — the gate FAILS this
    // morph by design.
    let mut ctrl_res: Vec<(String, JVal)> = Vec::new();
    for region_name in ["buttock_l", "buttock_r"] {
        let gate = seat_gate(&side, region_name, true)?;
        let plane_y = gate.patch_point[1] + D_SEAT;
        let deformed = deform(&deltas, &pos, &gate.morph, w_seat, &gate.indices)?;
        let core: Vec<usize> = gate
            .indices
            .iter()
            .copied()
            .filter(|&i| gate.falloff[i] >= 0.5)
            .collect();
        let mut residual = 0.0f64;
        for &i in &core {
            residual = residual.max((0.0f64).max(plane_y - deformed[&i][1]));
        }
        ctrl_res.push((
            region_name.to_string(),
            JVal::obj(vec![
                ("core_verts", JVal::Int(core.len() as i64)),
                ("core_residual_mm", JVal::Float(residual * 1000.0)),
            ]),
        ));
    }

    // --- press scenarios ---------------------------------------------
    let press_envelopes = field(&side, "press_envelope_m")?.clone();
    let sphere_r = field_f64(&side, "sphere_radius_m")?;
    let press_ctx = PressCtx {
        regions: &regions,
        press_envelopes: &press_envelopes,
        sphere_r,
        deltas: &deltas,
        pos: &pos,
    };
    let press = press_scenario(&press_ctx, "breast_l", 0.025, &mut traj)?;
    let press_probe_breast = press_scenario(&press_ctx, "breast_l", 0.040, &mut traj)?;
    let press_probe_arm = press_scenario(&press_ctx, "upper_arm_l", 0.040, &mut traj)?;

    // --- zero-depth control (iii) -------------------------------------
    let breast_env = field_f64(&press_envelopes, "breast")?;
    let (w0, ex0) = psd_weight(0.0, breast_env);
    let breast_l = field(&regions, "breast_l")?;
    let breast_indices = as_indices(field(breast_l, "indices")?)?;
    let deformed0 = deform(&deltas, &pos, "SB_Breast_L_Press", w0, &breast_indices)?;
    let identical = deformed0.iter().all(|(&i, p)| *p == pos[i]);

    let out = JVal::obj(vec![
        ("carrier_sha256", JVal::Str(sha256_hex(&raw))),
        (
            "scenarios",
            JVal::Obj(vec![
                ("seat".to_string(), JVal::Obj(seat_res)),
                ("seat_control_bone_falloff".to_string(), JVal::Obj(ctrl_res)),
                ("press".to_string(), press),
                ("press_probe_breast".to_string(), press_probe_breast),
                ("press_probe_arm".to_string(), press_probe_arm),
                (
                    "zero".to_string(),
                    JVal::obj(vec![
                        ("weight", JVal::Float(w0)),
                        ("excess_mm", JVal::Float(ex0)),
                        ("verts_identical_to_rest", JVal::Bool(identical)),
                    ]),
                ),
            ]),
        ),
        (
            "trajectory_sha256",
            JVal::Str(crate::hex_digest(&traj.finalize())),
        ),
    ]);
    let text = pyjson::dump_indent1(&out, true);
    std::fs::write(out_path, &text).map_err(|e| T2aError::io(out_path, e))?;
    println!("{text}");
    Ok(())
}
