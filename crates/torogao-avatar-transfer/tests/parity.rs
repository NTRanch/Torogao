//! Parity battery for the avatar-transfer portable core.
//!
//! Every fixture states its expected outcome from the behavioural
//! specification (hierarchy, component, weight, remap and report
//! outcomes) before asserting it. Fixtures A–F cover the transfer
//! pipeline; the humanoid fixtures cover the rig autofix; the
//! validation fixtures cover the typed-error surface.

use torogao_avatar_transfer::components::{count_missing_components, remove_missing_components};
use torogao_avatar_transfer::humanoid::{
    FileScaleState, HumanBoneEntry, HumanLimit, autofix_armature_scale, build_valid_human_mapping,
    is_convert_units_enabled, mapping_score, normalize_bone_name,
};
use torogao_avatar_transfer::model::{
    Animator, AssetLibrary, Clip, Component, ComponentRef, Controller, ControllerKind,
    CurveBinding, GenericComponent, Layer, MeshAsset, Motion, Node, RefValue, Scene,
    SkinnedMeshRenderer, State, StateMachine,
};
use torogao_avatar_transfer::{TransferError, TransferOptions, apply_transfer};

// ---------- fixture helpers ----------

fn node(name: &str, components: Vec<Component>) -> Node {
    let mut node = Node::new(name);
    node.components = components;
    node
}

fn generic(type_name: &str, fields: Vec<(&str, RefValue)>) -> Component {
    Component::Generic(GenericComponent {
        type_name: type_name.to_string(),
        fields: fields
            .into_iter()
            .map(|(name, value)| (name.to_string(), value))
            .collect(),
    })
}

fn animator(avatar: Option<&str>, controller: Option<usize>, root_motion: bool) -> Component {
    Component::Animator(Animator {
        avatar: avatar.map(str::to_string),
        controller,
        apply_root_motion: root_motion,
    })
}

fn smr(
    mesh: Option<usize>,
    root_bone: Option<usize>,
    bones: Vec<Option<usize>>,
    weights: Vec<f64>,
    materials: &[&str],
    enabled: bool,
) -> Component {
    Component::SkinnedMeshRenderer(SkinnedMeshRenderer {
        mesh,
        root_bone,
        bones,
        blendshape_weights: weights,
        materials: materials.iter().map(|m| m.to_string()).collect(),
        enabled,
    })
}

fn path_map_names(scene: &Scene) -> Vec<String> {
    torogao_avatar_transfer::matching::build_path_map(scene)
        .keys()
        .cloned()
        .collect()
}

// ---------- Fixture A: full migration ----------
//
// Source avatar (ids): 0 root, 1 Armature, 2 Hips, 3 Spine, 4 Head,
// 5 Body, 6 Hair. Target base (ids): 0 root, 1 Body, 2 Armature,
// 3 Hips, 4 Spine, 5 Head, 6 OldProp (extra, removed). Hair is
// missing on the target and added; the descriptor's references
// must land on the target's differently-numbered nodes.

