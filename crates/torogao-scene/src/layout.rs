//! Container layout for Control nodes: the runtime form of
//! Godot's container arrangement.
//!
//! The pass is two-phase and deterministic: a bottom-up
//! minimum-size computation, then a top-down arrangement that
//! assigns every Control in the subtree a rectangle. It covers
//! the container families the estate's corpus exercises —
//! HBoxContainer, VBoxContainer, GridContainer,
//! MarginContainer, CenterContainer, PanelContainer,
//! AspectRatioContainer, ScrollContainer — with the size-flag
//! contract (fill / expand / shrink) and stretch ratios.
//! Non-container Controls are placed by their anchors and
//! offsets, as Godot places them. Theme styleboxes and
//! per-control theme constants beyond separation/margins are
//! outside this core's model; the record names that remainder.

use std::collections::BTreeMap;

use crate::tree::{NodeId, SceneTree};
use crate::value::{Value, Vec2};

/// A computed rectangle for one node.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// The layout result: node id -> rectangle, for every Control
/// in the laid-out subtree.
pub type LayoutMap = BTreeMap<NodeId, Rect>;

const CONTAINERS: &[&str] = &[
    "HBoxContainer",
    "VBoxContainer",
    "GridContainer",
    "MarginContainer",
    "CenterContainer",
    "PanelContainer",
    "AspectRatioContainer",
    "ScrollContainer",
    "FlowContainer",
    "SplitContainer",
];

fn is_control(tree: &SceneTree, id: NodeId) -> bool {
    let Some(node) = tree.node(id) else {
        return false;
    };
    // The corpus's Control family, by the type names the scene
    // census records. Node2D-family and plain nodes are not
    // Controls and take no part in container arrangement.
    matches!(
        node.type_name.as_str(),
        "Control"
            | "TextureRect"
            | "ColorRect"
            | "RichTextLabel"
            | "Label"
            | "Button"
            | "NinePatchRect"
            | "Panel"
            | "HSlider"
            | "LineEdit"
            | "SpinBox"
            | "CheckBox"
            | "CheckButton"
            | "OptionButton"
            | "Tree"
            | "TextEdit"
            | "TextureProgressBar"
            | "HSeparator"
            | "MenuButton"
            | "MenuBar"
            | "PanelContainer"
            | "SubViewportContainer"
            | "ConfirmationDialog"
            | "AcceptDialog"
            | "PopupMenu"
            | "PopupPanel"
    ) || CONTAINERS.contains(&node.type_name.as_str())
}

fn is_container(tree: &SceneTree, id: NodeId) -> bool {
    tree.node(id)
        .map(|n| CONTAINERS.contains(&n.type_name.as_str()))
        .unwrap_or(false)
}

fn prop_f64(tree: &SceneTree, id: NodeId, key: &str) -> Option<f64> {
    tree.get_prop(id, key).and_then(Value::as_f64)
}

fn custom_minimum_size(tree: &SceneTree, id: NodeId) -> Vec2 {
    match tree.get_prop(id, "custom_minimum_size") {
        Some(Value::Vector2(v)) => *v,
        _ => Vec2 { x: 0.0, y: 0.0 },
    }
}

fn separation(tree: &SceneTree, id: NodeId) -> f64 {
    prop_f64(tree, id, "theme_override_constants/separation").unwrap_or(4.0)
}

fn margin(tree: &SceneTree, id: NodeId, side: &str) -> f64 {
    prop_f64(tree, id, &format!("theme_override_constants/margin_{side}")).unwrap_or(0.0)
}

/// Whether a size-flags value expands: the scene format
/// writes size_flags as an int where SIZE_FILL=1,
/// SIZE_EXPAND=2, SIZE_EXPAND_FILL=3, SIZE_SHRINK_CENTER=4,
/// SIZE_SHRINK_END=8 — the expand bit is bit 2's value (2).
fn expands(flags: i64) -> bool {
    flags & 2 != 0
}

fn size_flags(tree: &SceneTree, id: NodeId, horizontal: bool) -> i64 {
    let key = if horizontal {
        "size_flags_horizontal"
    } else {
        "size_flags_vertical"
    };
    prop_f64(tree, id, key).map(|f| f as i64).unwrap_or(1)
}

fn stretch_ratio(tree: &SceneTree, id: NodeId) -> f64 {
    prop_f64(tree, id, "size_flags_stretch_ratio").unwrap_or(1.0)
}

