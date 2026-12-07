#!/usr/bin/env python3
"""density_refit — torogao-meshfit density/topology re-fit tool (T12).

Re-fits named meshes of a GLB to a higher density:
  1. weld by exact POSITION (split-vertex soup -> indexed topology);
     weld-consistency of skin weights is ASSERTED, other attributes are
     group-mean carried with max deviations recorded; TEXCOORD_1 (the AO
     atlas channel) is first-occurrence carried and flagged approximate
     (AO re-bake is the finish tranche's job, never hidden here).
  2. welded-degenerate faces (zero area in position space) are dropped
     and counted.
  3. Loop subdivision x N for POSITION (boundary rule; irregular
     vertices - incident to nonmanifold edges or with != 2 boundary
     neighbours - are held fixed, counted), LINEAR subdivision for all
     other attributes (original vertices keep their exact attribute
     values; edge vertices are midpoint averages). Skin weights are
     interpolated as dense per-joint vectors and re-extracted as
     top-4 JOINTS_0/WEIGHTS_0; truncated mass is measured, not hidden.
  4. smooth (area-weighted) vertex normals are recomputed.
  5. all other meshes, the skin, nodes, materials and images are
     carried byte-identically (original binary chunk preserved as the
     buffer prefix; new accessors are appended).

Deterministic: edge vertices are indexed in sorted-edge order, all
iteration is over sorted structures. Run twice -> byte-identical GLB.

Usage: density_refit.py in.glb out.glb --meshes Solenne_Body,Solenne_Hair
       --loops 2 --report report.json
"""
import argparse, json, struct, sys
import numpy as np
from collections import Counter, defaultdict

CT = {5120: ('b',1),5121: ('B',1),5122: ('h',2),5123: ('H',2),5125: ('I',4),5126: ('f',4)}
NC = {'SCALAR':1,'VEC2':2,'VEC3':3,'VEC4':4,'MAT4':16}

def load_glb(path):
    d = open(path,'rb').read()
    assert d[:4] == b'glTF', 'not a GLB'
    ln = struct.unpack('<I', d[12:16])[0]
    j = json.loads(d[20:20+ln])
    off = 20+ln
    bln = struct.unpack('<I', d[off:off+4])[0]
    return j, bytearray(d[off+8:off+8+bln]), d

def acc_data(j, b, ai):
    a = j['accessors'][ai]; ncomp = NC[a['type']]
    fmt, sz = CT[a['componentType']]; dt = np.dtype(fmt).newbyteorder('<')
    shape = (a['count'], ncomp) if ncomp > 1 else (a['count'],)
    if 'bufferView' in a:
        bv = j['bufferViews'][a['bufferView']]
        o = bv.get('byteOffset',0) + a.get('byteOffset',0)
        stride = bv.get('byteStride')
        if stride and stride != ncomp*sz:
            raw = np.frombuffer(bytes(b), dtype=np.uint8, count=a['count']*stride, offset=o).reshape(a['count'], stride)
            arr = raw[:, :ncomp*sz].copy().view(dt).reshape(shape)
        else:
            arr = np.frombuffer(bytes(b), dtype=dt, count=a['count']*ncomp, offset=o).reshape(shape)
        arr = arr.astype(np.float64) if fmt == 'f' else np.array(arr)
    else:
        arr = np.zeros(shape, dtype=np.float64)
    if 'sparse' in a:
        sp = a['sparse']; out = np.zeros(shape, dtype=np.float64); out[:] = arr
        ibv = j['bufferViews'][sp['indices']['bufferView']]
        io = ibv.get('byteOffset',0) + sp['indices'].get('byteOffset',0)
        ifmt = CT[sp['indices']['componentType']][0]
        idx = np.frombuffer(bytes(b), dtype=np.dtype(ifmt).newbyteorder('<'), count=sp['count'], offset=io)
        vbv = j['bufferViews'][sp['values']['bufferView']]
        vo = vbv.get('byteOffset',0) + sp['values'].get('byteOffset',0)
        vals = np.frombuffer(bytes(b), dtype=dt, count=sp['count']*ncomp, offset=vo)
        vals = vals.reshape(sp['count'], ncomp) if ncomp > 1 else vals
        out[idx] = vals
        return out
    return arr

