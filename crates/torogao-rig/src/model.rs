//! The parsed INP1 puppet record: an arena of nodes in file
//! (pre-order) order, parameters in file order, and decoded textures.
//!
//! Indices into `Puppet::nodes` are the crate's node handles; a
//! parent's index always precedes its children's, which the evaluator
//! relies on for its single-pass transform update.

use crate::math::{Vec2, Vec3};
use crate::texture::Texture;

/// A node's base transform offset, as authored in the record.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TransformOffset {
    /// Translation (x, y, z).
    pub translation: Vec3,
    /// Euler rotation in radians (x, y, z), XYZ order.
    pub rotation: Vec3,
    /// Scale (x, y).
    pub scale: Vec2,
    /// Whether the record asks for pixel snapping. Carried for census
    /// fidelity; the reference render route does not snap.
    pub pixel_snap: bool,
}

impl Default for TransformOffset {
    fn default() -> Self {
        Self {
            translation: Vec3::new(0.0, 0.0, 0.0),
            rotation: Vec3::new(0.0, 0.0, 0.0),
            scale: Vec2::new(1.0, 1.0),
            pixel_snap: false,
        }
    }
}

impl TransformOffset {
    /// The relative matrix `T * R * S`.
    pub fn to_matrix(self) -> crate::math::Mat4 {
        crate::math::Mat4::from_translation(self.translation)
            .mul_mat(crate::math::Mat4::from_euler_xyz(self.rotation))
            .mul_mat(crate::math::Mat4::from_scale_xy(self.scale))
    }
}

/// How a part's fragments blend into the canvas. Names match the
/// INP1 payload strings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlendMode {
    /// `(ONE, ONE_MINUS_SRC_ALPHA)`, add.
    Normal,
    /// `(DST_COLOR, ONE_MINUS_SRC_ALPHA)`, add.
    Multiply,
    /// `(DST_COLOR, ONE)`, add.
    ColorDodge,
    /// `(ONE, ONE)`, add.
    LinearDodge,
    /// `(ONE, ONE_MINUS_SRC_COLOR)`, add.
    Screen,
    /// `(DST_ALPHA, ONE_MINUS_SRC_ALPHA)`, add.
    ClipToLower,
    /// `(ONE_MINUS_DST_ALPHA, ONE_MINUS_SRC_ALPHA)`, subtract.
    SliceFromLower,
}

impl BlendMode {
    /// Parse a payload blend-mode string; unknown names return
    /// `None` and the importer falls back to `Normal`, matching the
    /// reference payload parser.
    pub fn from_name(name: &str) -> Option<BlendMode> {
        Some(match name {
            "Normal" => BlendMode::Normal,
            "Multiply" => BlendMode::Multiply,
            "ColorDodge" => BlendMode::ColorDodge,
            "LinearDodge" => BlendMode::LinearDodge,
            "Screen" => BlendMode::Screen,
            "ClipToLower" => BlendMode::ClipToLower,
            "SliceFromLower" => BlendMode::SliceFromLower,
            _ => return None,
        })
    }
}

/// Whether a mask source adds or removes coverage.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MaskMode {
    /// Source coverage sets the mask value to 1.
    Mask,
    /// Source coverage sets the mask value to 0.
    DodgeMask,
}

/// One mask entry on a drawable.
#[derive(Debug, Clone, Copy)]
pub struct Mask {
    /// Arena index of the source node.
    pub source: usize,
    /// Add or remove coverage.
    pub mode: MaskMode,
}

/// A triangle mesh: positions and UVs per vertex, indices in
/// triples.
#[derive(Debug, Clone, Default)]
pub struct Mesh {
    /// Vertex positions in the node's local space.
    pub verts: Vec<Vec2>,
    /// Per-vertex UVs.
    pub uvs: Vec<Vec2>,
    /// Triangle indices (length is a multiple of 3).
    pub indices: Vec<u32>,
    /// The authored mesh origin. Carried for census fidelity; the
    /// reference render route never subtracts it (its `offset`
    /// uniform is unset), so evaluation does not apply it either.
    pub origin: Vec2,
}

/// Drawable fields shared by parts and composites.
#[derive(Debug, Clone)]
pub struct Drawable {
    /// Blend mode for this drawable.
    pub blend_mode: BlendMode,
    /// Multiply tint (rgb).
    pub tint: [f32; 3],
    /// Screen tint (rgb).
    pub screen_tint: [f32; 3],
    /// Base opacity; parameter `opacity` bindings multiply it.
    pub opacity: f32,
    /// Mask entries, in record order.
    pub masks: Vec<Mask>,
    /// Alpha threshold for mask sources (default 0.5).
    pub mask_threshold: f32,
}

impl Default for Drawable {
    fn default() -> Self {
        Self {
            blend_mode: BlendMode::Normal,
            tint: [1.0, 1.0, 1.0],
            screen_tint: [0.0, 0.0, 0.0],
            opacity: 1.0,
            masks: Vec::new(),
            mask_threshold: 0.5,
        }
    }
}

/// A textured mesh node.
#[derive(Debug, Clone)]
pub struct Part {
    /// The mesh.
    pub mesh: Mesh,
    /// Drawable fields.
    pub drawable: Drawable,
    /// Texture slots [albedo, emissive, bump]: indices into
    /// `Puppet::textures`, or `None`. Only albedo feeds the measured
    /// frame; the other slots are carried for census fidelity.
    pub texture_slots: [Option<usize>; 3],
}

/// A composite node: its children render into an offscreen buffer
/// that is then drawn with the composite's own drawable fields.
#[derive(Debug, Clone)]
pub struct Composite {
    /// Drawable fields.
    pub drawable: Drawable,
}

