# Touch map — game-engine-operate-torogao-editor

What this skill touches across the estate, extracted from the
bundle's own text. Paths use $-variable form wherever a variable
form exists (path-variable convention, 2026-12-20) and are
machine-named (hatch / primo) where a concrete path remains.

mcp_servers:
  - none named in the bundle text
mcp_tools:
  - none named in the bundle text
binaries:
  - torogao-app
paths_read:
  - none named in the bundle text
paths_written:
  - $HOME/.GH/NTRanch/torogao (machine: hatch or primo (mirror trees exist on both))
  - /opt/torogao/bin/torogao-app (machine: primo)
  - /opt/torogao/specs/server.json (machine: primo)
processes_services:
  - none named in the bundle text
sibling_skills:
  - ai-mcp-mcp-skill-over-mcp-async-drive-torogao (SK-0028)
  - game-3d-convert-img-video-mesh (SK-0335)
  - game-authoring-animate-a-character (SK-0341)
external_services:
  - none named in the bundle text

provenance:
  generated_from: bundle text (text-extracted)
  sources: SKILL.md, references/live-census-20261219.md, skill-card.md
  date: 2026-12-20
  verification: pending batch spot-verification

provisioning:
  generated: 2026-12-20, skill-flakes tranche, from this map's binaries field
  rows:
    - binary: torogao-app
      provisioned_by: mcp-server