# ---------- topology helpers ----------
def edge_map(tris):
    """edge (a<b) -> list of (face, opposite vertex)"""
    em = defaultdict(list)
    for fi, t in enumerate(tris):
        a,b,c = int(t[0]), int(t[1]), int(t[2])
        em[(a,b) if a<b else (b,a)].append((fi,c))
        em[(b,c) if b<c else (c,b)].append((fi,a))
        em[(c,a) if c<a else (a,c)].append((fi,b))
    return em

def facet_metrics(pos, tris):
    v0,v1,v2 = pos[tris[:,0]], pos[tris[:,1]], pos[tris[:,2]]
    fn = np.cross(v1-v0, v2-v0); area2 = np.linalg.norm(fn, axis=1)
    ok = area2 > 0
    fnn = np.zeros_like(fn); fnn[ok] = fn[ok]/area2[ok,None]
    # dihedral over welded-position adjacency is computed by caller on welded mesh
    return 0.5*area2, fnn

def welded_dihedral(pos, tris):
    """mean / p95 dihedral angle (deg) between face normals sharing an edge."""
    _, fnn = facet_metrics(pos, tris)
    em = edge_map(tris)
    angs = []
    for e, fl in em.items():
        if len(fl) == 2:
            d = float(np.clip(np.dot(fnn[fl[0][0]], fnn[fl[1][0]]), -1, 1))
            angs.append(np.degrees(np.arccos(d)))
    if not angs: return None
    angs = np.array(angs)
    return {'edges2': len(angs), 'mean_deg': float(angs.mean()), 'p95_deg': float(np.percentile(angs,95))}

def census_part(j, b, prim):
    pos = acc_data(j, b, prim['attributes']['POSITION'])
    idx = acc_data(j, b, prim['indices']).reshape(-1,3).astype(np.int64)
    area, _ = facet_metrics(pos, idx)
    uniq, inv = np.unique(pos, axis=0, return_inverse=True)
    wtris = inv[idx]
    wkeep = np.array([len(set(t.tolist()))==3 for t in wtris])
    dih = welded_dihedral(uniq, wtris[wkeep]) if wkeep.any() else None
    # height-band vert counts (10 bands over Y span) on unique positions
    y = uniq[:,1]; bands = np.histogram(y, bins=10, range=(y.min(), y.max()))[0].tolist()
    return {'verts_indexed': int(len(pos)), 'tris': int(len(idx)),
            'unique_positions': int(len(uniq)),
            'split_ratio': float(len(pos)/max(1,len(uniq))),
            'face_area_mean': float(area.mean()), 'face_area_median': float(np.median(area)),
            'face_area_total': float(area.sum()),
            'welded_degenerate_tris': int((~wkeep).sum()),
            'welded_dihedral': dih, 'y_band_unique_verts': bands,
            'y_min': float(pos[:,1].min()), 'y_max': float(pos[:,1].max())}

