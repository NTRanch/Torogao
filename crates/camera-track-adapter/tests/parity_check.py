#!/usr/bin/env python3
"""Parity check: the Rust decoder vs an independent Python
reference decode of the Voodoo 2.5x dialect.

The reference replicates, line for line where the decode is
concerned, the text-processing logic of Blender's own
addons_contrib importer `io_import_voodoo_camera.py`
(Fazekas Laszlo, v0.8, for Blender 2.63+; sha256 of the copy
read for this work is in the adapter record): frame anchors via
set_frame / frame_set / frame_current, per-frame lens from the
third whitespace token, the matrix literal after `.Matrix`, and
cloud vertices from `.append(...)` lines. It never executes the
export.

Compared field-by-field against the adapter binary's `dump-ir`
output: per-frame lens and all 16 matrix elements (exact — both
sides parse the same decimal text to the same doubles), cloud
vertices (exact). Helper and statics are reported separately:
the reference importer hard-codes them (it creates the helper
and the camera defaults itself and never reads the prologue),
while the adapter reads them from the file; on the genuine
specimen they must agree, on the synthetic fixture they differ
by design (the fixture's statics are deliberately non-default).

Usage: parity_check.py <adapter-binary> <fixture.py> [...]
Exit code 0 iff every compared field matches.
"""
import ast
import json
import subprocess
import sys


def stri(s):
    try:
        return int(s, 10)
    except ValueError:
        return -1


def reference_decode(text):
    """The contrib importer's 2.5x decode, minus Blender."""
    b24 = True
    frwas = False
    frame = None
    frames = {}
    verts = []

    def process_line(line):
        nonlocal b24, frwas, frame
        parts = line.split()
        if len(parts) < 1:
            return
        if line[0] == '#':
            return
        if b24:
            return  # the fixtures are 2.5x; the 2.4x arm is not exercised
        pos = line.find('set_frame')
        if pos == -1:
            pos = line.find('frame_set')
            if pos == -1:
                pos0 = parts[0].find('frame_current')
                if pos0 != -1:
                    fr = stri(parts[2])
                    if fr >= 0:
                        frame = fr
                        frwas = True
                    return
        if pos != -1:
            fr = stri(line[pos + 10:-2])
            if fr >= 0:
                frame = fr
                frwas = True
                frames.setdefault(frame, {})
            return
        if frwas:
            pos = line.find('data.lens')
            if pos != -1:
                frames[frame]['lens'] = float(parts[2])
                return
            pos = line.find('.Matrix')
            if pos != -1:
                rows = ast.literal_eval(line[pos + 7:].strip())
                frames[frame]['matrix'] = [list(r) for r in rows]
                return
        pos = line.find('.append')
        if pos != -1:
            verts.append(list(ast.literal_eval(line[pos + 8:-2])))

    # The original iterates readlines() WITH trailing newlines
    # kept, and its slice arithmetic (e.g. line[pos+8:-2] for a
    # cloud append) depends on the newline being there.
    for line in text.splitlines(keepends=True):
        if b24 and ('import' in line) and ('bpy' in line):
            b24 = False
        process_line(line)
    return frames, verts


def main():
    binary = sys.argv[1]
    failures = 0
    for fixture in sys.argv[2:]:
        with open(fixture) as fh:
            text = fh.read()
        ref_frames, ref_verts = reference_decode(text)
        out = subprocess.run(
            [binary, 'dump-ir', fixture],
            capture_output=True, text=True)
        if out.returncode != 0:
            print(f"{fixture}: adapter refused: {out.stderr.strip()}")
            failures += 1
            continue
        ir = json.loads(out.stdout)

        # Frames: lens + matrix, exact.
        ir_frames = {f['frame']: f for f in ir['frames']}
        if set(ir_frames) != set(ref_frames):
            print(f"{fixture}: frame sets differ: adapter "
                  f"{sorted(ir_frames)} vs reference {sorted(ref_frames)}")
            failures += 1
        for fr in sorted(set(ref_frames) & set(ir_frames)):
            ref = ref_frames[fr]
            got = ir_frames[fr]
            if got['lens'] != ref['lens']:
                print(f"{fixture} frame {fr}: lens {got['lens']} != {ref['lens']}")
                failures += 1
            for i in range(4):
                for j in range(4):
                    if got['matrix_rows'][i][j] != ref['matrix'][i][j]:
                        print(f"{fixture} frame {fr}: matrix[{i}][{j}] "
                              f"{got['matrix_rows'][i][j]} != {ref['matrix'][i][j]}")
                        failures += 1
        # Cloud vertices, exact.
        ir_verts = ir['cloud']['vertices']
        if ir_verts != ref_verts:
            print(f"{fixture}: cloud differs: adapter {len(ir_verts)} verts "
                  f"vs reference {len(ref_verts)}")
            failures += 1
        print(f"{fixture}: frames={len(ref_frames)} cloud={len(ref_verts)} "
              f"compared exactly; helper={'present' if ir['helper'] else 'absent'} "
              f"statics_lens={ir['statics']['lens']}")
    if failures:
        print(f"PARITY: FAIL ({failures} mismatches)")
        return 1
    print("PARITY: PASS (all compared fields exactly equal)")
    return 0


if __name__ == '__main__':
    sys.exit(main())
