#!/usr/bin/env python3
"""T10 albedo author (capability route, GAP-14), v2 route design.

CENSUS FINDING that shapes the route (measured, T10 record):
TEXCOORD_0 in Solenne's rig of record is a shared projection, not a
region atlas -- region islands overlap ~100% in UV0 (cloth_white x
garment_black = 100% of both covers at 256^2). A single UV0 texture
therefore CANNOT carry per-region albedo on this rig class.
Route: material groups. Each mesh primitive is split by region
(deterministic spatial classification below); each region group
gets its own material binding a solid albedo texture painted with
the keeper-portrait anchor for that region. Original accessors,
buffer payloads, skeleton, nodes and morph target accessors are
untouched; new index accessors + images are APPENDED. The UV-space
rasteriser still runs and emits the material-ID maps as sidecars.

Deterministic: fixed rules, fixed PNG settings, fixed JSON form.
Re-running on the same inputs yields a byte-identical candidate.

Usage: albedo_author.py RIG_GLB ANCHORS_JSON OUT_GLB WORKDIR
       [--shift-hue REGION DEGREES]   (planted-control hook)
"""
import colorsys, hashlib, io, json, os, struct, sys
import numpy as np
from PIL import Image, ImageDraw

TEX = 1024

def hex2rgb(h):
    h = h.lstrip('#'); return tuple(int(h[i:i + 2], 16) for i in (0, 2, 4))

def shift_hue(rgb, deg):
    r, g, b = [v / 255.0 for v in rgb]
    h, l, s = colorsys.rgb_to_hls(r, g, b)
    r, g, b = colorsys.hls_to_rgb((h + deg / 360.0) % 1.0, l, s)
    return tuple(int(round(v * 255)) for v in (r, g, b))

def lin2srgb(v):
    v = min(max(v, 0.0), 1.0)
    return int(round(255 * (v ** (1 / 2.2))))

def load_glb(path):
    d = open(path, 'rb').read()
    jl = struct.unpack('<I', d[12:16])[0]
    doc = json.loads(d[20:20 + jl])
    off = 20 + jl
    blen = struct.unpack('<I', d[off:off + 4])[0]
    return doc, bytearray(d[off + 8:off + 8 + blen])

def acc(doc, binb, ai):
    a = doc['accessors'][ai]; bv = doc['bufferViews'][a['bufferView']]
    o = bv.get('byteOffset', 0) + a.get('byteOffset', 0)
    ct = {5126: np.float32, 5123: np.uint16, 5125: np.uint32, 5121: np.uint8}[a['componentType']]
    nc = {'SCALAR': 1, 'VEC2': 2, 'VEC3': 3, 'VEC4': 4}[a['type']]
    return np.frombuffer(bytes(binb[o:o + a['count'] * nc * np.dtype(ct).itemsize]),
                         dtype=ct).reshape(a['count'], nc)

def classify(mesh_name, pos):
    """Bindpose spatial rules -> region per vertex (portrait-governed)."""
    x, y, z = pos[:, 0], pos[:, 1], pos[:, 2]
    n = len(pos)
    if mesh_name == 'Solenne_Body':
        r = np.full(n, 'skin', dtype=object)
        eye = (np.abs(x) > 0.018) & (np.abs(x) < 0.050) & (y > 1.580) & (y < 1.615) & (z > 0.026)
        r[eye & (z >= 0.0505)] = 'iris'
        r[eye & (z < 0.0505)] = 'sclera'
        return r
    if mesh_name == 'Solenne_Hair':
        return np.full(n, 'hair', dtype=object)
    if mesh_name in ('Solenne_Outfit', 'Solenne_OutfitEnd'):
        r = np.full(n, 'cloth_white', dtype=object)
        strap = (y >= 1.205) & (y < 1.56) & (z > 0.052) & (np.abs(np.abs(x) - 0.056) < 0.030)
        r[strap] = 'garment_black'
        r[(y >= 1.47) & (y < 1.57) & (np.abs(x) < 0.022) & (z > 0.045)] = 'iron_cross'
        r[(y >= 1.135) & (y < 1.205)] = 'belt_black'
        r[(y >= 0.96) & (y < 1.135)] = 'garment_black'
        panel = (y < 0.96) & (np.abs(x) < 0.105) & (z > 0.005)
        r[panel] = 'garment_black'
        r[(y < 0.96) & ~panel] = 'stocking'
        r[(np.abs(x) > 0.19) & (y > 1.24) & (y < 1.47)] = 'iron'
        r[y < 0.14] = 'sandal'
        return r
    return np.full(n, 'solid', dtype=object)

