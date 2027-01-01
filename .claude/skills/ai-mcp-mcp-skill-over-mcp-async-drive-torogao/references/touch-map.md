# Touch map — ai-mcp-mcp-skill-over-mcp-async-drive-torogao

What this skill touches across the estate, extracted from the
bundle's own text. Paths use $-variable form wherever a variable
form exists (path-variable convention, 2026-12-20) and are
machine-named (hatch / primo) where a concrete path remains.

mcp_servers:
  - torogao
mcp_tools:
  - actor_current
  - actor_dry_run
  - actor_evaluate
  - actor_history
  - actor_pending
  - actor_snapshot
  - actor_strategy
  - geofunc_probe
  - l2d_intake
  - puppet_contract
  - remove_fills
binaries:
  - geofunc_probe
  - l2d_intake
  - puppet_contract
  - torogao
paths_read:
  - $HOME/.GH/NTRanch/torogao (machine: hatch or primo (mirror trees exist on both))
  - /opt/comfyui (machine: primo)
  - /opt/lumen/bin (machine: primo)
  - /opt/torogao/bin/geofunc_probe (machine: primo)
  - /opt/torogao/bin/l2d_intake (machine: primo)
  - /opt/torogao/bin/puppet_contract (machine: primo)
  - /opt/torogao/bin/torogao (machine: primo)
  - /opt/torogao/config/ (machine: primo)
  - /opt/torogao/specs/ (machine: primo)
  - /opt/torogao/specs/server.json (machine: primo)
  - /opt/torogao/specs/torogao-model/ (machine: primo)
  - /opt/torogao/tools/ (machine: primo)
  - /opt/torogao/tools/rig-check (machine: primo)
paths_written:
  - $HOME/workspace/l2d-generative-routes-lane-20261215/RECORD.md (machine: hatch or primo (mirror trees exist on both))
  - $HOME/workspace/paxdir-land-l2d-20261216/RECORD.md (machine: hatch or primo (mirror trees exist on both))
  - /opt/torogao (machine: primo)
  - /opt/torogao/bin/ (machine: primo)
  - /opt/torogao/specs/agent-card.json (machine: primo)
  - /opt/torogao/specs/geofunc/ (machine: primo)
  - /opt/torogao/tools/geofunc/ (machine: primo)
processes_services:
  - none named in the bundle text
sibling_skills:
  - ai-mcp-mcp-skill-over-mcp-async-operate-ardor (SK-0033)
  - dev-rust-cargo-publish-crates (SK-0174)
  - game-authoring-animate-a-character (SK-0341)
  - game-authoring-author-animation (SK-0342)
  - game-engine-operate-torogao-editor (SK-0375)
  - game-nsfw-3d-author-scenes (SK-0282)
  - game-nsfw-grammar-author-dialogue-ensemble-scenes (SK-0294)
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
    - binary: geofunc_probe
      provisioned_by: host
      note: estate /opt tool; flake output at its own refresh (N5)
    - binary: l2d_intake
      provisioned_by: host
      note: estate torogao tool
    - binary: puppet_contract
      provisioned_by: host
      note: estate torogao tool
    - binary: torogao
      provisioned_by: mcp-server
