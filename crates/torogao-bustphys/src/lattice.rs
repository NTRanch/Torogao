//! Tier R geometry: per breast, a nodal lattice of concentric dome
//! shells (surface patch + interior shells) anchored to the chest wall
//! through the sliding layer. The tissue's constitutive behaviour is
//! carried per volume element (tets: bulk + deviatoric Mooney-Rivlin,
//! see materials.rs); springs carry only the discrete structures —
//! skin membrane and Cooper's ligaments.

use crate::spec::{BreastSpec, Chest, Garment, Side, Zone};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Law {
    Fat,
    Gland,
    Skin,
    Ligament {
        septum: bool,
    },
    /// Linear spring with explicit stiffness (anchors, band, straps).
    Linear {
        k: f64,
    },
    Fabric,
}

#[derive(Debug, Clone)]
pub struct NodeInit {
    pub pos: [f64; 3],
    pub mass: f64,
    pub zone: Zone,
    /// Surface path coordinate: 0 at the rim, 1 at the tip.
    pub u_path: f64,
    pub surface: bool,
    /// Built on the wall plane (wall disc + rim): exempt from the
    /// wall-contact penalty, which exists for free nodes only.
    pub on_wall: bool,
    /// Chest-wall anchor point (torso frame) if this node is anchored.
    pub anchor: Option<[f64; 3]>,
    /// Tributary area of the sliding-layer anchor, m^2 (anchored
    /// nodes only): the wall disc nodes share the base disc; the
    /// surround's bottom rings share the annulus by ring band.
    pub trib_area: f64,
    /// Fixed nodes never integrate: the surround's outer ring, where
    /// the source FEM clamps its slab perimeter at every depth.
    pub fixed: bool,
    /// Drop-test lift scale: 1.0 for the dome (rigid lift); the
    /// surround's lift grades linearly to 0 at its fixed outer ring,
    /// the reduced form of the source's reduced-gravity start, whose
    /// static displacement field decays into the far field the same
    /// way.
    pub lift_scale: f64,
}

#[derive(Debug, Clone)]
pub struct SpringInit {
    pub a: usize,
    pub b: usize,
    pub rest: f64,
    /// Tributary cross-section, m^2 (force = stress * area).
    pub area: f64,
    /// Dashpot coefficient, N.s/m.
    pub damp: f64,
    pub law: Law,
    /// Incident to the tip node (erection acts on these).
    pub tip: bool,
}

#[derive(Debug)]
pub struct BreastGeom {
    pub nodes: Vec<NodeInit>,
    pub springs: Vec<SpringInit>,
    pub tip: usize,
    pub surface: Vec<usize>,
    /// Volume elements: every lattice cell (shell pair x ring band
    /// x sector) decomposed into tetrahedra, each carrying its own
    /// bulk-pressure term — the source FEM's per-element volumetric
    /// response (Q1/P0: bulk at the element mean) in reduced form.
    /// An earlier draft constrained only surface sector wedges; the
    /// interior shells were then free to collapse, and the dome
    /// sagged ~97 mm at the tip and swung at ~4-5x the FEM's sway
    /// (measured against the oracle, 2026-12-29). Indices are wound
    /// so each tet's signed volume is positive at build.
    pub tets: Vec<[usize; 4]>,
    /// Reference volume of each tet at build, m^3.
    pub tet_volume0: Vec<f64>,
    /// Inverse of each tet's reference edge matrix D0 (row-major
    /// 3x3): the deformation gradient is F = D * D0^-1. The tets
    /// carry the tissue's deviatoric Mooney-Rivlin response in full
    /// per-element form — a springs-only lattice drapes instead of
    /// shearing (inter-shell springs tilt at lambda ~1.1 while the
    /// shells slide ~15 mm per gap; measured against the oracle,
    /// 2026-12-29), because spring networks have no continuum shear
    /// stiffness at this coarseness.
    pub tet_inv_ref: Vec<[f64; 9]>,
    /// Per-tet law selection: gland (vs fat) by centroid ring
    /// fraction, the same rule the tissue springs used.
    pub tet_gland: Vec<bool>,
    /// Per-tet surround flag: chest-surround slab elements. The
    /// feature coupling (swell / firmness / supply) is the breast's
    /// own physiology and does not act on the passive chest tissue
    /// of the surround; the sim reads this flag to scope it.
    pub tet_surround: Vec<bool>,
    pub centre: [f64; 3],
    pub radius: f64,
    pub height: f64,
}

fn dist(a: [f64; 3], b: [f64; 3]) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

