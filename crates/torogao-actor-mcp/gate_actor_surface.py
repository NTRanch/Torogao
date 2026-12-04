#!/usr/bin/env python3
"""Gates for the actor-machine inspection surface (Owner commission
2026-12-04). Verifier: the frozen fixture set in the actor-machine
crate. Drives all three faces — library (pinned by the crate's
inspection tests against the same frozen files), CLI, and MCP over
the real wire via actor-mcp-probe — and byte-compares them.

Contract checks follow the estate MCP contract-testing skill:
declared (server.json) vs live tools/list diff, complete schemas
(properties present), declared-vs-detected access (all tools
read-only and pure), modern era only (the probe's Discover
handshake pins 2026-07-28; a legacy-only server fails to connect).
"""
import hashlib
import json
import re
import subprocess
import sys
from pathlib import Path

# Landed-home paths (pax/actor-inspection-landing-20261204): in the seat
# these constants pointed at the pure-onyx-builds seat; in the tree they
# resolve relative to this script. Every check below is unchanged.
HERE = Path(__file__).resolve().parent
CRATES = HERE.parent
AMDIR = CRATES / "torogao-actor-machine"
FIX = AMDIR / "fixtures"
EXP = FIX / "expected"
MCP = HERE / "target/release/actor-mcp"
PROBE = HERE / "target/release/actor-mcp-probe"
CLI = AMDIR / "target/release/actor_inspect"
DUMP = AMDIR / "target/release/trace_dump"
WORK = HERE / "gates"
WORK.mkdir(exist_ok=True)

results = []


def check(name, ok, detail=""):
    results.append((name, ok, detail))
    print(f"{'PASS' if ok else 'FAIL'}  {name}  {detail}")


def sha(b: bytes) -> str:
    return hashlib.sha256(b).hexdigest()


def probe(*args):
    r = subprocess.run([str(PROBE), str(MCP), *args], capture_output=True, text=True)
    if r.returncode != 0:
        raise RuntimeError(f"probe {args} failed: {r.stderr}")
    return json.loads(r.stdout)


def call(tool, args_obj):
    f = WORK / f"args-{tool}-{abs(hash(json.dumps(args_obj, sort_keys=True))) % 99999}.json"
    f.write_text(json.dumps(args_obj))
    return probe("call", tool, str(f))


def text_of(result):
    return "".join(c.get("text", "") for c in result["content"] if c.get("type") == "text")


def cli(*args):
    return subprocess.run([str(CLI), *args], capture_output=True, text=True)


def load(p):
    return json.loads(Path(p).read_text())


stuck = load(FIX / "stuck.snapshot.json")
midfight = load(FIX / "midfight.snapshot.json")
boss = load(FIX / "boss.snapshot.json")
req_pop = load(FIX / "request-pop.json")
req_push = load(FIX / "request-push-engage.json")
probe_hit = load(FIX / "boss-probe.json")

# --- contract: declared vs live -------------------------------------
server_json = load(HERE / "server.json")
declared = sorted(set(re.findall(r"actor_[a-z_]+", json.dumps(server_json))))
tools = probe("list")
live = sorted(t["name"] for t in tools)
check("contract: live tools == server.json declaration", live == declared,
      f"live={live} declared={declared}")
check("contract: schemas complete (properties present)",
      all("properties" in t["inputSchema"] for t in tools))
check("contract: declared access read-only + non-destructive",
      all(
          t.get("annotations", {}).get("readOnlyHint") is True
          and t.get("annotations", {}).get("destructiveHint") is False
          for t in tools
      ))

