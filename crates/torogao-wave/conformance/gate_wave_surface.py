#!/usr/bin/env python3
"""T7 tranche-2 gates for the wave/1 CLI surface (B3 seat).

Drives the real `wave1` binary (check | census | roundtrip) over
the golden fixtures and planted malformed waves. Every B3 lane
gate (tests/gates.rs, 11 tests) is re-run here THROUGH the CLI
surface, plus one surface-level planted control of this pack's
own (a garbled file refused at parse). Expected census files in
conformance/expected/ are frozen regression anchors; the teeth
are the B3 record's own assertions (spawn counts, trace markers,
refusals by name), re-checked independently of those files.
"""
import subprocess
import sys
from pathlib import Path

SEAT = Path(__file__).resolve().parent.parent
BIN = SEAT / "target" / "release" / "wave1"
FIX = SEAT / "fixtures"
CONF = SEAT / "conformance"
WORK = CONF / "work"
WORK.mkdir(exist_ok=True)

results = []


def check(name, ok, detail=""):
    results.append((name, ok))
    print(f"{'PASS' if ok else 'FAIL'}  {name}  {detail}")


def run(*args):
    return subprocess.run([str(BIN), *args], capture_output=True, text=True)


def census_text(fixture):
    r = run("census", str(FIX / fixture))
    assert r.returncode == 0, f"census {fixture}: {r.stderr}"
    return r.stdout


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


# 1. golden_roundtrip_byte_identical (4 fixtures through roundtrip)
ok = True
for f in ["waves.wave", "fielded.wave", "survival.wave", "boss-first.wave"]:
    r = run("roundtrip", str(FIX / f))
    ok = ok and r.returncode == 0 and r.stdout.strip() == "byte-identical"
check("golden roundtrip byte-identical x4 (CLI roundtrip)", ok)

# 2. determinism_twin_run + frozen expected census anchors
ok = True
for f in ["waves.wave", "fielded.wave", "survival.wave", "boss-first.wave"]:
    a, b = census_text(f), census_text(f)
    expected = (CONF / "expected" / (f.replace(".wave", ".census.txt"))).read_text()
    ok = ok and a == b == expected
check("determinism twin-run x4 + frozen census anchors", ok)

# 3. simulation_shape_waves (B3 record assertions)
t = census_text("waves.wave")
check(
    "simulation shape (waves)",
    "blockers close" in t
    and "wave 1 spawn 2" in t
    and "wave 2 spawn 2 boss=true" in t
    and "gates open after wave 2" in t
    and sum(1 for l in t.splitlines() if l.startswith("spawn ")) == 4,
)

# 4. fielded_enemies_are_first_wave
t = census_text("fielded.wave")
check(
    "fielded enemies are the first wave",
    wave_section_spawns(t, 1) == 3 and "gates open after wave 1" in t,
    f"wave-1 spawns={wave_section_spawns(t, 1)}",
)

# 5. survival_cycles_to_max_wave
t = census_text("survival.wave")
check(
    "survival cycles to max-wave",
    "wave 4 spawn 2 boss=true" in t
    and "gates open after wave 4" in t
    and sum(1 for l in t.splitlines() if l.startswith("spawn ")) == 8,
)

# 6. boss_first_wave_variant_accepted
r = run("check", str(FIX / "boss-first.wave"))
t = census_text("boss-first.wave")
check(
    "boss-first variant accepted",
    r.returncode == 0 and "wave 1 spawn 2 boss=true" in t,
    r.stdout.strip(),
)

# 7-11. the B3 planted controls, refused by name through the CLI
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
# The survival plant needs its second replacement too (as in gates.rs).
for name, fixture, old, new, needles in cases:
    bad = planted(name, fixture, old, new)
    if name == "planted-boss-survival.wave":
        bad.write_text(bad.read_text().replace(
            "wave boss=true first=false", "wave boss=false first=false"))
    if name == "planted-boss-plain.wave":
        bad.write_text(bad.read_text().replace(
            "wave boss=true first=false", "wave boss=false first=false"))
    r = run("check", str(bad))
    check(
        f"planted control refused by name ({name})",
        r.returncode != 0 and all(n in r.stderr for n in needles),
        r.stderr.strip()[:110],
    )

# 12. surface control: a garbled file is refused at parse, by the CLI
garbled = WORK / "planted-garbled.wave"
garbled.write_text("name broken\nseed only \\\nwave boss=maybe\n")
r = run("check", str(garbled))
check(
    "planted garbled wave refused at parse",
    r.returncode != 0 and "parse:" in r.stderr,
    r.stderr.strip()[:110],
)

failed = [n for n, ok in results if not ok]
print(f"\n{len(results) - len(failed)}/{len(results)} gates pass "
      f"(B3's 11 lane gates re-run through the CLI + 1 surface control)")
sys.exit(1 if failed else 0)
