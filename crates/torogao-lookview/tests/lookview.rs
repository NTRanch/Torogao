//! Gate tests for torogao-lookview: half validation, half adversarial.

use torogao_lookview::{
    Asset, CellOpts, Clip, Entry, Look, ViewError, compare, draw, draw_at, fixture, scrub,
};

fn opts(look: Look) -> CellOpts {
    CellOpts {
        width: 96,
        height: 96,
        look,
        outline: false,
    }
}

// ---------- validation ----------

#[test]
fn every_look_draws_the_fixture() {
    let (asset, clip) = fixture("a").unwrap();
    for look in Look::catalogue() {
        let img = draw_at(&asset, Some(&clip), 0.3, 1.0, &opts(look)).unwrap();
        assert!(
            img.covered() > 500,
            "look {} covered only {} px",
            look.label(),
            img.covered()
        );
    }
}

#[test]
fn looks_differ_from_each_other() {
    let (asset, _clip) = fixture("a").unwrap();
    let pbr = draw(&asset, &asset.verts, &opts(Look::Pbr)).unwrap();
    let cel = draw(&asset, &asset.verts, &opts(Look::Cel)).unwrap();
    let uv = draw(&asset, &asset.verts, &opts(Look::UvChecker)).unwrap();
    let nrm = draw(&asset, &asset.verts, &opts(Look::NormalMap)).unwrap();
    assert_ne!(pbr.rgb, cel.rgb);
    assert_ne!(pbr.rgb, uv.rgb);
    assert_ne!(cel.rgb, nrm.rgb);
}

#[test]
fn draw_is_deterministic() {
    let (asset, clip) = fixture("b").unwrap();
    let a = draw_at(&asset, Some(&clip), 0.45, 0.5, &opts(Look::Cel)).unwrap();
    let b = draw_at(&asset, Some(&clip), 0.45, 0.5, &opts(Look::Cel)).unwrap();
    assert_eq!(a.bmp(), b.bmp());
}

#[test]
fn scrub_zero_is_frame_zero_and_loops() {
    let (asset, clip) = fixture("a").unwrap();
    assert_eq!(scrub(&asset, &clip, 0.0, 1.0).unwrap(), clip.frames[0]);
    assert_eq!(scrub(&asset, &clip, 1.0, 1.0).unwrap(), clip.frames[0]);
}

#[test]
fn slow_motion_scales_time_exactly() {
    let (asset, clip) = fixture("c").unwrap();
    let slow = scrub(&asset, &clip, 0.8, 0.25).unwrap();
    let early = scrub(&asset, &clip, 0.2, 1.0).unwrap();
    assert_eq!(slow, early);
}

#[test]
fn compare_cells_match_solo_draws() {
    let (aa, ca) = fixture("a").unwrap();
    let (ab, cb) = fixture("b").unwrap();
    let (ac, cc) = fixture("c").unwrap();
    let o = opts(Look::UvChecker);
    let grid = compare(
        &[
            Entry {
                asset: &aa,
                clip: Some(&ca),
            },
            Entry {
                asset: &ab,
                clip: Some(&cb),
            },
            Entry {
                asset: &ac,
                clip: Some(&cc),
            },
        ],
        0.35,
        0.5,
        &o,
    )
    .unwrap();
    assert_eq!((grid.width, grid.height), (288, 96));
    let solo = draw_at(&ab, Some(&cb), 0.35, 0.5, &o).unwrap();
    for y in 0..96usize {
        for x in 0..96usize {
            let g = (y * 288 + (96 + x)) * 3;
            let s = (y * 96 + x) * 3;
            assert_eq!(
                grid.rgb[g..g + 3],
                solo.rgb[s..s + 3],
                "cell drift at {x},{y}"
            );
        }
    }
}

