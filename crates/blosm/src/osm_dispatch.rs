//! `osm-dispatch` — the tag-condition table as data (BLOSM-READ
//! §4.6). An ordered condition list; **first match wins**, each match
//! binding (layer id, manager kind). Elements matching no condition
//! are stored but never rendered.
//!
//! Order of record: building relations before building ways before
//! `building:part`; the `tunnel=yes` invalidation is registered
//! before the road classes; then water, coastline, forest,
//! vegetation, highways, railways.

use crate::osm_model::Tags;

/// The manager a condition routes an element to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ManagerKind {
    Building,
    BuildingPart,
    /// Polygon manager; `accept_broken` degrades unclosed rings to
    /// linestrings (§4.5) — only the water manager sets it.
    Polygon {
        accept_broken: bool,
    },
    Linestring,
    Forest,
    Vegetation,
}

/// The outcome of dispatching one element.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Dispatch {
    /// Route to this layer under this manager.
    Routed { layer: String, manager: ManagerKind },
    /// The `tunnel=yes` condition touched the element: it is
    /// invalidated and never renders (§4.6).
    Invalidated,
    /// No condition matched: stored, never rendered.
    Unmatched,
}

/// A tag matcher, as data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Matcher {
    KeyPresent(&'static str),
    KeyEq(&'static str, &'static str),
    KeyIn(&'static str, &'static [&'static str]),
    AnyOf(&'static [Matcher]),
    AllOf(&'static [Matcher]),
}

impl Matcher {
    pub fn matches(&self, tags: &Tags) -> bool {
        match self {
            Matcher::KeyPresent(key) => tags.contains_key(*key),
            Matcher::KeyEq(key, value) => tags.get(*key).map(String::as_str) == Some(*value),
            Matcher::KeyIn(key, values) => tags
                .get(*key)
                .map(|v| values.contains(&v.as_str()))
                .unwrap_or(false),
            Matcher::AnyOf(matchers) => matchers.iter().any(|m| m.matches(tags)),
            Matcher::AllOf(matchers) => matchers.iter().all(|m| m.matches(tags)),
        }
    }
}

/// One row of the condition table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Condition {
    pub matcher: Matcher,
    /// Layer id template; `{value:<key>}` is substituted from tags.
    pub layer: &'static str,
    pub manager: ManagerKind,
    /// Only relations / only ways (None = either).
    pub relation_only: bool,
}

/// The condition table of record (§4.6), in registration order.
pub fn condition_table() -> Vec<Condition> {
    vec![
        // Building relations before building ways (§4.6).
        Condition {
            matcher: Matcher::KeyEq("type", "building"),
            layer: "buildings",
            manager: ManagerKind::Building,
            relation_only: true,
        },
        Condition {
            matcher: Matcher::KeyPresent("building"),
            layer: "buildings",
            manager: ManagerKind::Building,
            relation_only: false,
        },
        Condition {
            matcher: Matcher::KeyPresent("building:part"),
            layer: "building_parts",
            manager: ManagerKind::BuildingPart,
            relation_only: false,
        },
        // tunnel=yes invalidates any highway/railway element it
        // touches; registered before the road classes (§4.6). It is
        // handled specially in `dispatch` (it yields Invalidated).
        Condition {
            matcher: Matcher::KeyEq("natural", "water"),
            layer: "water",
            manager: ManagerKind::Polygon {
                accept_broken: true,
            },
            relation_only: false,
        },
        Condition {
            matcher: Matcher::KeyEq("waterway", "riverbank"),
            layer: "water",
            manager: ManagerKind::Polygon {
                accept_broken: true,
            },
            relation_only: false,
        },
        Condition {
            matcher: Matcher::KeyEq("landuse", "reservoir"),
            layer: "water",
            manager: ManagerKind::Polygon {
                accept_broken: true,
            },
            relation_only: false,
        },
        Condition {
            matcher: Matcher::KeyEq("natural", "coastline"),
            layer: "coastline",
            manager: ManagerKind::Linestring,
            relation_only: false,
        },
        Condition {
            matcher: Matcher::AnyOf(&[
                Matcher::KeyEq("natural", "wood"),
                Matcher::KeyEq("landuse", "forest"),
            ]),
            layer: "forest",
            manager: ManagerKind::Forest,
            relation_only: false,
        },
        Condition {
            matcher: Matcher::AnyOf(&[
                Matcher::KeyIn("landuse", &["grass", "meadow", "village_green"]),
                Matcher::KeyIn("natural", &["grassland", "scrub", "heath"]),
            ]),
            layer: "vegetation",
            manager: ManagerKind::Vegetation,
            relation_only: false,
        },
        // Roads are classified into named layers by highway value
        // (§4.6); the layer id carries the value.
        Condition {
            matcher: Matcher::KeyPresent("highway"),
            layer: "road:{value:highway}",
            manager: ManagerKind::Linestring,
            relation_only: false,
        },
        Condition {
            matcher: Matcher::KeyPresent("railway"),
            layer: "railway:{value:railway}",
            manager: ManagerKind::Linestring,
            relation_only: false,
        },
    ]
}

fn substitute_layer(template: &str, tags: &Tags) -> String {
    // The only template form the table uses: "prefix:{value:key}".
    if let Some(open) = template.find("{value:")
        && let Some(close) = template[open..].find('}')
    {
        let key = &template[open + 7..open + close];
        let value = tags.get(key).cloned().unwrap_or_default();
        return format!(
            "{}{}{}",
            &template[..open],
            value,
            &template[open + close + 1..]
        );
    }
    template.to_string()
}

/// Dispatch one element by its tags (§4.6). `is_relation` gates the
/// relation-only conditions.
pub fn dispatch(tags: &Tags, is_relation: bool) -> Dispatch {
    // The tunnel invalidation is registered before the road classes
    // (§4.6): a tunnel=yes element carrying highway or railway is
    // invalidated before either class can claim it.
    if tags.get("tunnel").map(String::as_str) == Some("yes")
        && (tags.contains_key("highway") || tags.contains_key("railway"))
    {
        return Dispatch::Invalidated;
    }
    for condition in condition_table() {
        if condition.relation_only && !is_relation {
            continue;
        }
        if condition.matcher.matches(tags) {
            return Dispatch::Routed {
                layer: substitute_layer(condition.layer, tags),
                manager: condition.manager,
            };
        }
    }
    Dispatch::Unmatched
}
