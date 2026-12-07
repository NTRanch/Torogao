#!/usr/bin/env python3
"""T10 palette census: sample Solenne's keeper portrait of record
(moondeep-regeneration-20261127/solenne/solenne-sheet.png, sha256
5cdd2edcf28e77bf61b5ddebc6ba42bfe472a8b66f0c29a01f7f26695564ce83)
mechanically. Each anchor = median RGB of pixels inside a recorded
probe box (panel c1, top-left, the primary front full-body view),
after a recorded per-region filter. Provenance = box + filter +
pixel count. Deterministic: same input -> same anchors."""
import json, sys, hashlib
import numpy as np
from PIL import Image

SRC = sys.argv[1]; OUT = sys.argv[2]
img = Image.open(SRC).convert('RGB')
A = np.asarray(img).astype(np.int32)
print('portrait', img.size, 'sha256', hashlib.sha256(open(SRC,'rb').read()).hexdigest())

# (box x,y,w,h in sheet pixels, filter name)
PROBES = {
 'skin':        ((196,96,10,8), 'all'),
 'skin_thigh':  ((162,340,12,20), 'all'),
 'hair':        ((200,52,18,10), 'all'),
 'hair_shade':  ((155,200,12,16), 'all'),
 'hair_top':    ((196,58,22,12), 'all'),
 'iris':        ((192,78,42,9), 'violet2'),
 'lip':         ((204,101,18,8),  'red'),
 'cloth_white': ((196,168,20,14), 'all'),
 'veil_white':  ((163,70,9,20), 'all'),
 'garment_black':((206,380,16,30),'all'),
 'belt_black':  ((180,211,14,8), 'all'),
 'stocking':    ((158,490,12,24), 'all'),
 'iron':        ((128,252,14,20), 'all'),
 'iron_cross':  ((209,131,10,9), 'dark'),
 'sandal':      ((128,572,16,10), 'dark'),
 'teeth':       ((206,101,14,7),  'bright'),
 'lip_deep':    ((204,101,18,8),  'redtop'),
}
def filt(px, name):
    if name=='all': return px
    r,g,b = px[:,0],px[:,1],px[:,2]
    if name=='violet2':
        m = (b>=r) & ((b-g)>=4)
    elif name=='violet':
        m = (b>r) & ((b-np.minimum(r,g))>25)
    elif name=='redtop':
        d = r-b
        m = (d>=np.percentile(d,75)) & (r>b)
    elif name=='dark':
        m = (np.maximum(np.maximum(r,g),b)<100)
    elif name=='red':
        m = (r>b+15) & (r>g)
    elif name=='bright':
        m = (r>200)&(g>190)&(b>180)&(np.abs(r-b)<25)
    else: raise ValueError(name)
    return px[m] if m.any() else px

anchors = {}
for name,((x,y,w,h),fname) in PROBES.items():
    box = A[y:y+h, x:x+w].reshape(-1,3)
    sel = filt(box, fname)
    med = np.median(sel,axis=0)
    anchors[name] = {
      'hex': '#%02X%02X%02X' % tuple(int(round(v)) for v in med),
      'median_rgb': [float(v) for v in med],
      'mean_rgb': [float(v) for v in sel.mean(axis=0)],
      'box_xywh': [x,y,w,h], 'filter': fname,
      'pixels_used': int(len(sel)), 'pixels_box': int(len(box)),
      'sampleable': bool(len(sel)>=8),
      'panel': 'c1 (top-left), seed 271101',
    }
    print(name, anchors[name]['hex'], 'n=',len(sel),'/',len(box))
json.dump({'source': SRC, 'anchors': anchors}, open(OUT,'w'), indent=1, sort_keys=True)
print('wrote', OUT)
