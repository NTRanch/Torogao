//! Port of `tools/foundry/spring_derivation.py`: derives the PMX
//! rigid-body + type-0 6DOF spring-joint record set for a
//! `foundry-physics/1` section, using the preset / feel-profile
//! vocabulary in `tools/foundry/spring_profiles.json` (included at
//! build time — the tree's own copy, as the Python module loaded
//! the file beside itself). Pure function of (section, profiles):
//! same inputs, byte-identical records under `pyjson::dumps`.
//! Error strings mirror the Python `ValueError` messages.

use crate::pyjson::*;
use fancy_regex::Regex;
use serde_json::Value;
use std::collections::{BTreeSet, HashMap};

pub const SECTION_FORMAT: &str = "foundry-physics/1";
pub const RECORDS_FORMAT: &str = "foundry-physics-records/1";

const PROFILES_JSON: &str = include_str!("../../../tools/foundry/spring_profiles.json");

pub fn load_profiles() -> Value {
    serde_json::from_str(PROFILES_JSON).expect("spring_profiles.json parses")
}

pub type PResult<T> = Result<T, String>;

fn get<'a>(v: &'a Value, key: &str) -> Option<&'a Value> {
    v.as_object().and_then(|m| m.get(key))
}

fn get_or<'a>(v: &'a Value, key: &str, default: &'a Value) -> &'a Value {
    get(v, key).unwrap_or(default)
}

fn re_compile(pat: &str, icase: bool, anchored: bool) -> Regex {
    let mut p = String::new();
    if icase {
        p.push_str("(?i)");
    }
    if anchored {
        p.push_str("\\A(?:");
        p.push_str(pat);
        p.push(')');
    } else {
        p.push_str(pat);
    }
    Regex::new(&p).expect("regex compiles")
}

fn re_search(pat: &str, icase: bool, text: &str) -> bool {
    re_compile(pat, icase, false)
        .find(text)
        .map(|m| m.is_some())
        .unwrap_or(false)
}

fn re_match(pat: &str, icase: bool, text: &str) -> bool {
    re_compile(pat, icase, true)
        .find(text)
        .map(|m| m.is_some())
        .unwrap_or(false)
}

fn re_match_group1(pat: &str, icase: bool, text: &str) -> Option<String> {
    let caps = re_compile(pat, icase, true).captures(text).ok()??;
    caps.get(1).map(|m| m.as_str().to_string())
}

/// Python `%g` (6 significant digits) for the refusal messages.
pub fn fmt_g(x: f64) -> String {
    if x == 0.0 {
        return "0".into();
    }
    let s = format!("{:.5e}", x.abs()); // d.dddde<exp>
    let (mant, exp) = s.split_once('e').unwrap();
    let exp: i32 = exp.parse().unwrap();
    let mut digits: String = mant.chars().filter(|c| *c != '.').collect();
    while digits.len() > 1 && digits.ends_with('0') {
        digits.pop();
    }
    let neg = x < 0.0;
    let mut out = String::new();
    if neg {
        out.push('-');
    }
    if !(-4..6).contains(&exp) {
        out.push_str(&digits[..1]);
        if digits.len() > 1 {
            out.push('.');
            out.push_str(&digits[1..]);
        }
        out.push('e');
        out.push(if exp < 0 { '-' } else { '+' });
        out.push_str(&format!("{:02}", exp.abs()));
    } else if exp >= 0 {
        let e = exp as usize;
        if digits.len() > e + 1 {
            out.push_str(&digits[..e + 1]);
            out.push('.');
            out.push_str(&digits[e + 1..]);
        } else {
            out.push_str(&digits);
            for _ in 0..(e + 1 - digits.len()) {
                out.push('0');
            }
        }
    } else {
        out.push_str("0.");
        for _ in 0..(-exp - 1) {
            out.push('0');
        }
        out.push_str(&digits);
    }
    out
}

pub fn resolve_preset(profiles: &Value, key: &str) -> PResult<Value> {
    let presets = get(profiles, "presets").expect("presets");
    let p = get(presets, key)
        .ok_or_else(|| format!("spring_derivation: unknown preset {}", repr_str(key)))?;
    if get(p, "extends").is_none() {
        let mut out = p.as_object().unwrap().clone();
        out.insert("key".into(), strv(key));
        return Ok(Value::Object(out));
    }
    let base = get(presets, get(p, "extends").unwrap().as_str().unwrap()).expect("extends target");
    let mut merged = base.as_object().unwrap().clone();
    for (k, v) in p.as_object().unwrap() {
        if k != "extends" {
            merged.insert(k.clone(), v.clone());
        }
    }
    merged.insert("key".into(), strv(key));
    Ok(Value::Object(merged))
}

