# manga-panels — torogao-native panel generation (R-3, Lane B)

`generate-panels-native` (the torogao-cliplib bin, a Rust port of the
retired `generate_panels_native.py`) is the torogao-native replacement for the
local-manga-pages skill's `generate_panels.py`: identical caller
contract (page SPEC in; panel PNGs + gen-log.json out, same record
shape), executed through torogao-gen instead of a ComfyUI instance.
See the module docstring for the mode mapping and the named
img2img+IPAdapter gap. Canon pin: torogao a4581613 + Lane A 5d584be.
origin_lane=ntranch; generated panels content_label=nsfw.