fn fixture_a() -> (Scene, Scene, AssetLibrary) {
    let mut assets = AssetLibrary::default();
    assets.meshes.push(MeshAsset {
        name: "SourceBody".into(),
        blendshape_names: vec!["Smile".into(), "Blink".into()],
        fbx_path: Some("Assets/Models/Source.fbx".into()),
    });
    assets.meshes.push(MeshAsset {
        name: "TargetBody".into(),
        blendshape_names: vec!["Blink".into(), "Smile".into(), "Frown".into()],
        fbx_path: Some("Assets/Models/Target.fbx".into()),
    });
    assets.meshes.push(MeshAsset {
        name: "HairMesh".into(),
        blendshape_names: vec![],
        fbx_path: None,
    });
    assets.clips.push(Clip {
        name: "Idle".into(),
        bindings: vec![CurveBinding {
            path: "Armature/Hips".into(),
            property_name: "m_LocalPosition.x".into(),
            is_object_reference: false,
            payload: "curve-a".into(),
        }],
    });
    assets.controllers.push(Controller {
        name: "SourceController".into(),
        kind: ControllerKind::Base {
            layers: vec![Layer {
                name: "Base".into(),
                state_machine: StateMachine {
                    states: vec![State {
                        name: "Idle".into(),
                        motion: Some(Motion::Clip(0)),
                    }],
                    children: vec![],
                },
            }],
        },
    });

    let mut source = Scene::new("SourceAvatar");
    source.nodes[0].transform.scale = [2.0, 2.0, 2.0];
    source.nodes[0].components = vec![
        animator(Some("SourceAvatarAsset"), Some(0), false),
        generic(
            "AvatarDescriptor",
            vec![
                (
                    "headTarget",
                    RefValue::Component(ComponentRef {
                        node: 4,
                        type_name: "HeadTracker".into(),
                        ordinal: 0,
                    }),
                ),
                (
                    "headTargetFallback",
                    RefValue::Component(ComponentRef {
                        node: 4,
                        type_name: "HeadTracker".into(),
                        ordinal: 5,
                    }),
                ),
                (
                    "absentType",
                    RefValue::Component(ComponentRef {
                        node: 4,
                        type_name: "NoSuchType".into(),
                        ordinal: 0,
                    }),
                ),
                ("spineBone", RefValue::Node(3)),
                ("hairObject", RefValue::GameObject(6)),
                ("externalAsset", RefValue::Asset("SomeAsset".into())),
            ],
        ),
    ];
    let armature = source.add_node(0, node("Armature", vec![]));
    let hips = source.add_node(armature, node("Hips", vec![]));
    source.nodes[hips].transform.position = [0.0, 1.0, 0.0];
    let spine = source.add_node(hips, node("Spine", vec![]));
    let head = source.add_node(spine, node("Head", vec![generic("HeadTracker", vec![])]));
    debug_assert_eq!((armature, hips, spine, head), (1, 2, 3, 4));
    let body = source.add_node(
        0,
        node(
            "Body",
            vec![smr(
                Some(0),
                Some(2),
                vec![Some(2), Some(3)],
                vec![0.25, 0.75],
                &["SourceMat"],
                true,
            )],
        ),
    );
    let hair = source.add_node(
        0,
        node(
            "Hair",
            vec![
                Component::MeshFilter { mesh: Some(2) },
                Component::MeshRenderer {
                    materials: vec!["HairMat".into()],
                    enabled: true,
                },
            ],
        ),
    );
    debug_assert_eq!((body, hair), (5, 6));

    let mut target = Scene::new("TargetAvatar");
    target.nodes[0].transform.position = [5.0, 5.0, 5.0];
    target.nodes[0].components = vec![animator(Some("TargetAvatarAsset"), None, true)];
    let t_body = target.add_node(
        0,
        node(
            "Body",
            vec![smr(
                Some(1),
                Some(3),
                vec![Some(3), Some(4)],
                vec![0.1, 0.2, 0.3],
                &["TargetMat"],
                false,
            )],
        ),
    );
    let t_armature = target.add_node(0, node("Armature", vec![]));
    let t_hips = target.add_node(t_armature, node("Hips", vec![]));
    target.nodes[t_hips].transform.position = [9.0, 9.0, 9.0];
    let t_spine = target.add_node(t_hips, node("Spine", vec![]));
    let t_head = target.add_node(
        t_spine,
        node(
            "Head",
            vec![generic(
                "HeadTracker",
                vec![("placeholder", RefValue::None)],
            )],
        ),
    );
    let t_old = target.add_node(0, node("OldProp", vec![]));
    debug_assert_eq!(
        (t_body, t_armature, t_hips, t_spine, t_head, t_old),
        (1, 2, 3, 4, 5, 6)
    );
    (source, target, assets)
}

fn fixture_a_options() -> TransferOptions {
    TransferOptions {
        source_fbx_path: "Assets/Models/Source.fbx".into(),
        ..Default::default()
    }
}