pub fn resolve_profile(profiles: &Value, refv: Option<&Value>) -> PResult<Value> {
    let default = get(profiles, "default_profile").unwrap().clone();
    let r = refv.unwrap_or(&default);
    for p in get(profiles, "profiles").unwrap().as_array().unwrap() {
        let id_match = r.is_string() && get(p, "id") == Some(r);
        let idx_match = r.is_number() && get(p, "index").and_then(|i| i.as_f64()) == r.as_f64();
        if id_match || idx_match {
            return Ok(p.clone());
        }
    }
    Err(format!("spring_derivation: unknown profile {}", py_repr(r)))
}

/// Port of the artefact's sideName(): +1 left, -1 right, 0 none.
pub fn side_of(name: &str) -> i32 {
    let s = name;
    if s.starts_with('左')
        || s.ends_with('左')
        || re_match(r"left(?:[ _.-]|$)", true, s)
        || re_search(r"[ _.-](?:left|l)$", true, s)
    {
        return 1;
    }
    if s.starts_with('右')
        || s.ends_with('右')
        || re_match(r"right(?:[ _.-]|$)", true, s)
        || re_search(r"[ _.-](?:right|r)$", true, s)
    {
        return -1;
    }
    if let Some(g) = re_match_group1(r"([lr])(?:[ _.-]|(?=glute|butt|thigh))", true, s) {
        return if g.to_lowercase() == "l" { 1 } else { -1 };
    }
    0
}

pub fn match_preset(profiles: &Value, bone_name: &str) -> Option<String> {
    let presets = get(profiles, "presets").unwrap();
    for keyv in get(profiles, "preset_match_order")
        .unwrap()
        .as_array()
        .unwrap()
    {
        let key = keyv.as_str().unwrap();
        let p = get(presets, key).unwrap();
        let flags = get(p, "bone_names_flags")
            .and_then(|f| f.as_str())
            .unwrap_or("");
        let icase = flags.contains('i');
        let pat = get(p, "bone_names").unwrap().as_str().unwrap();
        if re_search(pat, icase, bone_name) {
            if key == "hip" {
                match side_of(bone_name) {
                    1 => return Some("hip_left".into()),
                    -1 => return Some("hip_right".into()),
                    _ => {}
                }
            }
            return Some(key.to_string());
        }
    }
    None
}

