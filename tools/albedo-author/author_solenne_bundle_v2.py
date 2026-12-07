#!/usr/bin/env python3
"""author_solenne_bundle.py -- E2E-39: derive Solenne's rung8-style toon
bundle from her finished GLB (a68b4664...), Lana's construction
(lana-toon-authoring-20261130/work/author_lana.py + export_lana_r8.py)
parameterised by Solenne's own artefact:

  zones: per-vertex, from her meshes + her skinning (head joint set
    {mixamorig:Head, mixamorig:HeadTop_End} weight >= 0.5 -> Face),
    because her construction has 2 materials, not Lana's 22 zone
    materials. Class ids are Lana's: body 0, face 1, hair 2, garment 3.
  TEXCOORD_1: data-atlas re-map (Lana's cell method: CELL 0.2,
    INSET 0.008, per-zone UV0 bbox remap) written into a COPY of the
    finished GLB; every other accessor payload byte-identical.
    Materials keep her factors; occlusionTexture/images/textures are
    dropped in the copy (her AO is consumed into packed R, below;
    the bundle GLBs of record -- Prima fixture, Lana r8 -- carry no
    images and no occlusion binding).
  packed 1024^2: Lana's per-island triangle rasterizer; R = class AO
    constant x HER baked AO factor sampled via her original
    TEXCOORD_1 from her bound AO image (hair: x Lana's root->tip
    gradient over her hair z-range), G = class spec, B = metal,
    A = mat_id/15; painter order by id (garment over body).
  face_sdf 1024^2: Lana's azimuth lit field over her face tris in
    TEXCOORD_0 space; G/B/A = 0 -- she has no Blush/Lip/LipShadow
    zone geometry to anchor them (named, not fabricated).
  ramp 256x32 + sphere 256^2: Lana's constructions verbatim
    (class constants, not girl palette).
  manifest: Lana fixture shape; head joint/fwd/right derived from
    her GLB's node world matrices (export_lana_r8.py method).
Output: fixture dir {solenne_bundle.glb, packed.rgba, face_sdf.rgba,
ramp.rgba, sphere.rgba, manifest.json, PNG twins} + census JSON.
"""
import json, struct, sys, os, hashlib, io
import numpy as np
from PIL import Image

SRC = sys.argv[1]
OUTDIR = sys.argv[2]
os.makedirs(OUTDIR, exist_ok=True)
P = 1024

data = open(SRC, 'rb').read()
src_sha = hashlib.sha256(data).hexdigest()
assert data[:4] == b'glTF'
jlen = struct.unpack('<I', data[12:16])[0]
doc = json.loads(data[20:20 + jlen])
off = 20 + jlen
blen = struct.unpack('<I', data[off:off + 4])[0]
binchunk = bytearray(data[off + 8:off + 8 + blen])

def acc_arr(idx, writable=False):
    a = doc['accessors'][idx]
    bv = doc['bufferViews'][a['bufferView']]
    start = bv.get('byteOffset', 0) + a.get('byteOffset', 0)
    ncomp = {'SCALAR': 1, 'VEC2': 2, 'VEC3': 3, 'VEC4': 4}[a['type']]
    ct = a['componentType']
    dt = {5126: np.float32, 5121: np.uint8, 5123: np.uint16, 5125: np.uint32}[ct]
    arr = np.frombuffer(binchunk, dtype=dt, count=a['count'] * ncomp, offset=start)
    if ct in (5121, 5123) and a.get('normalized'):
        arr = arr.astype(np.float64) / (255.0 if ct == 5121 else 65535.0)
    return arr.reshape(a['count'], ncomp), start, a['count'] * ncomp * np.dtype(dt).itemsize