def tri_regions(regions, idx):
    """Triangle region = majority of its vertices; tie -> first vertex."""
    out = []
    for tri in idx:
        a, b, c = regions[tri[0]], regions[tri[1]], regions[tri[2]]
        out.append(a if (a == b or a == c) else (b if b == c else a))
    return np.array(out, dtype=object)

ID_COLORS = {
    'skin': (255, 0, 0), 'iris': (255, 128, 0), 'sclera': (255, 255, 0),
    'hair': (0, 200, 0), 'cloth_white': (0, 0, 255), 'garment_black': (128, 0, 255),
    'belt_black': (255, 0, 255), 'stocking': (0, 255, 255), 'iron': (128, 128, 128),
    'iron_cross': (64, 64, 64), 'sandal': (128, 64, 0), 'solid': (255, 255, 255),
}

def rasterize_idmap(uv, idx, treg):
    idm = Image.new('RGB', (TEX, TEX), (0, 0, 0))
    di = ImageDraw.Draw(idm)
    uvw = np.mod(uv, 1.0)
    for k, tri in enumerate(idx):
        pts = [(float(uvw[t, 0]) * TEX, float((1.0 - uvw[t, 1])) * TEX) for t in tri]
        for ox in (-TEX, 0, TEX):
            for oy in (-TEX, 0, TEX):
                di.polygon([(px + ox, py + oy) for px, py in pts], fill=ID_COLORS[treg[k]])
    return idm

def png_bytes(img):
    b = io.BytesIO(); img.save(b, format='PNG', compress_level=6); return b.getvalue()

