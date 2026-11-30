//! Replay proof for torogao-models-20261104: parse a
//! torogao-motion-clip/1 document, bind it against the character's
//! own SkeletonDef record (bones renamed into the format's id
//! charset, mapping recorded in the def document) and the rig's
//! Fac_ channel declarations, evaluate every frame, and print the
//! replay hash. Usage: replay-proof <clip.json> <skeleton.json>
//! <channels.json>

use std::process::ExitCode;
use torogao_motion_clip::{
    parse_document, BoneDef, BoundClip, ChannelDef, ChannelDecls, SkeletonDef,
};

struct CharSkeleton {
    token: String,
    doc: Vec<u8>,
    bones: Vec<BoneDef>,
}

impl SkeletonDef for CharSkeleton {
    fn def_token(&self) -> &str {
        &self.token
    }
    fn document_bytes(&self) -> &[u8] {
        &self.doc
    }
    fn bones(&self) -> &[BoneDef] {
        &self.bones
    }
}

struct FacChannels {
    names: Vec<String>,
}

impl ChannelDecls for FacChannels {
    fn channel(&self, name: &str) -> Option<ChannelDef> {
        if self.names.iter().any(|n| n == name) {
            Some(ChannelDef {
                default: 0.0,
                min: 0.0,
                max: 1.0,
            })
        } else {
            None
        }
    }
}

fn arr3(v: &serde_json::Value) -> [f64; 3] {
    [
        v[0].as_f64().unwrap_or(0.0),
        v[1].as_f64().unwrap_or(0.0),
        v[2].as_f64().unwrap_or(0.0),
    ]
}

fn arr4(v: &serde_json::Value) -> [f64; 4] {
    [
        v[0].as_f64().unwrap_or(0.0),
        v[1].as_f64().unwrap_or(0.0),
        v[2].as_f64().unwrap_or(0.0),
        v[3].as_f64().unwrap_or(1.0),
    ]
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    if args.len() != 4 {
        eprintln!("usage: replay-proof <clip.json> <skeleton.json> <channels.json>");
        return ExitCode::from(2);
    }
    let clip_bytes = std::fs::read(&args[1]).expect("clip file readable");
    let skel_bytes = std::fs::read(&args[2]).expect("skeleton file readable");
    let skel_doc: serde_json::Value =
        serde_json::from_slice(&skel_bytes).expect("skeleton doc is json");
    let chan_bytes = std::fs::read(&args[3]).expect("channels file readable");
    let chan_names: Vec<String> =
        serde_json::from_slice(&chan_bytes).expect("channels doc is a name list");

    let mut bones = Vec::new();
    for name in skel_doc["bones"].as_array().expect("bones list") {
        let name = name.as_str().expect("bone name").to_string();
        let rest = &skel_doc["rest"][&name];
        bones.push(BoneDef {
            name,
            rest_translation: arr3(&rest["translation"]),
            rest_rotation: arr4(&rest["rotation"]),
            rest_scale: arr3(&rest["scale"]),
        });
    }
    let skeleton = CharSkeleton {
        token: skel_doc["def"].as_str().expect("def token").to_string(),
        doc: skel_bytes,
        bones,
    };
    let channels = FacChannels { names: chan_names };

    let clip = match parse_document(&clip_bytes) {
        Ok(c) => c,
        Err(e) => {
            println!("{{\"result\":\"parse-error\",\"error\":\"{e}\"}}");
            return ExitCode::from(1);
        }
    };
    let bound = match BoundClip::bind(&clip, &skeleton, &channels) {
        Ok(b) => b,
        Err(e) => {
            println!("{{\"result\":\"bind-error\",\"error\":\"{e}\"}}");
            return ExitCode::from(1);
        }
    };
    let frames = bound.evaluate_all();
    let hash = bound.replay_hash();
    // Determinism: evaluate again and compare hashes.
    let bound2 = BoundClip::bind(&clip, &skeleton, &channels).expect("rebind");
    let hash2 = bound2.replay_hash();
    println!(
        "{{\"result\":\"ok\",\"frames_evaluated\":{},\"replay_hash\":\"{}\",\"deterministic\":{}}}",
        frames.len(),
        hash,
        hash == hash2
    );
    ExitCode::SUCCESS
}
