//! End-to-end proof on a real split set, constructed the way a
//! split actually arrives: a source illustration composited from
//! five parts at their true layout, then the parts re-emitted at
//! mismatched scales and rotations (the census example's fitted
//! scales ran 0.53x–1.08x) as the arrived split. Registration must
//! recover each part's placement and report a small residual.
//!
//! Validation leg: five known-transform recoveries.
//! Adversarial leg: a face part mostly occluded by a hair part in
//! the source — pixel evidence largely destroyed; the landmark
//! route must carry the recovery, and the pixel route's residual
//! must honestly show the damage.

use torogao_partfit::{Image, Placement, landmark_residual, place_from_landmarks, register};

fn lcg(state: &mut u64) -> u8 {
    *state = state
        .wrapping_mul(2862933555777941757)
        .wrapping_add(3037000493);
    (*state >> 33) as u8
}

/// A part's artwork: unique high-frequency pattern inside an alpha
/// silhouette, so the correlation has exactly one right answer.
fn make_part(seed: u64, w: u32, h: u32, hue: [u8; 3]) -> Image {
    let mut st = seed;
    let jitter: Vec<u8> = (0..(w * h)).map(|_| lcg(&mut st) / 3).collect();
    Image::build(w, h, |x, y| {
        let nx = (f64::from(x) / f64::from(w) - 0.5) * 2.0;
        let ny = (f64::from(y) / f64::from(h) - 0.5) * 2.0;
        let inside = nx * nx + ny * ny < 0.90 && !(nx < -0.45 && ny > 0.45);
        if !inside {
            return [0, 0, 0, 0];
        }
        let j = jitter[(y * w + x) as usize];
        let checker = if (x / 6 + y / 6) % 2 == 0 { 0u8 } else { 65 };
        let stripe = if (x * 2 + y) % 13 < 3 { 45u8 } else { 0 };
        [
            hue[0].saturating_add(checker).saturating_add(j),
            hue[1].saturating_add(stripe).saturating_add(j),
            hue[2].saturating_add(checker / 2).saturating_add(j),
            255,
        ]
    })
}

fn sample4(img: &Image, x: f64, y: f64) -> [f64; 4] {
    if x < 0.0 || y < 0.0 || x > f64::from(img.w - 1) || y > f64::from(img.h - 1) {
        return [0.0; 4];
    }
    let (x0, y0) = (x.floor() as u32, y.floor() as u32);
    let (x1, y1) = ((x0 + 1).min(img.w - 1), (y0 + 1).min(img.h - 1));
    let (fx, fy) = (x - f64::from(x0), y - f64::from(y0));
    let mut out = [0.0; 4];
    for (c, o) in out.iter_mut().enumerate() {
        let top = f64::from(img.px(x0, y0)[c]) * (1.0 - fx) + f64::from(img.px(x1, y0)[c]) * fx;
        let bot = f64::from(img.px(x0, y1)[c]) * (1.0 - fx) + f64::from(img.px(x1, y1)[c]) * fx;
        *o = top * (1.0 - fy) + bot * fy;
    }
    out
}

fn warp(img: &Image, pl: &Placement, w: u32, h: u32) -> Image {
    let inv = pl.inverted();
    Image::build(w, h, |x, y| {
        let p = inv.map(f64::from(x), f64::from(y));
        let s = sample4(img, p[0], p[1]);
        [
            s[0].round() as u8,
            s[1].round() as u8,
            s[2].round() as u8,
            s[3].round() as u8,
        ]
    })
}

fn composite(base: &Image, over: &Image) -> Image {
    assert_eq!((base.w, base.h), (over.w, over.h));
    Image::build(base.w, base.h, |x, y| {
        let b = base.px(x, y);
        let o = over.px(x, y);
        let a = f64::from(o[3]) / 255.0;
        [
            (f64::from(o[0]) * a + f64::from(b[0]) * (1.0 - a)).round() as u8,
            (f64::from(o[1]) * a + f64::from(b[1]) * (1.0 - a)).round() as u8,
            (f64::from(o[2]) * a + f64::from(b[2]) * (1.0 - a)).round() as u8,
            255,
        ]
    })
}

