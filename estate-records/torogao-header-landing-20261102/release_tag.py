#!/usr/bin/env python3
"""Create the Torogao v0.4.0 annotated tag object via the NTRanch gh helper."""
import json
import subprocess
import sys
from datetime import datetime, timezone

GH = "/home/hatch/workspace/custom-connectors/custom.github-ntranch/bin/gh.py"
REPO = "NTRanch/Torogao"
TARGET = "955ebc1c3583efbd591f65bf1afdd531367f4976"


def call(method, path, payload=None):
    argv = [GH, method, path]
    if payload is not None:
        argv += ["--data", json.dumps(payload)]
    out = subprocess.run(argv, capture_output=True, text=True)
    try:
        resp = json.loads(out.stdout)
    except json.JSONDecodeError:
        print("UNPARSEABLE RESPONSE", out.stdout, out.stderr)
        sys.exit(2)
    if not resp.get("ok"):
        print("FAILED", method, path, json.dumps(resp, indent=2))
        sys.exit(1)
    return resp["data"]


def main():
    now = datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
    tag = call("POST", f"/repos/{REPO}/git/tags", {
        "tag": "v0.4.0",
        "message": "Torogao v0.4.0 — integration milestone (D-626)",
        "object": TARGET,
        "type": "commit",
        "tagger": {"name": "Pax", "email": "pax@qompass.ai", "date": now},
    })
    print("TAG_OBJECT_SHA", tag["sha"])
    print("TAG_TARGET", tag["object"]["sha"], tag["object"]["type"])
    ref = call("POST", f"/repos/{REPO}/git/refs", {
        "ref": "refs/tags/v0.4.0",
        "sha": tag["sha"],
    })
    print("REF", ref["ref"], "->", ref["object"]["sha"], ref["object"]["type"])


if __name__ == "__main__":
    main()
