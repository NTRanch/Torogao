//! `osm-select` — bounds selection (BLOSM-READ §4.4).
//!
//! The Python stages records through a temporary SQLite database;
//! the port uses an in-memory store — the *selection semantics* are
//! the contract, not the staging technology (§7.1). Semantics:
//! segment-intersection hits, filled-area parity containment from
//! the bounds' south-west corner, relation closure with needed
//! marking, transitive parent pull-in, merge-mode snapshot conflict
//! rules, and deterministic emission in numeric id order.

use std::collections::{BTreeMap, BTreeSet};

use crate::osm_model::{MemberKind, NodeRec, OsmId, RelationRec, WayRec};
use crate::osm_record::Record;

/// A geographic bounds rectangle in degrees.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bounds {
    pub west: f64,
    pub south: f64,
    pub east: f64,
    pub north: f64,
}

/// A typed selection failure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SelectError {
    /// Bounds with west >= east are rejected up front (§4.4): the
    /// selection must be split.
    AntimeridianOrInverted,
    /// Merge mode: same id, different content, and neither copy is
    /// strictly newer (§4.4).
    SnapshotConflict { kind: &'static str, id: OsmId },
}

impl std::fmt::Display for SelectError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SelectError::AntimeridianOrInverted => write!(
                f,
                "osm-select: bounds west >= east; split the selection at the antimeridian"
            ),
            SelectError::SnapshotConflict { kind, id } => {
                write!(f, "osm-select: snapshot conflict on {kind} {id}")
            }
        }
    }
}

impl std::error::Error for SelectError {}

/// Validate bounds up front (§4.4): west < east is required.
pub fn validate_bounds(bounds: &Bounds) -> Result<(), SelectError> {
    if bounds.west >= bounds.east || bounds.south >= bounds.north {
        return Err(SelectError::AntimeridianOrInverted);
    }
    Ok(())
}

/// Whether a closed way's tags mark it *filled* for the parity rule
/// (§4.4): `area=yes`, or a `building`, `building:part`, `landuse`,
/// `amenity` or `leisure` key, or `natural` in a fixed set, or
/// `waterway=riverbank`.
pub fn is_filled(way: &WayRec) -> bool {
    let tags = &way.tags;
    if tags.get("area").map(String::as_str) == Some("yes") {
        return true;
    }
    for key in ["building", "building:part", "landuse", "amenity", "leisure"] {
        if tags.contains_key(key) {
            return true;
        }
    }
    if let Some(natural) = tags.get("natural")
        && ["water", "wood", "scrub", "wetland", "grassland", "heath"].contains(&natural.as_str())
    {
        return true;
    }
    tags.get("waterway").map(String::as_str) == Some("riverbank")
}

/// Parametric interval clipping: does segment `p1 -> p2` intersect
/// the bounds rectangle (touching counts)?
pub fn segment_hits(p1: (f64, f64), p2: (f64, f64), bounds: &Bounds) -> bool {
    let (mut t_min, mut t_max) = (0.0f64, 1.0f64);
    let d = (p2.0 - p1.0, p2.1 - p1.1);
    // (normal, distance) for the four half-planes, Liang–Barsky form.
    let planes = [
        (-d.0, p1.0 - bounds.west),
        (d.0, bounds.east - p1.0),
        (-d.1, p1.1 - bounds.south),
        (d.1, bounds.north - p1.1),
    ];
    for (p, q) in planes {
        if p == 0.0 {
            if q < 0.0 {
                return false;
            }
        } else {
            let r = q / p;
            if p < 0.0 {
                if r > t_max {
                    return false;
                }
                if r > t_min {
                    t_min = r;
                }
            } else {
                if r < t_min {
                    return false;
                }
                if r < t_max {
                    t_max = r;
                }
            }
        }
    }
    true
}

/// Unwrap a longitude so it stays within 180 degrees of a reference
/// (antimeridian segment unwrapping, §4.4).
fn unwrap_lon(lon: f64, reference: f64) -> f64 {
    let mut out = lon;
    while out - reference > 180.0 {
        out -= 360.0;
    }
    while reference - out > 180.0 {
        out += 360.0;
    }
    out
}

/// Parity of the ring around the bounds' south-west corner (§4.4):
/// a ray cast east from `(west, south)`; odd crossings mean the
/// corner is inside the ring. Returns the crossing count's parity.
pub fn way_position_is_inside(
    way: &WayRec,
    nodes: &dyn Fn(OsmId) -> Option<NodeRec>,
    bounds: &Bounds,
) -> bool {
    let refs = way.effective_refs();
    let origin = (bounds.west, bounds.south);
    let mut crossings = 0usize;
    for pair in refs.windows(2) {
        let (Some(a), Some(b)) = (nodes(pair[0]), nodes(pair[1])) else {
            return false;
        };
        let a_lon = unwrap_lon(a.lon, origin.0);
        let b_lon = unwrap_lon(b.lon, a_lon);
        let (x1, y1) = (a_lon, a.lat);
        let (x2, y2) = (b_lon, b.lat);
        // Ray eastward at y = origin.1: count edges straddling it
        // whose intersection x is east of the origin.
        if (y1 > origin.1) != (y2 > origin.1) {
            let x_intersect = x1 + (origin.1 - y1) * (x2 - x1) / (y2 - y1);
            if x_intersect > origin.0 {
                crossings += 1;
            }
        }
    }
    crossings % 2 == 1
}