#[test]
fn fixture_a_full_migration() {
    let (source, mut target, mut assets) = fixture_a();
    let report = apply_transfer(&source, &mut target, &mut assets, &fixture_a_options())
        .expect("fixture A transfer");
    assert_eq!(report.objects_removed, 1, "OldProp removed");
    assert_eq!(report.objects_added, 1, "Hair added");
    assert_eq!(report.transforms_copied, 7);
    assert_eq!(report.components_copied, 6);
    assert_eq!(report.components_removed, 0);
    assert_eq!(report.renderer_data_copied, 2);
    assert_eq!(report.blendshape_weights_copied, 2);
    assert_eq!(
        report.controllers_adapted, 0,
        "paths unchanged: no controller cloning"
    );

    // Hierarchy outcome: exact path set.
    assert_eq!(
        path_map_names(&target),
        [
            "",
            "Armature",
            "Armature/Hips",
            "Armature/Hips/Spine",
            "Armature/Hips/Spine/Head",
            "Body",
            "Hair"
        ]
    );
    // Root copies scale only.
    assert_eq!(target.nodes[0].transform.scale, [2.0, 2.0, 2.0]);
    assert_eq!(target.nodes[0].transform.position, [5.0, 5.0, 5.0]);
    // Hips transform copied.
    let paths = torogao_avatar_transfer::matching::build_path_map(&target);
    assert_eq!(
        target.nodes[paths["Armature/Hips"]].transform.position,
        [0.0, 1.0, 0.0]
    );

    // Animator paste: controller and root-motion copied, avatar kept.
    let Component::Animator(animator) = &target.nodes[0].components[0] else {
        panic!("animator")
    };
    assert_eq!(animator.avatar.as_deref(), Some("TargetAvatarAsset"));
    assert_eq!(animator.controller, Some(0));
    assert!(!animator.apply_root_motion);

    // Descriptor remapped onto target ids (Head=5, Spine=4, Hair=6).
    let Component::Generic(descriptor) = &target.nodes[0].components[1] else {
        panic!("descriptor")
    };
    let fields: std::collections::BTreeMap<&str, &RefValue> = descriptor
        .fields
        .iter()
        .map(|(n, v)| (n.as_str(), v))
        .collect();
    assert_eq!(
        fields["headTarget"],
        &RefValue::Component(ComponentRef {
            node: 5,
            type_name: "HeadTracker".into(),
            ordinal: 0
        })
    );
    assert_eq!(
        fields["headTargetFallback"],
        &RefValue::Component(ComponentRef {
            node: 5,
            type_name: "HeadTracker".into(),
            ordinal: 0
        }),
        "out-of-range ordinal falls back to the first of the type"
    );
    assert_eq!(
        fields["absentType"],
        &RefValue::Component(ComponentRef {
            node: 4,
            type_name: "NoSuchType".into(),
            ordinal: 0
        }),
        "no component of that type on the matched node: reference left unchanged"
    );
    assert_eq!(fields["spineBone"], &RefValue::Node(4));
    assert_eq!(fields["hairObject"], &RefValue::GameObject(6));
    assert_eq!(
        fields["externalAsset"],
        &RefValue::Asset("SomeAsset".into())
    );

    // HeadTracker values pasted (placeholder field gone).
    let head = paths["Armature/Hips/Spine/Head"];
    let Component::Generic(tracker) = &target.nodes[head].components[0] else {
        panic!("tracker")
    };
    assert!(tracker.fields.is_empty());

    // Body renderer: target geometry bindings preserved, enabled
    // and materials copied, weights copied by name.
    let Component::SkinnedMeshRenderer(body) = &target.nodes[paths["Body"]].components[0] else {
        panic!("body renderer")
    };
    assert_eq!(body.mesh, Some(1), "target mesh preserved");
    assert_eq!(body.root_bone, Some(3), "target root bone preserved");
    assert_eq!(body.bones, vec![Some(3), Some(4)], "target bones preserved");
    assert!(body.enabled, "enabled pasted from source");
    assert_eq!(
        body.materials,
        vec!["SourceMat".to_string()],
        "materials copied in second loop"
    );
    assert_eq!(
        body.blendshape_weights,
        vec![0.75, 0.25, 0.3],
        "Blink/Smile by name, Frown kept"
    );

    // Hair arrived with its foreign geometry (not source-FBX).
    let hair = paths["Hair"];
    assert_eq!(target.nodes[hair].components.len(), 2);
}