fn unit(v: &[f64; 3]) -> f64 {
    (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt()
}

fn atelier_dynamic(x: &Value) -> bool {
    let mode = get(x, "mode").and_then(|m| m.as_f64()).unwrap_or(0.0);
    if mode <= 0.0 {
        return false;
    }
    if get(x, "en").and_then(|e| e.as_str()) == Some("PP Dynamic") {
        return true;
    }
    let name = get(x, "name").and_then(|n| n.as_str()).unwrap_or("");
    re_match(r"^PP[0-9]+$", false, name)
}

fn valid_group(v: Option<&Value>) -> Option<i64> {
    let n = v?.as_number()?;
    if n.is_i64() || n.is_u64() {
        let g = n.as_i64()?;
        if (0..=15).contains(&g) {
            return Some(g);
        }
    }
    None
}

struct Bone {
    name: String,
    parent_name: Option<String>,
    parent: i64,
    pos: [f64; 3],
    tail: Option<[f64; 3]>,
    tail_off: Option<[f64; 3]>,
    layer: Value,
}

pub struct Model {
    profiles: Value,
    height: f64,
    bones: Vec<Bone>,
    bone_index: HashMap<String, usize>,
    rigids: Vec<Value>,
    joints: Vec<Value>,
    new_rigids: Vec<Value>,
    new_joints: Vec<Value>,
    bones_added: Vec<Value>,
    weight_patches: Vec<Value>,
    plans: Vec<Value>,
}

fn v3(v: &Value) -> [f64; 3] {
    let a = vec_f64(v);
    [a[0], a[1], a[2]]
}

impl Model {
    fn new(section: &Value, profiles: &Value) -> PResult<Model> {
        let height = get(section, "height")
            .and_then(|h| h.as_f64())
            .ok_or("spring_derivation: section carries no height")?;
        let mut bones: Vec<Bone> = Vec::new();
        let mut bone_index: HashMap<String, usize> = HashMap::new();
        if let Some(bs) = get(section, "bones").and_then(|b| b.as_array()) {
            for b in bs {
                let name = get(b, "name").unwrap().as_str().unwrap().to_string();
                bone_index.insert(name.clone(), bones.len());
                bones.push(Bone {
                    name,
                    parent_name: get(b, "parent")
                        .and_then(|p| p.as_str())
                        .map(|s| s.to_string()),
                    parent: -1,
                    pos: v3(get(b, "pos").unwrap()),
                    tail: get(b, "tail").map(v3),
                    tail_off: None,
                    layer: get_or(b, "layer", &Value::from(0)).clone(),
                });
            }
        }
        for bone in bones.iter_mut() {
            if let Some(pn) = bone.parent_name.clone() {
                match bone_index.get(&pn) {
                    Some(&pi) => bone.parent = pi as i64,
                    None => {
                        return Err(format!(
                            "spring_derivation: bone {} has unknown parent {}",
                            repr_str(&bone.name),
                            repr_str(&pn)
                        ));
                    }
                }
            }
        }
        let mut rigids: Vec<Value> = Vec::new();
        if let Some(rs) = get(section, "existing_rigids").and_then(|r| r.as_array()) {
            for r in rs {
                let mut rec = r.as_object().unwrap().clone();
                let bref = rec.get("bone").cloned().unwrap_or(Value::Null);
                let idx = bone_idx_of(&bone_index, &bref)?;
                rec.insert("bone".into(), Value::from(idx));
                rigids.push(Value::Object(rec));
            }
        }
        let joints: Vec<Value> = get(section, "existing_joints")
            .and_then(|j| j.as_array())
            .cloned()
            .unwrap_or_default();
        Ok(Model {
            profiles: profiles.clone(),
            height,
            bones,
            bone_index,
            rigids,
            joints,
            new_rigids: Vec::new(),
            new_joints: Vec::new(),
            bones_added: Vec::new(),
            weight_patches: Vec::new(),
            plans: Vec::new(),
        })
    }

    fn bone_idx(&self, refv: &Value) -> PResult<i64> {
        bone_idx_of(&self.bone_index, refv)
    }

    fn bone_span(&self, idx: usize) -> [f64; 3] {
        let z = &self.bones[idx];
        if let Some(t) = z.tail {
            return t;
        }
        if let Some(off) = z.tail_off {
            return [z.pos[0] + off[0], z.pos[1] + off[1], z.pos[2] + off[2]];
        }
        for c in &self.bones {
            if c.parent == idx as i64 {
                let d = [
                    c.pos[0] - z.pos[0],
                    c.pos[1] - z.pos[1],
                    c.pos[2] - z.pos[2],
                ];
                if unit(&d) > 1e-6 {
                    return c.pos;
                }
            }
        }
        let drop = as_f64(
            get(
                get(&self.profiles, "derivation").unwrap(),
                "tail_fallback_drop_frac",
            )
            .unwrap(),
        );
        [z.pos[0], z.pos[1] - self.height * drop, z.pos[2]]
    }
}

fn bone_idx_of(index: &HashMap<String, usize>, refv: &Value) -> PResult<i64> {
    if let Some(i) = refv.as_i64() {
        return Ok(i);
    }
    if let Some(u) = refv.as_u64() {
        return Ok(u as i64);
    }
    if let Some(name) = refv.as_str() {
        return index
            .get(name)
            .map(|i| *i as i64)
            .ok_or_else(|| format!("spring_derivation: unknown bone {}", repr_str(name)));
    }
    Err(format!("spring_derivation: unknown bone {}", py_repr(refv)))
}

fn new_collision_group(rigids: &[Value]) -> Option<i64> {
    let mut groups: Vec<Vec<&Value>> = vec![Vec::new(); 16];
    for x in rigids {
        if let Some(g) = valid_group(get(x, "group")) {
            groups[g as usize].push(x);
        }
    }
    for g in (0..=14).rev() {
        let members = &groups[g as usize];
        if !members.is_empty()
            && members.iter().all(|x| {
                atelier_dynamic(x)
                    && (get(x, "mask").and_then(|m| m.as_i64()).unwrap_or(0) & (1i64 << g)) != 0
            })
        {
            return Some(g);
        }
    }
    for g in (0..=14).rev() {
        if groups[g as usize].is_empty() {
            return Some(g);
        }
    }
    if groups[15].is_empty() {
        Some(15)
    } else {
        None
    }
}

struct Plan {
    mask: i64,
    groups: Vec<i64>,
    shared: Vec<i64>,
}

fn collision_plan(model: &Model, i: usize, base_mask: i64) -> PResult<Plan> {
    let x = &model.rigids[i];
    let xgroup = valid_group(get(x, "group")).ok_or_else(|| {
        format!(
            "spring_derivation: collision plan needs a valid group on rigid {}",
            i
        )
    })?;
    let mut named: BTreeSet<usize> = BTreeSet::new();
    for j in &model.joints {
        let a = get(j, "a").and_then(|v| v.as_i64());
        let b = get(j, "b").and_then(|v| v.as_i64());
        if a == Some(i as i64) && b != Some(i as i64) {
            named.insert(b.unwrap() as usize);
        }
        if b == Some(i as i64) && a != Some(i as i64) {
            named.insert(a.unwrap() as usize);
        }
    }
    let xbone = get(x, "bone").and_then(|v| v.as_i64()).unwrap_or(-1);
    if xbone >= 0 {
        let parent = model.bones[xbone as usize].parent;
        for (k, b) in model.rigids.iter().enumerate() {
            if k == i {
                continue;
            }
            let bbone = get(b, "bone").and_then(|v| v.as_i64());
            if bbone == Some(xbone)
                || (atelier_dynamic(x)
                    && bbone == Some(parent)
                    && get(b, "mode").and_then(|m| m.as_f64()) == Some(0.0))
            {
                named.insert(k);
            }
        }
    }
    let mut groups: BTreeSet<i64> = BTreeSet::new();
    for &k in &named {
        let b = &model.rigids[k];
        if let Some(g) = valid_group(get(b, "group")) {
            let bmask = get(b, "mask").and_then(|m| m.as_i64()).unwrap_or(0);
            if bmask & (1i64 << xgroup) == 0 {
                groups.insert(g);
            }
        }
    }
    if atelier_dynamic(x)
        && model.rigids.iter().enumerate().all(|(k, other)| {
            k == i || valid_group(get(other, "group")) != Some(xgroup) || atelier_dynamic(other)
        })
    {
        groups.insert(xgroup);
    }
    let mut bits: i64 = 0;
    for g in &groups {
        bits |= 1i64 << g;
    }
    let mask = (base_mask | bits) & 0xFFFF;
    let shared: Vec<i64> = groups
        .iter()
        .filter(|&&g| {
            model.rigids.iter().enumerate().any(|(k, b)| {
                k != i
                    && valid_group(get(b, "group")) == Some(g)
                    && !named.contains(&k)
                    && !atelier_dynamic(b)
                    && (get(b, "mask").and_then(|m| m.as_i64()).unwrap_or(0) & (1i64 << xgroup))
                        == 0
            })
        })
        .cloned()
        .collect();
    Ok(Plan {
        mask,
        groups: groups.into_iter().collect(),
        shared,
    })
}

fn set(v: &mut Value, key: &str, val: Value) {
    v.as_object_mut().unwrap().insert(key.into(), val);
}

fn apply_motion(
    model: &Model,
    rigid: &mut Value,
    joint: &mut Value,
    preset: &Value,
    profile: &Value,
) {
    let d = get(&model.profiles, "derivation").unwrap().clone();
    let reach = as_f64(get(preset, "move").unwrap())
        * model.height
        * as_f64(get(&d, "reach_factor").unwrap());
    let angle = as_f64(get(preset, "rot_deg").unwrap()).to_radians();
    if get(profile, "index").and_then(|i| i.as_i64()) == Some(0) {
        set(rigid, "mass", fnum(as_f64(get(preset, "mass").unwrap())));
        set(rigid, "damp", fnum(as_f64(get(preset, "damp").unwrap())));
        set(rigid, "adamp", fnum(as_f64(get(preset, "adamp").unwrap())));
    } else {
        set(
            rigid,
            "mass",
            mul(
                get(preset, "mass").unwrap(),
                get(profile, "mass_factor").unwrap(),
            ),
        );
        let damp = (as_f64(get(preset, "damp").unwrap())
            + as_f64(get(profile, "damp_offset").unwrap()))
        .min(as_f64(get(&model.profiles, "damp_cap").unwrap()));
        set(rigid, "damp", fnum(damp));
        let adamp = (as_f64(get(preset, "adamp").unwrap())
            + as_f64(get(profile, "adamp_offset").unwrap()))
        .min(as_f64(get(&model.profiles, "adamp_cap").unwrap()));
        set(rigid, "adamp", fnum(adamp));
    }
    let mult = |key: &str| -> Vec<Value> { get(profile, key).unwrap().as_array().unwrap().clone() };
    let hi: Vec<f64> = mult("move_mult")
        .iter()
        .map(|a| as_f64(a) * reach)
        .collect();
    set(joint, "hi", farr(&hi));
    set(
        joint,
        "lo",
        farr(&hi.iter().map(|v| -v).collect::<Vec<_>>()),
    );
    let ahi: Vec<f64> = mult("angle_mult")
        .iter()
        .map(|a| as_f64(a) * angle)
        .collect();
    set(joint, "ahi", farr(&ahi));
    set(
        joint,
        "alo",
        farr(&ahi.iter().map(|v| -v).collect::<Vec<_>>()),
    );
    let stiff = get(preset, "stiff").unwrap().clone();
    let spring: Vec<Value> = mult("spring_mult").iter().map(|a| mul(a, &stiff)).collect();
    set(joint, "spring", arr(spring));
    let asf = as_f64(get(&d, "angular_spring_factor").unwrap());
    let aspring: Vec<Value> = mult("aspring_mult")
        .iter()
        .map(|a| fnum(as_f64(&mul(a, &stiff)) * asf))
        .collect();
    set(joint, "aspring", arr(aspring));
}

fn add_part(
    model: &mut Model,
    bone_idx: usize,
    preset_key: &str,
    profile: &Value,
) -> PResult<(usize, usize, usize)> {
    let profiles = model.profiles.clone();
    let d = get(&profiles, "derivation").unwrap().clone();
    let preset = resolve_preset(&profiles, preset_key)?;
    let (zname, zparent, zpos) = {
        let z = &model.bones[bone_idx];
        (z.name.clone(), z.parent, z.pos)
    };
    if zparent < 0 || zparent == bone_idx as i64 {
        return Err(format!(
            "spring_derivation: bone {} has no parent; cannot anchor physics",
            repr_str(&zname)
        ));
    }
    let dup = model.rigids.iter().any(|r| {
        get(r, "bone").and_then(|b| b.as_i64()) == Some(bone_idx as i64)
            && !matches!(get(r, "mode"), Some(m) if m.as_f64() == Some(0.0))
    });
    if dup {
        return Err(format!(
            "spring_derivation: bone {} already has a dynamic rigid body",
            repr_str(&zname)
        ));
    }
    let tail = model.bone_span(bone_idx);
    let dv = [tail[0] - zpos[0], tail[1] - zpos[1], tail[2] - zpos[2]];
    let length = unit(&dv).max(0.0001);
    let h = model.height;
    let cap = get(&d, "capsule").unwrap();
    let radius = (as_f64(get(cap, "radius_min_frac").unwrap()) * h).max(
        (as_f64(get(cap, "radius_max_frac").unwrap()) * h)
            .min(length * as_f64(get(cap, "radius_span_frac").unwrap())),
    );
    let size = [
        radius,
        (length * as_f64(get(cap, "length_factor").unwrap()) - radius * 2.0).max(0.0),
        radius,
    ];
    let rot = [
        dv[2].atan2(dv[1]),
        0.0,
        -dv[0].atan2((dv[1] * dv[1] + dv[2] * dv[2]).sqrt()),
    ];
    let cf = as_f64(get(cap, "centre_frac").unwrap());
    let pos = [
        zpos[0] + dv[0] * cf,
        zpos[1] + dv[1] * cf,
        zpos[2] + dv[2] * cf,
    ];
    let a = model.rigids.len();
    let dyn_i = a + 1;
    let q = model.joints.len();
    let auto = new_collision_group(&model.rigids);
    let anc = get(&d, "anchor").unwrap();
    let rf = as_f64(get(anc, "radius_factor").unwrap());
    let anchor = obj(vec![
        ("name", strv(&format!("{} / 固定", zname))),
        ("en", strv("PP Anchor")),
        ("bone", Value::from(zparent)),
        ("group", Value::from(if auto == Some(15) { 14 } else { 15 })),
        ("mask", get(anc, "mask").unwrap().clone()),
        ("shape", get(anc, "shape").unwrap().clone()),
        ("size", farr(&[radius * rf, radius * rf, radius * rf])),
        ("pos", farr(&zpos)),
        ("rot", farr(&[0.0, 0.0, 0.0])),
        ("mass", fnum(0.0)),
        ("damp", get(anc, "damp").unwrap().clone()),
        ("adamp", get(anc, "adamp").unwrap().clone()),
        ("bounce", get(anc, "bounce").unwrap().clone()),
        ("friction", get(anc, "friction").unwrap().clone()),
        ("mode", get(anc, "mode").unwrap().clone()),
    ]);
    let dyncfg = get(&d, "dynamic").unwrap();
    let label_ja = get(&preset, "label_ja").unwrap().as_str().unwrap();
    let mut dynamic = obj(vec![
        ("name", strv(&format!("{} / {}", zname, label_ja))),
        ("en", strv("PP Dynamic")),
        ("bone", Value::from(bone_idx as i64)),
        ("group", Value::from(auto.unwrap_or(15))),
        ("mask", get(dyncfg, "mask").unwrap().clone()),
        ("shape", get(dyncfg, "shape").unwrap().clone()),
        ("size", farr(&size)),
        ("pos", farr(&pos)),
        ("rot", farr(&rot)),
        ("mass", fnum(as_f64(get(&preset, "mass").unwrap()))),
        ("damp", fnum(as_f64(get(&preset, "damp").unwrap()))),
        ("adamp", fnum(as_f64(get(&preset, "adamp").unwrap()))),
        ("bounce", get(dyncfg, "bounce").unwrap().clone()),
        ("friction", get(dyncfg, "friction").unwrap().clone()),
        ("mode", get(dyncfg, "mode").unwrap().clone()),
    ]);
    let v = as_f64(get(&preset, "move").unwrap()) * h * as_f64(get(&d, "reach_factor").unwrap());
    let ang = as_f64(get(&preset, "rot_deg").unwrap()).to_radians();
    let stiff = get(&preset, "stiff").unwrap().clone();
    let asf = as_f64(get(&d, "angular_spring_factor").unwrap());
    let mut joint = obj(vec![
        ("name", strv(&format!("{} / ばね", zname))),
        ("en", strv("PP Spring")),
        ("type", Value::from(0)),
        ("a", Value::from(a as i64)),
        ("b", Value::from(dyn_i as i64)),
        ("pos", farr(&zpos)),
        ("rot", farr(&[0.0, 0.0, 0.0])),
        ("lo", farr(&[-v, -v, -v])),
        ("hi", farr(&[v, v, v])),
        ("alo", farr(&[-ang, -ang, -ang])),
        ("ahi", farr(&[ang, ang, ang])),
        (
            "spring",
            farr(&[as_f64(&stiff), as_f64(&stiff), as_f64(&stiff)]),
        ),
        (
            "aspring",
            farr(&[
                as_f64(&stiff) * asf,
                as_f64(&stiff) * asf,
                as_f64(&stiff) * asf,
            ]),
        ),
    ]);
    apply_motion(model, &mut dynamic, &mut joint, &preset, profile);
    model.rigids.push(anchor.clone());
    model.rigids.push(dynamic);
    model.joints.push(joint.clone());
    if auto.is_some() {
        let plan = collision_plan(model, dyn_i, 0)?;
        let dyn_rec = &mut model.rigids[dyn_i];
        set(dyn_rec, "mask", Value::from(plan.mask));
        model.plans.push(obj(vec![
            ("rigid", Value::from(dyn_i as i64)),
            (
                "groups",
                arr(plan.groups.iter().map(|g| Value::from(*g)).collect()),
            ),
            (
                "shared",
                arr(plan.shared.iter().map(|g| Value::from(*g)).collect()),
            ),
        ]));
    }
    let dyn_final = model.rigids[dyn_i].clone();
    let mut anchor_out = anchor;
    set(&mut anchor_out, "index", Value::from(a as i64));
    let mut dynamic_out = dyn_final;
    set(&mut dynamic_out, "index", Value::from(dyn_i as i64));
    let mut joint_out = joint;
    set(&mut joint_out, "index", Value::from(q as i64));
    model.new_rigids.push(anchor_out);
    model.new_rigids.push(dynamic_out);
    model.new_joints.push(joint_out);
    Ok((a, dyn_i, q))
}

#[allow(clippy::too_many_arguments)] // mirrors the Python helper's parameter list
fn repaint(
    model: &Model,
    parent_idx: usize,
    aux_name: &str,
    center: &[f64; 3],
    radius: f64,
    strength: f64,
    half: Option<&Value>,
    vertices: &[Value],
) -> Vec<Value> {
    let d = get(get(&model.profiles, "derivation").unwrap(), "helper")
        .unwrap()
        .clone();
    let h = model.height;
    let parent_name = model.bones[parent_idx].name.clone();
    let falloff_floor = as_f64(get(&d, "falloff_floor").unwrap());
    let min_weight = as_f64(get(&d, "min_weight").unwrap());
    let mut patches: Vec<Value> = Vec::new();
    for (i, vtx) in vertices.iter().enumerate() {
        if matches!(get(vtx, "excluded"), Some(e) if py_truthy(e)) {
            continue;
        }
        if matches!(
            get(vtx, "deform").and_then(|x| x.as_str()),
            Some("SDEF") | Some("QDEF")
        ) {
            continue;
        }
        let pos = v3(get(vtx, "pos").unwrap());
        if let Some(half) = half {
            let hx = as_f64(get(half, "x").unwrap());
            let sign = as_f64(get(half, "sign").unwrap());
            if (pos[0] - hx) * sign <= h * 0.0001 {
                continue;
            }
        }
        let d2 = ((center[0] - pos[0]).powi(2)
            + (center[1] - pos[1]).powi(2)
            + (center[2] - pos[2]).powi(2))
            / (radius * radius);
        if d2 >= 1.0 {
            continue;
        }
        let f = (1.0 - d2).powi(2) * strength;
        if f < falloff_floor {
            continue;
        }
        // ordered weight map (Python dict insertion order)
        let mut old: Vec<(String, f64)> = Vec::new();
        if let Some(ws) = get(vtx, "weights").and_then(|w| w.as_array()) {
            for pair in ws {
                let pa = pair.as_array().unwrap();
                let name = pa[0].as_str().unwrap().to_string();
                let w = as_f64(&pa[1]);
                if w > 0.0 {
                    if let Some(e) = old.iter_mut().find(|(n, _)| *n == name) {
                        e.1 += w;
                    } else {
                        old.push((name, w));
                    }
                }
            }
        }
        let parent_weight = old
            .iter()
            .find(|(n, _)| *n == parent_name)
            .map(|(_, w)| *w)
            .unwrap_or(0.0);
        if parent_weight < min_weight {
            continue;
        }
        let mut transfer = parent_weight * f;
        if transfer < min_weight {
            continue;
        }
        if parent_weight - transfer < 1e-7 {
            transfer = parent_weight;
            old.retain(|(n, _)| *n != parent_name);
        } else if let Some(e) = old.iter_mut().find(|(n, _)| *n == parent_name) {
            e.1 = parent_weight - transfer;
        }
        if old.len() >= 4 {
            continue;
        }
        if let Some(e) = old.iter_mut().find(|(n, _)| *n == aux_name) {
            e.1 = transfer;
        } else {
            old.push((aux_name.to_string(), transfer));
        }
        let total: f64 = old.iter().map(|(_, w)| *w).sum();
        let weights: Vec<Value> = old
            .iter()
            .map(|(n, w)| arr(vec![strv(n), fnum(w / total)]))
            .collect();
        patches.push(obj(vec![
            ("vertex", Value::from(i as i64)),
            ("weights", arr(weights)),
            ("deform_after", strv("BDEF4")),
        ]));
    }
    patches
}

/// Python truthiness for the JSON shapes read here.
pub fn py_truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64() != Some(0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(m) => !m.is_empty(),
    }
}

