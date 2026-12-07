import json, struct, sys, math
import numpy as np

def load(p):
    d = open(p,'rb').read()
    ln = struct.unpack('<I', d[12:16])[0]
    j = json.loads(d[20:20+ln])
    off = 20+ln
    bln = struct.unpack('<I', d[off:off+4])[0]
    return j, bytearray(d[off+8:off+8+bln])

def acc_data(j, b, ai):
    a = j['accessors'][ai]
    if 'sparse' in a:
        ncomp = {'SCALAR':1,'VEC2':2,'VEC3':3,'VEC4':4,'MAT4':16}[a['type']]
        fmt = {5126:'f',5123:'H',5125:'I',5121:'B'}[a['componentType']]
        out = np.zeros((a['count'], ncomp))
        sp = a['sparse']
        def raw(acc, count, nc, ctype=None):
            bv = j['bufferViews'][acc['bufferView']]
            o = bv.get('byteOffset',0)+acc.get('byteOffset',0)
            f2 = {5126:'f',5123:'H',5125:'I',5121:'B'}[acc.get('componentType', ctype)]
            return np.frombuffer(bytes(b[o:o+count*nc*struct.calcsize(f2)]), dtype=f2).reshape(count, nc)
        idx = raw(sp['indices'], sp['count'], 1).reshape(-1).astype(int)
        vals = raw(sp['values'], sp['count'], ncomp, a['componentType'])
        out[idx] = vals.astype(np.float64) if fmt=='f' else vals
        return out
    bv = j['bufferViews'][a['bufferView']]
    o = bv.get('byteOffset',0)+a.get('byteOffset',0)
    n = a['count']
    ct = a['componentType']; ty = a['type']
    ncomp = {'SCALAR':1,'VEC2':2,'VEC3':3,'VEC4':4,'MAT4':16}[ty]
    fmt = {5126:'f',5123:'H',5125:'I',5121:'B'}[ct]
    arr = np.frombuffer(bytes(b[o:o+n*ncomp*struct.calcsize(fmt)]), dtype=fmt).reshape(n, ncomp)
    return arr.astype(np.float64) if fmt=='f' else arr

def quat_mul(a, b):
    ax,ay,az,aw = a; bx,by,bz,bw = b
    return np.array([
        aw*bx + ax*bw + ay*bz - az*by,
        aw*by - ax*bz + ay*bw + az*bx,
        aw*bz + ax*by - ay*bx + az*bw,
        aw*bw - ax*bx - ay*by - az*bz])

def quat_mat(q):
    x,y,z,w = q
    return np.array([
        [1-2*(y*y+z*z), 2*(x*y-z*w), 2*(x*z+y*w)],
        [2*(x*y+z*w), 1-2*(x*x+z*z), 2*(y*z-x*w)],
        [2*(x*z-y*w), 2*(y*z+x*w), 1-2*(x*x+y*y)]])

def euler_quat(x,y,z):  # XYZ intrinsic, Blender pose convention approximation
    qx = np.array([math.sin(x/2),0,0,math.cos(x/2)])
    qy = np.array([0,math.sin(y/2),0,math.cos(y/2)])
    qz = np.array([0,0,math.sin(z/2),math.cos(z/2)])
    return quat_mul(quat_mul(qx,qy),qz)

def node_local(n):
    t = np.array(n.get('translation',[0,0,0]),dtype=float)
    q = np.array(n.get('rotation',[0,0,0,1]),dtype=float)
    s = np.array(n.get('scale',[1,1,1]),dtype=float)
    M = np.eye(4); M[:3,:3] = quat_mat(q)*s; M[:3,3] = t
    return M, q, t, s

src, out_p, pose = sys.argv[1], sys.argv[2], sys.argv[3]
j, b = load(src)

