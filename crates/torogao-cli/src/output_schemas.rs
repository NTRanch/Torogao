//! Declared `outputSchema` for every registry tool, pinned
//! from the handlers' actual success payloads (the same
//! payloads `call_tool` already returns as
//! `structuredContent` on every success — see
//! `docs/capabilities.md` §5). Keys and value types are taken
//! from the `ToolResult::ok` constructions in `handlers`,
//! `families`, and the per-family modules; where a handler
//! returns a whole format document built elsewhere (the
//! curves document, the SFX index, the writer lane document),
//! the schema names the keys that builder always emits and
//! leaves the rest unconstrained. `apply-fixes` has no entry:
//! it is disabled, so no success payload exists to pin.

use std::sync::Arc;

use serde_json::{Map, Value};

/// The declared output schema for one tool, by name.
pub fn output_schema(name: &str) -> Option<Arc<Map<String, Value>>> {
    let text = schema_json(name)?;
    let parsed: Value = serde_json::from_str(text).expect("output schema table is valid JSON");
    let Value::Object(map) = parsed else {
        unreachable!("output schemas are objects");
    };
    Some(Arc::new(map))
}

fn schema_json(name: &str) -> Option<&'static str> {
    Some(match name {
        "apply-state" => {
            "{\"properties\": {\"dt\": {\"type\": \"number\"}, \"format\": {\"type\": \"string\"}, \"series\": {\"type\": \"array\"}, \"source\": {\"type\": \"string\"}, \"steps\": {\"type\": \"integer\"}}, \"required\": [\"dt\", \"format\", \"series\", \"source\", \"steps\"], \"type\": \"object\"}"
        }
        "attack_record_validate" => {
            "{\"properties\": {\"bindings_checked\": {\"type\": \"integer\"}, \"canonical\": {\"type\": \"object\"}, \"format\": {\"type\": \"string\"}, \"id\": {\"type\": \"string\"}, \"valid\": {\"type\": \"boolean\"}}, \"required\": [\"bindings_checked\", \"canonical\", \"format\", \"id\", \"valid\"], \"type\": \"object\"}"
        }
        "audio-bake" => {
            "{\"properties\": {\"curves\": {}, \"file\": {\"type\": \"string\"}, \"series\": {\"type\": \"array\"}, \"steps\": {\"type\": \"integer\"}}, \"required\": [\"curves\", \"file\", \"series\", \"steps\"], \"type\": \"object\"}"
        }
        "audio-render" => {
            "{\"properties\": {\"bitsPerSample\": {\"type\": \"integer\"}, \"channels\": {\"type\": \"integer\"}, \"engine\": {\"type\": \"string\"}, \"file\": {\"type\": \"string\"}, \"measuredLufs\": {\"type\": \"number\"}, \"measuredTruePeakDb\": {\"type\": \"number\"}, \"recipe\": {\"type\": \"string\"}, \"sampleRate\": {\"type\": \"integer\"}, \"seed\": {\"type\": \"integer\"}, \"targetLufs\": {\"type\": \"number\"}}, \"required\": [\"engine\", \"file\"], \"type\": \"object\"}"
        }
        "audio-validate" => {
            "{\"properties\": {\"file\": {\"type\": \"string\"}, \"findings\": {\"type\": \"array\"}, \"result\": {\"type\": \"string\"}}, \"required\": [\"file\", \"findings\", \"result\"], \"type\": \"object\"}"
        }
        "awareness-meter-define" => {
            "{\"properties\": {\"cooldown_count\": {\"type\": \"integer\"}, \"definition\": {\"type\": \"object\"}, \"format\": {\"type\": \"string\"}, \"level_count\": {\"type\": \"integer\"}, \"name\": {\"type\": \"string\"}, \"valid\": {\"type\": \"boolean\"}}, \"required\": [\"definition\", \"format\", \"name\", \"valid\"], \"type\": \"object\"}"
        }
        "battle_evaluate" => {
            "{\"properties\": {\"evaluated\": {}, \"kind\": {\"type\": \"string\"}, \"sha256\": {\"type\": \"string\"}}, \"required\": [\"evaluated\", \"kind\", \"sha256\"], \"type\": \"object\"}"
        }
        "battle_table_validate" => {
            "{\"properties\": {\"kind\": {\"type\": \"string\"}, \"valid\": {\"type\": \"boolean\"}}, \"required\": [\"kind\", \"valid\"], \"type\": \"object\"}"
        }
        "conversation_graph_validate" => {
            "{\"properties\": {\"refusals\": {\"type\": \"array\"}, \"valid\": {\"type\": \"boolean\"}}, \"required\": [\"refusals\", \"valid\"], \"type\": \"object\"}"
        }
        "conversation_graph_walk" => {
            "{\"properties\": {\"sha256\": {\"type\": \"string\"}, \"trace\": {\"type\": \"string\"}}, \"required\": [\"sha256\", \"trace\"], \"type\": \"object\"}"
        }
        "create-character" => {
            "{\"properties\": {\"character\": {\"type\": \"string\"}, \"lane\": {}, \"out\": {\"type\": \"string\"}, \"pack\": {\"type\": \"string\"}, \"presets\": {\"type\": \"array\"}, \"problems\": {\"type\": \"array\"}, \"rating\": {}, \"result\": {\"type\": \"string\"}, \"states\": {\"type\": \"integer\"}, \"trackingClaims\": {\"type\": \"array\"}}, \"required\": [\"result\"], \"type\": \"object\"}"
        }
        "durability-define" => {
            "{\"properties\": {\"definition\": {\"type\": \"object\"}, \"format\": {\"type\": \"string\"}, \"name\": {\"type\": \"string\"}, \"part_count\": {\"type\": \"integer\"}, \"valid\": {\"type\": \"boolean\"}}, \"required\": [\"definition\", \"format\", \"name\", \"valid\"], \"type\": \"object\"}"
        }
        "effects-compile" => {
            "{\"properties\": {\"effectCount\": {\"type\": \"integer\"}, \"findings\": {\"type\": \"array\"}, \"out\": {\"type\": \"string\"}, \"result\": {\"type\": \"string\"}}, \"required\": [\"result\"], \"type\": \"object\"}"
        }
        "effects-validate" => {
            "{\"properties\": {\"errors\": {\"type\": \"array\"}, \"findings\": {\"type\": \"array\"}, \"result\": {\"type\": \"string\"}}, \"required\": [\"errors\", \"findings\", \"result\"], \"type\": \"object\"}"
        }
        "encounter_wave_census" => {
            "{\"properties\": {\"census\": {\"type\": \"string\"}, \"census_sha256\": {\"type\": \"string\"}, \"mode\": {}, \"name\": {\"type\": \"string\"}}, \"required\": [\"census\", \"census_sha256\", \"mode\", \"name\"], \"type\": \"object\"}"
        }
        "encounter_wave_roundtrip" => {
            "{\"properties\": {\"byte_identical\": {\"type\": \"boolean\"}, \"canonical\": {\"type\": \"string\"}, \"canonical_sha256\": {\"type\": \"string\"}}, \"required\": [\"byte_identical\", \"canonical\", \"canonical_sha256\"], \"type\": \"object\"}"
        }
        "encounter_wave_validate" => {
            "{\"properties\": {\"name\": {\"type\": \"string\"}, \"valid\": {\"type\": \"boolean\"}}, \"required\": [\"name\", \"valid\"], \"type\": \"object\"}"
        }
        "escape-gauge-define" => {
            "{\"properties\": {\"definition\": {\"type\": \"object\"}, \"format\": {\"type\": \"string\"}, \"inputs\": {\"type\": \"array\"}, \"name\": {\"type\": \"string\"}, \"valid\": {\"type\": \"boolean\"}}, \"required\": [\"definition\", \"format\", \"name\", \"valid\"], \"type\": \"object\"}"
        }
        "events-author" => {
            "{\"properties\": {\"findings\": {\"type\": \"array\"}, \"motionEvents\": {\"type\": \"array\"}, \"out\": {\"type\": \"string\"}, \"result\": {\"type\": \"string\"}}, \"required\": [\"result\"], \"type\": \"object\"}"
        }
        "events-list" => {
            "{\"properties\": {\"file\": {\"type\": \"string\"}, \"motionEvents\": {\"type\": \"array\"}}, \"required\": [\"file\", \"motionEvents\"], \"type\": \"object\"}"
        }
        "export-rig" => {
            "{\"properties\": {\"approximated\": {\"type\": \"integer\"}, \"dropped\": {\"type\": \"integer\"}, \"entries\": {\"type\": \"array\"}, \"file\": {\"type\": \"string\"}, \"mapped\": {\"type\": \"integer\"}, \"model\": {\"type\": \"string\"}, \"ratingStamp\": {}, \"stampFile\": {\"type\": \"string\"}}, \"required\": [\"approximated\", \"dropped\", \"entries\", \"file\", \"mapped\", \"model\", \"ratingStamp\", \"stampFile\"], \"type\": \"object\"}"
        }
        "expression-check" => {
            "{\"properties\": {\"code\": {\"type\": \"string\"}, \"file\": {\"type\": \"string\"}, \"missing\": {\"type\": \"array\"}, \"pack\": {\"type\": \"string\"}, \"result\": {\"type\": \"string\"}}, \"required\": [\"file\", \"missing\", \"pack\", \"result\"], \"type\": \"object\"}"
        }
        "fluid-sim" => {
            "{\"properties\": {\"emitters\": {}, \"out\": {\"type\": \"string\"}, \"result\": {\"type\": \"string\"}}, \"required\": [\"emitters\", \"out\", \"result\"], \"type\": \"object\"}"
        }
        "gauge-define" => {
            "{\"properties\": {\"clamp\": {\"type\": \"array\"}, \"definition\": {\"type\": \"object\"}, \"format\": {\"type\": \"string\"}, \"gauge_count\": {\"type\": \"integer\"}, \"name\": {\"type\": \"string\"}, \"valid\": {\"type\": \"boolean\"}}, \"required\": [\"definition\", \"format\", \"name\", \"valid\"], \"type\": \"object\"}"
        }
        "glb-expression-check" => {
            "{\"properties\": {\"governed\": {}, \"problems\": {\"type\": \"array\"}, \"result\": {\"type\": \"string\"}}, \"required\": [\"governed\", \"problems\", \"result\"], \"type\": \"object\"}"
        }
        "glb-info" => {
            "{\"properties\": {\"animations\": {\"type\": \"integer\"}, \"file\": {\"type\": \"string\"}, \"meshes\": {\"type\": \"integer\"}, \"morphPairs\": {\"type\": \"integer\"}, \"morphTargetCount\": {\"type\": \"integer\"}, \"morphTargets\": {\"type\": \"array\"}, \"nodeNames\": {\"type\": \"array\"}, \"nodes\": {\"type\": \"integer\"}, \"result\": {\"type\": \"string\"}, \"skins\": {\"type\": \"array\"}}, \"required\": [\"animations\", \"file\", \"meshes\", \"morphPairs\", \"morphTargetCount\", \"morphTargets\", \"nodeNames\", \"nodes\", \"result\", \"skins\"], \"type\": \"object\"}"
        }
        "glb-resolve-expression" => {
            "{\"properties\": {\"expression\": {\"type\": \"string\"}, \"morphs\": {\"type\": \"object\"}, \"result\": {\"type\": \"string\"}}, \"required\": [\"expression\", \"morphs\", \"result\"], \"type\": \"object\"}"
        }
        "hitareas-author" => {
            "{\"properties\": {\"findings\": {\"type\": \"array\"}, \"hitAreas\": {\"type\": \"array\"}, \"out\": {\"type\": \"string\"}, \"result\": {\"type\": \"string\"}}, \"required\": [\"result\"], \"type\": \"object\"}"
        }
        "hitareas-list" => {
            "{\"properties\": {\"file\": {\"type\": \"string\"}, \"hitAreas\": {\"type\": \"array\"}}, \"required\": [\"file\", \"hitAreas\"], \"type\": \"object\"}"
        }
        "inspect" => {
            "{\"properties\": {\"census\": {\"type\": \"object\"}, \"extension\": {\"type\": \"object\"}, \"file\": {\"type\": \"string\"}}, \"required\": [\"census\", \"extension\", \"file\"], \"type\": \"object\"}"
        }
        "instantiate-template" => {
            "{\"properties\": {\"nodes\": {\"type\": \"integer\"}, \"out\": {\"type\": \"string\"}, \"parameters\": {\"type\": \"integer\"}, \"presets\": {\"type\": \"array\"}, \"template\": {\"type\": \"string\"}}, \"required\": [\"nodes\", \"out\", \"parameters\", \"presets\", \"template\"], \"type\": \"object\"}"
        }
        "lipsync-analyze" => {
            "{\"properties\": {\"durationSeconds\": {\"type\": \"number\"}, \"events\": {\"type\": \"array\"}, \"proposal\": {\"type\": \"object\"}, \"wav\": {\"type\": \"string\"}}, \"required\": [\"durationSeconds\", \"events\", \"proposal\", \"wav\"], \"type\": \"object\"}"
        }
        "list-states" => {
            "{\"properties\": {\"extension\": {\"type\": \"object\"}, \"file\": {\"type\": \"string\"}}, \"required\": [\"extension\", \"file\"], \"type\": \"object\"}"
        }
        "list-templates" => {
            "{\"properties\": {\"templates\": {\"type\": \"array\"}}, \"required\": [\"templates\"], \"type\": \"object\"}"
        }
        "pack-info" => {
            "{\"properties\": {\"pack\": {}, \"packs\": {\"type\": \"array\"}}, \"type\": \"object\"}"
        }
        "physics-preview" => {
            "{\"properties\": {\"dt\": {\"type\": \"number\"}, \"format\": {\"type\": \"string\"}, \"series\": {\"type\": \"array\"}, \"source\": {\"type\": \"string\"}, \"steps\": {\"type\": \"integer\"}}, \"required\": [\"dt\", \"format\", \"series\", \"source\", \"steps\"], \"type\": \"object\"}"
        }
        "playroom-compose" => {
            "{\"properties\": {\"activity\": {\"type\": \"string\"}, \"character\": {\"type\": \"string\"}, \"expressionState\": {\"type\": \"string\"}, \"format\": {\"type\": \"string\"}, \"scene\": {\"type\": \"string\"}, \"variant\": {}, \"vocalLane\": {}}, \"required\": [\"format\"], \"type\": \"object\"}"
        }
        "playroom-create" => {
            "{\"properties\": {\"character\": {}, \"problems\": {\"type\": \"array\"}, \"result\": {\"type\": \"string\"}, \"session\": {\"type\": \"object\"}}, \"required\": [\"result\"], \"type\": \"object\"}"
        }
        "playroom-open" => {
            "{\"properties\": {\"character\": {}, \"result\": {\"type\": \"string\"}, \"session\": {\"type\": \"object\"}}, \"required\": [\"character\", \"result\", \"session\"], \"type\": \"object\"}"
        }
        "playroom-set" => {
            "{\"properties\": {\"field\": {\"type\": \"string\"}, \"result\": {\"type\": \"string\"}, \"session\": {\"type\": \"object\"}}, \"required\": [\"field\", \"result\", \"session\"], \"type\": \"object\"}"
        }
        "prefset-apply" => {
            "{\"properties\": {\"result\": {\"type\": \"string\"}, \"session\": {\"type\": \"object\"}, \"set\": {}}, \"required\": [\"result\", \"session\", \"set\"], \"type\": \"object\"}"
        }
        "prefset-list" => {
            "{\"properties\": {\"dir\": {\"type\": \"string\"}, \"result\": {\"type\": \"string\"}, \"sets\": {\"type\": \"array\"}}, \"required\": [\"dir\", \"result\", \"sets\"], \"type\": \"object\"}"
        }
        "prefset-save" => {
            "{\"properties\": {\"path\": {\"type\": \"string\"}, \"result\": {\"type\": \"string\"}, \"set\": {}}, \"required\": [\"path\", \"result\", \"set\"], \"type\": \"object\"}"
        }
        "project-info" => {
            "{\"properties\": {\"container\": {\"type\": \"string\"}, \"file\": {\"type\": \"string\"}, \"meta\": {\"type\": \"object\"}, \"payload\": {\"type\": \"boolean\"}, \"sizeBytes\": {\"type\": \"integer\"}}, \"required\": [\"container\", \"file\", \"payload\", \"sizeBytes\"], \"type\": \"object\"}"
        }
        "puzzle-derive-define" => {
            "{\"properties\": {\"band_count\": {\"type\": \"integer\"}, \"definition\": {\"type\": \"object\"}, \"derived\": {}, \"format\": {\"type\": \"string\"}, \"name\": {\"type\": \"string\"}, \"valid\": {\"type\": \"boolean\"}}, \"required\": [\"definition\", \"format\", \"name\", \"valid\"], \"type\": \"object\"}"
        }
        "rating-check" => {
            "{\"properties\": {\"code\": {\"type\": \"string\"}, \"error\": {\"type\": \"string\"}, \"file\": {\"type\": \"string\"}, \"result\": {\"type\": \"string\"}, \"stamp\": {}}, \"required\": [\"file\", \"result\", \"stamp\"], \"type\": \"object\"}"
        }
        "restraint-state-define" => {
            "{\"properties\": {\"definition\": {\"type\": \"object\"}, \"format\": {\"type\": \"string\"}, \"name\": {\"type\": \"string\"}, \"stage_count\": {\"type\": \"integer\"}, \"total_escape_presses\": {\"type\": \"integer\"}, \"valid\": {\"type\": \"boolean\"}}, \"required\": [\"definition\", \"format\", \"name\", \"valid\"], \"type\": \"object\"}"
        }
        "scene-info" => {
            "{\"properties\": {\"characters\": {\"type\": \"integer\"}, \"effects\": {\"type\": \"integer\"}, \"fixtures\": {\"type\": \"integer\"}, \"fluidEmitters\": {\"type\": \"integer\"}, \"format\": {\"type\": \"string\"}, \"name\": {\"type\": \"string\"}, \"pack\": {\"type\": \"string\"}, \"plates\": {\"type\": \"integer\"}, \"props\": {\"type\": \"integer\"}, \"result\": {\"type\": \"string\"}}, \"required\": [\"characters\", \"effects\", \"fixtures\", \"fluidEmitters\", \"format\", \"name\", \"pack\", \"plates\", \"props\", \"result\"], \"type\": \"object\"}"
        }
        "scene-validate" => {
            "{\"properties\": {\"errors\": {\"type\": \"array\"}, \"findings\": {\"type\": \"array\"}, \"result\": {\"type\": \"string\"}, \"scene\": {}}, \"required\": [\"errors\", \"findings\", \"result\", \"scene\"], \"type\": \"object\"}"
        }
        "score-table-define" => {
            "{\"properties\": {\"definition\": {\"type\": \"object\"}, \"event_count\": {\"type\": \"integer\"}, \"format\": {\"type\": \"string\"}, \"name\": {\"type\": \"string\"}, \"valid\": {\"type\": \"boolean\"}}, \"required\": [\"definition\", \"format\", \"name\", \"valid\"], \"type\": \"object\"}"
        }
        "segment_manifest_freeze" => {
            "{\"properties\": {\"canonical\": {\"type\": \"string\"}, \"canonical_sha256\": {\"type\": \"string\"}, \"document\": {\"type\": \"string\"}, \"freeze_hash\": {\"type\": \"string\"}}, \"required\": [\"canonical\", \"canonical_sha256\", \"document\", \"freeze_hash\"], \"type\": \"object\"}"
        }
        "segment_manifest_validate" => {
            "{\"properties\": {\"valid\": {\"type\": \"boolean\"}}, \"required\": [\"valid\"], \"type\": \"object\"}"
        }
        "segment_play" => {
            "{\"properties\": {\"canonical\": {\"type\": \"string\"}, \"document\": {\"type\": \"object\"}, \"trace_hash\": {\"type\": \"string\"}}, \"required\": [\"canonical\", \"document\", \"trace_hash\"], \"type\": \"object\"}"
        }
        "session-build" => {
            "{\"properties\": {\"manifest\": {\"type\": \"object\"}, \"recipe\": {\"type\": \"object\"}, \"session\": {}}, \"required\": [\"manifest\", \"recipe\", \"session\"], \"type\": \"object\"}"
        }
        "session-validate" => {
            "{\"properties\": {\"file\": {\"type\": \"string\"}, \"findings\": {\"type\": \"array\"}, \"result\": {\"type\": \"string\"}}, \"required\": [\"file\", \"findings\", \"result\"], \"type\": \"object\"}"
        }
        "sfx-list" => "{\"type\": \"object\"}",
        "stat-counter-define" => {
            "{\"properties\": {\"counter_count\": {\"type\": \"integer\"}, \"definition\": {\"type\": \"object\"}, \"format\": {\"type\": \"string\"}, \"name\": {\"type\": \"string\"}, \"valid\": {\"type\": \"boolean\"}}, \"required\": [\"definition\", \"format\", \"name\", \"valid\"], \"type\": \"object\"}"
        }
        "tracking-bake" => {
            "{\"properties\": {\"out\": {\"type\": \"string\"}, \"result\": {\"type\": \"string\"}, \"series\": {\"type\": \"array\"}, \"steps\": {\"type\": \"integer\"}}, \"required\": [\"out\", \"result\", \"series\", \"steps\"], \"type\": \"object\"}"
        }
        "tracking-check" => {
            "{\"properties\": {\"code\": {\"type\": \"string\"}, \"completeness\": {\"type\": \"string\"}, \"file\": {\"type\": \"string\"}, \"missing\": {\"type\": \"array\"}, \"pack\": {\"type\": \"string\"}, \"rangeViolations\": {\"type\": \"array\"}, \"result\": {\"type\": \"string\"}, \"set\": {\"type\": \"string\"}}, \"required\": [\"completeness\", \"file\", \"missing\", \"pack\", \"rangeViolations\", \"result\", \"set\"], \"type\": \"object\"}"
        }
        "tracking-validate" => {
            "{\"properties\": {\"errors\": {\"type\": \"array\"}, \"findings\": {\"type\": \"array\"}, \"result\": {\"type\": \"string\"}}, \"required\": [\"errors\", \"findings\", \"result\"], \"type\": \"object\"}"
        }
        "tutorial-check" => {
            "{\"properties\": {\"code\": {\"type\": \"string\"}, \"evidence\": {}, \"lesson\": {\"type\": \"string\"}, \"pack\": {\"type\": \"string\"}, \"passed\": {\"type\": \"boolean\"}, \"progressFile\": {\"type\": \"string\"}, \"project\": {\"type\": \"string\"}, \"recorded\": {\"type\": \"boolean\"}, \"track\": {\"type\": \"string\"}, \"xpTotal\": {}}, \"required\": [\"evidence\", \"lesson\", \"pack\", \"passed\", \"project\", \"track\"], \"type\": \"object\"}"
        }
        "tutorial-list" => {
            "{\"properties\": {\"format\": {}, \"lessons\": {\"type\": \"array\"}, \"pack\": {\"type\": \"string\"}, \"title\": {\"type\": \"string\"}, \"track\": {\"type\": \"string\"}}, \"required\": [\"format\", \"lessons\", \"pack\", \"title\", \"track\"], \"type\": \"object\"}"
        }
        "tutorial-status" => {
            "{\"properties\": {\"completed\": {\"type\": \"array\"}, \"completions\": {}, \"format\": {}, \"progressFile\": {\"type\": \"string\"}, \"xpTotal\": {}}, \"required\": [\"progressFile\"], \"type\": \"object\"}"
        }
        "validate" => {
            "{\"properties\": {\"file\": {\"type\": \"string\"}, \"findings\": {\"type\": \"array\"}, \"result\": {\"type\": \"string\"}}, \"required\": [\"file\", \"findings\", \"result\"], \"type\": \"object\"}"
        }
        "video-build" => {
            "{\"properties\": {\"duration\": {\"type\": \"number\"}, \"out\": {\"type\": \"string\"}, \"result\": {\"type\": \"string\"}}, \"required\": [\"duration\", \"out\", \"result\"], \"type\": \"object\"}"
        }
        "video-export" => {
            "{\"properties\": {\"artifacts\": {\"type\": \"array\"}, \"note\": {\"type\": \"string\"}, \"outDir\": {\"type\": \"string\"}, \"result\": {\"type\": \"string\"}}, \"required\": [\"artifacts\", \"note\", \"outDir\", \"result\"], \"type\": \"object\"}"
        }
        "video-tempo" => {
            "{\"properties\": {\"beatSeconds\": {\"type\": \"number\"}, \"boundaries\": {\"type\": \"array\"}, \"bpm\": {\"type\": \"number\"}, \"onBeat\": {\"type\": \"integer\"}, \"result\": {\"type\": \"string\"}, \"total\": {\"type\": \"integer\"}}, \"required\": [\"beatSeconds\", \"boundaries\", \"bpm\", \"onBeat\", \"result\", \"total\"], \"type\": \"object\"}"
        }
        "video-validate" => {
            "{\"properties\": {\"errors\": {\"type\": \"array\"}, \"findings\": {\"type\": \"array\"}, \"result\": {\"type\": \"string\"}}, \"required\": [\"errors\", \"findings\", \"result\"], \"type\": \"object\"}"
        }
        "viseme-author" => {
            "{\"properties\": {\"durationSeconds\": {\"type\": \"number\"}, \"events\": {\"type\": \"array\"}, \"spec\": {}, \"track\": {\"type\": \"object\"}}, \"required\": [\"durationSeconds\", \"events\", \"spec\", \"track\"], \"type\": \"object\"}"
        }
        "viseme-bake" => {
            "{\"properties\": {\"curves\": {}, \"series\": {\"type\": \"array\"}, \"steps\": {\"type\": \"integer\"}, \"track\": {\"type\": \"string\"}}, \"required\": [\"curves\", \"series\", \"steps\", \"track\"], \"type\": \"object\"}"
        }
        "viseme-check" => {
            "{\"properties\": {\"contract\": {}, \"covered\": {}, \"file\": {\"type\": \"string\"}, \"findings\": {\"type\": \"array\"}, \"missing\": {\"type\": \"array\"}, \"result\": {\"type\": \"string\"}}, \"required\": [\"contract\", \"covered\", \"file\", \"findings\", \"missing\", \"result\"], \"type\": \"object\"}"
        }
        "viseme-validate" => {
            "{\"properties\": {\"findings\": {\"type\": \"array\"}, \"project\": {\"type\": \"string\"}, \"result\": {\"type\": \"string\"}, \"track\": {}}, \"required\": [\"findings\", \"project\", \"result\", \"track\"], \"type\": \"object\"}"
        }
        "voice-check" => {
            "{\"properties\": {\"findings\": {\"type\": \"array\"}, \"result\": {\"type\": \"string\"}}, \"required\": [\"findings\", \"result\"], \"type\": \"object\"}"
        }
        "writer-draft" => {
            "{\"properties\": {\"checks\": {\"type\": \"object\"}, \"fills\": {\"type\": \"object\"}, \"format\": {\"type\": \"string\"}, \"model\": {\"type\": \"string\"}, \"out\": {\"type\": \"string\"}, \"result\": {\"type\": \"string\"}, \"scaffold\": {\"type\": \"object\"}, \"transport\": {\"type\": \"string\"}}, \"type\": \"object\"}"
        }
        "writer-scaffold" => {
            "{\"properties\": {\"document\": {\"type\": \"object\"}, \"out\": {\"type\": \"string\"}}, \"required\": [\"document\", \"out\"], \"type\": \"object\"}"
        }
        // The meshy surfaces thirteen enabled tools,n // pinned from meshy.rss success payloads (the
        // sixteen disabled meshy tools have no entry: no
        // success payload exists to pin).
        "meshy_analyze_printability" => {
            "{\"properties\": {\"bounding_box\": {\"type\": \"object\"}, \"checks_not_evaluated\": {\"type\": \"array\"}, \"degenerate_triangle_count\": {\"type\": \"integer\"}, \"has_open_edges\": {\"type\": \"boolean\"}, \"is_printable\": {\"type\": \"boolean\"}, \"is_watertight\": {\"type\": \"boolean\"}, \"nonmanifold_edge_count\": {\"type\": \"integer\"}, \"note\": {\"type\": \"string\"}, \"signed_volume\": {\"type\": \"number\"}, \"status\": {\"type\": \"string\"}, \"task_id\": {\"type\": \"string\"}, \"triangle_count\": {\"type\": \"integer\"}, \"vertex_count\": {\"type\": \"integer\"}}, \"required\": [\"bounding_box\", \"checks_not_evaluated\", \"degenerate_triangle_count\", \"has_open_edges\", \"is_printable\", \"is_watertight\", \"nonmanifold_edge_count\", \"note\", \"signed_volume\", \"status\", \"task_id\", \"triangle_count\", \"vertex_count\"], \"type\": \"object\"}"
        }
        "meshy_cancel_task" => {
            "{\"properties\": {\"message\": {\"type\": \"string\"}, \"status\": {\"type\": \"string\"}, \"task_id\": {\"type\": \"string\"}}, \"required\": [\"message\", \"status\", \"task_id\"], \"type\": \"object\"}"
        }
        "meshy_convert" => {
            "{\"properties\": {\"estimated_time\": {\"type\": \"string\"}, \"message\": {\"type\": \"string\"}, \"note\": {}, \"status\": {\"type\": \"string\"}, \"task_id\": {\"type\": \"string\"}}, \"required\": [\"estimated_time\", \"message\", \"status\", \"task_id\"], \"type\": \"object\"}"
        }
        "meshy_download_model" => {
            "{\"properties\": {\"files\": {\"type\": \"array\"}, \"format\": {\"type\": \"string\"}, \"saved_to\": {\"type\": \"string\"}, \"task_id\": {\"type\": \"string\"}}, \"required\": [\"files\", \"format\", \"saved_to\", \"task_id\"], \"type\": \"object\"}"
        }
        "meshy_get_task_status" => {
            "{\"properties\": {\"created_at\": {}, \"finished_at\": {}, \"id\": {\"type\": \"string\"}, \"local_artifacts\": {\"type\": \"array\"}, \"model_urls\": {\"type\": \"object\"}, \"note\": {}, \"outcome\": {\"type\": \"string\"}, \"phase\": {}, \"progress\": {\"type\": \"integer\"}, \"prompt\": {}, \"seed\": {}, \"status\": {\"type\": \"string\"}, \"task_error\": {}, \"task_id\": {\"type\": \"string\"}, \"tool\": {\"type\": \"string\"}, \"type\": {\"type\": \"string\"}}, \"required\": [\"created_at\", \"finished_at\", \"id\", \"local_artifacts\", \"model_urls\", \"outcome\", \"progress\", \"status\", \"task_id\", \"tool\", \"type\"], \"type\": \"object\"}"
        }
        "meshy_image_to_3d" => {
            "{\"properties\": {\"estimated_time\": {\"type\": \"string\"}, \"message\": {\"type\": \"string\"}, \"note\": {}, \"status\": {\"type\": \"string\"}, \"task_id\": {\"type\": \"string\"}}, \"required\": [\"estimated_time\", \"message\", \"status\", \"task_id\"], \"type\": \"object\"}"
        }
        "meshy_image_to_image" => {
            "{\"properties\": {\"estimated_time\": {\"type\": \"string\"}, \"message\": {\"type\": \"string\"}, \"note\": {}, \"status\": {\"type\": \"string\"}, \"task_id\": {\"type\": \"string\"}}, \"required\": [\"estimated_time\", \"message\", \"status\", \"task_id\"], \"type\": \"object\"}"
        }
        "meshy_list_models" => {
            "{\"properties\": {\"models\": {\"type\": \"array\"}, \"page_num\": {\"type\": \"integer\"}, \"page_size\": {\"type\": \"integer\"}, \"total_count\": {\"type\": \"integer\"}}, \"required\": [\"models\", \"page_num\", \"page_size\", \"total_count\"], \"type\": \"object\"}"
        }
        "meshy_list_tasks" => {
            "{\"properties\": {\"page_num\": {\"type\": \"integer\"}, \"page_size\": {\"type\": \"integer\"}, \"tasks\": {\"type\": \"array\"}, \"total_count\": {\"type\": \"integer\"}}, \"required\": [\"page_num\", \"page_size\", \"tasks\", \"total_count\"], \"type\": \"object\"}"
        }
        "meshy_remesh" => {
            "{\"properties\": {\"estimated_time\": {\"type\": \"string\"}, \"message\": {\"type\": \"string\"}, \"note\": {}, \"status\": {\"type\": \"string\"}, \"task_id\": {\"type\": \"string\"}}, \"required\": [\"estimated_time\", \"message\", \"status\", \"task_id\"], \"type\": \"object\"}"
        }
        "meshy_resize" => {
            "{\"properties\": {\"estimated_time\": {\"type\": \"string\"}, \"message\": {\"type\": \"string\"}, \"note\": {}, \"status\": {\"type\": \"string\"}, \"task_id\": {\"type\": \"string\"}}, \"required\": [\"estimated_time\", \"message\", \"status\", \"task_id\"], \"type\": \"object\"}"
        }
        "meshy_text_to_3d" => {
            "{\"properties\": {\"estimated_time\": {\"type\": \"string\"}, \"message\": {\"type\": \"string\"}, \"note\": {}, \"status\": {\"type\": \"string\"}, \"task_id\": {\"type\": \"string\"}}, \"required\": [\"estimated_time\", \"message\", \"status\", \"task_id\"], \"type\": \"object\"}"
        }
        "meshy_text_to_image" => {
            "{\"properties\": {\"estimated_time\": {\"type\": \"string\"}, \"message\": {\"type\": \"string\"}, \"note\": {}, \"status\": {\"type\": \"string\"}, \"task_id\": {\"type\": \"string\"}}, \"required\": [\"estimated_time\", \"message\", \"status\", \"task_id\"], \"type\": \"object\"}"
        }
        "estate-rig-validate" => {
            "{\"properties\": {\"valid\": {\"type\": \"boolean\"}, \"format\": {\"type\": \"string\"}, \"name\": {\"type\": \"string\"}, \"parts\": {\"type\": \"integer\"}, \"parameters\": {\"type\": \"integer\"}, \"error\": {\"type\": \"string\"}}, \"required\": [\"valid\"], \"type\": \"object\"}"
        }
        "estate-rig-describe" => {
            "{\"properties\": {\"name\": {\"type\": \"string\"}, \"format\": {\"type\": \"string\"}, \"canvas\": {\"type\": \"object\"}, \"parameters\": {\"type\": \"array\"}, \"parts\": {\"type\": \"array\"}, \"deformers\": {\"type\": \"array\"}, \"expressions\": {\"type\": \"array\"}, \"motions\": {\"type\": \"array\"}, \"loops\": {\"type\": \"array\"}, \"physics\": {\"type\": \"integer\"}, \"physicsChains\": {\"type\": \"integer\"}}, \"required\": [\"name\", \"parts\", \"parameters\"], \"type\": \"object\"}"
        }
        "estate-rig-measure-layers" => {
            "{\"properties\": {\"canvas\": {\"type\": \"object\"}, \"layers\": {\"type\": \"array\"}, \"headHalfWidthAtEyeRow\": {\"type\": \"number\"}, \"turnShiftPx\": {\"type\": \"number\"}, \"turnShiftFitPx\": {\"type\": \"number\"}, \"turnClamped\": {\"type\": \"boolean\"}, \"foreshorten\": {\"type\": \"number\"}, \"mouth\": {}, \"flags\": {\"type\": \"array\"}}, \"required\": [\"canvas\", \"layers\", \"headHalfWidthAtEyeRow\"], \"type\": \"object\"}"
        }
        "estate-rig-auto-from-layers" => {
            "{\"properties\": {\"name\": {\"type\": \"string\"}, \"parts\": {\"type\": \"integer\"}, \"parameters\": {\"type\": \"integer\"}, \"modelBytes\": {\"type\": \"integer\"}, \"out\": {\"type\": \"string\"}, \"model\": {\"type\": \"object\"}}, \"required\": [\"name\", \"parts\", \"parameters\", \"modelBytes\"], \"type\": \"object\"}"
        }
        "estate-rig-render-poses" => {
            "{\"properties\": {\"rendered\": {\"type\": \"array\"}}, \"required\": [\"rendered\"], \"type\": \"object\"}"
        }
        "estate-rig-probe" => {
            "{\"properties\": {\"poses\": {\"type\": \"array\"}, \"problems\": {\"type\": \"array\"}, \"ok\": {\"type\": \"boolean\"}}, \"required\": [\"poses\", \"problems\", \"ok\"], \"type\": \"object\"}"
        }
        "nav-build" => {
            "{\"properties\": {\"bounds\": {\"type\": \"object\"}, \"bytes\": {\"type\": \"integer\"}, \"fnv1a\": {\"type\": \"string\"}, \"links\": {\"type\": \"integer\"}, \"offmesh\": {\"type\": \"integer\"}, \"polys\": {\"type\": \"integer\"}, \"stats\": {}, \"verts\": {\"type\": \"integer\"}}, \"required\": [\"bounds\", \"bytes\", \"fnv1a\", \"links\", \"offmesh\", \"polys\", \"stats\", \"verts\"], \"type\": \"object\"}"
        }
        "nav-path" => {
            "{\"properties\": {\"cost\": {\"type\": \"number\"}, \"points\": {\"type\": \"array\"}, \"polys\": {\"type\": \"array\"}}, \"required\": [\"cost\", \"points\", \"polys\"], \"type\": \"object\"}"
        }
        "nav-raycast" => {
            "{\"properties\": {\"hit\": {\"type\": \"boolean\"}, \"normal\": {\"type\": \"array\"}, \"point\": {\"type\": \"array\"}, \"t\": {\"type\": \"number\"}, \"visited\": {\"type\": \"array\"}}, \"required\": [\"hit\", \"normal\", \"point\", \"t\", \"visited\"], \"type\": \"object\"}"
        }
        _ => return None,
    })
}
