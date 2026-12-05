//! Procedural fixture character for the assembly demo and tests.
//!
//! Geometry is deliberately crude (4-sided rings lofted along bones): the
//! lane proves the *grammar*, not the modelling. Ring seams between parts
//! share rest positions AND identical weights — the authoring rule that
//! makes a multi-part character pose as one character (seam error is a
//! measured gate in the tests, with a mis-weighted control part).
//!
//! The character is an invented test subject ("Assembly Subject A"), no
//! canon character, no NSFW content: this module is SFW mechanism only.

use crate::*;

/// Ring: centre, radius, primary bone, primary weight (remainder rides the
/// previous bone in the chain, or the same bone at a chain start).
struct Ring {
    c: Vec3,
    r: f32,
    bone: usize,
    w: f32,
    prev: usize,
    region: Region,
}

fn loft(rings: &[Ring], region_default: Region) -> (Vec<Vertex>, Vec<[u32; 3]>) {
    let mut verts = Vec::new();
    let mut tris = Vec::new();
    let sides = [Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 1.0), Vec3::new(-1.0, 0.0, 0.0), Vec3::new(0.0, 0.0, -1.0)];
    for ring in rings {
        for s in &sides {
            let weights = if ring.prev == ring.bone || ring.w >= 1.0 {
                vec![(ring.bone, 1.0)]
            } else {
                vec![(ring.bone, ring.w), (ring.prev, 1.0 - ring.w)]
            };
            verts.push(Vertex {
                pos: ring.c.add(s.scale(ring.r)),
                weights,
                region: ring.region,
            });
        }
        let _ = region_default;
    }
    for i in 0..rings.len() - 1 {
        let a = (i * 4) as u32;
        let b = ((i + 1) * 4) as u32;
        for k in 0..4u32 {
            let k2 = (k + 1) % 4;
            tris.push([a + k, b + k, b + k2]);
            tris.push([a + k, b + k2, a + k2]);
        }
    }
    (verts, tris)
}

fn radial_morph(verts: &[Vertex], centre_axis_x: f32, amount: f32) -> Morph {
    // "bulk": push verts radially outward from the body's vertical axis.
    let deltas = verts
        .iter()
        .map(|v| {
            let dx = v.pos.x - centre_axis_x;
            let dz = v.pos.z;
            let l = (dx * dx + dz * dz).sqrt().max(1e-5);
            Vec3::new(dx / l * amount, 0.0, dz / l * amount)
        })
        .collect();
    Morph { name: "bulk".to_string(), deltas }
}

pub struct Fixture {
    pub skeleton: Skeleton,
    pub library: Vec<Part>,
    pub sockets: Vec<Socket>,
    pub props: Vec<Prop>,
    pub clip: Clip,
}

pub fn bone_names() -> Vec<&'static str> {
    vec![
        "pelvis", "spine", "chest", "neck", "head", "arm.L", "elbow.L", "hand.L", "arm.R",
        "elbow.R", "hand.R", "thigh.L", "shin.L", "thigh.R", "shin.R",
    ]
}

