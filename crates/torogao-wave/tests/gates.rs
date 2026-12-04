use wave1::{census, parse};

const WAVES: &str = include_str!("../fixtures/waves.wave");
const FIELDED: &str = include_str!("../fixtures/fielded.wave");
const SURVIVAL: &str = include_str!("../fixtures/survival.wave");
const BOSS_FIRST: &str = include_str!("../fixtures/boss-first.wave");

#[test]
fn golden_roundtrip_byte_identical() {
    for f in [WAVES, FIELDED, SURVIVAL, BOSS_FIRST] {
        let e = parse(f).expect("parse");
        e.validate().expect("validate");
        assert_eq!(e.to_canonical(), f, "round-trip must be byte-identical");
    }
}

#[test]
fn determinism_twin_run() {
    for f in [WAVES, FIELDED, SURVIVAL, BOSS_FIRST] {
        let e = parse(f).unwrap();
        assert_eq!(census(&e).unwrap(), census(&e).unwrap());
    }
}

#[test]
fn simulation_shape_waves() {
    let e = parse(WAVES).unwrap();
    let t = census(&e).unwrap();
    assert!(t.contains("blockers close"));
    assert!(t.contains("wave 1 spawn 2"));
    assert!(t.contains("wave 2 spawn 2 boss=true"));
    assert!(t.contains("gates open after wave 2"));
    // census: 4 spawn lines total
    assert_eq!(t.lines().filter(|l| l.starts_with("spawn ")).count(), 4);
}

#[test]
fn fielded_enemies_are_first_wave() {
    let e = parse(FIELDED).unwrap();
    let eff = e.effective_waves();
    assert_eq!(eff[0].composition[0].count, 3); // the fielded group leads
    let t = census(&e).unwrap();
    assert!(t.contains("gates open after wave 1")); // enemy-count >= 3 met by wave 1
}

#[test]
fn survival_cycles_to_max_wave() {
    let e = parse(SURVIVAL).unwrap();
    let t = census(&e).unwrap();
    assert!(t.contains("wave 4 spawn 2 boss=true"));
    assert!(t.contains("gates open after wave 4"));
    assert_eq!(t.lines().filter(|l| l.starts_with("spawn ")).count(), 8);
}

#[test]
fn boss_first_wave_variant_accepted() {
    let e = parse(BOSS_FIRST).unwrap();
    e.validate().expect("boss-first variant is a measured field combination");
    let t = census(&e).unwrap();
    assert!(t.contains("wave 1 spawn 2 boss=true"));
}

#[test]
fn planted_unknown_role_refused_by_name() {
    let bad = WAVES.replace("comp sentry brute 1", "comp sentry wizard 1");
    // wizard is not in the roster at all; also try a declared faction with unknown role
    let e = parse(&bad).unwrap();
    let msg = e.validate().unwrap_err().to_string();
    assert!(msg.contains("wizard"), "refusal must name the role: {}", msg);
}

#[test]
fn planted_boss_on_nonfinal_wave_survival_refused() {
    // boss on wave 1 of a 2-wave cycle in survival: its occurrences (1,3)
    // are never the final wave (4), so the lane rule refuses it.
    let bad = SURVIVAL
        .replace("default-wave boss=false", "default-wave boss=true")
        .replace("wave boss=true first=false", "wave boss=false first=false");
    let e = parse(&bad).unwrap();
    let msg = e.validate().unwrap_err().to_string();
    assert!(msg.contains("boss") && msg.contains("survival"), "{}", msg);
}

#[test]
fn planted_boss_on_nonfinal_wave_plain_refused() {
    let bad = WAVES.replace("default-wave boss=false", "default-wave boss=true")
        .replace("wave boss=true first=false", "wave boss=false first=false");
    let e = parse(&bad).unwrap();
    assert!(e.validate().unwrap_err().to_string().contains("non-final"));
}

#[test]
fn planted_undefined_mission_flag_refused() {
    let bad = WAVES.replace("gate mission-flag arena-cleared set", "gate mission-flag never-declared set");
    let e = parse(&bad).unwrap();
    let msg = e.validate().unwrap_err().to_string();
    assert!(msg.contains("never-declared"), "refusal must name the flag: {}", msg);
}

#[test]
fn planted_undefined_set_flag_refused() {
    let bad = WAVES.replace("set-flag arena-cleared", "set-flag ghost-flag");
    let e = parse(&bad).unwrap();
    assert!(e.validate().unwrap_err().to_string().contains("ghost-flag"));
}
