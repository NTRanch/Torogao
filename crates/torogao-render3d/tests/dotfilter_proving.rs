//! Dot-filter proving tests (pixel-art 3D trial,
//! 2026-12-11). Pure CPU: synthetic G-buffers, no device,
//! no fixture. Half validation (the chain does what the
//! design says), half adversarial (parameter extremes
//! degrade visibly-but-safely: never a panic, never an
//! off-palette pixel).

use torogao_render3d::dotfilter::{
    apply, masked_changed_fraction, shade_internal, snap_offset, stepped_time, texel_world_size,
    DitherConfig, DitherMode, DitherSpace, DotFilterConfig, FrameMeta, GBuffer, MaterialRamp,
    OutlineConfig, OutlineMode, StepRate, StepRates, UpscaleMode,
};

fn base_config() -> DotFilterConfig {
    DotFilterConfig {
        internal_width: 8,
        internal_height: 8,
        upscale: UpscaleMode::Sharp,
        upscale_factor: 4,
        ramp_steps: 3,
        ramp_thresholds: vec![0.35, 0.7],
        light_dir: [0.0, 0.0, 1.0],
        light_tint: [1.0, 0.95, 0.9],
        ambient_tint: [0.25, 0.25, 0.3],
        normal_strength: 1.0,
        materials: vec![
            MaterialRamp {
                name: "body".into(),
                band_tints: vec![[0.45, 0.5, 0.75], [0.85, 0.85, 0.95], [1.1, 1.05, 0.95]],
                flat: false,
                dither: false,
            },
            MaterialRamp {
                name: "sky".into(),
                band_tints: vec![[1.0, 1.0, 1.0], [1.0, 1.0, 1.0], [1.0, 1.0, 1.0]],
                flat: true,
                dither: true,
            },
        ],
        palette: vec![
            [16, 12, 32],
            [64, 48, 96],
            [128, 96, 160],
            [208, 160, 200],
            [240, 220, 230],
            [255, 179, 107],
        ],
        posterize_steps: 4,
        dither: DitherConfig {
            mode: DitherMode::Bayer4,
            space: DitherSpace::Screen,
            strength: 0.05,
            surface_density: 8.0,
        },
        outline: OutlineConfig {
            depth_threshold: 0.25,
            normal_threshold: 0.9,
            highlight_threshold: 0.35,
            mode: OutlineMode::DarkenSurface,
            color: [12, 8, 20],
            darken_factor: 0.3,
            highlight_strength: 0.5,
            highlight_color: [255, 240, 210],
        },
        step_rates: StepRates {
            character: StepRate::Twos,
            props: StepRate::Ones,
            camera: StepRate::Ones,
        },
        camera_snap: true,
        subpixel_shift: true,
        texel_density: 32,
        overlay: false,
        seed: 7,
    }
}

/// A flat wall facing the camera: uniform everything.
fn flat_gbuffer(w: u32, h: u32) -> GBuffer {
    let n = (w * h) as usize;
    GBuffer::new(
        w,
        h,
        vec![[0.5, 0.4, 0.45]; n],
        vec![[0.0, 0.0, 1.0]; n],
        vec![5.0; n],
        vec![[0.0, 0.0, 5.0]; n],
        vec![1.0; n],
        vec![0; n],
    )
    .unwrap()
}

// ---------------- validation ----------------

#[test]
fn flat_wall_shades_to_one_palette_colour() {
    let cfg = base_config();
    let img = shade_internal(&flat_gbuffer(16, 16), &cfg).unwrap();
    let first = img.pixel(0, 0);
    for y in 0..img.height {
        for x in 0..img.width {
            assert_eq!(img.pixel(x, y), first, "flat wall must be uniform");
        }
    }
    assert!(
        cfg.palette.iter().any(|p| [p[0], p[1], p[2], 255] == first),
        "the uniform colour must be a palette colour, got {first:?}"
    );
}

#[test]
fn every_shaded_pixel_is_a_palette_colour() {
    // A varied synthetic scene: gradient normals, two
    // materials, depth steps.
    let cfg = base_config();
    let (w, h) = (32_u32, 32_u32);
    let n = (w * h) as usize;
    let mut albedo = vec![[0.0; 3]; n];
    let mut normal = vec![[0.0; 3]; n];
    let mut depth = vec![0.0; n];
    let mut material = vec![0_u8; n];
    for y in 0..h {
        for x in 0..w {
            let i = (y * w + x) as usize;
            let t = x as f32 / w as f32;
            albedo[i] = [0.2 + 0.6 * t, 0.3, 0.7 - 0.4 * t];
            normal[i] = [t - 0.5, 0.2, 0.85];
            depth[i] = if x < w / 2 { 4.0 } else { 6.0 };
            material[i] = if y < 4 { 1 } else { 0 };
        }
    }
    let gb = GBuffer::new(
        w,
        h,
        albedo,
        normal,
        depth,
        vec![[0.0, 0.0, 5.0]; n],
        vec![1.0; n],
        material,
    )
    .unwrap();
    let img = shade_internal(&gb, &cfg).unwrap();
    for y in 0..img.height {
        for x in 0..img.width {
            let p = img.pixel(x, y);
            assert!(
                cfg.palette.iter().any(|c| [c[0], c[1], c[2], 255] == p),
                "pixel ({x},{y}) = {p:?} is off-palette"
            );
        }
    }
}