/// The staged element store with merge-mode conflict rules (§4.4).
#[derive(Debug, Default)]
pub struct Store {
    nodes: BTreeMap<OsmId, (NodeRec, Option<i64>)>,
    ways: BTreeMap<OsmId, (WayRec, Option<i64>)>,
    relations: BTreeMap<OsmId, (RelationRec, Option<i64>)>,
    merge_mode: bool,
}

impl Store {
    pub fn new(merge_mode: bool) -> Store {
        Store {
            nodes: BTreeMap::new(),
            ways: BTreeMap::new(),
            relations: BTreeMap::new(),
            merge_mode,
        }
    }

    /// Stage one file's records under its snapshot timestamp.
    pub fn add_file(
        &mut self,
        records: &[Record],
        timestamp: Option<i64>,
    ) -> Result<(), SelectError> {
        for record in records {
            match record {
                Record::Node(node) => {
                    insert_into(
                        &mut self.nodes,
                        node.id,
                        node.clone(),
                        timestamp,
                        "node",
                        self.merge_mode,
                    )?;
                }
                Record::Way(way) => {
                    insert_into(
                        &mut self.ways,
                        way.id,
                        way.clone(),
                        timestamp,
                        "way",
                        self.merge_mode,
                    )?;
                }
                Record::Relation(relation) => {
                    insert_into(
                        &mut self.relations,
                        relation.id,
                        relation.clone(),
                        timestamp,
                        "relation",
                        self.merge_mode,
                    )?;
                }
                Record::Bounds { .. } => {}
            }
        }
        Ok(())
    }

    pub fn node(&self, id: OsmId) -> Option<&NodeRec> {
        self.nodes.get(&id).map(|(n, _)| n)
    }

    pub fn way(&self, id: OsmId) -> Option<&WayRec> {
        self.ways.get(&id).map(|(w, _)| w)
    }

    pub fn relation(&self, id: OsmId) -> Option<&RelationRec> {
        self.relations.get(&id).map(|(r, _)| r)
    }

    /// Run bounds selection (§4.4). Returns the selection sets.
    pub fn select(&self, bounds: &Bounds) -> Result<Selection, SelectError> {
        validate_bounds(bounds)?;
        let node_lookup = |id: OsmId| self.node(id).cloned();
        let mut selected_ways: BTreeSet<OsmId> = BTreeSet::new();
        let mut selected_relations: BTreeSet<OsmId> = BTreeSet::new();

        for (id, (way, _)) in &self.ways {
            if self.way_hit(way, bounds, &node_lookup) {
                selected_ways.insert(*id);
            }
        }
        for (id, (relation, _)) in &self.relations {
            if self.relation_hit(relation, bounds, &node_lookup, &selected_ways) {
                selected_relations.insert(*id);
            }
        }
        // Parent relations of selected relations are pulled in
        // transitively (§4.4).
        loop {
            let mut grew = false;
            for (id, (relation, _)) in &self.relations {
                if selected_relations.contains(id) {
                    continue;
                }
                let pulls = relation.members.iter().any(|m| {
                    m.kind == crate::osm_model::MemberKind::Relation
                        && selected_relations.contains(&m.ref_id)
                });
                if pulls {
                    selected_relations.insert(*id);
                    grew = true;
                }
            }
            if !grew {
                break;
            }
        }

        // Needed: all member geometry of selected relations, plus
        // the nodes of selected ways (§4.4).
        let mut needed_ways: BTreeSet<OsmId> = BTreeSet::new();
        let mut needed_nodes: BTreeSet<OsmId> = BTreeSet::new();
        let mut relation_stack: Vec<OsmId> = selected_relations.iter().copied().collect();
        let mut visited_relations: BTreeSet<OsmId> = BTreeSet::new();
        while let Some(rel_id) = relation_stack.pop() {
            if !visited_relations.insert(rel_id) {
                continue;
            }
            if let Some(relation) = self.relation(rel_id) {
                for member in &relation.members {
                    match member.kind {
                        MemberKind::Way => {
                            needed_ways.insert(member.ref_id);
                        }
                        MemberKind::Relation => relation_stack.push(member.ref_id),
                        MemberKind::Node => {
                            needed_nodes.insert(member.ref_id);
                        }
                    }
                }
            }
        }
        for way_id in needed_ways.iter().chain(selected_ways.iter()) {
            if let Some(way) = self.way(*way_id) {
                for &ref_id in way.effective_refs() {
                    needed_nodes.insert(ref_id);
                }
            }
        }
        let selected_nodes: BTreeSet<OsmId> = self
            .nodes
            .keys()
            .filter(|id| {
                let node = &self.nodes[id].0;
                node.lon >= bounds.west
                    && node.lon <= bounds.east
                    && node.lat >= bounds.south
                    && node.lat <= bounds.north
            })
            .copied()
            .collect();

        Ok(Selection {
            selected_nodes,
            selected_ways,
            selected_relations,
            needed_nodes,
            needed_ways,
        })
    }

