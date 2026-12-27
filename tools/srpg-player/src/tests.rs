//! Gates for the srpg-player: crypto vectors (RFC + the Dominant
//! Tale seat's ground truth), the measured formula controls (from
//! the title RE record §3 and the playgate record's control runs),
//! the container gate on the real extracted tree (SRPG_TREE), and
//! the pack play gate (twin-run deterministic).

use super::crypto::*;
use super::tactics::*;
use super::*;

fn unhex(s: &str) -> Vec<u8> {
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect()
}

#[test]
fn md5_rfc_and_seat_vectors() {
    assert_eq!(hex(&md5(b"")), "d41d8cd98f00b204e9800998ecf8427e");
    assert_eq!(hex(&md5(b"abc")), "900150983cd24fb0d6963f7d28e17f72");
    assert_eq!(
        hex(&md5(&utf16le_bytes("_du"))),
        "5d18c0f6b9d2b5f0decc1c54cac30428"
    );
    assert_eq!(
        hex(&md5(&project_rc4_key_bytes())),
        "004e8ec9234705fbaeb7452cab2e70e5"
    );
}

#[test]
fn rc4_seat_vector() {
    // The seat vector's key is the derived key itself (in the .srk
    // path that key is MD5 of the resource key); RC4 runs under it
    // directly.
    let key = unhex("1197eb5d9b92a9b6e35d133f72d16389");
    let pt = unhex(
        "fffbd044000054ec7fbc31e36670a06ff7863cd8ce16adfefac919f5c2a1c01f4183633800902088158bea357b3bf7efe3d29af4cdf74bff7f0dfc7dc7dfff7e",
    );
    let ct = unhex(
        "60875dfc43ba85dcc6e03f57cb34fb694b983ed59f2003fc76c5a2d85a2c87b49f9a5e3e3a2070792a1d29447e61a5b263181c40569831b710c0d845b8a62e77",
    );
    assert_eq!(rc4(&key, &pt), ct);
    // RC4 is an involution under the same key.
    assert_eq!(rc4(&key, &ct), pt);
}

#[test]
fn rc2_ecb_seat_vectors() {
    // (key, eff, plaintext, ciphertext) from the seat vectors,
    // themselves RFC 2268 appendix cases plus the estate keys.
    let cases: [(&str, u32, &str, &str); 6] = [
        (
            "5d18c0f6b9d2b5f0decc1c54cac30428",
            128,
            "fb127d71eab14f19",
            "fd35098607a1df8f",
        ),
        (
            "0000000000000000",
            128,
            "0000000000000000",
            "81b4ce4e4714989f",
        ),
        (
            "ffffffffffffffff",
            64,
            "ffffffffffffffff",
            "278b27e42e2f0d49",
        ),
        (
            "3000000000000000",
            64,
            "1000000000000001",
            "30649edf9be7d2c2",
        ),
        (
            "88bca90e90875a7f0f79c384627bafb2",
            128,
            "2269552ab0f85ca6",
            "536efd2d89e12a73",
        ),
        (
            "0102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f20",
            128,
            "2269552ab0f85ca6",
            "31a4472f0fd3c12f",
        ),
    ];
    for (key, eff, pt, ct) in cases {
        let k = rc2_expand(&unhex(key), eff);
        let enc = rc2_encrypt_block(&k, &unhex(pt));
        assert_eq!(hex(&enc), ct, "encrypt eff={eff}");
        let dec = rc2_decrypt_block(&k, &unhex(ct));
        assert_eq!(hex(&dec), pt, "decrypt eff={eff}");
    }
}

#[test]
fn rc2_cbc_language_vector_first_blocks() {
    // The seat's language.dat vector: RC2-CBC (EVS key, eff 128,
    // zero IV) decrypts to a block starting fd35098607a1df8f's
    // inverse — the plaintext block fb127d71eab14f19 followed by
    // "Open Project" in UTF-16LE.
    let ct = unhex("fd35098607a1df8f");
    let pt = rc2_cbc_decrypt(&evs_key(), 128, &ct).unwrap();
    assert_eq!(hex(&pt), "fb127d71eab14f19");
}

