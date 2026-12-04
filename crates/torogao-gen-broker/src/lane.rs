//! The broker's lane-eligibility gate — `lane-eligibility/1`,
//! cartone's `decide()` transplanted (Owner ruling 2026-12-03:
//! cartone retires; the eligibility control lives in the
//! engines, each with its own table).
//!
//! The mechanism is the bundled `lane-gate` crate; this module
//! is torogao's table and the broker-facing entry points. A job
//! that declares a content class is checked at document parse
//! (see `parse_job_document`): an ineligible job is refused
//! before any GPU probe, queue slot, or seat is touched.
//!
//! The table, from the routes of record:
//!
//! - The broker's own seats — `origination` and `edit` — are
//!   local routes under the estate's standing terms (both
//!   classes admissible), the same terms cartone's defaults
//!   carried for the estate's local routes.
//! - A comfy job names its workflow by graph SHA-256 (the C1
//!   declaration carries no other identity), so the comfy
//!   entries are keyed by graph hash: every production workflow
//!   in the torogao-comfy registry, variant graphs included,
//!   enabled under local terms; the registry's evidence-class
//!   graphs (`trials-20261103`) tabled **disabled** — evidence
//!   is registered for identity, never for submission.
//! - A comfy graph hash with no entry here is not gate-decided.
//!   The broker's parser is registry-free by design; the C1
//!   driver refuses unregistered graphs against the live
//!   registry at submit, gate or no gate. The registry test
//!   below binds this table to the registry of record, so a
//!   registry edit without a table edit fails the suite.
//!
//! Job kinds here are route-implied: an origination or edit
//! block *is* an image job, and a comfy declaration's kind is
//! its workflow's input class (the blockout route's job kind is
//! `image` — the class of the artefact the lane submits; the
//! mesh it produces is a downstream artefact class, not the
//! job's). The gate's kind check therefore cannot fire through
//! the broker's own routes; it stays live for direct table
//! users and is proven by the bundled battery.

use lane_gate::{Decision, JobKind, RouteEntry, RouteTable, Terms};

use crate::Route;

/// The broker's own seat routes as gate entries. `None` for
/// comfy, whose jobs gate per workflow (see [`comfy_entry`]).
pub fn seat_entry(route: Route) -> Option<RouteEntry> {
    let name = match route {
        Route::Origination => "origination",
        Route::Edit => "edit",
        Route::Comfy => return None,
    };
    Some(RouteEntry {
        name: name.to_string(),
        kind: JobKind::Image,
        enabled: true,
        terms: Terms::local(),
    })
}

/// One comfy gate entry: the graph hash a declaration carries,
/// the registry name it gates under, and whether the route
/// takes submissions at all.
struct ComfyEntry {
    graph_sha256: &'static str,
    name: &'static str,
    enabled: bool,
}

