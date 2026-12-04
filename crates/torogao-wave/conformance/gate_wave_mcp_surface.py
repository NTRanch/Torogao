#!/usr/bin/env python3
"""T7 tranche-3 gates for the wave/1 MCP surface (wave-mcp, B3 seat).

Part A re-runs the tranche-2 conformance pack's 12 checks
(gate_wave_surface.py) THROUGH THE WIRE, via wave-mcp-probe (a
real rmcp client; the SDK performs the modern Discover
handshake). Every wire result is also compared against the
wave1 CLI's result on the same input — a divergence between the
faces is a defect, not a variance.

Part B is the wire/contract set: tools/list shape and schema
completeness (SERVERS.md Completeness dimension), the server's
structured hashes verified against hashlib, twin-run
determinism on validate, and the planted controls of this
tranche: a seed-pin flip and a composition tamper (both must
change the census — the wire transmits the caller's document,
never canned output), a non-canonical document (roundtrip
verdict as data), an oversized document (the input bound), and
the dispatch controls (missing argument, unknown tool).
"""
import hashlib
import json
import subprocess
import sys
from pathlib import Path

SEAT = Path(__file__).resolve().parent.parent  # b3-encounters/
BUILDS = SEAT.parent
MCP = BUILDS / "b3-wave-mcp" / "target" / "release" / "wave-mcp"
PROBE = BUILDS / "b3-wave-mcp" / "target" / "release" / "wave-mcp-probe"
CLI = SEAT / "target" / "release" / "wave1"
FIX = SEAT / "fixtures"
CONF = SEAT / "conformance"
WORK = BUILDS / "b3-wave-mcp" / "gates"
WORK.mkdir(exist_ok=True)

FIXTURES = ["waves.wave", "fielded.wave", "survival.wave", "boss-first.wave"]
results = []


def check(name, ok, detail=""):
    results.append((name, ok))
    print(f"{'PASS' if ok else 'FAIL'}  {name}  {detail}")


def sha(b: bytes) -> str:
    return hashlib.sha256(b).hexdigest()


def probe_raw(*args):
    return subprocess.run([str(PROBE), str(MCP), *args], capture_output=True, text=True)


def probe(*args):
    r = probe_raw(*args)
    if r.returncode != 0:
        raise RuntimeError(f"probe {args} failed: {r.stderr}")
    return json.loads(r.stdout)


def call(tool, args_obj):
    f = WORK / f"args-{tool}.json"
    f.write_text(json.dumps(args_obj))
    return probe("call", tool, str(f))


def call_path(tool, path):
    return probe("call", tool, str(path))


def text_of(result):
    return "".join(c.get("text", "") for c in result["content"] if c.get("type") == "text")


def cli(*args):
    return subprocess.run([str(CLI), *args], capture_output=True, text=True)


def cli_census(fixture):
    r = cli("census", str(FIX / fixture))
    assert r.returncode == 0, f"CLI census {fixture}: {r.stderr}"
    return r.stdout


def wire_census(fixture):
    r = call("encounter_wave_census", {"document": (FIX / fixture).read_text()})
    assert not r["is_error"], f"wire census {fixture}: {text_of(r)}"
    return r


def wave_section_spawns(trace, wave_no):
    lines = trace.splitlines()
    try:
        start = lines.index(f"wave {wave_no}")
    except ValueError:
        return -1
    n = 0
    for line in lines[start + 1:]:
        if line.startswith("wave "):
            break
        if line.startswith("spawn "):
            n += 1
    return n


def planted(name, fixture, old, new):
    text = (FIX / fixture).read_text()
    assert old in text, f"plant anchor missing in {fixture}: {old!r}"
    bad = WORK / name
    bad.write_text(text.replace(old, new))
    return bad


# ============================================================
# Part A — the tranche-2 conformance pack, through the wire
# ============================================================

# A1. golden roundtrip byte-identical x4 (roundtrip tool)
ok = True
for f in FIXTURES:
    r = call("encounter_wave_roundtrip", {"document": (FIX / f).read_text()})
    ok = ok and not r["is_error"] and r["structured"]["byte_identical"] is True \
        and text_of(r) == (FIX / f).read_text()
check("A1 golden roundtrip byte-identical x4 (wire roundtrip)", ok)