#[test]
fn fixture_a_twin_run_byte_identical() {
    let (source_a, mut target_a, mut assets_a) = fixture_a();
    let (source_b, mut target_b, mut assets_b) = fixture_a();
    let report_a = apply_transfer(
        &source_a,
        &mut target_a,
        &mut assets_a,
        &fixture_a_options(),
    )
    .expect("run A");
    let report_b = apply_transfer(
        &source_b,
        &mut target_b,
        &mut assets_b,
        &fixture_a_options(),
    )
    .expect("run B");
    assert_eq!(report_a, report_b);
    assert_eq!(
        target_a.to_canonical(&assets_a),
        target_b.to_canonical(&assets_b)
    );
}

// ---------- Fixture B: controller clone-and-remap ----------
//
// Source paths "Armature/Hips" and target paths "Rig/Hips" differ,
// so the path remap is non-identity and controllers clone. The
// unmatched "Armature" path stays unrewritten in cloned clips.

fn fixture_b() -> (Scene, Scene, AssetLibrary) {
    let mut assets = AssetLibrary::default();
    assets.clips.push(Clip {
        name: "Wave".into(),
        bindings: vec![
            CurveBinding {
                path: "Armature/Hips".into(),
                property_name: "m_LocalPosition.x".into(),
                is_object_reference: false,
                payload: "c1".into(),
            },
            CurveBinding {
                path: "Armature".into(),
                property_name: "m_LocalPosition.y".into(),
                is_object_reference: false,
                payload: "c2".into(),
            },
        ],
    });
    assets.controllers.push(Controller {
        name: "Ctrl".into(),
        kind: ControllerKind::Base {
            layers: vec![Layer {
                name: "Base".into(),
                state_machine: StateMachine {
                    states: vec![
                        State {
                            name: "Wave".into(),
                            motion: Some(Motion::Clip(0)),
                        },
                        State {
                            name: "Blend".into(),
                            motion: Some(Motion::BlendTree {
                                children: vec![Motion::Clip(0)],
                            }),
                        },
                    ],
                    children: vec![StateMachine {
                        states: vec![State {
                            name: "Nested".into(),
                            motion: Some(Motion::Clip(0)),
                        }],
                        children: vec![],
                    }],
                },
            }],
        },
    });
    assets.controllers.push(Controller {
        name: "OverrideCtrl".into(),
        kind: ControllerKind::Override {
            base: 0,
            overrides: vec![(0, Some(0))],
        },
    });

    let mut source = Scene::new("S");
    source.nodes[0].components = vec![animator(None, Some(0), false)];
    let s_arm = source.add_node(0, node("Armature", vec![]));
    let _s_hips = source.add_node(s_arm, node("Hips", vec![]));
    let _s_prop = source.add_node(0, node("Prop", vec![animator(None, Some(1), false)]));

    let mut target = Scene::new("T");
    let t_rig = target.add_node(0, node("Rig", vec![]));
    let _t_hips = target.add_node(t_rig, node("Hips", vec![]));
    let _t_prop = target.add_node(0, node("Prop", vec![]));
    (source, target, assets)
}