    fn way_hit(
        &self,
        way: &WayRec,
        bounds: &Bounds,
        node_lookup: &dyn Fn(OsmId) -> Option<NodeRec>,
    ) -> bool {
        let refs = way.effective_refs();
        let mut points: Vec<(f64, f64)> = Vec::with_capacity(refs.len());
        for &ref_id in refs {
            match node_lookup(ref_id) {
                Some(node) => points.push((node.lon, node.lat)),
                None => return false,
            }
        }
        for pair in points.windows(2) {
            if segment_hits(pair[0], pair[1], bounds) {
                return true;
            }
        }
        let validity = way.validate(|id| node_lookup(id).is_some());
        if validity.valid && validity.closed && is_filled(way) {
            return way_position_is_inside(way, node_lookup, bounds);
        }
        false
    }

    fn relation_hit(
        &self,
        relation: &RelationRec,
        bounds: &Bounds,
        node_lookup: &dyn Fn(OsmId) -> Option<NodeRec>,
        selected_ways: &BTreeSet<OsmId>,
    ) -> bool {
        let mut any_hit = false;
        let mut any_missing = false;
        let mut parity_xor = false;
        let mut endpoint_counts: BTreeMap<OsmId, usize> = BTreeMap::new();
        for member in &relation.members {
            if member.kind != MemberKind::Way {
                continue;
            }
            match self.way(member.ref_id) {
                Some(way) => {
                    if selected_ways.contains(&member.ref_id) {
                        any_hit = true;
                    }
                    let validity = way.validate(|id| node_lookup(id).is_some());
                    if validity.valid && validity.closed {
                        if way_position_is_inside(way, node_lookup, bounds) {
                            parity_xor = !parity_xor;
                        }
                    } else if validity.valid {
                        let refs = way.effective_refs();
                        *endpoint_counts.entry(refs[0]).or_insert(0) += 1;
                        *endpoint_counts.entry(refs[refs.len() - 1]).or_insert(0) += 1;
                    }
                }
                None => any_missing = true,
            }
        }
        if any_hit {
            return true;
        }
        // Parity path (§4.4): XOR of member parities odd, all ring
        // endpoints cancelling, and no member missing.
        let endpoints_cancel = endpoint_counts.values().all(|&count| count % 2 == 0);
        parity_xor && endpoints_cancel && !any_missing
    }

    /// Emit the staged elements in deterministic order — nodes, then
    /// ways, then relations, each in numeric id order (§4.4) — each
    /// carrying its `selected` flag under `selection`.
    pub fn emit(&self, selection: &Selection) -> Vec<(Record, bool)> {
        let mut out = Vec::new();
        for (id, (node, _)) in &self.nodes {
            out.push((
                Record::Node(node.clone()),
                selection.selected_nodes.contains(id),
            ));
        }
        for (id, (way, _)) in &self.ways {
            out.push((
                Record::Way(way.clone()),
                selection.selected_ways.contains(id),
            ));
        }
        for (id, (relation, _)) in &self.relations {
            out.push((
                Record::Relation(relation.clone()),
                selection.selected_relations.contains(id),
            ));
        }
        out
    }
}

fn insert_into<T: PartialEq>(
    map: &mut BTreeMap<OsmId, (T, Option<i64>)>,
    id: OsmId,
    value: T,
    timestamp: Option<i64>,
    kind: &'static str,
    merge_mode: bool,
) -> Result<(), SelectError> {
    if let Some((existing, existing_ts)) = map.get(&id) {
        if *existing == value {
            return Ok(());
        }
        if merge_mode {
            // Different content: a strictly newer snapshot wins
            // silently; anything else is an error (§4.4).
            match (*existing_ts, timestamp) {
                (Some(old), Some(new)) if new > old => {
                    map.insert(id, (value, timestamp));
                    return Ok(());
                }
                (Some(old), Some(new)) if new < old => {
                    return Ok(());
                }
                _ => return Err(SelectError::SnapshotConflict { kind, id }),
            }
        }
        // Outside merge mode, the later file's copy replaces.
        map.insert(id, (value, timestamp));
        return Ok(());
    }
    map.insert(id, (value, timestamp));
    Ok(())
}

/// The outcome of a bounds selection (§4.4).
#[derive(Debug, Clone, PartialEq)]
pub struct Selection {
    pub selected_nodes: BTreeSet<OsmId>,
    pub selected_ways: BTreeSet<OsmId>,
    pub selected_relations: BTreeSet<OsmId>,
    /// Geometry pulled in as relation members or way refs.
    pub needed_nodes: BTreeSet<OsmId>,
    pub needed_ways: BTreeSet<OsmId>,
}
