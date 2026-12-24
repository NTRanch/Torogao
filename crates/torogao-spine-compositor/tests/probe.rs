//! Behavioural probes for the compositor core (consumer-coverage
//! flagship slice 4, 2026-12-08). Fixture: the generic,
//! estate-authored composite skeleton — one fixture exercising
//! two-colour tint, an attachment switch, a draw-order offset, a
//! clipping attachment, a root-form deform key and an event.
//! Every assertion is a mutation-style control: the value must be
//! what the feature produces, not merely present.

use torogao_spine_compositor::{bind_skeleton, Compositor};
use torogao_spine_pose::read_json::read_json;

const FIXTURE: &str = r##"{
 "animations": {
  "show": {
   "bones": {
    "torso": {
     "rotate": [
      {
       "angle": 0,
       "time": 0
      },
      {
       "angle": 20,
       "time": 1
      }
     ]
    }
   },
   "deform": {
    "default": {
     "body": {
      "suit": [
       {
        "time": 0,
        "vertices": []
       },
       {
        "offset": 4,
        "time": 1,
        "vertices": [
         10,
         0
        ]
       }
      ]
     }
    }
   },
   "drawOrder": [
    {
     "offsets": [
      {
       "offset": -2,
       "slot": "glow"
      }
     ],
     "time": 0.5
    }
   ],
   "events": [
    {
     "float": 0.5,
     "int": 7,
     "name": "step",
     "string": "go",
     "time": 0.5
    }
   ],
   "slots": {
    "glow": {
     "twoColor": [
      {
       "dark": "000000FF",
       "light": "FFFFFFFF",
       "time": 0
      },
      {
       "dark": "00FF00FF",
       "light": "FF0000FF",
       "time": 1
      }
     ]
    },
    "prop": {
     "attachment": [
      {
       "name": "wand",
       "time": 0
      },
      {
       "name": "orb",
       "time": 0.5
      }
     ]
    }
   }
  }
 },
 "bones": [
  {
   "name": "root"
  },
  {
   "length": 50,
   "name": "torso",
   "parent": "root",
   "x": 0,
   "y": 0
  }
 ],
 "events": {
  "step": {
   "float": 0,
   "int": 0,
   "string": null
  }
 },
 "skeleton": {
  "fps": 30,
  "hash": "cc-composite",
  "height": 120,
  "spine": "4.2.38",
  "width": 120,
  "x": -60,
  "y": -60
 },
 "skins": [
  {
   "attachments": {
    "body": {
     "suit": {
      "color": "FFFFFFFF",
      "height": 60,
      "hull": 4,
      "triangles": [
       0,
       1,
       2,
       0,
       2,
       3
      ],
      "type": "mesh",
      "uvs": [
       0,
       0,
       1,
       0,
       1,
       1,
       0,
       1
      ],
      "vertices": [
       -20,
       0,
       20,
       0,
       20,
       60,
       -20,
       60
      ],
      "width": 40
     }
    },
    "clipped": {
     "gem": {
      "height": 50,
      "type": "region",
      "width": 50,
      "x": 0,
      "y": 30
     }
    },
    "clipper": {
     "mask": {
      "end": "clipped",
      "type": "clipping",
      "vertexCount": 4,
      "vertices": [
       -15,
       15,
       15,
       15,
       15,
       45,
       -15,
       45
      ]
     }
    },
    "glow": {
     "halo": {
      "height": 30,
      "type": "region",
      "width": 30,
      "x": 0,
      "y": 70
     }
    },
    "prop": {
     "orb": {
      "height": 16,
      "type": "region",
      "width": 16,
      "x": 30,
      "y": 50
     },
     "wand": {
      "height": 24,
      "type": "region",
      "width": 6,
      "x": 30,
      "y": 40
     }
    },
    "shadow": {
     "blob": {
      "height": 20,
      "type": "region",
      "width": 80,
      "x": 0,
      "y": -40
     }
    }
   },
   "name": "default"
  },
  {
   "attachments": {
    "body": {
     "suit": {
      "color": "FFFFFFFF",
      "height": 70,
      "hull": 4,
      "triangles": [
       0,
       1,
       2,
       0,
       2,
       3
      ],
      "type": "mesh",
      "uvs": [
       0,
       0,
       1,
       0,
       1,
       1,
       0,
       1
      ],
      "vertices": [
       -25,
       0,
       25,
       0,
       25,
       70,
       -25,
       70
      ],
      "width": 50,
      "name": "dress"
     }
    }
   },
   "name": "alt"
  }
 ],
 "slots": [
  {
   "attachment": "blob",
   "bone": "torso",
   "name": "shadow"
  },
  {
   "attachment": "suit",
   "bone": "torso",
   "name": "body"
  },
  {
   "attachment": "halo",
   "bone": "torso",
   "color": "FFFFFFFF",
   "dark": "000000FF",
   "name": "glow"
  },
  {
   "attachment": "mask",
   "bone": "torso",
   "name": "clipper"
  },
  {
   "attachment": "gem",
   "bone": "torso",
   "name": "clipped"
  },
  {
   "attachment": "wand",
   "bone": "torso",
   "name": "prop"
  }
 ]
}"##;