#[test]
fn fixture_b_controller_clone_and_remap() {
    let (source, mut target, mut assets) = fixture_b();
    let options = TransferOptions {
        add_extra_objects: false,
        remove_extra_objects: false,
        ..Default::default()
    };
    let report = apply_transfer(&source, &mut target, &mut assets, &options).expect("fixture B");
    assert_eq!(report.controllers_adapted, 2);

    // Root animator now runs the cloned base controller (id 2).
    let Component::Animator(root_animator) = &target.nodes[0].components[0] else {
        panic!()
    };
    assert_eq!(root_animator.controller, Some(2));
    assert_eq!(assets.controllers[2].name, "Ctrl_ADT");
    // The cloned clip (id 1) rewrote only the moved path.
    assert_eq!(assets.clips[1].name, "Wave_ADT");
    assert_eq!(assets.clips[1].bindings[0].path, "Rig/Hips");
    assert_eq!(
        assets.clips[1].bindings[1].path, "Armature",
        "unmatched path left as-is"
    );
    // Originals untouched.
    assert_eq!(assets.clips[0].bindings[0].path, "Armature/Hips");
    assert_eq!(assets.controllers[0].name, "Ctrl");

    // Prop animator runs the cloned override (id 3), built over the
    // already-cloned base and the cached clip clone.
    let paths = torogao_avatar_transfer::matching::build_path_map(&target);
    let Component::Animator(prop_animator) = &target.nodes[paths["Prop"]].components[0] else {
        panic!()
    };
    assert_eq!(prop_animator.controller, Some(3));
    assert_eq!(assets.controllers[3].name, "OverrideCtrl_ADT");
    let ControllerKind::Override { base, overrides } = &assets.controllers[3].kind else {
        panic!()
    };
    assert_eq!(*base, 2);
    assert_eq!(*overrides, vec![(1, Some(1))]);
}

// ---------- Fixture C: removal with rig protection ----------

#[test]
fn fixture_c_removal_protects_rig() {
    let mut assets = AssetLibrary::default();
    assets.meshes.push(MeshAsset {
        name: "M".into(),
        blendshape_names: vec![],
        fbx_path: None,
    });
    let mut source = Scene::new("S");
    let s_arm = source.add_node(0, node("Armature", vec![]));
    let _ = source.add_node(s_arm, node("Hips", vec![]));
    let _ = source.add_node(
        0,
        node("Body", vec![smr(Some(0), None, vec![], vec![], &[], true)]),
    );

    let mut target = Scene::new("T");
    let t_arm = target.add_node(0, node("Armature", vec![]));
    let t_hips = target.add_node(t_arm, node("Hips", vec![]));
    let _t_body = target.add_node(
        0,
        node(
            "Body",
            vec![smr(
                Some(0),
                Some(t_hips),
                vec![Some(t_hips)],
                vec![],
                &[],
                true,
            )],
        ),
    );
    let t_junk = target.add_node(0, node("Junk", vec![]));
    let _ = target.add_node(t_junk, node("JunkChild", vec![]));
    // Tail is unmatched but is a Body bone: rig-protected.
    let t_tail = target.add_node(t_hips, node("Tail", vec![]));
    if let Component::SkinnedMeshRenderer(renderer) = &mut target.nodes[_t_body].components[0] {
        renderer.bones = vec![Some(t_hips), Some(t_tail)];
    }

    let options = TransferOptions {
        add_extra_objects: false,
        ..Default::default()
    };
    let report = apply_transfer(&source, &mut target, &mut assets, &options).expect("fixture C");
    assert_eq!(report.objects_removed, 2, "Junk and JunkChild only");
    let names: Vec<&str> = target.nodes.iter().map(|n| n.name.as_str()).collect();
    assert_eq!(names, ["T", "Armature", "Hips", "Body", "Tail"]);
    // Bone references were remapped to the rebuilt arena (Tail: 6 -> 4).
    let Component::SkinnedMeshRenderer(renderer) = &target.nodes[3].components[0] else {
        panic!()
    };
    assert_eq!(renderer.bones, vec![Some(2), Some(4)]);
}

// ---------- Fixture D: geometry paste-as-new filter ----------

