#!/usr/bin/env python3
"""Push local Torogao branch tips to NTRanch/Torogao via the Git Data API.

Recreates each missing commit remotely with exact tree/parent/message/
author/committer fields (content-addressed: identical content => identical
SHA; any mismatch is asserted and reported, never silently accepted).
Refs are created only after the full tip chain exists remotely.
No force anywhere: ref updates pass force=false.
"""
import base64
import json
import subprocess
import sys
import urllib.error
import urllib.request

sys.path.insert(0, "/opt/muse/skills/custom-connector-setup/bin")
import dynamic_credentials as dc

REPO = "/home/hatch/workspace/torogao-header-landing-20261102/torogao-remote"
API = "/repos/NTRanch/Torogao"
API_BASE = "https://api.github.com"
CREDENTIAL_NAME = "custom.github-ntranch"

log = []


def git(*args, binary=False):
    r = subprocess.run(["git", "-C", REPO, *args], capture_output=True)
    if r.returncode != 0:
        raise RuntimeError(f"git {' '.join(args)} failed: {r.stderr.decode(errors='replace')[:400]}")
    return r.stdout if binary else r.stdout.decode()


def gh(method, path, data=None, ok_statuses=(200, 201)):
    """In-process equivalent of bin/gh.py (same headers + surrogate credential
    injection); avoids argv size limits for large blob payloads."""
    body = None
    req = urllib.request.Request(API_BASE + path, data=None, method=method)
    req.add_header("Accept", "application/vnd.github+json")
    req.add_header("X-GitHub-Api-Version", "2022-11-28")
    req.add_header("User-Agent", "muse-github-ntranch-skill/1.0")
    if data is not None:
        body = json.dumps(data, separators=(",", ":")).encode("utf-8")
        req.data = body
        req.add_header("Content-Type", "application/json")
    dc.add_surrogate_to_request(req, CREDENTIAL_NAME, allowed_hosts=("api.github.com",))
    try:
        with urllib.request.urlopen(req, timeout=120) as resp:
            return {"status": resp.status, "data": dc.read_json_response(resp)}
    except urllib.error.HTTPError as exc:
        try:
            payload = dc.read_json_response(exc)
        except Exception:
            payload = {}
        return {"status": exc.code, "data": payload}
    except urllib.error.URLError as exc:
        raise RuntimeError(f"gh {method} {path}: transport error {exc.reason}")


def remote_commit_exists(sha):
    out = gh("GET", f"{API}/git/commits/{sha}", ok_statuses=(200, 404))
    return out.get("status") == 200


def remote_blob_exists(sha):
    out = gh("GET", f"{API}/git/blobs/{sha}", ok_statuses=(200, 404, 422))
    return out.get("status") == 200


# local sha -> remote sha (identity when recreation is exact)
sha_map = {}


def parse_commit(sha):
    raw = git("cat-file", "commit", sha, binary=True)
    header, _, message = raw.partition(b"\n\n")
    info = {"parents": [], "message": message}
    for line in header.decode().splitlines():
        if line.startswith("tree "):
            info["tree"] = line[5:]
        elif line.startswith("parent "):
            info["parents"].append(line[7:])
        elif line.startswith("author "):
            info["author"] = parse_ident(line[7:])
        elif line.startswith("committer "):
            info["committer"] = parse_ident(line[10:])
    return info


def parse_ident(s):
    # "Name <email> 1762140000 -0800"
    lt = s.index("<")
    gt = s.index(">")
    name = s[:lt].strip()
    email = s[lt + 1:gt]
    ts, tz = s[gt + 2:].split()
    import datetime
    dt = datetime.datetime.fromtimestamp(int(ts), datetime.timezone.utc)
    sign = 1 if tz[0] == "+" else -1
    off = datetime.timedelta(hours=int(tz[1:3]), minutes=int(tz[3:5])) * sign
    dt = dt.astimezone(datetime.timezone(off))
    return {"name": name, "email": email, "date": dt.isoformat()}


def diff_entries(commit, parent):
    """Return tree-API entries for parent->commit using git diff-tree --raw -z."""
    if parent is None:
        args = ["diff-tree", "-r", "--root", "--raw", "-z", "--no-commit-id", commit]
    else:
        args = ["diff-tree", "-r", "--raw", "-z", "--no-commit-id", parent, commit]
    out = git(*args, binary=True)
    parts = out.split(b"\x00")
    entries = []
    i = 0
    while i < len(parts):
        meta = parts[i]
        if not meta:
            i += 1
            continue
        # :oldmode newmode oldsha newsha status
        fields = meta.decode().split()
        oldmode, newmode, oldsha, newsha = fields[0][1:], fields[1], fields[2], fields[3]
        status = fields[4]
        path = parts[i + 1].decode()
        i += 2
        if status.startswith("R") or status.startswith("C"):
            oldpath = path
            newpath = parts[i].decode()
            i += 1
            if status.startswith("R"):
                entries.append({"path": oldpath, "mode": oldmode, "type": "blob", "sha": None})
                etype = "commit" if newmode == "160000" else "blob"
                entries.append({"path": newpath, "mode": newmode, "type": etype, "sha": newsha})
            else:
                entries.append({"path": newpath, "mode": newmode, "type": "blob", "sha": newsha})
            continue
        if status == "D":
            entries.append({"path": path, "mode": oldmode, "type": "blob", "sha": None})
        elif status in ("A", "M", "T"):
            if newmode == "160000":
                # gitlink (submodule pointer): a tree entry of type "commit",
                # no blob exists or is uploaded for it.
                entries.append({"path": path, "mode": newmode, "type": "commit", "sha": newsha})
            else:
                entries.append({"path": path, "mode": newmode, "type": "blob", "sha": newsha})
        else:
            raise RuntimeError(f"unhandled diff status {status} at {path}")
    return entries