fn comp() -> (Compositor, torogao_spine_pose::model::Animation) {
    let skel = read_json(FIXTURE).expect("fixture parses");
    let anim = skel
        .animations
        .iter()
        .find(|a| a.name == "show")
        .unwrap()
        .clone();
    (Compositor::new(bind_skeleton(skel)), anim)
}

fn item<'a>(
    frame: &'a torogao_spine_compositor::FrameGeometry,
    slot: &str,
) -> &'a torogao_spine_compositor::DrawItem {
    frame
        .items
        .iter()
        .find(|i| i.slot == slot)
        .unwrap_or_else(|| panic!("slot {slot} drawn"))
}

#[test]
fn draw_order_timeline_flips_order() {
    let (c, anim) = comp();
    let f0 = c.frame(&anim, "default", 0.0);
    let f1 = c.frame(&anim, "default", 1.0);
    assert_eq!(f0.items[0].slot, "shadow");
    assert_eq!(
        f1.items[0].slot, "glow",
        "draw-order offset moves glow first"
    );
}

#[test]
fn attachment_switch_and_two_colour() {
    let (c, anim) = comp();
    let f0 = c.frame(&anim, "default", 0.0);
    let f1 = c.frame(&anim, "default", 1.0);
    assert_eq!(item(&f0, "prop").attachment, "wand");
    assert_eq!(item(&f1, "prop").attachment, "orb");
    let glow = item(&f1, "glow");
    assert_eq!(glow.light, [1.0, 0.0, 0.0, 1.0]);
    assert_eq!(glow.dark, [0.0, 1.0, 0.0, 1.0]);
}

#[test]
fn clipping_marks_clipped_items() {
    let (c, anim) = comp();
    let f = c.frame(&anim, "default", 0.0);
    assert_eq!(item(&f, "clipped").clip.as_deref(), Some("mask"));
    assert_eq!(item(&f, "body").clip, None);
    assert_eq!(f.clips.len(), 1);
    assert_eq!(f.clips[0].1.len(), 4);
}

#[test]
fn deform_moves_mesh_vertices() {
    let (c, anim) = comp();
    let f0 = c.frame(&anim, "default", 0.0);
    let f1 = c.frame(&anim, "default", 1.0);
    let v0 = item(&f0, "body").vertices[2];
    let v1 = item(&f1, "body").vertices[2];
    assert!(
        (v1[0] - v0[0] - 10.0).abs() < 1e-4,
        "deform key moves vertex +10 in x: {v0:?} -> {v1:?}"
    );
}

#[test]
fn event_fires_in_its_frame_window() {
    let (c, anim) = comp();
    let f = c.frame(&anim, "default", 0.5);
    assert_eq!(f.events.len(), 1);
    assert_eq!(f.events[0].name, "spine/step");
    assert_eq!(f.events[0].int, 7);
    let f2 = c.frame(&anim, "default", 0.9);
    assert!(f2.events.is_empty());
}

#[test]
fn skin_switching_swaps_attachments() {
    let (c, anim) = comp();
    let f = c.frame(&anim, "alt", 0.0);
    let body = item(&f, "body");
    assert_eq!(body.attachment, "dress");
    // dress is wider than suit: max |x| grows 20 -> 25
    let max_x = body
        .vertices
        .iter()
        .map(|v| v[0].abs())
        .fold(0.0f32, f32::max);
    assert!(
        (max_x - 25.0).abs() < 1e-4,
        "dress geometry, max|x| {max_x}"
    );
}

#[test]
fn swap_groups_surface_part_set_options() {
    let (c, _) = comp();
    let g = c
        .bound()
        .swap_groups
        .iter()
        .find(|g| g.slot == "prop")
        .expect("prop swap group");
    let mut options = g.options.clone();
    options.sort();
    assert_eq!(options, vec!["orb".to_string(), "wand".to_string()]);
}

#[test]
fn frame_is_deterministic() {
    let (c, anim) = comp();
    assert_eq!(
        c.frame(&anim, "default", 0.63),
        c.frame(&anim, "default", 0.63)
    );
}
