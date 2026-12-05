//! Lane-5 gates. Every gate ships its positive control: a planted-bad input
//! that must trip the same check the clean run passes.

use assembly_core::character::*;
use assembly_core::*;

fn build() -> (Fixture, Assembly) {
    let fx = build_fixture();
    let m = default_manifest(fx.skeleton.hash);
    let a = Assembly::build(
        fx.skeleton.clone(),
        &fx.library,
        fx.sockets.clone(),
        fx.props.clone(),
        m,
        Limits::default(),
    )
    .expect("clean fixture must assemble");
    (fx, a)
}

fn part<'a>(posed: &'a PosedAssembly, id: &str) -> &'a PosedPart {
    posed.parts.iter().find(|p| p.part_id == id).expect("part posed")
}

/// Seam error between torso top ring and head base ring (both authored at
/// rest (0,1.65,0) r=0.08, 100% neck bone). Max posed distance over the 4
/// ring vertex pairs.
fn seam_error(posed: &PosedAssembly) -> f32 {
    let torso = part(posed, "torso_a");
    let head = part(posed, "head_a");
    let mut max = 0.0f32;
    for k in 0..4 {
        let d = torso.positions[12 + k].sub(head.positions[k]).len();
        if d > max {
            max = d;
        }
    }
    max
}

#[test]
fn gate_assemble_and_pose_as_one_character() {
    let (fx, a) = build();
    for t in [0.0f32, 0.25, 0.5, 0.75, 1.0] {
        let posed = a.pose(&fx.clip, t);
        assert_eq!(posed.parts.len(), 6, "all six seated parts pose");
        assert_eq!(posed.props.len(), 1, "baton attached");
        let e = seam_error(&posed);
        assert!(e < 1e-5, "seam must hold under pose at t={t}: {e}");
    }
    // And under a head bend, where neck-weighted seam rings are truly
    // distinguished from head-weighted ones (the control below trips here).
    let bend = Clip {
        name: "neck-bend".into(),
        duration: 1.0,
        keys: vec![
            (0.0, "head".into(), Quat::IDENTITY),
            (1.0, "head".into(), Quat::from_axis_angle(Vec3::new(1.0, 0.0, 0.0), 0.6)),
        ],
    };
    let e = seam_error(&a.pose(&bend, 1.0));
    assert!(e < 1e-5, "seam must hold under head bend: {e}");
}

#[test]
fn gate_control_misweighted_seam_trips() {
    // POSITIVE CONTROL: a head whose seam ring rides the head bone instead
    // of the neck must produce a measurable seam error under chest/neck
    // motion — proving the seam gate can fail.
    let fx = build_fixture();
    let mut bad_head = fx.library.iter().find(|p| p.id == "head_a").unwrap().clone();
    for v in bad_head.verts.iter_mut().take(4) {
        v.weights = vec![(4, 1.0)]; // head bone, not neck
    }
    let mut lib = fx.library.clone();
    for p in lib.iter_mut() {
        if p.id == "head_a" {
            *p = bad_head.clone();
        }
    }
    let m = default_manifest(fx.skeleton.hash);
    let a = Assembly::build(fx.skeleton.clone(), &lib, fx.sockets.clone(), fx.props.clone(), m, Limits::default())
        .expect("mis-weighted head still assembles (weights are legal)");
    // A head-bend clip: the seam ring's two candidate bones (neck vs head)
    // diverge only when the head bone itself rotates relative to the neck
    // (rigid-chain skinning is otherwise identical — measured in-lane).
    let bend = Clip {
        name: "neck-bend".into(),
        duration: 1.0,
        keys: vec![
            (0.0, "head".into(), Quat::IDENTITY),
            (1.0, "head".into(), Quat::from_axis_angle(Vec3::new(1.0, 0.0, 0.0), 0.6)),
        ],
    };
    let posed = a.pose(&bend, 1.0);
    // seam_error() looks up "head_a"; compute directly here.
    let torso = part(&posed, "torso_a");
    let head = part(&posed, "head_a");
    let mut max = 0.0f32;
    for k in 0..4 {
        max = max.max(torso.positions[12 + k].sub(head.positions[k]).len());
    }
    assert!(max > 1e-3, "control must trip: mis-weighted seam error {max}");
}

#[test]
fn gate_part_swap_at_runtime() {
    let (fx, mut a) = build();
    let before = a.pose(&fx.clip, 0.0);
    let w_before = part(&before, "torso_a").positions[0].sub(part(&before, "torso_a").positions[2]).len();
    a.swap(&fx.library, Slot::Torso, "torso_b").expect("swap to broad torso");
    let after = a.pose(&fx.clip, 0.0);
    assert!(after.parts.iter().any(|p| p.part_id == "torso_b"));
    let w_after = part(&after, "torso_b").positions[0].sub(part(&after, "torso_b").positions[2]).len();
    assert!(w_after > w_before, "variant B is broader: {w_after} > {w_before}");
    // Head seam still holds against the swapped torso (same seam ring spec).
    let head = part(&after, "head_a");
    let torso = part(&after, "torso_b");
    let mut max = 0.0f32;
    for k in 0..4 {
        max = max.max(torso.positions[12 + k].sub(head.positions[k]).len());
    }
    assert!(max < 1e-5, "seam holds after swap: {max}");
}