/// How a physics node's output maps onto its parameter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhysicsMapMode {
    /// `(angle / pi, relative length)`.
    AngleLength,
    /// `(relative length, angle / pi)`.
    LengthAngle,
    /// Local direction times relative length, minus (0, 1), y negated.
    Xy,
    /// The XY mapping with components swapped.
    Yx,
}

/// A simple-physics node (pendulum family).
#[derive(Debug, Clone, Copy)]
pub struct PhysicsNode {
    /// Index of the parameter this node drives.
    pub param: usize,
    /// Spring pendulum when true, rigid pendulum when false.
    pub spring: bool,
    /// Output mapping.
    pub map_mode: PhysicsMapMode,
    /// Gravity scale for this node.
    pub gravity: f32,
    /// Pendulum length in model units.
    pub length: f32,
    /// Spring frequency in Hz (spring model only).
    pub frequency: f32,
    /// Angular damping coefficient.
    pub angle_damping: f32,
    /// Length damping coefficient (spring model only).
    pub length_damping: f32,
    /// Output scale, applied component-wise after mapping.
    pub output_scale: Vec2,
    /// When true, the anchor and output are in parent-local space.
    pub local_only: bool,
}

/// The payload of one arena node.
#[derive(Debug, Clone)]
pub enum NodeKind {
    /// A plain transform group (payload type `Node`).
    Group,
    /// Payload type `MeshGroup`: the reference route evaluates it as
    /// a plain group (its group mesh is not applied), and so does
    /// this evaluator; the census counts it separately.
    MeshGroup,
    /// A textured mesh (payload type `Part`).
    Part(Part),
    /// A composite (payload type `Composite`).
    Composite(Composite),
    /// A physics driver (payload type `SimplePhysics`).
    Physics(PhysicsNode),
}

/// One node of the puppet tree.
#[derive(Debug, Clone)]
pub struct Node {
    /// Record uuid.
    pub uuid: u32,
    /// Record name.
    pub name: String,
    /// Authored enabled flag. Carried for fidelity; the reference
    /// evaluation never consults it, and neither does this one.
    pub enabled: bool,
    /// Base z-sort; evaluation accumulates it down the tree.
    pub zsort: f32,
    /// Base transform offset.
    pub offset: TransformOffset,
    /// When true, this node's transform base is the root's absolute
    /// transform instead of its parent's.
    pub lock_to_root: bool,
    /// Parent arena index; `None` for the root.
    pub parent: Option<usize>,
    /// Child arena indices, in file order.
    pub children: Vec<usize>,
    /// Kind payload.
    pub kind: NodeKind,
}

impl Node {
    /// The drawable fields, for parts and composites.
    pub fn drawable(&self) -> Option<&Drawable> {
        match &self.kind {
            NodeKind::Part(part) => Some(&part.drawable),
            NodeKind::Composite(comp) => Some(&comp.drawable),
            _ => None,
        }
    }

    /// True for parts and composites.
    pub fn is_drawable(&self) -> bool {
        self.drawable().is_some()
    }
}

/// How a binding interpolates between grid points.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InterpolateMode {
    /// Bilinear interpolation.
    Linear,
    /// Nearest grid point (ties resolve to the lower point).
    Nearest,
}

/// Which node property a binding drives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BindingKind {
    /// `zSort` (scalar, added).
    ZSort,
    /// `transform.t` (vector, added).
    Translate,
    /// `transform.t.x` (scalar, added).
    TranslateX,
    /// `transform.t.y` (scalar, added).
    TranslateY,
    /// `transform.s` (vector, multiplied).
    Scale,
    /// `transform.s.x` (scalar, multiplied).
    ScaleX,
    /// `transform.s.y` (scalar, multiplied).
    ScaleY,
    /// `transform.r.x` (scalar, added).
    RotateX,
    /// `transform.r.y` (scalar, added).
    RotateY,
    /// `transform.r.z` (scalar, added).
    RotateZ,
    /// `deform` (per-vertex vector offsets, accumulated).
    Deform,
    /// `opacity` (scalar, multiplied into the drawable opacity).
    Opacity,
}

impl BindingKind {
    /// The payload `param_name` for this kind.
    pub fn from_param_name(name: &str) -> Option<BindingKind> {
        Some(match name {
            "zSort" => BindingKind::ZSort,
            "transform.t" => BindingKind::Translate,
            "transform.t.x" => BindingKind::TranslateX,
            "transform.t.y" => BindingKind::TranslateY,
            "transform.s" => BindingKind::Scale,
            "transform.s.x" => BindingKind::ScaleX,
            "transform.s.y" => BindingKind::ScaleY,
            "transform.r.x" => BindingKind::RotateX,
            "transform.r.y" => BindingKind::RotateY,
            "transform.r.z" => BindingKind::RotateZ,
            "deform" => BindingKind::Deform,
            "opacity" => BindingKind::Opacity,
            _ => return None,
        })
    }

    /// True when grid cells are 2D vectors (translate/scale/deform).
    pub fn is_vector(self) -> bool {
        matches!(
            self,
            BindingKind::Translate | BindingKind::Scale | BindingKind::Deform
        )
    }
}

/// A binding's value grid, indexed `[x_point][y_point]`.
#[derive(Debug, Clone)]
pub enum BindingValues {
    /// Scalar cells.
    Scalars(Vec<Vec<f32>>),
    /// Vector cells (translate / scale bindings).
    Vectors(Vec<Vec<Vec2>>),
    /// Deform cells: one offset per mesh vertex of the target part.
    Deforms(Vec<Vec<Vec<Vec2>>>),
}

/// One parameter-to-node binding.
#[derive(Debug, Clone)]
pub struct Binding {
    /// Target node arena index.
    pub node: usize,
    /// What the binding drives.
    pub kind: BindingKind,
    /// Interpolation between grid points.
    pub interpolate: InterpolateMode,
    /// The value grid.
    pub values: BindingValues,
    /// The record's `isSet` grid. The reference apply path never
    /// consults it; it is carried so a census can report it.
    pub is_set: Vec<Vec<bool>>,
}