fn fixture_d(target_has_prop: bool) -> (Scene, Scene, AssetLibrary) {
    let mut assets = AssetLibrary::default();
    assets.meshes.push(MeshAsset {
        name: "SourceMesh".into(),
        blendshape_names: vec![],
        fbx_path: Some("Assets/Models/Source.fbx".into()),
    });
    let mut source = Scene::new("S");
    let _ = source.add_node(
        0,
        node(
            "Prop",
            vec![
                Component::MeshFilter { mesh: Some(0) },
                smr(Some(0), None, vec![], vec![], &[], true),
            ],
        ),
    );
    let mut target = Scene::new("T");
    if target_has_prop {
        let _ = target.add_node(0, node("Prop", vec![]));
    }
    (source, target, assets)
}

#[test]
fn fixture_d_geometry_never_pastes_as_new_from_source_fbx() {
    // Pre-existing matched node: geometry does not paste as new.
    let (source, mut target, mut assets) = fixture_d(true);
    let options = TransferOptions {
        source_fbx_path: "Assets/Models/Source.fbx".into(),
        ..Default::default()
    };
    let report = apply_transfer(&source, &mut target, &mut assets, &options).expect("fixture D1");
    let paths = torogao_avatar_transfer::matching::build_path_map(&target);
    assert!(target.nodes[paths["Prop"]].components.is_empty());
    assert_eq!(report.components_copied, 0);

    // Newly added node: source-FBX geometry still does not paste.
    let (source, mut target, mut assets) = fixture_d(false);
    let report = apply_transfer(&source, &mut target, &mut assets, &options).expect("fixture D2");
    assert_eq!(report.objects_added, 1);
    let paths = torogao_avatar_transfer::matching::build_path_map(&target);
    assert!(target.nodes[paths["Prop"]].components.is_empty());
}

// ---------- Fixture G: pasted-as-new renderer bones remap ----------
//
// The mirror of fixture A's preservation: a renderer pasted as new
// onto an added node carries source-space bone references, and the
// remap pass rewrites them onto the matched target bones.

#[test]
fn fixture_g_pasted_as_new_renderer_bones_remap() {
    let mut assets = AssetLibrary::default();
    assets.meshes.push(MeshAsset {
        name: "PropMesh".into(),
        blendshape_names: vec![],
        fbx_path: None,
    });
    let mut source = Scene::new("S");
    let s_arm = source.add_node(0, node("Armature", vec![]));
    let s_hips = source.add_node(s_arm, node("Hips", vec![]));
    let _ = source.add_node(
        0,
        node(
            "Addon",
            vec![smr(
                Some(0),
                Some(s_hips),
                vec![Some(s_hips)],
                vec![],
                &[],
                true,
            )],
        ),
    );
    let mut target = Scene::new("T");
    let _pad = target.add_node(0, node("Pad", vec![]));
    let t_arm = target.add_node(0, node("Armature", vec![]));
    let t_hips = target.add_node(t_arm, node("Hips", vec![]));
    assert_eq!(
        t_hips, 3,
        "target Hips sits at a different index than source Hips (2)"
    );

    let options = TransferOptions {
        remove_extra_objects: false,
        ..Default::default()
    };
    let report = apply_transfer(&source, &mut target, &mut assets, &options).expect("fixture G");
    assert_eq!(report.objects_added, 1);
    let paths = torogao_avatar_transfer::matching::build_path_map(&target);
    let Component::SkinnedMeshRenderer(renderer) = &target.nodes[paths["Addon"]].components[0]
    else {
        panic!("addon renderer")
    };
    assert_eq!(
        renderer.root_bone,
        Some(3),
        "source-space root bone remapped to target Hips"
    );
    assert_eq!(renderer.bones, vec![Some(3)]);
}

// ---------- Fixture E: missing components ----------