fn unit(pow: i32, mag: i32, ski: i32, spd: i32, luk: i32, def: i32, mdf: i32) -> Unit {
    Unit {
        name: "T".into(),
        side: Side::Player,
        class_name: String::new(),
        class_tag: "infantry".into(),
        level: 1,
        exp: 0,
        hp: 30,
        max_hp: 30,
        pow,
        mag,
        ski,
        spd,
        luk,
        def,
        mdf,
        mov: 5,
        weapon: Weapon {
            name: "W".into(),
            power: 0,
            hit: 0,
            crit: 0,
            magic: false,
            min_range: 1,
            max_range: 1,
            effective_against: None,
            no_guard: false,
            hp_minimum: false,
        },
        growths: [0; 8],
        skills: Vec::new(),
        vulneraries: 0,
        vulnerary_heal: 10,
        x: 0,
        y: 0,
        acted: false,
        commander: false,
        immortal: false,
    }
}

#[test]
fn formula_controls_from_the_record() {
    let p = Params::default();
    // pow − def, physical and magic; floor at 0.
    let mut a = unit(9, 2, 0, 0, 0, 0, 0);
    a.weapon.power = 6;
    let d = unit(0, 0, 0, 0, 0, 7, 3);
    assert_eq!(strike_damage(&a, &d, &p, false, None, false).damage, 8);
    a.weapon.magic = true;
    a.mag = 11;
    assert_eq!(strike_damage(&a, &d, &p, false, None, false).damage, 14);
    a.weapon.power = 0;
    a.weapon.magic = false;
    a.pow = 3;
    assert_eq!(strike_damage(&a, &d, &p, false, None, false).damage, 0);
    // Halve after defense: 13 -> 6; crit after halving: 6 * 3 = 18.
    let mut a2 = unit(20, 0, 0, 0, 0, 0, 0);
    let mut d2 = unit(0, 0, 0, 0, 0, 7, 0);
    d2.skills = vec![Skill::HalveAttack];
    assert_eq!(strike_damage(&a2, &d2, &p, false, None, false).damage, 6);
    assert_eq!(strike_damage(&a2, &d2, &p, true, None, false).damage, 18);
    // HalveAttackBreak negates the halving.
    a2.skills = vec![Skill::HalveAttackBreak];
    assert_eq!(strike_damage(&a2, &d2, &p, false, None, false).damage, 13);
    // Effective rescale: 20 -> 28 at factor 200 (weapon component 8).
    let mut a3 = unit(12, 0, 0, 0, 0, 0, 0);
    a3.weapon.power = 8;
    a3.weapon.effective_against = Some("mounted".into());
    let mut d3 = unit(0, 0, 0, 0, 0, 0, 0);
    d3.class_tag = "mounted".into();
    let (power, eff) = attack_power(&a3, &p, &d3);
    assert!(eff);
    assert_eq!(power, 28);
    d3.class_tag = "infantry".into();
    assert_eq!(attack_power(&a3, &p, &d3), (20, false));
    // Bypass: def 7 -> 4 (halves round up); damage 20 - 4 = 16.
    let mut a4 = unit(20, 0, 0, 0, 0, 0, 0);
    a4.skills = vec![Skill::Bypass];
    let d4 = unit(0, 0, 0, 0, 0, 7, 0);
    assert_eq!(defense_value(&a4, &d4), (4, true, false));
    assert_eq!(strike_damage(&a4, &d4, &p, false, None, false).damage, 16);
    // NOGUARD: defense 0.
    a4.skills = vec![];
    a4.weapon.no_guard = true;
    assert_eq!(defense_value(&a4, &d4), (0, false, true));
    // Dominate: damage := attacker's max HP.
    let mut a5 = unit(5, 0, 0, 0, 0, 0, 0);
    a5.max_hp = 34;
    assert_eq!(strike_damage(&a5, &d4, &p, false, None, true).damage, 34);
    // HPMINIMUM: the blow lands but never reduces below 1 HP.
    let mut a6 = unit(50, 0, 0, 0, 0, 0, 0);
    a6.weapon.hp_minimum = true;
    let mut d6 = unit(0, 0, 0, 0, 0, 0, 0);
    d6.hp = 10;
    let sd = strike_damage(&a6, &d6, &p, false, None, false);
    assert!(sd.hp_minimum_capped);
    assert_eq!(sd.damage, 9);
    // Hit clamps: raw 200 -> 100; vs immortal -> 99; absolute vs
    // immortal -> 99; crit 0 when not allowed.
    let mut a7 = unit(0, 0, 50, 0, 0, 0, 0);
    a7.weapon.hit = 150;
    let mut d7 = unit(0, 0, 0, 0, 0, 0, 0);
    assert_eq!(hit_percent(&a7, &d7, false), 100);
    d7.immortal = true;
    assert_eq!(hit_percent(&a7, &d7, false), 99);
    assert_eq!(hit_percent(&a7, &d7, true), 99);
    assert_eq!(crit_percent(&a7, &d7, false), 0);
    // Pursuit: gap 5 doubles at threshold 4, not at 6.
    let fast = unit(0, 0, 0, 9, 0, 0, 0);
    let slow = unit(0, 0, 0, 4, 0, 0, 0);
    assert_eq!(round_count(&fast, &slow, &p), 2);
    let p6 = Params {
        round_difference: 6,
        ..p
    };
    assert_eq!(round_count(&fast, &slow, &p6), 1);
    // Drunk bounds over seeded draws: base damage 20 scaled by a
    // uniform integer percent in [70, 130] lands in [14, 26].
    let mut rng = Rng::new(7);
    let a8 = unit(20, 0, 0, 0, 0, 0, 0);
    let d8 = unit(0, 0, 0, 0, 0, 0, 0);
    for _ in 0..200 {
        let v = strike_damage(
            &a8,
            &d8,
            &p,
            false,
            Some(rng.range_inclusive(70, 130)),
            false,
        )
        .damage;
        assert!(
            (14..=26).contains(&v),
            "drunk-scaled damage {v} out of bounds"
        );
    }
}