/// One puppet parameter.
#[derive(Debug, Clone)]
pub struct Param {
    /// Record uuid.
    pub uuid: u32,
    /// Record name; drivers set parameters by this name.
    pub name: String,
    /// True when the parameter is 2D.
    pub is_vec2: bool,
    /// Range minimum (per component).
    pub min: Vec2,
    /// Range maximum (per component).
    pub max: Vec2,
    /// Rest value; every frame starts from it.
    pub defaults: Vec2,
    /// Normalized axis points per component: `axis_points[0]` for x,
    /// `axis_points[1]` for y. Values are in normalized [0, 1] space
    /// across [min, max] (the estate record convention, LRP-304).
    pub axis_points: [Vec<f32>; 2],
    /// Bindings, in file order.
    pub bindings: Vec<Binding>,
}

/// One model-declared swap group: an ordered set of mutually
/// exclusive member nodes of which exactly one is visible at a
/// time, selected by a scalar parameter. Declared by the estate
/// `EXT_SECT` extension (`ai.qompass.torogao.swap-groups`) and
/// resolved to arena indices at import; the evaluator enforces
/// the exactly-one-visible invariant, never the clip.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SwapGroup {
    /// Group name from the declaration (unique per model).
    pub name: String,
    /// Arena index of the selector parameter. Always scalar
    /// (vec2 selectors refuse at import).
    pub selector: usize,
    /// Member node arena indices in declaration order; `None`
    /// is the declared empty member — selecting it shows no
    /// member (presence-only parts, e.g. a tear piece).
    pub members: Vec<Option<usize>>,
}

/// One sprite binding: an atlas cell shown on a node, the cell
/// chosen by a parameter's x component. Declared by the estate
/// `EXT_SECT` extension (`ai.qompass.torogao.sprites`) and
/// resolved to arena indices at import. Semantics mirror the
/// lumen rig extract (consumer-coverage census class 5): the
/// selection rule and grid math live in `crate::sprite`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpriteBinding {
    /// Node arena index the sprite rides.
    pub node: usize,
    /// Atlas path as declared (a project-relative reference;
    /// the importer does not open it).
    pub atlas: String,
    /// Parameter arena index selecting the cell; its x
    /// component is the selector.
    pub cell_parameter: usize,
    /// Number of cells in the atlas, in `1..=4096`.
    pub cells: u32,
    /// Grid columns; divides `cells` exactly (checked at
    /// import, so cell rectangles are total at runtime).
    pub columns: u32,
}

/// One per-vertex bone influence for weighted skinning: the
/// bone node's arena index and its blend weight in [0, 1].
/// A vertex carries 1..=4 influences whose weights sum to 1
/// (within 1e-4, checked at import; never renormalized).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BoneWeight {
    /// Bone node arena index (an entry of `SkinDecl::bones`).
    pub bone: usize,
    /// Blend weight in [0, 1].
    pub weight: f32,
}

/// The skinning binding of one part: per-vertex influences,
/// parallel to the part's `mesh.verts`.
#[derive(Debug, Clone, PartialEq)]
pub struct PartSkin {
    /// Part node arena index.
    pub part: usize,
    /// Per-vertex influences, parallel to the part's mesh verts.
    pub influences: Vec<Vec<BoneWeight>>,
}

/// The model's weighted-skinning declaration, whole. Declared
/// by the estate `EXT_SECT` extension
/// (`ai.qompass.torogao.skinning`) and resolved to arena
/// indices at import. Bones are ordinary group nodes in the
/// existing tree — FK is the existing absolute-transform
/// accumulation and ride/IK are the existing constraints; there
/// is no parallel skeleton type. See `crate::skin` for the
/// evaluation contract.
#[derive(Debug, Clone, PartialEq)]
pub struct SkinDecl {
    /// Bone node arena indices, in declaration order.
    pub bones: Vec<usize>,
    /// Skinned parts, in declaration order.
    pub parts: Vec<PartSkin>,
}

impl SkinDecl {
    /// The skin binding for a part node, when the part is skinned.
    pub fn skin_for_part(&self, part: usize) -> Option<&PartSkin> {
        self.parts.iter().find(|p| p.part == part)
    }

    /// Declaration-order position of a bone node, when declared.
    pub fn bone_position(&self, bone: usize) -> Option<usize> {
        self.bones.iter().position(|&b| b == bone)
    }
}

/// One named part set: a complete, coordinated selection of
/// one member position per swap group its collection claims.
/// Member position indexes the group's `members` vec; selecting
/// the position of the declared empty member means the part is
/// absent (the tear-piece case).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartSet {
    /// Set name (unique within its collection), e.g. `face01`.
    pub name: String,
    /// `(swap group arena index, member position)` pairs, one
    /// per group the owning collection claims, in the order the
    /// declaration's `select` object listed them (sorted by
    /// group index at import for a canonical in-memory order).
    pub selections: Vec<(usize, usize)>,
}

/// A named collection of part sets over a fixed claim of swap
/// groups, selected as one thing by a scalar parameter. The
/// collection's selector value chooses the active set with the
/// same value-to-member semantics as a swap-group selector;
/// the active set then drives every group the collection
/// claims. Declared by the estate `EXT_SECT` extension
/// (`ai.qompass.torogao.part-sets`) and resolved to arena
/// indices at import. Every set selects every claimed group
/// (import refuses a partial set), so runtime semantics are
/// total.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartSetCollection {
    /// Collection name (unique per model), e.g. `face`.
    pub name: String,
    /// Arena index of the scalar selector parameter.
    pub selector: usize,
    /// The sets, in declaration order.
    pub sets: Vec<PartSet>,
}

/// What a two-bone IK chain reaches for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IkTarget {
    /// A vec2 parameter (arena index); its clamped value is the
    /// target position in model (absolute) space.
    Param(usize),
    /// Another node (arena index); its evaluated absolute origin
    /// is the target position.
    Node(usize),
}

