#!/usr/bin/env python3
"""T10 bundle attach: the estate bundle author (author_solenne_bundle_v2)
drops images/textures from its bundle GLB by design (AO rides in
packed.rgba). This step re-attaches the candidate's ALBEDO bindings
(images 1..N, textures, samplers; matched by material name) into a
bundle GLB so render3d-toon-still's Family-B albedo path consumes
them. AO image is NOT re-attached (bundle convention unchanged).
Usage: attach_albedo.py BUNDLE_GLB POSED_CANDIDATE_GLB OUT_GLB"""
import json, struct, sys
sys.path.insert(0, '.')
from albedo_author import load_glb

def main():
    bun_p, cand_p, out_p = sys.argv[1:4]
    bdoc, bbin = load_glb(bun_p)
    cdoc, cbin = load_glb(cand_p)
    # candidate albedo images: all except image 0 (the AO atlas)
    def img_bytes(doc, binb, ii):
        bv = doc['bufferViews'][doc['images'][ii]['bufferView']]
        o = bv.get('byteOffset', 0)
        return bytes(binb[o:o + bv['byteLength']])
    out = bdoc
    bin_new = bytearray(bbin)
    while len(bin_new) % 4: bin_new.append(0)
    out.setdefault('samplers', [])
    samp_map = {}
    for si, s in enumerate(cdoc.get('samplers', [])):
        samp_map[si] = len(out['samplers']); out['samplers'].append(s)
    img_map = {}
    for ii in range(1, len(cdoc['images'])):
        pb = img_bytes(cdoc, cbin, ii)
        while len(bin_new) % 4: bin_new.append(0)
        bv_i = len(out['bufferViews'])
        out['bufferViews'].append({'buffer': 0, 'byteOffset': len(bin_new), 'byteLength': len(pb)})
        bin_new += pb
        img_map[ii] = len(out['images'])
        nim = dict(cdoc['images'][ii]); nim['bufferView'] = bv_i
        out['images'].append(nim)
    tex_map = {}
    for ti, t in enumerate(cdoc['textures']):
        if t['source'] == 0: continue  # AO texture: bundle convention, skip
        nt = {'source': img_map[t['source']]}
        if 'sampler' in t: nt['sampler'] = samp_map[t['sampler']]
        tex_map[ti] = len(out['textures']); out['textures'].append(nt)
    cand_mat = {m['name']: m for m in cdoc['materials']}
    n_att = 0
    for m in out['materials']:
        cm = cand_mat.get(m['name'])
        if not cm: continue
        bct = cm.get('pbrMetallicRoughness', {}).get('baseColorTexture')
        if bct:
            m.setdefault('pbrMetallicRoughness', {})['baseColorTexture'] = {
                'index': tex_map[bct['index']], 'texCoord': bct.get('texCoord', 0)}
            n_att += 1
    out['buffers'][0]['byteLength'] = len(bin_new)
    js = json.dumps(out, separators=(',', ':')).encode()
    js += b' ' * ((4 - len(js) % 4) % 4)
    total = 12 + 8 + len(js) + 8 + len(bin_new)
    res = b'glTF' + struct.pack('<II', 2, total)
    res += struct.pack('<I', len(js)) + b'JSON' + js
    res += struct.pack('<I', len(bin_new)) + b'BIN\x00' + bytes(bin_new)
    open(out_p, 'wb').write(res)
    import hashlib
    print(f'attach: {n_att} materials bound, {len(img_map)} images appended, sha256 {hashlib.sha256(res).hexdigest()}')

if __name__ == '__main__':
    main()
