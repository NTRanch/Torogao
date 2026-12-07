# torogao-atlas — the atlas packer (GAP-08)

Production form of the Pell F3 fix. Shared-canvas donor textures
cross-contaminate: a part's rect contains its neighbours'
painting, and borrowed pixels move with the wrong part. Pell
cured it with one texture page per part; this tool packs those
per-part pages into **one atlas** where every part owns an
exclusive region, and emits the region map that proves it.

## Surfaces (dual usability)

- **Code surface:** the `torogao-atlas` CLI below, plus the
  library API (`pack`, `verify_identity`, `verify_anchors`,
  `validate_map`) — deterministic, inspectable, byte-identical
  twin runs.
- **Hand surface:** the same commands over a hand-authored
  `atlas-page-manifest/1` JSON document. The documents are the
  record; there is no other state.

## Input: `atlas-page-manifest/1`

```json
{
  "format": "atlas-page-manifest/1",
  "parts": [
    {
      "name": "torso",
      "page": "tex_torso.rgba",
      "page_width_px": 288,
      "page_height_px": 576,
      "region": {"x": 82, "y": 232, "w": 124, "h": 154},
      "pivot": {"x": 144, "y": 300}
    }
  ]
}
```

Pages are raw RGBA8, row-major, no header, exactly
`page_width_px * page_height_px * 4` bytes, resolved relative to
the manifest. A pivot may lie outside its part's region (it must
lie inside the page); the offset is carried into the map.

**Named follow-on (not this tranche):** GAP-01 (tranche T1)
makes texture-page assignment a part-spec/1 fact. When that
lands, a binding that *generates* this manifest from the spec
replaces hand/seat authoring of it. This crate does not read or
edit the part-spec schema.

## Output: atlas + `atlas-region-map/1`

The atlas is raw RGBA8. The map carries, per part: source page
(+ sha256), source region, atlas content rect, padded rect,
pivot source/offset/atlas, and the UV rect + UV pivot — plus the
atlas size and sha256 and a W-5 style `hash_binding` over the
whole document.

## Gutter rule (bleed prevention)

`GUTTER_PX = 2` (named constant in `src/lib.rs`). Every content
rect is surrounded by a 2 px gutter filled by **edge
extrusion** — each gutter pixel copies the nearest content pixel
of the same part — so filtering at a rect edge bleeds the part's
own edge colour, never a neighbour's and never transparent
black. Padded rects (content + gutter) never overlap; the map
validator refuses a map where they do.

## Packing

Deterministic shelf packing. Total order: region height
descending, width descending, name ascending. Atlas width is
the smallest power of two covering the widest padded part and
the square root of the total padded area; height the smallest
power of two covering the stacked shelves. Same input →
byte-identical atlas and map.

## Commands

```
torogao-atlas pack         --manifest M.json --atlas-out A.rgba --map-out R.json
torogao-atlas verify       --manifest M.json --atlas A.rgba --map R.json
torogao-atlas validate-map --map R.json
torogao-atlas anchors      --manifest M.json --atlas A.rgba --map R.json --anchors G.json
```

Exit law: 0 pass, 1 gate failed (report still printed to
stdout), 2 input refused by name (error on stderr).

`verify` counts mismatching pixels mechanically per part: a
one-pixel corruption names exactly the affected part and
exactly one mismatching pixel. `anchors` re-runs palette
anchors (the art-gates shape) through the map — an anchor
outside its part's source region is refused, never re-homed.