# ---- node world matrices ----
def local_m(node):
    if 'matrix' in node:
        return np.array(node['matrix'], dtype=np.float64).reshape(4, 4).T
    t = node.get('translation', [0, 0, 0]); r = node.get('rotation', [0, 0, 0, 1]); s = node.get('scale', [1, 1, 1])
    x, y, z, w = r
    R = np.array([
        [1 - 2 * (y * y + z * z), 2 * (x * y - z * w), 2 * (x * z + y * w)],
        [2 * (x * y + z * w), 1 - 2 * (x * x + z * z), 2 * (y * z - x * w)],
        [2 * (x * z - y * w), 2 * (y * z + x * w), 1 - 2 * (x * x + y * y)]])
    M = np.eye(4); M[:3, :3] = R * np.array(s)[None, :]; M[:3, 3] = t
    return M

parents = {}
for i, node in enumerate(doc['nodes']):
    for c in node.get('children', []):
        parents[c] = i

def world_m(i):
    M = local_m(doc['nodes'][i])
    while i in parents:
        i = parents[i]
        M = local_m(doc['nodes'][i]) @ M
    return M

mesh_node = {}
for i, node in enumerate(doc['nodes']):
    if 'mesh' in node:
        mesh_node[node['mesh']] = (node.get('name', ''), world_m(i))

skin = doc['skins'][0]
joint_names = [doc['nodes'][n].get('name') for n in skin['joints']]
head_joint_idxs = [j for j, n in enumerate(joint_names)
                   if n in ('mixamorig:Head', 'mixamorig:HeadTop_End')]
head_pos_in_joints = next(j for j, n in enumerate(joint_names) if n == 'mixamorig:Head')
print('head joints (skin-local):', [(j, joint_names[j]) for j in head_joint_idxs],
      'head joint_index:', head_pos_in_joints)

# ---- AO image ----
ao_tex = doc['materials'][0]['occlusionTexture']['index']
ao_img_idx = doc['textures'][ao_tex]['source']
if ao_img_idx >= len(doc['images']):
    # REDERIVE delta (gate-(b) tranche SS8.1): the adopted 3b687806
    # artefact's textures[0].source dangles (one image, source 1);
    # measure with the sole embedded image, as the tranche did.
    # No-op wherever the reference resolves (incl. the 7d79f723
    # texture-fix successor, which is this lane's artefact of record).
    print(f'DANGLING texture source {ao_img_idx} with {len(doc["images"])} image(s): using sole embedded image 0')
    ao_img_idx = 0
ao_bv = doc['bufferViews'][doc['images'][ao_img_idx]['bufferView']]
ao_bytes = bytes(binchunk[ao_bv.get('byteOffset', 0):ao_bv.get('byteOffset', 0) + ao_bv['byteLength']])
ao_img = Image.open(io.BytesIO(ao_bytes)).convert('RGB')
AO = np.asarray(ao_img, dtype=np.float64) / 255.0
AH, AW = AO.shape[:2]
print('AO image:', ao_img.size)

def sample_ao(uv1):
    """glTF uv (v down in image space) -> AO R factor, bilinear."""
    u = np.clip(uv1[:, 0], 0, 1) * (AW - 1)
    v = np.clip(uv1[:, 1], 0, 1) * (AH - 1)
    x0 = np.floor(u).astype(int); y0 = np.floor(v).astype(int)
    x1 = np.minimum(x0 + 1, AW - 1); y1 = np.minimum(y0 + 1, AH - 1)
    fx = u - x0; fy = v - y0
    R = AO[:, :, 0]
    return ((R[y0, x0] * (1 - fx) + R[y0, x1] * fx) * (1 - fy) +
            (R[y1, x0] * (1 - fx) + R[y1, x1] * fx) * fy)

