//! foundry-build-template — native port of
//! tools/foundry/build_template.py (proportion-template/1 part
//! kit + canonical 19-bone armature, rigid skinning).
//!
//! Usage: foundry-build-template <spec.json> <stature_m> <out_stem>
//! Writes <out_stem>.glb. The Python also wrote a .blend working
//! file; per the class-5 bake precedent the .blend is a named
//! divergence — the GLB is the artefact of record.

use serde_json::Value;
use std::f64::consts::PI;
use torogao_foundry::armature::{Bone, solve};
use torogao_foundry::geom::{V3, py_round};
use torogao_foundry::glb::{ArmatureIn, Material, MeshIn, SceneShape};
use torogao_foundry::normals::{WeightMode, vertex_normals};
use torogao_foundry::spec::{arr, f, fv, get};

struct Geo {
    name: String,
    verts: Vec<V3>,
    faces: Vec<Vec<u32>>,
    bone: String,
}

type Ring = (V3, V3, V3, f64, f64); // centre, u, w, ru, rw

fn loft_geo(
    name: &str,
    rings: &[Ring],
    segments: u32,
    cap_start: bool,
    cap_end: bool,
    s: f64,
    bone: &str,
) -> Geo {
    let mut verts: Vec<V3> = Vec::new();
    let mut faces: Vec<Vec<u32>> = Vec::new();
    for (centre, u, w, ru, rw) in rings {
        for i in 0..segments {
            let th = 2.0 * PI * (i as f64) / (segments as f64);
            verts.push(*centre + *u * (ru * th.cos()) + *w * (rw * th.sin()));
        }
    }
    let nr = rings.len() as u32;
    for r in 0..nr - 1 {
        for i in 0..segments {
            let a = r * segments + i;
            let b = r * segments + (i + 1) % segments;
            let c = (r + 1) * segments + (i + 1) % segments;
            let d = (r + 1) * segments + i;
            faces.push(vec![a, b, c, d]);
        }
    }
    if cap_start {
        let dir = (rings[1].0 - rings[0].0).normalized();
        let c0 = rings[0].0 - dir * (0.004 * s);
        let idx = verts.len() as u32;
        verts.push(c0);
        for i in 0..segments {
            faces.push(vec![idx, (i + 1) % segments, i]);
        }
    }
    if cap_end {
        let dir = (rings[(nr - 1) as usize].0 - rings[(nr - 2) as usize].0).normalized();
        let c1 = rings[(nr - 1) as usize].0 + dir * (0.004 * s);
        let idx = verts.len() as u32;
        verts.push(c1);
        let base = (nr - 1) * segments;
        for i in 0..segments {
            faces.push(vec![idx, base + i, base + (i + 1) % segments]);
        }
    }
    Geo {
        name: name.to_string(),
        verts,
        faces,
        bone: bone.to_string(),
    }
}

fn ellipsoid_geo(name: &str, centre: V3, radii: (f64, f64, f64), bone: &str) -> Geo {
    let (lat, lon) = (14u32, 24u32);
    let (cx, cy, cz) = (centre.x(), centre.y(), centre.z());
    let (rx, ry, rz) = radii;
    let mut verts = Vec::new();
    let mut faces = Vec::new();
    for j in 0..=lat {
        let phi = -PI / 2.0 + PI * (j as f64) / (lat as f64);
        for i in 0..lon {
            let th = 2.0 * PI * (i as f64) / (lon as f64);
            verts.push(V3::new(
                cx + rx * phi.cos() * th.cos(),
                cy + ry * phi.cos() * th.sin(),
                cz + rz * phi.sin(),
            ));
        }
    }
    for j in 0..lat {
        for i in 0..lon {
            let a = j * lon + i;
            let b = j * lon + (i + 1) % lon;
            let c = (j + 1) * lon + (i + 1) % lon;
            let d = (j + 1) * lon + i;
            faces.push(vec![a, b, c, d]);
        }
    }
    Geo {
        name: name.to_string(),
        verts,
        faces,
        bone: bone.to_string(),
    }
}