fn add_helper(
    model: &mut Model,
    construct: &Value,
    vertices: &[Value],
    mirrored: bool,
) -> PResult<usize> {
    let d = get(get(&model.profiles, "derivation").unwrap(), "helper")
        .unwrap()
        .clone();
    let h = model.height;
    let parent_idx = model.bone_idx(get(construct, "parent_bone").unwrap())? as usize;
    let (parent_name, parent_layer) = {
        let p = &model.bones[parent_idx];
        (p.name.clone(), p.layer.clone())
    };
    let center = v3(get(construct, "center").unwrap());
    let radius = as_f64(get(construct, "radius").unwrap());
    let strength = as_f64(get(construct, "strength").unwrap());
    let label = get(construct, "label").unwrap().as_str().unwrap();
    let rmin = h * as_f64(get(&d, "radius_min_frac").unwrap());
    let rmax = h * as_f64(get(&d, "radius_max_frac").unwrap());
    if !(radius > rmin && radius < rmax) {
        return Err(format!(
            "spring_derivation: helper radius {} outside ({}, {}) for height {}",
            fmt_f64(radius),
            fmt_g(rmin),
            fmt_g(rmax),
            fmt_g(h)
        ));
    }
    if !center.iter().all(|v| v.is_finite()) {
        return Err("spring_derivation: helper center must be finite".into());
    }
    let smin = as_f64(get(&d, "strength_min").unwrap());
    let smax = as_f64(get(&d, "strength_max").unwrap());
    if !(smin < strength && strength <= smax) {
        return Err(format!(
            "spring_derivation: helper strength {} outside ({}, {}]",
            fmt_f64(strength),
            fmt_g(smin),
            fmt_g(smax)
        ));
    }
    let aux_idx = model.bones.len();
    let aux_name = format!("補助_{}_{}", label, aux_idx);
    let half = get(construct, "half");
    let mut patches = repaint(
        model, parent_idx, &aux_name, &center, radius, strength, half, vertices,
    );
    let min_vertices = get(&d, "min_vertices").unwrap().as_i64().unwrap();
    if (patches.len() as i64) < min_vertices {
        return Err(format!(
            "spring_derivation: helper {} repaints {} vertices; {} required (parent bone, radius, free weight slots)",
            repr_str(label),
            patches.len(),
            min_vertices
        ));
    }
    let tail_off = [
        0.0,
        -radius * as_f64(get(&d, "tail_drop_factor").unwrap()),
        0.0,
    ];
    let bone = obj(vec![
        ("index", Value::from(aux_idx as i64)),
        ("name", strv(&aux_name)),
        ("en", strv(&format!("PP Assist {}", aux_idx))),
        ("pos", farr(&center)),
        ("parent", Value::from(parent_idx as i64)),
        ("parent_name", strv(&parent_name)),
        ("tail", Value::from(-1)),
        ("tail_off", farr(&tail_off)),
        ("layer", parent_layer.clone()),
        ("flags", get(&d, "flags").unwrap().clone()),
    ]);
    model.bones.push(Bone {
        name: aux_name.clone(),
        parent_name: Some(parent_name),
        parent: parent_idx as i64,
        pos: center,
        tail: None,
        tail_off: Some(tail_off),
        layer: parent_layer,
    });
    model.bone_index.insert(aux_name.clone(), aux_idx);
    model.bones_added.push(bone);
    for p in &mut patches {
        set(p, "bone", strv(&aux_name));
    }
    model.weight_patches.extend(patches);
    if get(construct, "preset").is_some() || get(construct, "profile").is_some() {
        if get(construct, "preset").is_none() {
            return Err(format!(
                "spring_derivation: helper {} names a profile but no preset",
                repr_str(label)
            ));
        }
        let profile = resolve_profile(
            &model.profiles.clone(),
            get(construct, "profile").filter(|v| !v.is_null()),
        )?;
        let preset_key = get(construct, "preset").unwrap().as_str().unwrap();
        add_part(model, aux_idx, preset_key, &profile)?;
    }
    let mirror = get(construct, "mirror");
    if !mirrored && matches!(mirror, Some(m) if py_truthy(m)) {
        let seam_x = as_f64(get(mirror.unwrap(), "seam_x").unwrap());
        let mut reflected = construct.as_object().unwrap().clone();
        let new_center = [2.0 * seam_x - center[0], center[1], center[2]];
        reflected.insert("center".into(), farr(&new_center));
        let sign: i64 = if new_center[0] > seam_x { 1 } else { -1 };
        reflected.insert(
            "half".into(),
            obj(vec![("x", fnum(seam_x)), ("sign", Value::from(sign))]),
        );
        reflected.remove("mirror");
        add_helper(model, &Value::Object(reflected), vertices, true)?;
    }
    Ok(aux_idx)
}