/// The comfy half of the table, keyed by graph SHA-256.
/// Production workflows (and their registered variant graphs)
/// are enabled; the `trials-20261103` evidence graphs are
/// disabled. Bound to the registry of record by the test below.
const COMFY_ENTRIES: &[ComfyEntry] = &[
    // qwen-edit (production) and its turbo variant graph.
    ComfyEntry {
        graph_sha256: "75a650b4fa648eb4efbb77bb607c9a62009b1227fb0d198361289b823283ead5",
        name: "qwen-edit",
        enabled: true,
    },
    ComfyEntry {
        graph_sha256: "1b3bc0319a50d36e1ea3f43f4ed55272a0fec8ce3bdec69042f335056a86f3e7",
        name: "qwen-edit",
        enabled: true,
    },
    // wai-img2img-nudge (production).
    ComfyEntry {
        graph_sha256: "2e2b51a4897e5621ab042f82047e92e019073daea131eea839b924be0e9b87fc",
        name: "wai-img2img-nudge",
        enabled: true,
    },
    // wai-manga-panel (production) and its img2img / ipadapter
    // variant graphs.
    ComfyEntry {
        graph_sha256: "cfc6b94cc2acea38c8de5e5c4a29a022e4cb668a7b57b7f1e1faa27a7cacbbe0",
        name: "wai-manga-panel",
        enabled: true,
    },
    ComfyEntry {
        graph_sha256: "2ad3ed432fe9f4451469c772eee450d50af3093e5fec7e259f2d93ae10e56790",
        name: "wai-manga-panel",
        enabled: true,
    },
    ComfyEntry {
        graph_sha256: "4079668d850f22759de73edf3c06ae71db7aad54d470097224a03af8165f4237",
        name: "wai-manga-panel",
        enabled: true,
    },
    // trellis2-blockout (production) and its birefnet variant
    // graph. Job kind is image: the artefact the lane submits.
    ComfyEntry {
        graph_sha256: "0e63de8e2a90ad81f013112d479715abff5e518435d3ae84c37763829f423d45",
        name: "trellis2-blockout",
        enabled: true,
    },
    ComfyEntry {
        graph_sha256: "546a36f52717f8ed080f48358d8a309c79fb6595906a7608ccd8451929fce104",
        name: "trellis2-blockout",
        enabled: true,
    },
    // trials-20261103 (evidence class): the fifteen frozen
    // D-675 graphs, tabled disabled — registered for identity,
    // never for submission.
    ComfyEntry {
        graph_sha256: "810b98e2e9f628c320a63ac7566b83f84c2f9c82863acb9dfa23279e7df9a527",
        name: "trials-20261103",
        enabled: false,
    },
    ComfyEntry {
        graph_sha256: "ccea70481e287e6663bbfe0dde1457c6e5588dd81b3f98f5b6f91eabc9faf8e9",
        name: "trials-20261103",
        enabled: false,
    },
    ComfyEntry {
        graph_sha256: "52f2ec08ce56a49f876699a1b15790cb050ffb96b657a9c855f3a7778ccf9c8a",
        name: "trials-20261103",
        enabled: false,
    },
    ComfyEntry {
        graph_sha256: "a8b262306f98f3b836fb9008c724840b5457005dc258767ec3b1e7e441a56f7e",
        name: "trials-20261103",
        enabled: false,
    },
    ComfyEntry {
        graph_sha256: "239ea5d7bee83a799324aa569fcc5d9a15d060795eb43b4a44f997a596fba29d",
        name: "trials-20261103",
        enabled: false,
    },
    ComfyEntry {
        graph_sha256: "ef6529bb0c1d74dcfee7895b303197bb9b1f18da7f009d9e05bb43ae2754e930",
        name: "trials-20261103",
        enabled: false,
    },
    ComfyEntry {
        graph_sha256: "d40fc6272f912c30cbfb91b0f64cb118fb5d7ec186b7aa3fd128b47295163950",
        name: "trials-20261103",
        enabled: false,
    },
    ComfyEntry {
        graph_sha256: "593486dbe1dc20e23b43fdbdc8fcda31e601432cdaba45028997ad48b41a06f5",
        name: "trials-20261103",
        enabled: false,
    },
    ComfyEntry {
        graph_sha256: "33ff097631b087cb1d9d117e3a0c123b12f4aaac730b4a0a25e4ba9a0db3ea44",
        name: "trials-20261103",
        enabled: false,
    },
    ComfyEntry {
        graph_sha256: "2860946c16a77c6bf365390fdccf7d96b75fd43fc2d22f7d64c195b58b9192e4",
        name: "trials-20261103",
        enabled: false,
    },
    ComfyEntry {
        graph_sha256: "8d920578df626753e9bbb5f4659c3df8168d0003d4a51a28e3ccdfd8b69fccc5",
        name: "trials-20261103",
        enabled: false,
    },
    ComfyEntry {
        graph_sha256: "360f0f308c155ceadfb8b83798ab5d18de4ab67e8a001f9b74e4b10005c9e6a1",
        name: "trials-20261103",
        enabled: false,
    },
    ComfyEntry {
        graph_sha256: "9fd8153cec82875597e0733ef28fa9f30fdaa8d1a577b677a09324865f6a9508",
        name: "trials-20261103",
        enabled: false,
    },
    ComfyEntry {
        graph_sha256: "5accb8beb1325cddf2554c709ca33dc30462ae5b1b9761bb6a97e2e9e899179c",
        name: "trials-20261103",
        enabled: false,
    },
    ComfyEntry {
        graph_sha256: "16787f4612986d2bad121bfc9bdb1d6b2cad99f1bb54a2c3d6fda90b16cfd670",
        name: "trials-20261103",
        enabled: false,
    },
];

