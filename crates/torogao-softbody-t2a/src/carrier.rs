//! The carrier builder: a line-for-line port of
//! `tools/softbody_t2a/build_carrier.py`. See the crate docs
//! for what it builds; every numeric step mirrors the Python
//! (CPython `sum()` via [`crate::pynum::PySum`], `math.dist`
//! via [`crate::pynum::py_dist`], f32 packing at the same
//! points) so the output is byte-identical to the Python
//! ground truth of record.

use std::collections::HashMap;
use std::path::PathBuf;

use crate::glb::{self, Glb};
use crate::pyjson::{self, JVal};
use crate::pynum::{PySum, py_dist, py_sum, smoothstep};
use crate::{T2aError, home_dir, sha256_hex};

/// (root, tip, end) world points of one soft chain.
type ChainPoints = ([f64; 3], [f64; 3], [f64; 3]);

const EXPECTED_SHA: &str = "2ff391ba6db782b5e7b38220528d1a426b05292e0b05bbd53c402f8ac28fe5f5";
const SPHERE_R: f64 = 0.045; // press indenter radius (the trial's r45 sphere)

fn press_envelope(kind: &str) -> f64 {
    match kind {
        "breast" => 0.045,
        "buttock" => 0.040,
        "thigh" => 0.035,
        "belly" => 0.040,
        "upper_arm" => 0.025,
        _ => unreachable!("unknown region kind {kind}"),
    }
}

fn seat_envelope(kind: &str) -> f64 {
    match kind {
        "buttock" | "thigh" => 0.030,
        _ => unreachable!("kind {kind} has no seat envelope"),
    }
}

fn size_firm(kind: &str) -> (f64, f64) {
    match kind {
        "breast" => (0.62, 0.55),
        "buttock" => (0.58, 0.5),
        "thigh" => (0.5, 0.5),
        "belly" => (0.45, 0.45),
        "upper_arm" => (0.4, 0.5),
        _ => unreachable!("unknown region kind {kind}"),
    }
}

/// Unit vector INTO the body at the contact patch, looked up
/// by region name first (the upper arms), then by kind —
/// the Python's `PRESS_DIR.get(region_name) or PRESS_DIR[kind]`.
fn press_dir(region_name: &str, kind: &str) -> [f64; 3] {
    match region_name {
        "upper_arm_l" => return [-1.0, 0.0, 0.0],
        "upper_arm_r" => return [1.0, 0.0, 0.0],
        _ => {}
    }
    match kind {
        "breast" => [0.0, 0.0, -1.0],
        "buttock" => [0.0, 0.0, 1.0],
        "thigh" => [0.0, 0.0, -1.0],
        "belly" => [0.0, 0.0, -1.0],
        _ => unreachable!("unknown region kind {kind}"),
    }
}

