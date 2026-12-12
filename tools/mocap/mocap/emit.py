"""Emit stage: solved joint curves -> torogao-motion-clip/2 source
document (the DRAFT) + a loss report.

The draft is a working document in the format's terms: keys at
every frame, linear interpolation (the sampling loss is named in
the loss report), no freeze block. Production inserts hand/code
finishing between this draft and the freeze; the pipeline's own
freeze step exists to prove the draft passes the H0 bench.

Channels emitted:
  - rotation for every driven body joint (retarget.DRIVEN),
  - translation for mixamorig:Hips (perspective unprojection of
    the image-space hip track: per-frame distance from the torso
    segment's apparent length gives the root a depth (z) track;
    monocular scale depth is a named loss, see hips_translation_diag),
  - rotation for finger joints when hand capture is enabled
    (flexion deltas about rest-calibrated axes; twist and spread
    are not observed — named loss),
  - scalar parameter channels `mocapface.<blendshape>` when face
    capture is enabled (ARKit-named blendshape scores awaiting
    binding to rig morph targets — named loss).
Everything not listed is not driven: hair, cloth, twist and eye
joints, ToeBase, and all morph targets keep their rest values.
"""
import numpy as np

from . import pose_math as pm
from . import retarget as rt

FACE_SUBSET = ["eyeBlinkLeft", "eyeBlinkRight", "eyeWideLeft",
               "eyeWideRight", "eyeSquintLeft", "eyeSquintRight",
               "jawOpen", "mouthSmileLeft", "mouthSmileRight",
               "mouthFunnel", "mouthPucker", "browInnerUp",
               "browDownLeft", "browDownRight", "cheekPuff"]

# MediaPipe hand landmark chains (wrist=0): joint landmarks per
# finger in chain order, tip last.
HAND_CHAINS = {
    "Thumb": [1, 2, 3, 4], "Index": [5, 6, 7, 8],
    "Middle": [9, 10, 11, 12], "Ring": [13, 14, 15, 16],
    "Pinky": [17, 18, 19, 20],
}


def _keys(values, fmt):
    keys = []
    n = len(values)
    for i, v in enumerate(values):
        keys.append({"frame": i,
                     "interp": "step" if i == n - 1 else "linear",
                     "key_type": "keyframe",
                     "value": fmt(v)})
    return keys


def _rot_keys(quats):
    return _keys(quats, lambda q: [float(c) for c in q])


def _angle(p_prev, p_cur, p_next):
    a = p_prev - p_cur
    b = p_next - p_cur
    na, nb = np.linalg.norm(a), np.linalg.norm(b)
    if na < 1e-9 or nb < 1e-9:
        return np.pi
    return float(np.arccos(np.clip(np.dot(a, b) / (na * nb), -1.0, 1.0)))


def finger_channels(hands, rig, report):
    """hands: side -> (N,21,3) hand world landmarks (NaN allowed).
    Flexion per finger joint from landmark triples; local rotation =
    axis-angle about the rest-calibrated flexion axis (in the
    joint's local frame) by (theta - theta_rest), composed with the
    rig rest local. Returns channel list."""
    rest = rig["rest"]
    channels = []
    for side in ("Left", "Right"):
        lm = hands.get(side)
        if lm is None:
            continue
        hand_j = f"mixamorig:{side}Hand"
        hand_pos = np.array(rest[hand_j]["pos"])
        idx_dir = np.array(rest[f"mixamorig:{side}HandIndex1"]["pos"]) - hand_pos
        pin_dir = np.array(rest[f"mixamorig:{side}HandPinky1"]["pos"]) - hand_pos
        palm_n = pm.normalize(np.cross(idx_dir, pin_dir))
        detected = int(np.sum(~np.isnan(lm[:, 0, 0])))
        report["hands"][side] = {"frames_detected": detected,
                                 "frames_total": int(len(lm))}
        if detected == 0:
            continue
        for finger, chain in HAND_CHAINS.items():
            rig_names = [f"mixamorig:{side}Hand{finger}{k}" for k in (1, 2, 3)]
            # rest angles + axes from rig positions
            pts = [hand_pos] + [np.array(rest[n]["pos"]) for n in rig_names]
            tip = pts[-1] + (pts[-1] - pts[-2])
            pts.append(tip)
            for ji, jname in enumerate(rig_names):
                theta_rest = _angle(pts[ji], pts[ji + 1], pts[ji + 2])
                bone_dir = pm.normalize(pts[ji + 2] - pts[ji + 1])
                a_world = pm.normalize(np.cross(bone_dir, palm_n))
                A_j = pm.matrix_from_quat(np.array(rest[jname]["quat_xyzw"]))
                a_local = A_j.T @ a_world
                parent = rig["hierarchy"]
                par = {h["name"]: h["parent"] for h in parent}[jname]
                A_p = pm.matrix_from_quat(np.array(rest[par]["quat_xyzw"]))
                L_rest = pm.quat_from_matrix(A_p.T @ A_j)
                thetas = []
                mp_chain = [0] + chain  # wrist + finger landmarks
                for f in range(len(lm)):
                    if np.isnan(lm[f, 0, 0]):
                        thetas.append(thetas[-1] if thetas else theta_rest)
                        continue
                    p = lm[f]
                    th = _angle(p[mp_chain[ji]], p[mp_chain[ji + 1]],
                                p[mp_chain[ji + 2]])
                    thetas.append(th)
                quats = []
                for th in thetas:
                    d = th - theta_rest
                    # flexion closes the angle; sign chosen so a
                    # closing angle rotates about +a_local
                    qd = np.array([a_local[0] * np.sin(d / 2),
                                   a_local[1] * np.sin(d / 2),
                                   a_local[2] * np.sin(d / 2),
                                   np.cos(d / 2)])
                    quats.append(pm.quat_mul(qd, L_rest))
                quats = pm.sign_continuity(np.array(quats))
                channels.append({
                    "target": {"kind": "joint", "name": jname,
                               "property": "rotation"},
                    "keys": _rot_keys(quats)})
    return channels