/// The gate entry for a comfy workflow, by the graph SHA-256
/// its declaration carries. `None` when the graph is not
/// tabled (see the module docs: not gate-decided; the driver
/// refuses unregistered graphs at submit).
pub fn comfy_entry(graph_sha256: &str) -> Option<RouteEntry> {
    COMFY_ENTRIES
        .iter()
        .find(|entry| entry.graph_sha256 == graph_sha256)
        .map(|entry| RouteEntry {
            name: entry.name.to_string(),
            kind: JobKind::Image,
            enabled: entry.enabled,
            terms: Terms::local(),
        })
}

/// The broker's whole table in the mechanism's name-keyed
/// form — one entry per route name (a comfy workflow's variant
/// graphs share its entry). For inspection and tests; the
/// broker's parse path looks comfy entries up by hash.
pub fn route_table() -> RouteTable {
    let mut entries = vec![
        seat_entry(Route::Origination).expect("seat entry"),
        seat_entry(Route::Edit).expect("seat entry"),
    ];
    let mut names: Vec<&str> = Vec::new();
    for comfy in COMFY_ENTRIES {
        if !names.contains(&comfy.name) {
            names.push(comfy.name);
            entries.push(RouteEntry {
                name: comfy.name.to_string(),
                kind: JobKind::Image,
                enabled: comfy.enabled,
                terms: Terms::local(),
            });
        }
    }
    RouteTable::new(entries).expect("the broker's table is valid by construction")
}

/// Run the gate for one entry against a declared class. The
/// job kind is the entry's own — route-implied in this broker
/// (see the module docs).
pub fn check(entry: &RouteEntry, class: lane_gate::ContentClass) -> Decision {
    lane_gate::decide(entry, class, entry.kind)
}

#[cfg(test)]
mod tests {
    use super::*;
    use lane_gate::ContentClass;

    #[test]
    fn the_table_builds_with_every_route_of_record() {
        let table = route_table();
        for name in [
            "origination",
            "edit",
            "qwen-edit",
            "wai-img2img-nudge",
            "wai-manga-panel",
            "trellis2-blockout",
            "trials-20261103",
        ] {
            assert!(table.get(name).is_some(), "missing {name}");
        }
    }

    #[test]
    fn the_seat_routes_admit_both_classes() {
        for route in [Route::Origination, Route::Edit] {
            let entry = seat_entry(route).expect("seat entry");
            for class in [ContentClass::Sfw, ContentClass::Nsfw] {
                assert_eq!(check(&entry, class), Decision::Allow);
            }
        }
    }

    #[test]
    fn an_evidence_graph_is_refused_by_the_gate() {
        let entry = comfy_entry("810b98e2e9f628c320a63ac7566b83f84c2f9c82863acb9dfa23279e7df9a527")
            .expect("trials graph tabled");
        match check(&entry, ContentClass::Nsfw) {
            Decision::Deny { code, reason } => {
                assert_eq!(code, "route_disabled");
                assert!(reason.contains("\"trials-20261103\""), "{reason}");
            }
            Decision::Allow => panic!("an evidence graph must not be admitted"),
        }
    }

    #[test]
    fn an_untabled_graph_hash_is_not_gate_decided() {
        assert!(comfy_entry(&"a".repeat(64)).is_none());
    }

    /// The anti-drift binding: every workflow in the comfy
    /// registry of record has a gate entry under its registry
    /// name — production enabled, evidence disabled. A registry
    /// edit without a table edit fails here.
    #[test]
    fn the_table_matches_the_comfy_registry_of_record() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../workflows/comfy");
        let registry = torogao_comfy::registry::Registry::load(&root).expect("registry loads");
        let mut checked = 0;
        for hash in registry.graph_hashes() {
            let workflow = registry.lookup(hash).expect("hash from the registry");
            let entry = comfy_entry(hash)
                .unwrap_or_else(|| panic!("registry graph {hash} has no gate entry"));
            assert_eq!(entry.name, workflow.name, "graph {hash}");
            match workflow.class.as_str() {
                "production" => assert!(entry.enabled, "graph {hash} must be enabled"),
                "evidence" => assert!(!entry.enabled, "graph {hash} must be disabled"),
                other => panic!("unknown registry class {other}"),
            }
            checked += 1;
        }
        assert!(checked >= 20, "the registry census moved: {checked}");
    }
}
