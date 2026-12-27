# gm-player

The GameMaker build route for the corpus (gap G-T7): loads a
GameMaker `data.win` (FORM container), censuses its chunks, and
steps every room as a deterministic scene trace — room name and
size, instance placements (id, object, x, y), layer names.

- FORM walk tiles the container exactly (fathom's census
  contract); STRG string table read in full.
- Room entries parse in the GMS2 pointer-table form (measured on
  SoulQuest: 223 rooms, 14,064 instances, 17,959 trace events,
  twin-run identical). Files in the legacy GMS1.4 room layout are
  reported as legacy, not misparsed.
- Save/load: a room bookmark (index, trace length + hash)
  resumes with exactly the uninterrupted run's suffix trace.

The CODE chunk (GML bytecode — 4,955,112 bytes in SoulQuest) is
measured and reported, never executed: a GML VM is the named
follow-on, sized in the G-T7 design as a programme of its own.
