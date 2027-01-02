//! The import pipeline: record stream → dispatch → geometry facts
//! → env-set pieces. This is where the pure modules compose into
//! the estate-native capability (level-construction input). Host
//! concerns (file acquisition, downloads) stay outside; the
//! pipeline is a pure function of the record stream plus options.

use std::collections::BTreeMap;

use crate::math::V3;
use crate::osm_dispatch::{Dispatch, ManagerKind, dispatch};
use crate::osm_geometry::{HeightDefaults, build_building};
use crate::osm_model::{
    NodeRec, OsmId, RelationRec, TransverseMercator, WayRec, stitch_multipolygon,
};
use crate::osm_record::Record;
use crate::osm_select::{Bounds, SelectError, Store};
use crate::set_package::{
    AnchorPoint, EnvSetPackage, GeometrySink, IndexedMesh, PackageSink, SetPiece,
};

/// Import options. Defaults are explicit inputs, never hidden
/// randomness (§4.8's draws arrive through `height_defaults`).
#[derive(Debug, Clone)]
pub struct ImportOptions {
    pub env_id: String,
    /// Projection centre `(lat, lon)`; default: the file's bounds
    /// centre, else the node extent centre (§4.3).
    pub centre: Option<(f64, f64)>,
    /// Bounds selection (§4.4); default: everything dispatches.
    pub bounds: Option<Bounds>,
    pub height_defaults: HeightDefaults,
}

impl Default for ImportOptions {
    fn default() -> Self {
        ImportOptions {
            env_id: "env-set".to_string(),
            centre: None,
            bounds: None,
            height_defaults: HeightDefaults {
                level_height: 3.0,
                levels: None,
            },
        }
    }
}

/// A typed pipeline failure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PipelineError {
    Select(SelectError),
    NoGeometry,
}

impl std::fmt::Display for PipelineError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PipelineError::Select(e) => write!(f, "pipeline: {e}"),
            PipelineError::NoGeometry => write!(f, "pipeline: no nodes to project"),
        }
    }
}

impl std::error::Error for PipelineError {}

/// The pipeline result: the package plus warnings (elements the
/// original drops silently are named here — the estate shape keeps
/// the facts visible).
#[derive(Debug)]
pub struct ImportOutcome {
    pub package: EnvSetPackage,
    pub warnings: Vec<String>,
}

