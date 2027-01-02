//! Proving battery for `shaders/paramblocks.json`: the
//! data-of-record member list of the family Uniforms
//! block, pinned against the shader that declares it.
//!
//! The list went stale once already: the C-3 `bake0` row
//! and the scene-3d/1 local-light rows (`local_pos` /
//! `local_col` / `local_dir` / `local_misc` / `local_meta`)
//! landed in `character.frag` and in the Rust `Uniforms`
//! struct (backend/vulkan.rs) but were never listed, and
//! the cel rows were appended past them — the cel chapter
//! documented the gap in the block's own note instead of
//! closing it (cel-capability record, 2026-12-24). The
//! reconciliation (ponytail audit T-G3 follow-on,
//! 2026-12-25) listed the six members in shader order;
//! this test is the guard that keeps the list from going
//! stale silently again: names, types, and array sizes,
//! in order, JSON list vs `character.frag`.

use std::path::PathBuf;

fn crate_file(rel: &str) -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(rel);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
}

/// One Uniforms member: (name, GLSL type, array size).
type Member = (String, String, Option<u64>);

/// The member list `paramblocks.json` records for the
/// block named `Uniforms`.
fn json_members() -> Vec<Member> {
    let text = crate_file("shaders/paramblocks.json");
    let doc: serde_json::Value = serde_json::from_str(&text).expect("paramblocks.json parses");
    let blocks = doc["blocks"].as_array().expect("blocks is an array");
    let uniforms = blocks
        .iter()
        .find(|b| b["name"] == "Uniforms")
        .expect("a block named Uniforms");
    uniforms["members"]
        .as_array()
        .expect("Uniforms members is an array")
        .iter()
        .map(|m| {
            (
                m["name"].as_str().expect("member name").to_string(),
                m["type"].as_str().expect("member type").to_string(),
                m.get("array").and_then(serde_json::Value::as_u64),
            )
        })
        .collect()
}

/// The member list `character.frag` declares in its
/// `uniform Uniforms { ... } u;` block, in order.
/// Comment text is stripped before parsing; every
/// non-empty line inside the block must be one member
/// declaration, so an unparsable line fails the test
/// instead of being silently skipped.
fn glsl_members() -> Vec<Member> {
    let text = crate_file("shaders/character.frag");
    let start = text
        .find("uniform Uniforms {")
        .expect("character.frag declares the Uniforms block");
    let rest = &text[start..];
    let end = rest.find("} u;").expect("the Uniforms block closes");
    let body = &rest[..end];
    let mut out = Vec::new();
    for line in body.lines().skip(1) {
        let code = line.split("//").next().unwrap_or("").trim();
        if code.is_empty() {
            continue;
        }
        let decl = code
            .strip_suffix(';')
            .unwrap_or_else(|| panic!("Uniforms member line is not a declaration: {line:?}"));
        let mut parts = decl.split_whitespace();
        let ty = parts.next().expect("member type");
        let name_part = parts.next().expect("member name");
        assert!(
            parts.next().is_none(),
            "Uniforms member line has extra tokens: {line:?}"
        );
        let (name, array) = match name_part.find('[') {
            Some(open) => {
                let size: u64 = name_part[open + 1..name_part.len() - 1]
                    .parse()
                    .unwrap_or_else(|_| panic!("array size parses: {line:?}"));
                assert!(name_part.ends_with(']'), "array closes: {line:?}");
                (name_part[..open].to_string(), Some(size))
            }
            None => (name_part.to_string(), None),
        };
        out.push((name, ty.to_string(), array));
    }
    out
}

#[test]
fn paramblocks_uniforms_list_matches_character_frag() {
    let json = json_members();
    let glsl = glsl_members();
    assert_eq!(
        json.len(),
        glsl.len(),
        "member count: paramblocks.json lists {}, character.frag declares {}",
        json.len(),
        glsl.len()
    );
    for (i, (j, g)) in json.iter().zip(glsl.iter()).enumerate() {
        assert_eq!(
            j, g,
            "member {i}: paramblocks.json has {j:?}, character.frag declares {g:?}"
        );
    }
}

#[test]
fn paramblocks_uniforms_list_carries_the_reconciled_rows() {
    // The named point of the reconciliation: the six
    // pre-cel rows sit between ao0 and cel0, in shader
    // order, with the local-light rows at array size 16.
    // The jiggle extension (V3, 2026-12-27) appends
    // jiggle0 after cel3. The expression extension
    // (toon-layer rung 1, landed 2027-01-02) appends
    // toon8/toon9 after jiggle0, closing the tail.
    let json = json_members();
    let names: Vec<&str> = json.iter().map(|m| m.0.as_str()).collect();
    let ao0 = names.iter().position(|n| *n == "ao0").expect("ao0 listed");
    let tail: Vec<&str> = names[ao0..].to_vec();
    assert_eq!(
        tail,
        [
            "ao0",
            "bake0",
            "local_pos",
            "local_col",
            "local_dir",
            "local_misc",
            "local_meta",
            "cel0",
            "cel1",
            "cel2",
            "cel3",
            "jiggle0",
            "toon8",
            "toon9",
        ]
    );
    for name in ["local_pos", "local_col", "local_dir", "local_misc"] {
        let member = json.iter().find(|m| m.0 == name).expect("row listed");
        assert_eq!(member.2, Some(16), "{name} is a 16-wide vec4 array");
        assert_eq!(member.1, "vec4");
    }
}
