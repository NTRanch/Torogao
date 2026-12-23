import os, json
SEAT=os.path.expanduser("~/.local/share/pax/pixelart-exploited-innocence-20261220")
WWW="/mnt/bulk2/originals/Exploited_Innocence/ExploitedInnocence[WIN]v0.10.7.HF/www"
D=os.path.join(WWW,"data")
sysj=json.load(open(os.path.join(D,"System.json")))
infos=json.load(open(os.path.join(D,"MapInfos.json")))
names={m["id"]:m["name"] for m in infos if m}
def cmdlist(lst):
    return [{"c":c.get("code",0),"i":c.get("indent",0),"p":c.get("parameters",[])} for c in lst]
maps=[]
for mid in sorted(names):
    p=os.path.join(D,f"Map{mid:03d}.json")
    if not os.path.exists(p): continue
    d=json.load(open(p))
    evs=[]
    for ev in d.get("events",[]):
        if not ev: continue
        pages=[]
        for pg in ev.get("pages",[]):
            cond=pg.get("conditions",{})
            pages.append({"cond":{k:cond.get(k) for k in ("switch1Valid","switch1Id","switch2Valid","switch2Id","variableValid","variableId","variableValue","selfSwitchValid","selfSwitchCh","itemValid","itemId","actorValid","actorId")},
                          "trigger":pg.get("trigger",0),"list":cmdlist(pg.get("list",[]))})
        evs.append({"id":ev["id"],"name":ev.get("name",""),"x":ev.get("x",0),"y":ev.get("y",0),"pages":pages})
    maps.append({"id":mid,"name":names[mid],"w":d.get("width",0),"h":d.get("height",0),
                 "tiles":d.get("data",[]),"events":evs})
ces=[]
for ev in json.load(open(os.path.join(D,"CommonEvents.json"))):
    if ev: ces.append({"id":ev["id"],"name":ev.get("name",""),"trigger":ev.get("trigger",0),"switchId":ev.get("switchId",1),"list":cmdlist(ev.get("list",[]))})
pack={"title":sysj.get("gameTitle"),"startMapId":sysj.get("startMapId"),"startX":sysj.get("startX"),"startY":sysj.get("startY"),
      "switches":sysj.get("switches",[]),"variables":sysj.get("variables",[]),
      "partyMembers":sysj.get("partyMembers",[]),"maps":maps,"commonEvents":ces}
out=os.path.join(SEAT,"content.json")
json.dump(pack,open(out,"w"),ensure_ascii=False,separators=(",",":"))
print("content.json bytes", os.path.getsize(out), "maps", len(maps), "commonEvents", len(ces))
