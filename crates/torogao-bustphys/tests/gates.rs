//! Stage 2 gates for torogao-bustphys (DESIGN.md §6).
//! Physics: P1 determinism, P2 free-drop band, P3 sway sanity vs the
//! published computed values, P4 garment-by-contact.
//! Features: F1 integrator, F2 coupling, F3 milking, F4 orgasm event +
//! refractory. Plus the adversarial half.
//!
//! P3 parity targets are the PUBLISHED numbers (bare running 66/77/51
//! mm; jump sports-bra residual 58% computed). The oracle leg — running
//! the original repo's code for node-level parity — is NOT run in this
//! lane: it waits on the Owner's plain-words go-ahead for that content.

use torogao_bustphys::materials;
use torogao_bustphys::{Sim, freeze_hash, parse_spec};

fn fixture(name: &str) -> String {
    let path = format!("{}/fixtures/{}", env!("CARGO_MANIFEST_DIR"), name);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {path}: {e}"))
}

fn mutate(text: &str, f: impl Fn(&mut serde_json::Value)) -> String {
    let mut v: serde_json::Value = serde_json::from_str(text).unwrap();
    f(&mut v);
    v.to_string()
}

fn step_n(sim: &mut Sim, n: u64) {
    for _ in 0..n {
        sim.step();
    }
}

fn step_until(sim: &mut Sim, max_steps: u64, pred: impl Fn(&Sim) -> bool) -> bool {
    for _ in 0..max_steps {
        if pred(sim) {
            return true;
        }
        sim.step();
    }
    pred(sim)
}

// ---------- materials sanity ----------

#[test]
fn materials_laws_sane() {
    assert_eq!(materials::mooney_rivlin_stress(1.0, false, 0.235, 2.3), 0.0);
    let fat = materials::mooney_rivlin_stress(1.2, false, 0.235, 2.3);
    let gland = materials::mooney_rivlin_stress(1.2, true, 0.235, 2.3);
    assert!(fat > 0.0 && gland > fat * 2.0, "fat {fat}, gland {gland}");
    assert_eq!(
        materials::ligament_stress(1.1, 1.215, 58000.0, false, 3.0),
        0.0
    );
    assert!(materials::ligament_stress(1.3, 1.215, 58000.0, false, 3.0) > 0.0);
    assert!(
        materials::skin_stress(1.3, 10000.0, 344000.0, 1.15)
            > materials::skin_stress(1.1, 10000.0, 344000.0, 1.15)
    );
}

// ---------- P1: determinism ----------

#[test]
fn p1_twin_run_byte_identical() {
    let text = fixture("reference.json");
    let mut a = Sim::new(&text).unwrap();
    let mut b = Sim::new(&text).unwrap();
    let ra = serde_json::to_string(&a.run()).unwrap();
    let rb = serde_json::to_string(&b.run()).unwrap();
    assert_eq!(ra, rb, "twin runs diverged");
    assert_eq!(a.spec_hash(), freeze_hash(&text).unwrap());
    // Hash sensitivity: any value change moves the hash.
    let changed = mutate(&text, |v| {
        v["body"]["breasts"][0]["volume_ml"]["value"] = serde_json::json!(516.0);
    });
    assert_ne!(freeze_hash(&changed).unwrap(), freeze_hash(&text).unwrap());
}

// ---------- P2: free-drop damping band ----------

#[test]
fn p2_free_drop_zeta_in_band() {
    let text = fixture("drop.json");
    let mut sim = Sim::new(&text).unwrap();
    let rec = sim.run();
    let drop = rec.drop.expect("drop analysis present");
    let zeta = drop.zeta.expect("zeta measured");
    let freq = drop.freq_hz.expect("frequency measured");
    println!(
        "P2: zeta={zeta:.4} freq={freq:.3} peaks={}",
        drop.peaks.len()
    );
    assert!(
        (0.198..=0.268).contains(&zeta),
        "zeta {zeta} outside census band [0.198, 0.268]"
    );
    assert!((0.5..=15.0).contains(&freq), "freq {freq} implausible");
}

// ---------- P3: sway sanity vs published ----------