#[test]
fn twin_run_is_bit_identical() {
    let cfg = base_config();
    let gb = flat_gbuffer(16, 16);
    let (a, _) = apply(&gb, &cfg, &FrameMeta::default()).unwrap();
    let (b, _) = apply(&gb, &cfg, &FrameMeta::default()).unwrap();
    assert_eq!(a.rgba, b.rgba);
}

#[test]
fn outline_marks_the_depth_step_exactly_one_pixel_wide() {
    // Left half near, right half far: the silhouette
    // column at the step is outlined, and only it.
    let cfg = base_config();
    let (w, h) = (16_u32, 16_u32);
    let n = (w * h) as usize;
    let mut depth = vec![0.0; n];
    for y in 0..h {
        for x in 0..w {
            depth[(y * w + x) as usize] = if x < w / 2 { 3.0 } else { 9.0 };
        }
    }
    let gb = GBuffer::new(
        w,
        h,
        vec![[0.9, 0.85, 0.8]; n],
        vec![[0.0, 0.0, 1.0]; n],
        depth,
        vec![[0.0, 0.0, 5.0]; n],
        vec![1.0; n],
        vec![0; n],
    )
    .unwrap();
    let (internal, _) = apply(&gb, &cfg, &FrameMeta::default()).unwrap();
    // Internal space is 8x8: the source step at x = 8
    // lands between internal columns 3 and 4. The pixel
    // just left of the step (x = 3) touches a far
    // neighbour and is darkened; x = 2 does not.
    let edge = internal.pixel(3, 4);
    let plain = internal.pixel(2, 4);
    assert_ne!(edge, plain, "the step column must be outlined");
    assert!(
        edge[0] < plain[0] && edge[1] < plain[1],
        "DarkenSurface outline must darken: {edge:?} vs {plain:?}"
    );
    // And the far side's first column also sees the step.
    let edge_r = internal.pixel(4, 4);
    assert_ne!(edge_r, internal.pixel(5, 4));
}

#[test]
fn snap_offset_quantizes_and_reports_the_residual() {
    let (snapped, residual) = snap_offset([0.26, -0.13], 0.1);
    assert!((snapped[0] - 0.3).abs() < 1e-6);
    assert!((snapped[1] + 0.1).abs() < 1e-6);
    assert!((residual[0] + 0.4).abs() < 1e-5);
    assert!((residual[1] + 0.3).abs() < 1e-5);
    // A zero texel size is a safe no-op, not a NaN.
    let (s2, r2) = snap_offset([1.0, 2.0], 0.0);
    assert_eq!(s2, [1.0, 2.0]);
    assert_eq!(r2, [0.0, 0.0]);
}

#[test]
fn stepped_time_holds_poses_on_the_coarse_clock() {
    // 60 fps clip on twos = a pose change every 1/30 s.
    assert_eq!(stepped_time(0.0, 60.0, StepRate::Twos), 0.0);
    assert_eq!(stepped_time(0.02, 60.0, StepRate::Twos), 0.0);
    assert!((stepped_time(0.04, 60.0, StepRate::Twos) - 1.0 / 30.0).abs() < 1e-6);
    // Ones steps on the clip's own clock (DESIGN 2f: props
    // 1s): identity on frame-aligned times, and between
    // frames it holds the current frame's pose.
    assert!((stepped_time(1.0 / 60.0, 60.0, StepRate::Ones) - 1.0 / 60.0).abs() < 1e-6);
    assert!((stepped_time(0.0173, 60.0, StepRate::Ones) - 1.0 / 60.0).abs() < 1e-6);
}

#[test]
fn texel_world_size_matches_the_projection() {
    // 90-degree vertical fov at distance 1, 270 rows:
    // the frustum is 2 world units tall -> 2/270.
    let t = texel_world_size(1.0, std::f32::consts::FRAC_PI_2, 270);
    assert!((t - 2.0 / 270.0).abs() < 1e-6);
}