/// Run the import over a record stream.
pub fn build_package(
    records: &[Record],
    options: &ImportOptions,
) -> Result<ImportOutcome, PipelineError> {
    let mut store = Store::new(false);
    store
        .add_file(records, None)
        .map_err(PipelineError::Select)?;

    // Selection (or "everything selected" when no bounds are set).
    let (selected_ways, selected_relations) = match &options.bounds {
        Some(bounds) => {
            let selection = store.select(bounds).map_err(PipelineError::Select)?;
            (selection.selected_ways, selection.selected_relations)
        }
        None => (
            records
                .iter()
                .filter_map(|r| match r {
                    Record::Way(w) => Some(w.id),
                    _ => None,
                })
                .collect(),
            records
                .iter()
                .filter_map(|r| match r {
                    Record::Relation(r) => Some(r.id),
                    _ => None,
                })
                .collect(),
        ),
    };

    // Projection centre (§4.3): explicit, else the bounds record's
    // centre, else the node extent centre.
    let centre = options.centre.or_else(|| {
        records.iter().find_map(|r| match r {
            Record::Bounds {
                min_lon,
                min_lat,
                max_lon,
                max_lat,
            } => Some(((min_lat + max_lat) / 2.0, (min_lon + max_lon) / 2.0)),
            _ => None,
        })
    });
    let nodes: BTreeMap<OsmId, &NodeRec> = records
        .iter()
        .filter_map(|r| match r {
            Record::Node(n) => Some((n.id, n)),
            _ => None,
        })
        .collect();
    if nodes.is_empty() {
        return Err(PipelineError::NoGeometry);
    }
    let centre = centre.unwrap_or_else(|| {
        let (mut min_lat, mut max_lat) = (f64::INFINITY, f64::NEG_INFINITY);
        let (mut min_lon, mut max_lon) = (f64::INFINITY, f64::NEG_INFINITY);
        for node in nodes.values() {
            min_lat = min_lat.min(node.lat);
            max_lat = max_lat.max(node.lat);
            min_lon = min_lon.min(node.lon);
            max_lon = max_lon.max(node.lon);
        }
        ((min_lat + max_lat) / 2.0, (min_lon + max_lon) / 2.0)
    });
    let projection = TransverseMercator::new(centre.0, centre.1);
    let project_node = |id: OsmId| -> Option<(f64, f64)> {
        nodes.get(&id).map(|n| projection.project(n.lat, n.lon))
    };

    let mut sink = PackageSink::new(options.env_id.clone());
    let mut warnings = Vec::new();

    // Ways, in id order (the store's maps are id-ordered; iterate
    // the record stream's ways sorted by id for determinism).
    let mut ways: Vec<&WayRec> = records
        .iter()
        .filter_map(|r| match r {
            Record::Way(w) => Some(w),
            _ => None,
        })
        .collect();
    ways.sort_by_key(|w| w.id);
    for way in ways {
        if !selected_ways.contains(&way.id) {
            continue;
        }
        let validity = way.validate(|id| nodes.contains_key(&id));
        if !validity.valid {
            continue;
        }
        match dispatch(&way.tags, false) {
            Dispatch::Routed {
                layer,
                manager: ManagerKind::Building,
            }
            | Dispatch::Routed {
                layer,
                manager: ManagerKind::BuildingPart,
            } => {
                if !validity.closed {
                    continue;
                }
                let footprint: Vec<(f64, f64)> = way
                    .effective_refs()
                    .iter()
                    .filter_map(|&id| project_node(id))
                    .collect();
                match build_building(&footprint, &way.tags, false, &options.height_defaults) {
                    Ok(solid) => {
                        let piece =
                            building_piece(format!("building/{}", way.id), layer, &solid, way);
                        sink.emit_piece(piece).expect("unique piece name");
                    }
                    Err(why) => warnings.push(format!("way {}: {why}", way.id)),
                }
            }
            Dispatch::Routed {
                layer,
                manager: ManagerKind::Polygon { .. } | ManagerKind::Forest | ManagerKind::Vegetation,
            } => {
                if !validity.closed {
                    continue;
                }
                let ring: Vec<(f64, f64)> = way
                    .effective_refs()
                    .iter()
                    .filter_map(|&id| project_node(id))
                    .collect();
                sink.emit_piece(ring_piece(
                    format!("{layer}/{}", way.id),
                    layer,
                    vec![ring],
                    &way.tags,
                ))
                .expect("unique piece name");
            }
            Dispatch::Routed {
                layer,
                manager: ManagerKind::Linestring,
            } => {
                let points: Vec<(f64, f64)> = way
                    .effective_refs()
                    .iter()
                    .filter_map(|&id| project_node(id))
                    .collect();
                sink.emit_piece(linestring_piece(
                    format!("{layer}/{}", way.id),
                    layer,
                    &points,
                    &way.tags,
                ))
                .expect("unique piece name");
            }
            Dispatch::Invalidated | Dispatch::Unmatched => {}
        }
    }

    // Relations, in id order.
    let mut relations: Vec<&RelationRec> = records
        .iter()
        .filter_map(|r| match r {
            Record::Relation(r) => Some(r),
            _ => None,
        })
        .collect();
    relations.sort_by_key(|r| r.id);
    for relation in relations {
        if !selected_relations.contains(&relation.id) {
            continue;
        }
        match relation.relation_type() {
            Some("multipolygon") | Some("boundary") => {
                let stitched = stitch_multipolygon(
                    relation,
                    |id| store.way(id).cloned(),
                    |id| nodes.contains_key(&id),
                );
                let routed = dispatch(&relation.tags, true);
                let (layer, accept_broken) = match &routed {
                    Dispatch::Routed {
                        layer,
                        manager: ManagerKind::Polygon { accept_broken },
                    } => (layer.clone(), *accept_broken),
                    Dispatch::Routed {
                        layer,
                        manager: ManagerKind::Forest | ManagerKind::Vegetation,
                    } => (layer.clone(), false),
                    _ => (format!("multipolygon/{}", relation.id), false),
                };
                if stitched.is_valid() {
                    let mut rings: Vec<Vec<(f64, f64)>> = Vec::new();
                    for ring in stitched
                        .outer_rings
                        .iter()
                        .chain(stitched.inner_rings.iter())
                    {
                        rings.push(
                            ring.nodes
                                .iter()
                                .filter_map(|&id| project_node(id))
                                .collect(),
                        );
                    }
                    sink.emit_piece(ring_piece(
                        format!("{layer}/{}", relation.id),
                        layer,
                        rings,
                        &relation.tags,
                    ))
                    .expect("unique piece name");
                } else if accept_broken {
                    // Degradation of record (§4.5): open chains
                    // become linestrings; closed rings stay
                    // polygons.
                    for (i, chain) in stitched.open_chains.iter().enumerate() {
                        let points: Vec<(f64, f64)> =
                            chain.iter().filter_map(|&id| project_node(id)).collect();
                        sink.emit_piece(linestring_piece(
                            format!("{layer}/{}/chain{}", relation.id, i),
                            layer.clone(),
                            &points,
                            &relation.tags,
                        ))
                        .expect("unique piece name");
                    }
                    let mut rings: Vec<Vec<(f64, f64)>> = Vec::new();
                    for ring in stitched
                        .outer_rings
                        .iter()
                        .chain(stitched.inner_rings.iter())
                    {
                        rings.push(
                            ring.nodes
                                .iter()
                                .filter_map(|&id| project_node(id))
                                .collect(),
                        );
                    }
                    if !rings.is_empty() {
                        sink.emit_piece(ring_piece(
                            format!("{layer}/{}", relation.id),
                            layer,
                            rings,
                            &relation.tags,
                        ))
                        .expect("unique piece name");
                    }
                } else {
                    warnings.push(format!(
                        "relation {}: multipolygon invalid (no_outer={}, open_chains={})",
                        relation.id,
                        stitched.no_outer,
                        stitched.open_chains.len()
                    ));
                }
            }
            Some("building") => {
                // Building relation: the outline is the stitched
                // multipolygon collapsed to its (first) outer ring
                // (§4.5 makePolygon). Part association is beyond
                // this tranche and is named in the record.
                let stitched = stitch_multipolygon(
                    relation,
                    |id| store.way(id).cloned(),
                    |id| nodes.contains_key(&id),
                );
                if let Some(outer) = stitched.outer_rings.first() {
                    let footprint: Vec<(f64, f64)> = outer
                        .nodes
                        .iter()
                        .filter_map(|&id| project_node(id))
                        .collect();
                    match build_building(
                        &footprint,
                        &relation.tags,
                        stitched.has_inner(),
                        &options.height_defaults,
                    ) {
                        Ok(solid) => {
                            let piece = building_piece(
                                format!("building/{}", relation.id),
                                "buildings".to_string(),
                                &solid,
                                // Tags live on the relation; the piece
                                // builder takes a way for tags, so
                                // pass a shim.
                                &WayRec {
                                    id: relation.id,
                                    refs: Vec::new(),
                                    tags: relation.tags.clone(),
                                },
                            );
                            sink.emit_piece(piece).expect("unique piece name");
                        }
                        Err(why) => warnings.push(format!("relation {}: {why}", relation.id)),
                    }
                }
            }
            _ => {}
        }
    }

    Ok(ImportOutcome {
        package: sink.finish(),
        warnings,
    })
}

