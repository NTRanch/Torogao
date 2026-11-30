#!/usr/bin/env python3
"""Create the Torogao v0.4.0 GitHub release from the published notes file."""
import json
import subprocess
import sys

GH = "/home/hatch/workspace/custom-connectors/custom.github-ntranch/bin/gh.py"
REPO = "NTRanch/Torogao"
NOTES = "/home/hatch/workspace/torogao-header-landing-20261102/release-notes-v0.4.0.md"


def main():
    with open(NOTES, encoding="utf-8") as f:
        body = f.read()
    payload = {
        "tag_name": "v0.4.0",
        "name": "Torogao v0.4.0",
        "body": body,
        "draft": False,
        "prerelease": True,
    }
    out = subprocess.run(
        [GH, "POST", f"/repos/{REPO}/releases", "--data", json.dumps(payload)],
        capture_output=True, text=True,
    )
    try:
        resp = json.loads(out.stdout)
    except json.JSONDecodeError:
        print("UNPARSEABLE RESPONSE", out.stdout, out.stderr)
        sys.exit(2)
    if not resp.get("ok"):
        print("FAILED", json.dumps(resp, indent=2))
        sys.exit(1)
    rel = resp["data"]
    print("RELEASE_ID", rel["id"])
    print("RELEASE_URL", rel["html_url"])
    print("RELEASE_TAG", rel["tag_name"], "prerelease:", rel["prerelease"],
          "draft:", rel["draft"], "target:", rel["target_commitish"])


if __name__ == "__main__":
    main()