POSES = {
 'none': {},
 'idle':   {'mixamorig:Head':(2,0,4),'mixamorig:Spine':(1,0,1),'mixamorig:LeftArm':(0,0,4),'mixamorig:RightArm':(0,0,-4)},
 'action': {'mixamorig:RightArm':(0,0,-155),'mixamorig:RightForeArm':(0,0,-25),'mixamorig:RightHand':(0,0,-15),
            'mixamorig:Head':(-3,0,-3),'mixamorig:Spine1':(0,0,-2),'mixamorig:LeftArm':(0,0,10)},
}
KEYS = {
 'none': {},
 'idle':   {'Fac_Mth_Smile':0.55,'Fac_Eye_HalfClose':0.25,'Fac_Ebr_Relax':0.5},
 'action': {'Fac_Mth_Laugh':0.7,'Fac_Eye_SmileClose':0.6,'Fac_Ebr_Up':0.4},
}
prot = POSES[pose]; keys = KEYS[pose]

nodes = j['nodes']
parent = {}
for i,n in enumerate(nodes):
    for c in n.get('children',[]): parent[c]=i
def globals_with(extra_rot):
    G = [None]*len(nodes)
    def comp(i):
        if G[i] is not None: return G[i]
        n = nodes[i]
        M,q,t,s = node_local(n)
        if extra_rot and n.get('name') in extra_rot:
            dq = euler_quat(*[math.radians(v) for v in extra_rot[n['name']]])
            q2 = quat_mul(q, dq)
            M = np.eye(4); M[:3,:3] = quat_mat(q2)*s; M[:3,3] = t
        if i in parent: M = comp(parent[i]) @ M
        G[i] = M; return M
    for i in range(len(nodes)): comp(i)
    return G

Gb = globals_with(None)
Gp = globals_with(prot)
skin = j['skins'][0]
joints = skin['joints']
ibms = acc_data(j, b, skin['inverseBindMatrices']).reshape(-1,4,4).transpose(0,2,1)  # glTF column-major -> row
skin_mats = []
for k, ji in enumerate(joints):
    skin_mats.append(Gp[ji] @ ibms[k])
skin_mats = np.array(skin_mats)
bind_mats = np.array([Gb[ji] @ ibms[k] for k, ji in enumerate(joints)])

for m in j['meshes']:
    for pr in m['primitives']:
        attrs = pr['attributes']
        pos = acc_data(j, b, attrs['POSITION']).copy()
        base = pos.copy()
        # morphs
        names = (m.get('extras') or {}).get('targetNames', [])
        for ti, tgt in enumerate(pr.get('targets', [])):
            nm = names[ti] if ti < len(names) else None
            if nm in keys and keys[nm]:
                pos = pos + keys[nm]*acc_data(j, b, tgt['POSITION'])
        if 'JOINTS_0' in attrs and 'WEIGHTS_0' in attrs:
            jj = acc_data(j, b, attrs['JOINTS_0']).astype(int)
            ww = acc_data(j, b, attrs['WEIGHTS_0']).astype(float)
            ph = np.concatenate([pos, np.ones((len(pos),1))], axis=1)
            out = np.zeros_like(pos)
            # straightforward loop over joints present
            out = np.zeros_like(pos)
            for ji in np.unique(jj):
                mask = (jj == ji)
                wsel = np.where(mask, ww, 0.0).sum(axis=1)
                sel = wsel > 0
                if sel.any():
                    out[sel] += wsel[sel,None] * (ph[sel] @ skin_mats[ji].T)[:,:3]
            pos = out
        # write back
        a = j['accessors'][attrs['POSITION']]
        bv = j['bufferViews'][a['bufferView']]
        o = bv.get('byteOffset',0)+a.get('byteOffset',0)
        b[o:o+len(pos)*12] = pos.astype('<f4').tobytes()
        a['min'] = pos.min(axis=0).tolist(); a['max'] = pos.max(axis=0).tolist()

js = json.dumps(j, separators=(',',':')).encode()
js += b' ' * ((4 - len(js) % 4) % 4)
res = b'glTF' + struct.pack('<II', 2, 12 + 8 + len(js) + 8 + len(b))
res += struct.pack('<I', len(js)) + b'JSON' + js
res += struct.pack('<I', len(b)) + b'BIN\x00' + bytes(b)
open(out_p,'wb').write(res)
print('LBS-OK', pose, out_p)
