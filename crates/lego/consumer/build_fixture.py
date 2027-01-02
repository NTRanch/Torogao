# Fixture generator for the lego consumer: a stepped pyramid
# (three tiers) authored as ONE closed surface, with corner UVs
# ((x+3)/6, (y+3)/6). Original synthetic fixture — no seller asset.
#
# Usage: python3 build_fixture.py fixture.obj

import sys

# Rings: (z, half-size), bottom to top. Consecutive rings with the
# same half-size form a wall; with the same z, a ledge.
# z starts at half the shipped z-pitch (0.121) and x/y are offset
# by 0.1, so no grid centre coincides with the surface (a centre ON
# the surface is indeterminate by the converter's stated rule).
OFF = 0.1
RINGS = [
    (0.121, 3.0),
    (1.321, 3.0),
    (1.321, 2.0),
    (2.541, 2.0),
    (2.541, 1.0),
    (4.021, 1.0),
]


def ring_verts(z, h):
    # CCW seen from +z.
    return [(-h, -h, z), (h, -h, z), (h, h, z), (-h, h, z)]


def main():
    out_path = sys.argv[1]
    verts = []
    uvs = []
    faces = []  # (vert_idx, uv_idx) quads, 1-based at write time

    ring_ids = []
    for z, h in RINGS:
        ids = []
        for x, y, zz in ring_verts(z, h):
            verts.append((x + OFF, y + OFF, zz))
            uvs.append(((x + 3.0) / 6.0, (y + 3.0) / 6.0))
            ids.append(len(verts))  # 1-based; uv index == vert index
        ring_ids.append(ids)

    def quad(a, b, c, d):
        faces.append([(a, a), (b, b), (c, c), (d, d)])

    # Bottom face (normal -z): ring 0 reversed.
    r0 = ring_ids[0]
    quad(r0[0], r0[3], r0[2], r0[1])
    # Walls and ledges between consecutive rings.
    for r in range(len(RINGS) - 1):
        lo, hi = ring_ids[r], ring_ids[r + 1]
        for i in range(4):
            j = (i + 1) % 4
            quad(lo[i], lo[j], hi[j], hi[i])
    # Top face (normal +z).
    rt = ring_ids[-1]
    quad(rt[0], rt[1], rt[2], rt[3])

    with open(out_path, "w") as fh:
        for x, y, z in verts:
            fh.write(f"v {x:.6f} {y:.6f} {z:.6f}\n")
        for u, v in uvs:
            fh.write(f"vt {u:.6f} {v:.6f}\n")
        for f in faces:
            fh.write("f " + " ".join(f"{vi}/{ti}" for vi, ti in f) + "\n")
    print(f"fixture: {len(verts)} verts, {len(faces)} quads -> {out_path}")


if __name__ == "__main__":
    main()
