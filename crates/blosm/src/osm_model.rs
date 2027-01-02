//! `osm-model` — OSM element records, way validity, the spherical
//! Transverse Mercator projection, and multipolygon ring stitching.
//!
//! Mechanisms of record: BLOSM-READ §4.2 (validity), §4.3
//! (projection), §4.5 (stitching). Pure functions of the record
//! stream; no host surface appears here.

use std::collections::BTreeMap;

/// Tag set of one element. Keys/values are OSM strings verbatim.
pub type Tags = BTreeMap<String, String>;

/// OSM element id (signed on the wire; ids in fixtures are positive).
pub type OsmId = i64;

/// A node record: `(lat, lon, tags)` (BLOSM-READ §4.2).
#[derive(Debug, Clone, PartialEq)]
pub struct NodeRec {
    pub id: OsmId,
    /// Latitude in degrees.
    pub lat: f64,
    /// Longitude in degrees.
    pub lon: f64,
    pub tags: Tags,
}

/// A way record: an ordered node-ref list plus tags.
#[derive(Debug, Clone, PartialEq)]
pub struct WayRec {
    pub id: OsmId,
    pub refs: Vec<OsmId>,
    pub tags: Tags,
}

/// One relation member: `(type, ref, role)` (BLOSM-READ §4.1).
#[derive(Debug, Clone, PartialEq)]
pub struct MemberRec {
    pub kind: MemberKind,
    pub ref_id: OsmId,
    pub role: String,
}

/// The kind of a relation member.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemberKind {
    Node,
    Way,
    Relation,
}

/// A relation record.
#[derive(Debug, Clone, PartialEq)]
pub struct RelationRec {
    pub id: OsmId,
    pub members: Vec<MemberRec>,
    pub tags: Tags,
}

impl RelationRec {
    /// The `type` tag, which dispatches relation handling (§4.2).
    pub fn relation_type(&self) -> Option<&str> {
        self.tags.get("type").map(String::as_str)
    }
}

/// Outcome of `WayRec::validate` (§4.2, exact rules).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WayValidity {
    /// The way is usable at all.
    pub valid: bool,
    /// First ref == last ref (before the duplicate is dropped).
    pub closed: bool,
    /// Effective node count: refs minus the dropped duplicate final
    /// ref for closed ways.
    pub n: usize,
}

impl WayRec {
    /// Validate against the node set present in the file (§4.2):
    ///
    /// - fewer than 2 refs ⇒ invalid;
    /// - closed (first == last) with total refs in {2, 3} ⇒ invalid;
    /// - closed ways drop the duplicate final ref (`n = refs - 1`);
    /// - any ref to a node not present ⇒ invalid (no partial geometry).
    pub fn validate(&self, node_present: impl Fn(OsmId) -> bool) -> WayValidity {
        let total = self.refs.len();
        if total < 2 {
            return WayValidity {
                valid: false,
                closed: false,
                n: total,
            };
        }
        let closed = self.refs[0] == self.refs[total - 1];
        if closed && (total == 2 || total == 3) {
            return WayValidity {
                valid: false,
                closed,
                n: total - 1,
            };
        }
        let n = if closed { total - 1 } else { total };
        let all_present = self.refs[..n].iter().all(|&id| node_present(id));
        WayValidity {
            valid: all_present,
            closed,
            n,
        }
    }

    /// The effective refs (duplicate final ref of a closed way dropped).
    pub fn effective_refs(&self) -> &[OsmId] {
        let total = self.refs.len();
        if total >= 2 && self.refs[0] == self.refs[total - 1] {
            &self.refs[..total - 1]
        } else {
            &self.refs
        }
    }
}

/// Spherical Transverse Mercator projection (§4.3): earth radius
/// 6,378,137 m, scale k = 1, centred on `(lat0, lon0)`. There is no
/// ellipsoid correction and no scale factor — coordinates are
/// spherical-TM metres, preserved bit-for-bit for parity.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TransverseMercator {
    /// Centre latitude in radians.
    pub lat0_rad: f64,
    /// Centre longitude in radians.
    pub lon0_rad: f64,
}

/// Earth radius of the projection, metres (§4.3).
pub const EARTH_RADIUS_M: f64 = 6_378_137.0;

impl TransverseMercator {
    pub fn new(centre_lat_deg: f64, centre_lon_deg: f64) -> TransverseMercator {
        TransverseMercator {
            lat0_rad: centre_lat_deg.to_radians(),
            lon0_rad: centre_lon_deg.to_radians(),
        }
    }

    /// Project `(lat_deg, lon_deg)` to `(x, y)` metres (§4.3 formula).
    pub fn project(&self, lat_deg: f64, lon_deg: f64) -> (f64, f64) {
        let lat = lat_deg.to_radians();
        let dlon = lon_deg.to_radians() - self.lon0_rad;
        let b = dlon.sin() * lat.cos();
        let x = 0.5 * EARTH_RADIUS_M * ((1.0 + b) / (1.0 - b)).ln();
        let y = EARTH_RADIUS_M * ((lat.tan() / dlon.cos()).atan() - self.lat0_rad);
        (x, y)
    }
}