# ---------- subdivision ----------
def subdivide(pos, attrs, tris, loops, report):
    """pos: Loop-smoothed. attrs: list of arrays (N,k) linearly subdivided.
    Returns (pos, attrs, tris)."""
    P = pos.copy(); A = [(a.copy(), m) for a, m in attrs]; T = tris.copy()
    for it in range(loops):
        em = edge_map(T)
        edges = sorted(em.keys())
        eidx = {e:i for i,e in enumerate(edges)}
        n_old = len(P)
        # neighbours + boundary neighbours
        neigh = defaultdict(set); bneigh = defaultdict(list)
        irregular_v = set()
        for (a,b), fl in em.items():
            neigh[a].add(b); neigh[b].add(a)
            if len(fl) == 1:
                bneigh[a].append(b); bneigh[b].append(a)
            elif len(fl) > 2:
                irregular_v.add(a); irregular_v.add(b)
        # --- Loop positions (vectorised)
        ea_idx = np.array([e[0] for e in edges]); eb_idx = np.array([e[1] for e in edges])
        newP = P.copy()
        held = 0
        # neighbour sums / valence
        nsum = np.zeros_like(P); ncnt = np.zeros(n_old)
        np.add.at(nsum, ea_idx, P[eb_idx]); np.add.at(nsum, eb_idx, P[ea_idx])
        np.add.at(ncnt, ea_idx, 1); np.add.at(ncnt, eb_idx, 1)
        # boundary neighbour sums / counts
        bsum = np.zeros_like(P); bcnt = np.zeros(n_old)
        for v, bn in bneigh.items():
            bsum[v] = P[bn].sum(axis=0); bcnt[v] = len(bn)
        for v in range(n_old):
            if v in irregular_v:
                held += 1; continue
            if bcnt[v] > 0:
                if bcnt[v] != 2:
                    held += 1; continue
                newP[v] = 0.75*P[v] + 0.125*bsum[v]
            else:
                n = ncnt[v]
                if n < 3:
                    held += 1; continue
                beta = (5.0/8.0 - (3.0/8.0 + 0.25*np.cos(2*np.pi/n))**2)/n
                newP[v] = (1-n*beta)*P[v] + beta*nsum[v]
        # edge points: interior edges get the Loop 3/8+1/8 rule
        opp_sum = np.zeros((len(edges),3)); opp_cnt = np.zeros(len(edges))
        for i,e in enumerate(edges):
            fl = em[e]
            if len(fl) == 2:
                opp_sum[i] = P[fl[0][1]] + P[fl[1][1]]; opp_cnt[i] = 1
        edgeP = 0.5*(P[ea_idx]+P[eb_idx])
        interior = opp_cnt > 0
        edgeP[interior] = 0.375*(P[ea_idx[interior]]+P[eb_idx[interior]]) + 0.125*opp_sum[interior]
        # --- linear attrs (vectorised); 'nearest' attrs take endpoint a
        newA = []
        for arr, mode in A:
            if mode == 'nearest':
                ea = arr[ea_idx]
            else:
                ea = 0.5*(arr[ea_idx]+arr[eb_idx])
            newA.append((np.vstack([arr, ea]), mode))
        P = np.vstack([newP, edgeP]); A = newA
        # --- new faces
        NT = np.zeros((len(T)*4,3), dtype=np.int64)
        for fi,t in enumerate(T):
            a,b,c = int(t[0]), int(t[1]), int(t[2])
            ab = n_old + eidx[(a,b) if a<b else (b,a)]
            bc = n_old + eidx[(b,c) if b<c else (c,b)]
            ca = n_old + eidx[(c,a) if c<a else (a,c)]
            NT[fi*4:fi*4+4] = [[a,ab,ca],[ab,b,bc],[ca,bc,c],[ab,bc,ca]]
        T = NT
        report.append({'iter': it+1, 'verts': int(len(P)), 'tris': int(len(T)),
                       'edges': len(edges), 'held_irregular_or_boundary_verts': int(held)})
    return P, A, T

def smooth_normals(pos, tris):
    v0,v1,v2 = pos[tris[:,0]], pos[tris[:,1]], pos[tris[:,2]]
    fn = np.cross(v1-v0, v2-v0)
    n = np.zeros_like(pos)
    for k in range(3):
        np.add.at(n, tris[:,k], fn)
    ln = np.linalg.norm(n, axis=1); ln[ln==0] = 1.0
    return n/ln[:,None]