# ---- per-prim data + zones ----
ZONE_CLASS = {  # lab -> (mat_id, (ao_const, spec, metal))  Lana's classes
    'SkinBody': (0, (1.0, 0.30, 0.0)),
    'SkinFace': (1, (1.0, 0.30, 0.0)),
    'Hair': (2, (0.92, 0.55, 0.0)),
    'Garment': (3, (0.97, 0.25, 0.0)),
}
MESH_ORDER = ['Solenne_Body', 'Solenne_Hair', 'Solenne_Outfit', 'Solenne_OutfitEnd',
              # REDERIVE (gate-d-rederive-20261202): E2E-48 plate meshes,
              # appended so the original groups keep their atlas cells.
              'Solenne_FaceKit_MouthLine', 'Solenne_FaceKit_OralCavity',
              'Solenne_FaceKit_Teeth', 'Solenne_FaceKit_Tongue']

prims = []  # dict per prim
for mi, mesh in enumerate(doc['meshes']):
    name, M = mesh_node[mi]
    for prim in mesh['primitives']:
        at = prim['attributes']
        pos, _, _ = acc_arr(at['POSITION'])
        posw = (M[:3, :3] @ pos.T).T + M[:3, 3]
        uv0, _, _ = acc_arr(at['TEXCOORD_0'])
        uv1, uv1_start, uv1_nbytes = acc_arr(at['TEXCOORD_1'])
        jts, _, _ = acc_arr(at['JOINTS_0'])
        wts, _, _ = acc_arr(at['WEIGHTS_0'])
        idx, _, _ = acc_arr(prim['indices'])
        idx = idx.ravel().astype(np.int64)
        if name == 'Solenne_Hair':
            lab_v = np.full(len(pos), 'Hair', dtype=object)
        elif name in ('Solenne_Outfit', 'Solenne_OutfitEnd'):
            lab_v = np.full(len(pos), 'Garment', dtype=object)
        else:
            hs = np.zeros(len(pos))
            for hj in head_joint_idxs:
                hs += np.where(jts == hj, wts, 0.0).sum(axis=1)
            lab_v = np.where(hs >= 0.5, 'SkinFace', 'SkinBody')
        prims.append(dict(mesh=name, pos=posw, uv0=uv0, uv1=uv1, idx=idx,
                          lab_v=lab_v, uv1_start=uv1_start, uv1_nbytes=uv1_nbytes,
                          uv1_acc=at['TEXCOORD_1']))
        print(f"{name}: verts={len(pos)} zones=" +
              str({l: int((lab_v == l).sum()) for l in set(lab_v.tolist())}))

# AO sampling sanity: mean sampled factor over Body verts (gate_b body
# factor mean of record: 0.0654 -- includes garment-covered body)
body = next(p for p in prims if p['mesh'] == 'Solenne_Body')
print('AO sample mean (Body verts):', round(float(sample_ao(body['uv1']).mean()), 4))

# ---- 1. data-atlas TEXCOORD_1 (Lana cell method, per-vertex form) ----
groups = {}
for p in prims:
    for lab in ('SkinBody', 'SkinFace', 'Hair', 'Garment'):
        sel = p['lab_v'] == lab
        if sel.any():
            groups.setdefault((p['mesh'], lab), []).append((p, sel))