fn control_children(tree: &SceneTree, id: NodeId) -> Vec<NodeId> {
    let Some(node) = tree.node(id) else {
        return Vec::new();
    };
    node.children
        .iter()
        .copied()
        .filter(|c| {
            tree.node(*c)
                .map(|n| !matches!(n.props.get("visible"), Some(Value::Bool(false))))
                .unwrap_or(false)
        })
        .collect()
}

/// The minimum size of a subtree rooted at `id`.
pub fn minimum_size(tree: &SceneTree, id: NodeId) -> Vec2 {
    let own = custom_minimum_size(tree, id);
    if !is_container(tree, id) {
        return own;
    }
    let children = control_children(tree, id);
    let child_mins: Vec<Vec2> = children.iter().map(|c| minimum_size(tree, *c)).collect();
    let type_name = tree
        .node(id)
        .map(|n| n.type_name.clone())
        .unwrap_or_default();
    let sep = separation(tree, id);
    let content = match type_name.as_str() {
        "HBoxContainer" => {
            let w: f64 = child_mins.iter().map(|m| m.x).sum::<f64>()
                + sep * (child_mins.len().saturating_sub(1) as f64);
            let h: f64 = child_mins.iter().map(|m| m.y).fold(0.0, f64::max);
            Vec2 { x: w, y: h }
        }
        "VBoxContainer" => {
            let w: f64 = child_mins.iter().map(|m| m.x).fold(0.0, f64::max);
            let h: f64 = child_mins.iter().map(|m| m.y).sum::<f64>()
                + sep * (child_mins.len().saturating_sub(1) as f64);
            Vec2 { x: w, y: h }
        }
        "GridContainer" => {
            let columns = prop_f64(tree, id, "columns").unwrap_or(1.0).max(1.0) as usize;
            let rows = child_mins.len().div_ceil(columns);
            let mut col_w = vec![0.0f64; columns];
            let mut row_h = vec![0.0f64; rows];
            for (i, m) in child_mins.iter().enumerate() {
                col_w[i % columns] = col_w[i % columns].max(m.x);
                row_h[i / columns] = row_h[i / columns].max(m.y);
            }
            Vec2 {
                x: col_w.iter().sum::<f64>() + sep * (columns.saturating_sub(1) as f64),
                y: row_h.iter().sum::<f64>() + sep * (rows.saturating_sub(1) as f64),
            }
        }
        "MarginContainer" => {
            let inner = child_mins
                .iter()
                .fold(Vec2 { x: 0.0, y: 0.0 }, |a, m| Vec2 {
                    x: a.x.max(m.x),
                    y: a.y.max(m.y),
                });
            Vec2 {
                x: inner.x + margin(tree, id, "left") + margin(tree, id, "right"),
                y: inner.y + margin(tree, id, "top") + margin(tree, id, "bottom"),
            }
        }
        _ => child_mins
            .iter()
            .fold(Vec2 { x: 0.0, y: 0.0 }, |a, m| Vec2 {
                x: a.x.max(m.x),
                y: a.y.max(m.y),
            }),
    };
    Vec2 {
        x: own.x.max(content.x),
        y: own.y.max(content.y),
    }
}

/// Lay out the subtree rooted at `root`, which is assigned
/// `rect`. Returns rectangles for the root and every Control
/// below it.
pub fn layout(tree: &SceneTree, root: NodeId, rect: Rect) -> LayoutMap {
    let mut out = LayoutMap::new();
    arrange(tree, root, rect, &mut out);
    out
}

fn arrange(tree: &SceneTree, id: NodeId, rect: Rect, out: &mut LayoutMap) {
    out.insert(id, rect);
    if is_container(tree, id) {
        arrange_container(tree, id, rect, out);
        return;
    }
    // A non-container parent places Control children by their
    // anchors/offsets; non-Control children are recursed into
    // with the same rect (their own children may be Controls).
    for child in control_children(tree, id) {
        if is_control(tree, child) || is_container(tree, child) {
            let child_rect = anchored_rect(tree, child, rect);
            arrange(tree, child, child_rect, out);
        } else {
            arrange(tree, child, rect, out);
        }
    }
}

