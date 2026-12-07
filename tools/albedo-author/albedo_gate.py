#!/usr/bin/env python3
"""T10 gates for the albedo candidate (material-group route).
PRE-REGISTERED tolerance (gate 2): per (mesh, region) group,
|mean(bound albedo texture) - anchor| <= 4/255 on every channel.
Stated before measurement (2026-12-07, T10 record).
Usage: albedo_gate.py RIG CANDIDATE ANCHORS_JSON
Exit 0 iff gates 1, 2, 3, 6 PASS. Gate 4 = this script against a
hue-shifted candidate (must FAIL gate 2). Gate 5 = author re-run
byte-identity, checked by the harness."""
import io, json, struct, sys
import numpy as np
from PIL import Image
sys.path.insert(0, '.')
from albedo_author import load_glb, acc, classify, tri_regions, hex2rgb, lin2srgb

TOL = 4.0

def img_bytes(doc, binb, ii):
    bv = doc['bufferViews'][doc['images'][ii]['bufferView']]
    o = bv.get('byteOffset', 0)
    return bytes(binb[o:o + bv['byteLength']])

def bv_bytes(doc, binb, bvi, count, sz):
    bv = doc['bufferViews'][bvi]
    o = bv.get('byteOffset', 0)
    return bytes(binb[o:o + count * sz])

def payload(doc, binb, ai):
    a = doc['accessors'][ai]
    nc = {'SCALAR': 1, 'VEC2': 2, 'VEC3': 3, 'VEC4': 4, 'MAT4': 16}[a['type']]
    sz = {5126: 4, 5123: 2, 5125: 4, 5121: 1}[a['componentType']]
    if 'bufferView' in a:
        bv = doc['bufferViews'][a['bufferView']]
        o = bv.get('byteOffset', 0) + a.get('byteOffset', 0)
        return bytes(binb[o:o + a['count'] * nc * sz])
    if 'sparse' in a:  # sparse morph accessors: compare sparse payloads
        sp = a['sparse']
        ib = bv_bytes(doc, binb, sp['indices']['bufferView'], sp['count'],
                      {5121: 1, 5123: 2, 5125: 4}[sp['indices']['componentType']])
        vb = bv_bytes(doc, binb, sp['values']['bufferView'], sp['count'] * nc, sz)
        return ib + vb
    return b''  # zero-filled accessor

