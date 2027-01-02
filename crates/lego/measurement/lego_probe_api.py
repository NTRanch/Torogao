import bpy

lego = bpy.data.objects["Model_Lego"]
mod = [m for m in lego.modifiers if m.type == "NODES"][0]
print("TYPE:", type(mod))
cands = [a for a in dir(mod) if "nput" in a or a.startswith("Input")]
print("DIR CANDS:", cands)
for ident in ("Input_2", "Input_9"):
    try:
        print(ident, "getattr ->", getattr(mod, ident))
    except Exception as e:
        print(ident, "getattr FAIL:", type(e).__name__, e)
props = [p.identifier for p in mod.bl_rna.properties]
print("RNA PROPS with Input:", [p for p in props if "nput" in p][:20])
try:
    ip = mod.id_properties_ensure()
    print("IDPROPS keys:", list(ip.keys())[:20])
except Exception as e:
    print("id_properties_ensure FAIL:", type(e).__name__, e)
# interface items: print identifier + default
for item in mod.node_group.interface.items_tree:
    if getattr(item, "item_type", None) == "SOCKET" and item.in_out == "INPUT":
        dv = getattr(item, "default_value", None)
        print("IFACE:", item.identifier, item.name, type(item).__name__, dv)