/// Inverse (row-major) of a tet's reference edge matrix
/// D0 = [p1-p0, p2-p0, p3-p0] at arbitrary node positions; a
/// degenerate tet (zero volume) yields the zero matrix, which the
/// sim treats as no deviatoric response.
pub fn inv_ref_of(t: &[usize; 4], pos: &[[f64; 3]]) -> [f64; 9] {
    let (a, b, c, d) = (pos[t[0]], pos[t[1]], pos[t[2]], pos[t[3]]);
    // Columns of D0.
    let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
    let w = [d[0] - a[0], d[1] - a[1], d[2] - a[2]];
    let det = u[0] * (v[1] * w[2] - v[2] * w[1]) - u[1] * (v[0] * w[2] - v[2] * w[0])
        + u[2] * (v[0] * w[1] - v[1] * w[0]);
    if det.abs() < 1e-18 {
        return [0.0; 9];
    }
    let inv_det = 1.0 / det;
    // Adjugate of the column matrix, transposed into the inverse:
    // inv[r][c] with D0 = [u v w] as columns.
    [
        (v[1] * w[2] - v[2] * w[1]) * inv_det,
        (u[2] * w[1] - u[1] * w[2]) * inv_det,
        (u[1] * v[2] - u[2] * v[1]) * inv_det,
        (v[2] * w[0] - v[0] * w[2]) * inv_det,
        (u[0] * w[2] - u[2] * w[0]) * inv_det,
        (u[2] * v[0] - u[0] * v[2]) * inv_det,
        (v[0] * w[1] - v[1] * w[0]) * inv_det,
        (u[1] * w[0] - u[0] * w[1]) * inv_det,
        (u[0] * v[1] - u[1] * v[0]) * inv_det,
    ]
}

/// Minimum tet altitude (3V / largest face area) kept at build, m.
/// The Kuhn decomposition of a lattice cell can return slivers -
/// four corners within a hair of a common plane - whose inverse
/// reference matrix amplifies sub-micron relative displacements
/// into tens of newtons at the sim's step, and the settle explodes
/// (measured: the pad profile's near-axis wall cells yield 0.02 -
/// 0.04 mm slivers; the hemisphere family's minimum altitude was
/// 1.59 mm, so this floor is inert there). A sub-0.1 mm tet is a
/// decomposition artefact, not material: its volume is ~1e-9 m^3
/// against the breast's 5e-4, and its cell siblings carry the cell.
const TET_MIN_ALTITUDE_M: f64 = 1e-4;

/// Minimum altitude of a tet at node positions (3V / max face area).
fn min_altitude(t: &[usize; 4], pos: &[[f64; 3]]) -> f64 {
    let p = [pos[t[0]], pos[t[1]], pos[t[2]], pos[t[3]]];
    let area = |a: [f64; 3], b: [f64; 3], c: [f64; 3]| -> f64 {
        let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
        0.5 * ((u[1] * v[2] - u[2] * v[1]).powi(2)
            + (u[2] * v[0] - u[0] * v[2]).powi(2)
            + (u[0] * v[1] - u[1] * v[0]).powi(2))
        .sqrt()
    };
    let amax = area(p[0], p[1], p[2])
        .max(area(p[0], p[1], p[3]))
        .max(area(p[0], p[2], p[3]))
        .max(area(p[1], p[2], p[3]));
    if amax <= 0.0 {
        return 0.0;
    }
    let u = [p[1][0] - p[0][0], p[1][1] - p[0][1], p[1][2] - p[0][2]];
    let v = [p[2][0] - p[0][0], p[2][1] - p[0][1], p[2][2] - p[0][2]];
    let w = [p[3][0] - p[0][0], p[3][1] - p[0][1], p[3][2] - p[0][2]];
    let vol = (u[0] * (v[1] * w[2] - v[2] * w[1]) - u[1] * (v[0] * w[2] - v[2] * w[0])
        + u[2] * (v[0] * w[1] - v[1] * w[0]))
        .abs()
        / 6.0;
    3.0 * vol / amax
}

