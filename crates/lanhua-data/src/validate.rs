//! Bundle validation against the embedded dictionaries and the
//! bundle's own META census.
//!
//! The checks are agreements between *independent* artefacts:
//! the database dictionary (built by the adaptation leg from
//! project/data joins) against the parsed databases; the command
//! dictionary's census totals and code sets against the parsed
//! command lists; and the converter's META counts against a fresh
//! measurement of the decoded bundle (which catches decoder and
//! corruption faults). Any disagreement is a hard error naming
//! both sides.

use std::collections::BTreeSet;

use crate::bundle::GameData;
use crate::dict;
use crate::error::{DataResult, validation};
use crate::model::{CorpusCounts, DB_ORDER};

/// What a successful validation established.
#[derive(Debug, Clone, PartialEq)]
pub struct ValidationReport {
    pub counts: CorpusCounts,
    pub distinct_codes: usize,
    pub distinct_route_ids: usize,
}

/// Run every validation check over a decoded bundle.
pub fn validate(data: &GameData) -> DataResult<ValidationReport> {
    if data.projects.len() != DB_ORDER.len() || data.databases.len() != DB_ORDER.len() {
        return Err(validation(format!(
            "expected {} projects and databases, got {} and {}",
            DB_ORDER.len(),
            data.projects.len(),
            data.databases.len()
        )));
    }

    // META census vs fresh measurement.
    let measured = data.measure_counts();
    if measured != data.meta.counts {
        return Err(validation(format!(
            "META counts disagree with the decoded corpus: meta {:?} vs measured {:?}",
            data.meta.counts, measured
        )));
    }

    // Databases vs the database dictionary and the project tables.
    for (i, name) in DB_ORDER.iter().enumerate() {
        let db = &data.databases[i];
        let project = &data.projects[i];
        let dict_types = dict::db_types(&data.dict.database, name)?;
        if dict_types.len() != db.types.len() || dict_types.len() != project.types.len() {
            return Err(validation(format!(
                "{name}: type counts disagree (dictionary {}, data {}, project {})",
                dict_types.len(),
                db.types.len(),
                project.types.len()
            )));
        }
        for (j, (dtype, ptype)) in db.types.iter().zip(project.types.iter()).enumerate() {
            let d = &dict_types[j];
            if d.id != j as i64 {
                return Err(validation(format!(
                    "{name} type {j}: dictionary id {} out of order",
                    d.id
                )));
            }
            if d.record_count != dtype.records.len() as u64 {
                return Err(validation(format!(
                    "{name} type {j}: dictionary record_count {} != data records {}",
                    d.record_count,
                    dtype.records.len()
                )));
            }
            if ptype.data_names.len() != dtype.records.len() {
                return Err(validation(format!(
                    "{name} type {j}: project data_names {} != data records {}",
                    ptype.data_names.len(),
                    dtype.records.len()
                )));
            }
            check_storage(name, j, dtype, d)?;
        }
    }

    // Command codes and totals vs the command dictionary.
    let codes = dict::command_codes(&data.dict.command)?;
    let routes = dict::route_ids(&data.dict.command)?;
    let (total, ce_total, map_total) = dict::corpus_totals(&data.dict.command)?;
    if measured.ce_commands != ce_total || measured.map_commands != map_total {
        return Err(validation(format!(
            "command totals disagree with the command dictionary: \
             common events {} vs {}, map pages {} vs {}",
            measured.ce_commands, ce_total, measured.map_commands, map_total
        )));
    }
    if measured.ce_commands + measured.map_commands != total {
        return Err(validation(format!(
            "command total {} != dictionary corpus total {total}",
            measured.ce_commands + measured.map_commands
        )));
    }
    let mut used_codes: BTreeSet<i64> = BTreeSet::new();
    let mut used_routes: BTreeSet<i64> = BTreeSet::new();
    for cmd in data
        .common_events
        .events
        .iter()
        .flat_map(|e| &e.commands)
        .chain(
            data.maps
                .iter()
                .flat_map(|m| &m.events)
                .flat_map(|e| &e.pages)
                .flat_map(|p| &p.commands),
        )
    {
        used_codes.insert(cmd.code);
        if let Some(route) = &cmd.route {
            for rc in &route.commands {
                used_routes.insert(rc.id);
            }
        }
    }
    for page in data
        .maps
        .iter()
        .flat_map(|m| &m.events)
        .flat_map(|e| &e.pages)
    {
        for rc in &page.route {
            used_routes.insert(rc.id);
        }
    }
    for code in &used_codes {
        if !codes.contains(code) {
            return Err(validation(format!(
                "command code {code} is used in the corpus but absent from the command dictionary"
            )));
        }
    }
    for id in &used_routes {
        if !routes.contains(id) {
            return Err(validation(format!(
                "route command id {id} is used in the corpus but absent from the command dictionary"
            )));
        }
    }

    // Map tree vs maps: one node per map, ids exactly 0..maps.
    let tree = &data.map_tree.tree;
    if tree.nodes.len() != data.maps.len() {
        return Err(validation(format!(
            "map tree nodes {} != maps {}",
            tree.nodes.len(),
            data.maps.len()
        )));
    }
    let node_ids: BTreeSet<i64> = tree.nodes.iter().map(|n| n.id).collect();
    if node_ids.len() != tree.nodes.len()
        || node_ids.iter().next() != Some(&0)
        || node_ids.iter().next_back() != Some(&(data.maps.len() as i64 - 1))
    {
        return Err(validation(
            "map tree node ids are not exactly 0..maps".to_string(),
        ));
    }
    // Corpus fact (GAP-2 census): one open-status flag per map,
    // plus one trailing flag.
    if data.map_tree.open_status.flags.len() != data.maps.len() + 1 {
        return Err(validation(format!(
            "open-status flags {} != maps {} + 1",
            data.map_tree.open_status.flags.len(),
            data.maps.len()
        )));
    }

    // Tileset shape sanity.
    for (i, ts) in data.tilesets.tilesets.iter().enumerate() {
        if ts.tile_attributes.len() != ts.tile_settings.len() {
            return Err(validation(format!(
                "tileset {i}: {} attributes vs {} settings",
                ts.tile_attributes.len(),
                ts.tile_settings.len()
            )));
        }
    }

    // String table invariant: ids sorted and unique.
    for pair in data.strings.windows(2) {
        if pair[0].id >= pair[1].id {
            return Err(validation(format!(
                "string table is not strictly sorted by id at {}",
                pair[1].id
            )));
        }
    }

    // Asset manifest internal consistency (pack bytes themselves
    // are hash-verified by the converter's verify pass).
    let mut expect_offset: u64 = 0;
    for a in &data.assets {
        if a.pack_offset != expect_offset {
            return Err(validation(format!(
                "asset {}: pack offset {} != expected {expect_offset}",
                a.path, a.pack_offset
            )));
        }
        expect_offset += a.size;
    }
    if expect_offset != data.meta.asset_bytes_packed
        || data.assets.len() as u64 != data.meta.asset_count_packed
    {
        return Err(validation(format!(
            "asset totals disagree with META: {} files / {expect_offset} bytes vs {} / {}",
            data.assets.len(),
            data.meta.asset_count_packed,
            data.meta.asset_bytes_packed
        )));
    }

    Ok(ValidationReport {
        counts: measured,
        distinct_codes: used_codes.len(),
        distinct_route_ids: used_routes.len(),
    })
}

