#!/usr/bin/env python3
"""Export a show JSON as a torogao-motion-clip/1 document + the
character SkeletonDef it binds to.

The clip format's identifier charset ([A-Za-z0-9_-]) cannot carry the
glTF skin's Mixamo names ('mixamorig:Hips'), so the character def
renames bones 'mixamorig:X' -> 'mixamorig_X' and records the mapping
in the def document itself. Face channels are the Fac_ morph names
(already charset-clean). Frame grid: the format evaluates at 60 Hz;
show keys (24 fps) are scaled x2.5 onto that grid.

Usage: gen_clip.py <show.json> <girl.glb> <out_prefix>
Writes <out_prefix>-skeleton.json, <out_prefix>-channels.json,
<out_prefix>.clip.json"""
import hashlib
import json
import math
import struct
import sys


def read_glb_nodes(path):
    with open(path, "rb") as fh:
        data = fh.read()
    assert data[:4] == b"glTF"
    jlen = struct.unpack("<I", data[12:16])[0]
    doc = json.loads(data[20:20 + jlen])
    return doc


def quat_from_euler_xyz(rx, ry, rz):
    """Blender pose-bone 'XYZ' euler (radians) -> [x, y, z, w]."""
    cx, sx = math.cos(rx / 2), math.sin(rx / 2)
    cy, sy = math.cos(ry / 2), math.sin(ry / 2)
    cz, sz = math.cos(rz / 2), math.sin(rz / 2)
    # q = qz * qy * qx (extrinsic Z over Y over X == Blender XYZ order)
    qx = (sx, 0.0, 0.0, cx)
    qy = (0.0, sy, 0.0, cy)
    qz = (0.0, 0.0, sz, cz)

    def mul(a, b):
        ax, ay, az, aw = a
        bx, by, bz, bw = b
        return (aw * bx + ax * bw + ay * bz - az * by,
                aw * by - ax * bz + ay * bw + az * bx,
                aw * bz + ax * by - ay * bx + az * bw,
                aw * bw - ax * bx - ay * by - az * bz)
    x, y, z, w = mul(qz, mul(qy, qx))
    n = math.sqrt(x * x + y * y + z * z + w * w)
    return [x / n, y / n, z / n, w / n]


def clip_name(bone):
    return bone.replace(":", "_")


def main():
    show = json.load(open(sys.argv[1]))
    doc = read_glb_nodes(sys.argv[2])
    prefix = sys.argv[3]
    slug = show["girl"]
    skin = doc["skins"][0]
    nodes = doc["nodes"]
    bones = []
    mapping = {}
    rest = {}
    for ji in skin["joints"]:
        node = nodes[ji]
        gname = node["name"]
        cname = clip_name(gname)
        bones.append(cname)
        mapping[cname] = gname
        rest[cname] = {
            "translation": node.get("translation", [0.0, 0.0, 0.0]),
            "rotation": node.get("rotation", [0.0, 0.0, 0.0, 1.0]),
            "scale": node.get("scale", [1.0, 1.0, 1.0]),
        }
    defdoc = {"format": "torogao-models-skeleton/1", "def": "%s-rig/1" % slug,
              "bones": bones, "glb_bone_names": mapping, "rest": rest}
    defbytes = json.dumps(defdoc, separators=(",", ":"), sort_keys=True).encode()
    defsha = hashlib.sha256(defbytes).hexdigest()
    with open(prefix + "-skeleton.json", "wb") as fh:
        fh.write(defbytes)

    scale = 60.0 / show["fps"]
    frames = int(round(show["frames"] * scale))
    bones_used = []
    for k in show["keys"]:
        for b in k["pose"]:
            if b not in bones_used:
                bones_used.append(b)
    body_tracks = []
    for b in sorted(bones_used):
        rot = []
        for k in show["keys"]:
            r = k["pose"].get(b, [0, 0, 0])
            rot.append({"frame": int(round(k["f"] * scale)),
                        "value": quat_from_euler_xyz(
                            *[math.radians(x) for x in r]),
                        "interpolation": "linear"})
        track = {"bone": clip_name(b), "rotation": rot}
        if b == "mixamorig:Hips":
            track["translation"] = [
                {"frame": int(round(k["f"] * scale)),
                 "value": [float(x) for x in k["hips_loc"]],
                 "interpolation": "linear"} for k in show["keys"]]
        body_tracks.append(track)
    channels = set()
    for k in show["keys"]:
        channels |= set(k["morphs"])
    channels = sorted(channels)
    with open(prefix + "-channels.json", "w") as fh:
        json.dump(channels, fh)
    face_tracks = []
    for ch in channels:
        face_tracks.append({"channel": ch, "keys": [
            {"frame": int(round(k["f"] * scale)),
             "value": float(k["morphs"].get(ch, 0.0)),
             "interpolation": "linear"} for k in show["keys"]]})
    clip = {
        "format": "torogao-motion-clip/1",
        "id": "%s-%s" % (slug, show["kind"]),
        "skeleton": {"def": "%s-rig/1" % slug, "sha256": defsha},
        "frames": frames,
        "loop": False,
        "groups": [
            {"kind": "body", "tracks": body_tracks},
            {"kind": "camera", "mode": "static"},
            {"kind": "face", "tracks": face_tracks},
            {"kind": "hands"},
        ],
        "provenance": {"format": "torogao-take-provenance/1", "groups": [
            {"group": g, "source_class": "authored", "converter": "authored"}
            for g in ("body", "camera", "face", "hands")]},
    }
    with open(prefix + ".clip.json", "w") as fh:
        json.dump(clip, fh, indent=1)
    print("clip written:", prefix + ".clip.json", "frames", frames,
          "body tracks", len(body_tracks), "face tracks", len(face_tracks),
          "def sha", defsha[:12])


if __name__ == "__main__":
    main()