#[test]
fn fixture_e_missing_components_removed_or_counted() {
    let build = || {
        let mut source = Scene::new("S");
        source.nodes[0].components = vec![generic("Script", vec![])];
        let mut target = Scene::new("T");
        target.nodes[0].components = vec![Component::MissingScript, generic("Script", vec![])];
        (source, target, AssetLibrary::default())
    };
    let (source, mut target, mut assets) = build();
    let report = apply_transfer(
        &source,
        &mut target,
        &mut assets,
        &TransferOptions::default(),
    )
    .expect("fixture E remove mode");
    assert_eq!(report.missing_components_removed, 1);
    assert_eq!(count_missing_components(&target.nodes[0]), 0);

    let (source, mut target, mut assets) = build();
    let options = TransferOptions {
        copy_missing_components: true,
        ..Default::default()
    };
    let report =
        apply_transfer(&source, &mut target, &mut assets, &options).expect("fixture E count mode");
    assert_eq!(report.missing_components_counted, 1);
    assert_eq!(report.missing_components_removed, 0);
    assert_eq!(count_missing_components(&target.nodes[0]), 1);
    // The remove helper itself, directly.
    assert_eq!(remove_missing_components(&mut target.nodes[0]), 1);
}

// ---------- Fixture F: extra component removal ----------

#[test]
fn fixture_f_extra_components_removed_geometry_exempt() {
    let mut source = Scene::new("S");
    let _ = source.add_node(0, node("N", vec![generic("A", vec![])]));
    let mut target = Scene::new("T");
    let _ = target.add_node(
        0,
        node(
            "N",
            vec![
                generic("A", vec![]),
                generic("B", vec![]),
                generic("B", vec![]),
                Component::MeshFilter { mesh: None },
            ],
        ),
    );
    let mut assets = AssetLibrary::default();
    let options = TransferOptions {
        remove_extra_components: true,
        ..Default::default()
    };
    let report = apply_transfer(&source, &mut target, &mut assets, &options).expect("fixture F");
    assert_eq!(report.components_removed, 2, "both B components removed");
    let kinds: Vec<&str> = target.nodes[1]
        .components
        .iter()
        .map(|c| c.type_name())
        .collect();
    assert_eq!(
        kinds,
        ["A", "MeshFilter"],
        "A kept and pasted; geometry exempt"
    );
}

// ---------- Unmapped reference stays ----------

#[test]
fn unmapped_reference_left_unchanged() {
    let mut source = Scene::new("S");
    source.nodes[0].components = vec![generic("Holder", vec![("only", RefValue::Node(1))])];
    let _ = source.add_node(0, node("Only", vec![]));
    let mut target = Scene::new("T");
    let mut assets = AssetLibrary::default();
    let options = TransferOptions {
        add_extra_objects: false,
        remove_extra_objects: false,
        ..Default::default()
    };
    apply_transfer(&source, &mut target, &mut assets, &options).expect("unmapped fixture");
    let Component::Generic(holder) = &target.nodes[0].components[0] else {
        panic!()
    };
    assert_eq!(
        holder.fields[0].1,
        RefValue::Node(1),
        "no match for node 1: unchanged"
    );
    assert_eq!(target.nodes.len(), 1);
}

// ---------- Humanoid autofix ----------

fn limit(seed: f64) -> HumanLimit {
    HumanLimit {
        min: [seed; 3],
        max: [seed + 1.0; 3],
        value: [seed; 3],
        axis_length: seed,
        use_default_values: false,
    }
}

fn entry(human: &str, bone: &str, seed: f64) -> HumanBoneEntry {
    HumanBoneEntry {
        human_name: human.into(),
        bone_name: bone.into(),
        limit: limit(seed),
    }
}

#[test]
fn humanoid_scores_and_normalization() {
    assert_eq!(normalize_bone_name("Left_Upper-Arm.L"), "leftupperarml");
    assert_eq!(normalize_bone_name(""), "");
    assert_eq!(mapping_score("Hips", "hips"), 100);
    assert_eq!(
        mapping_score("Head", "HEAD"),
        100,
        "scoring is case-insensitive after normalization"
    );
    assert_eq!(mapping_score("Spine", "spine_01"), 50);
    assert_eq!(mapping_score("Jaw", "jawbone"), 50);
    assert_eq!(mapping_score("LeftEye", "eye_l"), 1);
    assert_eq!(mapping_score("", "hips"), 0);
    assert_eq!(mapping_score("Hips", ""), 0);
}