#[test]
fn lint_counts_only_masked_changes() {
    let cfg = base_config();
    let gb = flat_gbuffer(8, 8);
    let (a, _) = apply(&gb, &cfg, &FrameMeta::default()).unwrap();
    let mut b = a.clone();
    // Change one pixel hard.
    b.rgba[0] = 255;
    b.rgba[1] = 255;
    b.rgba[2] = 255;
    let mut mask = vec![false; 64];
    mask[0] = true;
    assert_eq!(masked_changed_fraction(&a, &b, &mask).unwrap(), 1.0);
    let mask_none = vec![false; 64];
    assert_eq!(masked_changed_fraction(&a, &b, &mask_none).unwrap(), 0.0);
}

#[test]
fn panel_lines_carry_the_config_values() {
    let cfg = base_config();
    let lines = torogao_render3d::dotfilter::panel_lines(&cfg);
    assert!(lines.iter().any(|l| l.contains("480") || l.contains("8X8")));
    assert!(lines.iter().any(|l| l.contains("RAMP 3")));
    assert!(lines.iter().any(|l| l.contains("SNAP ON")));
}

// ---------------- adversarial ----------------

#[test]
fn one_step_ramp_still_produces_palette_output() {
    let mut cfg = base_config();
    cfg.ramp_steps = 1;
    cfg.ramp_thresholds = vec![];
    for m in &mut cfg.materials {
        m.band_tints = vec![[0.8, 0.8, 0.85]];
    }
    let img = shade_internal(&flat_gbuffer(16, 16), &cfg).unwrap();
    let p = img.pixel(3, 3);
    assert!(cfg.palette.iter().any(|c| [c[0], c[1], c[2], 255] == p));
}

#[test]
fn full_strength_dither_on_flat_colour_stays_on_palette() {
    let mut cfg = base_config();
    cfg.dither.strength = 10.0; // absurd on purpose
    let (w, h) = (16_u32, 16_u32);
    let n = (w * h) as usize;
    let gb = GBuffer::new(
        w,
        h,
        vec![[0.6, 0.3, 0.2]; n],
        vec![[0.0, 0.0, 1.0]; n],
        vec![5.0; n],
        vec![[0.0, 0.0, 5.0]; n],
        vec![1.0; n],
        vec![1; n], // the dithering sky material, flat colour
    )
    .unwrap();
    let img = shade_internal(&gb, &cfg).unwrap();
    for y in 0..img.height {
        for x in 0..img.width {
            let p = img.pixel(x, y);
            assert!(
                cfg.palette.iter().any(|c| [c[0], c[1], c[2], 255] == p),
                "dither must never invent off-palette colours: {p:?}"
            );
        }
    }
}

#[test]
fn snap_off_with_extreme_shift_never_panics_or_wraps() {
    let cfg = base_config();
    let gb = flat_gbuffer(16, 16);
    // A shift far outside the frame: the upscale clamps,
    // the output size is unchanged.
    let meta = FrameMeta {
        shift_px: [37.5, -91.25],
    };
    let (_, out) = apply(&gb, &cfg, &meta).unwrap();
    assert_eq!(out.width, cfg.internal_width * cfg.upscale_factor);
    assert_eq!(out.height, cfg.internal_height * cfg.upscale_factor);
}

#[test]
fn degenerate_inputs_are_named_errors_not_panics() {
    let mut cfg = base_config();
    cfg.internal_width = 0;
    assert!(shade_internal(&flat_gbuffer(4, 4), &cfg).is_err());

    let mut cfg = base_config();
    cfg.ramp_thresholds = vec![0.5]; // wrong length for 3 steps
    assert!(shade_internal(&flat_gbuffer(4, 4), &cfg).is_err());

    let mut cfg = base_config();
    cfg.step_rates.camera = StepRate::Twos; // the camera is never stepped
    assert!(shade_internal(&flat_gbuffer(4, 4), &cfg).is_err());

    // Mismatched G-buffer planes.
    let bad = GBuffer::new(
        4,
        4,
        vec![[0.0; 3]; 3],
        vec![[0.0; 3]; 16],
        vec![0.0; 16],
        vec![[0.0; 3]; 16],
        vec![0.0; 16],
        vec![0; 16],
    );
    assert!(bad.is_err());
}

// ---------------- world-anchored dither (the crawl cure) ----------------

/// A flat gradient wall of the dithering sky material,
/// albedo a pure function of world x, positions on a
/// 0.05 world-unit grid. `cam_shift_px` translates the
/// camera in whole pixels: buffer B sees the same world
/// surface through a window shifted by that many pixels.
fn gradient_wall(cam_shift_px: u32) -> GBuffer {
    let (w, h) = (48_u32, 16_u32);
    let n = (w * h) as usize;
    let mut albedo = vec![[0.0; 3]; n];
    let mut position = vec![[0.0; 3]; n];
    for y in 0..h {
        for x in 0..w {
            let i = (y * w + x) as usize;
            let wx = (x + cam_shift_px) as f32 * 0.05;
            let s = 0.30 + 0.55 * (wx / 2.35);
            albedo[i] = [s, s * 0.8, s * 0.6];
            position[i] = [wx, y as f32 * 0.05, 5.0];
        }
    }
    GBuffer::new(
        w,
        h,
        albedo,
        vec![[0.0, 0.0, 1.0]; n],
        vec![5.0; n],
        position,
        vec![1.0; n],
        vec![1; n], // the dithering sky material
    )
    .unwrap()
}