def main():
    rig_p, cand_p, anchors_p = sys.argv[1:4]
    anchors = json.load(open(anchors_p))['anchors']
    def A(n): return np.array(hex2rgb(anchors[n]['hex']), dtype=np.float64)
    rdoc, rbin = load_glb(rig_p); cdoc, cbin = load_glb(cand_p)
    ok = True
    # ---- gate 1 ----
    nprim = sum(len(m['primitives']) for m in cdoc['meshes'])
    print(f"GATE1 images cand={len(cdoc['images'])} (expect 19) textures={len(cdoc['textures'])} materials={len(cdoc['materials'])} primitives={nprim}")
    g1 = len(cdoc['images']) == 19 and len(cdoc['materials']) == nprim
    for m in cdoc['meshes']:
        for pr in m['primitives']:
            mat = cdoc['materials'][pr['material']]
            bct = mat.get('pbrMetallicRoughness', {}).get('baseColorTexture')
            if not (bct and bct.get('texCoord') == 0): g1 = False; print('  unbound prim', m['name'], mat['name'])
    for m in cdoc['meshes']:
        if m['name'].startswith('Solenne_FaceKit'): continue
        for pr in m['primitives']:
            if 'occlusionTexture' not in cdoc['materials'][pr['material']]:
                g1 = False; print('  occlusion lost', m['name'])
    print('GATE1', 'PASS' if g1 else 'FAIL'); ok = ok and g1
    # ---- gate 3 ----
    rj = [rdoc['nodes'][n].get('name') for n in rdoc['skins'][0]['joints']]
    cj = [cdoc['nodes'][n].get('name') for n in cdoc['skins'][0]['joints']]
    g3 = (rj == cj and len(cj) == 54)
    g3 = g3 and len(cdoc['accessors']) >= len(rdoc['accessors'])
    for i in range(len(rdoc['accessors'])):
        ra, ca = rdoc['accessors'][i], cdoc['accessors'][i]
        for k in ('type', 'componentType', 'count', 'min', 'max'):
            if ra.get(k) != ca.get(k): g3 = False; print('  accessor meta diff', i, k)
        if payload(rdoc, rbin, i) != payload(cdoc, cbin, i):
            g3 = False; print('  accessor payload diff', i)
    _mins = [cdoc['accessors'][m['primitives'][0]['attributes']['POSITION']]['min'][1] for m in cdoc['meshes']]
    _maxs = [cdoc['accessors'][m['primitives'][0]['attributes']['POSITION']]['max'][1] for m in cdoc['meshes']]
    span = max(_maxs) - min(_mins)
    body_targets = [len(pr.get('targets', [])) for pr in cdoc['meshes'][0]['primitives']]
    fk = sum(len(pr.get('targets', [])) for m in cdoc['meshes'] if 'FaceKit' in m['name'] for pr in m['primitives'])
    print(f"GATE3 joints={len(cj)} span={span:.4f} body targets per prim={body_targets} FaceKit targets total={fk} orig accessors={len(rdoc['accessors'])} cand accessors={len(cdoc['accessors'])}")
    g3 = g3 and abs(span - 1.6899) < 0.001 and all(t == 61 for t in body_targets) and fk == 51
    print('GATE3', 'PASS' if g3 else 'FAIL'); ok = ok and g3
    # ---- gate 6 ----
    ao_r, ao_c = img_bytes(rdoc, rbin, 0), img_bytes(cdoc, cbin, 0)
    g6 = ao_r == ao_c
    print(f"GATE6 AO bytes {len(ao_r)} identical={g6}")
    print('GATE6', 'PASS' if g6 else 'FAIL'); ok = ok and g6
    # ---- gate 2 ----
    region_anchor = {'skin': A('skin'), 'iris': A('iris'), 'sclera': A('veil_white'),
                     'hair': A('hair'), 'cloth_white': A('cloth_white'),
                     'garment_black': A('garment_black'), 'belt_black': A('belt_black'),
                     'stocking': A('stocking'), 'iron': A('iron'),
                     'iron_cross': A('iron_cross'), 'sandal': A('sandal')}
    solids = {'Solenne_FaceKit_MouthLine': A('lip_deep'),
              'Solenne_FaceKit_OralCavity': np.array([lin2srgb(v) for v in (0.107, 0.018, 0.029)], dtype=np.float64),
              'Solenne_FaceKit_Teeth': np.array([lin2srgb(v) for v in (0.931, 0.931, 0.888)], dtype=np.float64),
              'Solenne_FaceKit_Tongue': np.array([lin2srgb(v) for v in (0.52, 0.16, 0.168)], dtype=np.float64)}
    g2 = True
    for mi, m in enumerate(cdoc['meshes']):
        rpr = rdoc['meshes'][mi]['primitives'][0]
        pos = acc(rdoc, rbin, rpr['attributes']['POSITION']).astype(np.float64)
        ridx = acc(rdoc, rbin, rpr['indices']).reshape(-1, 3).astype(np.int64)
        if m['name'] in solids:
            expect_tris = {tuple(sorted(t)) for t in ridx.tolist()}
            expected = solids[m['name']]; label = 'solid'
            groups = [(m['primitives'][0], label, expected)]
        else:
            treg = tri_regions(classify(m['name'], pos), ridx)
            expect_by_reg = {reg: {tuple(sorted(t)) for t in ridx[treg == reg].tolist()} for reg in set(treg.tolist())}
            groups = []
            for pr in m['primitives']:
                reg = cdoc['materials'][pr['material']]['name'].rsplit('__', 1)[-1]
                groups.append((pr, reg, region_anchor[reg]))
            # triangle partition check
            for pr, reg, _ in groups:
                got = {tuple(sorted(t)) for t in acc(cdoc, cbin, pr['indices']).reshape(-1, 3).astype(np.int64).tolist()}
                if got != expect_by_reg[reg]:
                    g2 = False; print(f"  {m['name']}/{reg} TRIANGLE PARTITION MISMATCH got={len(got)} expect={len(expect_by_reg[reg])}")
        for pr, reg, expected in groups:
            mat = cdoc['materials'][pr['material']]
            tex = cdoc['textures'][mat['pbrMetallicRoughness']['baseColorTexture']['index']]
            im = Image.open(io.BytesIO(img_bytes(cdoc, cbin, tex['source']))).convert('RGB')
            mean = np.asarray(im).astype(np.float64).reshape(-1, 3).mean(axis=0)
            diff = np.abs(mean - expected).max()
            good = diff <= TOL
            print(f"  {m['name']}/{reg} mean={mean.round(1)} anchor={expected} maxdiff={diff:.2f} {'OK' if good else 'FAIL'}")
            g2 = g2 and good
    print('GATE2', 'PASS' if g2 else 'FAIL'); ok = ok and g2
    print('ALL', 'PASS' if ok else 'FAIL')
    sys.exit(0 if ok else 1)

if __name__ == '__main__':
    main()