#[test]
fn growth_exp_and_economy_controls() {
    let mut rng = Rng::new(99);
    // Guaranteed parts: 200 -> exactly 2, 300 -> exactly 3,
    // -200 -> exactly -2 (no Bernoulli remainder).
    for _ in 0..50 {
        assert_eq!(growth_roll(&mut rng, 200), 2);
        assert_eq!(growth_roll(&mut rng, 300), 3);
        assert_eq!(growth_roll(&mut rng, -200), -2);
    }
    // 270 -> 2 or 3; -270 -> -3 or -2 (sign-preserving).
    for _ in 0..200 {
        assert!([2, 3].contains(&growth_roll(&mut rng, 270)));
        assert!([-3, -2].contains(&growth_roll(&mut rng, -270)));
    }
    // EXP baseline 100.
    assert_eq!(levels_gained(99, 129, 100), 1);
    assert_eq!(levels_gained(0, 250, 100), 2);
    assert_eq!(levels_gained(50, 80, 100), 0);
    // Sell price: floor((gold/2) * limit/limitMax); infinite sells
    // at the full half; broken sells for 0.
    assert_eq!(sell_price(100, 1, 3), 16);
    assert_eq!(sell_price(100, 3, 0), 50);
    assert_eq!(sell_price(100, 0, 3), 0);
    assert_eq!(sell_price(101, 1, 2), 25);
    // Wand recovery: floor(Mag/3), SPECIFY cap, missing-HP cap.
    assert_eq!(wand_recovery(11, None, 99), 3);
    assert_eq!(wand_recovery(11, Some(2), 99), 2);
    assert_eq!(wand_recovery(11, None, 1), 1);
    // Damage items: FIXED ignores defense, PHYSICS uses Def,
    // MAGIC uses Mdf; floored at 0.
    let d = unit(0, 0, 0, 0, 0, 7, 3);
    assert_eq!(damage_item_damage(10, "FIXED", &d), 10);
    assert_eq!(damage_item_damage(10, "PHYSICS", &d), 3);
    assert_eq!(damage_item_damage(10, "MAGIC", &d), 7);
    assert_eq!(damage_item_damage(2, "PHYSICS", &d), 0);
    // RNG twin streams are identical.
    let mut r1 = Rng::new(42);
    let mut r2 = Rng::new(42);
    for _ in 0..100 {
        assert_eq!(r1.next_u64(), r2.next_u64());
    }
}