def _fill_nan(col):
    idx = np.arange(len(col))
    v = ~np.isnan(col)
    if not v.any():
        return None
    return np.interp(idx, idx[v], col[v])


def _torso_foreshortening(world_lm):
    """Per-frame torso foreshortening factor f in (0, 1]: the image
    shows L * f / dist of the torso segment, where f = sqrt(1 - d_z^2)
    for d = unit torso direction (shoulder-mid minus hip-mid) in the
    estimator's world (camera-aligned) frame. Returns None when the
    world track is absent or unmeasurable."""
    if world_lm is None:
        return None
    hip = (world_lm[:, rt.HIP_L] + world_lm[:, rt.HIP_R]) / 2.0
    sho = (world_lm[:, rt.SHO_L] + world_lm[:, rt.SHO_R]) / 2.0
    d = sho - hip
    nrm = np.linalg.norm(d, axis=1)
    ok = nrm > 1e-6
    if not ok.any():
        return None
    dz = np.where(ok, d[:, 2] / np.maximum(nrm, 1e-9), 0.0)
    f = np.sqrt(np.clip(1.0 - dz ** 2, 0.04, 1.0))
    return _fill_nan(f)


def hips_translation_diag(image_lm, meta, cfg, rest_hips, world_lm=None):
    """Perspective unprojection of the image-space hip track.

    Absolute scale anchor (unchanged from the weak-perspective
    original): metres-per-frame-height = cfg subject_height_m /
    median nose-to-ankle span.

    Depth (the z-root cure, 2026-12-05): the per-frame distance is
    recovered from the apparent length of the torso segment
    (shoulder-mid to hip-mid, a rigid body segment that stays
    visible in locomotion): dist(t) = dist_ref * s_ref / s(t),
    Savitzky-Golay smoothed over ~1 s (depth is a slow signal;
    the estimator's torso landmarks carry +-20% per-frame noise)
    and clamped to [0.45, 2.2] x dist_ref. z displacement is
    dist(0) - dist(t) (positive z toward the viewer, right-handed
    y-up frame): approaching the camera is positive z travel.
    x/y displacements are scaled by the same per-frame dist(t)
    (perspective consistency). Torso pitch foreshortening is
    divided out using the world track's torso direction when one
    is supplied (world_lm). Named residual losses: depth inherits
    the world track's own z noise through that correction;
    absolute depth is only as good as the median-span anchor; if
    the torso segment is never measurable the track falls back to
    the constant-distance plane (dz = 0) and the diag says so."""
    from scipy.signal import savgol_filter
    hip = (image_lm[:, rt.HIP_L] + image_lm[:, rt.HIP_R]) / 2.0
    sho = (image_lm[:, rt.SHO_L] + image_lm[:, rt.SHO_R]) / 2.0
    nose = image_lm[:, rt.NOSE]
    ank = (image_lm[:, rt.ANK_L] + image_lm[:, rt.ANK_R]) / 2.0
    span = np.abs(nose[:, 1] - ank[:, 1])
    valid = ~np.isnan(span) & (span > 0.1)
    span_med = float(np.median(span[valid])) if valid.any() else 0.6
    dist_ref = cfg["subject_height_m"] / span_med  # metres per frame height
    W, H = meta["width"], meta["height"]
    n = len(hip)
    out = np.zeros((n, 3))
    for c in range(2):
        filled = _fill_nan(hip[:, c])
        out[:, c] = filled if filled is not None else np.zeros(n)
    torso = np.linalg.norm(sho - hip, axis=1)
    torso_f = _fill_nan(torso)
    # de-foreshorten: divide out the world-track torso pitch factor so
    # a lean is not read as depth travel (measured failure on dance
    # footage before this correction: 0.91 m of invented z range).
    f = _torso_foreshortening(world_lm)
    diag = {"depth_source": "torso-perspective", "dist_ref_m": float(dist_ref),
            "depth_clamped_frames": 0, "depth_fallback": False,
            "foreshortening_corrected": f is not None}
    if torso_f is None or np.median(torso_f) < 1e-6:
        dist = np.full(n, dist_ref)
        diag["depth_source"] = "none-fallback-constant"
        diag["depth_fallback"] = True
    else:
        s_meas = torso_f if f is None else torso_f / f
        s_ref = float(np.median(s_meas))
        dist = dist_ref * s_ref / np.maximum(s_meas, 1e-6)
        # Depth is a slow signal (root travel happens over seconds)
        # while the estimator's per-frame landmark noise on the
        # torso segment is +-20%: smooth over ~1 s. Window sweep on
        # the ayaka dance seat (z range, m): 5f 0.913 / 11f 0.695 /
        # 21f 0.527 / 31f 0.391, with synthetic-control RMSE
        # improving monotonically (0.074 -> 0.019). 31 it is.
        w = min(31, n if n % 2 == 1 else n - 1)
        if w >= 5:
            dist = savgol_filter(dist, w, int(cfg.get("savgol_poly", 2)))
        lo, hi = 0.45 * dist_ref, 2.2 * dist_ref
        clamped = (dist < lo) | (dist > hi)
        diag["depth_clamped_frames"] = int(clamped.sum())
        dist = np.clip(dist, lo, hi)
        diag["torso_ref_m"] = float(s_ref * dist_ref)
    dx = (out[:, 0] - out[0, 0]) * dist * (W / H)
    dy = -(out[:, 1] - out[0, 1]) * dist
    dz = dist[0] - dist
    C = np.array(cfg["camera_rotation"], dtype=np.float64)
    disp = np.stack([dx, dy, dz], axis=1) @ C.T
    diag["z_range_m"] = float(disp[:, 2].max() - disp[:, 2].min()) \
        if n else 0.0
    return np.array(rest_hips, dtype=np.float64)[None, :] + disp, diag