/// Derive the record set for one foundry-physics/1 section.
pub fn derive_physics(section: &Value, profiles: &Value) -> PResult<Value> {
    if let Some(f) = get(section, "format") {
        if f.as_str() != Some(SECTION_FORMAT) {
            return Err(format!(
                "spring_derivation: not a {} section",
                SECTION_FORMAT
            ));
        }
    }
    let mut model = Model::new(section, profiles)?;
    if let Some(parts) = get(section, "parts").and_then(|p| p.as_array()) {
        for part in parts {
            let bone_idx = model.bone_idx(get(part, "bone").unwrap())? as usize;
            let preset_key = match get(part, "preset").and_then(|p| p.as_str()) {
                Some(k) => k.to_string(),
                None => {
                    let bname = model.bones[bone_idx].name.clone();
                    match match_preset(profiles, &bname) {
                        Some(k) => k,
                        None => {
                            return Err(format!(
                                "spring_derivation: no preset matches bone {}; name one in the part entry",
                                repr_str(&bname)
                            ));
                        }
                    }
                }
            };
            let profile = resolve_profile(profiles, get(part, "profile").filter(|v| !v.is_null()))?;
            add_part(&mut model, bone_idx, &preset_key, &profile)?;
        }
    }
    let vertices: Vec<Value> = get(section, "vertices")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    if let Some(helpers) = get(section, "helper_bones").and_then(|p| p.as_array()) {
        for construct in helpers {
            add_helper(&mut model, construct, &vertices, false)?;
        }
    }
    Ok(obj(vec![
        ("format", strv(RECORDS_FORMAT)),
        ("height", fnum(model.height)),
        ("rigids", arr(model.new_rigids)),
        ("joints", arr(model.new_joints)),
        ("bones_added", arr(model.bones_added)),
        ("weight_patches", arr(model.weight_patches)),
        ("plans", arr(model.plans)),
    ]))
}