# ---------- GLB writing ----------
class Writer:
    def __init__(self, j, b):
        self.j = json.loads(json.dumps(j))  # deep copy
        self.buf = bytearray(b)
        if len(self.buf) % 4: self.buf += b'\x00'*(4-len(self.buf)%4)
    def add_accessor(self, arr, comptype, atype, minmax=False):
        fmt, sz = CT[comptype]; dt = np.dtype(fmt).newbyteorder('<')
        data = np.ascontiguousarray(arr.astype(dt))
        raw = data.tobytes()
        off = len(self.buf)
        bv = {'buffer':0, 'byteOffset':off, 'byteLength':len(raw)}
        self.j['bufferViews'].append(bv)
        acc = {'bufferView': len(self.j['bufferViews'])-1, 'componentType': comptype,
               'count': int(data.shape[0]), 'type': atype}
        if minmax:
            acc['min'] = data.min(axis=0).tolist() if data.ndim>1 else [float(data.min())]
            acc['max'] = data.max(axis=0).tolist() if data.ndim>1 else [float(data.max())]
        self.j['accessors'].append(acc)
        self.buf += raw
        if len(self.buf) % 4: self.buf += b'\x00'*(4-len(self.buf)%4)
        return len(self.j['accessors'])-1
    def add_sparse(self, dense, comptype, atype):
        """sparse-encode a dense float array where that is smaller; else dense."""
        nz = np.nonzero(np.abs(dense).sum(axis=1) > 0)[0] if dense.ndim>1 else np.nonzero(dense)[0]
        if len(nz) >= 0.5*len(dense):
            return self.add_accessor(dense, comptype, atype)
        fmt, sz = CT[comptype]; dt = np.dtype(fmt).newbyteorder('<')
        # indices bufferView
        idata = nz.astype(np.dtype('I').newbyteorder('<')).tobytes()
        off = len(self.buf); self.j['bufferViews'].append({'buffer':0,'byteOffset':off,'byteLength':len(idata)})
        ibv = len(self.j['bufferViews'])-1; self.buf += idata
        if len(self.buf)%4: self.buf += b'\x00'*(4-len(self.buf)%4)
        vdata = np.ascontiguousarray(dense[nz].astype(dt)).tobytes()
        off = len(self.buf); self.j['bufferViews'].append({'buffer':0,'byteOffset':off,'byteLength':len(vdata)})
        vbv = len(self.j['bufferViews'])-1; self.buf += vdata
        if len(self.buf)%4: self.buf += b'\x00'*(4-len(self.buf)%4)
        acc = {'componentType': comptype, 'count': int(len(dense)), 'type': atype,
               'sparse': {'count': int(len(nz)),
                          'indices': {'bufferView': ibv, 'componentType': 5125},
                          'values': {'bufferView': vbv}}}
        self.j['accessors'].append(acc)
        return len(self.j['accessors'])-1
    def finish(self, path):
        self.j['buffers'][0]['byteLength'] = len(self.buf)
        js = json.dumps(self.j, separators=(',',':')).encode()
        if len(js)%4: js += b' '*(4-len(js)%4)
        buf = bytes(self.buf)
        if len(buf)%4: buf += b'\x00'*(4-len(buf)%4)
        with open(path,'wb') as f:
            f.write(b'glTF' + struct.pack('<II',2,12+8+len(js)+8+len(buf)))
            f.write(struct.pack('<I',len(js)) + b'JSON' + js)
            f.write(struct.pack('<I',len(buf)) + b'BIN\x00' + buf)