/// Seat patch per kind: (plane normal pointing OUT of the
/// body surface, squash direction INTO the body, disc radius).
fn seat_patch(kind: &str) -> Option<([f64; 3], [f64; 3], f64)> {
    match kind {
        "buttock" => Some(([0.0, -1.0, 0.0], [0.0, 1.0, 0.0], 0.085)),
        "thigh" => Some(([0.0, 0.0, -1.0], [0.0, 0.0, 1.0], 0.075)),
        _ => None,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ZFilter {
    Front,
    FrontLoose,
    Back,
}

struct RegionDef {
    name: &'static str,
    kind: &'static str,
    prefix: &'static str,
    radius: f64,
    zfilter: Option<ZFilter>,
}

const REGION_DEFS: &[RegionDef] = &[
    RegionDef {
        name: "breast_l",
        kind: "breast",
        prefix: "Breast_L",
        radius: 0.105,
        zfilter: Some(ZFilter::Front),
    },
    RegionDef {
        name: "breast_r",
        kind: "breast",
        prefix: "Breast_R",
        radius: 0.105,
        zfilter: Some(ZFilter::Front),
    },
    RegionDef {
        name: "buttock_l",
        kind: "buttock",
        prefix: "Buttock_L",
        radius: 0.115,
        zfilter: Some(ZFilter::Back),
    },
    RegionDef {
        name: "buttock_r",
        kind: "buttock",
        prefix: "Buttock_R",
        radius: 0.115,
        zfilter: Some(ZFilter::Back),
    },
    RegionDef {
        name: "thigh_l",
        kind: "thigh",
        prefix: "ThighSoft_L",
        radius: 0.088,
        zfilter: None,
    },
    RegionDef {
        name: "thigh_r",
        kind: "thigh",
        prefix: "ThighSoft_R",
        radius: 0.088,
        zfilter: None,
    },
    RegionDef {
        name: "belly",
        kind: "belly",
        prefix: "Belly",
        radius: 0.100,
        zfilter: Some(ZFilter::FrontLoose),
    },
    RegionDef {
        name: "upper_arm_l",
        kind: "upper_arm",
        prefix: "UpperArmSoft_L",
        radius: 0.062,
        zfilter: None,
    },
    RegionDef {
        name: "upper_arm_r",
        kind: "upper_arm",
        prefix: "UpperArmSoft_R",
        radius: 0.062,
        zfilter: None,
    },
];

fn end_offset(family: &str) -> [f64; 3] {
    match family {
        "Breast" => [0.0, -0.04, 0.015],
        "Buttock" => [0.0, -0.045, -0.01],
        "ThighSoft" => [0.0, -0.055, 0.0],
        "Belly" => [0.0, -0.04, 0.01],
        "UpperArmSoft" => [0.045, -0.005, 0.0],
        _ => unreachable!("unknown chain family {family}"),
    }
}

// --- mat4 helpers (column-major, glTF order) --------------------

fn mat_mul(a: &[f64; 16], b: &[f64; 16]) -> [f64; 16] {
    let mut out = [0.0; 16];
    for c in 0..4 {
        for r in 0..4 {
            out[c * 4 + r] = py_sum(&[
                a[r] * b[c * 4],
                a[4 + r] * b[c * 4 + 1],
                a[8 + r] * b[c * 4 + 2],
                a[12 + r] * b[c * 4 + 3],
            ]);
        }
    }
    out
}

fn mat_from_trs(t: [f64; 3], q: [f64; 4], s: [f64; 3]) -> [f64; 16] {
    let (x, y, z, w) = (q[0], q[1], q[2], q[3]);
    let (xx, yy, zz) = (x * x, y * y, z * z);
    let (xy, xz, yz) = (x * y, x * z, y * z);
    let (wx, wy, wz) = (w * x, w * y, w * z);
    [
        (1.0 - 2.0 * (yy + zz)) * s[0],
        2.0 * (xy + wz) * s[0],
        2.0 * (xz - wy) * s[0],
        0.0,
        2.0 * (xy - wz) * s[1],
        (1.0 - 2.0 * (xx + zz)) * s[1],
        2.0 * (yz + wx) * s[1],
        0.0,
        2.0 * (xz + wy) * s[2],
        2.0 * (yz - wx) * s[2],
        (1.0 - 2.0 * (xx + yy)) * s[2],
        0.0,
        t[0],
        t[1],
        t[2],
        1.0,
    ]
}

fn mat_inverse_affine(m: &[f64; 16]) -> Result<[f64; 16], T2aError> {
    let (a, b, c) = (m[0], m[4], m[8]);
    let (d, e, f) = (m[1], m[5], m[9]);
    let (g, h, i) = (m[2], m[6], m[10]);
    let det = a * (e * i - f * h) - b * (d * i - f * g) + c * (d * h - e * g);
    if det.abs() < 1e-12 {
        return Err(T2aError::Malformed("singular matrix".to_string()));
    }
    let idet = 1.0 / det;
    let inv3 = [
        (e * i - f * h) * idet,
        (c * h - b * i) * idet,
        (b * f - c * e) * idet,
        (f * g - d * i) * idet,
        (a * i - c * g) * idet,
        (c * d - a * f) * idet,
        (d * h - e * g) * idet,
        (b * g - a * h) * idet,
        (a * e - b * d) * idet,
    ];
    let t = [m[12], m[13], m[14]];
    let it = [
        -(inv3[0] * t[0] + inv3[1] * t[1] + inv3[2] * t[2]),
        -(inv3[3] * t[0] + inv3[4] * t[1] + inv3[5] * t[2]),
        -(inv3[6] * t[0] + inv3[7] * t[1] + inv3[8] * t[2]),
    ];
    Ok([
        inv3[0], inv3[3], inv3[6], 0.0, inv3[1], inv3[4], inv3[7], 0.0, inv3[2], inv3[5], inv3[8],
        0.0, it[0], it[1], it[2], 1.0,
    ])
}

/// Distance from `p` to the segment `a`-`b`, and the closest
/// point on it (the Python's `seg_point`).
fn seg_point(p: [f64; 3], a: [f64; 3], b: [f64; 3]) -> (f64, [f64; 3]) {
    let ab = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let num = py_sum(&[
        (p[0] - a[0]) * ab[0],
        (p[1] - a[1]) * ab[1],
        (p[2] - a[2]) * ab[2],
    ]);
    let den = py_sum(&[ab[0] * ab[0], ab[1] * ab[1], ab[2] * ab[2]]).max(1e-12);
    let t = (0.0f64).max((1.0f64).min(num / den));
    let q = [a[0] + t * ab[0], a[1] + t * ab[1], a[2] + t * ab[2]];
    (py_dist(p, q), q)
}

// --- small JVal constructors -------------------------------------

fn jf(x: f64) -> JVal {
    JVal::Float(x)
}

fn ji(x: i64) -> JVal {
    JVal::Int(x)
}

fn js(x: &str) -> JVal {
    JVal::Str(x.to_string())
}

fn jarr3(v: [f64; 3]) -> JVal {
    JVal::Arr(vec![jf(v[0]), jf(v[1]), jf(v[2])])
}

fn jfarr(v: &[f64]) -> JVal {
    JVal::Arr(v.iter().map(|&x| jf(x)).collect())
}

fn jiarr(v: &[usize]) -> JVal {
    JVal::Arr(v.iter().map(|&x| ji(x as i64)).collect())
}

// --- sidecar entry types ------------------------------------------

struct PressEntry {
    morph: String,
    contact_vert: usize,
    contact_point: [f64; 3],
    dir: [f64; 3],
    centre_rest: [f64; 3],
    falloff: Vec<f64>,
}

struct SeatEntry {
    morph: String,
    patch_point: [f64; 3],
    normal_out: [f64; 3],
    dir: [f64; 3],
    disc_radius: f64,
    falloff: Vec<f64>,
}

struct RegionEntry {
    name: &'static str,
    kind: &'static str,
    indices: Vec<usize>,
    centre: [f64; 3],
    root: [f64; 3],
    tip: [f64; 3],
    end: [f64; 3],
    press: PressEntry,
    seat: Option<SeatEntry>,
}

fn morph_name(kind: &str, region_name: &str, family: &str) -> String {
    let side = if region_name.ends_with("_l") {
        "_L"
    } else if region_name.ends_with("_r") {
        "_R"
    } else {
        ""
    };
    let kind_tok = match kind {
        "breast" => "Breast",
        "buttock" => "Buttock",
        "thigh" => "Thigh",
        "belly" => "Belly",
        "upper_arm" => "UpperArm",
        _ => unreachable!("unknown region kind {kind}"),
    };
    format!("SB_{kind_tok}{side}_{family}")
}

// --- node world matrices -------------------------------------------

fn world_of(
    i: usize,
    locals: &[[f64; 16]],
    parents: &[Option<usize>],
    world: &mut Vec<Option<[f64; 16]>>,
) -> [f64; 16] {
    if let Some(m) = world[i] {
        return m;
    }
    let mut m = locals[i];
    if let Some(parent) = parents[i] {
        let parent_world = world_of(parent, locals, parents, world);
        m = mat_mul(&parent_world, &m);
    }
    world[i] = Some(m);
    m
}

/// The transpose-rotation helper of the Python's `_rot_t`:
/// `[sum(m[r*4+c] * v[r] for r in 3) for c in 3]`.
fn rot_t(m: &[f64; 16], v: [f64; 3]) -> [f64; 3] {
    [
        py_sum(&[m[0] * v[0], m[4] * v[1], m[8] * v[2]]),
        py_sum(&[m[1] * v[0], m[5] * v[1], m[9] * v[2]]),
        py_sum(&[m[2] * v[0], m[6] * v[1], m[10] * v[2]]),
    ]
}

pub fn run() -> Result<(), T2aError> {
    let home = home_dir()?;
    let work: PathBuf = home.join(".local/share/pax/softbody-tranche2-20261129");
    let src: PathBuf = home.join(
        ".local/share/pax/lana-proportion-dials-tier1-20261129/work/lana_candidate_tier1.glb",
    );
    let dst = work.join("carrier-t2a.glb");
    let regions_out = work.join("carrier-t2a-regions.json");

    // --- load + verify ------------------------------------------
    let raw = std::fs::read(&src).map_err(|e| T2aError::io(&src, e))?;
    let sha = sha256_hex(&raw);
    if sha != EXPECTED_SHA {
        return Err(T2aError::HashMismatch {
            expected: EXPECTED_SHA.to_string(),
            actual: sha,
        });
    }
    let Glb {
        mut gltf,
        bin: mut bin_data,
    } = glb::parse_glb(&raw)?;

    // --- node snapshot, parents, world matrices ------------------
    let nodes_json = gltf
        .get("nodes")
        .and_then(JVal::as_arr)
        .ok_or(T2aError::Missing("nodes"))?
        .clone();
    let n0 = nodes_json.len();
    let mut locals: Vec<[f64; 16]> = Vec::with_capacity(n0);
    let mut by_name: HashMap<String, usize> = HashMap::new();
    let mut parents: Vec<Option<usize>> = vec![None; n0];
    for (i, node) in nodes_json.iter().enumerate() {
        if let Some(name) = node.get("name").and_then(JVal::as_str) {
            by_name.insert(name.to_string(), i);
        }
        let t = node
            .get("translation")
            .and_then(|v| v.as_f64_array::<3>())
            .unwrap_or([0.0, 0.0, 0.0]);
        let q = node
            .get("rotation")
            .and_then(|v| v.as_f64_array::<4>())
            .unwrap_or([0.0, 0.0, 0.0, 1.0]);
        let s = node
            .get("scale")
            .and_then(|v| v.as_f64_array::<3>())
            .unwrap_or([1.0, 1.0, 1.0]);
        locals.push(mat_from_trs(t, q, s));
        if let Some(children) = node.get("children").and_then(JVal::as_arr) {
            for child in children {
                if let Some(child_idx) = child.as_usize() {
                    if child_idx < n0 {
                        parents[child_idx] = Some(i);
                    }
                }
            }
        }
    }
    let mut world: Vec<Option<[f64; 16]>> = vec![None; n0];
    for i in 0..n0 {
        world_of(i, &locals, &parents, &mut world);
    }
    let world_at = |world: &Vec<Option<[f64; 16]>>,
                    by_name: &HashMap<String, usize>,
                    name: &str|
     -> Result<[f64; 16], T2aError> {
        let idx = by_name.get(name).ok_or(T2aError::Missing("node name"))?;
        world[*idx].ok_or(T2aError::Missing("node world matrix"))
    };

    // Upper-arm chains follow the MESH: the mixamorig arm axis
    // runs shoulder (0.17, 1.415) -> elbow (0.244, 1.141), so
    // the soft chain's world targets sit on that line and the
    // local translations are solved from the parent arms' world
    // rotations.
    let arm_locals =
        |arm_name: &str, t1: [f64; 3], t2: [f64; 3]| -> Result<ChainPoints, T2aError> {
            let m = world_at(&world, &by_name, arm_name)?;
            let apos = [m[12], m[13], m[14]];
            let d1 = [t1[0] - apos[0], t1[1] - apos[1], t1[2] - apos[2]];
            let d2 = [t2[0] - t1[0], t2[1] - t1[1], t2[2] - t1[2]];
            let eo_in = [d2[0] * 0.6, d2[1] * 0.6, d2[2] * 0.6];
            Ok((rot_t(&m, d1), rot_t(&m, d2), rot_t(&m, eo_in)))
        };
    let ua_l = arm_locals(
        "mixamorig:LeftArm",
        [0.196, 1.344, 0.0],
        [0.226, 1.233, 0.0],
    )?;
    let ua_r = arm_locals(
        "mixamorig:RightArm",
        [-0.196, 1.344, 0.0],
        [-0.226, 1.233, 0.0],
    )?;
    let arm_end = |prefix: &str| -> Option<[f64; 3]> {
        match prefix {
            "UpperArmSoft_L" => Some(ua_l.2),
            "UpperArmSoft_R" => Some(ua_r.2),
            _ => None,
        }
    };

    // --- append the full SS8 template bone set -------------------
    // (name, parent_name, translation); chain joints first.
    let new_nodes: Vec<(&str, &str, [f64; 3])> = vec![
        ("Breast_L_1", "mixamorig:Spine2", [0.085, 0.02, 0.09]),
        ("Breast_L_2", "Breast_L_1", [0.0, -0.045, 0.02]),
        ("Breast_R_1", "mixamorig:Spine2", [-0.085, 0.02, 0.09]),
        ("Breast_R_2", "Breast_R_1", [0.0, -0.045, 0.02]),
        ("Buttock_L_1", "mixamorig:Hips", [0.085, -0.03, -0.06]),
        ("Buttock_L_2", "Buttock_L_1", [0.0, -0.05, -0.015]),
        ("Buttock_R_1", "mixamorig:Hips", [-0.085, -0.03, -0.06]),
        ("Buttock_R_2", "Buttock_R_1", [0.0, -0.05, -0.015]),
        (
            "ThighSoft_L_1",
            "mixamorig:LeftUpLeg",
            [0.005, -0.055, 0.01],
        ),
        ("ThighSoft_L_2", "ThighSoft_L_1", [0.0, -0.065, 0.005]),
        (
            "ThighSoft_R_1",
            "mixamorig:RightUpLeg",
            [-0.005, -0.055, 0.01],
        ),
        ("ThighSoft_R_2", "ThighSoft_R_1", [0.0, -0.065, 0.005]),
        ("Belly_1", "mixamorig:Spine1", [0.0, 0.01, 0.07]),
        ("Belly_2", "Belly_1", [0.0, -0.05, 0.012]),
        ("UpperArmSoft_L_1", "mixamorig:LeftArm", ua_l.0),
        ("UpperArmSoft_L_2", "UpperArmSoft_L_1", ua_l.1),
        ("UpperArmSoft_R_1", "mixamorig:RightArm", ua_r.0),
        ("UpperArmSoft_R_2", "UpperArmSoft_R_1", ua_r.1),
        ("Nipple_L", "Breast_L_2", [0.0, -0.045, 0.02]),
        ("Nipple_R", "Breast_R_2", [0.0, -0.045, 0.02]),
        ("SeatAnchor", "Armature", [0.0, 0.45, 0.0]),
    ];
    const CHAIN_JOINT_COUNT: usize = 18;
    let mut chain_joints: Vec<String> = Vec::new();
    for (offset, (name, parent_name, translation)) in new_nodes.iter().enumerate() {
        let parent_idx = *by_name
            .get(*parent_name)
            .ok_or(T2aError::Missing("parent node name"))?;
        let idx = n0 + offset;
        {
            let nodes = gltf
                .get_mut("nodes")
                .and_then(JVal::as_arr_mut)
                .ok_or(T2aError::Missing("nodes"))?;
            nodes.push(JVal::obj(vec![
                ("name", js(name)),
                ("translation", jarr3(*translation)),
            ]));
            let children = nodes[parent_idx].set_default("children", JVal::Arr(vec![]));
            children
                .as_arr_mut()
                .ok_or(T2aError::Missing("children"))?
                .push(ji(idx as i64));
        }
        by_name.insert(name.to_string(), idx);
        parents.push(Some(parent_idx));
        let parent_world = world[parent_idx].ok_or(T2aError::Missing("parent world"))?;
        let local = mat_from_trs(*translation, [0.0, 0.0, 0.0, 1.0], [1.0, 1.0, 1.0]);
        world.push(Some(mat_mul(&parent_world, &local)));
        if offset < CHAIN_JOINT_COUNT {
            chain_joints.push(name.to_string());
        }
    }
    let node_pos = |world: &Vec<Option<[f64; 16]>>,
                    by_name: &HashMap<String, usize>,
                    name: &str|
     -> Result<[f64; 3], T2aError> {
        let m = world_at(world, by_name, name)?;
        Ok([m[12], m[13], m[14]])
    };

    // --- skin: append chain joints with computed IBMs ------------
    let (old_joints, old_ibm_accessor) = {
        let skins = gltf
            .get("skins")
            .and_then(JVal::as_arr)
            .ok_or(T2aError::Missing("skins"))?;
        let skin = skins.first().ok_or(T2aError::Missing("skin"))?;
        let joints = skin
            .get("joints")
            .and_then(JVal::as_arr)
            .ok_or(T2aError::Missing("skin.joints"))?
            .iter()
            .map(|j| j.as_i64().ok_or(T2aError::Missing("joint index")))
            .collect::<Result<Vec<i64>, _>>()?;
        let ibm = skin
            .get("inverseBindMatrices")
            .and_then(JVal::as_usize)
            .ok_or(T2aError::Missing("skin.inverseBindMatrices"))?;
        (joints, ibm)
    };
    let (old_off, old_count) = glb::accessor_offset(&gltf, old_ibm_accessor)?;
    if old_count != old_joints.len() || old_off + old_count * 64 > bin_data.len() {
        return Err(T2aError::Malformed(
            "inverse bind matrix block does not match the joint count".to_string(),
        ));
    }
    let mut new_ibm: Vec<u8> = bin_data[old_off..old_off + old_count * 64].to_vec();
    for name in &chain_joints {
        let idx = by_name[name.as_str()];
        let m = world[idx].ok_or(T2aError::Missing("chain joint world"))?;
        let inv = mat_inverse_affine(&m)?;
        for component in inv {
            new_ibm.extend_from_slice(&(component as f32).to_le_bytes());
        }
    }
    while bin_data.len() % 4 != 0 {
        bin_data.push(0);
    }
    let seg_off = bin_data.len();
    bin_data.extend_from_slice(&new_ibm);
    let new_ibm_len = new_ibm.len();
    let new_acc_index = {
        let buffer_views = gltf
            .get_mut("bufferViews")
            .and_then(JVal::as_arr_mut)
            .ok_or(T2aError::Missing("bufferViews"))?;
        buffer_views.push(JVal::obj(vec![
            ("buffer", ji(0)),
            ("byteOffset", ji(seg_off as i64)),
            ("byteLength", ji(new_ibm_len as i64)),
        ]));
        let bv_index = buffer_views.len() - 1;
        let accessors = gltf
            .get_mut("accessors")
            .and_then(JVal::as_arr_mut)
            .ok_or(T2aError::Missing("accessors"))?;
        accessors.push(JVal::obj(vec![
            ("bufferView", ji(bv_index as i64)),
            ("componentType", ji(5126)),
            ("count", ji((old_joints.len() + chain_joints.len()) as i64)),
            ("type", js("MAT4")),
        ]));
        accessors.len() - 1
    };
    {
        let skins = gltf
            .get_mut("skins")
            .and_then(JVal::as_arr_mut)
            .ok_or(T2aError::Missing("skins"))?;
        let skin = skins.first_mut().ok_or(T2aError::Missing("skin"))?;
        skin.set("inverseBindMatrices", ji(new_acc_index as i64));
        let mut joints: Vec<JVal> = old_joints.iter().map(|&j| ji(j)).collect();
        for name in &chain_joints {
            joints.push(ji(by_name[name.as_str()] as i64));
        }
        skin.set("joints", JVal::Arr(joints));
    }

    // --- body mesh rest positions ---------------------------------
    let pos_accessor = {
        let meshes = gltf
            .get("meshes")
            .and_then(JVal::as_arr)
            .ok_or(T2aError::Missing("meshes"))?;
        let mesh = meshes.first().ok_or(T2aError::Missing("mesh"))?;
        let prims = mesh
            .get("primitives")
            .and_then(JVal::as_arr)
            .ok_or(T2aError::Missing("primitives"))?;
        let prim = prims.first().ok_or(T2aError::Missing("primitive"))?;
        prim.get("attributes")
            .and_then(|a| a.get("POSITION"))
            .and_then(JVal::as_usize)
            .ok_or(T2aError::Missing("POSITION accessor"))?
    };
    let pos = glb::read_vec3(&gltf, &bin_data, pos_accessor)?;
    let n_verts = pos.len();
    println!("body verts: {n_verts}");

    let chain_points = |prefix: &str| -> Result<ChainPoints, T2aError> {
        let root = node_pos(&world, &by_name, &format!("{prefix}_1"))?;
        let tip = node_pos(&world, &by_name, &format!("{prefix}_2"))?;
        let family = prefix.split('_').next().unwrap_or(prefix);
        let eo = arm_end(prefix).unwrap_or_else(|| end_offset(family));
        let m = world_at(&world, &by_name, &format!("{prefix}_2"))?;
        let mut end = [0.0; 3];
        for k in 0..3 {
            end[k] = m[k * 4 + 3] * 0.0
                + py_sum(&[m[k] * eo[0], m[4 + k] * eo[1], m[8 + k] * eo[2]])
                + tip[k];
        }
        Ok((root, tip, end))
    };

    // --- author the production morphs ------------------------------
    let mut morphs: Vec<(String, Vec<[f64; 3]>)> = Vec::new();
    let mut regions: Vec<RegionEntry> = Vec::new();

    for def in REGION_DEFS {
        let (root, tip, end) = chain_points(def.prefix)?;
        let mut idx: Vec<usize> = Vec::new();
        for (i, p) in pos.iter().enumerate() {
            match def.zfilter {
                Some(ZFilter::Front) if p[2] < 0.01 => continue,
                Some(ZFilter::FrontLoose) if p[2] < 0.02 => continue,
                Some(ZFilter::Back) if p[2] > -0.01 => continue,
                _ => {}
            }
            let d1 = seg_point(*p, root, tip).0;
            let d2 = seg_point(*p, tip, end).0;
            let d = if d2 < d1 { d2 } else { d1 };
            if d < def.radius {
                idx.push(i);
            }
        }
        if idx.is_empty() {
            return Err(T2aError::Malformed(format!(
                "region {} selected no vertices",
                def.name
            )));
        }
        let mut centre = [0.0; 3];
        for k in 0..3 {
            let mut acc = PySum::new();
            for &i in &idx {
                acc.push(pos[i][k]);
            }
            centre[k] = acc.total() / idx.len() as f64;
        }

        // PRESS family: sphere patch. Contact point = the
        // selected vert furthest along the outward direction;
        // the indenter sphere (r = SPHERE_R) touches it at rest.
        let d_in = press_dir(def.name, def.kind);
        let out = [-d_in[0], -d_in[1], -d_in[2]];
        let mut p0 = idx[0];
        let mut p0_key = f64::NEG_INFINITY;
        for &i in &idx {
            let key = py_sum(&[pos[i][0] * out[0], pos[i][1] * out[1], pos[i][2] * out[2]]);
            if key > p0_key {
                p0_key = key;
                p0 = i;
            }
        }
        let p0_point = pos[p0];
        let c0 = [
            p0_point[0] + out[0] * SPHERE_R,
            p0_point[1] + out[1] * SPHERE_R,
            p0_point[2] + out[2] * SPHERE_R,
        ];
        let max_d = press_envelope(def.kind);
        let cmax = [
            c0[0] - out[0] * max_d,
            c0[1] - out[1] * max_d,
            c0[2] - out[2] * max_d,
        ];
        let mut press_delta = vec![[0.0; 3]; n_verts];
        let mut press_fall = vec![0.0; n_verts];
        for &i in &idx {
            let p = pos[i];
            let dist_c = py_dist(p, c0);
            let sd = (dist_c - SPHERE_R).abs();
            let fall = 1.0 - smoothstep(0.012, 0.045, sd);
            let pen = (0.0f64).max(SPHERE_R - py_dist(p, cmax));
            if pen <= 0.0 && fall <= 0.0 {
                continue;
            }
            press_fall[i] = fall;
            let axial = pen * fall;
            for k in 0..3 {
                press_delta[i][k] += d_in[k] * axial;
            }
            // Lateral bulge: perpendicular offset from the
            // press axis.
            let rel = [p[0] - p0_point[0], p[1] - p0_point[1], p[2] - p0_point[2]];
            let along = py_sum(&[rel[0] * d_in[0], rel[1] * d_in[1], rel[2] * d_in[2]]);
            let perp = [
                rel[0] - along * d_in[0],
                rel[1] - along * d_in[1],
                rel[2] - along * d_in[2],
            ];
            let plen = py_sum(&[perp[0] * perp[0], perp[1] * perp[1], perp[2] * perp[2]]).sqrt();
            if plen > 1e-6 {
                for k in 0..3 {
                    press_delta[i][k] += (perp[k] / plen) * 0.45 * axial;
                }
            }
        }
        let pname = morph_name(def.kind, def.name, "Press");
        let core = idx.iter().filter(|&&i| press_fall[i] >= 0.5).count();
        println!(
            "{}: {} verts, press {} (core fall>=0.5: {})",
            def.name,
            idx.len(),
            pname,
            core
        );
        morphs.push((pname.clone(), press_delta));
        let press = PressEntry {
            morph: pname,
            contact_vert: p0,
            contact_point: p0_point,
            dir: d_in,
            centre_rest: c0,
            falloff: press_fall,
        };

        // SEAT family (buttock + thigh): plane patch.
        let seat = match seat_patch(def.kind) {
            Some((n_out, d_squash, disc_r)) => {
                let mut q_vert = idx[0];
                let mut q_key = f64::NEG_INFINITY;
                for &i in &idx {
                    let key = py_sum(&[
                        pos[i][0] * n_out[0],
                        pos[i][1] * n_out[1],
                        pos[i][2] * n_out[2],
                    ]);
                    if key > q_key {
                        q_key = key;
                        q_vert = i;
                    }
                }
                let q = pos[q_vert];
                let seat_max = seat_envelope(def.kind);
                let mut seat_delta = vec![[0.0; 3]; n_verts];
                let mut seat_fall = vec![0.0; n_verts];
                for &i in &idx {
                    let p = pos[i];
                    let s = py_sum(&[
                        (p[0] - q[0]) * -n_out[0],
                        (p[1] - q[1]) * -n_out[1],
                        (p[2] - q[2]) * -n_out[2],
                    ]);
                    let radial_vec = [
                        p[0] - q[0] + s * n_out[0],
                        p[1] - q[1] + s * n_out[1],
                        p[2] - q[2] + s * n_out[2],
                    ];
                    let radial = py_sum(&[
                        radial_vec[0] * radial_vec[0],
                        radial_vec[1] * radial_vec[1],
                        radial_vec[2] * radial_vec[2],
                    ])
                    .sqrt();
                    let fall = (1.0 - smoothstep(0.016, 0.030, s))
                        * (1.0 - smoothstep(0.8 * disc_r, disc_r, radial));
                    seat_fall[i] = fall;
                    let comp = (0.0f64).max(seat_max - s);
                    if comp <= 0.0 {
                        continue;
                    }
                    // Contact lift: verts the plane actually
                    // reaches get full compensation regardless
                    // of radial taper — the plane pushes all
                    // surface it touches. Still a pure function
                    // of signed distance to the patch.
                    let contact = 1.0 - smoothstep(seat_max - 0.002, seat_max + 0.002, s);
                    let lift = fall.max(contact);
                    for k in 0..3 {
                        seat_delta[i][k] += d_squash[k] * comp * lift;
                        seat_delta[i][k] += if radial > 1e-6 {
                            radial_vec[k] / radial.max(1e-6) * 0.5 * comp * fall
                        } else {
                            0.0
                        };
                    }
                }
                let sname = morph_name(def.kind, def.name, "Seat");
                let score = idx.iter().filter(|&&i| seat_fall[i] >= 0.5).count();
                println!("{}: seat {} (core fall>=0.5: {})", def.name, sname, score);
                morphs.push((sname.clone(), seat_delta));
                Some(SeatEntry {
                    morph: sname,
                    patch_point: q,
                    normal_out: n_out,
                    dir: d_squash,
                    disc_radius: disc_r,
                    falloff: seat_fall,
                })
            }
            None => None,
        };

        regions.push(RegionEntry {
            name: def.name,
            kind: def.kind,
            indices: idx,
            centre,
            root,
            tip,
            end,
            press,
            seat,
        });
    }

    // CONTROL morph: the trial defect, deliberately — buttock
    // seat authored with distance-to-BONE falloff (the trials'
    // proof authoring).
    let mut ctrl = vec![[0.0; 3]; n_verts];
    let mut ctrl_fall = vec![0.0; n_verts];
    for region_name in ["buttock_l", "buttock_r"] {
        let entry = regions
            .iter()
            .find(|r| r.name == region_name)
            .ok_or(T2aError::Missing("buttock region"))?;
        let (root, tip, end) = (entry.root, entry.tip, entry.end);
        let mut bot = f64::INFINITY;
        let mut top = f64::NEG_INFINITY;
        for &i in &entry.indices {
            bot = bot.min(pos[i][1]);
            top = top.max(pos[i][1]);
        }
        for &i in &entry.indices {
            let p = pos[i];
            let d1 = seg_point(p, root, tip).0;
            let d2 = seg_point(p, tip, end).0;
            let d = if d2 < d1 { d2 } else { d1 };
            let f = 1.0 - smoothstep(0.115 * 0.45, 0.115, d);
            let under = 1.0 - smoothstep(bot, top, p[1]);
            let dy = 0.030 * f * (0.25 + 0.75 * under);
            ctrl[i][1] = dy;
            ctrl[i][0] = 0.5 * dy * if p[0] >= entry.centre[0] { 1.0 } else { -1.0 };
            ctrl[i][2] = -0.3 * dy * f;
            ctrl_fall[i] = f;
        }
    }
    morphs.push(("CTRL_SeatBone".to_string(), ctrl));

    // --- append morph targets to the body primitive ---------------
    let mut sorted_names: Vec<&String> = morphs.iter().map(|(name, _)| name).collect();
    sorted_names.sort();
    let morph_by_name: HashMap<&str, &Vec<[f64; 3]>> =
        morphs.iter().map(|(name, d)| (name.as_str(), d)).collect();
    let added = sorted_names.len();
    for mname in &sorted_names {
        let deltas = morph_by_name[mname.as_str()];
        let acc = append_vec3_target(&mut gltf, &mut bin_data, deltas)?;
        {
            let meshes = gltf
                .get_mut("meshes")
                .and_then(JVal::as_arr_mut)
                .ok_or(T2aError::Missing("meshes"))?;
            let mesh = meshes.first_mut().ok_or(T2aError::Missing("mesh"))?;
            let prims = mesh
                .get_mut("primitives")
                .and_then(JVal::as_arr_mut)
                .ok_or(T2aError::Missing("primitives"))?;
            let prim = prims.first_mut().ok_or(T2aError::Missing("primitive"))?;
            prim.set_default("targets", JVal::Arr(vec![]))
                .as_arr_mut()
                .ok_or(T2aError::Missing("targets"))?
                .push(JVal::obj(vec![("POSITION", ji(acc as i64))]));
            let names = mesh
                .set_default("extras", JVal::Obj(vec![]))
                .set_default("targetNames", JVal::Arr(vec![]));
            names
                .as_arr_mut()
                .ok_or(T2aError::Missing("targetNames"))?
                .push(js(mname.as_str()));
        }
    }
    let total_targets = {
        let meshes = gltf
            .get("meshes")
            .and_then(JVal::as_arr)
            .ok_or(T2aError::Missing("meshes"))?;
        let mesh = meshes.first().ok_or(T2aError::Missing("mesh"))?;
        let prims = mesh
            .get("primitives")
            .and_then(JVal::as_arr)
            .ok_or(T2aError::Missing("primitives"))?;
        let prim = prims.first().ok_or(T2aError::Missing("primitive"))?;
        prim.get("targets")
            .and_then(JVal::as_arr)
            .map(|a| a.len())
            .unwrap_or(0)
    };
    {
        let bin_len = bin_data.len();
        let buffers = gltf
            .get_mut("buffers")
            .and_then(JVal::as_arr_mut)
            .ok_or(T2aError::Missing("buffers"))?;
        let buffer = buffers.first_mut().ok_or(T2aError::Missing("buffer"))?;
        buffer.set("byteLength", ji(bin_len as i64));
    }
    println!("morph targets now {total_targets} (added {added})");

    // --- the declaration -------------------------------------------
    let declaration = declaration(ua_l.2, ua_r.2);
    gltf.set_default("extensions", JVal::Obj(vec![]))
        .set("ai.qompass.torogao.softbody", declaration);
    let used = gltf.set_default("extensionsUsed", JVal::Arr(vec![]));
    let used_arr = used
        .as_arr_mut()
        .ok_or(T2aError::Missing("extensionsUsed"))?;
    if !used_arr
        .iter()
        .any(|v| v.as_str() == Some("ai.qompass.torogao.softbody"))
    {
        used_arr.push(js("ai.qompass.torogao.softbody"));
    }

    // --- serialize ---------------------------------------------------
    let out = glb::write_glb(&gltf, &bin_data);
    std::fs::write(&dst, &out).map_err(|e| T2aError::io(&dst, e))?;
    let carrier_sha = sha256_hex(&out);

    let mut regions_obj: Vec<(String, JVal)> = Vec::new();
    for entry in &regions {
        let mut obj: Vec<(String, JVal)> = vec![
            ("kind".to_string(), js(entry.kind)),
            ("indices".to_string(), jiarr(&entry.indices)),
            ("centre".to_string(), jarr3(entry.centre)),
            ("root".to_string(), jarr3(entry.root)),
            ("tip".to_string(), jarr3(entry.tip)),
            ("end".to_string(), jarr3(entry.end)),
            (
                "press".to_string(),
                JVal::obj(vec![
                    ("morph", js(&entry.press.morph)),
                    ("contact_vert", ji(entry.press.contact_vert as i64)),
                    ("contact_point", jarr3(entry.press.contact_point)),
                    ("dir", jarr3(entry.press.dir)),
                    ("centre_rest", jarr3(entry.press.centre_rest)),
                    ("falloff", jfarr(&entry.press.falloff)),
                ]),
            ),
        ];
        if let Some(seat) = &entry.seat {
            obj.push((
                "seat".to_string(),
                JVal::obj(vec![
                    ("morph", js(&seat.morph)),
                    ("patch_point", jarr3(seat.patch_point)),
                    ("normal_out", jarr3(seat.normal_out)),
                    ("dir", jarr3(seat.dir)),
                    ("disc_radius", jf(seat.disc_radius)),
                    ("falloff", jfarr(&seat.falloff)),
                ]),
            ));
        }
        regions_obj.push((entry.name.to_string(), JVal::Obj(obj)));
    }
    let sidecar = JVal::Obj(vec![
        (
            "press_envelope_m".to_string(),
            JVal::obj(vec![
                ("breast", jf(press_envelope("breast"))),
                ("buttock", jf(press_envelope("buttock"))),
                ("thigh", jf(press_envelope("thigh"))),
                ("belly", jf(press_envelope("belly"))),
                ("upper_arm", jf(press_envelope("upper_arm"))),
            ]),
        ),
        (
            "seat_envelope_m".to_string(),
            JVal::obj(vec![
                ("buttock", jf(seat_envelope("buttock"))),
                ("thigh", jf(seat_envelope("thigh"))),
            ]),
        ),
        ("sphere_radius_m".to_string(), jf(SPHERE_R)),
        ("regions".to_string(), JVal::Obj(regions_obj)),
        (
            "control".to_string(),
            JVal::obj(vec![
                ("morph", js("CTRL_SeatBone")),
                ("falloff", jfarr(&ctrl_fall)),
                (
                    "note",
                    js("bone-distance falloff; the seat gate must FAIL this"),
                ),
            ]),
        ),
        ("carrier_sha256".to_string(), js(&carrier_sha)),
        ("source_sha256".to_string(), js(EXPECTED_SHA)),
    ]);
    std::fs::write(&regions_out, pyjson::dump_default(&sidecar))
        .map_err(|e| T2aError::io(&regions_out, e))?;
    println!("wrote {} ({} bytes)", dst.display(), out.len());
    println!("carrier sha256 {carrier_sha}");
    println!("wrote {}", regions_out.display());
    Ok(())
}

/// Append one morph target's VEC3 data to the BIN chunk and
/// register its bufferView + accessor (the Python's
/// `append_vec3_target`); returns the accessor index.
fn append_vec3_target(
    gltf: &mut JVal,
    bin_data: &mut Vec<u8>,
    deltas: &[[f64; 3]],
) -> Result<usize, T2aError> {
    while bin_data.len() % 4 != 0 {
        bin_data.push(0);
    }
    let off = bin_data.len();
    bin_data.extend_from_slice(&glb::pack_vec3_f32(deltas));
    let mut mn = [f64::INFINITY; 3];
    let mut mx = [f64::NEG_INFINITY; 3];
    for d in deltas {
        for k in 0..3 {
            mn[k] = mn[k].min(d[k]);
            mx[k] = mx[k].max(d[k]);
        }
    }
    let byte_length = deltas.len() * 12;
    let buffer_views = gltf
        .get_mut("bufferViews")
        .and_then(JVal::as_arr_mut)
        .ok_or(T2aError::Missing("bufferViews"))?;
    buffer_views.push(JVal::obj(vec![
        ("buffer", ji(0)),
        ("byteOffset", ji(off as i64)),
        ("byteLength", ji(byte_length as i64)),
    ]));
    let bv_index = buffer_views.len() - 1;
    let accessors = gltf
        .get_mut("accessors")
        .and_then(JVal::as_arr_mut)
        .ok_or(T2aError::Missing("accessors"))?;
    accessors.push(JVal::obj(vec![
        ("bufferView", ji(bv_index as i64)),
        ("componentType", ji(5126)),
        ("count", ji(deltas.len() as i64)),
        ("type", js("VEC3")),
        ("min", jarr3(mn)),
        ("max", jarr3(mx)),
    ]));
    Ok(accessors.len() - 1)
}

// --- the softbody declaration (a data literal in the Python) ------

fn decl_psd(kind: &str, region_name: &str, with_seat: bool) -> JVal {
    let mut entries: Vec<(&str, JVal)> = vec![
        ("press_morph", js(&morph_name(kind, region_name, "Press"))),
        ("press_max_depth_m", jf(press_envelope(kind))),
    ];
    if with_seat {
        entries.push(("seat_morph", js(&morph_name(kind, region_name, "Seat"))));
        entries.push(("seat_max_depth_m", jf(seat_envelope(kind))));
    }
    JVal::obj(entries)
}

fn decl_region(
    name: &str,
    kind: &str,
    chain: &str,
    joints: &[&str],
    end_offset: JVal,
    groups: &[&str],
    psd: Option<JVal>,
) -> JVal {
    let (size, firm) = size_firm(kind);
    let mut entries: Vec<(&str, JVal)> = vec![
        ("name", js(name)),
        ("kind", js(kind)),
        ("params", JVal::Obj(vec![])),
        (
            "chains",
            JVal::Arr(vec![JVal::obj(vec![
                ("name", js(chain)),
                ("joints", JVal::Arr(joints.iter().map(|j| js(j)).collect())),
                ("end_offset", end_offset),
            ])]),
        ),
        (
            "collider_groups",
            JVal::Arr(groups.iter().map(|g| js(g)).collect()),
        ),
        ("size_norm", jf(size)),
        ("firmness", jf(firm)),
    ];
    if let Some(psd) = psd {
        entries.push(("psd", psd));
    }
    JVal::obj(entries)
}

fn declaration(ua_l_end: [f64; 3], ua_r_end: [f64; 3]) -> JVal {
    let lit3 = |a: JVal, b: JVal, c: JVal| JVal::Arr(vec![a, b, c]);
    JVal::obj(vec![
        ("version", ji(1)),
        (
            "collider_groups",
            JVal::Arr(vec![
                JVal::obj(vec![
                    ("name", js("body_guard")),
                    (
                        "colliders",
                        JVal::Arr(vec![
                            JVal::obj(vec![
                                ("kind", js("sphere")),
                                ("node", js("mixamorig:Spine2")),
                                ("offset", lit3(ji(0), ji(0), ji(0))),
                                ("radius", jf(0.10)),
                            ]),
                            JVal::obj(vec![
                                ("kind", js("capsule")),
                                ("node", js("mixamorig:Spine")),
                                ("offset", lit3(ji(0), jf(0.02), ji(0))),
                                ("tail", lit3(ji(0), jf(0.13), ji(0))),
                                ("radius", jf(0.04)),
                            ]),
                        ]),
                    ),
                ]),
                JVal::obj(vec![
                    ("name", js("seat")),
                    (
                        "colliders",
                        JVal::Arr(vec![JVal::obj(vec![
                            ("kind", js("plane")),
                            ("node", js("SeatAnchor")),
                            ("offset", lit3(ji(0), ji(0), ji(0))),
                            ("normal", lit3(ji(0), ji(1), ji(0))),
                        ])]),
                    ),
                ]),
            ]),
        ),
        (
            "regions",
            JVal::Arr(vec![
                decl_region(
                    "breast_l",
                    "breast",
                    "breast_l_chain",
                    &["Breast_L_1", "Breast_L_2"],
                    lit3(ji(0), jf(-0.04), jf(0.015)),
                    &["body_guard"],
                    Some(decl_psd("breast", "breast_l", false)),
                ),
                decl_region(
                    "breast_r",
                    "breast",
                    "breast_r_chain",
                    &["Breast_R_1", "Breast_R_2"],
                    lit3(ji(0), jf(-0.04), jf(0.015)),
                    &["body_guard"],
                    Some(decl_psd("breast", "breast_r", false)),
                ),
                decl_region(
                    "buttock_l",
                    "buttock",
                    "buttock_l_chain",
                    &["Buttock_L_1", "Buttock_L_2"],
                    lit3(ji(0), jf(-0.045), jf(-0.01)),
                    &["body_guard", "seat"],
                    Some(decl_psd("buttock", "buttock_l", true)),
                ),
                decl_region(
                    "buttock_r",
                    "buttock",
                    "buttock_r_chain",
                    &["Buttock_R_1", "Buttock_R_2"],
                    lit3(ji(0), jf(-0.045), jf(-0.01)),
                    &["body_guard", "seat"],
                    Some(decl_psd("buttock", "buttock_r", true)),
                ),
                decl_region(
                    "thigh_l",
                    "thigh",
                    "thigh_l_chain",
                    &["ThighSoft_L_1", "ThighSoft_L_2"],
                    lit3(ji(0), jf(-0.055), jf(0.0)),
                    &["body_guard", "seat"],
                    Some(decl_psd("thigh", "thigh_l", true)),
                ),
                decl_region(
                    "thigh_r",
                    "thigh",
                    "thigh_r_chain",
                    &["ThighSoft_R_1", "ThighSoft_R_2"],
                    lit3(ji(0), jf(-0.055), jf(0.0)),
                    &["body_guard", "seat"],
                    Some(decl_psd("thigh", "thigh_r", true)),
                ),
                decl_region(
                    "belly",
                    "belly",
                    "belly_chain",
                    &["Belly_1", "Belly_2"],
                    lit3(ji(0), jf(-0.04), jf(0.01)),
                    &["body_guard"],
                    Some(decl_psd("belly", "belly", false)),
                ),
                decl_region(
                    "upper_arm_l",
                    "upper_arm",
                    "upper_arm_l_chain",
                    &["UpperArmSoft_L_1", "UpperArmSoft_L_2"],
                    jarr3(ua_l_end),
                    &["body_guard"],
                    Some(decl_psd("upper_arm", "upper_arm_l", false)),
                ),
                decl_region(
                    "upper_arm_r",
                    "upper_arm",
                    "upper_arm_r_chain",
                    &["UpperArmSoft_R_1", "UpperArmSoft_R_2"],
                    jarr3(ua_r_end),
                    &["body_guard"],
                    Some(decl_psd("upper_arm", "upper_arm_r", false)),
                ),
            ]),
        ),
        (
            "garments",
            JVal::Arr(vec![
                JVal::obj(vec![
                    ("name", js("nude")),
                    ("default", JVal::Bool(true)),
                    ("envelopes", JVal::Arr(vec![])),
                ]),
                JVal::obj(vec![
                    ("name", js("skirt_loose")),
                    (
                        "envelopes",
                        JVal::Arr(vec![
                            JVal::obj(vec![
                                ("region_kind", js("buttock")),
                                ("amplitude", jf(1.0)),
                                ("stiffness", jf(1.0)),
                                ("damping", jf(1.0)),
                            ]),
                            JVal::obj(vec![
                                ("region_kind", js("thigh")),
                                ("amplitude", jf(1.0)),
                                ("stiffness", jf(1.0)),
                                ("damping", jf(1.0)),
                            ]),
                        ]),
                    ),
                ]),
                JVal::obj(vec![
                    ("name", js("leather_pants")),
                    (
                        "envelopes",
                        JVal::Arr(vec![
                            JVal::obj(vec![
                                ("region_kind", js("buttock")),
                                ("amplitude", jf(0.35)),
                                ("stiffness", jf(1.7)),
                                ("damping", jf(1.35)),
                            ]),
                            JVal::obj(vec![
                                ("region_kind", js("thigh")),
                                ("amplitude", jf(0.5)),
                                ("stiffness", jf(1.5)),
                                ("damping", jf(1.3)),
                            ]),
                        ]),
                    ),
                ]),
            ]),
        ),
        (
            "impulse_profiles",
            JVal::Arr(vec![JVal::obj(vec![
                ("name", js("spank")),
                (
                    "targets",
                    JVal::Arr(vec![
                        JVal::obj(vec![("region_kind", js("buttock")), ("scale", jf(1.0))]),
                        JVal::obj(vec![("region_kind", js("thigh")), ("scale", jf(0.35))]),
                        JVal::obj(vec![("region_kind", js("belly")), ("scale", jf(0.15))]),
                    ]),
                ),
                (
                    "dent",
                    JVal::Arr(vec![JVal::obj(vec![
                        ("region_kind", js("buttock")),
                        ("scale", jf(1.0)),
                        ("decay_s", jf(0.28)),
                    ])]),
                ),
            ])]),
        ),
        (
            "lactation",
            JVal::obj(vec![
                (
                    "anchors",
                    JVal::obj(vec![("left", js("Nipple_L")), ("right", js("Nipple_R"))]),
                ),
                (
                    "morphs",
                    JVal::obj(vec![
                        ("fullness", js("Bust_Fullness")),
                        ("letdown", js("Bust_Letdown")),
                        ("droplet", js("Nipple_Droplet")),
                    ]),
                ),
                ("wetness_channel", js("lact_wetness")),
            ]),
        ),
        (
            "reaction",
            JVal::obj(vec![
                ("state_param", js("arousal")),
                ("tiers", JVal::Arr(vec![jf(0.25), jf(0.55), jf(0.8)])),
                (
                    "tremor",
                    JVal::obj(vec![
                        ("channel", js("tremor")),
                        ("max_amplitude", jf(0.012)),
                        ("frequency_hz", jf(9.0)),
                    ]),
                ),
                (
                    "arch",
                    JVal::obj(vec![("channel", js("arch")), ("gain", jf(1.0))]),
                ),
                (
                    "recoil",
                    JVal::obj(vec![("profile", js("spank")), ("gain", jf(0.6))]),
                ),
            ]),
        ),
    ])
}
