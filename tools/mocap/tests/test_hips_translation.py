#!/usr/bin/env python3
"""test_hips_translation.py — battery for the mocap z-root cure
(emit.hips_translation_diag, landed by G-7 from the 2026-12-05
locomotion programme's stage-1 cure).

Half validation (the cure recovers real depth), half adversarial
(the cure must not invent depth, must fall back by name, must stay
finite). Synthetic pinhole controls adapted from the programme's
stage1_gate.py; tolerances are the programme's pre-registered ones.

Run: python3 tools/mocap/tests/test_hips_translation.py
Exit 0 iff every check passes; prints one line per check.
"""
import json, os, sys
import numpy as np

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(HERE, ".."))
from mocap import emit, retarget as rt  # noqa: E402

CFG = {"subject_height_m": 1.55,
       "camera_rotation": [[1, 0, 0], [0, 1, 0], [0, 0, 1]],
       "savgol_window": 5, "savgol_poly": 2}
RIG = json.load(open(os.path.join(HERE, "..", "retarget",
                                  "canonical162.json")))
REST_HIPS = RIG["rest"]["mixamorig:Hips"]["pos"]
META = {"width": 1920, "height": 1080}
RESULTS = []


def check(name, ok, detail=""):
    RESULTS.append((name, bool(ok)))
    print(f"{'PASS' if ok else 'FAIL'} {name} {detail}")


def synth(n=90, height_m=1.55, W=1920, H=1080, d0=6.5, d1=4.5,
          x_travel=0.6):
    """Pinhole subject moving D: d0 -> d1 with lateral x_travel."""
    t = np.linspace(0, 1, n)
    X = x_travel * t
    D = d0 + (d1 - d0) * t
    hipx = 0.5 + X / D * (H / W)
    hipy = 0.55
    img = np.zeros((n, 33, 2))
    torso = 0.55 / D
    span = height_m / D
    for i in range(n):
        img[i, :, 0] = hipx[i]
        img[i, :, 1] = hipy
        for idx in (rt.HIP_L, rt.HIP_R):
            img[i, idx] = [hipx[i] + (0.09 / D[i]) * (1 if idx == rt.HIP_L else -1), hipy]
        for idx in (rt.SHO_L, rt.SHO_R):
            img[i, idx] = [hipx[i] + (0.20 / D[i]) * (1 if idx == rt.SHO_L else -1),
                           hipy - torso[i]]
        img[i, rt.NOSE] = [hipx[i], hipy - 0.93 * span[i]]
        for idx in (rt.ANK_L, rt.ANK_R):
            img[i, idx] = [hipx[i] + (0.10 / D[i]) * (1 if idx == rt.ANK_L else -1),
                           hipy + 0.07 * span[i]]
    return img, (d0 - D), X


def synth_pitch(n=90, height_m=1.55):
    t = np.linspace(0, 1, n)
    D = 6.5 - 1.5 * t
    th = np.radians(25.0) * np.sin(2 * np.pi * t * 3)
    hipx, hipy = 0.5, 0.55
    img = np.zeros((n, 33, 2))
    wld = np.zeros((n, 33, 3))
    torso_m, span_m = 0.55, height_m
    for i in range(n):
        tl = torso_m * np.cos(th[i]) / D[i]
        img[i, :, 0] = hipx
        img[i, :, 1] = hipy
        for idx in (rt.HIP_L, rt.HIP_R):
            img[i, idx] = [hipx + (0.09 / D[i]) * (1 if idx == rt.HIP_L else -1), hipy]
        for idx in (rt.SHO_L, rt.SHO_R):
            img[i, idx] = [hipx + (0.20 / D[i]) * (1 if idx == rt.SHO_L else -1),
                           hipy - tl]
        img[i, rt.NOSE] = [hipx, hipy - 0.93 * span_m / D[i]]
        for idx in (rt.ANK_L, rt.ANK_R):
            img[i, idx] = [hipx + (0.10 / D[i]) * (1 if idx == rt.ANK_L else -1),
                           hipy + 0.07 * span_m / D[i]]
        d = np.array([0.0, np.cos(th[i]), -np.sin(th[i])])
        for idx in (rt.HIP_L, rt.HIP_R):
            wld[i, idx] = [0.09 if idx == rt.HIP_L else -0.09, 0, 0]
        for idx in (rt.SHO_L, rt.SHO_R):
            wld[i, idx] = wld[i, rt.HIP_L if idx == rt.SHO_L else rt.HIP_R] \
                + torso_m * d + np.array([0.11 if idx == rt.SHO_L else -0.11, 0, 0])
    return img, wld, 6.5 - D


def z_of(img, world=None):
    tr, diag = emit.hips_translation_diag(img, META, CFG, REST_HIPS,
                                          world_lm=world)
    return tr[:, 2] - tr[0, 2], tr, diag


def rmse(a, b):
    return float(np.sqrt(np.mean((np.asarray(a) - np.asarray(b)) ** 2)))