/// Build one breast's lattice in torso-frame coordinates.
pub fn build_breast(spec: &BreastSpec, chest: &Chest, areola_frac: f64) -> BreastGeom {
    let lat = &spec.lattice;
    let (sectors, rings, layers) = (
        lat.sectors as usize,
        lat.rings as usize,
        lat.layers as usize,
    );
    let per_shell = 1 + (rings - 1) * sectors;
    let n_nodes = per_shell * layers;

    let volume = spec.volume_ml.v() * 1e-6;
    let proj = spec.shape.projection.v();
    let width = spec.shape.width.v();
    let droop = spec.shape.droop.v();
    // Squat-pad shape family, re-derived from the source FEM's
    // documented body construction (model.py, size m: scale f =
    // 0.922 applied to base radii RA = 0.082 lateral, RB_U = 0.105
    // up, RB_L = 0.090 down, protrusion H = 0.0357 m at the 515 mL
    // size). The first family was a hemisphere-class dome (profile
    // sqrt(1-rho^2), H = 58 mm at r = 65 mm); its whole-breast
    // vertical mode sat at 3.50 Hz against the FEM's 6.54 Hz at the
    // same volume, and oracle dissection localised the FEM's modal
    // stiffness inside the breast body (STAGE2-RECORD.md s6.2,
    // s6.5.1) - the dome's proportions were the named cause. The
    // pad family: footprint semi-axes rx = width * R (lateral) and
    // ry split up/down around the mean radius R by the FEM's
    // RB_U : RB_L (kappa_u / kappa_d below), height h = proj * R,
    // and the FEM's own profile law in place of the ellipsoid cap:
    // z = h * (1 - rho^2)^p with p = 0.72 + PEAR * clip(dy, 0, 1)
    // - FULL * clip(-dy, 0, 1), dy = rho * sin(theta) the point's
    // signed vertical fraction (PEAR = 2.0 thins the top, FULL =
    // 0.3 fills the bottom - the source's teardrop shaping). R
    // solves the family's own volume integral V = proj * width *
    // J * R^3, J = int kappa(theta) * int (1-rho^2)^p rho drho dtheta
    // by fixed midpoint quadrature (deterministic; the profile is
    // scale-free, so J is a family constant). At the fixtures'
    // FEM-derived projection (0.397) and width (0.841) the solve
    // gives R = 95.7 mm and h = 38.0 mm: +6.4% over the FEM's
    // documented extents, because the FEM's 515 mL is a population
    // size label whose mound profile integrates to ~430 mL - the
    // rest is the 12 mm fat sheet and chest curvature the reduced
    // form does not carry. The spec volume stays exact; the
    // proportions (the modal geometry) are the FEM's.
    let rb_mean = 0.5 * (0.105 + 0.090) * 0.922;
    let kappa_u = 0.105 * 0.922 / rb_mean;
    let kappa_d = 0.090 * 0.922 / rb_mean;
    let pad_j = {
        let (nth, nr) = (128usize, 64usize);
        let mut sum = 0.0;
        for i in 0..nth {
            let th = (i as f64 + 0.5) * std::f64::consts::TAU / nth as f64;
            let s = th.sin();
            let kap = if s >= 0.0 { kappa_u } else { kappa_d };
            let mut g = 0.0;
            for j in 0..nr {
                let rho = (j as f64 + 0.5) / nr as f64;
                let dy = rho * s;
                let p = 0.72 + 2.0 * dy.clamp(0.0, 1.0) - 0.3 * (-dy).clamp(0.0, 1.0);
                g += (1.0 - rho * rho).powf(p) * rho / nr as f64;
            }
            sum += kap * g;
        }
        sum * std::f64::consts::TAU / nth as f64
    };
    let r_base = (volume / (proj * width * pad_j)).powf(1.0 / 3.0);
    let rx = r_base * width;
    let ry_at = |theta: f64| -> f64 {
        if theta.sin() >= 0.0 {
            r_base * kappa_u
        } else {
            r_base * kappa_d
        }
    };
    let h = proj * r_base;

    let side_sign = match spec.side {
        Side::Left => 1.0,
        Side::Right => -1.0,
    };
    let centre = [
        side_sign * chest.half_spacing_m.v(),
        chest.centre_height_m.v(),
        chest.pivot_depth_m.v(),
    ];

    let total_mass = volume * spec.tissue.density_kg_m3.v();
    let node_mass = total_mass / n_nodes as f64;
    let v_node = volume / n_nodes as f64;

    // Local dome point for (shell scale, rho, theta), before mirroring.
    let dome = |sigma: f64, rho: f64, theta: f64| -> [f64; 3] {
        let x = sigma * rx * rho * theta.cos();
        let mut y = sigma * ry_at(theta) * rho * theta.sin();
        // FEM profile law (see the family note above): the exponent
        // follows the point's signed vertical fraction.
        let dy = rho * theta.sin();
        let p = 0.72 + 2.0 * dy.clamp(0.0, 1.0) - 0.3 * (-dy).clamp(0.0, 1.0);
        let z = sigma * h * (1.0 - rho * rho).max(0.0).powf(p);
        y -= droop * h * (z / h).powi(2) * sigma;
        [x, y, z]
    };
    let to_frame = |local: [f64; 3]| -> [f64; 3] {
        [
            centre[0] + side_sign * local[0],
            centre[1] + local[1],
            centre[2] + local[2],
        ]
    };
    // Index of (shell, ring, sector); ring 0 is the axis node (sector 0).
    let idx = |shell: usize, ring: usize, sector: usize| -> usize {
        shell * per_shell
            + if ring == 0 {
                0
            } else {
                1 + (ring - 1) * sectors + sector
            }
    };

    let mut nodes: Vec<NodeInit> = Vec::with_capacity(n_nodes);
    for shell in 0..layers {
        // Shell 0 is the wall layer: a full disc ON the chest-wall
        // plane, anchored through the sliding layer. The load path
        // runs surface -> tissue shells -> wall disc, as in the
        // source's layered body mesh (muscle / sliding / fat+gland).
        let sigma = shell as f64 / (layers - 1) as f64;
        for ring in 0..rings {
            let rho = ring as f64 / (rings - 1) as f64;
            let n_here = if ring == 0 { 1 } else { sectors };
            for s in 0..n_here {
                let theta = std::f64::consts::TAU * (s as f64) / (sectors as f64);
                let local = if shell == 0 {
                    [
                        rx * rho * theta.cos(),
                        ry_at(theta) * rho * theta.sin(),
                        0.0,
                    ]
                } else {
                    dome(sigma, rho, theta)
                };
                let pos = to_frame(local);
                let surface = shell == layers - 1;
                let zone = if surface {
                    if rho <= 0.15 {
                        Zone::Nipple
                    } else if rho <= areola_frac {
                        Zone::Areola
                    } else if rho >= 0.999 {
                        Zone::Base
                    } else {
                        Zone::Surface
                    }
                } else if shell == 0 {
                    Zone::Base
                } else {
                    Zone::Surface
                };
                // Every node on the wall plane sits on the sliding
                // layer over the chest — the wall disc AND each
                // shell's rim ring (the shells are scaled copies, so
                // their rims lie in the base disc, and the surface
                // rim is the inframammary fold circle). Anchoring
                // only the wall disc left the rims free to slide
                // in-plane, and the dome spread at its base and
                // draped ~50 mm under gravity (measured against the
                // oracle, 2026-12-29); in the source's layered mesh
                // the sliding layer underlies the whole base face.
                let anchor = if local[2].abs() < 1e-9 {
                    Some([pos[0], pos[1], centre[2]])
                } else {
                    None
                };
                nodes.push(NodeInit {
                    pos,
                    mass: node_mass,
                    zone,
                    u_path: 1.0 - rho,
                    surface,
                    on_wall: local[2].abs() < 1e-9,
                    anchor,
                    trib_area: 0.0, // set below for anchored nodes
                    fixed: false,
                    lift_scale: 1.0,
                });
            }
        }
    }

    // ---- Chest surround ------------------------------------------
    // The source FEM embeds the breast in a chest-wide fat slab:
    // away from the dome the fat layer is a uniform 12 mm sheet over
    // the sliding layer and muscle, and the slab's perimeter is
    // clamped at every depth ~2 base radii from the centre. Tier R's
    // first build carried the dome alone on its base anchors, and its
    // whole-breast vertical mode landed at ~3 Hz against the FEM's
    // 6.54 Hz — the missing stiffness is the surround's confined
    // volume (measured against the oracle, 2026-12-29; see
    // STAGE2-RECORD.md). The reduced form: an annular tet slab
    // around the base circle — bottom ring row in the wall plane on
    // sliding-layer anchors, top ring row at the fat layer's surface,
    // outer ring fixed, per-tet bulk + deviatoric law as in the dome.
    // The dome's wall anchors keep their share of the base disc.
    {
        let n_wall = nodes.iter().filter(|n| n.anchor.is_some()).count().max(1);
        // Footprint area: pi * rx * R (the up/down radii average to
        // R by construction of the family).
        let disc_share = std::f64::consts::PI * rx * r_base / n_wall as f64;
        for n in nodes.iter_mut() {
            if n.anchor.is_some() {
                n.trib_area = disc_share;
            }
        }
    }
    let sur = &spec.surround;
    let s_rings = sur.rings as usize;
    let t_fat = sur.fat_thickness_m.v();
    let extent = sur.extent.v();
    let radii: Vec<f64> = (0..=s_rings)
        .map(|j| 1.0 + (extent - 1.0) * j as f64 / s_rings as f64)
        .collect();
    let mut sur_bottom: Vec<Vec<usize>> = Vec::with_capacity(s_rings + 1);
    let mut sur_top: Vec<Vec<usize>> = Vec::with_capacity(s_rings + 1);
    // Ring 0 bottom is the dome's existing wall rim ring.
    sur_bottom.push((0..sectors).map(|s| idx(0, rings - 1, s)).collect());
    // Ring 0 top: the slab's top face at the base circle.
    let mut top0 = Vec::with_capacity(sectors);
    for s in 0..sectors {
        let theta = std::f64::consts::TAU * (s as f64) / (sectors as f64);
        let pos = to_frame([rx * theta.cos(), ry_at(theta) * theta.sin(), t_fat]);
        nodes.push(NodeInit {
            pos,
            mass: 0.0, // tet share, accumulated in the tet section
            zone: Zone::Base,
            u_path: 0.0,
            surface: false,
            on_wall: false,
            anchor: None,
            trib_area: 0.0,
            fixed: false,
            lift_scale: 1.0,
        });
        top0.push(nodes.len() - 1);
    }
    sur_top.push(top0);
    for j in 1..=s_rings {
        let rho = radii[j];
        let lift_scale = 1.0 - (rho - 1.0) / (extent - 1.0);
        let fixed = j == s_rings;
        // Anchor tributary: this ring's share of the annulus, between
        // mid-ring boundaries (the inner boundary is the base circle;
        // the dome rim ring already carries the disc inside it).
        let lo = if j == 1 {
            1.0
        } else {
            0.5 * (radii[j - 1] + radii[j])
        };
        let hi = if j == s_rings {
            radii[j]
        } else {
            0.5 * (radii[j] + radii[j + 1])
        };
        let mut brow = Vec::with_capacity(sectors);
        let mut trow = Vec::with_capacity(sectors);
        for s in 0..sectors {
            let theta = std::f64::consts::TAU * (s as f64) / (sectors as f64);
            // Per-sector tributary: the sector's own vertical radius.
            let trib =
                std::f64::consts::PI * rx * ry_at(theta) * (hi * hi - lo * lo) / sectors as f64;
            let bp = to_frame([
                rx * rho * theta.cos(),
                ry_at(theta) * rho * theta.sin(),
                0.0,
            ]);
            nodes.push(NodeInit {
                pos: bp,
                mass: 0.0,
                zone: Zone::Base,
                u_path: 0.0,
                surface: false,
                on_wall: true,
                anchor: Some([bp[0], bp[1], centre[2]]),
                trib_area: trib,
                fixed,
                lift_scale,
            });
            brow.push(nodes.len() - 1);
            let tp = [bp[0], bp[1], centre[2] + t_fat];
            nodes.push(NodeInit {
                pos: tp,
                mass: 0.0,
                zone: Zone::Base,
                u_path: 0.0,
                surface: false,
                on_wall: false,
                anchor: None,
                trib_area: 0.0,
                fixed,
                lift_scale,
            });
            trow.push(nodes.len() - 1);
        }
        sur_bottom.push(brow);
        sur_top.push(trow);
    }

    let eta = spec.tissue.viscosity_pa_s.v() * spec.tissue.viscosity_scale.v();
    let mut springs: Vec<SpringInit> = Vec::new();
    let tip = idx(layers - 1, 0, 0);
    // Tributary areas are fixed up after all springs exist (below):
    // per-spring A = V_node / L_own with L_own clamped, so the
    // gravity load path carries its continuum column share.
    let add_spring = |a: usize, b: usize, law: Law, springs: &mut Vec<SpringInit>| {
        let rest = dist(nodes[a].pos, nodes[b].pos);
        if rest < 1e-9 {
            return;
        }
        springs.push(SpringInit {
            a,
            b,
            rest,
            area: 0.0, // fixed up below
            damp: 0.0, // fixed up below
            law,
            tip: a == tip || b == tip,
        });
    };

    // Tissue law by radial fraction of the edge midpoint.
    let tissue_law = |rho_mid: f64| -> Law {
        if rho_mid <= spec.tissue.gland_fraction.v() {
            Law::Gland
        } else {
            Law::Fat
        }
    };

    for shell in 0..layers {
        let surface_shell = shell == layers - 1;
        for ring in 1..rings {
            let rho = ring as f64 / (rings - 1) as f64;
            for s in 0..sectors {
                let s2 = (s + 1) % sectors;
                // Ring edge.
                let law = if surface_shell {
                    Law::Skin
                } else {
                    tissue_law(rho)
                };
                add_spring(idx(shell, ring, s), idx(shell, ring, s2), law, &mut springs);
                // Radial edge to the next ring in.
                if ring == 1 {
                    add_spring(
                        idx(shell, 0, 0),
                        idx(shell, ring, s),
                        tissue_law(rho * 0.5),
                        &mut springs,
                    );
                } else {
                    add_spring(
                        idx(shell, ring - 1, s),
                        idx(shell, ring, s),
                        if surface_shell {
                            Law::Skin
                        } else {
                            tissue_law(rho)
                        },
                        &mut springs,
                    );
                }
                // Quad diagonals: a ring/radial grid alone has no
                // shear stiffness (each quad is a mechanism) and the
                // dome topples sideways in settle; the source FEM's
                // continuum carries shear in every element. Both
                // diagonals per quad, same law as the quad's edges.
                if ring + 1 < rings {
                    let d_law = if surface_shell {
                        Law::Skin
                    } else {
                        tissue_law(rho)
                    };
                    add_spring(
                        idx(shell, ring, s),
                        idx(shell, ring + 1, s2),
                        d_law,
                        &mut springs,
                    );
                    add_spring(
                        idx(shell, ring, s2),
                        idx(shell, ring + 1, s),
                        d_law,
                        &mut springs,
                    );
                }
                // Ligaments: horizontal septum lines (|sin theta| small)
                // on radial edges; inframammary fold on rim ring edges.
                let theta = std::f64::consts::TAU * (s as f64) / (sectors as f64);
                if theta.sin().abs() < 0.35 {
                    let (a, b) = if ring == 1 {
                        (idx(shell, 0, 0), idx(shell, ring, s))
                    } else {
                        (idx(shell, ring - 1, s), idx(shell, ring, s))
                    };
                    add_spring(a, b, Law::Ligament { septum: true }, &mut springs);
                }
                if ring == rings - 1 {
                    add_spring(
                        idx(shell, ring, s),
                        idx(shell, ring, s2),
                        Law::Ligament { septum: true },
                        &mut springs,
                    );
                }
            }
        }
        // Inter-shell edges.
        if shell + 1 < layers {
            for ring in 0..rings {
                let rho = ring as f64 / (rings - 1) as f64;
                let n_here = if ring == 0 { 1 } else { sectors };
                for s in 0..n_here {
                    add_spring(
                        idx(shell, ring, s),
                        idx(shell + 1, ring, s),
                        tissue_law(rho),
                        &mut springs,
                    );
                    // Inter-shell quad diagonals (shear between
                    // shells), same reasoning as the in-shell quads.
                    if ring + 1 < rings && ring > 0 {
                        add_spring(
                            idx(shell, ring, s),
                            idx(shell + 1, ring + 1, s),
                            tissue_law(rho),
                            &mut springs,
                        );
                        add_spring(
                            idx(shell, ring + 1, s),
                            idx(shell + 1, ring, s),
                            tissue_law(rho),
                            &mut springs,
                        );
                    }
                    if ring == rings - 1 {
                        add_spring(
                            idx(shell, ring, s),
                            idx(shell + 1, ring, s),
                            Law::Ligament { septum: true },
                            &mut springs,
                        );
                    }
                }
            }
        }
    }

    // Skin fold ties: in the source one skin membrane covers the
    // whole chest surface, dome and surround alike. In the reduced
    // form a skin-law chord ties the surround slab's top inner ring
    // to the surface rim ring, sector by sector. The tributary area
    // is set directly (membrane thickness x sector arc at the rim):
    // the V_node / L fix-up below would over-area a 12 mm chord by
    // the 1/L it implies, so the fix-up leaves preset areas alone.
    let fold_arc = std::f64::consts::TAU * (rx + r_base) * 0.5 / sectors as f64;
    for (s, &a) in sur_top[0].iter().enumerate() {
        let b = idx(layers - 1, rings - 1, s);
        springs.push(SpringInit {
            a,
            b,
            rest: dist(nodes[a].pos, nodes[b].pos),
            area: spec.skin.thickness_m.v() * fold_arc,
            damp: 0.0, // dashpot fixed up below
            law: Law::Skin,
            tip: false,
        });
    }

    // The tissue's deviatoric response lives in the tets now (see
    // BreastGeom::tet_inv_ref): drop the Fat/Gland springs, whose
    // axial-only form draped under gravity. What stays in springs
    // is what is genuinely discrete in the source model — the skin
    // membrane (surface shell) and Cooper's ligaments.
    springs.retain(|s| matches!(s.law, Law::Skin | Law::Ligament { .. }));

    // Fix up tributary areas + dashpots. Each spring's area is its
    // own tributary share, A = V_node / L_own: a spring represents
    // the material column it drains, whose volume is the node's
    // share and whose length is the spring's own rest length. (An
    // earlier draft used one uniform A0 = V_node / L_mean for every
    // spring; that under-areas the short inter-shell springs that
    // form the gravity load path by the L ratio, and the lattice
    // settled ~65 mm low at the tip and rang at ~half the FEM's
    // drop frequency — oracle comparison, 2026-12-29.) L_own is
    // clamped to [L_mean/3, 3 L_mean]: near the rim the shells
    // converge and inter-shell rests approach zero, where an
    // unclamped 1/L area would explode the explicit integrator.
    let mean_rest = springs.iter().map(|s| s.rest).sum::<f64>() / springs.len().max(1) as f64;
    for s in &mut springs {
        if s.area == 0.0 {
            let l_eff = s.rest.clamp(mean_rest / 3.0, mean_rest * 3.0);
            s.area = v_node / l_eff;
        }
        s.damp = eta * s.area / s.rest;
    }

    // Sliding-layer anchors for every wall-plane node; each anchor's
    // stiffness and dashpot scale with the node's own tributary area
    // (base-disc share for the dome's wall nodes, annulus share for
    // the surround's bottom rings).
    let anchor_springs: Vec<SpringInit> = nodes
        .iter()
        .enumerate()
        .filter_map(|(i, n)| {
            n.anchor.map(|ap| {
                let rest = dist(n.pos, ap);
                SpringInit {
                    a: i,
                    b: usize::MAX, // anchor endpoint, resolved by the sim
                    rest,
                    area: 0.0,
                    // The sliding layer is a viscous shear layer: its
                    // dashpot (eta * A / thickness) is what damps the
                    // sway mode in the reduced model, as strain-rate
                    // viscosity damps it in the source FEM.
                    damp: eta * n.trib_area / spec.sliding.thickness_m.v(),
                    law: Law::Linear {
                        k: spec.sliding.shear_pa.v() * n.trib_area / spec.sliding.thickness_m.v(),
                    },
                    tip: false,
                }
            })
        })
        .collect();
    springs.extend(anchor_springs);

    let surface: Vec<usize> = ((layers - 1) * per_shell..layers * per_shell).collect();

    // Volume elements: decompose every lattice cell into tets.
    // Cell corners are labelled (sector dir, ring dir, shell dir) =
    // (u, v, w); the six tets tile the cell around its u00-w11 body
    // diagonal (the standard Kuhn decomposition). Ring band 0 is a
    // triangular prism: its ring-0 corners are all the shell's axis
    // node, so three of the six tets degenerate to zero volume and
    // are dropped, and the remaining three tile the prism. Each tet
    // is re-wound at build so its signed volume is positive.
    let tet_vol = |t: &[usize; 4], nodes: &[NodeInit]| -> f64 {
        let (a, b, c, d) = (
            nodes[t[0]].pos,
            nodes[t[1]].pos,
            nodes[t[2]].pos,
            nodes[t[3]].pos,
        );
        let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
        let w = [d[0] - a[0], d[1] - a[1], d[2] - a[2]];
        (u[0] * (v[1] * w[2] - v[2] * w[1]) - u[1] * (v[0] * w[2] - v[2] * w[0])
            + u[2] * (v[0] * w[1] - v[1] * w[0]))
            / 6.0
    };
    let build_pos: Vec<[f64; 3]> = nodes.iter().map(|n| n.pos).collect();
    let mut tets: Vec<[usize; 4]> = Vec::new();
    let mut tet_volume0: Vec<f64> = Vec::new();
    let mut tet_inv_ref: Vec<[f64; 9]> = Vec::new();
    let mut tet_gland: Vec<bool> = Vec::new();
    let mut tet_surround: Vec<bool> = Vec::new();
    let ring_of = |ni: usize| -> usize {
        let local = ni % per_shell;
        if local == 0 {
            0
        } else {
            1 + (local - 1) / sectors
        }
    };
    for s in 0..layers - 1 {
        for r in 0..rings - 1 {
            for k in 0..sectors {
                let k2 = (k + 1) % sectors;
                let v000 = idx(s, r, k);
                let v100 = idx(s, r, k2);
                let v010 = idx(s, r + 1, k);
                let v110 = idx(s, r + 1, k2);
                let v001 = idx(s + 1, r, k);
                let v101 = idx(s + 1, r, k2);
                let v011 = idx(s + 1, r + 1, k);
                let v111 = idx(s + 1, r + 1, k2);
                let cell = [
                    [v000, v100, v110, v111],
                    [v000, v110, v010, v111],
                    [v000, v010, v011, v111],
                    [v000, v011, v001, v111],
                    [v000, v001, v101, v111],
                    [v000, v101, v100, v111],
                ];
                for mut t in cell {
                    let v = tet_vol(&t, &nodes);
                    if v.abs() < 1e-15 {
                        continue; // degenerate prism tet
                    }
                    if v < 0.0 {
                        t.swap(1, 2);
                    }
                    if min_altitude(&t, &build_pos) < TET_MIN_ALTITUDE_M {
                        continue; // Kuhn sliver (see TET_MIN_ALTITUDE_M)
                    }
                    tet_volume0.push(tet_vol(&t, &nodes));
                    tet_inv_ref.push(inv_ref_of(&t, &build_pos));
                    let rho_c = t
                        .iter()
                        .map(|&ni| ring_of(ni) as f64 / (rings - 1) as f64)
                        .sum::<f64>()
                        / 4.0;
                    tet_gland.push(rho_c <= spec.tissue.gland_fraction.v());
                    tet_surround.push(false);
                    tets.push(t);
                }
            }
        }
    }

    // Surround slab tets: the same Kuhn decomposition over
    // (sector, ring band, height) cells. Fat law throughout — the
    // source assigns gland only inside the breast footprint. The
    // slab nodes' masses are their tet shares (they were created
    // with mass 0; the dome nodes keep their uniform share).
    let density = spec.tissue.density_kg_m3.v();
    let mut mass_add = vec![0.0_f64; nodes.len()];
    for j in 0..s_rings {
        for k in 0..sectors {
            let k2 = (k + 1) % sectors;
            let v000 = sur_bottom[j][k];
            let v100 = sur_bottom[j][k2];
            let v010 = sur_bottom[j + 1][k];
            let v110 = sur_bottom[j + 1][k2];
            let v001 = sur_top[j][k];
            let v101 = sur_top[j][k2];
            let v011 = sur_top[j + 1][k];
            let v111 = sur_top[j + 1][k2];
            let cell = [
                [v000, v100, v110, v111],
                [v000, v110, v010, v111],
                [v000, v010, v011, v111],
                [v000, v011, v001, v111],
                [v000, v001, v101, v111],
                [v000, v101, v100, v111],
            ];
            for mut t in cell {
                let v = tet_vol(&t, &nodes);
                if v.abs() < 1e-15 {
                    continue;
                }
                if v < 0.0 {
                    t.swap(1, 2);
                }
                if min_altitude(&t, &build_pos) < TET_MIN_ALTITUDE_M {
                    continue; // Kuhn sliver (see TET_MIN_ALTITUDE_M)
                }
                let v = tet_vol(&t, &nodes);
                tet_volume0.push(v);
                tet_inv_ref.push(inv_ref_of(&t, &build_pos));
                tet_gland.push(false);
                tet_surround.push(true);
                for &ni in t.iter() {
                    mass_add[ni] += v * density / 4.0;
                }
                tets.push(t);
            }
        }
    }
    for (i, m) in mass_add.iter().enumerate() {
        nodes[i].mass += m;
    }

    BreastGeom {
        nodes,
        springs,
        tip,
        surface,
        tets,
        tet_volume0,
        tet_inv_ref,
        tet_gland,
        tet_surround,
        centre,
        // Area-equivalent base radius: pi * radius^2 is the pad's
        // footprint area (the sim's per-node contact area derives
        // from it).
        radius: (rx * r_base).sqrt(),
        height: h,
    }
}

