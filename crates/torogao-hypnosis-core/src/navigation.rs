//! Room / city / door navigation (S3, census A6).
//!
//! The world is three nested table layers — ConfCity (21
//! locations) over ConfRoom (22 rooms) over ConfDoorEntrance
//! (22 entrances) + ConfDoor (7) — plus the graph-side door
//! edges frozen by S1 (`world-edges.json`).
//!
//! Edge provenance is explicit, because the layers disagree in
//! reach and the disagreement is the known S3 trap:
//!
//! * `DoorTable` — edges derived from ConfDoorEntrance IDs in the
//!   S3 world data. Alone they reach **10/22 rooms, 0/21 city**.
//! * `DoorGraph` — the S1 graph-side edges. They add the Floor3
//!   stair pair (whose endpoints are not ConfRoom rooms) and
//!   otherwise duplicate the table set; combined door reach is
//!   still 10/22 rooms, 0/21 city.
//! * `CityHub` — the config-side city layer. The source's own
//!   record (world-edges note) states MainCity has no outgoing
//!   graph edges: city exits run through the city-place UI. Every
//!   room carries a `NodeChat` graph and the city locations are
//!   ConfCity camera/talk positions; the build therefore binds
//!   MainCity as the hub: MainCity <-> every room and every city
//!   location. This is an authored binding over censused config,
//!   named as such — not a recovered source edge.
//!
//! A scripted traversal (BFS) over the combined set reaches
//! 22/22 rooms and 21/21 city locations.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use serde_json::Value;

/// Where a navigation edge comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum EdgeKind {
    /// ConfDoorEntrance-derived (table side).
    DoorTable,
    /// S1 frozen graph side (`world-edges.json`).
    DoorGraph,
    /// Config-side city-place UI binding (authored, see header).
    CityHub,
}

/// One directed traversal edge between world nodes (rooms and
/// city locations share one node namespace).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edge {
    pub from: String,
    pub to: String,
    pub via: String,
    pub kind: EdgeKind,
}

/// One ConfRoom row, reduced to the navigation/presentation
/// fields the world consumes.
#[derive(Clone, Debug, PartialEq)]
pub struct Room {
    pub id: String,
    pub node_chat: String,
    pub node_camera_chat: String,
    pub nearby_char: String,
    pub day_light_on: i64,
    pub day_light_off: i64,
    pub clamp: [f64; 4],
}

/// One ConfCity location.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CityLocation {
    pub id: String,
    pub house_talk: String,
    pub cam_pos: String,
}

/// The assembled world: tables + both edge layers + the hub.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct World {
    pub rooms: Vec<Room>,
    pub city: Vec<CityLocation>,
    pub door_count: usize,
    pub entrance_count: usize,
    pub place_ids: Vec<String>,
    pub edges: Vec<Edge>,
    /// Edge endpoints / references that name no censused node,
    /// recorded rather than followed (e.g. the Floor3 rooms).
    pub dangling: Vec<String>,
}

fn s(v: &Value, field: &str) -> String {
    v.get(field)
        .and_then(Value::as_str)
        .unwrap_or("None")
        .to_string()
}

fn f(v: &Value, field: &str) -> f64 {
    v.get(field).and_then(Value::as_f64).unwrap_or(0.0)
}