#[test]
fn compare_four_tiles_two_by_two() {
    let owned: Vec<(Asset, Clip)> = ["a", "b", "c", "d"]
        .iter()
        .map(|n| fixture(n).unwrap())
        .collect();
    let entries: Vec<Entry<'_>> = owned
        .iter()
        .map(|(a, c)| Entry {
            asset: a,
            clip: Some(c),
        })
        .collect();
    let grid = compare(&entries, 0.0, 1.0, &opts(Look::Clay)).unwrap();
    assert_eq!((grid.width, grid.height), (192, 192));
}

#[test]
fn outline_marks_the_frame() {
    let (asset, _clip) = fixture("a").unwrap();
    let mut o = opts(Look::Clay);
    let plain = draw(&asset, &asset.verts, &o).unwrap();
    o.outline = true;
    let outlined = draw(&asset, &asset.verts, &o).unwrap();
    assert_ne!(plain.rgb, outlined.rgb);
}

// ---------- adversarial ----------

#[test]
fn compare_refuses_out_of_range_counts() {
    let (a, c) = fixture("a").unwrap();
    let one = [Entry {
        asset: &a,
        clip: Some(&c),
    }];
    assert!(matches!(
        compare(&one, 0.0, 1.0, &opts(Look::Pbr)),
        Err(ViewError::Candidates(1))
    ));
    let owned: Vec<(Asset, Clip)> = (0..5).map(|_| fixture("a").unwrap()).collect();
    let five: Vec<Entry<'_>> = owned
        .iter()
        .map(|(a2, c2)| Entry {
            asset: a2,
            clip: Some(c2),
        })
        .collect();
    assert!(matches!(
        compare(&five, 0.0, 1.0, &opts(Look::Pbr)),
        Err(ViewError::Candidates(5))
    ));
}

#[test]
fn scrub_refuses_bad_time_and_speed() {
    let (asset, clip) = fixture("a").unwrap();
    assert!(matches!(
        scrub(&asset, &clip, f32::NAN, 1.0),
        Err(ViewError::Time(_))
    ));
    assert!(matches!(
        scrub(&asset, &clip, -1.0, 1.0),
        Err(ViewError::Time(_))
    ));
    assert!(matches!(
        scrub(&asset, &clip, 0.0, 0.0),
        Err(ViewError::Speed(_))
    ));
    assert!(matches!(
        scrub(&asset, &clip, 0.0, 99.0),
        Err(ViewError::Speed(_))
    ));
}

#[test]
fn draw_refuses_broken_assets() {
    let mut empty = fixture("a").unwrap().0;
    empty.verts.clear();
    assert!(matches!(
        draw(&empty, &[], &opts(Look::Pbr)),
        Err(ViewError::EmptyAsset)
    ));

    let mut bad_index = fixture("a").unwrap().0;
    let n = bad_index.verts.len() as u32;
    bad_index.tris[0] = n + 5;
    let pose = bad_index.verts.clone();
    assert!(matches!(
        draw(&bad_index, &pose, &opts(Look::Pbr)),
        Err(ViewError::IndexRange(_))
    ));

    let mut nan_asset = fixture("a").unwrap().0;
    nan_asset.verts[3] = [f32::NAN, 0.0, 0.0];
    let pose = nan_asset.verts.clone();
    assert!(matches!(
        draw(&nan_asset, &pose, &opts(Look::Pbr)),
        Err(ViewError::NonFinite(3))
    ));
}

#[test]
fn draw_refuses_bad_size_and_frame_mismatch() {
    let (asset, _clip) = fixture("a").unwrap();
    let mut o = opts(Look::Pbr);
    o.width = 4;
    assert!(matches!(
        draw(&asset, &asset.verts, &o),
        Err(ViewError::Size(_))
    ));

    let (asset2, mut clip2) = fixture("b").unwrap();
    clip2.frames[0].pop();
    assert!(matches!(
        scrub(&asset2, &clip2, 0.0, 1.0),
        Err(ViewError::FrameVerts { .. })
    ));
}

#[test]
fn unknown_names_fail_named() {
    assert!(matches!(
        Look::from_label("chrome"),
        Err(ViewError::Look(_))
    ));
    assert!(matches!(fixture("z"), Err(ViewError::Fixture(_))));
}