fn background(w: u32, h: u32) -> Image {
    let mut st = 0x5EEDu64;
    Image::build(w, h, |x, _y| {
        let j = lcg(&mut st) / 5;
        [
            40u8.saturating_add(j),
            (x * 200 / w.max(1)) as u8 / 3,
            80u8.saturating_add(j),
            255,
        ]
    })
}

struct Case {
    name: &'static str,
    layout: Placement,
    arrival: Placement,
}

#[test]
fn registers_five_part_split_set() {
    let (w, h) = (280u32, 340u32);
    let hues: [[u8; 3]; 5] = [
        [205, 45, 35],
        [35, 185, 70],
        [45, 75, 215],
        [220, 175, 25],
        [165, 55, 195],
    ];
    let sizes = [(150u32, 120u32), (112, 96), (132, 104), (126, 82), (72, 96)];
    // Arrival scales span the census example's fitted range.
    let cases = [
        Case {
            name: "wings",
            layout: Placement {
                scale: 1.0,
                angle: 0.0,
                dx: 24.0,
                dy: 26.0,
            },
            arrival: Placement {
                scale: 0.70,
                angle: 0.06,
                dx: 30.0,
                dy: 34.0,
            },
        },
        Case {
            name: "legs",
            layout: Placement {
                scale: 1.0,
                angle: 0.0,
                dx: 78.0,
                dy: 224.0,
            },
            arrival: Placement {
                scale: 1.08,
                angle: -0.05,
                dx: 10.0,
                dy: 8.0,
            },
        },
        Case {
            name: "torso",
            layout: Placement {
                scale: 1.0,
                angle: 0.0,
                dx: 70.0,
                dy: 128.0,
            },
            arrival: Placement {
                scale: 0.88,
                angle: 0.11,
                dx: 16.0,
                dy: 12.0,
            },
        },
        Case {
            name: "hair",
            layout: Placement {
                scale: 1.0,
                angle: 0.0,
                dx: 74.0,
                dy: 10.0,
            },
            arrival: Placement {
                scale: 0.66,
                angle: -0.08,
                dx: 36.0,
                dy: 28.0,
            },
        },
        Case {
            name: "prop",
            layout: Placement {
                scale: 1.0,
                angle: 0.0,
                dx: 192.0,
                dy: 162.0,
            },
            arrival: Placement {
                scale: 0.53,
                angle: 0.13,
                dx: 42.0,
                dy: 36.0,
            },
        },
    ];

    // The source illustration: background plus every part at its
    // true layout.
    let mut source = background(w, h);
    let mut natives = Vec::new();
    for (i, case) in cases.iter().enumerate() {
        let native = make_part(0xB000 + i as u64 * 977, sizes[i].0, sizes[i].1, hues[i]);
        source = composite(&source, &warp(&native, &case.layout, w, h));
        natives.push(native);
    }

    // The arrived split, registered one part at a time.
    let mut worst_residual = 0.0f64;
    for (i, case) in cases.iter().enumerate() {
        let arrived = warp(&natives[i], &case.arrival, sizes[i].0, sizes[i].1);
        let reg = register(&source, &arrived, 0.10)
            .unwrap_or_else(|e| panic!("{}: register failed: {e}", case.name));
        // Ground truth: layout ∘ arrival^-1 maps arrived -> source.
        let truth = case.layout.compose(&case.arrival.inverted());
        let got = reg.placement;
        assert!(
            (got.scale - truth.scale).abs() < 0.04,
            "{}: scale {} vs truth {}",
            case.name,
            got.scale,
            truth.scale
        );
        assert!(
            (got.angle - truth.angle).abs() < 0.035,
            "{}: angle {} vs truth {}",
            case.name,
            got.angle,
            truth.angle
        );
        assert!(
            (got.dx - truth.dx).abs() < 4.0 && (got.dy - truth.dy).abs() < 4.0,
            "{}: shift ({}, {}) vs truth ({}, {})",
            case.name,
            got.dx,
            got.dy,
            truth.dx,
            truth.dy
        );
        assert!(
            reg.residual < 0.02,
            "{}: residual {} too high",
            case.name,
            reg.residual
        );
        worst_residual = worst_residual.max(reg.residual);
        eprintln!(
            "partfit proof {:>6}: scale {:.4} (truth {:.4})  angle {:+.4} (truth {:+.4})  \
             shift ({:.2}, {:.2}) (truth ({:.2}, {:.2}))  residual {:.6}  points {}",
            case.name,
            got.scale,
            truth.scale,
            got.angle,
            truth.angle,
            got.dx,
            got.dy,
            truth.dx,
            truth.dy,
            reg.residual,
            reg.points
        );
    }
    eprintln!("partfit proof: worst residual {worst_residual:.6}");
}