/// Garment shell geometry over one breast's surface nodes.
#[derive(Debug)]
pub struct GarmentGeom {
    /// Initial garment node positions (torso frame).
    pub pos: Vec<[f64; 3]>,
    /// Fabric springs between garment nodes (local garment indices).
    pub springs: Vec<(usize, usize, f64)>,
    /// (garment node, anchor point, rest length, stiffness, damping):
    /// support springs. Strap rests are the build distance (unloaded
    /// at build); band and shelf stays are cut short by the band
    /// ease, so the band grips from t=0 (Stage 2c Leg 2).
    pub supports: Vec<(usize, [f64; 3], f64, f64, f64)>,
}

pub fn build_garment(
    breast: &BreastGeom,
    spec: &BreastSpec,
    chest: &Chest,
    g: &Garment,
    settled: Option<&[[f64; 3]]>,
) -> GarmentGeom {
    let gap = g.fit_gap_m.v();
    let mut pos: Vec<[f64; 3]> = Vec::with_capacity(breast.surface.len());
    for &si in &breast.surface {
        let p = settled.map_or(breast.nodes[si].pos, |s| s[si]);
        let mut n = [
            p[0] - breast.centre[0],
            p[1] - breast.centre[1],
            p[2] - breast.centre[2],
        ];
        let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt().max(1e-9);
        n = [n[0] / len, n[1] / len, n[2] / len];
        pos.push([p[0] + n[0] * gap, p[1] + n[1] * gap, p[2] + n[2] * gap]);
    }
    // Fabric springs reuse the surface grid topology: recover it from
    // the breast's skin springs between surface nodes.
    let surf_index: std::collections::BTreeMap<usize, usize> = breast
        .surface
        .iter()
        .enumerate()
        .map(|(i, &si)| (si, i))
        .collect();
    // Fabric springs, pre-strained by the cup ease: the shell is
    // cut smaller than the body (the FEM's ease_cup), so the fabric
    // and the contact start pre-loaded instead of slack. The Stage
    // 2 leak probe measured why this matters: at the old unloaded
    // build, no stiffness in the existing topology moved the P4
    // ratio by more than 3.5% (mu x2, supports x5, contact x5) —
    // the load path was slack, not soft.
    let cup_rest = 1.0 - g.cup_ease.v();
    let mut springs = Vec::new();
    for sp in &breast.springs {
        if sp.law == Law::Skin {
            if let (Some(&ia), Some(&ib)) = (surf_index.get(&sp.a), surf_index.get(&sp.b)) {
                let rest = dist(pos[ia], pos[ib]) * cup_rest;
                springs.push((ia, ib, rest));
            }
        }
    }
    // The apex garment node (index 0) has no skin springs in the
    // breast topology — its connections are tissue-class — so the
    // recovered fabric grid left it a free particle: it fell out
    // of the shell during the settle in every build of record
    // (measured 2026-12-29, Leg 2 diagnosis; harmless only because
    // it is coupled to nothing). Star it to the first ring, the
    // fabric topology the grid implies.
    if pos.len() > spec.lattice.sectors as usize {
        for gi in 1..=spec.lattice.sectors as usize {
            let rest = dist(pos[0], pos[gi]) * cup_rest;
            springs.push((0, gi, rest));
        }
    }
    // Supports: band stays at the rim, shelf stays under the
    // breast, straps at the top sectors. The band line is the
    // anchor line: band_drop below the fold, on the chest wall.
    // The old band tethers anchored straight behind the rim at the
    // rim's own height, so vertical rim motion changed their
    // length only to second order — geometrically incapable of
    // carrying the vertical load to first order. Anchored below
    // the fold, the stays react the cup web's pull first-order,
    // and the pre-strained lower cup becomes the shelf the breast
    // rests in: breast -> contact -> lower-cup web -> band line
    // below and straps above (the FEM sports shell is torso-closed
    // on both sides of the breast the same way).
    let lat = &spec.lattice;
    let sectors = lat.sectors as usize;
    let wall_z = chest.pivot_depth_m.v() - 0.01;
    let band_drop = g.band_drop_m.v();
    let band_rest = 1.0 - g.band_ease.v();
    // The fold line: each sector's rim (Base zone) garment height.
    let mut rim_y: Vec<Option<f64>> = vec![None; sectors];
    for (gi, &si) in breast.surface.iter().enumerate() {
        let local = si - breast.surface[0];
        if local > 0 && breast.nodes[si].zone == Zone::Base {
            rim_y[(local - 1) % sectors] = Some(pos[gi][1]);
        }
    }
    let mut supports = Vec::new();
    for (gi, &si) in breast.surface.iter().enumerate() {
        let local = si - breast.surface[0];
        let p = pos[gi];
        if breast.nodes[si].zone == Zone::Base {
            let anchor = [p[0], p[1] - band_drop, wall_z];
            let rest = dist(p, anchor) * band_rest;
            supports.push((
                gi,
                anchor,
                rest,
                g.band_stiffness_n_m.v(),
                g.band_damping.v(),
            ));
        }
        if local > 0 {
            let s = (local - 1) % sectors;
            let theta = std::f64::consts::TAU * (s as f64) / (sectors as f64);
            if false && theta.sin() < -0.7 && breast.nodes[si].zone != Zone::Base {
                // Shelf stay: an underside node tied to the band
                // line in its own sector.
                if let Some(ry) = rim_y[s] {
                    let anchor = [p[0], ry - band_drop, wall_z];
                    let rest = dist(p, anchor) * band_rest;
                    supports.push((
                        gi,
                        anchor,
                        rest,
                        g.band_stiffness_n_m.v(),
                        g.band_damping.v(),
                    ));
                }
            }
            if theta.sin() > 0.7 {
                let anchor = [
                    breast.centre[0] * 0.6,
                    chest.centre_height_m.v() + 0.26,
                    chest.pivot_depth_m.v() - 0.02,
                ];
                let rest = dist(p, anchor);
                supports.push((
                    gi,
                    anchor,
                    rest,
                    g.strap_stiffness_n_m.v(),
                    g.strap_damping.v(),
                ));
            }
        }
    }
    GarmentGeom {
        pos,
        springs,
        supports,
    }
}