/// The storage-shape agreement for one database type: the `.dat`
/// `field_info` codes (1000+k = int ordinal k, 2000+k = string
/// ordinal k) must predict every record's cell counts, and the
/// dictionary's per-field storage classes must agree with the
/// codes — with fields past the end of `field_info` required to
/// be the dictionary's recorded "unknown" class.
fn check_storage(
    db_name: &str,
    type_idx: usize,
    dtype: &crate::model::DbType,
    dict_type: &dict::DbDictType,
) -> DataResult<()> {
    let mut n_ints: u64 = 0;
    let mut n_strings: u64 = 0;
    for code in &dtype.field_info {
        match code {
            1000..=1999 => n_ints += 1,
            2000..=2999 => n_strings += 1,
            other => {
                return Err(validation(format!(
                    "{db_name} type {type_idx}: unrecognised field_info code {other}"
                )));
            }
        }
    }
    for (r, rec) in dtype.records.iter().enumerate() {
        if rec.ints.len() as u64 != n_ints || rec.strings.len() as u64 != n_strings {
            return Err(validation(format!(
                "{db_name} type {type_idx} record {r}: {} ints / {} strings, \
                 field_info predicts {n_ints} / {n_strings}",
                rec.ints.len(),
                rec.strings.len()
            )));
        }
    }
    for (pos, f) in dict_type.fields.iter().enumerate() {
        if f.idx != pos as i64 {
            return Err(validation(format!(
                "{db_name} type {type_idx}: dictionary field at position {pos} has idx {}",
                f.idx
            )));
        }
        let idx = pos;
        if idx < dtype.field_info.len() {
            let code = dtype.field_info[idx];
            let (want_storage, want_ordinal) = if (1000..=1999).contains(&code) {
                ("int", code - 1000)
            } else {
                ("string", code - 2000)
            };
            if f.storage != want_storage || f.storage_ordinal != Some(want_ordinal) {
                return Err(validation(format!(
                    "{db_name} type {type_idx} field {idx}: dictionary says {} ordinal {:?}, \
                     field_info code {code} says {want_storage} ordinal {want_ordinal}",
                    f.storage, f.storage_ordinal
                )));
            }
        } else if f.storage != "unknown" || f.storage_ordinal.is_some() {
            return Err(validation(format!(
                "{db_name} type {type_idx} field {idx}: past field_info (len {}) \
                 but dictionary storage is {} instead of unknown",
                dtype.field_info.len(),
                f.storage
            )));
        }
    }
    Ok(())
}