def refit_part(j, b, prim, njoints, loops, rep):
    pos = acc_data(j, b, prim['attributes']['POSITION'])
    idx = acc_data(j, b, prim['indices']).reshape(-1,3).astype(np.int64)
    J = acc_data(j, b, prim['attributes']['JOINTS_0']).astype(np.int64)
    W = acc_data(j, b, prim['attributes']['WEIGHTS_0'])
    # weld by exact position
    uniq, inv, counts = np.unique(pos, axis=0, return_inverse=True, return_counts=True)
    rep['weld'] = {'indexed_verts': int(len(pos)), 'unique_positions': int(len(uniq))}
    # skin weld-consistency ASSERT
    dense = np.zeros((len(pos), njoints))
    for v in range(len(pos)):
        for s in range(4):
            if W[v,s] > 0: dense[v, J[v,s]] = W[v,s]
    first_idx = np.full(len(uniq), len(pos))
    np.minimum.at(first_idx, inv, np.arange(len(pos)))
    wdense = dense[first_idx]
    wmax_dev = float(np.abs(dense - wdense[inv]).max()) if len(pos) else 0.0
    rep['weld']['skin_max_dev_within_groups'] = wmax_dev
    assert wmax_dev == 0.0, 'skin weights differ within a position group - weld unsafe'
    def group_mean(arr, first_only=False):
        if first_only:
            out = np.zeros((len(uniq), arr.shape[1])); dev = 0.0
            first_idx = np.full(len(uniq), len(arr))
            np.minimum.at(first_idx, inv, np.arange(len(arr)))
            out = arr[first_idx]
            dev = float(np.abs(arr - out[inv]).max())
            return out, dev
        sums = np.zeros((len(uniq), arr.shape[1]))
        np.add.at(sums, inv, arr)
        out = sums / counts[:,None]
        dev = float(np.abs(arr - out[inv]).max()) if len(arr) else 0.0
        return out, dev
    wpos = uniq
    attr_names = [k for k in prim['attributes'] if k not in ('POSITION','NORMAL','JOINTS_0','WEIGHTS_0')]
    wattrs = {}; rep['weld']['attr_max_dev'] = {}; rep['weld']['attr_groups_with_dev'] = {}
    for name in attr_names:
        arr = acc_data(j, b, prim['attributes'][name])
        # TEXCOORD_1 = AO atlas channel, COLOR_1 = categorical ushort data
        # channel (11 unique rows on Body, 1 on Hair): both first-occurrence.
        first = (name in ('TEXCOORD_1','COLOR_1'))
        w, dev = group_mean(arr, first_only=first)
        wattrs[name] = w; rep['weld']['attr_max_dev'][name] = dev
        rep['weld']['attr_groups_with_dev'][name] = int((np.abs(arr - w[inv]).max(axis=1) > 0).sum())
    # morphs (weld mean)
    wmorphs = []; rep['weld']['morph_max_dev'] = []
    for t in prim.get('targets', []):
        entry = {}
        for key, ai in t.items():
            arr = acc_data(j, b, ai)
            w, dev = group_mean(arr)
            entry[key] = w; rep['weld']['morph_max_dev'].append({'key':key,'dev':dev})
        wmorphs.append(entry)
    # welded tris, drop degenerate
    wtris = inv[idx]
    keep = np.array([len(set(t.tolist()))==3 for t in wtris])
    dropped_area, _ = facet_metrics(pos, idx[~keep]) if (~keep).any() else (np.zeros(0), None)
    rep['weld']['degenerate_tris_dropped'] = int((~keep).sum())
    rep['weld']['degenerate_tris_area_total'] = float(dropped_area.sum()) if len(dropped_area) else 0.0
    T = wtris[keep]
    # attribute stack for linear subdivision: dense skin, uv/colors, morph deltas
    stack = [(wdense, 'linear')]
    stack_keys = ['__skin__']
    for name in attr_names:
        mode = 'nearest' if name == 'COLOR_1' else 'linear'
        stack.append((wattrs[name], mode)); stack_keys.append(name)
    morph_stack_idx = []
    for mi, entry in enumerate(wmorphs):
        for key in ('POSITION','NORMAL'):
            if key in entry:
                morph_stack_idx.append((mi,key,len(stack)))
                stack.append((entry[key], 'linear')); stack_keys.append(f'morph{mi}:{key}')
    sub_rep = []
    P, Araw, T = subdivide(wpos, stack, T, loops, sub_rep)
    A = [arr for arr, _ in Araw]
    rep['subdivision'] = sub_rep
    skin_new = A[0]
    # top-4 extraction
    order = np.argsort(-skin_new, axis=1)
    top4 = order[:, :4]; w4 = np.take_along_axis(skin_new, top4, axis=1)
    total = skin_new.sum(axis=1)
    kept = w4.sum(axis=1)
    rep['skin'] = {'max_support': int((skin_new > 0).sum(axis=1).max()),
                   'verts_support_gt4': int(((skin_new > 0).sum(axis=1) > 4).sum()),
                   'truncated_mass_fraction': float((total-kept).sum()/max(1e-12,total.sum())),
                   'zero_weight_verts': int((kept <= 0).sum())}
    w4 = w4 / np.maximum(kept, 1e-12)[:,None]
    # per-joint mass delta vs original welded
    orig_mass = wdense.sum(axis=0); new_mass = skin_new.sum(axis=0)
    rep['skin']['per_joint_mass_max_abs_delta'] = float(np.abs(orig_mass/orig_mass.sum() - new_mass/new_mass.sum()).max())
    normals = smooth_normals(P, T)
    out = {'POSITION': P, 'NORMAL': normals, 'JOINTS_0': top4.astype(np.uint16),
           'WEIGHTS_0': w4, 'indices': T}
    for name in attr_names:
        out[name] = A[stack_keys.index(name)]
    morphs_out = []
    for mi, entry in enumerate(wmorphs):
        e = {}
        for key in entry:
            si = [s for (m2,k2,s) in morph_stack_idx if m2==mi and k2==key][0]
            e[key] = A[si]
        morphs_out.append(e)
    out['targets'] = morphs_out
    rep['result'] = {'verts': int(len(P)), 'tris': int(len(T))}
    return out