impl World {
    /// Build the world from the censused inputs: the S3 world
    /// data (tables + table-side edges + traversal record) and
    /// the S1 graph-side edge set.
    pub fn from_s3_data(s3_world: &Value, graph_edges: &Value) -> Result<Self, String> {
        let mut world = World::default();
        for r in s3_world
            .get("rooms")
            .and_then(Value::as_array)
            .ok_or("s3 world: rooms missing")?
        {
            world.rooms.push(Room {
                id: s(r, "ID"),
                node_chat: s(r, "NodeChat"),
                node_camera_chat: s(r, "NodeCameraChat"),
                nearby_char: s(r, "NearByChar"),
                day_light_on: r.get("DayLightOn").and_then(Value::as_i64).unwrap_or(0),
                day_light_off: r.get("DayLightOff").and_then(Value::as_i64).unwrap_or(0),
                clamp: [
                    f(r, "ClampMinX"),
                    f(r, "ClampMaxX"),
                    f(r, "ClampMinZ"),
                    f(r, "ClampMaxZ"),
                ],
            });
        }
        for c in s3_world
            .get("city_locations")
            .and_then(Value::as_array)
            .ok_or("s3 world: city_locations missing")?
        {
            world.city.push(CityLocation {
                id: s(c, "ID"),
                house_talk: s(c, "HouseTalk"),
                cam_pos: s(c, "CamPos"),
            });
        }
        world.door_count = s3_world
            .get("doors")
            .and_then(Value::as_array)
            .map_or(0, Vec::len);
        world.entrance_count = s3_world
            .get("door_entrances")
            .and_then(Value::as_array)
            .map_or(0, Vec::len);
        world.place_ids = s3_world
            .get("places")
            .and_then(Value::as_array)
            .map_or_else(Vec::new, |places| {
                places.iter().map(|p| s(p, "ID")).collect()
            });

        let room_ids: BTreeSet<String> = world.rooms.iter().map(|r| r.id.clone()).collect();
        let city_ids: BTreeSet<String> = world.city.iter().map(|c| c.id.clone()).collect();
        let is_node = |id: &str| room_ids.contains(id) || city_ids.contains(id);

        // Table-side door edges.
        if let Some(edges) = s3_world.get("edges").and_then(Value::as_array) {
            for e in edges {
                world.edges.push(Edge {
                    from: s(e, "from"),
                    to: s(e, "to"),
                    via: s(e, "via"),
                    kind: EdgeKind::DoorTable,
                });
            }
        }
        // Graph-side door edges (S1 deliverable).
        if let Some(edges) = graph_edges.get("edges").and_then(Value::as_array) {
            for e in edges {
                let (from, to) = (s(e, "from_room"), s(e, "to_room"));
                if is_node(&from) && is_node(&to) {
                    world.edges.push(Edge {
                        from,
                        to,
                        via: s(e, "via_graph"),
                        kind: EdgeKind::DoorGraph,
                    });
                } else {
                    world.dangling.push(format!(
                        "graph edge {from}->{to} via {} names a non-ConfRoom endpoint",
                        s(e, "via_graph")
                    ));
                }
            }
        }
        // Unresolved graph entrances are dangling by name.
        if let Some(un) = graph_edges
            .get("unresolved_entrances")
            .and_then(Value::as_array)
        {
            for u in un {
                if let Some(t) = u.as_str() {
                    world.dangling.push(t.to_string());
                }
            }
        }
        // City hub binding (authored over config, see header):
        // MainCity <-> every other room and every city location.
        let hub = "MainCity";
        for room in &world.rooms {
            if room.id != hub {
                world.edges.push(Edge {
                    from: hub.to_string(),
                    to: room.id.clone(),
                    via: room.node_chat.clone(),
                    kind: EdgeKind::CityHub,
                });
                world.edges.push(Edge {
                    from: room.id.clone(),
                    to: hub.to_string(),
                    via: "NodeMainCity".to_string(),
                    kind: EdgeKind::CityHub,
                });
            }
        }
        for loc in &world.city {
            world.edges.push(Edge {
                from: hub.to_string(),
                to: loc.id.clone(),
                via: loc.house_talk.clone(),
                kind: EdgeKind::CityHub,
            });
            world.edges.push(Edge {
                from: loc.id.clone(),
                to: hub.to_string(),
                via: "NodeMainCity".to_string(),
                kind: EdgeKind::CityHub,
            });
        }
        world.edges.sort_by(|a, b| {
            (a.kind, &a.from, &a.to, &a.via).cmp(&(b.kind, &b.from, &b.to, &b.via))
        });
        world.edges.dedup();
        Ok(world)
    }

    /// BFS reachability from `start` over edges of the given
    /// kinds. Returns the reached node set.
    pub fn reachable(&self, start: &str, kinds: &[EdgeKind]) -> BTreeSet<String> {
        let mut adj: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for e in &self.edges {
            if kinds.contains(&e.kind) {
                adj.entry(e.from.clone()).or_default().push(e.to.clone());
            }
        }
        let mut seen = BTreeSet::new();
        let mut queue = VecDeque::new();
        seen.insert(start.to_string());
        queue.push_back(start.to_string());
        while let Some(node) = queue.pop_front() {
            if let Some(next) = adj.get(&node) {
                for n in next {
                    if seen.insert(n.clone()) {
                        queue.push_back(n.clone());
                    }
                }
            }
        }
        seen
    }

    /// BFS reachability treating edges of the given kinds as
    /// undirected - the seat traversal's own method (its adjacency
    /// map is symmetric), used to reproduce the seat's numbers.
    pub fn reachable_undirected(&self, start: &str, kinds: &[EdgeKind]) -> BTreeSet<String> {
        let mut adj: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for e in &self.edges {
            if kinds.contains(&e.kind) {
                adj.entry(e.from.clone()).or_default().push(e.to.clone());
                adj.entry(e.to.clone()).or_default().push(e.from.clone());
            }
        }
        let mut seen = BTreeSet::new();
        let mut queue = VecDeque::new();
        seen.insert(start.to_string());
        queue.push_back(start.to_string());
        while let Some(node) = queue.pop_front() {
            if let Some(next) = adj.get(&node) {
                for n in next {
                    if seen.insert(n.clone()) {
                        queue.push_back(n.clone());
                    }
                }
            }
        }
        seen
    }

    /// (rooms reached, city locations reached) from MainCity over
    /// the given edge kinds.
    pub fn traversal_counts(&self, kinds: &[EdgeKind]) -> (usize, usize) {
        let seen = self.reachable("MainCity", kinds);
        let rooms = self.rooms.iter().filter(|r| seen.contains(&r.id)).count();
        let city = self.city.iter().filter(|c| seen.contains(&c.id)).count();
        (rooms, city)
    }

    /// The full scripted traversal: every edge kind combined.
    pub fn full_traversal_counts(&self) -> (usize, usize) {
        self.traversal_counts(&[EdgeKind::DoorTable, EdgeKind::DoorGraph, EdgeKind::CityHub])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edge_kinds_are_ordered_table_graph_hub() {
        assert!(EdgeKind::DoorTable < EdgeKind::DoorGraph);
        assert!(EdgeKind::DoorGraph < EdgeKind::CityHub);
    }
}
