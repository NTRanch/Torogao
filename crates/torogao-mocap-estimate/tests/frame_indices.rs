//! `frame_indices` against vectors produced by the Python
//! original (`estimate.frame_indices`) — including the
//! round-half-to-even cases (15 fps -> 30: 0.5 -> 0, 1.5 -> 2,
//! 2.5 -> 2).

use torogao_mocap_estimate::frame_indices;

#[test]
fn identity_30_to_30() {
    let v = frame_indices(30.0, 30, 1, 90);
    assert_eq!(v, (0..90).collect::<Vec<_>>());
}

#[test]
fn downsample_60_to_30() {
    let v = frame_indices(60.0, 30, 1, 180);
    assert_eq!(v, (0..90).map(|k| 2 * k).collect::<Vec<_>>());
}

#[test]
fn upsample_24_to_30() {
    let v = frame_indices(24.0, 30, 1, 100);
    let expected: Vec<i64> = vec![
        0, 1, 2, 2, 3, 4, 5, 6, 6, 7, 8, 9, 10, 10, 11, 12, 13, 14, 14, 15, 16, 17, 18, 18, 19, 20,
        21, 22, 22, 23, 24, 25, 26, 26, 27, 28, 29, 30, 30, 31, 32, 33, 34, 34, 35, 36, 37, 38, 38,
        39, 40, 41, 42, 42, 43, 44, 45, 46, 46, 47, 48, 49, 50, 50, 51, 52, 53, 54, 54, 55, 56, 57,
        58, 58, 59, 60, 61, 62, 62, 63, 64, 65, 66, 66, 67, 68, 69, 70, 70, 71, 72, 73, 74, 74, 75,
        76, 77, 78, 78, 79, 80, 81, 82, 82, 83, 84, 85, 86, 86, 87, 88, 89, 90, 90, 91, 92, 93, 94,
        94, 95, 96, 97, 98, 98, 99,
    ];
    assert_eq!(v, expected);
}

#[test]
fn half_even_rounding() {
    let v = frame_indices(15.0, 30, 1, 10);
    assert_eq!(
        v,
        vec![0, 0, 1, 2, 2, 2, 3, 4, 4, 4, 5, 6, 6, 6, 7, 8, 8, 8, 9, 9]
    );
}

#[test]
fn downsample_120_to_30() {
    let v = frame_indices(120.0, 30, 1, 400);
    assert_eq!(v, (0..100).map(|k| 4 * k).collect::<Vec<_>>());
}

#[test]
fn ntsc_2997() {
    let v = frame_indices(29.97, 30, 1, 300);
    assert_eq!(v.len(), 300);
    assert_eq!(v, (0..300).collect::<Vec<_>>());
}
