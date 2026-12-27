import os, sys, json

# RPG Maker MV/MZ -> fleet content pack converter (G-T4: generalised
# from the Exploited Innocence seat instrument of record).
#
# Usage:
#   convert.py                      EI seat defaults (MV), as before
#   convert.py <game_root> <out>    auto-detect: <root>/data/ (MZ) or
#                                   <root>/www/data/ (MV)
# MZ packs carry "dialect": "mz"; MV packs keep their historical
# form and the player defaults an absent key to MV.

def convert(data_dir, out_path, dialect):
    sysj = json.load(open(os.path.join(data_dir, "System.json")))
    infos = json.load(open(os.path.join(data_dir, "MapInfos.json")))
    names = {m["id"]: m["name"] for m in infos if m}
    def cmdlist(lst):
        return [{"c": c.get("code", 0), "i": c.get("indent", 0), "p": c.get("parameters", [])} for c in lst]
    maps = []
    for mid in sorted(names):
        p = os.path.join(data_dir, f"Map{mid:03d}.json")
        if not os.path.exists(p):
            continue
        d = json.load(open(p))
        evs = []
        for ev in d.get("events", []):
            if not ev:
                continue
            pages = []
            for pg in ev.get("pages", []):
                cond = pg.get("conditions", {})
                pages.append({"cond": {k: cond.get(k) for k in ("switch1Valid", "switch1Id", "switch2Valid", "switch2Id", "variableValid", "variableId", "variableValue", "selfSwitchValid", "selfSwitchCh", "itemValid", "itemId", "actorValid", "actorId")},
                              "trigger": pg.get("trigger", 0), "list": cmdlist(pg.get("list", []))})
            evs.append({"id": ev["id"], "name": ev.get("name", ""), "x": ev.get("x", 0), "y": ev.get("y", 0), "pages": pages})
        maps.append({"id": mid, "name": names[mid], "w": d.get("width", 0), "h": d.get("height", 0),
                     "tiles": d.get("data", []), "events": evs})
    ces = []
    for ev in json.load(open(os.path.join(data_dir, "CommonEvents.json"))):
        if ev:
            ces.append({"id": ev["id"], "name": ev.get("name", ""), "trigger": ev.get("trigger", 0), "switchId": ev.get("switchId", 1), "list": cmdlist(ev.get("list", []))})
    # MV packs keep their historical byte form (no dialect key; the
    # player defaults an absent key to MV). Only MZ packs carry it.
    pack = {"title": sysj.get("gameTitle")}
    if dialect == "mz":
        pack["dialect"] = "mz"
    pack.update({"startMapId": sysj.get("startMapId"), "startX": sysj.get("startX"), "startY": sysj.get("startY"),
            "switches": sysj.get("switches", []), "variables": sysj.get("variables", []),
            "partyMembers": sysj.get("partyMembers", []), "maps": maps, "commonEvents": ces})
    json.dump(pack, open(out_path, "w"), ensure_ascii=False, separators=(",", ":"))
    print("content pack bytes", os.path.getsize(out_path), "dialect", dialect, "maps", len(maps), "commonEvents", len(ces))

if __name__ == "__main__":
    if len(sys.argv) == 3:
        root, out = sys.argv[1], sys.argv[2]
        if os.path.exists(os.path.join(root, "data", "System.json")):
            convert(os.path.join(root, "data"), out, "mz")
        elif os.path.exists(os.path.join(root, "www", "data", "System.json")):
            convert(os.path.join(root, "www", "data"), out, "mv")
        else:
            sys.exit(f"no RPG Maker data tree under {root} (looked for data/System.json and www/data/System.json)")
    elif len(sys.argv) == 1:
        seat = os.path.expanduser("~/.local/share/pax/pixelart-exploited-innocence-20261220")
        convert("/mnt/bulk2/originals/Exploited_Innocence/ExploitedInnocence[WIN]v0.10.7.HF/www/data",
                os.path.join(seat, "content.json"), "mv")
    else:
        sys.exit("usage: convert.py [<game_root> <out_path>]")