fn anchored_rect(tree: &SceneTree, id: NodeId, parent: Rect) -> Rect {
    let anchor_right = prop_f64(tree, id, "anchor_right").unwrap_or(0.0);
    let anchor_bottom = prop_f64(tree, id, "anchor_bottom").unwrap_or(0.0);
    let anchor_left = prop_f64(tree, id, "anchor_left").unwrap_or(0.0);
    let anchor_top = prop_f64(tree, id, "anchor_top").unwrap_or(0.0);
    let offset_left = prop_f64(tree, id, "offset_left").unwrap_or(0.0);
    let offset_top = prop_f64(tree, id, "offset_top").unwrap_or(0.0);
    let offset_right = prop_f64(tree, id, "offset_right").unwrap_or(0.0);
    let offset_bottom = prop_f64(tree, id, "offset_bottom").unwrap_or(0.0);
    let min = minimum_size(tree, id);
    let x = parent.x + anchor_left * parent.w + offset_left;
    let y = parent.y + anchor_top * parent.h + offset_top;
    let mut w = anchor_right * parent.w + offset_right - (anchor_left * parent.w + offset_left);
    let mut h = anchor_bottom * parent.h + offset_bottom - (anchor_top * parent.h + offset_top);
    if w <= 0.0 {
        w = min.x;
    }
    if h <= 0.0 {
        h = min.y;
    }
    Rect { x, y, w, h }
}