/// A copy/ride constraint (G1a): the rider node adopts the
/// (possibly non-ancestor) source node's evaluated transform,
/// mixed per component. Declared by the estate `EXT_SECT`
/// extension (`ai.qompass.torogao.constraints`) and resolved to
/// arena indices at import.
#[derive(Debug, Clone, PartialEq)]
pub struct RideConstraint {
    /// Constraint name from the declaration (unique per model).
    pub name: String,
    /// The node whose transform is adjusted.
    pub node: usize,
    /// The node whose evaluated transform the rider follows.
    pub source: usize,
    /// Mix weights in [0, 1] for (translation, rotation, scale).
    /// A weight of 1 takes the source's component in full; the
    /// all-ones ride copies the source's absolute matrix bitwise.
    pub translate: f32,
    /// Rotation mix weight.
    pub rotate: f32,
    /// Scale mix weight.
    pub scale: f32,
}

/// A two-bone IK constraint (G1b): a declared chain (root joint,
/// its direct child the mid joint, the mid's direct child the
/// end effector) is re-posed by the analytic two-bone solution
/// so the effector reaches the target, bending to the authored
/// pole side. Closed-form only — no iteration, no state.
#[derive(Debug, Clone, PartialEq)]
pub struct IkConstraint {
    /// Constraint name from the declaration (unique per model).
    pub name: String,
    /// Chain root joint (arena index).
    pub root: usize,
    /// Mid joint (arena index; a direct child of `root`).
    pub mid: usize,
    /// End effector (arena index; a direct child of `mid`).
    pub end: usize,
    /// What the effector reaches for.
    pub target: IkTarget,
    /// Authored pole direction in model space (non-zero). The
    /// mid joint is placed on the side of the root→target line
    /// this direction indicates; when the pole is parallel to
    /// the chain direction, the counterclockwise perpendicular
    /// is used.
    pub pole: Vec2,
}

/// One model-declared constraint, in declaration order. The
/// evaluator's constraint pass applies constraints in this
/// order after every transform update; each constraint reads
/// the absolute matrices left by the ones before it.
#[derive(Debug, Clone, PartialEq)]
pub enum Constraint {
    /// Copy/ride (G1a).
    Ride(RideConstraint),
    /// Two-bone IK (G1b).
    Ik(IkConstraint),
}

impl Constraint {
    /// The declaration's name.
    pub fn name(&self) -> &str {
        match self {
            Constraint::Ride(ride) => &ride.name,
            Constraint::Ik(ik) => &ik.name,
        }
    }
}

/// The body region a softbody region belongs to. Regions are
/// the softbody system's unit of authoring: each carries its own
/// parameter block, and gates measure per region. The vocabulary
/// is closed; unknown kinds refuse at import.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegionKind {
    /// Breast tissue chains.
    Breast,
    /// Buttock chains.
    Buttock,
    /// Thigh soft-tissue chains.
    Thigh,
    /// Belly chains.
    Belly,
    /// Upper-arm soft-tissue chains.
    UpperArm,
    /// Hair chains.
    Hair,
    /// Garment cloth chains (skirts, sashes, loose panels).
    Cloth,
    /// Anything else (tails, accessories, ears).
    Other,
}

impl RegionKind {
    /// Parse a declaration `kind` string.
    pub fn from_name(name: &str) -> Option<RegionKind> {
        Some(match name {
            "breast" => RegionKind::Breast,
            "buttock" => RegionKind::Buttock,
            "thigh" => RegionKind::Thigh,
            "belly" => RegionKind::Belly,
            "upper_arm" => RegionKind::UpperArm,
            "hair" => RegionKind::Hair,
            "cloth" => RegionKind::Cloth,
            "other" => RegionKind::Other,
            _ => return None,
        })
    }

    /// The declaration string for this kind.
    pub fn name(self) -> &'static str {
        match self {
            RegionKind::Breast => "breast",
            RegionKind::Buttock => "buttock",
            RegionKind::Thigh => "thigh",
            RegionKind::Belly => "belly",
            RegionKind::UpperArm => "upper_arm",
            RegionKind::Hair => "hair",
            RegionKind::Cloth => "cloth",
            RegionKind::Other => "other",
        }
    }

    /// The fleet default parameter block for this kind (the
    /// PLAN's §5 table: a synthesis of published preset contrasts
    /// and the canonical template's measured hair/cloth values;
    /// starting points for the Owner's eye, not physical claims).
    pub fn default_params(self) -> RegionParams {
        let mut p = RegionParams {
            stiffness: 1.2,
            drag: 0.5,
            gravity_power: 0.5,
            gravity_dir: Vec3::new(0.0, -1.0, 0.0),
            hit_radius: 0.025,
            limit_angle_deg: 30.0,
            inert: 0.2,
        };
        match self {
            RegionKind::Breast => {
                p.stiffness = 1.4;
                p.drag = 0.42;
                p.hit_radius = 0.03;
                p.limit_angle_deg = 32.0;
                p.inert = 0.15;
            }
            RegionKind::Buttock => {
                p.stiffness = 1.1;
                p.drag = 0.48;
                p.gravity_power = 0.55;
                p.hit_radius = 0.035;
                p.limit_angle_deg = 26.0;
                p.inert = 0.25;
            }
            RegionKind::Thigh => {
                p.stiffness = 1.8;
                p.drag = 0.55;
                p.gravity_power = 0.4;
                p.hit_radius = 0.03;
                p.limit_angle_deg = 18.0;
                p.inert = 0.35;
            }
            RegionKind::Belly => {
                p.stiffness = 0.9;
                p.drag = 0.45;
                p.hit_radius = 0.03;
            }
            RegionKind::UpperArm => {
                p.stiffness = 1.6;
                p.gravity_power = 0.45;
                p.hit_radius = 0.022;
                p.limit_angle_deg = 20.0;
                p.inert = 0.3;
            }
            RegionKind::Hair => {
                p.stiffness = 1.0;
                p.gravity_power = 0.6;
                p.hit_radius = 0.02;
                p.limit_angle_deg = 60.0;
                p.inert = 0.1;
            }
            RegionKind::Cloth => {
                p.stiffness = 0.8;
                p.drag = 0.4;
                p.gravity_power = 1.0;
                p.hit_radius = 0.02;
                p.limit_angle_deg = 75.0;
                p.inert = 0.1;
            }
            RegionKind::Other => {}
        }
        p
    }
}

