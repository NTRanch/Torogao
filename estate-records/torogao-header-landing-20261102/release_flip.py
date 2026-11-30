#!/usr/bin/env python3
"""D-628: flip Torogao v0.4.0 release 432428632 to full release + add WiP line.

One PATCH (prerelease=false + amended body), then fresh read-back verify:
prerelease false, body == amended, and amended vs original diffs by exactly
the one added line. On success, the kept notes file is rewritten to match
the published body exactly.
"""
import difflib
import hashlib
import json
import subprocess
import sys

GH = "/home/hatch/workspace/custom-connectors/custom.github-ntranch/bin/gh.py"
REPO = "NTRanch/Torogao"
REL_ID = 432428632
NOTES = "/home/hatch/workspace/torogao-header-landing-20261102/release-notes-v0.4.0.md"
STATUS_LINE = ("**Status: work in progress.** This 0.4.0 milestone is a "
               "working build, not a finished release — see Known gaps below.")


def call(method, path, payload=None):
    args = [GH, method, path]
    if payload is not None:
        args += ["--data", json.dumps(payload)]
    out = subprocess.run(args, capture_output=True, text=True)
    resp = json.loads(out.stdout)
    if not resp.get("ok"):
        print("FAILED", method, path, json.dumps(resp, indent=2))
        sys.exit(1)
    return resp["data"]


def main():
    with open(NOTES, encoding="utf-8") as f:
        original = f.read()

    rel = call("GET", f"/repos/{REPO}/releases/{REL_ID}")
    if rel["body"] != original:
        print("STOP: live body has drifted from the kept notes file; no edit made.")
        sys.exit(3)
    if rel["prerelease"] is not True:
        print("STOP: prerelease is not true as expected; state:", rel["prerelease"])
        sys.exit(3)

    lines = original.split("\n")
    amended = "\n".join([lines[0], STATUS_LINE] + lines[1:])

    diff = list(difflib.unified_diff(original.split("\n"), amended.split("\n"),
                                     lineterm="", n=0))
    added = [d[1:] for d in diff if d.startswith("+") and not d.startswith("+++")]
    removed = [d[1:] for d in diff if d.startswith("-") and not d.startswith("---")]
    assert added == [STATUS_LINE] and removed == [], (added, removed)
    print("LOCAL_DIFF_OK added:", len(added), "removed:", len(removed))

    call("PATCH", f"/repos/{REPO}/releases/{REL_ID}",
         {"prerelease": False, "body": amended})
    print("PATCH_SENT")

    fresh = call("GET", f"/repos/{REPO}/releases/{REL_ID}")
    print("FRESH_PRERELEASE", fresh["prerelease"], "| draft:", fresh["draft"])
    print("FRESH_BODY_EQUALS_AMENDED", fresh["body"] == amended)
    print("FRESH_BODY_SHA256",
          hashlib.sha256(fresh["body"].encode("utf-8")).hexdigest())
    fdiff = list(difflib.unified_diff(original.split("\n"),
                                      fresh["body"].split("\n"),
                                      lineterm="", n=0))
    fadded = [d[1:] for d in fdiff if d.startswith("+") and not d.startswith("+++")]
    fremoved = [d[1:] for d in fdiff if d.startswith("-") and not d.startswith("---")]
    print("READBACK_DIFF added:", fadded, "| removed:", fremoved)
    print("URL", fresh["html_url"])

    ok = (fresh["prerelease"] is False and fresh["body"] == amended
          and fadded == [STATUS_LINE] and fremoved == [])
    print("VERDICT", "PASS" if ok else "FAIL")
    if not ok:
        sys.exit(1)

    with open(NOTES, "w", encoding="utf-8") as f:
        f.write(fresh["body"])
    print("NOTES_FILE_UPDATED to match published body")


if __name__ == "__main__":
    main()