fn z_rings(sections: &Value, z_lo: Option<f64>, z_hi: Option<f64>, s: f64) -> Vec<Ring> {
    let mut out = Vec::new();
    for row in arr(sections) {
        let r = fv(row);
        let (z, rx, ry, xo, yo) = (r[0], r[1], r[2], r[3], r[4]);
        if let Some(lo) = z_lo {
            if z < lo - 1e-9 {
                continue;
            }
        }
        if let Some(hi) = z_hi {
            if z > hi + 1e-9 {
                continue;
            }
        }
        out.push((
            V3::new(xo * s, yo * s, z * s),
            V3::new(1.0, 0.0, 0.0),
            V3::new(0.0, 1.0, 0.0),
            rx * s,
            ry * s,
        ));
    }
    out
}

fn seg_rings(
    a: &[f64],
    b: &[f64],
    stations: &Value,
    flat_first: bool,
    extend: (f64, f64),
    s: f64,
) -> Vec<Ring> {
    let va = V3::new(a[0] * s, a[1] * s, a[2] * s);
    let vb = V3::new(b[0] * s, b[1] * s, b[2] * s);
    let d = vb - va;
    let up = if d.normalized().z().abs() < 0.95 {
        V3::new(0.0, 0.0, 1.0)
    } else {
        V3::new(0.0, 1.0, 0.0)
    };
    let u = d.cross(&up).normalized();
    let w = d.cross(&u).normalized();
    let st: Vec<Vec<f64>> = arr(stations).iter().map(fv).collect();
    let ts: Vec<f64> = st.iter().map(|r| r[0]).collect();
    let mut dense: Vec<(f64, f64, f64)> = Vec::new();
    let mut t = -extend.0;
    while t <= 1.0 + extend.1 + 1e-9 {
        let mut j = st.len() - 2;
        for k in 0..st.len() - 1 {
            if ts[k + 1] >= t {
                j = k;
                break;
            }
        }
        let j = j.min(st.len() - 2);
        let (t0, t1) = (ts[j], ts[j + 1]);
        let fr = if t1 == t0 {
            0.0
        } else {
            ((t - t0) / (t1 - t0)).clamp(0.0, 1.0)
        };
        let ru = st[j][1] + fr * (st[j + 1][1] - st[j][1]);
        let rw = st[j][2] + fr * (st[j + 1][2] - st[j][2]);
        dense.push((t, ru, rw));
        t = py_round(t + 0.05, 10);
    }
    let mut rings: Vec<Ring> = dense
        .iter()
        .map(|&(t, ru, rw)| (va + d * t, u, w, ru * s, rw * s))
        .collect();
    if flat_first {
        let (c0, _, _, ru0, rw0) = rings[0];
        rings[0] = (c0, V3::new(1.0, 0.0, 0.0), V3::new(0.0, 1.0, 0.0), ru0, rw0);
    }
    rings
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() != 4 {
        eprintln!("usage: foundry-build-template <spec.json> <stature_m> <out_stem>");
        std::process::exit(2);
    }
    let spec: Value = serde_json::from_str(&std::fs::read_to_string(&args[1]).expect("read spec"))
        .expect("parse spec");
    let s: f64 = args[2].parse().expect("stature");
    let out_stem = &args[3];
    let j = get(&spec, "joints");
    let v = |p: &[f64]| V3::new(p[0] * s, p[1] * s, p[2] * s);
    let jpt = |key: &str| fv(get(j, key));
    let mirror = |p: &[f64]| vec![-p[0], p[1], p[2]];

    let mut parts: Vec<Geo> = Vec::new();
    let bnd = get(&spec, "torso_part_bounds");
    let bound_z = |part: &str, which: &str| f(&get(get(bnd, part), which)[2]);
    let b1 = (bound_z("Hips", "hi") + bound_z("Stomach", "lo")) / 2.0;
    let b2 = (bound_z("Stomach", "hi") + bound_z("Chest", "lo")) / 2.0;
    let torso = get(&spec, "torso_sections");
    parts.push(loft_geo(
        "Hips",
        &z_rings(torso, None, Some(b1), s),
        24,
        true,
        true,
        s,
        "hips",
    ));
    parts.push(loft_geo(
        "Stomach",
        &z_rings(torso, Some(b1), Some(b2), s),
        24,
        true,
        true,
        s,
        "spine",
    ));
    parts.push(loft_geo(
        "Chest",
        &z_rings(torso, Some(b2), None, s),
        24,
        true,
        true,
        s,
        "chest",
    ));
    // neck
    let nb = get(&spec, "neck_band");
    let (nlo, nhi) = (bound_z("Neck", "lo"), bound_z("Neck", "hi"));
    let neck_y = jpt("neck")[1] * s;
    let mut neck_rings: Vec<Ring> = Vec::new();
    for (i, zz) in [nlo, (nlo + nhi) / 2.0, nhi].iter().enumerate() {
        let fr = if i != 1 { 0.92 } else { 1.0 };
        neck_rings.push((
            V3::new(0.0, neck_y, zz * s),
            V3::new(1.0, 0.0, 0.0),
            V3::new(0.0, 1.0, 0.0),
            f(get(nb, "rx")) * s * fr,
            f(get(nb, "ry")) * s * fr,
        ));
    }
    parts.push(loft_geo("Neck", &neck_rings, 20, true, true, s, "neck"));
    // head with cap-allowance remap (in spec units)
    let hs: Vec<Vec<f64>> = arr(get(&spec, "head_sections")).iter().map(fv).collect();
    let cap = 0.004f64;
    let (z0, z1) = (hs[0][0], hs[hs.len() - 1][0]);
    let hs_remapped: Vec<Value> = hs
        .iter()
        .map(|r| {
            let mut r2 = r.clone();
            r2[0] = z0 + cap + (r[0] - z0) * (z1 - z0 - 2.0 * cap) / (z1 - z0);
            Value::Array(r2.iter().map(|x| serde_json::json!(x)).collect())
        })
        .collect();
    let hs_val = Value::Array(hs_remapped);
    parts.push(loft_geo(
        "Head",
        &z_rings(&hs_val, None, None, s),
        24,
        true,
        true,
        s,
        "head",
    ));
    // breasts (female spec only)
    if let Some(breast) = spec.get("breast") {
        for sname in ["l", "r"] {
            let br = get(breast, sname);
            let c = fv(get(br, "box_centre"));
            let sz = fv(get(br, "size"));
            let name = format!("Breast_{}", sname.to_uppercase());
            parts.push(ellipsoid_geo(
                &name,
                v(&c),
                (sz[0] * s / 2.0, sz[1] * s / 2.0, sz[2] * s / 2.0),
                "chest",
            ));
        }
    }
    let jp = get(&spec, "joint_parts");
    let st = get(&spec, "limb_stations");
    for side in ["L", "R"] {
        let pick = |p: &[f64]| -> Vec<f64> { if side == "L" { p.to_vec() } else { mirror(p) } };
        let sh_c = pick(&fv(get(jp, "shoulder_centroid_L")));
        let sh_sz = fv(get(jp, "shoulder_size"));
        parts.push(ellipsoid_geo(
            &format!("Shoulder_{side}"),
            v(&sh_c),
            (sh_sz[0] * s / 2.0, sh_sz[1] * s / 2.0, sh_sz[2] * s / 2.0),
            &format!("shoulder.{side}"),
        ));
        let _sh = v(&pick(&jpt("shoulder_L")));
        let el = v(&pick(&jpt("elbow_L")));
        let wr = v(&pick(&jpt("wrist_L")));
        let tip = v(&pick(&jpt("fingertip_L")));
        parts.push(loft_geo(
            &format!("Upper_Arm_{side}"),
            &seg_rings(
                &pick(&jpt("shoulder_L")),
                &pick(&jpt("elbow_L")),
                get(st, "upper_arm"),
                false,
                (0.0, 0.0),
                s,
            ),
            16,
            true,
            true,
            s,
            &format!("upper_arm.{side}"),
        ));
        parts.push(loft_geo(
            &format!("Lower_Arm_{side}"),
            &seg_rings(
                &pick(&jpt("elbow_L")),
                &pick(&jpt("wrist_L")),
                get(st, "forearm"),
                false,
                (0.0, 0.0),
                s,
            ),
            16,
            true,
            true,
            s,
            &format!("forearm.{side}"),
        ));
        let esz = fv(get(jp, "elbow_size"));
        parts.push(ellipsoid_geo(
            &format!("Elbow_{side}"),
            el,
            (esz[0] * s / 2.0, esz[1] * s / 2.0, esz[2] * s / 2.0),
            &format!("upper_arm.{side}"),
        ));
        // hand
        let axis = tip - wr;
        let axis_n = axis.normalized();
        let fingers = get(get(&spec, "hand"), "fingers");
        let max_finger = fingers
            .as_object()
            .expect("fingers object")
            .values()
            .map(|fv_| f(get(fv_, "length")))
            .fold(f64::NEG_INFINITY, f64::max);
        let palm_len = (f(get(get(&spec, "ratios"), "hand_len")) - max_finger) * s;
        let palm_end = wr + axis_n * palm_len;
        let pw = f(&get(get(&spec, "hand"), "palm_size")[0]) * s / 2.0;
        let pt = f(&get(get(&spec, "hand"), "palm_size")[1]) * s / 2.0;
        let up = if axis_n.z().abs() < 0.95 {
            V3::new(0.0, 0.0, 1.0)
        } else {
            V3::new(0.0, 1.0, 0.0)
        };
        let u = axis.cross(&up).normalized();
        let w = axis.cross(&u).normalized();
        let forearm = arr(get(st, "forearm"));
        let wrist_r = fv(&forearm[forearm.len() - 1]);
        let palm_rings: Vec<Ring> = vec![
            (wr, u, w, wrist_r[1] * s, wrist_r[2] * s),
            (wr + axis_n * (palm_len * 0.5), u, w, pw, pt),
            (palm_end, u, w, pw * 0.92, pt * 0.9),
        ];
        parts.push(loft_geo(
            &format!("Hand_{side}"),
            &palm_rings,
            12,
            true,
            true,
            s,
            &format!("hand.{side}"),
        ));
        // fingers, in spec dict order
        let finger_obj = fingers.as_object().expect("fingers object");
        for (fname, fdat) in finger_obj {
            let role = format!("Finger_{}", fname.split('_').nth(1).expect("finger name"));
            let axv = fv(get(fdat, "axis"));
            let mut ax = if side == "L" {
                V3::new(axv[0], axv[1], axv[2])
            } else {
                V3::new(-axv[0], axv[1], axv[2])
            };
            if ax.dot(&axis_n) < 0.0 {
                ax = -ax;
            }
            ax = ax.normalized();
            let tipv = wr + ax * ((f(get(fdat, "tip_dist")) - 0.004) * s);
            let base = tipv - ax * (f(get(fdat, "length")) * s);
            let r = f(get(fdat, "radius")) * s;
            let rings: Vec<Ring> = vec![
                (base, u, w, r, r),
                (
                    base + ax * (f(get(fdat, "length")) * s * 0.55),
                    u,
                    w,
                    r * 0.85,
                    r * 0.85,
                ),
                (tipv, u, w, r * 0.45, r * 0.45),
            ];
            parts.push(loft_geo(
                &format!("{role}_{side}"),
                &rings,
                10,
                true,
                true,
                s,
                &format!("hand.{side}"),
            ));
        }
        // leg
        let knee = v(&pick(&jpt("knee_L")));
        let ank = v(&pick(&jpt("ankle_L")));
        parts.push(loft_geo(
            &format!("Upper_Leg_{side}"),
            &seg_rings(
                &pick(&jpt("hip_L")),
                &pick(&jpt("knee_L")),
                get(st, "thigh"),
                true,
                (0.06, 0.0),
                s,
            ),
            16,
            true,
            true,
            s,
            &format!("thigh.{side}"),
        ));
        parts.push(loft_geo(
            &format!("Lower_Leg_{side}"),
            &seg_rings(
                &pick(&jpt("knee_L")),
                &pick(&jpt("ankle_L")),
                get(st, "shank"),
                false,
                (0.0, 0.06),
                s,
            ),
            16,
            true,
            true,
            s,
            &format!("shin.{side}"),
        ));
        let ksz = fv(get(jp, "knee_size"));
        parts.push(ellipsoid_geo(
            &format!("Knee_{side}"),
            knee,
            (ksz[0] * s / 2.0, ksz[1] * s / 2.0, ksz[2] * s / 2.0),
            &format!("thigh.{side}"),
        ));
        // foot
        let ft = get(&spec, "foot");
        let l = f(get(ft, "length")) * s - 2.0 * 0.004 * s;
        let hf = f(get(ft, "height")) * s;
        let wd = f(get(ft, "width")) * s;
        let frac = f(get(ft, "ankle_along_frac"));
        let heel_y = ank.y() + l * frac;
        let cx = ank.x();
        let fring = |y: f64, cz: f64, rx: f64, rz: f64| -> Ring {
            (
                V3::new(cx, y, cz),
                V3::new(1.0, 0.0, 0.0),
                V3::new(0.0, 0.0, 1.0),
                rx,
                rz,
            )
        };
        let foot_rings = vec![
            fring(heel_y, hf * 0.34, wd * 0.30, hf * 0.34),
            fring(ank.y(), hf * 0.58, wd * 0.33, hf * 0.42),
            fring(
                ank.y() - l * (1.0 - frac) * 0.55,
                hf * 0.24,
                wd * 0.36,
                hf * 0.24,
            ),
            fring(heel_y - l, hf * 0.15, wd * 0.33, hf * 0.15),
        ];
        parts.push(loft_geo(
            &format!("Feet_{side}"),
            &foot_rings,
            16,
            true,
            true,
            s,
            &format!("foot.{side}"),
        ));
    }
    // ------------------------------------------------------------ armature
    let pelvis = jpt("pelvis");
    let spine_j = jpt("spine");
    let chest_j = jpt("chest");
    let neck_j = jpt("neck");
    let crown = jpt("crown");
    let neck_top = vec![
        neck_j[0],
        neck_j[1],
        neck_j[2] + (crown[2] - neck_j[2]) * 0.45,
    ];
    fn bone_idx(bones: &[Bone], name: &str) -> usize {
        bones.iter().position(|b| b.name == name).expect("bone")
    }
    fn add_bone(bones: &mut Vec<Bone>, name: &str, head: V3, tail: V3, parent: Option<usize>) {
        bones.push(Bone {
            name: name.to_string(),
            head,
            tail,
            parent,
        });
    }
    let mut bones: Vec<Bone> = Vec::new();
    add_bone(&mut bones, "hips", v(&pelvis), v(&spine_j), None);
    let i_hips = bone_idx(&bones, "hips");
    add_bone(&mut bones, "spine", v(&spine_j), v(&chest_j), Some(i_hips));
    let i_spine = bone_idx(&bones, "spine");
    add_bone(&mut bones, "chest", v(&chest_j), v(&neck_j), Some(i_spine));
    let i_chest0 = bone_idx(&bones, "chest");
    add_bone(&mut bones, "neck", v(&neck_j), v(&neck_top), Some(i_chest0));
    let i_neck = bone_idx(&bones, "neck");
    add_bone(&mut bones, "head", v(&neck_top), v(&crown), Some(i_neck));
    for side in ["L", "R"] {
        let pick = |p: &[f64]| -> Vec<f64> { if side == "L" { p.to_vec() } else { mirror(p) } };
        let chest_i = bone_idx(&bones, "chest");
        let hips_i = bone_idx(&bones, "hips");
        let shz = vec![0.0, chest_j[1], jpt("shoulder_L")[2]];
        add_bone(
            &mut bones,
            &format!("shoulder.{side}"),
            v(&shz),
            v(&pick(&jpt("shoulder_L"))),
            Some(chest_i),
        );
        let sh_i = bones.len() - 1;
        add_bone(
            &mut bones,
            &format!("upper_arm.{side}"),
            v(&pick(&jpt("shoulder_L"))),
            v(&pick(&jpt("elbow_L"))),
            Some(sh_i),
        );
        let ua_i = bones.len() - 1;
        add_bone(
            &mut bones,
            &format!("forearm.{side}"),
            v(&pick(&jpt("elbow_L"))),
            v(&pick(&jpt("wrist_L"))),
            Some(ua_i),
        );
        let fa_i = bones.len() - 1;
        add_bone(
            &mut bones,
            &format!("hand.{side}"),
            v(&pick(&jpt("wrist_L"))),
            v(&pick(&jpt("fingertip_L"))),
            Some(fa_i),
        );
        add_bone(
            &mut bones,
            &format!("thigh.{side}"),
            v(&pick(&jpt("hip_L"))),
            v(&pick(&jpt("knee_L"))),
            Some(hips_i),
        );
        let th_i = bones.len() - 1;
        add_bone(
            &mut bones,
            &format!("shin.{side}"),
            v(&pick(&jpt("knee_L"))),
            v(&pick(&jpt("ankle_L"))),
            Some(th_i),
        );
        let sn_i = bones.len() - 1;
        let ank = v(&pick(&jpt("ankle_L")));
        let ft = get(&spec, "foot");
        let toe = V3::new(
            ank.x(),
            ank.y() - f(get(ft, "length")) * s * (1.0 - f(get(ft, "ankle_along_frac"))),
            ank.z() * 0.4,
        );
        add_bone(&mut bones, &format!("foot.{side}"), ank, toe, Some(sn_i));
    }
    let solved = solve(&bones);
    // ------------------------------------------------------------ emit
    let material = Material {
        name: "Template".to_string(),
        base_color: [0.8, 0.8, 0.8, 1.0],
        roughness: 0.5,
        metallic: 0.0,
        double_sided: true,
    };
    let bone_index = |name: &str| {
        bones
            .iter()
            .position(|b| b.name == name)
            .expect("part bone") as u16
    };
    parts.sort_by(|a, b| a.name.cmp(&b.name));
    let meshes: Vec<MeshIn> = parts
        .iter()
        .map(|p| {
            let faces: Vec<(Vec<u32>, usize)> =
                p.faces.iter().map(|fc| (fc.clone(), 0usize)).collect();
            // No morphs on template meshes: the exporter emits
            // plain corner (= vertex) normals, one fan each.
            // Normals are computed on f32-quantised positions,
            // as in Blender's f32 mesh pipeline.
            let corner_fan: Vec<Vec<u32>> = p.faces.iter().map(|f| vec![0; f.len()]).collect();
            let verts32: Vec<V3> = p
                .verts
                .iter()
                .map(|v| {
                    V3::new(
                        v.x() as f32 as f64,
                        v.y() as f32 as f64,
                        v.z() as f32 as f64,
                    )
                })
                .collect();
            let normals: Vec<Vec<V3>> = vertex_normals(&verts32, &p.faces, WeightMode::Angle)
                .into_iter()
                .map(|n| vec![n])
                .collect();
            MeshIn {
                name: p.name.clone(),
                verts: p.verts.clone(),
                faces,
                corner_fan,
                normals,
                src_materials: vec![("Template".to_string(), [0.8, 0.8, 0.8, 1.0])],
                out_materials: vec![material.clone()],
                slot_map: vec![0],
                vertex_colours: false,
                uv: None,
                skin: p
                    .verts
                    .iter()
                    .map(|_| vec![(bone_index(&p.bone), 1.0f32)])
                    .collect(),
                morphs: None,
            }
        })
        .collect();
    let arm = ArmatureIn {
        name: "TemplateArmature".to_string(),
        bones,
        solved,
    };
    let out_path = format!("{out_stem}.glb");
    torogao_foundry::glb::write_glb(
        std::path::Path::new(&out_path),
        &meshes,
        &arm,
        SceneShape::MeshesAtRoot,
    )
    .expect("write glb");
    println!(
        "BUILT {} stature={} parts={} bones={}",
        torogao_foundry::spec::s(get(&spec, "sex")),
        s,
        meshes.len(),
        arm.bones.len()
    );
}