/// One region's physics parameter block, in the VRM SpringBone
/// vocabulary plus the estate's `limit_angle_deg` clamp and
/// `inert` root-motion coupling. Values are the *authored* base;
/// the solver derives effective values from these, the region's
/// `size_norm`/`firmness`, and the active garment envelope.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RegionParams {
    /// Stiffness force returning the chain toward its posed
    /// direction (VRM `stiffness`).
    pub stiffness: f32,
    /// Velocity retention loss in [0, 1] (VRM `dragForce`).
    pub drag: f32,
    /// Gravitational acceleration strength (VRM `gravityPower`).
    pub gravity_power: f32,
    /// Gravity direction, world space (VRM `gravityDir`).
    pub gravity_dir: Vec3,
    /// Radius of each joint's collision sphere, metres.
    pub hit_radius: f32,
    /// Maximum angle between a bone and its posed direction,
    /// degrees.
    pub limit_angle_deg: f32,
    /// Root-motion coupling in [0, 1]: 0 keeps full world
    /// inertia, 1 makes the chain ignore root translation
    /// (DynamicBone's Inert / Kawaii's World Damping).
    pub inert: f32,
}

/// One spring-bone chain in a softbody region: an ordered list
/// of joints (arena indices), each the direct child of the one
/// before, plus the final joint's tail offset in its own local
/// space (the VRM dummy-tail rule: the last joint's parameters
/// are unused, its tail is what simulates).
#[derive(Debug, Clone, PartialEq)]
pub struct SoftbodyChain {
    /// Chain name from the declaration (unique per region).
    pub name: String,
    /// Joint node arena indices, root first.
    pub joints: Vec<usize>,
    /// The last joint's tail offset in its local space.
    pub end_offset: Vec3,
}

/// One softbody region: a named chain set with one parameter
/// block, declared by the estate `EXT_SECT` extension
/// (`ai.qompass.torogao.softbody`) and resolved to arena indices
/// at import.
#[derive(Debug, Clone, PartialEq)]
pub struct SoftbodyRegion {
    /// Region name from the declaration (unique per model).
    pub name: String,
    /// The body region this region belongs to.
    pub kind: RegionKind,
    /// Chains, in declaration order (the solver's step order).
    pub chains: Vec<SoftbodyChain>,
    /// Authored parameter block (defaults filled per kind).
    pub params: RegionParams,
    /// Optional per-joint stiffness multipliers, root to tip;
    /// when present, its length equals every chain's joint
    /// count in this region.
    pub stiffness_curve: Option<Vec<f32>>,
    /// Optional per-joint drag multipliers, root to tip.
    pub drag_curve: Option<Vec<f32>>,
    /// Collider groups this region collides with: indices into
    /// `SoftbodyDecl::collider_groups`.
    pub collider_groups: Vec<usize>,
    /// The region's size scalar in [0, 1], written at derivation
    /// time from the character's proportion dials; drives the
    /// parameter derivation (PLAN §5).
    pub size_norm: f32,
    /// The region's firmness scalar in [0, 1] (authored per
    /// character; the firmness-preset surface).
    pub firmness: f32,
    /// The region's PSD (pose-space deformation) links: the
    /// tranche-2 contact-morph binding (PLAN SS9.2, adopted).
    /// Additive inside declaration version 1; absent means the
    /// region has no contact morphs and its PSD weights read 0.
    pub psd: Option<PsdLink>,
}

/// One region's PSD links (tranche 2): the authored morphs the
/// measured contact depth drives, per contact family, and the
/// per-family depth envelope each morph was authored at.
/// `weight = clamp(measured_depth / max_depth)` per family;
/// depth beyond the envelope clamps the weight at 1 and the
/// excess is reported, never silently absorbed (see
/// `softbody::psd_weights`).
#[derive(Debug, Clone, PartialEq)]
pub struct PsdLink {
    /// Press-family morph name (sphere/capsule contact), as
    /// named in the carrier's morph target list.
    pub press_morph: Option<String>,
    /// Seat-family morph name (plane contact).
    pub seat_morph: Option<String>,
    /// Press envelope: the indentation depth, metres, the
    /// press morph was authored at (weight 1).
    pub press_max_depth_m: f32,
    /// Seat envelope: the plane penetration depth, metres,
    /// the seat morph was authored at (weight 1).
    pub seat_max_depth_m: f32,
}

/// One collider in a collider group. Colliders ride posed
/// nodes: each step, the node's posed world matrix places the
/// shape. Sphere and capsule are the VRM base shapes; plane is
/// the extended-collider half-space (seat / floor).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SoftbodyCollider {
    /// A sphere at `offset` in the node's local space.
    Sphere {
        /// Node arena index the shape rides.
        node: usize,
        /// Centre offset in node-local space.
        offset: Vec3,
        /// Radius, metres.
        radius: f32,
    },
    /// A capsule: the segment `offset` to `tail` in the node's
    /// local space, swept by `radius`.
    Capsule {
        /// Node arena index the shape rides.
        node: usize,
        /// Segment start in node-local space.
        offset: Vec3,
        /// Segment end in node-local space.
        tail: Vec3,
        /// Radius, metres.
        radius: f32,
    },
    /// A half-space plane through `offset` with the given
    /// (normalized at import) normal, in node-local space.
    /// Joints are kept on the normal's side.
    Plane {
        /// Node arena index the shape rides.
        node: usize,
        /// A point on the plane, node-local.
        offset: Vec3,
        /// Plane normal, node-local (unit length).
        normal: Vec3,
    },
}