#[test]
fn p3_run_sway_vs_published() {
    let text = fixture("reference.json");
    let mut sim = Sim::new(&text).unwrap();
    let rec = sim.run();
    let published = [66.0, 77.0, 51.0];
    for (i, b) in rec.breasts.iter().enumerate() {
        println!("P3 breast {i}: tip pp mm = {:?}", b.tip_pp_mm);
        for a in 0..3 {
            let got = b.tip_pp_mm[a];
            let want = published[a];
            assert!(
                got >= 0.4 * want && got <= 1.6 * want,
                "axis {a}: got {got} mm, published {want} mm, tolerance [0.4x, 1.6x]"
            );
        }
    }
}

// ---------- P4: garment by contact ----------

#[test]
fn p4_garment_reduces_sway_by_contact() {
    let bare_text = fixture("reference.json");
    let mut bare = Sim::new(&bare_text).unwrap();
    let bare_rec = bare.run();

    let gtext = fixture("garment.json");
    let mut g = Sim::new(&gtext).unwrap();
    let grec = g.run();

    let bare_v = bare_rec.breasts[0].tip_pp_mm[1];
    let g_v = grec.breasts[0].tip_pp_mm[1];
    let ratio = g_v / bare_v;
    let pressure = grec.breasts[0]
        .pressure_rms_pa
        .expect("pressure with garment");
    println!(
        "P4: bare vertical {bare_v:.1} mm, garment {g_v:.1} mm, ratio {ratio:.3}, pressure RMS {pressure:.0} Pa"
    );
    assert!(
        (0.36..=0.64).contains(&ratio),
        "residual ratio {ratio} outside named band [0.36, 0.64]"
    );
    assert!(
        pressure > 50.0 && pressure < 30000.0,
        "pressure RMS {pressure} Pa implausible"
    );

    // Ablation: kill contact (stiffness + damping zero) -> the effect
    // must collapse; support comes from contact, never from gluing.
    let ablated = mutate(&gtext, |v| {
        v["garment"]["contact_stiffness_n_m"]["value"] = serde_json::json!(0.0);
        v["garment"]["contact_damping"]["value"] = serde_json::json!(0.0);
    });
    let mut ab = Sim::new(&ablated).unwrap();
    let ab_rec = ab.run();
    let ab_ratio = ab_rec.breasts[0].tip_pp_mm[1] / bare_v;
    println!("P4 ablation: ratio {ab_ratio:.3}");
    assert!(
        ab_ratio >= 0.9,
        "contact-off ablation must collapse the effect, got ratio {ab_ratio}"
    );
}

// ---------- F1: integrator ----------

#[test]
fn f1_arousal_integrator_matches_analytic() {
    let text = fixture("features.json");
    let mut sim = Sim::new(&text).unwrap();
    // Rise: A(t) = 0.4 (1 - e^{-t/20}).
    step_n(&mut sim, 5000);
    let a5 = sim.state().arousal[0];
    let want5 = 0.4 * (1.0 - (-5.0_f64 / 20.0).exp());
    assert!(
        (a5 - want5).abs() < 0.03 * want5 + 0.002,
        "A(5)={a5}, analytic {want5}"
    );
    step_n(&mut sim, 5000);
    let a10 = sim.state().arousal[0];
    let want10 = 0.4 * (1.0 - (-10.0_f64 / 20.0).exp());
    assert!(
        (a10 - want10).abs() < 0.03 * want10 + 0.002,
        "A(10)={a10}, analytic {want10}"
    );
    // Decay: envelope is 0 from t=11; A(t) = A(12) e^{-(t-12)/20}.
    step_n(&mut sim, 2000);
    let a12 = sim.state().arousal[0];
    step_n(&mut sim, 13000);
    let a25 = sim.state().arousal[0];
    let want25 = a12 * (-13.0_f64 / 20.0).exp();
    assert!(
        (a25 - want25).abs() < 0.03 * want25 + 0.002,
        "A(25)={a25}, analytic {want25}"
    );
}

// ---------- F2: coupling moves the physics ----------