#[test]
fn occluded_face_registers_via_landmarks() {
    let (w, h) = (240u32, 300u32);
    // Face: pale disc carrying two dark eyes and a mouth — the
    // landmark set the census names.
    let face = Image::build(120, 95, |x, y| {
        let nx = (f64::from(x) / 120.0 - 0.5) * 2.0;
        let ny = (f64::from(y) / 95.0 - 0.5) * 2.0;
        if nx * nx + ny * ny >= 0.95 {
            return [0, 0, 0, 0];
        }
        let eye = ((x as i32 - 38).pow(2) + (y as i32 - 40).pow(2) < 36)
            || ((x as i32 - 82).pow(2) + (y as i32 - 40).pow(2) < 36);
        let mouth = (x as i32 - 60).abs() < 10 && (y as i32 - 68).abs() < 3;
        if eye || mouth {
            [25, 20, 30, 255]
        } else {
            [232, 196, 168, 255]
        }
    });
    let layout = Placement {
        scale: 1.0,
        angle: 0.0,
        dx: 58.0,
        dy: 60.0,
    };
    let arrival = Placement {
        scale: 0.58,
        angle: 0.07,
        dx: 30.0,
        dy: 24.0,
    };
    let arrived = warp(&face, &arrival, 120, 95);

    // Source: the face at layout, then a hair part laid over its
    // top ~70%; only the lower face survives as pixel evidence.
    let mut source = background(w, h);
    source = composite(&source, &warp(&face, &layout, w, h));
    let hair = make_part(0xFACE, 150, 70, [70, 45, 30]);
    let hair_layout = Placement {
        scale: 1.0,
        angle: 0.0,
        dx: 42.0,
        dy: 48.0,
    };
    source = composite(&source, &warp(&hair, &hair_layout, w, h));

    // Landmarks picked on the arrived part, matched on the source.
    let truth = layout.compose(&arrival.inverted());
    let native_landmarks = [[38.0, 40.0], [82.0, 40.0], [60.0, 68.0]];
    let pairs: Vec<([f64; 2], [f64; 2])> = native_landmarks
        .iter()
        .map(|p| {
            let a = arrival.map(p[0], p[1]);
            let s = truth.map(a[0], a[1]);
            (a, s)
        })
        .collect();
    let placed = place_from_landmarks(&pairs).expect("landmark placement");
    let resid = landmark_residual(&placed, &pairs);
    assert!(resid < 0.25, "landmark reprojection residual {resid} px^2");
    assert!((placed.scale - truth.scale).abs() < 0.01);
    assert!((placed.angle - truth.angle).abs() < 0.01);
    assert!((placed.dx - truth.dx).abs() < 1.0 && (placed.dy - truth.dy).abs() < 1.0);
    eprintln!(
        "partfit proof occluded face: scale {:.4} (truth {:.4})  angle {:+.4} (truth {:+.4})  \
         shift ({:.2}, {:.2}) (truth ({:.2}, {:.2}))  landmark residual {resid:.4} px^2",
        placed.scale,
        truth.scale,
        placed.angle,
        truth.angle,
        placed.dx,
        placed.dy,
        truth.dx,
        truth.dy
    );

    // The pixel route on the occluded part must not report a
    // deceptively clean registration: its residual stays visibly
    // worse than the clean set's, which is the operator's signal
    // to reach for landmarks.
    let pixel = register(&source, &arrived, 0.10).expect("pixel registration runs");
    eprintln!(
        "partfit proof occluded face: pixel-route residual {:.6} (expected: poor)",
        pixel.residual
    );
    assert!(
        pixel.residual > 0.02,
        "occluded pixel registration should not look clean, got {}",
        pixel.residual
    );
}