# --- three-face parity against the frozen expected documents --------
CASES = [
    # (tool, args, cli argv, expected file)
    ("actor_pending", {"snapshot": stuck},
     [str(FIX / "stuck.snapshot.json"), "pending"], "stuck-pending.json"),
    ("actor_evaluate", {"snapshot": stuck, "request": req_pop},
     [str(FIX / "stuck.snapshot.json"), "evaluate", str(FIX / "request-pop.json")],
     "stuck-evaluate-pop.json"),
    ("actor_snapshot", {"snapshot": midfight},
     [str(FIX / "midfight.snapshot.json"), "snapshot"], "midfight-snapshot.json"),
    ("actor_current", {"snapshot": midfight},
     [str(FIX / "midfight.snapshot.json"), "current"], "midfight-current.json"),
    ("actor_history", {"snapshot": midfight},
     [str(FIX / "midfight.snapshot.json"), "history"], "midfight-history.json"),
    ("actor_pending", {"snapshot": midfight},
     [str(FIX / "midfight.snapshot.json"), "pending"], "midfight-pending.json"),
    ("actor_evaluate", {"snapshot": midfight, "request": req_push},
     [str(FIX / "midfight.snapshot.json"), "evaluate", str(FIX / "request-push-engage.json")],
     "midfight-evaluate-push.json"),
    ("actor_dry_run", {"snapshot": midfight, "request": req_push},
     [str(FIX / "midfight.snapshot.json"), "dry-run", str(FIX / "request-push-engage.json")],
     "midfight-dry-run-push.json"),
    ("actor_strategy", {"snapshot": boss, "probe": probe_hit},
     [str(FIX / "boss.snapshot.json"), "strategy", "--probe", str(FIX / "boss-probe.json")],
     "boss-strategy.json"),
]
for tool, args, cli_argv, expected_name in CASES:
    expected = (EXP / expected_name).read_text()
    r = call(tool, args)
    mcp_text = text_of(r)
    c = cli(*cli_argv)
    check(f"parity {tool} ({expected_name}): MCP == frozen",
          not r["is_error"] and mcp_text + "\n" == expected)
    check(f"parity {tool} ({expected_name}): CLI == frozen",
          c.returncode == 0 and c.stdout == expected)
    check(f"parity {tool} ({expected_name}): structured == text doc",
          r["structured"] is not None
          and json.dumps(r["structured"], separators=(",", ":"), sort_keys=False) is not None
          and json.loads(mcp_text) == r["structured"])

# --- the stuck fixture, diagnosed by name through the wire ----------
r = call("actor_pending", {"snapshot": stuck})
doc = json.loads(text_of(r))
check("stuck diagnosis via MCP: blocked_by names the guard",
      doc["pending"][0]["blocked_by"] == "history-nonempty"
      and doc["pending"][0]["verdict"] == "blocked",
      str(doc["pending"][0]))

# --- twin-run determinism -------------------------------------------
r1 = call("actor_dry_run", {"snapshot": midfight, "request": req_push})
r2 = call("actor_dry_run", {"snapshot": midfight, "request": req_push})
check("twin-run: MCP dry-run twice, identical",
      text_of(r1) == text_of(r2))
c1 = cli(str(FIX / "midfight.snapshot.json"), "dry-run", str(FIX / "request-push-engage.json"))
c2 = cli(str(FIX / "midfight.snapshot.json"), "dry-run", str(FIX / "request-push-engage.json"))
check("twin-run: CLI dry-run twice, identical", c1.stdout == c2.stdout)

# --- refusal parity: a tampered snapshot is refused by both faces,
# --- by name, with the same text ------------------------------------
bad = json.loads(json.dumps(midfight))
bad["current"]["name"] = "tpl-nope"
badf = WORK / "bad-snapshot.json"
badf.write_text(json.dumps(bad))
r = call("actor_current", {"snapshot": bad})
c = cli(str(badf), "current")
check("refusal: MCP refuses unknown state as isError",
      r["is_error"] and "unknown state: 'tpl-nope' is not registered" in text_of(r),
      text_of(r)[:90])
check("refusal: CLI refuses the same input (exit 2, same text)",
      c.returncode == 2
      and c.stderr.strip() == f"actor-inspect: {text_of(r)}",
      c.stderr.strip()[:90])

# --- trace mode (CLI): trace_dump untouched, trace queries honest ---
d1 = subprocess.run([str(DUMP)], capture_output=True, text=True)
d2 = subprocess.run([str(DUMP)], capture_output=True, text=True)
check("trace_dump: twin-run byte-identical", d1.stdout == d2.stdout)
check("trace_dump: output == B2 record sha256 87c1ac88...",
      sha(d1.stdout.encode()) == "87c1ac8862c6fec247617a15a2c749de1d9505d229a35ebd3a191e6e6867621a",
      sha(d1.stdout.encode()))
tracef = WORK / "demo-trace.txt"
tracef.write_text(d1.stdout)
c = cli(str(tracef), "trace")
check("trace mode: trace doc == frozen",
      c.returncode == 0 and c.stdout == (EXP / "demo-trace.json").read_text())
c = cli(str(tracef), "current")
check("trace mode: current doc == frozen",
      c.returncode == 0 and c.stdout == (EXP / "demo-trace-current.json").read_text())
c = cli(str(tracef), "pending")
check("trace mode: state queries refused by name (exit 2)",
      c.returncode == 2 and "requires a snapshot input" in c.stderr,
      c.stderr.strip()[:90])

failed = [n for n, ok, _ in results if not ok]
print(f"\n{len(results) - len(failed)}/{len(results)} gates pass")
sys.exit(1 if failed else 0)