def hips_translation(image_lm, meta, cfg, rest_hips, world_lm=None):
    trans, _ = hips_translation_diag(image_lm, meta, cfg, rest_hips,
                                     world_lm=world_lm)
    return trans


def build_clip(name, solved, trans, face, finger_chans, rig, cfg,
               op_entries):
    channels = []
    for jname in rt.DRIVEN:
        channels.append({"target": {"kind": "joint", "name": jname,
                                    "property": "rotation"},
                         "keys": _rot_keys(solved[jname])})
    channels.append({"target": {"kind": "joint", "name": "mixamorig:Hips",
                                "property": "translation"},
                     "keys": _keys(trans, lambda v: [float(c) for c in v])})
    channels.extend(finger_chans)
    if face is not None:
        names, vals = face
        for nm in FACE_SUBSET:
            if nm in names:
                col = vals[:, names.index(nm)]
                channels.append({
                    "target": {"kind": "parameter",
                               "name": f"mocapface.{nm}",
                               "property": "value"},
                    "keys": _keys(col, lambda v: float(v))})
    n = len(trans)
    doc = {"format": "torogao-motion-clip/2",
           "name": name,
           "rig": rig["hierarchy_sha256"],
           "rate": {"num": cfg["rate_num"], "den": cfg["rate_den"]},
           "range": {"start": 0, "end": n - 1},
           "loop": None,
           "channels": channels,
           "op_log": op_entries}
    return doc