def main():
    # ---------------- validation half ----------------
    img, truth_z, _ = synth()
    z, _, diag = z_of(img)
    check("V1 exact approach: z RMSE <= 0.10", rmse(z, truth_z) <= 0.10,
          f"rmse={rmse(z, truth_z):.2e}")
    check("V1 exact approach: end err <= 0.15 and range >= 1.9",
          abs(z[-1] - truth_z[-1]) <= 0.15 and (z.max() - z.min()) >= 1.9,
          f"end={z[-1]:.3f} range={z.max() - z.min():.3f} src={diag['depth_source']}")
    rng = np.random.default_rng(20261205)
    img_n = img + rng.normal(0, 0.002, img.shape)
    z_n, _, _ = z_of(img_n)
    check("V2 noisy approach: z RMSE <= 0.20", rmse(z_n, truth_z) <= 0.20,
          f"rmse={rmse(z_n, truth_z):.4f}")
    img_p, wld_p, tz_p = synth_pitch()
    z_pw, _, _ = z_of(img_p, world=wld_p)
    z_pn, _, _ = z_of(img_p)
    check("V3 pitch: world-corrected RMSE <= 0.20 and beats uncorrected",
          rmse(z_pw, tz_p) <= 0.20 and rmse(z_pw, tz_p) < rmse(z_pn, tz_p),
          f"with={rmse(z_pw, tz_p):.2e} without={rmse(z_pn, tz_p):.4f}")
    img_l, _, truth_x = synth(d0=5.5, d1=5.5, x_travel=0.6)
    z_l, tr_l, _ = z_of(img_l)
    x_rec = tr_l[:, 0] - tr_l[0, 0]
    check("V4 lateral-only: x travel recovered, z stays ~0",
          abs(x_rec[-1] - 0.6) <= 0.10 and (z_l.max() - z_l.min()) <= 0.02,
          f"x_end={x_rec[-1]:.3f} z_range={z_l.max() - z_l.min():.2e}")
    npz_path = os.path.join(HERE, "..", "..", "motion-matching",
                            "queries", "ayaka3s.stage.npz")
    meta_a = json.load(open(npz_path + ".meta.json"))
    stage = np.load(npz_path)
    tr_a, diag_a = emit.hips_translation_diag(
        stage["image"], meta_a, CFG, REST_HIPS, world_lm=stage["world"])
    z_a = tr_a[:, 2] - tr_a[0, 2]
    check("V5 ayaka real estimator output: 0.05 < z range <= 0.50, torso source",
          0.05 < (z_a.max() - z_a.min()) <= 0.50
          and diag_a["depth_source"] == "torso-perspective",
          f"range={z_a.max() - z_a.min():.3f} src={diag_a['depth_source']}")

    # ---------------- adversarial half ----------------
    img_c, _, _ = synth(d0=5.5, d1=5.5, x_travel=0.0)
    z_c, _, _ = z_of(img_c)
    check("A1 in-place subject: no invented depth (|z range| <= 0.02)",
          (z_c.max() - z_c.min()) <= 0.02, f"range={z_c.max() - z_c.min():.2e}")
    img_r, truth_r, _ = synth(d0=4.5, d1=6.5, x_travel=0.0)
    z_r, _, _ = z_of(img_r)
    check("A2 receding subject: z travel ~ -2.0 m, correct sign, RMSE <= 0.10",
          rmse(z_r, truth_r) <= 0.10 and z_r[-1] < -1.9,
          f"end={z_r[-1]:.3f} rmse={rmse(z_r, truth_r):.2e}")
    img_nan = img.copy()
    img_nan[:, rt.SHO_L] = np.nan
    img_nan[:, rt.SHO_R] = np.nan
    tr_nan, diag_nan = emit.hips_translation_diag(img_nan, META, CFG,
                                                  REST_HIPS)
    z_nan = tr_nan[:, 2] - tr_nan[0, 2]
    check("A3 torso unmeasurable: named constant-plane fallback, z == 0, finite",
          diag_nan["depth_fallback"] is True
          and diag_nan["depth_source"] == "none-fallback-constant"
          and (z_nan.max() - z_nan.min()) == 0.0
          and np.isfinite(tr_nan).all(),
          f"src={diag_nan['depth_source']}")
    img_span = img.copy()
    # span (nose/ankle) changes as if approaching, torso length frozen:
    # depth must follow the torso signal, not the span.
    img_frozen, _, _ = synth(d0=5.5, d1=5.5, x_travel=0.6)
    img_span[:, rt.SHO_L] = img_frozen[:, rt.SHO_L]
    img_span[:, rt.SHO_R] = img_frozen[:, rt.SHO_R]
    z_s, _, _ = z_of(img_span)
    check("A4 span-only change (torso frozen): no fabricated depth (<= 0.05)",
          (z_s.max() - z_s.min()) <= 0.05, f"range={z_s.max() - z_s.min():.3f}")
    img_hole = img.copy()
    img_hole[::2, rt.SHO_L] = np.nan
    img_hole[::2, rt.SHO_R] = np.nan
    tr_h, _ = emit.hips_translation_diag(img_hole, META, CFG, REST_HIPS)
    check("A5 half-frame torso dropouts: output finite everywhere",
          np.isfinite(tr_h).all(), f"shape={tr_h.shape}")

    n_pass = sum(1 for _, ok in RESULTS if ok)
    print(f"BATTERY {n_pass}/{len(RESULTS)} pass "
          f"(validation 5, adversarial 5)")
    return 0 if n_pass == len(RESULTS) else 1


if __name__ == "__main__":
    sys.exit(main())