/// The container gate on the real extracted Dominant Tale tree.
/// Set SRPG_TREE to the tree root (the directory holding
/// environment.evs / data.dts / runtime.rts / language.dat).
/// Skips when unset, in the EI_CONTENT pattern of the MV player.
#[test]
fn container_gate_on_real_tree() {
    let Ok(dir) = std::env::var("SRPG_TREE") else {
        eprintln!("SRPG_TREE unset; container gate skipped");
        return;
    };
    let tree = load_tree(Path::new(&dir)).expect("the real tree loads");
    let lines = census_lines(&tree);
    let get = |k: &str| {
        lines
            .iter()
            .find(|l| l.starts_with(&format!("{k}=")))
            .unwrap_or_else(|| panic!("census line {k}"))
            .split('=')
            .nth(1)
            .unwrap()
            .to_string()
    };
    assert_eq!(get("scripts"), "272");
    assert_eq!(get("script_section_exact"), "true");
    assert_eq!(get("project_cross_verify"), "true");
    assert_eq!(get("project_tail_pairs"), "26");
    assert_eq!(get("project_tail_count_matches"), "true");
    assert_eq!(get("project_tiles_exactly"), "true");
    assert_eq!(get("rts_records"), "696");
    assert_eq!(get("rts_subpayloads"), "1612");
    assert_eq!(get("rts_png"), "1329");
    assert_eq!(get("rts_png_iend"), "1329");
    assert_eq!(get("rts_png_parse_matches_carve"), "true");
    assert_eq!(get("language_records"), "2908");
    assert_eq!(get("language_length_mismatches"), "0");
    assert_eq!(get("language_terminated_exactly"), "true");
    // The script directory reconciles with the lane's own census.
    let names: Vec<&str> = tree.dts.script_names.iter().map(|s| s.as_str()).collect();
    assert_eq!(names.len(), 272);
    assert_eq!(names[0], "base\\base-top.js");
    assert_eq!(names[1], "base\\base-objects.js");
    // .srk resources decrypt to recognised payloads.
    assert!(tree.srk_files > 0, "the tree carries .srk resources");
    assert!(tree.srk_recognised.values().sum::<usize>() > 0);
}

/// The play gate: the Dominant Tale pack plays both chapters to
/// CAMPAIGN CLEAR under the shipped script, deterministically.
#[test]
fn dominant_tale_pack_plays_to_campaign_clear() {
    let root = env!("CARGO_MANIFEST_DIR");
    let pack =
        std::fs::read_to_string(format!("{root}/packs/dominant-tale.json")).expect("pack present");
    let script = std::fs::read_to_string(format!("{root}/scripts/dt-play.txt"))
        .expect("play script present");
    let (lines, result) = run_pack_script(&pack, &script);
    result.unwrap_or_else(|e| panic!("play gate failed: {e}\n{}", lines.join("\n")));
    let text = lines.join("\n");
    assert!(
        text.contains("CHAPTER CLEAR: Prologue: The Ashen Ford"),
        "{text}"
    );
    assert!(
        text.contains("CHAPTER CLEAR: Chapter 1: Dominion Road"),
        "{text}"
    );
    assert!(text.contains("CAMPAIGN CLEAR"), "{text}");
    assert!(text.contains("SAVE") && text.contains("LOAD"), "{text}");
    // Twin-run byte-identical.
    let (lines2, result2) = run_pack_script(&pack, &script);
    result2.expect("second run also clears");
    assert_eq!(lines, lines2);
}