/// One ring part inside a chain under construction: a way's refs in
/// effective order, with the direction it was taken in.
#[derive(Debug, Clone, PartialEq)]
struct Part {
    /// Node ids in the chain's current iteration order.
    nodes: Vec<OsmId>,
}

/// A stitched ring: ordered node ids plus the role recorded for it.
#[derive(Debug, Clone, PartialEq)]
pub struct Ring {
    pub nodes: Vec<OsmId>,
    pub role: String,
}

/// Result of multipolygon stitching (§4.5).
#[derive(Debug, Clone, PartialEq)]
pub struct StitchedMultipolygon {
    pub outer_rings: Vec<Ring>,
    pub inner_rings: Vec<Ring>,
    /// Chains that never closed, in node order (degradation input).
    pub open_chains: Vec<Vec<OsmId>>,
    /// No member carried role `outer` (§4.5: relation invalid).
    pub no_outer: bool,
}

impl StitchedMultipolygon {
    /// The relation is valid: an outer exists and every chain closed.
    pub fn is_valid(&self) -> bool {
        !self.no_outer && self.open_chains.is_empty() && !self.outer_rings.is_empty()
    }

    /// `polygon` for a single closed ring overall, else `multipolygon`
    /// (§4.5).
    pub fn geometry_kind(&self) -> &'static str {
        if self.outer_rings.len() + self.inner_rings.len() == 1 {
            "polygon"
        } else {
            "multipolygon"
        }
    }

    pub fn has_inner(&self) -> bool {
        !self.inner_rings.is_empty()
    }
}

/// A chain of parts being stitched, keyed in the chain map by both
/// endpoint node ids (§4.5).
#[derive(Debug, Clone)]
struct Chain {
    parts: Vec<Part>,
}

impl Chain {
    fn start(&self) -> OsmId {
        self.parts[0].nodes[0]
    }

    fn end(&self) -> OsmId {
        let last = &self.parts[self.parts.len() - 1];
        last.nodes[last.nodes.len() - 1]
    }

    fn node_count(&self) -> usize {
        // Shared endpoints are stored once per part end; the stitched
        // sequence drops the duplicate joint nodes.
        self.parts.iter().map(|p| p.nodes.len()).sum::<usize>() - (self.parts.len() - 1)
    }

    fn sequence(&self) -> Vec<OsmId> {
        let mut out = Vec::with_capacity(self.node_count());
        for (i, part) in self.parts.iter().enumerate() {
            if i == 0 {
                out.extend_from_slice(&part.nodes);
            } else {
                out.extend_from_slice(&part.nodes[1..]);
            }
        }
        out
    }
}