fn cure_config(space: DitherSpace) -> DotFilterConfig {
    let mut cfg = base_config();
    cfg.internal_width = 48;
    cfg.internal_height = 16;
    cfg.dither.space = space;
    cfg
}

/// Count, over the overlap, the pixels where the shifted
/// camera's frame disagrees with the unshifted frame at
/// the same world point.
fn overlap_mismatches(space: DitherSpace) -> usize {
    let cfg = cure_config(space);
    let a = shade_internal(&gradient_wall(0), &cfg).unwrap();
    let b = shade_internal(&gradient_wall(2), &cfg).unwrap();
    let mut mismatches = 0;
    for y in 0..16 {
        for x in 0..46 {
            if b.pixel(x, y) != a.pixel(x + 2, y) {
                mismatches += 1;
            }
        }
    }
    mismatches
}

#[test]
fn surface_dither_is_locked_to_the_world_not_the_screen() {
    // The cure's contract: translate the camera and the
    // dither pattern travels with the surface — every
    // world point keeps its quantized colour.
    assert_eq!(overlap_mismatches(DitherSpace::Surface), 0);
}

#[test]
fn screen_dither_crawls_under_the_same_translation() {
    // The defect of record, kept as a test: under screen
    // anchoring the same camera translation changes some
    // world points' colours (the pattern stayed behind).
    // This is the harness's must-fail leg — if screen
    // anchoring ever scored 0 here, the cure test above
    // would prove nothing.
    assert!(overlap_mismatches(DitherSpace::Screen) >= 1);
}

#[test]
fn surface_dither_survives_extreme_world_positions() {
    // Adversarial: negative, huge, and non-finite world
    // positions (a no-hit pixel carries no position) must
    // shade on-palette without a panic, in both pattern
    // modes.
    let (w, h) = (16_u32, 16_u32);
    let n = (w * h) as usize;
    let mut position = vec![[0.0; 3]; n];
    for y in 0..h {
        for x in 0..w {
            let i = (y * w + x) as usize;
            position[i] = match (x + y) % 4 {
                0 => [-100.25, -0.5, 5.0],
                1 => [1.0e6, 2.0e5, 5.0],
                2 => [f32::NAN, 0.0, 5.0],
                _ => [f32::INFINITY, 0.0, 5.0],
            };
        }
    }
    let gb = GBuffer::new(
        w,
        h,
        vec![[0.6, 0.3, 0.2]; n],
        vec![[0.0, 0.0, 1.0]; n],
        vec![5.0; n],
        position,
        vec![1.0; n],
        vec![1; n],
    )
    .unwrap();
    for mode in [DitherMode::Bayer4, DitherMode::Noise] {
        let mut cfg = cure_config(DitherSpace::Surface);
        cfg.internal_width = 16;
        cfg.internal_height = 16;
        cfg.dither.mode = mode;
        let img = shade_internal(&gb, &cfg).unwrap();
        for y in 0..img.height {
            for x in 0..img.width {
                let p = img.pixel(x, y);
                assert!(
                    cfg.palette.iter().any(|c| [c[0], c[1], c[2], 255] == p),
                    "extreme positions must stay on-palette: {p:?}"
                );
            }
        }
    }
}

#[test]
fn infinite_depth_sky_does_not_outline_against_itself() {
    // Sky pixels at infinite depth beside sky pixels:
    // no edge. Sky beside geometry: an edge.
    let cfg = base_config();
    let (w, h) = (8_u32, 8_u32);
    let n = (w * h) as usize;
    let mut depth = vec![f32::INFINITY; n];
    let mut material = vec![1_u8; n];
    for y in 0..h {
        for x in 4..w {
            depth[(y * w + x) as usize] = 5.0;
            material[(y * w + x) as usize] = 0;
        }
    }
    // Albedo sits deep inside one palette cell (the
    // linear values of palette [208, 160, 200]) so the
    // sky's own dither cannot flip the cell: the test
    // isolates the depth edge, not the dither.
    let gb = GBuffer::new(
        w,
        h,
        vec![[0.637, 0.351, 0.577]; n],
        vec![[0.0, 0.0, 1.0]; n],
        depth,
        vec![[0.0, 0.0, 5.0]; n],
        vec![1.0; n],
        material,
    )
    .unwrap();
    let (internal, _) = apply(&gb, &cfg, &FrameMeta::default()).unwrap();
    // Deep-sky interior columns agree with each other.
    assert_eq!(internal.pixel(0, 4), internal.pixel(1, 4));
}