fn arrange_container(tree: &SceneTree, id: NodeId, rect: Rect, out: &mut LayoutMap) {
    let type_name = tree
        .node(id)
        .map(|n| n.type_name.clone())
        .unwrap_or_default();
    let children = control_children(tree, id);
    let sep = separation(tree, id);
    match type_name.as_str() {
        "HBoxContainer" => {
            let mins: Vec<Vec2> = children.iter().map(|c| minimum_size(tree, *c)).collect();
            let fixed: f64 = mins.iter().map(|m| m.x).sum::<f64>()
                + sep * (children.len().saturating_sub(1) as f64);
            let extra = (rect.w - fixed).max(0.0);
            let total_ratio: f64 = children
                .iter()
                .filter(|c| expands(size_flags(tree, **c, true)))
                .map(|c| stretch_ratio(tree, *c))
                .sum();
            let mut x = rect.x;
            for (i, child) in children.iter().enumerate() {
                let mut w = mins[i].x;
                if expands(size_flags(tree, *child, true)) && total_ratio > 0.0 {
                    w += extra * stretch_ratio(tree, *child) / total_ratio;
                }
                let child_rect = Rect {
                    x,
                    y: rect.y,
                    w,
                    h: rect.h,
                };
                arrange(tree, *child, child_rect, out);
                x += w + sep;
            }
        }
        "VBoxContainer" => {
            let mins: Vec<Vec2> = children.iter().map(|c| minimum_size(tree, *c)).collect();
            let fixed: f64 = mins.iter().map(|m| m.y).sum::<f64>()
                + sep * (children.len().saturating_sub(1) as f64);
            let extra = (rect.h - fixed).max(0.0);
            let total_ratio: f64 = children
                .iter()
                .filter(|c| expands(size_flags(tree, **c, false)))
                .map(|c| stretch_ratio(tree, *c))
                .sum();
            let mut y = rect.y;
            for (i, child) in children.iter().enumerate() {
                let mut h = mins[i].y;
                if expands(size_flags(tree, *child, false)) && total_ratio > 0.0 {
                    h += extra * stretch_ratio(tree, *child) / total_ratio;
                }
                let child_rect = Rect {
                    x: rect.x,
                    y,
                    w: rect.w,
                    h,
                };
                arrange(tree, *child, child_rect, out);
                y += h + sep;
            }
        }
        "GridContainer" => {
            let columns = prop_f64(tree, id, "columns").unwrap_or(1.0).max(1.0) as usize;
            let rows = children.len().div_ceil(columns);
            let mins: Vec<Vec2> = children.iter().map(|c| minimum_size(tree, *c)).collect();
            let mut col_w = vec![0.0f64; columns];
            let mut row_h = vec![0.0f64; rows];
            for (i, m) in mins.iter().enumerate() {
                col_w[i % columns] = col_w[i % columns].max(m.x);
                row_h[i / columns] = row_h[i / columns].max(m.y);
            }
            let mut y = rect.y;
            for (r, rh) in row_h.iter().enumerate() {
                let mut x = rect.x;
                for (c, cw) in col_w.iter().enumerate() {
                    let idx = r * columns + c;
                    if idx >= children.len() {
                        break;
                    }
                    let child_rect = Rect {
                        x,
                        y,
                        w: *cw,
                        h: *rh,
                    };
                    arrange(tree, children[idx], child_rect, out);
                    x += cw + sep;
                }
                y += rh + sep;
            }
        }
        "MarginContainer" => {
            let inner = Rect {
                x: rect.x + margin(tree, id, "left"),
                y: rect.y + margin(tree, id, "top"),
                w: (rect.w - margin(tree, id, "left") - margin(tree, id, "right")).max(0.0),
                h: (rect.h - margin(tree, id, "top") - margin(tree, id, "bottom")).max(0.0),
            };
            for child in children {
                arrange(tree, child, inner, out);
            }
        }
        "CenterContainer" => {
            for child in children {
                let min = minimum_size(tree, child);
                let child_rect = Rect {
                    x: rect.x + (rect.w - min.x) / 2.0,
                    y: rect.y + (rect.h - min.y) / 2.0,
                    w: min.x,
                    h: min.y,
                };
                arrange(tree, child, child_rect, out);
            }
        }
        "AspectRatioContainer" => {
            let ratio = prop_f64(tree, id, "ratio").unwrap_or(1.0).max(0.0001);
            for child in children {
                let mut w = rect.w;
                let mut h = w / ratio;
                if h > rect.h {
                    h = rect.h;
                    w = h * ratio;
                }
                let child_rect = Rect {
                    x: rect.x + (rect.w - w) / 2.0,
                    y: rect.y + (rect.h - h) / 2.0,
                    w,
                    h,
                };
                arrange(tree, child, child_rect, out);
            }
        }
        // PanelContainer, ScrollContainer, and the remaining
        // families: children fill the container's rect.
        _ => {
            for child in children {
                arrange(tree, child, rect, out);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::Registry;
    use crate::scene::define;
    use crate::text::parse;

    fn tree_from(text: &str) -> SceneTree {
        let raw = parse(text).expect("parse");
        let crate::scene::FileDef::Scene(def) = define(&raw).expect("define") else {
            panic!("scene")
        };
        let registry = Registry::new();
        let mut tree = SceneTree::new();
        tree.instantiate(&def, &registry).expect("instantiate");
        tree
    }

    #[test]
    fn hbox_distributes_extra_space_to_expanders() {
        let tree = tree_from(
            "[gd_scene format=3]\n\n[node name=\"Root\" type=\"HBoxContainer\"]\ntheme_override_constants/separation = 0\n\n[node name=\"A\" type=\"Control\" parent=\".\"]\ncustom_minimum_size = Vector2(50, 10)\n\n[node name=\"B\" type=\"Control\" parent=\".\"]\ncustom_minimum_size = Vector2(50, 10)\nsize_flags_horizontal = 3\n",
        );
        let root = tree.root().expect("root");
        let map = layout(
            &tree,
            root,
            Rect {
                x: 0.0,
                y: 0.0,
                w: 200.0,
                h: 40.0,
            },
        );
        let a = tree.get_node("A").expect("a");
        let b = tree.get_node("B").expect("b");
        assert_eq!(map[&a].w, 50.0);
        assert_eq!(map[&b].w, 150.0);
        assert_eq!(map[&b].x, 50.0);
    }

    #[test]
    fn margin_container_insets_its_child() {
        let tree = tree_from(
            "[gd_scene format=3]\n\n[node name=\"Root\" type=\"MarginContainer\"]\ntheme_override_constants/margin_left = 10\ntheme_override_constants/margin_top = 5\ntheme_override_constants/margin_right = 10\ntheme_override_constants/margin_bottom = 5\n\n[node name=\"Inner\" type=\"Panel\" parent=\".\"]\n",
        );
        let root = tree.root().expect("root");
        let map = layout(
            &tree,
            root,
            Rect {
                x: 0.0,
                y: 0.0,
                w: 100.0,
                h: 50.0,
            },
        );
        let inner = tree.get_node("Inner").expect("inner");
        assert_eq!(
            map[&inner],
            Rect {
                x: 10.0,
                y: 5.0,
                w: 80.0,
                h: 40.0
            }
        );
    }
}