# A2. census twin-run x4 + frozen anchors + CLI byte-equality
ok = True
for f in FIXTURES:
    a = text_of(wire_census(f))
    b = text_of(wire_census(f))
    expected = (CONF / "expected" / (f.replace(".wave", ".census.txt"))).read_text()
    ok = ok and a == b == expected == cli_census(f)
check("A2 census twin-run x4 + frozen anchors + wire==CLI bytes", ok)

# A3. simulation shape (waves)
t = text_of(wire_census("waves.wave"))
check(
    "A3 simulation shape (waves)",
    "blockers close" in t
    and "wave 1 spawn 2" in t
    and "wave 2 spawn 2 boss=true" in t
    and "gates open after wave 2" in t
    and sum(1 for l in t.splitlines() if l.startswith("spawn ")) == 4,
)

# A4. fielded enemies are the first wave
t = text_of(wire_census("fielded.wave"))
check(
    "A4 fielded enemies are the first wave",
    wave_section_spawns(t, 1) == 3 and "gates open after wave 1" in t,
    f"wave-1 spawns={wave_section_spawns(t, 1)}",
)

# A5. survival cycles to max-wave
t = text_of(wire_census("survival.wave"))
check(
    "A5 survival cycles to max-wave",
    "wave 4 spawn 2 boss=true" in t
    and "gates open after wave 4" in t
    and sum(1 for l in t.splitlines() if l.startswith("spawn ")) == 8,
)

# A6. boss-first variant accepted
r = call("encounter_wave_validate", {"document": (FIX / "boss-first.wave").read_text()})
t = text_of(wire_census("boss-first.wave"))
check(
    "A6 boss-first variant accepted",
    not r["is_error"] and "wave 1 spawn 2 boss=true" in t,
    text_of(r)[:60],
)

# A7-A11. the B3 planted controls, refused by name through the wire,
# with refusal text identical to the CLI's stderr for the same file
cases = [
    ("planted-unknown-role.wave", "waves.wave",
     "comp sentry brute 1", "comp sentry wizard 1", ["wizard"]),
    ("planted-boss-survival.wave", "survival.wave",
     "default-wave boss=false", "default-wave boss=true", ["boss", "survival"]),
    ("planted-boss-plain.wave", "waves.wave",
     "default-wave boss=false", "default-wave boss=true", ["non-final"]),
    ("planted-undefined-flag.wave", "waves.wave",
     "gate mission-flag arena-cleared set", "gate mission-flag never-declared set",
     ["never-declared"]),
    ("planted-set-flag.wave", "waves.wave",
     "set-flag arena-cleared", "set-flag ghost-flag", ["ghost-flag"]),
]
for name, fixture, old, new, needles in cases:
    bad = planted(name, fixture, old, new)
    if name == "planted-boss-survival.wave":
        bad.write_text(bad.read_text().replace(
            "wave boss=true first=false", "wave boss=false first=false"))
    if name == "planted-boss-plain.wave":
        bad.write_text(bad.read_text().replace(
            "wave boss=true first=false", "wave boss=false first=false"))
    r = call("encounter_wave_validate", {"document": bad.read_text()})
    cli_r = cli("check", str(bad))
    check(
        f"A planted control refused by name ({name})",
        r["is_error"]
        and all(n in text_of(r) for n in needles)
        and cli_r.returncode != 0
        and text_of(r) == cli_r.stderr.strip(),
        text_of(r)[:110],
    )

# A12. garbled wave refused at parse, through the wire
garbled = WORK / "planted-garbled.wave"
garbled.write_text("name broken\nseed only \\\nwave boss=maybe\n")
r = call("encounter_wave_validate", {"document": garbled.read_text()})
cli_r = cli("check", str(garbled))
check(
    "A12 planted garbled wave refused at parse (wire)",
    r["is_error"] and "parse:" in text_of(r) and text_of(r) == cli_r.stderr.strip(),
    text_of(r)[:110],
)

# ============================================================
# Part B — wire / contract checks
# ============================================================

# B1. tools/list: exactly the 3 tools, complete schemas, read-only
tools = probe("list")
names = sorted(t["name"] for t in tools)
check(
    "B1 tools/list names",
    names == ["encounter_wave_census", "encounter_wave_roundtrip", "encounter_wave_validate"],
    str(names),
)
check(
    "B1 tools/list schemas complete + read-only annotations",
    all("properties" in t["inputSchema"] for t in tools)
    and all(t.get("annotations", {}).get("readOnlyHint") is True for t in tools),
    "properties key in every inputSchema; readOnlyHint true on all",
)

