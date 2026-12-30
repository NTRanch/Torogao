//! Constitutive laws in reduced (spring) form, carrying the census'd
//! behaviour of the source FEM model: 5-term Mooney-Rivlin fat law,
//! gland ratio, tension-only Cooper's-ligament law past a slack stretch,
//! and the two-stage skin law. Provenance per constant is recorded in
//! the spec's parameter table; the constants here are the census values
//! (MIT-licensed source, mechanism only — no code transplanted).

/// Mooney-Rivlin coefficients for fat, Pa (census: C10=71, C01=81,
/// C11=615, C20=630, C02=885), before the x0.235 census scale.
const MR: [f64; 5] = [71.0, 81.0, 615.0, 630.0, 885.0];

/// Uniaxial nominal stress (Pa) of the fat law at stretch `lambda`,
/// incompressible: I1 = l^2 + 2/l, I2 = 2l + 1/l^2.
/// `gland` multiplies by the spec'd gland ratio.
pub fn mooney_rivlin_stress(lambda: f64, gland: bool, fat_scale: f64, gland_ratio: f64) -> f64 {
    let l = lambda.max(1e-4);
    let i1 = l * l + 2.0 / l;
    let i2 = 2.0 * l + 1.0 / (l * l);
    let di1 = 2.0 * l - 2.0 / (l * l);
    let di2 = 2.0 - 2.0 / (l * l * l);
    let a = i1 - 3.0;
    let b = i2 - 3.0;
    let [c10, c01, c11, c20, c02] = MR;
    let mut dw = 0.0;
    dw += c10 * di1; // (1,0)
    dw += c01 * di2; // (0,1)
    dw += c11 * (b * di1 + a * di2); // (1,1)
    dw += c20 * 2.0 * a * di1; // (2,0)
    dw += c02 * 2.0 * b * di2; // (0,2)
    let mut s = dw * fat_scale;
    if gland {
        s *= gland_ratio;
    }
    s
}

/// Derivatives (dW/dI1bar, dW/dI2bar) of the same 5-term
/// Mooney-Rivlin energy at isochoric invariants `i1bar`, `i2bar`,
/// for the per-element (tet) form of the tissue law: the spring
/// form above is its uniaxial reduction, and the two must never
/// drift apart — same coefficients, same census scale, same gland
/// ratio.
pub fn mooney_rivlin_derivs(
    i1bar: f64,
    i2bar: f64,
    gland: bool,
    fat_scale: f64,
    gland_ratio: f64,
) -> (f64, f64) {
    let a = i1bar - 3.0;
    let b = i2bar - 3.0;
    let [c10, c01, c11, c20, c02] = MR;
    let mut w1 = c10 + c11 * b + 2.0 * c20 * a;
    let mut w2 = c01 + c11 * a + 2.0 * c02 * b;
    w1 *= fat_scale;
    w2 *= fat_scale;
    if gland {
        w1 *= gland_ratio;
        w2 *= gland_ratio;
    }
    (w1, w2)
}

/// Deviatoric Cauchy stress (Pa) of the same 5-term Mooney-Rivlin
/// law for a full deformation gradient `f` (row-major) — the
/// per-element form the tet solver applies. Trace-free by
/// construction (the bulk response is carried separately, as in the
/// source's Q1/P0 split). Defining identity, checked in the tests:
/// for incompressible uniaxial stretch lambda,
/// sigma_xx - sigma_yy = lambda * mooney_rivlin_stress(lambda).
pub fn mooney_rivlin_cauchy_dev(
    f: [[f64; 3]; 3],
    gland: bool,
    fat_scale: f64,
    gland_ratio: f64,
) -> [[f64; 3]; 3] {
    // B = F * F^T (symmetric).
    let mut bb = [[0.0; 3]; 3];
    for r in 0..3 {
        for c in 0..3 {
            bb[r][c] = f[r][0] * f[c][0] + f[r][1] * f[c][1] + f[r][2] * f[c][2];
        }
    }
    let tr_b = bb[0][0] + bb[1][1] + bb[2][2];
    let tr_b2: f64 = bb.iter().flatten().map(|x| x * x).sum();
    let i1 = tr_b;
    let i2 = 0.5 * (tr_b * tr_b - tr_b2);
    let det_f = f[0][0] * (f[1][1] * f[2][2] - f[1][2] * f[2][1])
        - f[0][1] * (f[1][0] * f[2][2] - f[1][2] * f[2][0])
        + f[0][2] * (f[1][0] * f[2][1] - f[1][1] * f[2][0]);
    let jc = if det_f.abs() < 1e-9 {
        1e-9f64.copysign(det_f)
    } else {
        det_f
    };
    let s_iso = jc.abs().powf(-2.0 / 3.0);
    let i1bar = s_iso * i1;
    let i2bar = s_iso * s_iso * i2;
    let (w1, w2) = mooney_rivlin_derivs(i1bar, i2bar, gland, fat_scale, gland_ratio);
    let mut bbar = [[0.0; 3]; 3];
    let mut bbar2 = [[0.0; 3]; 3];
    for r in 0..3 {
        for c in 0..3 {
            bbar[r][c] = bb[r][c] * s_iso;
        }
    }
    for r in 0..3 {
        for c in 0..3 {
            bbar2[r][c] =
                bbar[r][0] * bbar[0][c] + bbar[r][1] * bbar[1][c] + bbar[r][2] * bbar[2][c];
        }
    }
    let hydro = (w1 * i1bar + 2.0 * w2 * i2bar) / 3.0;
    let two_j = 2.0 / jc;
    let mut sigma = [[0.0; 3]; 3];
    for r in 0..3 {
        for c in 0..3 {
            sigma[r][c] = two_j * (w1 * bbar[r][c] + w2 * (i1bar * bbar[r][c] - bbar2[r][c]));
            if r == c {
                sigma[r][c] -= two_j * hydro;
            }
        }
    }
    sigma
}

/// Two-stage skin stress (Pa): soft stage k1 up to the crossover
/// stretch, stiff stage k2 beyond; compression is floored soft
/// (wrinkle floor: a membrane carries almost no compression).
pub fn skin_stress(lambda: f64, k1: f64, k2: f64, crossover: f64) -> f64 {
    if lambda >= 1.0 {
        if lambda <= crossover {
            k1 * (lambda - 1.0)
        } else {
            k1 * (crossover - 1.0) + k2 * (lambda - crossover)
        }
    } else {
        0.05 * k1 * (lambda - 1.0)
    }
}

/// Cooper's-ligament stress (Pa): zero below the slack stretch
/// (tension-only), linear above it.
pub fn ligament_stress(
    lambda: f64,
    slack: f64,
    stiffness_pa: f64,
    septum: bool,
    septum_mult: f64,
) -> f64 {
    if lambda <= slack {
        0.0
    } else {
        let k = if septum {
            stiffness_pa * septum_mult
        } else {
            stiffness_pa
        };
        k * (lambda - slack)
    }
}

/// Fabric membrane stress (Pa): tension-only, linear past rest
/// (wrinkle floor: no compressive stress at all).
pub fn fabric_stress(lambda: f64, stiffness_pa: f64) -> f64 {
    if lambda <= 1.0 {
        0.0
    } else {
        stiffness_pa * (lambda - 1.0)
    }
}
