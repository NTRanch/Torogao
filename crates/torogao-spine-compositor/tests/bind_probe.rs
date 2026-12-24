//! Behavioural probes for the rig binder (consumer-coverage
//! flagship slice 4, 2026-12-08): a hand-authored minimal
//! rig + clip + sidecar triple. The clip translates the bone; the
//! sidecar colours the slot. Both must land in the emitted frame.

use serde_json::json;
use torogao_spine_compositor::{bind_rig, Compositor};

fn triple() -> (serde_json::Value, serde_json::Value, serde_json::Value) {
    let rig = json!({
        "format": "torogao-spine-rig/1",
        "name": "mini",
        "fps": 30.0,
        "bounds": {"x": -50.0, "y": -50.0, "width": 100.0, "height": 100.0},
        "source": {"version": "4.2.38"},
        "bones": [
            {"name": "root", "parent": null, "length": 0.0, "transformMode": "normal",
             "setup": {"x": 0.0, "y": 0.0, "rotation": 0.0, "scaleX": 1.0, "scaleY": 1.0, "shearX": 0.0, "shearY": 0.0}}
        ],
        "slots": [
            {"name": "s", "bone": "root", "color": [1.0, 1.0, 1.0, 1.0], "dark": null, "blend": "normal", "setupAttachment": "quad"}
        ],
        "skins": [
            {"name": "default", "bones": [], "attachments": [
                {"slot": "s", "placeholder": "quad", "name": "quad",
                 "attachment": {"type": "region", "path": null, "x": 0.0, "y": 0.0, "rotation": 0.0,
                                "scaleX": 1.0, "scaleY": 1.0, "width": 10.0, "height": 10.0,
                                "color": [1.0, 1.0, 1.0, 1.0]}}
            ]}
        ],
        "events": [],
        "constraints": {"ik": [], "transform": [], "path": [], "physics": [], "slider": []}
    });
    let clip = json!({
        "format": "torogao-motion-clip/2",
        "name": "mini:move",
        "rate": {"num": 30, "den": 1},
        "range": {"start": 0, "end": 30},
        "channels": [
            {"target": {"kind": "joint", "name": "root", "property": "translation"},
             "keys": [
                {"frame": 0, "interp": "linear", "value": [0.0, 0.0, 0.0]},
                {"frame": 30, "interp": "linear", "value": [30.0, 0.0, 0.0]}
             ]}
        ]
    });
    let sidecar = json!({
        "format": "torogao-spine-clip-sidecar/1",
        "clip": "mini:move",
        "slotColors": [
            {"slot": "s", "frames": [[1.0, 0.0, 0.0, 1.0], [0.0, 1.0, 0.0, 1.0]]}
        ]
    });
    (rig, clip, sidecar)
}

#[test]
fn rig_route_binds_and_samples() {
    let (rig, clip, sidecar) = triple();
    let bound = bind_rig(&rig, &clip, &sidecar).expect("binds");
    let comp = Compositor::new(bound.bound.clone());
    let f0 = comp.frame_clip(&bound, "default", 0);
    assert_eq!(f0.items.len(), 1);
    assert_eq!(
        f0.items[0].light,
        [1.0, 0.0, 0.0, 1.0],
        "sidecar colour at frame 0"
    );
    let f30 = comp.frame_clip(&bound, "default", 30);
    let cx: f32 = f30.items[0].vertices.iter().map(|v| v[0]).sum::<f32>() / 4.0;
    assert!(
        (cx - 30.0).abs() < 1e-3,
        "clip translation moves the quad to x=30, centre {cx}"
    );
}

#[test]
fn rig_route_rejects_wrong_format() {
    let (_, clip, sidecar) = triple();
    let bad = json!({"format": "something-else/9"});
    assert!(bind_rig(&bad, &clip, &sidecar).is_err());
}