#[test]
fn f2_coupling_moves_physics() {
    let text = fixture("coupling.json");
    let mut sim = Sim::new(&text).unwrap();
    step_n(&mut sim, 200);
    let h_low = sim.surface_mean_height(0);
    let cpl_low = sim.coupling(0);
    let ok = step_until(&mut sim, 30000, |s| s.state().arousal[0] > 0.75);
    assert!(ok, "arousal never rose past 0.75");
    step_n(&mut sim, 500);
    let h_high = sim.surface_mean_height(0);
    let cpl_high = sim.coupling(0);
    println!(
        "F2: height {h_low:.4} -> {h_high:.4}; damp {:.3} -> {:.3}; firm {:.3} -> {:.3}; rest {:.3} -> {:.3}",
        cpl_low.damp_mult,
        cpl_high.damp_mult,
        cpl_low.firm_mult,
        cpl_high.firm_mult,
        cpl_low.rest_scale,
        cpl_high.rest_scale
    );
    assert!(h_high > h_low * 1.01, "swell must measurably grow the dome");
    assert!(
        cpl_high.rest_scale > 1.03,
        "rest scale must follow the swell curve"
    );
    assert!(
        cpl_high.damp_mult < cpl_low.damp_mult - 0.1,
        "damp curve must fall as arousal rises"
    );
    assert!(
        cpl_high.firm_mult > 1.1,
        "firm curve must rise as arousal rises"
    );
}

// ---------- F3: milking ----------

#[test]
fn f3_milking_letdown_flow_depletion() {
    let text = fixture("milking.json");
    let mut sim = Sim::new(&text).unwrap();
    let ok = step_until(&mut sim, 30000, |s| {
        s.events().iter().any(|e| e.kind == "letdown")
    });
    assert!(ok, "let-down never fired");
    let h_start = sim.surface_mean_height(0);
    let supply_start = sim.state().supply_ml[0];
    step_n(&mut sim, 40000);
    let st = sim.state();
    let h_end = sim.surface_mean_height(0);
    println!(
        "F3: extracted {:.2} mL, supply {:.2} -> {:.2} mL, height {h_start:.4} -> {h_end:.4}",
        st.extracted_ml[0], supply_start, st.supply_ml[0]
    );
    assert!(st.extracted_ml[0] > 2.0, "flow must extract a real volume");
    let total = st.supply_ml[0] + st.extracted_ml[0];
    assert!(
        (total - 30.0).abs() < 0.6,
        "supply + extracted must conserve (got {total})"
    );
    assert!(
        h_end < h_start * 0.97,
        "depletion must shrink the dome (volume follows supply)"
    );
}

// ---------- F4: orgasm event + refractory ----------

#[test]
fn f4_orgasm_event_and_refractory() {
    let text = fixture("orgasm.json");
    let mut sim = Sim::new(&text).unwrap();
    // Fire once.
    let ok = step_until(&mut sim, 30000, |s| {
        s.events().iter().any(|e| e.kind == "orgasm")
    });
    assert!(ok, "orgasm never fired under strong stimulation");
    let t1 = sim
        .events()
        .iter()
        .find(|e| e.kind == "orgasm")
        .unwrap()
        .time_s;
    // Contraction + tremor present in the trace during the event.
    let (mut max_c, mut max_t) = (0.0_f64, 0.0_f64);
    for _ in 0..600 {
        sim.step();
        let st = sim.state();
        max_c = max_c.max(st.contraction[0]);
        max_t = max_t.max(st.tremor[0].abs());
    }
    println!("F4: fired at {t1:.2} s; max contraction {max_c:.3}, max |tremor| {max_t:.3}");
    assert!(
        max_c > 0.3,
        "contraction pulse must be present during the event"
    );
    assert!(max_t > 0.3, "tremor must be present during the event");
    // Refractory: stimulation continues; no second event for 20 s.
    let target = t1 + 8.0 + 20.0;
    while sim.state().time_s < target {
        sim.step();
    }
    let n_org = sim.events().iter().filter(|e| e.kind == "orgasm").count();
    assert_eq!(n_org, 1, "refractory must block re-firing");
    // After recovery, continued stimulation fires again.
    let ok2 = step_until(&mut sim, 90000, |s| {
        s.events().iter().filter(|e| e.kind == "orgasm").count() >= 2
    });
    assert!(ok2, "second orgasm never fired after recovery");
    let t2 = sim
        .events()
        .iter()
        .filter(|e| e.kind == "orgasm")
        .nth(1)
        .unwrap()
        .time_s;
    println!("F4: second firing at {t2:.2} s");
    assert!(
        t2 > t1 + 40.0,
        "recovery must take real time (t2-t1 = {:.1})",
        t2 - t1
    );
}

