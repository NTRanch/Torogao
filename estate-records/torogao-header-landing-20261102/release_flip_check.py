#!/usr/bin/env python3
"""D-628 step 1: read-only drift check on Torogao release 432428632."""
import hashlib
import json
import subprocess
import sys

GH = "/home/hatch/workspace/custom-connectors/custom.github-ntranch/bin/gh.py"
REPO = "NTRanch/Torogao"
REL_ID = 432428632
NOTES = "/home/hatch/workspace/torogao-header-landing-20261102/release-notes-v0.4.0.md"


def call(method, path):
    out = subprocess.run([GH, method, path], capture_output=True, text=True)
    resp = json.loads(out.stdout)
    if not resp.get("ok"):
        print("FAILED", path, json.dumps(resp, indent=2))
        sys.exit(1)
    return resp["data"]


def main():
    rel = call("GET", f"/repos/{REPO}/releases/{REL_ID}")
    with open(NOTES, encoding="utf-8") as f:
        kept = f.read()
    live = rel["body"]
    print("RELEASE_ID", rel["id"], "| name:", rel["name"], "| tag:", rel["tag_name"])
    print("PRERELEASE", rel["prerelease"], "| draft:", rel["draft"])
    print("URL", rel["html_url"])
    print("LIVE_BODY_SHA256", hashlib.sha256(live.encode("utf-8")).hexdigest())
    print("KEPT_BODY_SHA256", hashlib.sha256(kept.encode("utf-8")).hexdigest())
    print("BODY_MATCHES_KEPT", live == kept)
    print("LIVE_LEN", len(live), "KEPT_LEN", len(kept))


if __name__ == "__main__":
    main()