#[test]
fn gate_control_foreign_skeleton_rejected() {
    // POSITIVE CONTROL: planted foreign-skeleton part must be refused at
    // build AND at swap.
    let (fx, mut a) = build();
    let mut m = default_manifest(fx.skeleton.hash);
    m.seats[0].1 = "torso_foreign".into();
    let err = Assembly::build(fx.skeleton.clone(), &fx.library, fx.sockets.clone(), fx.props.clone(), m, Limits::default());
    assert!(matches!(err, Err(AssemblyError::SkeletonMismatch { .. })), "build must reject foreign part");
    let err2 = a.swap(&fx.library, Slot::Torso, "torso_foreign");
    assert!(matches!(err2, Err(AssemblyError::SkeletonMismatch { .. })), "swap must reject foreign part");
    // Failed swap is transactional: torso_a still seated.
    assert!(a.parts.iter().any(|p| p.id == "torso_a"));
}

#[test]
fn gate_morph_conforming_wearable() {
    let (fx, mut a) = build();
    // Clearance: min radial distance jacket ring vs torso ring, per sample.
    let clearance = |a: &Assembly| -> f32 {
        let posed = a.pose(&fx.clip, 0.0);
        let torso = part(&posed, "torso_a");
        let jacket = part(&posed, "jacket_a");
        let mut min = f32::MAX;
        // jacket ring 1 (verts 4..8) authored around torso ring 2 (8..12)
        for k in 0..4 {
            let d = jacket.positions[4 + k].sub(torso.positions[8 + k]).len();
            if d < min {
                min = d;
            }
        }
        min
    };
    let c0 = clearance(&a);
    a.set_slider("bulk", 1.0).expect("bulk slider with conforming jacket");
    let c1 = clearance(&a);
    assert!(c0 > 0.02, "jacket clears body at rest: {c0}");
    assert!(c1 >= c0 - 1e-4, "clearance preserved under bulk: {c1} >= {c0}");
}

#[test]
fn gate_control_nonconforming_garment_rejected() {
    // POSITIVE CONTROL: jacket without the "bulk" delta must refuse the
    // slider, and must refuse to build with the slider already active.
    let fx = build_fixture();
    let mut m = default_manifest(fx.skeleton.hash);
    m.seats[5].1 = "jacket_noconform".into();
    let a = Assembly::build(fx.skeleton.clone(), &fx.library, fx.sockets.clone(), fx.props.clone(), m.clone(), Limits::default())
        .expect("builds while slider is 0");
    let mut a = a;
    assert!(
        matches!(a.set_slider("bulk", 1.0), Err(AssemblyError::ConformMissing { .. })),
        "slider must be refused for non-conforming garment"
    );
    m.morph_sliders.insert("bulk".into(), 1.0);
    let err = Assembly::build(fx.skeleton.clone(), &fx.library, fx.sockets.clone(), fx.props.clone(), m, Limits::default());
    assert!(matches!(err, Err(AssemblyError::ConformMissing { .. })), "build must refuse active non-conformed morph");
}

#[test]
fn gate_bone_scale_conforms_all_parts() {
    let (fx, mut a) = build();
    // Scale the chest bone: torso, arms (children of chest) and jacket all
    // ride the shared skeleton, so all move together; seam at neck holds
    // because neck is also a chest descendant... verify head follows.
    a.manifest.bone_scales.insert("chest".into(), 1.2);
    let posed = a.pose(&fx.clip, 0.0);
    let e = seam_error(&posed);
    assert!(e < 1e-5, "seam holds under bone scale: {e}");
    let head = part(&posed, "head_a");
    // Head top rest y=2.00; scaled chest chain pushes it up.
    assert!(head.positions[12].y > 2.0, "head carried by scaled skeleton: {}", head.positions[12].y);
}

#[test]
fn gate_hide_under_clothing() {
    let (fx, a) = build();
    let posed = a.pose(&fx.clip, 0.0);
    let torso = part(&posed, "torso_a");
    let hidden_count = torso.hidden.iter().filter(|h| **h).count();
    // Torso rings 1..3 are Region::Torso (8 verts) + ring0 Pelvis visible,
    // ring3 Neck visible => exactly 8 hidden.
    assert_eq!(hidden_count, 8, "jacket hides exactly the torso-region body verts");
    let jacket = part(&posed, "jacket_a");
    assert!(jacket.hidden.iter().all(|h| !h), "the occluding garment itself is never hidden");
    // CONTROL: remove the garment and nothing is hidden.
    let mut m = default_manifest(fx.skeleton.hash);
    m.seats.retain(|(s, _)| *s != Slot::GarmentTorso);
    let bare = Assembly::build(fx.skeleton.clone(), &fx.library, fx.sockets.clone(), fx.props.clone(), m, Limits::default())
        .expect("bare assembly builds");
    let posed2 = bare.pose(&fx.clip, 0.0);
    let torso2 = part(&posed2, "torso_a");
    assert_eq!(torso2.hidden.iter().filter(|h| **h).count(), 0, "control: no garment, no hiding");
}

#[test]
fn gate_socket_prop_follows_bone() {
    let (fx, a) = build();
    let p0 = a.pose(&fx.clip, 0.0);
    let p1 = a.pose(&fx.clip, 0.5); // arm.R raised by the clip
    let b0 = &p0.props[0].1;
    let b1 = &p1.props[0].1;
    let moved = b0[0].sub(b1[0]).len();
    assert!(moved > 0.1, "baton follows the raised hand: moved {moved}");
    // Rigid: internal distances unchanged.
    let d0 = b0[0].sub(b0[7]).len();
    let d1 = b1[0].sub(b1[7]).len();
    assert!((d0 - d1).abs() < 1e-5, "prop stays rigid: {d0} vs {d1}");
}

#[test]
fn gate_determinism_twin_run() {
    let (fx, a) = build();
    let x = a.pose(&fx.clip, 0.37);
    let y = a.pose(&fx.clip, 0.37);
    for (px, py) in x.parts.iter().zip(y.parts.iter()) {
        assert_eq!(px.positions, py.positions, "twin-run byte-identical positions");
    }
}