pub fn build_fixture() -> Fixture {
    let t = |x: f32, y: f32, z: f32| Transform { t: Vec3::new(x, y, z), r: Quat::IDENTITY, s: 1.0 };
    // Bone indices: 0 pelvis, 1 spine, 2 chest, 3 neck, 4 head,
    // 5 arm.L 6 elbow.L 7 hand.L, 8 arm.R 9 elbow.R 10 hand.R,
    // 11 thigh.L 12 shin.L, 13 thigh.R 14 shin.R
    let bones = vec![
        Bone { name: "pelvis".into(), parent: None, rest_local: t(0.0, 1.00, 0.0) },
        Bone { name: "spine".into(), parent: Some(0), rest_local: t(0.0, 0.15, 0.0) },
        Bone { name: "chest".into(), parent: Some(1), rest_local: t(0.0, 0.25, 0.0) },
        Bone { name: "neck".into(), parent: Some(2), rest_local: t(0.0, 0.25, 0.0) },
        Bone { name: "head".into(), parent: Some(3), rest_local: t(0.0, 0.12, 0.0) },
        Bone { name: "arm.L".into(), parent: Some(2), rest_local: t(0.22, 0.20, 0.0) },
        Bone { name: "elbow.L".into(), parent: Some(5), rest_local: t(0.26, 0.0, 0.0) },
        Bone { name: "hand.L".into(), parent: Some(6), rest_local: t(0.24, 0.0, 0.0) },
        Bone { name: "arm.R".into(), parent: Some(2), rest_local: t(-0.22, 0.20, 0.0) },
        Bone { name: "elbow.R".into(), parent: Some(8), rest_local: t(-0.26, 0.0, 0.0) },
        Bone { name: "hand.R".into(), parent: Some(9), rest_local: t(-0.24, 0.0, 0.0) },
        Bone { name: "thigh.L".into(), parent: Some(0), rest_local: t(0.10, -0.05, 0.0) },
        Bone { name: "shin.L".into(), parent: Some(11), rest_local: t(0.0, -0.42, 0.0) },
        Bone { name: "thigh.R".into(), parent: Some(0), rest_local: t(-0.10, -0.05, 0.0) },
        Bone { name: "shin.R".into(), parent: Some(13), rest_local: t(0.0, -0.42, 0.0) },
    ];
    let skeleton = Skeleton::new(bones, &Limits::default()).expect("fixture skeleton");
    let hash = skeleton.hash;
    // World rest positions (hand-computed FK for ring placement):
    // pelvis (0,1.00,0) spine (0,1.15,0) chest (0,1.40,0) neck (0,1.65,0) head (0,1.77,0)
    let ring = |x: f32, y: f32, r: f32, bone: usize, w: f32, prev: usize, region: Region| Ring {
        c: Vec3::new(x, y, 0.0),
        r,
        bone,
        w,
        prev,
        region,
    };

    // --- torso A (slim) -------------------------------------------------
    let torso_rings = vec![
        ring(0.0, 0.95, 0.16, 0, 1.0, 0, Region::Pelvis),
        ring(0.0, 1.15, 0.15, 1, 0.5, 0, Region::Torso),
        ring(0.0, 1.40, 0.17, 2, 0.5, 1, Region::Torso),
        ring(0.0, 1.65, 0.08, 3, 1.0, 3, Region::Neck), // seam ring: 100% neck
    ];
    let (tv, tt) = loft(&torso_rings, Region::Torso);
    let torso_a = Part {
        id: "torso_a".into(),
        slot: Slot::Torso,
        partition_class: "neck-skin".into(),
        skeleton_hash: hash,
        morphs: vec![radial_morph(&tv, 0.0, 0.05)],
        verts: tv,
        tris: tt,
        occludes: vec![],
        conform_exempt: vec![],
    };

    // --- torso B (broad variant; the part-swap target) ------------------
    let torso_b_rings = vec![
        ring(0.0, 0.95, 0.20, 0, 1.0, 0, Region::Pelvis),
        ring(0.0, 1.15, 0.19, 1, 0.5, 0, Region::Torso),
        ring(0.0, 1.40, 0.22, 2, 0.5, 1, Region::Torso),
        ring(0.0, 1.65, 0.08, 3, 1.0, 3, Region::Neck),
    ];
    let (tv2, tt2) = loft(&torso_b_rings, Region::Torso);
    let torso_b = Part {
        id: "torso_b".into(),
        slot: Slot::Torso,
        partition_class: "neck-skin".into(),
        skeleton_hash: hash,
        morphs: vec![radial_morph(&tv2, 0.0, 0.05)],
        verts: tv2,
        tris: tt2,
        occludes: vec![],
        conform_exempt: vec![],
    };

    // --- head ------------------------------------------------------------
    let head_rings = vec![
        ring(0.0, 1.65, 0.08, 3, 1.0, 3, Region::Neck), // seam ring: matches torso top
        ring(0.0, 1.77, 0.11, 4, 0.5, 3, Region::Head),
        ring(0.0, 1.92, 0.09, 4, 1.0, 4, Region::Head),
        ring(0.0, 2.00, 0.02, 4, 1.0, 4, Region::Head),
    ];
    let (hv, ht) = loft(&head_rings, Region::Head);
    let head = Part {
        id: "head_a".into(),
        slot: Slot::Head,
        partition_class: "face-base".into(),
        skeleton_hash: hash,
        morphs: vec![Morph { name: "bulk".into(), deltas: vec![Vec3::ZERO; hv.len()] }],
        verts: hv,
        tris: ht,
        occludes: vec![],
        conform_exempt: vec![],
    };

    // --- hair ------------------------------------------------------------
    let hair_rings = vec![
        ring(0.0, 1.80, 0.13, 4, 0.5, 3, Region::Head),
        ring(0.0, 1.95, 0.11, 4, 1.0, 4, Region::Head),
        ring(0.0, 2.03, 0.03, 4, 1.0, 4, Region::Head),
    ];
    let (hv2, ht2) = loft(&hair_rings, Region::Head);
    let hair = Part {
        id: "hair_a".into(),
        slot: Slot::Hair,
        partition_class: "hair-and-shell".into(),
        skeleton_hash: hash,
        morphs: vec![],
        verts: hv2,
        tris: ht2,
        occludes: vec![],
        conform_exempt: vec!["bulk".into()], // declared exemption: hair does not bulk
    };

    // --- arms (one part, both sides) -------------------------------------
    let mut arm_rings = vec![
        ring(0.22, 1.60, 0.06, 5, 1.0, 5, Region::ArmL),
        ring(0.48, 1.60, 0.05, 6, 0.5, 5, Region::ArmL),
        ring(0.72, 1.60, 0.04, 7, 0.5, 6, Region::ArmL),
    ];
    arm_rings.push(ring(-0.22, 1.60, 0.06, 8, 1.0, 8, Region::ArmR));
    arm_rings.push(ring(-0.48, 1.60, 0.05, 9, 0.5, 8, Region::ArmR));
    arm_rings.push(ring(-0.72, 1.60, 0.04, 10, 0.5, 9, Region::ArmR));
    // NOTE: loft() connects consecutive rings; the two arms are separate
    // lofts in real content. For the fixture the bridge tris between ring 2
    // and ring 3 are dropped below by clearing tris that span the gap.
    let (mut av, at) = loft(&arm_rings, Region::ArmL);
    let at: Vec<[u32; 3]> = at
        .into_iter()
        .filter(|tri| !(tri.iter().any(|v| (8..12).contains(v)) && tri.iter().any(|v| (12..16).contains(v))))
        .collect();
    let _ = &mut av;
    let arms = Part {
        id: "arms_a".into(),
        slot: Slot::Arms,
        partition_class: "neck-skin".into(),
        skeleton_hash: hash,
        morphs: vec![radial_morph(&av, 0.0, 0.02)],
        verts: av,
        tris: at,
        occludes: vec![],
        conform_exempt: vec![],
    };

    // --- legs -------------------------------------------------------------
    let leg_rings = vec![
        ring(0.10, 0.95, 0.08, 11, 1.0, 11, Region::LegL),
        ring(0.10, 0.53, 0.06, 12, 0.5, 11, Region::LegL),
        ring(0.10, 0.10, 0.05, 12, 1.0, 12, Region::LegL),
        ring(-0.10, 0.95, 0.08, 13, 1.0, 13, Region::LegR),
        ring(-0.10, 0.53, 0.06, 14, 0.5, 13, Region::LegR),
        ring(-0.10, 0.10, 0.05, 14, 1.0, 14, Region::LegR),
    ];
    let (lv, lt) = loft(&leg_rings, Region::LegL);
    let lt: Vec<[u32; 3]> = lt
        .into_iter()
        .filter(|tri| !(tri.iter().any(|v| (8..12).contains(v)) && tri.iter().any(|v| (12..16).contains(v))))
        .collect();
    let legs = Part {
        id: "legs_a".into(),
        slot: Slot::Legs,
        partition_class: "neck-skin".into(),
        skeleton_hash: hash,
        morphs: vec![radial_morph(&lv, 0.0, 0.02)],
        verts: lv,
        tris: lt,
        occludes: vec![],
        conform_exempt: vec![],
    };

    // --- garment: jacket (the morph-conforming wearable) ------------------
    // Rings sit 0.03 outside torso A's rings; its "bulk" deltas are larger
    // than the body's (0.08 vs 0.05) so clearance is preserved under the
    // slider. Occludes the Torso region of the body beneath it.
    let jacket_rings = vec![
        ring(0.0, 1.10, 0.19, 1, 0.5, 0, Region::Torso),
        ring(0.0, 1.40, 0.21, 2, 0.5, 1, Region::Torso),
        ring(0.0, 1.58, 0.18, 2, 1.0, 2, Region::Torso),
    ];
    let (jv, jt) = loft(&jacket_rings, Region::Torso);
    let jacket = Part {
        id: "jacket_a".into(),
        slot: Slot::GarmentTorso,
        partition_class: "garment-accessory".into(),
        skeleton_hash: hash,
        morphs: vec![radial_morph(&jv, 0.0, 0.08)],
        verts: jv,
        tris: jt,
        occludes: vec![Region::Torso],
        conform_exempt: vec![],
    };

    // --- control part: same jacket WITHOUT the conforming morph ----------
    let jacket_noconform = Part { id: "jacket_noconform".into(), morphs: vec![], ..jacket.clone() };

    // --- control part: torso bound to a foreign skeleton ------------------
    let torso_foreign = Part { id: "torso_foreign".into(), skeleton_hash: hash ^ 0xdead, ..torso_a.clone() };

    let sockets = vec![Socket {
        name: "hand.R".into(),
        bone: 10,
        local: Transform { t: Vec3::new(-0.05, 0.0, 0.0), r: Quat::IDENTITY, s: 1.0 },
    }];
    // Prop: a simple baton (training prop, SFW) — 8 verts of a thin box.
    let mut pv = Vec::new();
    for (y, r) in [(0.0f32, 0.02f32), (0.45, 0.015)] {
        for s in [Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 1.0), Vec3::new(-1.0, 0.0, 0.0), Vec3::new(0.0, 0.0, -1.0)] {
            pv.push(Vec3::new(s.x * r, y, s.z * r));
        }
    }
    let props = vec![Prop { id: "baton".into(), verts: pv }];

    let z = Quat::from_axis_angle(Vec3::new(0.0, 0.0, 1.0), 1.0);
    let zi = Quat::from_axis_angle(Vec3::new(0.0, 0.0, 1.0), -1.0);
    let clip = Clip {
        name: "wave-step".into(),
        duration: 1.0,
        keys: vec![
            (0.0, "arm.R".into(), Quat::IDENTITY),
            (0.5, "arm.R".into(), z),
            (1.0, "arm.R".into(), Quat::IDENTITY),
            (0.0, "arm.L".into(), Quat::IDENTITY),
            (1.0, "arm.L".into(), zi),
            (0.0, "chest".into(), Quat::IDENTITY),
            (1.0, "chest".into(), Quat::from_axis_angle(Vec3::new(0.0, 1.0, 0.0), 0.3)),
            (0.0, "thigh.L".into(), Quat::IDENTITY),
            (1.0, "thigh.L".into(), Quat::from_axis_angle(Vec3::new(1.0, 0.0, 0.0), 0.4)),
        ],
    };

    Fixture {
        skeleton,
        library: vec![torso_a, torso_b, head, hair, arms, legs, jacket, jacket_noconform, torso_foreign],
        sockets,
        props,
        clip,
    }
}

pub fn default_manifest(skeleton_hash: u64) -> Manifest {
    Manifest {
        character: "Assembly Subject A".into(),
        skeleton_hash,
        seats: vec![
            (Slot::Torso, "torso_a".into()),
            (Slot::Head, "head_a".into()),
            (Slot::Hair, "hair_a".into()),
            (Slot::Arms, "arms_a".into()),
            (Slot::Legs, "legs_a".into()),
            (Slot::GarmentTorso, "jacket_a".into()),
        ],
        morph_sliders: BTreeMap::new(),
        bone_scales: BTreeMap::new(),
        attachments: vec![("hand.R".into(), "baton".into())],
    }
}
