//! CPython `repr(float)` parity vectors (the meta document's
//! float formatting contract).
use torogao_mocap_estimate::py_float_repr;

#[test]
fn repr_vectors() {
    let cases: &[(f64, &str)] = &[
        (30.0, "30.0"),
        (60.0, "60.0"),
        (29.97, "29.97"),
        (0.5, "0.5"),
        (0.1, "0.1"),
        (2.5, "2.5"),
        (100.0, "100.0"),
        (std::f64::consts::PI, "3.141592653589793"),
        (1e15, "1000000000000000.0"),
        (1e16, "1e+16"),
        (1.5e-5, "1.5e-05"),
        (0.0001, "0.0001"),
        (0.00001, "1e-05"),
        (-0.0, "-0.0"),
        (0.0, "0.0"),
        (1234567.891, "1234567.891"),
    ];
    for (v, want) in cases {
        assert_eq!(&py_float_repr(*v), want, "repr({v})");
    }
}