def main():
    ap = argparse.ArgumentParser()
    ap.add_argument('inp'); ap.add_argument('out')
    ap.add_argument('--meshes', required=True)
    ap.add_argument('--loops', type=int, default=2)
    ap.add_argument('--report', required=True)
    a = ap.parse_args()
    j, b, _ = load_glb(a.inp)
    njoints = len(j['skins'][0]['joints'])
    targets = set(a.meshes.split(','))
    report = {'input': a.inp, 'loops': a.loops, 'census': {}, 'parts': {}}
    for m in j['meshes']:
        report['census'][m['name']] = census_part(j, b, m['primitives'][0])
    w = Writer(j, b)
    for mi, m in enumerate(j['meshes']):
        if m['name'] not in targets: continue
        prim = m['primitives'][0]
        rep = {}
        out = refit_part(j, b, prim, njoints, a.loops, rep)
        report['parts'][m['name']] = rep
        nprim = dict(prim)
        attrs = {}
        attrs['POSITION'] = w.add_accessor(out['POSITION'], 5126, 'VEC3', minmax=True)
        attrs['NORMAL'] = w.add_accessor(out['NORMAL'], 5126, 'VEC3')
        for name in prim['attributes']:
            if name in ('POSITION','NORMAL','JOINTS_0','WEIGHTS_0'): continue
            oacc = j['accessors'][prim['attributes'][name]]
            atype = oacc['type']; oct_ = oacc['componentType']
            arr = out[name]
            if oct_ != 5126:  # integer channel: round + clip to its range
                fmt, _sz = CT[oct_]
                info = np.iinfo(np.dtype(fmt))
                arr = np.clip(np.round(arr), info.min, info.max)
            attrs[name] = w.add_accessor(arr, oct_, atype)
        jct = j['accessors'][prim['attributes']['JOINTS_0']]['componentType']
        attrs['JOINTS_0'] = w.add_accessor(out['JOINTS_0'], jct, 'VEC4')
        attrs['WEIGHTS_0'] = w.add_accessor(out['WEIGHTS_0'], 5126, 'VEC4')
        nprim['attributes'] = attrs
        nprim['indices'] = w.add_accessor(out['indices'].reshape(-1), 5125, 'SCALAR')
        if 'targets' in prim:
            nt = []
            for e in out['targets']:
                ne = {}
                for key, arr in e.items():
                    ne[key] = w.add_sparse(arr, 5126, 'VEC3')
                nt.append(ne)
            nprim['targets'] = nt
        w.j['meshes'][mi]['primitives'][0] = nprim
    w.finish(a.out)
    json.dump(report, open(a.report,'w'), indent=1)
    print(json.dumps(report['parts'], indent=1))

if __name__ == '__main__':
    main()