// ---------- adversarial half ----------

#[test]
fn adversarial_degenerate_specs_refused() {
    let base = fixture("reference.json");
    // Unknown key.
    let bad = mutate(&base, |v| {
        v["bogus"] = serde_json::json!(1);
    });
    assert!(parse_spec(&bad).is_err(), "unknown key must be refused");
    // Zero stiffness (range widened so the positivity guard is what fires).
    let bad = mutate(&base, |v| {
        v["body"]["breasts"][0]["skin"]["k1_pa"] = serde_json::json!({
            "value": 0.0, "range": [0.0, 30000.0], "class": "literature"
        });
    });
    assert!(
        parse_spec(&bad).is_err(),
        "zero skin stiffness must be refused"
    );
    // Negative volume.
    let bad = mutate(&base, |v| {
        v["body"]["breasts"][0]["volume_ml"] = serde_json::json!({
            "value": -5.0, "range": [-10.0, 770.0], "class": "literature"
        });
    });
    assert!(parse_spec(&bad).is_err(), "negative volume must be refused");
    // Non-finite value (1e999 parses out of range or to infinity; either
    // way the spec must be refused).
    let bad = base.replace("\"value\": 0.235", "\"value\": 1e999");
    assert!(
        Sim::new(&bad).is_err(),
        "non-finite parameter must be refused"
    );
    // Empty curve + single-point curve.
    let fbase = fixture("features.json");
    let bad = mutate(&fbase, |v| {
        v["features"]["curves"]["swell"]["points"] = serde_json::json!([]);
    });
    assert!(parse_spec(&bad).is_err(), "empty curve must be refused");
    let bad = mutate(&fbase, |v| {
        v["features"]["curves"]["swell"]["points"] = serde_json::json!([[0.0, 1.0]]);
    });
    assert!(
        parse_spec(&bad).is_err(),
        "single-point curve must be refused"
    );
    // Non-monotone curve x.
    let bad = mutate(&fbase, |v| {
        v["features"]["curves"]["swell"]["points"] = serde_json::json!([[0.0, 1.0], [0.0, 1.1]]);
    });
    assert!(
        parse_spec(&bad).is_err(),
        "non-increasing curve x must be refused"
    );
}

#[test]
fn adversarial_flood_cannot_skip_refractory_and_arousal_bounded() {
    let text = fixture("orgasm.json");
    let mut sim = Sim::new(&text).unwrap();
    for _ in 0..30000 {
        sim.step();
        let a = sim.state().arousal[0];
        assert!((0.0..=1.0).contains(&a), "arousal escaped [0,1]: {a}");
    }
    let n_org = sim.events().iter().filter(|e| e.kind == "orgasm").count();
    assert_eq!(
        n_org, 1,
        "flood in 30 s must produce exactly one event, got {n_org}"
    );
}

#[test]
fn adversarial_supply_never_negative() {
    let text = fixture("milking.json");
    let mut sim = Sim::new(&text).unwrap();
    let rec = sim.run();
    let b = &rec.breasts[0];
    assert!(b.final_supply_ml.unwrap() >= 0.0, "supply went negative");
    assert!(
        b.extracted_ml <= 30.0 + 0.6,
        "extracted {} exceeds supply + recovery",
        b.extracted_ml
    );
    assert!(rec.finite);
}

#[test]
fn adversarial_million_steps_bounded() {
    let text = fixture("coarse.json");
    let mut sim = Sim::new(&text).unwrap();
    step_n(&mut sim, 1_000_000);
    let st = sim.state();
    assert!(st.finite, "state went non-finite over 10^6 steps");
    assert!(
        st.max_abs_pos < 5.0,
        "state escaped bounds: {}",
        st.max_abs_pos
    );
}
