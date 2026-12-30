//! Constitutive identity check: the per-element (tet) deviatoric
//! Cauchy stress must reduce to the spring form's uniaxial law —
//! for incompressible uniaxial stretch lambda,
//! sigma_xx - sigma_yy = lambda * mooney_rivlin_stress(lambda).
//! Also: zero stress at identity, positive shear stress in shear.
use torogao_bustphys::materials::{mooney_rivlin_cauchy_dev, mooney_rivlin_stress};

fn main() {
    let (fs, gr) = (0.235, 2.3);
    let ident = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    let s0 = mooney_rivlin_cauchy_dev(ident, false, fs, gr);
    println!(
        "identity: max|sigma| = {:.3e}",
        s0.iter().flatten().map(|x| x.abs()).fold(0.0f64, f64::max)
    );
    for lam in [0.85f64, 1.0, 1.15, 1.3, 1.6, 2.0] {
        let t = 1.0 / lam.sqrt();
        let f = [[lam, 0.0, 0.0], [0.0, t, 0.0], [0.0, 0.0, t]];
        let s = mooney_rivlin_cauchy_dev(f, false, fs, gr);
        let lhs = s[0][0] - s[1][1];
        let rhs = lam * mooney_rivlin_stress(lam, false, fs, gr);
        println!(
            "uniaxial lam={lam}: sigma_xx-sigma_yy={lhs:.2} Pa, lam*P(lam)={rhs:.2} Pa, ratio={:.4}",
            lhs / rhs
        );
    }
    // Pure shear F = [[1, g, 0], [0, 1, 0], [0, 0, 1]], J = 1.
    for g in [0.2, 0.5] {
        let f = [[1.0, g, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        let s = mooney_rivlin_cauchy_dev(f, false, fs, gr);
        println!(
            "shear g={g}: sigma_xy={:.2} Pa, sigma_xx-sigma_yy={:.2} Pa",
            s[0][1],
            s[0][0] - s[1][1]
        );
    }
}
