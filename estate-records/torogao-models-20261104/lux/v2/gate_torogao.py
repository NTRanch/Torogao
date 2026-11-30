#!/usr/bin/env python3
"""Gate (c): drive torogao mcp over stdio: glb-info, glb-expression-check,
and resolve the threshold expression sequence. Writes a JSON evidence file."""
import json
import os
import subprocess
import sys

BIN = sys.argv[1]
GLB = sys.argv[2]
MAP = sys.argv[3]
OUT = sys.argv[4]
META = {"io.modelcontextprotocol/protocolVersion": "2026-07-28",
        "io.modelcontextprotocol/clientCapabilities": {}}

proc = subprocess.Popen([BIN, "mcp"], stdin=subprocess.PIPE,
                        stdout=subprocess.PIPE, text=True,
                        env=dict(os.environ))
seq = [0]

def call(method, params):
    seq[0] += 1
    params = dict(params)
    params["_meta"] = META
    req = {"jsonrpc": "2.0", "id": seq[0], "method": method, "params": params}
    proc.stdin.write(json.dumps(req) + "\n")
    proc.stdin.flush()
    line = proc.stdout.readline()
    return json.loads(line)

result = {}
tools = call("tools/list", {})
names = [t["name"] for t in tools["result"]["tools"]]
result["glb_tools_present"] = [n for n in names if n.startswith("glb-")]
result["info"] = call("tools/call", {"name": "glb-info",
                                     "arguments": {"glb": GLB}})
result["check"] = call("tools/call", {"name": "glb-expression-check",
                                      "arguments": {"glb": GLB, "map": MAP,
                                                    "pack": "adult"}})
states = ["neutral", "longing", "desire", "arousal", "trance",
          "overwhelmed", "bliss"]
result["performance"] = {}
for s in states:
    result["performance"][s] = call(
        "tools/call", {"name": "glb-resolve-expression",
                       "arguments": {"map": MAP, "name": s}})
proc.stdin.close()
proc.terminate()
with open(OUT, "w") as f:
    json.dump(result, f, indent=1, sort_keys=True)
print("gate-torogao evidence written:", OUT)
print("tools:", result["glb_tools_present"])