fn building_piece(
    name: String,
    layer: String,
    solid: &crate::osm_geometry::BuildingSolid,
    way: &WayRec,
) -> SetPiece {
    let positions: Vec<[f64; 3]> = solid.vertices.iter().map(|v| [v.x, v.y, v.z]).collect();
    let centroid = {
        let mut sum = V3::ZERO;
        for &(x, y) in &solid.footprint {
            sum = sum.add(V3::new(x, y, 0.0));
        }
        let n = solid.footprint.len() as f64;
        [sum.x / n, sum.y / n, solid.heights.z1]
    };
    SetPiece {
        name,
        layer,
        mesh: IndexedMesh {
            positions,
            faces: solid.faces.clone(),
            edges: Vec::new(),
        },
        anchors: vec![AnchorPoint {
            name: "origin".to_string(),
            position: centroid,
        }],
        tags: way.tags.clone(),
        height_offset: 0.0,
    }
}

fn ring_piece(
    name: String,
    layer: String,
    rings: Vec<Vec<(f64, f64)>>,
    tags: &crate::osm_model::Tags,
) -> SetPiece {
    let mut positions: Vec<[f64; 3]> = Vec::new();
    let mut faces: Vec<Vec<u32>> = Vec::new();
    for ring in &rings {
        let base = positions.len() as u32;
        for &(x, y) in ring {
            positions.push([x, y, 0.0]);
        }
        faces.push((0..ring.len() as u32).map(|i| base + i).collect());
    }
    let origin = positions.first().copied().unwrap_or([0.0, 0.0, 0.0]);
    SetPiece {
        name,
        layer,
        mesh: IndexedMesh {
            positions,
            faces,
            edges: Vec::new(),
        },
        anchors: vec![AnchorPoint {
            name: "origin".to_string(),
            position: origin,
        }],
        tags: tags.clone(),
        height_offset: 0.0,
    }
}

fn linestring_piece(
    name: String,
    layer: String,
    points: &[(f64, f64)],
    tags: &crate::osm_model::Tags,
) -> SetPiece {
    let positions: Vec<[f64; 3]> = points.iter().map(|&(x, y)| [x, y, 0.0]).collect();
    let edges: Vec<[u32; 2]> = (0..points.len().saturating_sub(1) as u32)
        .map(|i| [i, i + 1])
        .collect();
    let origin = positions.first().copied().unwrap_or([0.0, 0.0, 0.0]);
    SetPiece {
        name,
        layer,
        mesh: IndexedMesh {
            positions,
            faces: Vec::new(),
            edges,
        },
        anchors: vec![AnchorPoint {
            name: "origin".to_string(),
            position: origin,
        }],
        tags: tags.clone(),
        height_offset: 0.0,
    }
}