/// Stitch a multipolygon relation's member ways into rings (§4.5).
///
/// `ways` resolves a way id to its record; missing or invalid ways
/// are silently skipped, exactly as coded in the original. Members
/// are processed in member order. Events: closed way taken as-is;
/// new chain registered under both endpoints; extend at a shared
/// endpoint; close when a way joins a chain's two ends (only if
/// `parts > 1` or `n_first + n_closing > 4`); connect merges two
/// chains, the one with more parts absorbing the other.
pub fn stitch_multipolygon(
    relation: &RelationRec,
    ways: impl Fn(OsmId) -> Option<WayRec>,
    node_present: impl Fn(OsmId) -> bool,
) -> StitchedMultipolygon {
    let mut result = StitchedMultipolygon {
        outer_rings: Vec::new(),
        inner_rings: Vec::new(),
        open_chains: Vec::new(),
        no_outer: !relation
            .members
            .iter()
            .any(|m| m.kind == MemberKind::Way && m.role == "outer"),
    };

    // Chain map: endpoint node id -> chain index. Each open chain is
    // registered under both of its endpoint ids.
    let mut chains: Vec<Option<Chain>> = Vec::new();
    let mut by_endpoint: std::collections::HashMap<OsmId, usize> = std::collections::HashMap::new();

    fn register(
        by_endpoint: &mut std::collections::HashMap<OsmId, usize>,
        chain: &Chain,
        idx: usize,
    ) {
        by_endpoint.insert(chain.start(), idx);
        by_endpoint.insert(chain.end(), idx);
    }

    fn unregister(by_endpoint: &mut std::collections::HashMap<OsmId, usize>, chain: &Chain) {
        by_endpoint.remove(&chain.start());
        by_endpoint.remove(&chain.end());
    }

    for member in &relation.members {
        if member.kind != MemberKind::Way {
            continue;
        }
        let Some(way) = ways(member.ref_id) else {
            continue; // missing member ways are silently skipped (§4.5)
        };
        let validity = way.validate(&node_present);
        if !validity.valid {
            continue; // invalid member ways are silently skipped (§4.5)
        }
        let refs: Vec<OsmId> = way.effective_refs().to_vec();
        assert!(refs.len() >= 2, "validated way has at least 2 refs");

        if validity.closed {
            // Event 1: a closed way is taken as a ring as-is.
            let ring = Ring {
                nodes: refs,
                role: member.role.clone(),
            };
            if member.role == "inner" {
                result.inner_rings.push(ring);
            } else {
                result.outer_rings.push(ring);
            }
            continue;
        }

        let first = refs[0];
        let last = refs[refs.len() - 1];
        let at_first = by_endpoint.get(&first).copied();
        let at_last = by_endpoint.get(&last).copied();

        match (at_first, at_last) {
            (Some(a), Some(b)) if a == b => {
                // Event 4: the way joins this chain's two ends.
                let chain = chains[a].take().expect("chain registered");
                unregister(&mut by_endpoint, &chain);
                let n_first = chain.parts[0].nodes.len();
                let n_closing = refs.len();
                if chain.parts.len() > 1 || (n_first + n_closing) > 4 {
                    let mut nodes = chain.sequence();
                    // Orient the closing way from chain end to chain start.
                    let oriented = if nodes[nodes.len() - 1] == first {
                        refs.clone()
                    } else {
                        refs.iter().rev().copied().collect()
                    };
                    nodes.extend_from_slice(&oriented[1..]);
                    let ring = Ring {
                        nodes,
                        role: member.role.clone(),
                    };
                    if member.role == "inner" {
                        result.inner_rings.push(ring);
                    } else {
                        result.outer_rings.push(ring);
                    }
                } else {
                    // Too few nodes: the chain stays open (§4.5 event 4).
                    result.open_chains.push(chain.sequence());
                }
            }
            (Some(a), Some(b)) => {
                // Event 5: the way bridges two chains; the chain with
                // more parts absorbs the other.
                let chain_a = chains[a].take().expect("chain registered");
                let chain_b = chains[b].take().expect("chain registered");
                unregister(&mut by_endpoint, &chain_a);
                unregister(&mut by_endpoint, &chain_b);
                let (big, small, big_idx) = if chain_a.parts.len() >= chain_b.parts.len() {
                    (chain_a, chain_b, a)
                } else {
                    (chain_b, chain_a, b)
                };
                let merged = connect_chains(big, small, Part { nodes: refs });
                register(&mut by_endpoint, &merged, big_idx);
                chains[big_idx] = Some(merged);
            }
            (Some(a), None) => {
                // Event 3: extend the chain at the shared endpoint.
                let mut chain = chains[a].take().expect("chain registered");
                unregister(&mut by_endpoint, &chain);
                extend_chain(&mut chain, Part { nodes: refs });
                register(&mut by_endpoint, &chain, a);
                chains[a] = Some(chain);
            }
            (None, Some(b)) => {
                let mut chain = chains[b].take().expect("chain registered");
                unregister(&mut by_endpoint, &chain);
                extend_chain(&mut chain, Part { nodes: refs });
                register(&mut by_endpoint, &chain, b);
                chains[b] = Some(chain);
            }
            (None, None) => {
                // Event 2: a new chain, registered under both endpoints.
                let chain = Chain {
                    parts: vec![Part { nodes: refs }],
                };
                let idx = chains.len();
                register(&mut by_endpoint, &chain, idx);
                chains.push(Some(chain));
            }
        }
    }

    for chain in chains.into_iter().flatten() {
        result.open_chains.push(chain.sequence());
    }
    result
}

/// Extend `chain` by `part` at whichever end shares an endpoint,
/// reversing the part when it arrives backwards (§4.5 event 3).
fn extend_chain(chain: &mut Chain, part: Part) {
    let start = chain.start();
    let end = chain.end();
    let p_first = part.nodes[0];
    let p_last = part.nodes[part.nodes.len() - 1];
    if p_first == end {
        chain.parts.push(part);
    } else if p_last == end {
        let mut nodes = part.nodes;
        nodes.reverse();
        chain.parts.push(Part { nodes });
    } else if p_last == start {
        chain.parts.insert(0, part);
    } else if p_first == start {
        let mut nodes = part.nodes;
        nodes.reverse();
        chain.parts.insert(0, Part { nodes });
    } else {
        panic!("extend_chain: part shares no endpoint with the chain");
    }
}

/// Merge two chains via a bridging part (§4.5 event 5): orient the
/// bridge from `big`'s free end into `small`, flipping `small`'s
/// parts as needed, and append.
fn connect_chains(big: Chain, small: Chain, bridge: Part) -> Chain {
    let mut big = big;
    // Orient the bridge so it starts at big's end.
    let bridge = if bridge.nodes[0] == big.end() {
        bridge
    } else {
        let mut nodes = bridge.nodes;
        nodes.reverse();
        Part { nodes }
    };
    let join = bridge.nodes[bridge.nodes.len() - 1];
    // Append small, flipped if its start is not the join point.
    let mut small_parts = small.parts;
    if small_parts[0].nodes[0] != join {
        small_parts.reverse();
        for part in &mut small_parts {
            part.nodes.reverse();
        }
    }
    assert!(
        small_parts[0].nodes[0] == join,
        "connect_chains: small chain does not meet the bridge"
    );
    big.parts.push(bridge);
    big.parts.extend(small_parts);
    big
}