impl SoftbodyCollider {
    /// The node this collider rides.
    pub fn node(&self) -> usize {
        match self {
            SoftbodyCollider::Sphere { node, .. }
            | SoftbodyCollider::Capsule { node, .. }
            | SoftbodyCollider::Plane { node, .. } => *node,
        }
    }
}

/// A named set of colliders regions reference by name (the VRM
/// collider-group indirection: one body guard serves every
/// region).
#[derive(Debug, Clone, PartialEq)]
pub struct ColliderGroup {
    /// Group name from the declaration (unique per model).
    pub name: String,
    /// Colliders, in declaration order (the solver's push-out
    /// order).
    pub colliders: Vec<SoftbodyCollider>,
}

/// A garment's modifier envelope over one region or region
/// kind: multipliers applied to the region's derived parameters
/// while the garment is active. Amplitude scales the limit
/// angle (and dent weight); stiffness and damping multiply the
/// derived stiffness and drag.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GarmentEnvelope {
    /// Target region (arena-order index into
    /// `SoftbodyDecl::regions`), when the envelope names one
    /// region. Exactly one of `region` / `region_kind` is set.
    pub region: Option<usize>,
    /// Target region kind, when the envelope covers every
    /// region of a kind.
    pub region_kind: Option<RegionKind>,
    /// Limit-angle multiplier in [0, 4].
    pub amplitude: f32,
    /// Stiffness multiplier in [0, 4].
    pub stiffness: f32,
    /// Drag multiplier in [0, 4].
    pub damping: f32,
}

/// One declared garment: a named parameter context. A garment
/// bound to a swap group + member activates when the
/// evaluator's swap selection matches (the outfit swap is the
/// physics swap); an unbound garment is selectable through the
/// solver API, and at most one unbound garment may be marked
/// the default.
#[derive(Debug, Clone, PartialEq)]
pub struct GarmentSet {
    /// Garment name from the declaration (unique per model).
    pub name: String,
    /// Swap-group arena index (into `Puppet::swap_groups`) this
    /// garment binds to, when bound.
    pub swap_group: Option<usize>,
    /// The member index within the swap group, when bound.
    pub member: Option<usize>,
    /// True for the (at most one) unbound default garment.
    pub default: bool,
    /// Modifier envelopes, in declaration order.
    pub envelopes: Vec<GarmentEnvelope>,
}

/// One impulse target: the velocity-kick scale for one region
/// or every region of a kind.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ImpulseTarget {
    /// Target region index, when the target names one region.
    pub region: Option<usize>,
    /// Target region kind, when the target covers a kind.
    pub region_kind: Option<RegionKind>,
    /// Kick scale (the delivered kick is direction * magnitude
    /// * scale * depth weight).
    pub scale: f32,
}

/// One dent entry: an impulse through a profile raises the
/// region's transient dent state (weight + axis) with this
/// scale and decay. The dent morph binding is the GLB
/// runtime's (tranche 2); the solver owns the weight curve.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DentSpec {
    /// Target region index, when the entry names one region.
    pub region: Option<usize>,
    /// Target region kind, when the entry covers a kind.
    pub region_kind: Option<RegionKind>,
    /// Dent weight scale.
    pub scale: f32,
    /// Decay span in seconds: the weight falls to ~5% of its
    /// initial value over this span (exponential, tau =
    /// decay_s / 3).
    pub decay_s: f32,
}

/// A named impulse profile (the spank is the canonical one):
/// pure data describing how a delivered impulse distributes
/// across regions. Delivery is tick-tagged through the
/// evaluator / solver queue; a profile never fires itself.
#[derive(Debug, Clone, PartialEq)]
pub struct ImpulseProfile {
    /// Profile name from the declaration (unique per model).
    pub name: String,
    /// Kick targets, in declaration order.
    pub targets: Vec<ImpulseTarget>,
    /// Dent entries, in declaration order.
    pub dent: Vec<DentSpec>,
}

/// The lactation declaration: emitter anchors (nodes, resolved
/// at import) plus the morph / channel names the GLB runtime
/// binds (morphs are GLB-side references; INP puppets have no
/// morphs, so the names are carried, not resolved — the one
/// place the declaration holds names its carrier may not
/// resolve). The fluid system itself is a later tranche gated
/// on the PLAN's §9.1 Owner decision; v1 validates and carries
/// the declaration only.
#[derive(Debug, Clone, PartialEq)]
pub struct LactationDecl {
    /// Left nipple emitter anchor node (arena index).
    pub anchor_left: usize,
    /// Right nipple emitter anchor node (arena index).
    pub anchor_right: usize,
    /// Fullness / engorgement morph name.
    pub fullness_morph: String,
    /// Letdown-state morph name.
    pub letdown_morph: String,
    /// Droplet morph name.
    pub droplet_morph: String,
    /// Wetness scalar channel name.
    pub wetness_channel: String,
    /// Fluid parameters (PLAN §9.1; additive v1 keys under
    /// `lactation.fluid`, defaults when absent).
    pub fluid: FluidParams,
}