def ensure_blob(local_sha):
    if remote_blob_exists(local_sha):
        return local_sha
    content = git("cat-file", "blob", local_sha, binary=True)
    out = gh("POST", f"{API}/git/blobs",
             {"content": base64.b64encode(content).decode(), "encoding": "base64"})
    if out.get("status") not in (200, 201):
        raise RuntimeError(f"blob upload failed for {local_sha}: {out}")
    got = out["data"]["sha"]
    if got != local_sha:
        raise RuntimeError(f"blob SHA mismatch: local {local_sha} remote {got}")
    return got


def remote_commit_tree(sha):
    out = gh("GET", f"{API}/git/commits/{sha}", ok_statuses=(200, 404))
    if out.get("status") != 200:
        raise RuntimeError(f"remote commit {sha} not found for tree lookup")
    return out["data"]["tree"]["sha"]


def ensure_tree(commit_info, local_sha, remote_parents):
    local_tree = commit_info["tree"]
    out = gh("GET", f"{API}/git/trees/{local_tree}", ok_statuses=(200, 404))
    if out.get("status") == 200:
        return local_tree
    if not commit_info["parents"]:
        entries = []
        ls = git("ls-tree", "-r", "-z", commit_info["tree"], binary=True)
        for rec in ls.split(b"\x00"):
            if not rec:
                continue
            meta, path = rec.split(b"\t", 1)
            mode, typ, osha = meta.decode().split()
            if typ != "blob":
                raise RuntimeError(f"non-blob in root tree walk: {rec[:80]}")
            entries.append({"path": path.decode(), "mode": mode, "type": "blob", "sha": osha})
        for e in entries:
            ensure_blob(e["sha"])
        payload = {"tree": entries}
    else:
        parent_local = commit_info["parents"][0]
        entries = diff_entries(local_sha, parent_local)
        for e in entries:
            if e["sha"] and e["type"] == "blob":
                ensure_blob(e["sha"])
        base_tree = remote_commit_tree(remote_parents[0])
        payload = {"base_tree": base_tree, "tree": entries}
    out = gh("POST", f"{API}/git/trees", payload)
    if out.get("status") not in (200, 201):
        raise RuntimeError(f"tree create failed: {str(out)[:400]}")
    return out["data"]["sha"]


def ensure_commit(local_sha):
    if local_sha in sha_map:
        return sha_map[local_sha]
    if remote_commit_exists(local_sha):
        sha_map[local_sha] = local_sha
        return local_sha
    info = parse_commit(local_sha)
    remote_parents = [ensure_commit(p) for p in info["parents"]]
    remote_tree = ensure_tree(info, local_sha, remote_parents)
    if remote_tree != info["tree"]:
        raise RuntimeError(f"tree mismatch at {local_sha}: local {info['tree']} remote {remote_tree}")
    payload = {
        "message": info["message"].decode(),
        "tree": remote_tree,
        "parents": remote_parents,
        "author": info["author"],
        "committer": info["committer"],
    }
    out = gh("POST", f"{API}/git/commits", payload)
    if out.get("status") not in (200, 201):
        raise RuntimeError(f"commit create failed at {local_sha}: {str(out)[:400]}")
    got = out["data"]["sha"]
    sha_map[local_sha] = got
    exact = "EXACT" if got == local_sha else "MIRROR"
    log.append(f"commit {local_sha[:8]} -> {got[:8]} [{exact}] {info['message'].decode().splitlines()[0][:70]}")
    return got


def ensure_ref(branch, remote_sha, update=False):
    if update:
        out = gh("PATCH", f"{API}/git/refs/heads/{branch}", {"sha": remote_sha, "force": False})
    else:
        out = gh("POST", f"{API}/git/refs", {"ref": f"refs/heads/{branch}", "sha": remote_sha})
    if out.get("status") not in (200, 201):
        raise RuntimeError(f"ref {'update' if update else 'create'} failed for {branch}: {str(out)[:400]}")
    return out["data"]["object"]["sha"]


def push_branch(branch, census_ref, update=False):
    tip = git("rev-parse", census_ref).strip()
    remote_tip = ensure_commit(tip)
    ref_sha = ensure_ref(branch, remote_tip, update=update)
    status = "SHA-EXACT" if remote_tip == tip else "tree-exact mirror (sha differs)"
    log.append(f"BRANCH {branch}: local {tip[:8]} -> remote {ref_sha[:8]} [{status}]")
    return {"branch": branch, "local_tip": tip, "remote_tip": ref_sha, "exact": remote_tip == tip}


if __name__ == "__main__":
    mode = sys.argv[1]
    results = []
    if mode == "branch":
        branch, ref = sys.argv[2], sys.argv[3]
        upd = len(sys.argv) > 4 and sys.argv[4] == "update"
        results.append(push_branch(branch, ref, update=upd))
    elif mode == "refonly":
        branch, sha = sys.argv[2], sys.argv[3]
        if not remote_commit_exists(sha):
            raise RuntimeError(f"refonly target {sha} not on remote")
        ref_sha = ensure_ref(branch, sha)
        log.append(f"BRANCH {branch}: ref created at existing remote commit {sha[:8]}")
        results.append({"branch": branch, "local_tip": sha, "remote_tip": ref_sha, "exact": True})
    print(json.dumps({"log": log, "results": results}, indent=1))