# B2. validate golden x4: verdict + name agree with the CLI face
ok = True
for f in FIXTURES:
    r = call("encounter_wave_validate", {"document": (FIX / f).read_text()})
    cli_r = cli("check", str(FIX / f))
    ok = ok and not r["is_error"] and r["structured"]["valid"] is True \
        and cli_r.stdout.strip() == f"ok {r['structured']['name']}"
check("B2 validate golden x4 (wire verdict == CLI 'ok <name>')", ok)

# B3. structured hashes verified against hashlib
ok = True
for f in FIXTURES:
    rc = wire_census(f)
    rr = call("encounter_wave_roundtrip", {"document": (FIX / f).read_text()})
    ok = ok and rc["structured"]["census_sha256"] == sha(text_of(rc).encode()) \
        and rr["structured"]["canonical_sha256"] == sha(text_of(rr).encode())
check("B3 structured sha256 fields == hashlib of the wire text x4", ok)

# B4. twin-run determinism on validate (identical result documents)
args = {"document": (FIX / "waves.wave").read_text()}
r1 = call("encounter_wave_validate", args)
r2 = call("encounter_wave_validate", args)
check(
    "B4 validate twin-run determinism",
    r1["content"] == r2["content"] and r1["structured"] == r2["structured"],
)

# B5. seed-pin control: flipping the record's seed value must
# change the census through the wire (the pin is live)
base = (FIX / "waves.wave").read_text()
flipped = base.replace("seed gate-seed 4242", "seed gate-seed 4243")
assert flipped != base
r = call("encounter_wave_census", {"document": flipped})
anchor = (CONF / "expected" / "waves.census.txt").read_text()
check(
    "B5 seed-pin control (seed flip changes the census)",
    not r["is_error"] and text_of(r) != anchor and text_of(r) != cli_census("waves.wave"),
)

# B6. tamper control: a composition count flip must change the census
tampered = base.replace("comp sentry guard 2", "comp sentry guard 3")
assert tampered != base
r = call("encounter_wave_census", {"document": tampered})
check(
    "B6 tamper control (comp count flip changes the census)",
    not r["is_error"] and text_of(r) != anchor
    and sum(1 for l in text_of(r).splitlines() if l.startswith("spawn ")) == 5,
)

# B7. non-canonical control: a trailing-space line parses and
# validates, roundtrip reports byte_identical=false with the
# golden canonical text; the CLI face exits 1 'differs' on it
noncanon = WORK / "planted-noncanonical.wave"
noncanon.write_text(base.replace("name plain-arena", "name plain-arena "))
r = call("encounter_wave_roundtrip", {"document": noncanon.read_text()})
cli_r = cli("roundtrip", str(noncanon))
check(
    "B7 non-canonical control (verdict as data; CLI 'differs')",
    not r["is_error"] and r["structured"]["byte_identical"] is False
    and text_of(r) == base
    and cli_r.returncode == 1 and "differs" in cli_r.stderr,
)

# B8. bounded-input control: an oversized document is refused by name
big = WORK / "args-oversized.json"
big.write_text(json.dumps({"document": "x" * 262_145}))
r = call_path("encounter_wave_validate", big)
check(
    "B8 oversized document refused by name",
    r["is_error"] and "too large" in text_of(r) and "262144" in text_of(r),
    text_of(r)[:110],
)

# B9. dispatch control: missing argument is a protocol error
empty = WORK / "args-empty.json"
empty.write_text("{}")
r = probe_raw("call", "encounter_wave_validate", str(empty))
check(
    "B9 missing-argument control (protocol error)",
    r.returncode != 0 and "missing required argument" in (r.stderr + r.stdout),
    r.stderr.strip()[:110],
)

# B10. dispatch control: unknown tool is a protocol error
r = probe_raw("call", "encounter_wave_nope", str(empty))
check(
    "B10 unknown-tool control (protocol error)",
    r.returncode != 0 and "unknown tool" in (r.stderr + r.stdout),
    r.stderr.strip()[:110],
)

failed = [n for n, ok in results if not ok]
a = results[:12]
b = results[12:]
print(f"\nPart A (conformance pack through the wire): "
      f"{sum(1 for _, ok in a if ok)}/12")
print(f"Part B (wire/contract checks): {sum(1 for _, ok in b if ok)}/{len(b)}")
print(f"TOTAL: {len(results) - len(failed)}/{len(results)} gates pass")
sys.exit(1 if failed else 0)