/// Fluid-system parameters for the lactation emitter (PLAN
/// §9.1). All fields carry fleet defaults; a declaration may
/// override any subset additively inside version 1.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FluidParams {
    /// Fixed particle pool capacity per emitter.
    pub pool_capacity: usize,
    /// Fullness at/below which the emitter is not ready.
    pub fullness_threshold: f32,
    /// Fullness drained per spawned particle.
    pub depletion_per_particle: f32,
    /// Gravity, m/s^2 (signed, world Y).
    pub gravity_mps2: f32,
    /// Linear drag coefficient, per second.
    pub drag_per_s: f32,
    /// Wetness decay multiplier applied per tick.
    pub wetness_decay_per_tick: f32,
    /// Wetness added to a grid cell per landing particle.
    pub wetness_per_landing: f32,
    /// Wetness target patch size, metres (square, XZ plane).
    pub patch_size_m: f32,
}

impl Default for FluidParams {
    fn default() -> Self {
        FluidParams {
            pool_capacity: 512,
            fullness_threshold: 0.2,
            depletion_per_particle: 0.0005,
            gravity_mps2: -9.8,
            drag_per_s: 0.5,
            wetness_decay_per_tick: 0.99,
            wetness_per_landing: 0.2,
            patch_size_m: 2.0,
        }
    }
}

/// The per-character reaction profile (PLAN §9.3 hybrid,
/// tranche-2 stage T2-C): the nine arm-B scalars that bind the
/// procedural reaction engine to one girl, carried additively
/// inside the reaction block's `"profile"` object. Values are
/// f64: the reaction engine is the trial-of-record's f64 engine
/// promoted unchanged, and its trajectories are hash-gated
/// against the trial record, so the profile must not round
/// through f32. A profile that says nothing gets the fleet
/// defaults — `decay_tau_s` 1.4 s is the Owner-adopted arm-B
/// profile default (2026-11-29 18:38 PT, confirmed 18:46 PT).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ReactionProfile {
    /// Event sensitivity multiplier.
    pub sensitivity: f64,
    /// Arousal rise gain from events.
    pub event_gain: f64,
    /// Arousal exponential decay time constant, seconds.
    pub decay_tau_s: f64,
    /// Face-channel gain.
    pub face_gain: f64,
    /// Body-channel gain.
    pub body_gain: f64,
    /// Tremor amplitude scale.
    pub tremor_scale: f64,
    /// Arch-channel gain.
    pub arch_gain: f64,
    /// Recoil-channel gain.
    pub recoil_gain: f64,
    /// Material-channel gain.
    pub material_gain: f64,
}

impl Default for ReactionProfile {
    fn default() -> Self {
        ReactionProfile {
            sensitivity: 1.0,
            event_gain: 0.55,
            decay_tau_s: 1.4,
            face_gain: 1.0,
            body_gain: 1.0,
            tremor_scale: 1.0,
            arch_gain: 1.0,
            recoil_gain: 1.0,
            material_gain: 1.0,
        }
    }
}

/// The reaction profile declaration: how the girl's reaction
/// modulation binds to state (PLAN §9.3 — the runtime driver is
/// a later tranche gated on the Owner's decision; v1 validates
/// and carries the declaration only).
#[derive(Debug, Clone, PartialEq)]
pub struct ReactionDecl {
    /// The state variable's channel name (e.g. `arousal`).
    pub state_param: String,
    /// Ascending tier thresholds in (0, 1) (the jam-laws tier
    /// shape).
    pub tiers: Vec<f32>,
    /// Tremor modulation channel name.
    pub tremor_channel: String,
    /// Tremor maximum amplitude, metres.
    pub tremor_max_amplitude: f32,
    /// Tremor frequency, Hz.
    pub tremor_frequency_hz: f32,
    /// Arch modulation channel name.
    pub arch_channel: String,
    /// Arch gain.
    pub arch_gain: f32,
    /// The impulse profile a recoil reads (a profile name;
    /// validated against the declared profiles at import).
    pub recoil_profile: String,
    /// Recoil gain.
    pub recoil_gain: f32,
    /// The per-character reaction profile (additive v1 key
    /// `"profile"`); defaults when the block says nothing.
    pub profile: ReactionProfile,
}

/// The model's softbody declaration, whole: regions, collider
/// groups, garments, impulse profiles, and the (later-tranche)
/// lactation and reaction blocks. Declared by the estate
/// `EXT_SECT` extension (`ai.qompass.torogao.softbody`) in INP
/// models, and carried by the identical payload in a GLB's
/// `extensions` object; resolved to arena indices at import.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SoftbodyDecl {
    /// Regions, in declaration order (the solver's step order).
    pub regions: Vec<SoftbodyRegion>,
    /// Collider groups, in declaration order.
    pub collider_groups: Vec<ColliderGroup>,
    /// Garments, in declaration order.
    pub garments: Vec<GarmentSet>,
    /// Impulse profiles, in declaration order.
    pub impulse_profiles: Vec<ImpulseProfile>,
    /// The lactation declaration, when present.
    pub lactation: Option<LactationDecl>,
    /// The reaction profile declaration, when present.
    pub reaction: Option<ReactionDecl>,
}

impl SoftbodyDecl {
    /// True when the declaration carries no regions (the solver
    /// does not exist for such a model).
    pub fn is_empty(&self) -> bool {
        self.regions.is_empty()
    }

    /// Region index by declaration name.
    pub fn region_index(&self, name: &str) -> Option<usize> {
        self.regions.iter().position(|r| r.name == name)
    }

    /// Impulse profile index by declaration name.
    pub fn profile_index(&self, name: &str) -> Option<usize> {
        self.impulse_profiles.iter().position(|p| p.name == name)
    }

    /// The default garment's index: the unbound garment marked
    /// default, else the first unbound garment, else `None`
    /// (no garment context; all envelopes are 1.0).
    pub fn default_garment(&self) -> Option<usize> {
        self.garments
            .iter()
            .position(|g| g.swap_group.is_none() && g.default)
            .or_else(|| self.garments.iter().position(|g| g.swap_group.is_none()))
    }
}