ordered = sorted(groups.keys(), key=lambda k: (MESH_ORDER.index(k[0]), k[1]))
CELL, INSET = 0.2, 0.008
cells = {k: ((i % 5) * CELL, (i // 5) * CELL) for i, k in enumerate(ordered)}
print('atlas cells:', {f'{k[0]}|{k[1]}': v for k, v in cells.items()})

for p in prims:
    new_uv1 = np.zeros_like(p['uv1'])
    for lab in ('SkinBody', 'SkinFace', 'Hair', 'Garment'):
        sel = p['lab_v'] == lab
        if not sel.any():
            continue
        us, vs = p['uv0'][sel, 0], p['uv0'][sel, 1]
        umin, umax, vmin, vmax = us.min(), us.max(), vs.min(), vs.max()
        ox, oy = cells[(p['mesh'], lab)]
        cw = CELL - 2 * INSET
        nu = ox + INSET + ((p['uv0'][sel, 0] - umin) / (umax - umin) * cw if umax - umin > 1e-9 else cw / 2)
        nv = oy + INSET + ((p['uv0'][sel, 1] - vmin) / (vmax - vmin) * cw if vmax - vmin > 1e-9 else cw / 2)
        new_uv1[sel, 0] = nu; new_uv1[sel, 1] = nv
    p['uv1_data'] = new_uv1
    # in-place payload replacement in the copied BIN chunk
    raw = new_uv1.astype(np.float32).tobytes()
    assert len(raw) == p['uv1_nbytes'], (len(raw), p['uv1_nbytes'])
    binchunk[p['uv1_start']:p['uv1_start'] + p['uv1_nbytes']] = raw

# ---- rasterizer (Lana's paint(), verbatim method) ----
def paint(arr, uv, value_fn, aux):
    uv = uv.copy()
    uv[1] += np.round(uv[0] - uv[1])
    uv[2] += np.round(uv[0] - uv[2])
    xy = uv * P
    (x0, y0), (x1, y1), (x2, y2) = xy
    den = (y1 - y2) * (x0 - x2) + (x2 - x1) * (y0 - y2)
    c_lo, c_hi = int(np.floor(min(x0, x1, x2))), int(np.floor(max(x0, x1, x2)))
    r_lo, r_hi = int(np.floor(min(y0, y1, y2))), int(np.floor(max(y0, y1, y2)))
    if c_hi - c_lo > P or r_hi - r_lo > P or abs(den) < 1e-12:
        samples = [uv[0], uv[1], uv[2], uv.mean(axis=0)]
        for s in samples:
            cc, rr = int(np.floor(s[0] * P)) % P, int(np.floor(s[1] * P)) % P
            w = np.array([[1.0, 0.0, 0.0]])
            arr[rr, cc] = value_fn(w, aux)[0]
        return
    cs = np.arange(c_lo, c_hi + 1); rs = np.arange(r_lo, r_hi + 1)
    px, py = np.meshgrid(cs + 0.5, rs + 0.5)
    w0 = ((y1 - y2) * (px - x2) + (x2 - x1) * (py - y2)) / den
    w1 = ((y2 - y0) * (px - x2) + (x0 - x2) * (py - y2)) / den
    w2 = 1.0 - w0 - w1
    inside = (w0 >= -1e-9) & (w1 >= -1e-9) & (w2 >= -1e-9)
    extra = []
    for s in [uv[0], uv[1], uv[2], uv.mean(axis=0)]:
        cc, rr = int(np.floor(s[0] * P)), int(np.floor(s[1] * P))
        if r_lo <= rr <= r_hi and c_lo <= cc <= c_hi:
            extra.append((rr - r_lo, cc - c_lo))
    if not inside.any() and not extra:
        return
    w = np.stack([w0, w1, w2], axis=-1)
    vals = value_fn(w.reshape(-1, 3), aux).reshape(w.shape[:2] + (4,))
    ridx = (rs % P); cidx = (cs % P)
    block = arr[np.ix_(ridx, cidx)]
    block[inside] = vals[inside]
    for (er, ec) in extra:
        block[er, ec] = vals[er, ec]
    arr[np.ix_(ridx, cidx)] = block

def tri_zone(p, tri):
    labs = p['lab_v'][tri]
    vals, counts = np.unique(labs, return_counts=True)
    return vals[counts.argmax()]

# ---- 2. packed ----
packed = np.zeros((P, P, 4), dtype=np.float64)
packed[..., 0], packed[..., 1], packed[..., 2] = 1.0, 0.30, 0.0  # SkinBody base fill (Lana)
hair = next(p for p in prims if p['mesh'] == 'Solenne_Hair')
hz = (hair['pos'][:, 1].min(), hair['pos'][:, 1].max())  # glTF Y = up (Lana authored in Blender Z-up)
all_tris = []
for p in prims:
    tris = p['idx'].reshape(-1, 3)
    for tri in tris:
        lab = tri_zone(p, tri)
        mid, vals = ZONE_CLASS[lab]
        all_tris.append((mid, p['mesh'], lab, p, tri, vals))
all_tris.sort(key=lambda e: (e[0], e[1], e[2]))

for mid, mname, lab, p, tri, vals in all_tris:
    ao0, sp, mt = vals
    uv1_tri = p['uv1'][tri]
    pos_tri = p['pos'][tri]
    def fn(w, aux, ao0=ao0, sp=sp, mt=mt, mid=mid, uv1_tri=uv1_tri,
           pos_tri=pos_tri, is_hair=(lab == 'Hair')):
        ao_s = sample_ao(w @ uv1_tri)
        r = ao0 * ao_s
        if is_hair:
            z = w @ pos_tri[:, 1]  # height (glTF Y-up)
            t = np.clip((z - hz[0]) / max(hz[1] - hz[0], 1e-9), 0, 1)
            r = r * (0.88 + 0.12 * (1.0 - t))
        out = np.zeros((len(w), 4))
        out[:, 0] = r; out[:, 1] = sp; out[:, 2] = mt; out[:, 3] = mid / 15.0
        return out
    paint(packed, p['uv1_data'][tri], fn, None)
print('packed painted; R mean over painted:', round(float(packed[packed[..., 3] >= 0][..., 0].mean()), 4))

# ---- 3. face SDF (UV0 space; R azimuth only, G/B/A = 0 -- no zones) ----
sdf = np.zeros((P, P, 4), dtype=np.float64)
sdf[..., 0] = 0.485
face_tris = []
face_pts = []
b = body
tris = b['idx'].reshape(-1, 3)
for tri in tris:
    if tri_zone(b, tri) == 'SkinFace':
        face_tris.append(tri)
        face_pts.append(b['pos'][tri].mean(axis=0))
fc = np.mean(face_pts, axis=0)
print('face centre:', fc.round(4), 'face tris:', len(face_tris))

def sdf_fn(w, aux):
    pos_tri = aux
    p3 = w @ pos_tri
    # glTF space: x = right, z = depth (Lana's Blender-space y), y = up
    theta = np.arctan2(p3[:, 0] - fc[0], -(p3[:, 2] - fc[2]))
    r = np.clip(0.485 + 0.36 * np.cos(theta - 0.6), 0.05, 0.92)
    out = np.zeros((len(w), 4)); out[:, 0] = r
    return out

for tri in face_tris:
    paint(sdf, b['uv0'][tri], sdf_fn, b['pos'][tri])
print('sdf painted')

# ---- 4. ramp + sphere (Lana verbatim) ----
RAMP_CLASSES = {
    0: (0.46, (1.00, 0.93, 0.90)), 1: (0.50, (1.00, 0.94, 0.91)),
    2: (0.34, (1.00, 0.93, 0.92)), 3: (0.44, (1.00, 0.96, 0.94)),
    4: (0.50, (1.00, 0.98, 0.92)), 5: (0.62, (1.0, 1.0, 1.0)),
    6: (0.55, (1.0, 1.0, 1.0)), 7: (0.55, (1.0, 1.0, 1.0)),
    8: (0.42, (1.00, 0.92, 0.90)), 11: (0.50, (1.0, 1.0, 1.0)),
}
W2, H2 = 256, 32
ramp = np.zeros((H2, W2, 4), dtype=np.float64)
ramp[..., 3] = 1.0
uu = (np.arange(W2, dtype=np.float64) + 0.5) / W2
for mid in range(16):
    s, tint = RAMP_CLASSES.get(mid, (0.50, (1.0, 1.0, 1.0)))
    step = np.clip((uu - 0.44) / 0.12, 0.0, 1.0)
    step = step * step * (3 - 2 * step)
    val = s + (1.0 - s) * step
    for ch in range(3):
        ramp[mid, :, ch] = val * tint[ch]
        ramp[mid + 16, :, ch] = np.clip(val * tint[ch] * (0.88, 0.94, 1.08)[ch], 0, 1)
S = 256
vv = (np.arange(S, dtype=np.float64) + 0.5) / S
band = 0.18 + 0.82 * np.exp(-(((vv - 0.60) / 0.10) ** 2))
sphere = np.zeros((S, S, 4), dtype=np.float64)
sphere[..., 0] = band[:, None]; sphere[..., 1] = band[:, None]
sphere[..., 2] = band[:, None]; sphere[..., 3] = 1.0

# ---- write sidecars ----
def write_sidecar(name, arr):
    raw = np.rint(np.clip(arr, 0, 1) * 255).astype(np.uint8)
    with open(os.path.join(OUTDIR, name + '.rgba'), 'wb') as f:
        f.write(raw.tobytes())
    Image.fromarray(raw, 'RGBA').transpose(Image.FLIP_TOP_BOTTOM).save(
        os.path.join(OUTDIR, name + '.png'))
    return {'file': name + '.rgba', 'height': arr.shape[0],
            'png': name + '.png', 'width': arr.shape[1]}

textures = {'packed': write_sidecar('packed', packed),
            'face_sdf': write_sidecar('face_sdf', sdf),
            'ramp': write_sidecar('ramp', ramp),
            'sphere': write_sidecar('sphere', sphere)}

# ---- bundle GLB: copy, TEXCOORD_1 payloads replaced above; drop AO binding/images ----
for m in doc['materials']:
    m.pop('occlusionTexture', None)
doc['images'] = []
doc['textures'] = []
doc['samplers'] = []
json_bytes = json.dumps(doc, separators=(',', ':')).encode()
json_bytes += b' ' * ((4 - len(json_bytes) % 4) % 4)
total = 12 + 8 + len(json_bytes) + 8 + len(binchunk)
out = bytearray()
out += b'glTF' + struct.pack('<II', 2, total)
out += struct.pack('<I', len(json_bytes)) + b'JSON' + json_bytes
out += struct.pack('<I', len(binchunk)) + b'BIN\x00' + binchunk
glb_path = os.path.join(OUTDIR, 'solenne_bundle.glb')
open(glb_path, 'wb').write(bytes(out))
glb_sha = hashlib.sha256(bytes(out)).hexdigest()
print('bundle GLB sha256:', glb_sha)

# ---- head fwd/right (export_lana_r8.py method) ----
R = world_m(skin['joints'][head_pos_in_joints])[:3, :3]
R = R / np.linalg.norm(R, axis=0, keepdims=True)
fwd_local = R.T @ np.array([0.0, 0.0, 1.0])
right_local = R.T @ np.array([-1.0, 0.0, 0.0])

manifest = {
    'camera_gltf': {'eye': [0.35, 1.05, 2.75], 'target': [0, 0.86, 0], 'up': [0, 1, 0]},
    'glb': 'solenne_bundle.glb',
    'head': {'forward_local': [round(float(v), 4) for v in fwd_local],
             'joint_index': head_pos_in_joints,
             'right_local': [round(float(v), 4) for v in right_local]},
    'lights': {
        'fill_energy': 0.35,
        'fill_to_light_gltf': [-0.6016, 0.3825, 0.7013],
        'sun_energy': 1.15,
        'sun_left_to_light_gltf': [-0.453, 0.423, 0.785],
        'sun_profile_to_light_gltf': [0.906, 0.423, 0.0],
        'sun_to_light_gltf': [0.453, 0.423, 0.785],
        'world': [0.055, 0.055, 0.065]},
    'render': {'height': 800, 'width': 640},
    'source_glb': SRC,
    'source_glb_sha256': src_sha,
    'bundle_glb_sha256': glb_sha,
    'textures': textures,
}
with open(os.path.join(OUTDIR, 'manifest.json'), 'w') as f:
    json.dump(manifest, f, indent=1, sort_keys=True)
print('manifest written; head fwd', manifest['head']['forward_local'],
      'right', manifest['head']['right_local'])
