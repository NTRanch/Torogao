#!/usr/bin/env python3
"""Read-back verification for the Torogao v0.4.0 tag + release."""
import json
import subprocess
import sys

GH = "/home/hatch/workspace/custom-connectors/custom.github-ntranch/bin/gh.py"
REPO = "NTRanch/Torogao"
NOTES = "/home/hatch/workspace/torogao-header-landing-20261102/release-notes-v0.4.0.md"
EXPECT_TAG_OBJ = "324e8c4c1af33e0c05912106cb245c6df60af759"
EXPECT_COMMIT = "955ebc1c3583efbd591f65bf1afdd531367f4976"


def call(path):
    out = subprocess.run([GH, "GET", path], capture_output=True, text=True)
    resp = json.loads(out.stdout)
    if not resp.get("ok"):
        print("FAILED", path, json.dumps(resp, indent=2))
        sys.exit(1)
    return resp["data"]


def main():
    ok = True
    ref = call(f"/repos/{REPO}/git/ref/tags/v0.4.0")
    print("REF", ref["ref"], "->", ref["object"]["sha"], ref["object"]["type"])
    ok &= ref["object"]["sha"] == EXPECT_TAG_OBJ and ref["object"]["type"] == "tag"

    tag = call(f"/repos/{REPO}/git/tags/{EXPECT_TAG_OBJ}")
    print("TAG_OBJ tag:", tag["tag"], "| message:", tag["message"],
          "| tagger:", tag["tagger"]["name"], tag["tagger"]["email"])
    print("TAG_OBJ ->", tag["object"]["sha"], tag["object"]["type"])
    ok &= tag["object"]["sha"] == EXPECT_COMMIT and tag["object"]["type"] == "commit"
    ok &= tag["tag"] == "v0.4.0"

    rel = call(f"/repos/{REPO}/releases/tags/v0.4.0")
    with open(NOTES, encoding="utf-8") as f:
        sent = f.read()
    match = rel["body"] == sent
    print("RELEASE", rel["id"], rel["html_url"], "| name:", rel["name"],
          "| prerelease:", rel["prerelease"], "| draft:", rel["draft"],
          "| published_at:", rel["published_at"])
    print("RELEASE_BODY_MATCHES_SENT", match)
    ok &= match

    print("VERDICT", "ALL READ-BACKS PASS" if ok else "MISMATCH — SEE ABOVE")
    sys.exit(0 if ok else 1)


if __name__ == "__main__":
    main()