/// A fully parsed puppet record.
#[derive(Debug, Clone)]
pub struct Puppet {
    /// Payload meta name, when present.
    pub name: Option<String>,
    /// Payload meta version string.
    pub version: String,
    /// Physics global: model units per meter.
    pub pixels_per_meter: f32,
    /// Physics global: gravity scale.
    pub gravity: f32,
    /// Node arena in file (pre-order) order; index 0 is the root.
    pub nodes: Vec<Node>,
    /// Parameters in file order.
    pub params: Vec<Param>,
    /// Decoded textures (RGBA8, rows top-down).
    pub textures: Vec<Texture>,
    /// Vendor extension names from `EXT_SECT`, in file order.
    pub extensions: Vec<String>,
    /// Model-declared swap groups from the estate `EXT_SECT`
    /// extension, resolved to arena indices at import. Empty
    /// for records without the section.
    pub swap_groups: Vec<SwapGroup>,
    /// Model-declared constraints (ride + two-bone IK) from the
    /// estate `EXT_SECT` extension, resolved to arena indices
    /// at import, in declaration order. Empty for records
    /// without the section; a model with no constraints
    /// evaluates exactly as before.
    pub constraints: Vec<Constraint>,
    /// Model-declared softbody system (spring-bone regions,
    /// colliders, garments, impulse profiles, lactation and
    /// reaction blocks) from the estate `EXT_SECT` extension
    /// (`ai.qompass.torogao.softbody`), resolved to arena
    /// indices at import. `None` for records without the
    /// section; such a model evaluates exactly as before.
    pub softbody: Option<SoftbodyDecl>,
    /// Model-declared weighted skinning from the estate
    /// `EXT_SECT` extension (`ai.qompass.torogao.skinning`),
    /// resolved to arena indices at import. `None` for records
    /// without the section; such a model evaluates exactly as
    /// before.
    pub skin: Option<SkinDecl>,
    /// Model-declared part-set collections from the estate
    /// `EXT_SECT` extension (`ai.qompass.torogao.part-sets`),
    /// resolved to arena indices at import. Empty for records
    /// without the section; groups no collection claims behave
    /// exactly as before.
    pub part_sets: Vec<PartSetCollection>,
    /// Model-declared sprite bindings from the estate
    /// `EXT_SECT` extension (`ai.qompass.torogao.sprites`),
    /// resolved to arena indices at import. Empty for records
    /// without the section; such a model evaluates exactly as
    /// before.
    pub sprites: Vec<SpriteBinding>,
    /// Import accounting: texture slots beyond albedo that carried
    /// the null marker (u32::MAX) and were dropped (albedo is the
    /// only slot the evaluator samples).
    pub dropped_texture_slots: usize,
    /// Import accounting: bindings dropped because their
    /// interpolation mode is not Linear/Nearest (the reference
    /// payload parser drops the same bindings; Midori carries
    /// cubic-interpolated ones).
    pub dropped_unsupported_bindings: usize,
    /// Import accounting: bindings dropped for an unknown
    /// `param_name` or an unknown target node.
    pub skipped_bindings: usize,
    /// Import accounting: RLE packets in TGA textures that crossed a
    /// scanline boundary (decoded with the reference reader's
    /// line-buffered semantics either way).
    pub tga_rle_line_crossings: usize,
}

impl Puppet {
    /// Arena index of a parameter by name.
    pub fn param_index(&self, name: &str) -> Option<usize> {
        self.params.iter().position(|p| p.name == name)
    }

    /// Arena index of a node by name (first match).
    pub fn node_index(&self, name: &str) -> Option<usize> {
        self.nodes.iter().position(|n| n.name == name)
    }

    /// Structural census counts for gate reports.
    pub fn census(&self) -> Census {
        let mut census = Census {
            textures: self.textures.len(),
            params: self.params.len(),
            vec2_params: self.params.iter().filter(|p| p.is_vec2).count(),
            bindings: self.params.iter().map(|p| p.bindings.len()).sum(),
            ..Census::default()
        };
        if let Some(skin) = &self.skin {
            census.bones = skin.bones.len();
            census.skinned_parts = skin.parts.len();
            census.skinned_vertices = skin.parts.iter().map(|p| p.influences.len()).sum();
        }
        census.part_set_collections = self.part_sets.len();
        census.part_sets = self.part_sets.iter().map(|c| c.sets.len()).sum();
        for node in &self.nodes {
            match &node.kind {
                NodeKind::Group => census.groups += 1,
                NodeKind::MeshGroup => census.mesh_groups += 1,
                NodeKind::Part(part) => {
                    census.parts += 1;
                    census.masks += part.drawable.masks.len();
                }
                NodeKind::Composite(comp) => {
                    census.composites += 1;
                    census.masks += comp.drawable.masks.len();
                }
                NodeKind::Physics(_) => census.physics += 1,
            }
        }
        census
    }
}

/// Structural counts of a puppet record.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Census {
    /// Plain group nodes.
    pub groups: usize,
    /// MeshGroup nodes.
    pub mesh_groups: usize,
    /// Part nodes.
    pub parts: usize,
    /// Composite nodes.
    pub composites: usize,
    /// SimplePhysics nodes.
    pub physics: usize,
    /// Mask entries across all drawables.
    pub masks: usize,
    /// Parameters.
    pub params: usize,
    /// Parameters with `is_vec2` set.
    pub vec2_params: usize,
    /// Bindings that survived import.
    pub bindings: usize,
    /// Textures.
    pub textures: usize,
    /// Declared skinning bones.
    pub bones: usize,
    /// Parts carrying a skin binding.
    pub skinned_parts: usize,
    /// Vertices carrying skin influences, across skinned parts.
    pub skinned_vertices: usize,
    /// Part-set collections.
    pub part_set_collections: usize,
    /// Part sets across all collections.
    pub part_sets: usize,
}

impl Census {
    /// Total node count.
    pub fn nodes(&self) -> usize {
        self.groups + self.mesh_groups + self.parts + self.composites + self.physics
    }
}