def main():
    rig_p, anchors_p, out_p, workdir = sys.argv[1:5]
    shifts = {}
    args = sys.argv[5:]
    for i in range(0, len(args) - 2, 3):
        if args[i] == '--shift-hue': shifts[args[i + 1]] = float(args[i + 2])
    os.makedirs(workdir, exist_ok=True)
    anchors = json.load(open(anchors_p))['anchors']
    def A(name): return hex2rgb(anchors[name]['hex'])
    doc, binb = load_glb(rig_p)
    rig_mats = doc['materials']
    def factor_rgb(mi):
        f = rig_mats[mi]['pbrMetallicRoughness']['baseColorFactor']
        return tuple(lin2srgb(v) for v in f[:3])
    region_color = {
        'skin': A('skin'), 'iris': A('iris'), 'sclera': A('veil_white'),
        'hair': A('hair'), 'cloth_white': A('cloth_white'),
        'garment_black': A('garment_black'), 'belt_black': A('belt_black'),
        'stocking': A('stocking'), 'iron': A('iron'),
        'iron_cross': A('iron_cross'), 'sandal': A('sandal'),
    }
    for reg, deg in shifts.items():
        region_color[reg] = shift_hue(region_color[reg], deg)
        print(f'PLANTED SHIFT: {reg} hue {deg:+.0f}deg -> {region_color[reg]}')
    mesh_solid = {
        'Solenne_FaceKit_MouthLine': A('lip_deep'),
        'Solenne_FaceKit_OralCavity': factor_rgb(3),
        'Solenne_FaceKit_Teeth': factor_rgb(4),
        'Solenne_FaceKit_Tongue': factor_rgb(5),
    }
    # per (mesh, region): colour, tri index list
    groups = {}   # (mi, region) -> (color, [tri indices flat])
    census = {}
    for mi, m in enumerate(doc['meshes']):
        pr = m['primitives'][0]
        pos = acc(doc, binb, pr['attributes']['POSITION']).astype(np.float64)
        uv = acc(doc, binb, pr['attributes']['TEXCOORD_0']).astype(np.float64)
        idx = acc(doc, binb, pr['indices']).reshape(-1, 3).astype(np.int64)
        name = m['name']
        if name in mesh_solid:
            groups[(mi, 'solid')] = (mesh_solid[name], idx.reshape(-1).tolist())
            census[name] = {'solid': int(len(idx))}
            Image.new('RGB', (256, 256), ID_COLORS['solid']).save(os.path.join(workdir, f'idmap_{name}.png'))
            continue
        regions = classify(name, pos)
        treg = tri_regions(regions, idx)
        rasterize_idmap(uv, idx, treg).save(os.path.join(workdir, f'idmap_{name}.png'))
        census[name] = {}
        for reg in sorted(set(treg.tolist())):
            sel = idx[treg == reg]
            groups[(mi, reg)] = (region_color[reg], sel.reshape(-1).tolist())
            census[name][reg] = int(len(sel))
        vals, counts = np.unique(regions, return_counts=True)
        census[name]['_vertex_regions'] = {str(v): int(c) for v, c in zip(vals, counts)}
        print(name, census[name])
    # ---- assemble candidate ----
    out = json.loads(json.dumps(doc))
    bin_new = bytearray(binb)
    def align4():
        while len(bin_new) % 4: bin_new.append(0)
    align4()
    # images/textures for each group (stable order: mesh order, region name)
    group_keys = sorted(groups.keys(), key=lambda k: (k[0], k[1]))
    tex_index_of = {}
    out.setdefault('samplers', []).append({'magFilter': 9729, 'minFilter': 9987, 'wrapS': 10497, 'wrapT': 10497})
    sampler_idx = len(out['samplers']) - 1
    for (mi, reg) in group_keys:
        color, _ = groups[(mi, reg)]
        pb = png_bytes(Image.new('RGB', (256, 256), color))
        align4()
        bv_i = len(out['bufferViews'])
        out['bufferViews'].append({'buffer': 0, 'byteOffset': len(bin_new), 'byteLength': len(pb)})
        bin_new += pb
        img_i = len(out['images'])
        out['images'].append({'bufferView': bv_i, 'mimeType': 'image/png',
                              'name': f"albedo_{out['meshes'][mi]['name']}_{reg}"})
        tex_index_of[(mi, reg)] = len(out['textures'])
        out['textures'].append({'sampler': sampler_idx, 'source': img_i})
        Image.new('RGB', (256, 256), color).save(os.path.join(workdir, f"albedo_{out['meshes'][mi]['name']}_{reg}.png"))
    # materials + split primitives (append index accessors)
    new_mats = []
    for mi, m in enumerate(out['meshes']):
        orig = doc['meshes'][mi]['primitives'][0]
        old_mat = json.loads(json.dumps(doc['materials'][orig['material']]))
        prims = []
        for (gmi, reg) in [k for k in group_keys if k[0] == mi]:
            _, flat = groups[(gmi, reg)]
            arr = np.array(flat, dtype=np.uint32)
            align4()
            bv_i = len(out['bufferViews'])
            out['bufferViews'].append({'buffer': 0, 'byteOffset': len(bin_new), 'byteLength': int(arr.nbytes)})
            bin_new += arr.tobytes()
            acc_i = len(out['accessors'])
            out['accessors'].append({'bufferView': bv_i, 'componentType': 5125, 'count': int(len(flat)), 'type': 'SCALAR'})
            mat = json.loads(json.dumps(old_mat))
            mat['name'] = old_mat.get('name', 'mat') + '__' + m['name'] + '__' + reg
            pbr = mat.setdefault('pbrMetallicRoughness', {})
            pbr['baseColorFactor'] = [1.0, 1.0, 1.0, 1.0]
            pbr['baseColorTexture'] = {'index': tex_index_of[(gmi, reg)], 'texCoord': 0}
            mat_i = len(new_mats); new_mats.append(mat)
            np_ = {'attributes': orig['attributes'], 'indices': acc_i, 'material': mat_i, 'mode': orig.get('mode', 4)}
            if 'targets' in orig: np_['targets'] = orig['targets']
            prims.append(np_)
        m['primitives'] = prims
    out['materials'] = new_mats
    out['buffers'][0]['byteLength'] = len(bin_new)
    js = json.dumps(out, separators=(',', ':')).encode()
    js += b' ' * ((4 - len(js) % 4) % 4)
    total = 12 + 8 + len(js) + 8 + len(bin_new)
    res = b'glTF' + struct.pack('<II', 2, total)
    res += struct.pack('<I', len(js)) + b'JSON' + js
    res += struct.pack('<I', len(bin_new)) + b'BIN\x00' + bytes(bin_new)
    open(out_p, 'wb').write(res)
    sha = hashlib.sha256(res).hexdigest()
    json.dump({'region_triangle_counts': census, 'candidate_sha256': sha,
               'groups': [f"{doc['meshes'][mi]['name']}/{reg}" for mi, reg in group_keys],
               'shifts_applied': shifts}, open(os.path.join(workdir, 'author_census.json'), 'w'), indent=1)
    print('candidate sha256', sha, 'bytes', len(res), 'groups', len(group_keys))

if __name__ == '__main__':
    main()
