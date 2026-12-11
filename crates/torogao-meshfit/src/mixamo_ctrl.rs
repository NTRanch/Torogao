//! Estate-original clean-room implementation of the Mixamo-convention
//! control-rig construction mechanism, written from the behavioural
//! spec in `RUN2-MIXAMORIG-TRIAL-20261210.md` (§1 as corrected by
//! §1A). The GPL add-on that exhibits this behaviour was read as a
//! spec only; no code was transcribed and the original was never
//! executed by this lane.
//!
//! The builder consumes a deform-skeleton dump (the dump stage's
//! JSON: bone name / parent / head / tail / roll per bone, in Blender
//! armature space) and produces a deterministic control-rig
//! description (bones, constraints, properties, drivers) that a
//! data-driven Blender build stage materialises.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// One bone of the input deform skeleton, as dumped.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct DumpBone {
    /// Full bone name, prefix included (e.g. `mixamorig:Hips`).
    pub name: String,
    /// Parent bone name, if any.
    pub parent: Option<String>,
    /// Head position, Blender armature space.
    pub head: [f64; 3],
    /// Tail position, Blender armature space.
    pub tail: [f64; 3],
    /// Edit-bone roll, radians.
    pub roll: f64,
    /// Whether the bone deforms.
    pub use_deform: bool,
    /// Whether the bone is connected to its parent.
    pub use_connect: bool,
}

/// The dump stage's output document.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct SkeletonDump {
    /// Provenance label of the dumped input.
    pub source: String,
    /// Armature object height (dimensions.z), metres.
    pub armature_height: f64,
    /// All bones of the source armature.
    pub bones: Vec<DumpBone>,
}

/// A bone the builder creates.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct OutBone {
    /// Full bone name.
    pub name: String,
    /// Bone collection: `CTRL` or `MCH`.
    pub collection: String,
    /// Parent bone name (may name an input deform bone).
    pub parent: Option<String>,
    /// Connected-to-parent flag.
    pub use_connect: bool,
    /// Head position.
    pub head: [f64; 3],
    /// Tail position.
    pub tail: [f64; 3],
    /// Edit-bone roll, radians.
    pub roll: f64,
    /// Carries the `mixamo_ctrl = 1` tag.
    pub ctrl_tag: bool,
    /// Control-shape object name from the shape library, if any.
    pub shape: Option<String>,
    /// Colour group name, if any.
    pub color_group: Option<String>,
    /// Colour group normal RGB, if any.
    pub color: Option<[f64; 3]>,
    /// Pose rotation mode is XYZ.
    pub rotation_xyz: bool,
    /// Pose transform locks by axis index.
    pub lock_location: [bool; 3],
    /// Pose rotation locks by axis index.
    pub lock_rotation: [bool; 3],
    /// Pose scale locks by axis index.
    pub lock_scale: [bool; 3],
    /// Pose IK locks by axis index (x, y, z).
    pub lock_ik: [bool; 3],
}

/// A constraint the build stage creates on a pose bone.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct Constraint {
    /// Owner bone (input deform bone or created bone).
    pub bone: String,
    /// Constraint name (exact, per spec).
    pub name: String,
    /// Blender constraint type id.
    pub kind: String,
    /// Target bone name.
    pub subtarget: Option<String>,
    /// IK pole target bone name.
    pub pole_subtarget: Option<String>,
    /// IK pole angle, radians.
    pub pole_angle: Option<f64>,
    /// IK chain count.
    pub chain_count: Option<u32>,
    /// IK use_tail.
    pub use_tail: Option<bool>,
    /// IK use_stretch.
    pub use_stretch: Option<bool>,
    /// Constraint influence.
    pub influence: Option<f64>,
    /// head_tail factor (Copy Location / Track To family).
    pub head_tail: Option<f64>,
    /// Target space enum.
    pub target_space: Option<String>,
    /// Owner space enum.
    pub owner_space: Option<String>,
    /// Mix mode enum (Copy family).
    pub mix_mode: Option<String>,
    /// Transform constraint: rotation mix mode enum.
    pub mix_mode_rot: Option<String>,
    /// Track axis enum.
    pub track_axis: Option<String>,
    /// Up axis enum (Track To).
    pub up_axis: Option<String>,
    /// Track To use_target_z.
    pub use_target_z: Option<bool>,
    /// Locked Track lock axis enum.
    pub lock_axis: Option<String>,
    /// Transform constraint: source channel family.
    pub map_from: Option<String>,
    /// Transform constraint: which source channel feeds target X.
    pub map_to_x_from: Option<String>,
    /// Transform constraint: which source channel feeds target Y.
    pub map_to_y_from: Option<String>,
    /// Transform constraint: which source channel feeds target Z.
    pub map_to_z_from: Option<String>,
    /// Transform constraint: source range minima per channel (x, y, z).
    pub from_min: Option<[f64; 3]>,
    /// Transform constraint: source range maxima per channel.
    pub from_max: Option<[f64; 3]>,
    /// Transform constraint: target rotation minima per axis.
    pub to_min_rot: Option<[f64; 3]>,
    /// Transform constraint: target rotation maxima per axis.
    pub to_max_rot: Option<[f64; 3]>,
    /// Transform constraint: extrapolate beyond the source range.
    pub use_motion_extrapolate: Option<bool>,
    /// Limit Rotation: which axes are limited.
    pub use_limit: Option<[bool; 3]>,
    /// Limit Rotation: minima per axis, radians.
    pub limit_min: Option<[f64; 3]>,
    /// Limit Rotation: maxima per axis, radians.
    pub limit_max: Option<[f64; 3]>,
}

/// A custom property the build stage creates.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct CustomProp {
    /// Owner pose bone; `None` means the armature data itself.
    pub bone: Option<String>,
    /// Property name.
    pub name: String,
    /// Value.
    pub value: f64,
    /// Range minimum.
    pub min: f64,
    /// Range maximum.
    pub max: f64,
    /// UI description.
    pub description: String,
}

/// A driver the build stage creates on the armature object.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Driver {
    /// Full RNA data path of the driven property.
    pub data_path: String,
    /// Array index (-1 for a scalar property).
    pub array_index: i32,
    /// Driver expression (`var` or `1-var`).
    pub expression: String,
    /// RNA data path of the single `var` variable's target property.
    pub var_data_path: String,
}

/// A deform-bone head position the mechanism mutates (the
/// straight-limb corrections); the build stage applies these.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Adjustment {
    /// Deform bone name.
    pub bone: String,
    /// Final head position.
    pub head: [f64; 3],
}

/// The builder's full output: a deterministic control-rig description.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct RigDescription {
    /// Detected Mixamo name prefix (e.g. `mixamorig:`), possibly empty.
    pub prefix: String,
    /// Armature height the description was built against.
    pub armature_height: f64,
    /// Created bones, in creation order.
    pub bones: Vec<OutBone>,
    /// Constraints, in creation order.
    pub constraints: Vec<Constraint>,
    /// Custom properties (the IK/FK switches).
    pub properties: Vec<CustomProp>,
    /// Drivers, in creation order.
    pub drivers: Vec<Driver>,
    /// Deform bones assigned to the DEF collection, in assignment order.
    pub def_assignments: Vec<String>,
    /// Deform-bone mutations from the straight-limb corrections.
    pub deform_adjustments: Vec<Adjustment>,
    /// The armature carries `mr_control_rig = true`.
    pub control_rig_tag: bool,
}

// ---------------------------------------------------------------------
// Vector maths (f64, Blender armature space).
// ---------------------------------------------------------------------

type V3 = [f64; 3];

const EPS: f64 = 1e-12;