#[test]
fn humanoid_autofix_claims_in_score_order_with_fallback() {
    let source = vec![
        entry("Hips", "hips", 1.0),
        entry("Head", "head", 2.0),
        entry("Spine", "spine_01", 3.0),
        entry("Jaw", "jawbone", 4.0),
        entry("LeftEye", "eye_l", 5.0),
    ];
    let automatic = vec![entry("Jaw", "head", 9.0)];
    let skeleton: Vec<String> = ["hips", "spine_01", "head", "eye_l"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let outcome = build_valid_human_mapping(&source, &automatic, &skeleton, &[]);
    let pairs: Vec<(&str, &str)> = outcome
        .mapping
        .iter()
        .map(|e| (e.human_name.as_str(), e.bone_name.as_str()))
        .collect();
    assert_eq!(
        pairs,
        [
            ("Hips", "hips"),
            ("Head", "head"),
            ("Spine", "spine_01"),
            ("LeftEye", "eye_l")
        ]
    );
    assert_eq!(
        outcome.skipped,
        ["Jaw"],
        "jawbone absent; automatic fallback bone already claimed"
    );
    // Limits come from the source entries, in processing order.
    assert_eq!(outcome.mapping[0].limit, limit(1.0));
    assert_eq!(outcome.mapping[3].limit, limit(5.0));
}

#[test]
fn humanoid_autofix_fallback_skeleton_from_node_names() {
    let source = vec![entry("Hips", "hips", 1.0), entry("Head", "head", 2.0)];
    let fallback: Vec<String> = ["hips", "head"].iter().map(|s| s.to_string()).collect();
    let outcome = build_valid_human_mapping(&source, &[], &[], &fallback);
    assert_eq!(outcome.mapping.len(), 2);
    assert!(outcome.skipped.is_empty());
}

#[test]
fn armature_scale_autofix() {
    // First existing property governs the enabled check...
    let mut state = FileScaleState {
        use_file_scale_prop: Some(false),
        use_file_units_prop: Some(true),
        file_scale_prop: None,
        use_file_units: true,
        use_file_scale: true,
    };
    assert!(!is_convert_units_enabled(&state));
    // ...but the autofix clears the first property that is true.
    autofix_armature_scale(&mut state);
    assert_eq!(state.use_file_units_prop, Some(false));
    assert_eq!(state.use_file_scale_prop, Some(false));
    assert!(
        state.use_file_units && state.use_file_scale,
        "API flags untouched when a property was cleared"
    );

    // No properties at all: the API flags are the fallback both ways.
    let mut state = FileScaleState {
        use_file_scale_prop: None,
        use_file_units_prop: None,
        file_scale_prop: None,
        use_file_units: true,
        use_file_scale: true,
    };
    assert!(is_convert_units_enabled(&state));
    autofix_armature_scale(&mut state);
    assert!(!state.use_file_units && !state.use_file_scale);
}

// ---------- Validation ----------

#[test]
fn validation_rejects_broken_scenes() {
    // Parent that does not precede the child.
    let mut scene = Scene::new("Broken");
    scene.nodes.push(Node::new("Child"));
    scene.nodes[1].parent = Some(7);
    let assets = AssetLibrary::default();
    assert!(matches!(
        scene.validate(&assets),
        Err(TransferError::ParentNotBeforeChild { .. })
    ));

    // Dangling mesh reference, and a failed transfer mutates nothing.
    let mut target = Scene::new("T");
    target.nodes[0].components = vec![Component::MeshFilter { mesh: Some(99) }];
    let before = target.to_canonical(&assets);
    let source = Scene::new("S");
    let mut assets = AssetLibrary::default();
    assert!(matches!(
        apply_transfer(
            &source,
            &mut target,
            &mut assets,
            &TransferOptions::default()
        ),
        Err(TransferError::MeshIndexOutOfRange { .. })
    ));
    assert_eq!(
        target.to_canonical(&assets),
        before,
        "rejected validation leaves target untouched"
    );
}