fn vadd(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn vsub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn vscale(a: V3, s: f64) -> V3 {
    [a[0] * s, a[1] * s, a[2] * s]
}

fn vdot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn vcross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn vlen(a: V3) -> f64 {
    vdot(a, a).sqrt()
}

/// Normalize, returning the zero vector for a near-zero input
/// (Blender's `Vector.normalized` behaviour on a zero vector).
fn vnorm(a: V3) -> V3 {
    let l = vlen(a);
    if l < EPS {
        [0.0, 0.0, 0.0]
    } else {
        vscale(a, 1.0 / l)
    }
}

/// Angle between two vectors, radians in [0, pi]; 0 for degenerate input.
fn angle_between(a: V3, b: V3) -> f64 {
    let la = vlen(a);
    let lb = vlen(b);
    if la < EPS || lb < EPS {
        return 0.0;
    }
    let d = (vdot(a, b) / (la * lb)).clamp(-1.0, 1.0);
    d.acos()
}

/// Rotate `v` about a unit axis by `angle` (Rodrigues' formula).
fn rot_axis(v: V3, axis_unit: V3, angle: f64) -> V3 {
    let c = angle.cos();
    let s = angle.sin();
    let term = vscale(vcross(axis_unit, v), s);
    let along = vdot(axis_unit, v) * (1.0 - c);
    vadd(vadd(vscale(v, c), term), vscale(axis_unit, along))
}

/// Rotate point `p` about the line through `origin` along `axis`
/// by `angle` (the spec's rotate_point).
fn rotate_point(p: V3, angle: f64, origin: V3, axis: V3) -> V3 {
    let a = vnorm(axis);
    if vlen(a) < EPS {
        return p;
    }
    vadd(origin, rot_axis(vsub(p, origin), a, angle))
}

/// Project a vector onto the plane perpendicular to `n`.
fn project_vector(x: V3, n: V3) -> V3 {
    let nh = vnorm(n);
    vsub(x, vscale(nh, vdot(x, nh)))
}

/// Project point `q` onto the plane through `p` with normal `n`.
fn project_point(q: V3, p: V3, n: V3) -> V3 {
    let nh = vnorm(n);
    vsub(q, vscale(nh, vdot(vsub(q, p), nh)))
}

/// The mechanism's signed angle (§1A): the unsigned angle between
/// `u` and `v`, negated when the cross product points within
/// 1 radian of `normal`.
fn signed_angle(u: V3, v: V3, normal: V3) -> f64 {
    let mut a = angle_between(u, v);
    let mut c = vcross(u, v);
    if vlen(c) == 0.0 {
        c = vcross(vnorm(u), v);
        if vlen(c) == 0.0 {
            return 0.0;
        }
    }
    if angle_between(c, normal) < 1.0 {
        a = -a;
    }
    a
}

/// A bone's local frame: unit axes (x, y, z) in armature space.
#[derive(Clone, Copy, Debug)]
struct Frame {
    x: V3,
    y: V3,
    z: V3,
}

/// The frame for a bone from head, tail and roll: the shortest-arc
/// rotation taking +Y to the bone direction, then a roll about the
/// bone's Y axis (verified against Blender, §1).
fn frame_from(head: V3, tail: V3, roll: f64) -> Frame {
    let dir = vsub(tail, head);
    let y = vnorm(dir);
    let up: V3 = [0.0, 1.0, 0.0];
    let axis = vcross(up, y);
    let base = if vdot(axis, axis) > 1e-10 {
        let a = vnorm(axis);
        let theta = angle_between(up, y);
        Frame {
            x: rot_axis([1.0, 0.0, 0.0], a, theta),
            y,
            z: rot_axis([0.0, 0.0, 1.0], a, theta),
        }
    } else {
        let s = if vdot(up, y) > 0.0 { 1.0 } else { -1.0 };
        Frame {
            x: [s, 0.0, 0.0],
            y,
            z: [0.0, 0.0, 1.0],
        }
    };
    Frame {
        x: rot_axis(base.x, y, roll),
        y,
        z: rot_axis(base.z, y, roll),
    }
}

/// The roll producing frame axis `x` for a bone along `y`:
/// the signed angle from the un-rolled frame's X axis to `x` about `y`.
/// (Exercised by the frame round-trip conformance test.)
#[allow(dead_code)]
fn roll_from_frame(y: V3, x: V3) -> f64 {
    let up: V3 = [0.0, 1.0, 0.0];
    let axis = vcross(up, y);
    let bx = if vdot(axis, axis) > 1e-10 {
        let a = vnorm(axis);
        let theta = angle_between(up, y);
        rot_axis([1.0, 0.0, 0.0], a, theta)
    } else if vdot(up, y) > 0.0 {
        [1.0, 0.0, 0.0]
    } else {
        [-1.0, 0.0, 0.0]
    };
    let cross = vcross(bx, x);
    vdot(cross, y).atan2(vdot(bx, x))
}

// ---------------------------------------------------------------------
// Builder.
// ---------------------------------------------------------------------

/// Working bone state (head/tail/roll), deform and created alike.
#[derive(Clone, Copy)]
struct WB {
    head: V3,
    tail: V3,
    roll: f64,
}

impl WB {
    fn frame(&self) -> Frame {
        frame_from(self.head, self.tail, self.roll)
    }
    fn len(&self) -> f64 {
        vlen(vsub(self.tail, self.head))
    }
    fn vec(&self) -> V3 {
        vsub(self.tail, self.head)
    }
}

/// Colour-group normal RGB values (§1A).
fn group_color(group: &str) -> [f64; 3] {
    match group {
        "master" | "head" => [0.957, 0.659, 0.416],
        "root_master" | "neck" => [0.969, 0.565, 0.208],
        "body_mid" => [0.0, 1.0, 0.0],
        "body_left" => [0.447, 0.682, 1.0],
        "body_right" => [0.365, 0.851, 1.0],
        _ => [1.0, 1.0, 1.0],
    }
}

/// The control-shape library's object names (data census of the
/// shape library, §1.7): the build stage appends shapes by name.
pub const CS_SHAPES: [&str; 38] = [
    "cs_arm_fk",
    "cs_back",
    "cs_calf_fk",
    "cs_chest",
    "cs_circle",
    "cs_circle_025",
    "cs_curve_arrow",
    "cs_double_arrow",
    "cs_elbow",
    "cs_eye",
    "cs_finger",
    "cs_foot",
    "cs_foot_01",
    "cs_foot_roll",
    "cs_forearm_fk",
    "cs_hand",
    "cs_head",
    "cs_hips",
    "cs_master",
    "cs_neck",
    "cs_pelvis",
    "cs_plane",
    "cs_shoulder",
    "cs_shoulder_left",
    "cs_shoulder_right",
    "cs_sphere",
    "cs_sphere_012",
    "cs_spine",
    "cs_spine1",
    "cs_square",
    "cs_square_2",
    "cs_thigh_fk",
    "cs_toe",
    "cs_triangle",
    "cs_waist",
    "cs_wrist",
    "cs_xyz",
    "cs_zyx",
];

/// Options mirroring the operator's two toggles.
#[derive(Clone, Copy, Debug)]
pub struct BuildOptions {
    /// IK is the default mode for arms (switch starts at 0.0).
    pub ik_arms: bool,
    /// IK is the default mode for legs (switch starts at 0.0).
    pub ik_legs: bool,
}

impl Default for BuildOptions {
    fn default() -> Self {
        BuildOptions {
            ik_arms: true,
            ik_legs: true,
        }
    }
}

struct Builder {
    prefix: String,
    height: f64,
    bones: BTreeMap<String, WB>,
    out: RigDescription,
}

impl Builder {
    /// A deform bone's full name, if it exists.
    fn def(&self, name: &str) -> Option<String> {
        let full = format!("{}{}", self.prefix, name);
        if self.bones.contains_key(&full) {
            Some(full)
        } else {
            None
        }
    }

    fn get(&self, name: &str) -> WB {
        self.bones[name]
    }

    /// Register a created bone. The parent is honoured only when it
    /// names an existing bone (the mechanism's silent no-op when a
    /// region it depends on was skipped).
    fn add_bone(
        &mut self,
        name: &str,
        collection: &str,
        parent: Option<&str>,
        head: V3,
        tail: V3,
        roll: f64,
    ) -> String {
        // Controller bones are exactly the CTRL-collection bones.
        let ctrl_tag = collection == "CTRL";
        let parent = parent.filter(|p| self.bones.contains_key(*p));
        self.bones.insert(name.to_string(), WB { head, tail, roll });
        self.out.bones.push(OutBone {
            name: name.to_string(),
            collection: collection.to_string(),
            parent: parent.map(str::to_string),
            use_connect: false,
            head,
            tail,
            roll,
            ctrl_tag,
            shape: None,
            color_group: None,
            color: None,
            rotation_xyz: false,
            lock_location: [false; 3],
            lock_rotation: [false; 3],
            lock_scale: [false; 3],
            lock_ik: [false; 3],
        });
        name.to_string()
    }

    /// Create a bone copying another bone's head/tail/roll.
    fn copy_bone(
        &mut self,
        src: &str,
        name: &str,
        collection: &str,
        parent: Option<&str>,
    ) -> String {
        let wb = self.get(src);
        self.add_bone(name, collection, parent, wb.head, wb.tail, wb.roll)
    }

    /// Overwrite a created bone's transform with another bone's.
    fn recopy(&mut self, src: &str, name: &str) {
        let wb = self.get(src);
        if let Some(entry) = self.bones.get_mut(name) {
            *entry = wb;
        }
        if let Some(out) = self.out.bones.iter_mut().find(|b| b.name == name) {
            out.head = wb.head;
            out.tail = wb.tail;
            out.roll = wb.roll;
        }
    }

    /// Set a created bone's parent after the fact.
    fn set_parent(&mut self, name: &str, parent: &str) {
        if !self.bones.contains_key(parent) {
            return;
        }
        if let Some(out) = self.out.bones.iter_mut().find(|b| b.name == name) {
            out.parent = Some(parent.to_string());
        }
    }

    /// Set a created bone's head (registry + output).
    fn set_head(&mut self, name: &str, head: V3) {
        if let Some(entry) = self.bones.get_mut(name) {
            entry.head = head;
        }
        if let Some(out) = self.out.bones.iter_mut().find(|b| b.name == name) {
            out.head = head;
        }
    }

    /// Set a created bone's tail (registry + output).
    fn set_tail(&mut self, name: &str, tail: V3) {
        if let Some(entry) = self.bones.get_mut(name) {
            entry.tail = tail;
        }
        if let Some(out) = self.out.bones.iter_mut().find(|b| b.name == name) {
            out.tail = tail;
        }
    }

    /// Adjust a created bone's roll by a delta (registry + output).
    fn add_roll(&mut self, name: &str, delta: f64) {
        if let Some(entry) = self.bones.get_mut(name) {
            entry.roll += delta;
        }
        if let Some(out) = self.out.bones.iter_mut().find(|b| b.name == name) {
            out.roll += delta;
        }
    }

    /// Roll a bone so its X axis points along `dir` (§1A align_x).
    fn align_x(&mut self, name: &str, dir: V3) {
        let wb = self.get(name);
        let f = wb.frame();
        let t = vcross(dir, f.y);
        if vlen(t) < 1e-9 {
            return;
        }
        let t = vnorm(t);
        // Rolling by delta takes the Z axis to t (equivalently X to dir).
        let delta = vdot(vcross(f.z, t), f.y).atan2(vdot(f.z, t));
        self.add_roll(name, delta);
    }

    /// Roll a bone so its Z axis points along `dir` (§1A align_z).
    fn align_z(&mut self, name: &str, dir: V3) {
        let wb = self.get(name);
        let f = wb.frame();
        let t = vscale(vcross(dir, f.y), -1.0);
        if vlen(t) < 1e-9 {
            return;
        }
        let t = vnorm(t);
        let delta = vdot(vcross(f.x, t), f.y).atan2(vdot(f.x, t));
        self.add_roll(name, delta);
    }

    /// Finish a control bone: shape, colour group, XYZ rotation mode.
    fn finish_ctrl(&mut self, name: &str, shape: Option<&str>, group: &str) {
        if let Some(out) = self.out.bones.iter_mut().find(|b| b.name == name) {
            out.shape = shape.map(str::to_string);
            out.color_group = Some(group.to_string());
            out.color = Some(group_color(group));
            out.rotation_xyz = true;
        }
    }

    fn constraint(&mut self, c: Constraint) {
        self.out.constraints.push(c);
    }

    /// A plain Copy Transforms named "Copy Transforms" (defaults).
    fn copy_transforms(&mut self, bone: &str, name: &str, subtarget: &str) {
        self.constraint(Constraint {
            bone: bone.to_string(),
            name: name.to_string(),
            kind: "COPY_TRANSFORMS".to_string(),
            subtarget: Some(subtarget.to_string()),
            influence: Some(1.0),
            ..Default::default()
        });
    }

    fn child_of(&mut self, bone: &str, subtarget: &str) {
        self.constraint(Constraint {
            bone: bone.to_string(),
            name: "Child Of".to_string(),
            kind: "CHILD_OF".to_string(),
            subtarget: Some(subtarget.to_string()),
            influence: Some(1.0),
            ..Default::default()
        });
    }

    /// An IK/FK switch property on a control bone.
    fn switch_prop(&mut self, bone: &str, ik_default: bool) {
        self.out.properties.push(CustomProp {
            bone: Some(bone.to_string()),
            name: "ik_fk_switch".to_string(),
            value: if ik_default { 0.0 } else { 1.0 },
            min: 0.0,
            max: 1.0,
            description: "IK-FK switch value".to_string(),
        });
    }

    fn driver(
        &mut self,
        data_path: String,
        array_index: i32,
        expression: &str,
        var_data_path: String,
    ) {
        self.out.drivers.push(Driver {
            data_path,
            array_index,
            expression: expression.to_string(),
            var_data_path,
        });
    }

    /// Shape-visibility drivers for one switch: IK-side controls get
    /// "1-var", FK-side controls get "var", on all three scale axes.
    fn shape_drivers(&mut self, ik_side: &[String], fk_side: &[String], switch_bone: &str) {
        let var_path = format!("pose.bones[\"{}\"][\"ik_fk_switch\"]", switch_bone);
        for name in ik_side {
            for idx in 0..3 {
                self.driver(
                    format!("pose.bones[\"{}\"].custom_shape_scale_xyz", name),
                    idx,
                    "1-var",
                    var_path.clone(),
                );
            }
        }
        for name in fk_side {
            for idx in 0..3 {
                self.driver(
                    format!("pose.bones[\"{}\"].custom_shape_scale_xyz", name),
                    idx,
                    "var",
                    var_path.clone(),
                );
            }
        }
    }

    /// An influence driver on a follow constraint.
    fn influence_driver(&mut self, bone: &str, constraint_name: &str, switch_bone: &str) {
        self.driver(
            format!(
                "pose.bones[\"{}\"].constraints[\"{}\"].influence",
                bone, constraint_name
            ),
            -1,
            "var",
            format!("pose.bones[\"{}\"][\"ik_fk_switch\"]", switch_bone),
        );
    }

    fn def_assign(&mut self, names: &[Option<String>]) {
        for n in names.iter().flatten() {
            self.out.def_assignments.push(n.clone());
        }
    }

    // -- Master -----------------------------------------------------

    fn add_master(&mut self) {
        let name = "Ctrl_Master".to_string();
        self.add_bone(
            &name,
            "CTRL",
            None,
            [0.0, 0.0, 0.0],
            [0.0, 0.0, 0.05 * self.height],
            0.01,
        );
        self.finish_ctrl(&name, Some("cs_master"), "master");
    }

    // -- Spine ------------------------------------------------------

    fn add_spine(&mut self) {
        let (hips, spine, spine1, spine2) = match (
            self.def("Hips"),
            self.def("Spine"),
            self.def("Spine1"),
            self.def("Spine2"),
        ) {
            (Some(a), Some(b), Some(c), Some(d)) => (a, b, c, d),
            _ => return,
        };
        self.def_assign(&[
            Some(hips.clone()),
            Some(spine.clone()),
            Some(spine1.clone()),
            Some(spine2.clone()),
        ]);

        let c_hips = self.copy_bone(&hips, "Ctrl_Hips", "CTRL", Some("Ctrl_Master"));
        // Hips_Free: reversed Hips, X aligned to the Hips X axis.
        let hw = self.get(&hips);
        let c_free = self.add_bone(
            "Ctrl_Hips_Free",
            "CTRL",
            Some(&c_hips),
            hw.tail,
            hw.head,
            hw.roll,
        );
        let hips_x = self.get(&hips).frame().x;
        self.align_x(&c_free, hips_x);
        let helper = self.copy_bone(&hips, "Hips_Free_Helper", "MCH", Some(&c_free));
        let c_spine = self.copy_bone(&spine, "Ctrl_Spine", "CTRL", Some(&c_hips));
        let c_spine1 = self.copy_bone(&spine1, "Ctrl_Spine1", "CTRL", Some(&c_spine));
        let c_spine2 = self.copy_bone(&spine2, "Ctrl_Spine2", "CTRL", Some(&c_spine1));

        self.finish_ctrl(&c_hips, Some("cs_square_2"), "root_master");
        self.finish_ctrl(&c_free, Some("cs_hips"), "body_mid");
        self.finish_ctrl(&c_spine, Some("cs_circle"), "body_mid");
        self.finish_ctrl(&c_spine1, Some("cs_circle"), "body_mid");
        self.finish_ctrl(&c_spine2, Some("cs_circle"), "body_mid");

        self.copy_transforms(&hips, "Copy Transforms", &helper);
        self.copy_transforms(&spine, "Copy Transforms", &c_spine);
        self.copy_transforms(&spine1, "Copy Transforms", &c_spine1);
        self.copy_transforms(&spine2, "Copy Transforms", &c_spine2);
    }

    // -- Head -------------------------------------------------------

    fn add_head(&mut self) {
        let (neck, head) = match (self.def("Neck"), self.def("Head")) {
            (Some(a), Some(b)) => (a, b),
            _ => return,
        };
        let head_end = self.def("HeadTop_End");
        self.def_assign(&[Some(neck.clone()), Some(head.clone()), head_end]);

        let c_neck = self.copy_bone(&neck, "Ctrl_Neck", "CTRL", Some("Ctrl_Spine2"));
        let c_head = self.copy_bone(&head, "Ctrl_Head", "CTRL", Some(&c_neck));
        self.finish_ctrl(&c_neck, Some("cs_neck"), "neck");
        self.finish_ctrl(&c_head, Some("cs_head"), "head");
        self.copy_transforms(&neck, "Copy Transforms", &c_neck);
        self.copy_transforms(&head, "Copy Transforms", &c_head);
    }
    /// Shift a created bone's head and tail by the same vector.
    fn shift_bone(&mut self, name: &str, delta: V3) {
        if let Some(entry) = self.bones.get_mut(name) {
            entry.head = vadd(entry.head, delta);
            entry.tail = vadd(entry.tail, delta);
        }
        if let Some(out) = self.out.bones.iter_mut().find(|b| b.name == name) {
            out.head = vadd(out.head, delta);
            out.tail = vadd(out.tail, delta);
        }
    }

    /// Set pose transform / IK locks on a created bone.
    fn set_locks(
        &mut self,
        name: &str,
        loc: Option<[bool; 3]>,
        rot: Option<[bool; 3]>,
        scale: Option<[bool; 3]>,
        ik: Option<[bool; 3]>,
    ) {
        if let Some(out) = self.out.bones.iter_mut().find(|b| b.name == name) {
            if let Some(v) = loc {
                out.lock_location = v;
            }
            if let Some(v) = rot {
                out.lock_rotation = v;
            }
            if let Some(v) = scale {
                out.lock_scale = v;
            }
            if let Some(v) = ik {
                out.lock_ik = v;
            }
        }
    }

    /// A Transform constraint reading the foot-roll cursor (§1A).
    #[allow(clippy::too_many_arguments)]
    fn transform_cns(
        &mut self,
        bone: &str,
        subtarget: &str,
        from_min: [f64; 3],
        from_max: [f64; 3],
        map: (Option<&str>, Option<&str>, Option<&str>),
        to_min_rot: [f64; 3],
        to_max_rot: [f64; 3],
        extrapolate: bool,
    ) {
        self.constraint(Constraint {
            bone: bone.to_string(),
            name: "Transformation".to_string(),
            kind: "TRANSFORM".to_string(),
            subtarget: Some(subtarget.to_string()),
            influence: Some(1.0),
            target_space: Some("LOCAL".to_string()),
            owner_space: Some("LOCAL".to_string()),
            mix_mode_rot: Some("ADD".to_string()),
            map_from: Some("LOCATION".to_string()),
            map_to_x_from: map.0.map(str::to_string),
            map_to_y_from: map.1.map(str::to_string),
            map_to_z_from: map.2.map(str::to_string),
            from_min: Some(from_min),
            from_max: Some(from_max),
            to_min_rot: Some(to_min_rot),
            to_max_rot: Some(to_max_rot),
            use_motion_extrapolate: Some(extrapolate),
            ..Default::default()
        });
    }

    /// A Limit Rotation constraint (LOCAL space).
    fn limit_rotation(&mut self, bone: &str, use_limit: [bool; 3], min: [f64; 3], max: [f64; 3]) {
        self.constraint(Constraint {
            bone: bone.to_string(),
            name: "Limit Rotation".to_string(),
            kind: "LIMIT_ROTATION".to_string(),
            influence: Some(1.0),
            owner_space: Some("LOCAL".to_string()),
            use_limit: Some(use_limit),
            limit_min: Some(min),
            limit_max: Some(max),
            ..Default::default()
        });
    }

    /// The IK_follow / FK_follow pair on a deform bone, with the
    /// switch driver on FK_follow's influence.
    fn follow_pair(
        &mut self,
        deform: &str,
        ik_target: &str,
        fk_target: &str,
        fk_name: &str,
        kind: &str,
        switch_bone: &str,
    ) {
        self.constraint(Constraint {
            bone: deform.to_string(),
            name: "IK_follow".to_string(),
            kind: kind.to_string(),
            subtarget: Some(ik_target.to_string()),
            influence: Some(1.0),
            ..Default::default()
        });
        self.constraint(Constraint {
            bone: deform.to_string(),
            name: fk_name.to_string(),
            kind: kind.to_string(),
            subtarget: Some(fk_target.to_string()),
            influence: Some(0.0),
            ..Default::default()
        });
        self.influence_driver(deform, fk_name, switch_bone);
    }

    // -- Leg --------------------------------------------------------

    fn add_leg(&mut self, side: &str, ik_legs: bool) {
        let s = format!("_{}", side);
        let (thigh, calf, foot, toe) = match (
            self.def(&format!("{}UpLeg", side)),
            self.def(&format!("{}Leg", side)),
            self.def(&format!("{}Foot", side)),
            self.def(&format!("{}ToeBase", side)),
        ) {
            (Some(a), Some(b), Some(c), Some(d)) => (a, b, c, d),
            _ => return,
        };
        let toe_end = self.def(&format!("{}Toe_End", side));
        let hips_free = "Ctrl_Hips_Free".to_string();
        self.def_assign(&[
            Some(thigh.clone()),
            Some(calf.clone()),
            Some(foot.clone()),
            Some(toe.clone()),
            toe_end.clone(),
        ]);

        // 1. Straight-leg correction on the deform calf.
        {
            let mut tw = self.get(&thigh);
            let mut cw = self.get(&calf);
            let fw = self.get(&foot);
            let leg_angle = |t: &WB, c: &WB, f: &WB| {
                angle_between(vsub(c.head, t.head), vsub(f.head, c.head)).to_degrees()
            };
            let mut ang = leg_angle(&tw, &cw, &fw);
            let mut i = 0;
            while ang < 0.1 && i < 10000 {
                let dir = vnorm(vscale(vadd(tw.frame().z, cw.frame().z), 0.5));
                let step = vscale(dir, cw.len() * 0.0001);
                cw.head = vadd(cw.head, step);
                ang = leg_angle(&tw, &cw, &fw);
                i += 1;
                tw = self.get(&thigh);
            }
            if i > 0 {
                if let Some(entry) = self.bones.get_mut(&calf) {
                    entry.head = cw.head;
                }
                self.out.deform_adjustments.push(Adjustment {
                    bone: calf.clone(),
                    head: cw.head,
                });
            }
        }

        // 2-3. IK thigh with the knee point rotated onto the -Y plane.
        let thigh_w = self.get(&thigh);
        let calf_w = self.get(&calf);
        let foot_w = self.get(&foot);
        let leg_axis = vsub(calf_w.tail, thigh_w.head);
        let midpoint = vscale(vadd(thigh_w.head, calf_w.tail), 0.5);
        let cur = project_vector(vsub(calf_w.head, midpoint), leg_axis);
        let target = project_vector([0.0, -1.0, 0.0], leg_axis);
        let ang = signed_angle(cur, target, leg_axis);
        let knee = rotate_point(calf_w.head, -ang, midpoint, leg_axis);

        let thigh_ik = format!("UpLeg_IK{}", s);
        self.copy_bone(&thigh, &thigh_ik, "MCH", Some(&hips_free));
        self.set_tail(&thigh_ik, knee);

        // 4. IK calf.
        let calf_ik = format!("Leg_IK{}", s);
        self.copy_bone(&calf, &calf_ik, "MCH", Some(&thigh_ik));
        self.set_head(&calf_ik, knee);
        self.set_tail(&calf_ik, foot_w.head);
        if let Some(out) = self.out.bones.iter_mut().find(|b| b.name == calf_ik) {
            out.use_connect = true;
        }

        // 5. Roll alignment of the IK chain.
        let to_mid = vsub(self.get(&calf_ik).head, midpoint);
        self.align_z(&calf_ik, to_mid);
        let calf_z = self.get(&calf_ik).frame().z;
        self.align_z(&thigh_ik, calf_z);

        // 6-7. FK controls from the aligned IK chain.
        let c_thigh_fk = self.copy_bone(
            &thigh_ik,
            &format!("Ctrl_UpLeg_FK{}", s),
            "CTRL",
            Some(&hips_free),
        );
        let c_calf_fk = self.copy_bone(
            &calf_ik,
            &format!("Ctrl_Leg_FK{}", s),
            "CTRL",
            Some(&c_thigh_fk),
        );

        // 8. Foot FK control: flattened tail, Z aligned to +Z.
        let c_foot_fk = format!("Ctrl_Foot_FK{}", s);
        self.copy_bone(&foot, &c_foot_fk, "CTRL", Some(&c_calf_fk));
        let mut t = self.get(&c_foot_fk).tail;
        t[2] = foot_w.head[2];
        self.set_tail(&c_foot_fk, t);
        self.align_z(&c_foot_fk, [0.0, 0.0, 1.0]);

        // 9. Foot FK mechanism bone: unaltered copy of the deform foot.
        let foot_fk = self.copy_bone(&foot, &format!("Foot_FK{}", s), "MCH", Some(&c_foot_fk));

        // 10-12. Foot IK control, mechanism bone, snap bone.
        let c_foot_ik = format!("Ctrl_Foot_IK{}", s);
        self.copy_bone(&foot, &c_foot_ik, "CTRL", None);
        let mut t = self.get(&c_foot_ik).tail;
        t[2] = foot_w.head[2];
        self.set_tail(&c_foot_ik, t);
        self.align_z(&c_foot_ik, [0.0, 0.0, 1.0]);
        let foot_ik = self.copy_bone(&foot, &format!("Foot_IK{}", s), "MCH", Some(&c_foot_ik));
        let foot_snap = self.copy_bone(
            &c_foot_ik,
            &format!("Foot_Snap{}", s),
            "MCH",
            Some(&foot_ik),
        );
        let _ = foot_snap;

        // 13. IK target (parent assigned at step 18).
        let foot_ik_target = format!("Foot_IK_target{}", s);
        {
            let head = self.get(&foot_ik).head;
            let tail = vsub(head, vscale(foot_w.vec(), 0.25));
            self.add_bone(&foot_ik_target, "MCH", None, head, tail, foot_w.roll);
            self.align_z(&foot_ik_target, [0.0, 0.0, 1.0]);
        }

        // 14. Heel trio.
        let fac: f64 = if side == "Right" { -1.0 } else { 1.0 };
        let heel_out = format!("FootHeelOut{}", s);
        let heel_in = format!("FootHeelIn{}", s);
        let heel_mid = format!("FootHeelMid{}", s);
        self.add_bone(
            &heel_out,
            "MCH",
            Some(&c_foot_ik),
            [0.0, 0.0, 0.0],
            [0.0, 0.0, 1.0],
            0.0,
        );
        self.add_bone(
            &heel_in,
            "MCH",
            Some(&heel_out),
            [0.0, 0.0, 0.0],
            [0.0, 0.0, 1.0],
            0.0,
        );
        {
            let head = [foot_w.head[0], foot_w.head[1], foot_w.tail[2]];
            let mut tail = foot_w.tail;
            tail[2] = head[2];
            let tail = vadd(head, vscale(vsub(tail, head), 0.5));
            self.add_bone(&heel_mid, "MCH", Some(&heel_in), head, tail, 0.0);
            let foot_x = foot_w.frame().x;
            self.align_x(&heel_mid, foot_x);
        }
        self.recopy(&heel_mid, &heel_in);
        let off = vscale(vnorm(foot_w.frame().x), foot_w.len() * 0.3 * fac);
        self.shift_bone(&heel_in, off);
        self.recopy(&heel_mid, &heel_out);
        self.shift_bone(&heel_out, vscale(off, -1.0));

        // 15-17. Toe end chain and the Foot_01 control.
        let toe_w = self.get(&toe);
        let toes_end = format!("ToeEnd{}", s);
        {
            let tv = toe_w.vec();
            self.add_bone(
                &toes_end,
                "MCH",
                Some(&heel_mid),
                vadd(toe_w.head, tv),
                vadd(toe_w.tail, tv),
                toe_w.roll,
            );
        }
        let toes_end_01 = format!("ToeEnd_01{}", s);
        {
            let w = self.get(&toes_end);
            let tail = vadd(w.head, vscale(w.vec(), 0.5));
            self.add_bone(&toes_end_01, "MCH", Some(&toes_end), w.head, tail, w.roll);
        }
        let c_foot_01 = format!("Ctrl_Foot_01{}", s);
        {
            let fv = foot_w.vec();
            self.add_bone(
                &c_foot_01,
                "CTRL",
                Some(&toes_end),
                vadd(foot_w.head, fv),
                vadd(foot_w.tail, fv),
                foot_w.roll,
            );
        }

        // 18. IK target parent.
        self.set_parent(&foot_ik_target, &c_foot_01);

        // 19. Foot_01 pole.
        let foot_01_pole = format!("Foot_01_Pole{}", s);
        {
            let w = self.get(&c_foot_01);
            let step = vscale(w.frame().z, 0.05 * w.len() * 40.0);
            let head = vadd(w.head, step);
            let tail = vadd(head, step);
            self.add_bone(
                &foot_01_pole,
                "MCH",
                Some(&c_foot_01),
                head,
                tail,
                std::f64::consts::PI,
            );
        }

        // 20-24. Toe controls and mechanism chain.
        let c_toe_ik = self.copy_bone(&toe, &format!("Ctrl_Toe_IK{}", s), "CTRL", Some(&toes_end));
        let toe_track = self.copy_bone(&toe, &format!("ToeTrack{}", s), "MCH", Some(&foot_ik));
        let toe_01_ik = format!("Toe01_IK{}", s);
        {
            let w = self.get(&toe);
            let tail = vadd(w.head, vscale(w.vec(), 0.5));
            self.add_bone(&toe_01_ik, "MCH", Some(&toe_track), w.head, tail, w.roll);
        }
        let toe_02 = format!("Toe02{}", s);
        {
            let w = self.get(&toe);
            let head = vadd(w.head, vscale(w.vec(), 0.5));
            self.add_bone(&toe_02, "MCH", Some(&toe_01_ik), head, w.tail, w.roll);
        }
        let c_toe_fk = self.copy_bone(&toe, &format!("Ctrl_Toe_FK{}", s), "CTRL", Some(&foot_fk));

        // 25. Foot-roll cursor.
        let cursor = format!("Ctrl_FootRoll_Cursor{}", s);
        {
            let w = self.get(&c_foot_ik);
            let v = w.vec();
            self.add_bone(
                &cursor,
                "CTRL",
                Some(&c_foot_ik),
                vsub(w.head, vscale(v, 1.2)),
                vsub(w.tail, vscale(v, 1.2)),
                w.roll,
            );
        }

        // 26. Pole control.
        let c_pole_ik = format!("Ctrl_LegPole_IK{}", s);
        let pole_angle;
        {
            let ti = self.get(&thigh_ik);
            let ci = self.get(&calf_ik);
            let plane_normal = vsub(ti.head, ci.tail);
            let prepole = vsub(ci.head, midpoint);
            let mut pos = vadd(ci.head, vnorm(prepole));
            pos = project_point(pos, ci.head, plane_normal);
            let dist = vlen(vsub(ci.head, thigh_w.head)) * 1.7;
            pos = vadd(ci.head, vscale(vnorm(vsub(pos, ci.head)), dist));
            let tail = vadd(pos, [0.0, 0.0, 0.165 * ti.len() * 2.0]);
            self.add_bone(&c_pole_ik, "CTRL", None, pos, tail, 0.0);
            // get_pole_angle(UpLeg_IK, Leg_IK, pole head)
            let pole_normal = vcross(vsub(ci.tail, ti.head), vsub(pos, ti.head));
            let projected = vcross(pole_normal, vsub(ti.tail, ti.head));
            pole_angle = signed_angle(ti.frame().x, projected, ti.vec());
        }

        // -- Pose phase ------------------------------------------------
        self.constraint(Constraint {
            bone: calf_ik.clone(),
            name: "IK".to_string(),
            kind: "IK".to_string(),
            subtarget: Some(foot_ik_target.clone()),
            pole_subtarget: Some(c_pole_ik.clone()),
            pole_angle: Some(pole_angle),
            chain_count: Some(2),
            use_tail: Some(true),
            use_stretch: Some(false),
            influence: Some(1.0),
            ..Default::default()
        });
        self.set_locks(&calf_ik, None, None, None, Some([false, true, true]));

        self.constraint(Constraint {
            bone: foot_ik.clone(),
            name: "Copy Location".to_string(),
            kind: "COPY_LOCATION".to_string(),
            subtarget: Some(calf_ik.clone()),
            head_tail: Some(1.0),
            influence: Some(1.0),
            ..Default::default()
        });
        self.constraint(Constraint {
            bone: foot_ik.clone(),
            name: "TrackTo".to_string(),
            kind: "TRACK_TO".to_string(),
            subtarget: Some(c_foot_01.clone()),
            head_tail: Some(0.0),
            track_axis: Some("TRACK_Y".to_string()),
            up_axis: Some("UP_Z".to_string()),
            use_target_z: Some(true),
            influence: Some(1.0),
            ..Default::default()
        });
        self.constraint(Constraint {
            bone: foot_ik.clone(),
            name: "Locked Track".to_string(),
            kind: "LOCKED_TRACK".to_string(),
            subtarget: Some(foot_01_pole.clone()),
            head_tail: Some(0.0),
            track_axis: Some("TRACK_Z".to_string()),
            lock_axis: Some("LOCK_Y".to_string()),
            influence: Some(1.0),
            ..Default::default()
        });
        self.constraint(Constraint {
            bone: foot_ik.clone(),
            name: "Copy Scale".to_string(),
            kind: "COPY_SCALE".to_string(),
            subtarget: Some(c_foot_ik.clone()),
            influence: Some(1.0),
            ..Default::default()
        });
        self.child_of(&c_foot_ik, "Ctrl_Master");
        self.child_of(&c_pole_ik, &c_foot_ik);

        // ToeEnd roll channel.
        {
            let l = self.get(&toes_end).len() * 8.0;
            self.transform_cns(
                &toes_end,
                &cursor,
                [0.0, 0.0, 0.5 * l],
                [0.0, 0.0, -0.5 * l],
                (Some("Z"), None, Some("X")),
                [-2.61, 0.0, 0.0],
                [2.61, 0.0, 0.0],
                true,
            );
            self.limit_rotation(
                &toes_end,
                [true, false, false],
                [-2.0 * std::f64::consts::PI, 0.0, 0.0],
                [0.0, 0.0, 0.0],
            );
        }
        // Toe mechanism follows.
        self.constraint(Constraint {
            bone: toe_01_ik.clone(),
            name: "Copy Transforms".to_string(),
            kind: "COPY_TRANSFORMS".to_string(),
            subtarget: Some(c_toe_ik.clone()),
            influence: Some(1.0),
            target_space: Some("WORLD".to_string()),
            owner_space: Some("WORLD".to_string()),
            mix_mode: Some("REPLACE".to_string()),
            ..Default::default()
        });
        self.constraint(Constraint {
            bone: toe_02.clone(),
            name: "Copy CopyRotation".to_string(),
            kind: "COPY_ROTATION".to_string(),
            subtarget: Some(c_toe_ik.clone()),
            influence: Some(1.0),
            target_space: Some("WORLD".to_string()),
            owner_space: Some("WORLD".to_string()),
            mix_mode: Some("REPLACE".to_string()),
            ..Default::default()
        });
        self.constraint(Constraint {
            bone: toe_track.clone(),
            name: "TrackTo".to_string(),
            kind: "TRACK_TO".to_string(),
            subtarget: Some(toes_end_01.clone()),
            head_tail: Some(0.0),
            track_axis: Some("TRACK_Y".to_string()),
            up_axis: Some("UP_Z".to_string()),
            use_target_z: Some(true),
            influence: Some(1.0),
            ..Default::default()
        });

        // Heel roll channels.
        let d100 = 100.0_f64.to_radians();
        {
            let l = self.get(&heel_mid).len() * 8.0;
            self.transform_cns(
                &heel_mid,
                &cursor,
                [0.0, 0.0, -0.25 * l],
                [0.0, 0.0, 0.25 * l],
                (Some("Z"), Some("X"), Some("Y")),
                [d100, 0.0, 0.0],
                [-d100, 0.0, 0.0],
                false,
            );
            self.limit_rotation(
                &heel_mid,
                [true, false, false],
                [0.0, 0.0, 0.0],
                [360.0_f64.to_radians(), 0.0, 0.0],
            );
        }
        for (bone, is_in) in [(&heel_in, true), (&heel_out, false)] {
            let l = self.get(bone).len() * 8.0;
            self.transform_cns(
                bone,
                &cursor,
                [-0.25 * l, 0.0, 0.0],
                [0.25 * l, 0.0, 0.0],
                (Some("Z"), Some("X"), Some("Y")),
                [0.0, -d100, 0.0],
                [0.0, d100, 0.0],
                false,
            );
            let (mn, mx) = match (side, is_in) {
                ("Left", true) => (0.0, 90.0_f64.to_radians()),
                ("Right", true) => (-90.0_f64.to_radians(), 0.0),
                ("Left", false) => (-90.0_f64.to_radians(), 0.0),
                _ => (0.0, 90.0_f64.to_radians()),
            };
            self.limit_rotation(bone, [false, true, false], [0.0, mn, 0.0], [0.0, mx, 0.0]);
        }

        // Switch property + deform follows.
        self.switch_prop(&c_foot_ik, ik_legs);
        self.follow_pair(
            &thigh,
            &thigh_ik,
            &c_thigh_fk,
            "FK_follow",
            "COPY_TRANSFORMS",
            &c_foot_ik,
        );
        self.follow_pair(
            &calf,
            &calf_ik,
            &c_calf_fk,
            "FK_follow",
            "COPY_TRANSFORMS",
            &c_foot_ik,
        );
        self.follow_pair(
            &foot,
            &foot_ik,
            &foot_fk,
            "FK_follow",
            "COPY_TRANSFORMS",
            &c_foot_ik,
        );
        // Toe split follows.
        self.constraint(Constraint {
            bone: toe.clone(),
            name: "IK_Rot_follow".to_string(),
            kind: "COPY_ROTATION".to_string(),
            subtarget: Some(c_toe_ik.clone()),
            influence: Some(1.0),
            ..Default::default()
        });
        self.constraint(Constraint {
            bone: toe.clone(),
            name: "IK_Scale_follow".to_string(),
            kind: "COPY_SCALE".to_string(),
            subtarget: Some(c_toe_ik.clone()),
            influence: Some(1.0),
            ..Default::default()
        });
        self.constraint(Constraint {
            bone: toe.clone(),
            name: "FK_Rot_follow".to_string(),
            kind: "COPY_ROTATION".to_string(),
            subtarget: Some(c_toe_fk.clone()),
            influence: Some(1.0),
            ..Default::default()
        });
        self.influence_driver(&toe, "FK_Rot_follow", &c_foot_ik);
        self.constraint(Constraint {
            bone: toe.clone(),
            name: "FK_Scale_follow".to_string(),
            kind: "COPY_SCALE".to_string(),
            subtarget: Some(c_toe_fk.clone()),
            influence: Some(1.0),
            ..Default::default()
        });
        self.influence_driver(&toe, "FK_Scale_follow", &c_foot_ik);

        // Locks.
        self.set_locks(
            &cursor,
            Some([false, true, false]),
            Some([true; 3]),
            Some([true; 3]),
            None,
        );
        self.set_locks(
            &c_foot_01,
            Some([true; 3]),
            Some([false, true, true]),
            Some([true; 3]),
            None,
        );
        self.set_locks(&c_foot_fk, Some([true; 3]), None, None, None);
        self.set_locks(&c_pole_ik, None, Some([true; 3]), Some([true; 3]), None);
        self.set_locks(&c_thigh_fk, Some([true; 3]), None, None, None);
        self.set_locks(&c_calf_fk, Some([true; 3]), None, None, None);

        // Shapes, colours, rotation modes.
        let group = format!("body_{}", side.to_lowercase());
        self.finish_ctrl(&c_thigh_fk, Some("cs_thigh_fk"), &group);
        self.finish_ctrl(&c_calf_fk, Some("cs_calf_fk"), &group);
        self.finish_ctrl(&c_foot_ik, Some("cs_foot"), &group);
        self.finish_ctrl(&c_foot_fk, Some("cs_foot"), &group);
        self.finish_ctrl(&c_pole_ik, Some("cs_sphere_012"), &group);
        self.finish_ctrl(&cursor, Some("cs_foot_roll"), &group);
        self.finish_ctrl(&c_foot_01, Some("cs_foot_01"), &group);
        self.finish_ctrl(&c_toe_fk, Some("cs_toe"), &group);
        self.finish_ctrl(&c_toe_ik, Some("cs_toe"), &group);

        // Shape-visibility drivers.
        self.shape_drivers(
            &[c_foot_ik.clone(), c_foot_01, c_toe_ik, cursor, c_pole_ik],
            &[c_foot_fk, c_thigh_fk, c_calf_fk, c_toe_fk],
            &c_foot_ik,
        );
    }
    // -- Arm --------------------------------------------------------

    fn add_arm(&mut self, side: &str, ik_arms: bool) {
        let s = format!("_{}", side);
        let (shoulder, arm, forearm, hand) = match (
            self.def(&format!("{}Shoulder", side)),
            self.def(&format!("{}Arm", side)),
            self.def(&format!("{}ForeArm", side)),
            self.def(&format!("{}Hand", side)),
        ) {
            (Some(a), Some(b), Some(c), Some(d)) => (a, b, c, d),
            _ => return,
        };

        // 1. Finger controls first.
        let mut finger_pairs: Vec<(String, String)> = Vec::new();
        let mut finger_defs: Vec<Option<String>> = Vec::new();
        let mut leaf_defs: Vec<Option<String>> = Vec::new();
        for fname in ["Thumb", "Index", "Middle", "Ring", "Pinky"] {
            for i in 1..=3 {
                let def_name = self.def(&format!("{}Hand{}{}", side, fname, i));
                if let Some(def_name) = def_name {
                    let ctrl = format!("Ctrl_{}{}{}", fname, i, s);
                    let parent = if i == 1 {
                        hand.clone()
                    } else {
                        format!("Ctrl_{}{}{}", fname, i - 1, s)
                    };
                    self.copy_bone(&def_name, &ctrl, "CTRL", Some(&parent));
                    finger_pairs.push((def_name.clone(), ctrl));
                    finger_defs.push(Some(def_name));
                }
            }
            leaf_defs.push(self.def(&format!("{}Hand{}4", side, fname)));
        }
        let mut assign: Vec<Option<String>> = vec![
            Some(shoulder.clone()),
            Some(arm.clone()),
            Some(forearm.clone()),
            Some(hand.clone()),
        ];
        assign.extend(finger_defs);
        assign.extend(leaf_defs);
        self.def_assign(&assign);

        // 2. Shoulder control.
        let c_shoulder = self.copy_bone(
            &shoulder,
            &format!("Ctrl_Shoulder{}", s),
            "CTRL",
            Some("Ctrl_Spine2"),
        );

        // 3. IK upper arm.
        let arm_ik = format!("Arm_IK{}", s);
        self.copy_bone(&arm, &arm_ik, "MCH", None);

        // 4. Straight-arm correction on the deform forearm.
        {
            let aw = self.get(&arm);
            let mut fw = self.get(&forearm);
            let hw = self.get(&hand);
            let arm_angle = |a: &WB, f: &WB, h: &WB| {
                angle_between(vsub(f.head, a.head), vsub(h.head, f.head)).to_degrees()
            };
            let mut ang = arm_angle(&aw, &fw, &hw);
            let mut i = 0;
            while ang < 0.1 && i < 10000 {
                let mut dir = vnorm(vscale(vadd(aw.frame().x, fw.frame().x), 0.5));
                if side == "Right" {
                    dir = vscale(dir, -1.0);
                }
                let step = vscale(dir, fw.len() * 0.0001);
                fw.head = vadd(fw.head, step);
                ang = arm_angle(&aw, &fw, &hw);
                i += 1;
            }
            if i > 0 {
                if let Some(entry) = self.bones.get_mut(&forearm) {
                    entry.head = fw.head;
                }
                self.out.deform_adjustments.push(Adjustment {
                    bone: forearm.clone(),
                    head: fw.head,
                });
            }
        }

        // 5-6. Elbow alignment; IK arm parented to the shoulder control.
        let arm_w = self.get(&arm);
        let fore_w = self.get(&forearm);
        let arm_axis = vsub(fore_w.tail, arm_w.head);
        let midpoint = vscale(vadd(arm_w.head, fore_w.tail), 0.5);
        let cur = project_vector(vsub(fore_w.head, midpoint), arm_axis);
        let target = project_vector([0.0, 1.0, 0.0], arm_axis);
        let ang = signed_angle(cur, target, arm_axis);
        let elbow = rotate_point(fore_w.head, -ang, midpoint, arm_axis);
        self.set_tail(&arm_ik, elbow);
        self.set_parent(&arm_ik, &c_shoulder);

        // 7. FK upper-arm control.
        let c_arm_fk = self.copy_bone(
            &arm_ik,
            &format!("Ctrl_Arm_FK{}", s),
            "CTRL",
            Some("Ctrl_Spine2"),
        );

        // 8. IK forearm.
        let forearm_ik = format!("ForeArm_IK{}", s);
        self.copy_bone(&forearm, &forearm_ik, "MCH", Some(&arm_ik));
        self.set_head(&forearm_ik, elbow);
        self.set_tail(&forearm_ik, self.get(&hand).head);

        // 9. Roll alignment, FK refresh, Right-side half-turn.
        let to_mid = vsub(self.get(&forearm_ik).head, midpoint);
        self.align_x(&forearm_ik, to_mid);
        let fore_x = self.get(&forearm_ik).frame().x;
        self.align_x(&arm_ik, fore_x);
        self.recopy(&arm_ik, &c_arm_fk);
        if side == "Right" {
            self.add_roll(&forearm_ik, std::f64::consts::PI);
            self.add_roll(&arm_ik, std::f64::consts::PI);
            self.add_roll(&c_arm_fk, std::f64::consts::PI);
        }

        // 10. FK forearm control.
        let c_forearm_fk = self.copy_bone(
            &forearm_ik,
            &format!("Ctrl_ForeArm_FK{}", s),
            "CTRL",
            Some(&c_arm_fk),
        );

        // 11. Pole control.
        let c_pole_ik = format!("Ctrl_ArmPole_IK{}", s);
        {
            let ai = self.get(&arm_ik);
            let fi = self.get(&forearm_ik);
            let midpoint2 = vscale(vadd(ai.head, fi.tail), 0.5);
            let plane_normal = vsub(ai.head, fi.tail);
            let prepole = vsub(fi.head, midpoint2);
            let mut pos = vadd(fi.head, vnorm(prepole));
            pos = project_point(pos, fi.head, plane_normal);
            let dist = vlen(vsub(fi.head, arm_w.head)) * 1.0;
            pos = vadd(fi.head, vscale(vnorm(vsub(pos, fi.head)), dist));
            let tail = vadd(pos, [0.0, 0.0, 0.165 * ai.len() * 4.0]);
            self.add_bone(&c_pole_ik, "CTRL", None, pos, tail, 0.0);
        }

        // 12-13. Hand controls.
        let c_hand_ik = self.copy_bone(&hand, &format!("Ctrl_Hand_IK{}", s), "CTRL", None);
        let c_hand_fk = self.copy_bone(
            &hand,
            &format!("Ctrl_Hand_FK{}", s),
            "CTRL",
            Some(&c_forearm_fk),
        );

        // -- Pose phase ------------------------------------------------
        self.constraint(Constraint {
            bone: c_arm_fk.clone(),
            name: "Copy Location".to_string(),
            kind: "COPY_LOCATION".to_string(),
            subtarget: Some(c_shoulder.clone()),
            head_tail: Some(1.0),
            influence: Some(1.0),
            ..Default::default()
        });
        self.constraint(Constraint {
            bone: forearm_ik.clone(),
            name: "IK".to_string(),
            kind: "IK".to_string(),
            subtarget: Some(c_hand_ik.clone()),
            pole_subtarget: Some(c_pole_ik.clone()),
            pole_angle: Some(if side == "Right" {
                std::f64::consts::PI
            } else {
                0.0
            }),
            chain_count: Some(2),
            use_tail: Some(true),
            use_stretch: Some(false),
            influence: Some(1.0),
            ..Default::default()
        });
        self.set_locks(&forearm_ik, None, None, None, Some([true, true, false]));
        self.child_of(&c_pole_ik, "Ctrl_Hips");
        self.child_of(&c_hand_ik, "Ctrl_Master");
        for (def_name, ctrl) in &finger_pairs {
            self.copy_transforms(def_name, "Copy Transforms", ctrl);
        }
        self.copy_transforms(&shoulder, "Copy Transforms", &c_shoulder);

        self.switch_prop(&c_hand_ik, ik_arms);
        self.follow_pair(
            &arm,
            &arm_ik,
            &c_arm_fk,
            "FK_Follow",
            "COPY_TRANSFORMS",
            &c_hand_ik,
        );
        self.follow_pair(
            &forearm,
            &forearm_ik,
            &c_forearm_fk,
            "FK_Follow",
            "COPY_TRANSFORMS",
            &c_hand_ik,
        );
        self.follow_pair(
            &hand,
            &c_hand_ik,
            &c_hand_fk,
            "FK_Follow",
            "COPY_ROTATION",
            &c_hand_ik,
        );

        self.set_locks(&c_forearm_fk, Some([true; 3]), None, None, None);
        self.set_locks(&c_hand_fk, Some([true; 3]), None, None, None);

        let group = format!("body_{}", side.to_lowercase());
        self.finish_ctrl(
            &c_shoulder,
            Some(&format!("cs_shoulder_{}", side.to_lowercase())),
            &group,
        );
        self.finish_ctrl(&c_arm_fk, Some("cs_arm_fk"), &group);
        self.finish_ctrl(&c_forearm_fk, Some("cs_forearm_fk"), &group);
        self.finish_ctrl(&c_pole_ik, Some("cs_sphere_012"), &group);
        self.finish_ctrl(&c_hand_fk, Some("cs_hand"), &group);
        self.finish_ctrl(&c_hand_ik, Some("cs_hand"), &group);
        for (_, ctrl) in &finger_pairs {
            self.finish_ctrl(ctrl, Some("cs_circle_025"), &group);
        }

        self.shape_drivers(
            &[c_pole_ik, c_hand_ik.clone()],
            &[c_arm_fk, c_forearm_fk, c_hand_fk],
            &c_hand_ik,
        );
    }
}

/// Detect the Mixamo prefix from the dumped bone names: the part up
/// to and including ':' of the first `mixamorig...` name.
fn detect_prefix(dump: &SkeletonDump) -> String {
    for bone in &dump.bones {
        if bone.name.starts_with("mixamorig") {
            if let Some(idx) = bone.name.find(':') {
                return bone.name[..=idx].to_string();
            }
        }
    }
    String::new()
}

/// Build the control-rig description for a dumped deform skeleton.
/// Region order follows the mechanism: master, spine, head, arm
/// Left, arm Right, leg Left, leg Right; a region whose required
/// deform bones are missing is skipped.
pub fn build_rig(dump: &SkeletonDump, opts: BuildOptions) -> RigDescription {
    let prefix = detect_prefix(dump);
    let mut bones = BTreeMap::new();
    for bone in &dump.bones {
        bones.insert(
            bone.name.clone(),
            WB {
                head: bone.head,
                tail: bone.tail,
                roll: bone.roll,
            },
        );
    }
    let mut builder = Builder {
        prefix: prefix.clone(),
        height: dump.armature_height,
        bones,
        out: RigDescription {
            prefix,
            armature_height: dump.armature_height,
            bones: Vec::new(),
            constraints: Vec::new(),
            properties: Vec::new(),
            drivers: Vec::new(),
            def_assignments: Vec::new(),
            deform_adjustments: Vec::new(),
            control_rig_tag: true,
        },
    };
    builder.add_master();
    builder.add_spine();
    builder.add_head();
    builder.add_arm("Left", opts.ik_arms);
    builder.add_arm("Right", opts.ik_arms);
    builder.add_leg("Left", opts.ik_legs);
    builder.add_leg("Right", opts.ik_legs);
    builder.out
}

/// Structural verification of a rig description against its source
/// dump: referential integrity, shape-library membership, collection
/// names. Returns the list of problems (empty = clean).
pub fn verify_rig(rig: &RigDescription, dump: &SkeletonDump) -> Vec<String> {
    let mut problems = Vec::new();
    let mut names: std::collections::BTreeSet<&str> =
        dump.bones.iter().map(|b| b.name.as_str()).collect();
    for bone in &rig.bones {
        if !names.insert(bone.name.as_str()) {
            problems.push(format!("duplicate bone name {}", bone.name));
        }
        if bone.collection != "CTRL" && bone.collection != "MCH" {
            problems.push(format!(
                "bone {} has unknown collection {}",
                bone.name, bone.collection
            ));
        }
        if let Some(shape) = &bone.shape {
            if !CS_SHAPES.contains(&shape.as_str()) {
                problems.push(format!("bone {} names unknown shape {}", bone.name, shape));
            }
        }
    }
    let known = |n: &str| names.contains(n);
    for bone in &rig.bones {
        if let Some(parent) = &bone.parent {
            if !known(parent) {
                problems.push(format!("bone {} has unknown parent {}", bone.name, parent));
            }
        }
    }
    for c in &rig.constraints {
        if !known(&c.bone) {
            problems.push(format!("constraint {} on unknown bone {}", c.name, c.bone));
        }
        if let Some(t) = &c.subtarget {
            if !known(t) {
                problems.push(format!("constraint {} targets unknown bone {}", c.name, t));
            }
        }
        if let Some(t) = &c.pole_subtarget {
            if !known(t) {
                problems.push(format!(
                    "constraint {} pole-targets unknown bone {}",
                    c.name, t
                ));
            }
        }
    }
    for name in &rig.def_assignments {
        if !dump.bones.iter().any(|b| &b.name == name) {
            problems.push(format!("DEF assignment names non-input bone {}", name));
        }
    }
    for prop in &rig.properties {
        if let Some(bone) = &prop.bone {
            if !rig.bones.iter().any(|b| &b.name == bone) {
                problems.push(format!(
                    "property {} on non-created bone {}",
                    prop.name, bone
                ));
            }
        }
    }
    problems
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bone(name: &str, parent: Option<&str>, head: [f64; 3], tail: [f64; 3]) -> DumpBone {
        DumpBone {
            name: format!("mixamorig:{}", name),
            parent: parent.map(|p| format!("mixamorig:{}", p)),
            head,
            tail,
            roll: 0.0,
            use_deform: true,
            use_connect: false,
        }
    }

    /// A complete synthetic Mixamo-convention skeleton.
    fn synthetic_dump() -> SkeletonDump {
        let mut bones = vec![
            bone("Hips", None, [0.0, 0.0, 1.00], [0.0, 0.0, 1.10]),
            bone("Spine", Some("Hips"), [0.0, 0.0, 1.10], [0.0, 0.0, 1.20]),
            bone("Spine1", Some("Spine"), [0.0, 0.0, 1.20], [0.0, 0.0, 1.30]),
            bone("Spine2", Some("Spine1"), [0.0, 0.0, 1.30], [0.0, 0.0, 1.42]),
            bone("Neck", Some("Spine2"), [0.0, 0.0, 1.42], [0.0, 0.0, 1.50]),
            bone("Head", Some("Neck"), [0.0, 0.0, 1.50], [0.0, 0.0, 1.64]),
            bone(
                "HeadTop_End",
                Some("Head"),
                [0.0, 0.0, 1.64],
                [0.0, 0.0, 1.74],
            ),
        ];
        for (sign, side) in [(1.0_f64, "Left"), (-1.0, "Right")] {
            let p = |x: f64, y: f64, z: f64| [sign * x, y, z];
            bones.push(bone(
                &format!("{}Shoulder", side),
                Some("Spine2"),
                p(0.03, 0.0, 1.42),
                p(0.10, 0.0, 1.44),
            ));
            bones.push(bone(
                &format!("{}Arm", side),
                Some(&format!("{}Shoulder", side)),
                p(0.10, 0.0, 1.44),
                p(0.34, 0.0, 1.42),
            ));
            bones.push(bone(
                &format!("{}ForeArm", side),
                Some(&format!("{}Arm", side)),
                p(0.34, 0.0, 1.42),
                p(0.56, 0.03, 1.40),
            ));
            bones.push(bone(
                &format!("{}Hand", side),
                Some(&format!("{}ForeArm", side)),
                p(0.56, 0.03, 1.40),
                p(0.65, 0.03, 1.40),
            ));
            for (fi, fname) in ["Thumb", "Index", "Middle", "Ring", "Pinky"]
                .iter()
                .enumerate()
            {
                let y = 0.03 + (fi as f64 - 2.0) * 0.018;
                let mut x = 0.65;
                for i in 1..=4 {
                    bones.push(bone(
                        &format!("{}Hand{}{}", side, fname, i),
                        Some(&format!("{}Hand", side)),
                        p(x, y, 1.40),
                        p(x + 0.02, y, 1.40),
                    ));
                    x += 0.02;
                }
            }
            bones.push(bone(
                &format!("{}UpLeg", side),
                Some("Hips"),
                p(0.09, 0.0, 1.02),
                p(0.10, 0.0, 0.55),
            ));
            bones.push(bone(
                &format!("{}Leg", side),
                Some(&format!("{}UpLeg", side)),
                p(0.10, 0.0, 0.55),
                p(0.10, 0.02, 0.10),
            ));
            bones.push(bone(
                &format!("{}Foot", side),
                Some(&format!("{}Leg", side)),
                p(0.10, 0.02, 0.10),
                p(0.10, 0.16, 0.03),
            ));
            bones.push(bone(
                &format!("{}ToeBase", side),
                Some(&format!("{}Foot", side)),
                p(0.10, 0.16, 0.03),
                p(0.10, 0.24, 0.02),
            ));
            bones.push(bone(
                &format!("{}Toe_End", side),
                Some(&format!("{}ToeBase", side)),
                p(0.10, 0.24, 0.02),
                p(0.10, 0.28, 0.02),
            ));
        }
        SkeletonDump {
            source: "synthetic".to_string(),
            armature_height: 1.74,
            bones,
        }
    }

    fn find<'a>(rig: &'a RigDescription, name: &str) -> &'a OutBone {
        rig.bones
            .iter()
            .find(|b| b.name == name)
            .expect("bone exists")
    }

    #[test]
    fn frame_roll_round_trip() {
        let cases = [
            ([0.0, 0.0, 0.0], [0.0, 1.0, 0.0], 0.0),
            ([0.0, 0.0, 0.0], [0.3, -0.8, 0.52], 0.7),
            ([1.0, 2.0, 3.0], [1.1, 2.0, 2.0], -2.1),
            ([0.0, 0.0, 0.0], [0.0, 0.0, 1.0], 0.01),
            ([0.0, 0.0, 0.0], [0.0, -1.0, 0.0], 1.3),
        ];
        for (head, tail, roll) in cases {
            let f = frame_from(head, tail, roll);
            // Frame is right-handed orthonormal.
            assert!(vlen(vsub(vcross(f.x, f.y), f.z)) < 1e-9);
            assert!((vlen(f.x) - 1.0).abs() < 1e-9);
            let back = roll_from_frame(f.y, f.x);
            let mut d = (back - roll).abs();
            if d > std::f64::consts::PI {
                d = 2.0 * std::f64::consts::PI - d;
            }
            assert!(d < 1e-9, "roll {} vs {}", roll, back);
        }
    }

    #[test]
    fn signed_angle_rule() {
        // Cross product parallel to the normal (angle 0 < 1) negates.
        let a = signed_angle([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]);
        assert!((a + std::f64::consts::FRAC_PI_2).abs() < 1e-12);
        // Cross product anti-parallel to the normal keeps the sign.
        let a = signed_angle([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, -1.0]);
        assert!((a - std::f64::consts::FRAC_PI_2).abs() < 1e-12);
        // Parallel vectors give zero.
        assert_eq!(
            signed_angle([1.0, 0.0, 0.0], [2.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
            0.0
        );
    }

    #[test]
    fn full_skeleton_build() {
        let dump = synthetic_dump();
        let rig = build_rig(&dump, BuildOptions::default());
        assert_eq!(rig.prefix, "mixamorig:");
        // 1 master + 6 spine + 2 head + 2*23 arm + 2*24 leg.
        assert_eq!(rig.bones.len(), 103, "created bone count");
        assert_eq!(rig.constraints.len(), 114, "constraint count");
        assert_eq!(rig.drivers.len(), 100, "driver count");
        assert_eq!(rig.def_assignments.len(), 65, "DEF assignment count");
        assert!(
            rig.deform_adjustments.is_empty(),
            "bent synthetic limbs need no correction"
        );
        assert_eq!(rig.properties.len(), 4);
        assert!(
            rig.properties
                .iter()
                .all(|p| p.value == 0.0 && p.name == "ik_fk_switch")
        );

        let master = find(&rig, "Ctrl_Master");
        assert_eq!(master.head, [0.0, 0.0, 0.0]);
        assert!((master.tail[2] - 0.05 * 1.74).abs() < 1e-12);
        assert_eq!(master.roll, 0.01);
        assert_eq!(master.shape.as_deref(), Some("cs_master"));

        let free = find(&rig, "Ctrl_Hips_Free");
        assert_eq!(free.head, [0.0, 0.0, 1.10]);
        assert_eq!(free.tail, [0.0, 0.0, 1.00]);

        // Deform Hips follows the helper, nothing else.
        let hips_c: Vec<_> = rig
            .constraints
            .iter()
            .filter(|c| c.bone == "mixamorig:Hips")
            .collect();
        assert_eq!(hips_c.len(), 1);
        assert_eq!(hips_c[0].subtarget.as_deref(), Some("Hips_Free_Helper"));

        // Leg IK constraint wiring.
        let ik = rig
            .constraints
            .iter()
            .find(|c| c.bone == "Leg_IK_Left" && c.kind == "IK")
            .expect("leg IK");
        assert_eq!(ik.chain_count, Some(2));
        assert_eq!(ik.subtarget.as_deref(), Some("Foot_IK_target_Left"));
        assert_eq!(ik.pole_subtarget.as_deref(), Some("Ctrl_LegPole_IK_Left"));

        // Pole distance factor 1.7 from the IK calf head.
        let pole = find(&rig, "Ctrl_LegPole_IK_Left");
        let calf_ik = find(&rig, "Leg_IK_Left");
        let d_pole = vlen(vsub(pole.head, calf_ik.head));
        let d_ref = vlen(vsub(calf_ik.head, [0.09, 0.0, 1.02]));
        assert!(
            (d_pole - 1.7 * d_ref).abs() < 1e-6,
            "pole {} vs {}",
            d_pole,
            1.7 * d_ref
        );

        // Heel offsets are opposed and 0.3 foot lengths along foot X.
        let hin = find(&rig, "FootHeelIn_Left");
        let hout = find(&rig, "FootHeelOut_Left");
        let mid = find(&rig, "FootHeelMid_Left");
        assert!((vlen(vsub(hin.head, mid.head)) - 0.3 * 0.0245_f64.sqrt()).abs() < 1e-6);
        let opposed = vadd(vsub(hin.head, mid.head), vsub(hout.head, mid.head));
        assert!(vlen(opposed) < 1e-9, "heel offsets oppose");

        // Structural verification is clean.
        let problems = verify_rig(&rig, &dump);
        assert!(problems.is_empty(), "verify: {:?}", problems);
    }

    #[test]
    fn missing_toe_skips_leg_only() {
        let mut dump = synthetic_dump();
        dump.bones.retain(|b| !b.name.contains("ToeBase"));
        let rig = build_rig(&dump, BuildOptions::default());
        assert!(rig.bones.iter().all(|b| !b.name.contains("Foot_IK")));
        // Arms and spine still built: 103 - 2*24 leg bones.
        assert_eq!(rig.bones.len(), 103 - 48);
    }

    #[test]
    fn fk_default_when_ik_disabled() {
        let dump = synthetic_dump();
        let rig = build_rig(
            &dump,
            BuildOptions {
                ik_arms: false,
                ik_legs: false,
            },
        );
        assert!(rig.properties.iter().all(|p| p.value == 1.0));
    }
}
