//! Map-page selection: which page of an event is live, and how it
//! is triggered. The 37-byte conditions block is laid out as:
//! byte 0 = trigger (census over all 14,456 pages: 0 action key
//! 13,060; 1 player touch 82; 2 event touch 503; 3 autorun 16;
//! 4 parallel 795); bytes 1..5 = four condition-slot type bytes
//! (32 = empty, dominant; 33 = set, 1,098+ pages; 17 = set, rarer;
//! 97 = set, exactly one page in the corpus); bytes 5..21 = four
//! u32 condition-variable addresses; bytes 21..37 = four u32
//! comparison values. Empty slots still carry filler addresses
//! (1,000,000), so only the type bytes say whether a slot is set.
//!
//! Full condition *evaluation* (the comparison each type byte
//! selects) is not yet proven, so the shell's rule is the named
//! approximation: **the active page is the last page whose four
//! slots are all empty**; a page with any set slot is
//! condition-gated and skipped. That yields correct
//! first-interaction behaviour for the corpus's dominant pattern
//! (page 0 unconditional, later pages gated by an "already done"
//! flag), and it never invents a condition outcome. One documented
//! exception lives in the shell, not here: the start event's page
//! (Map000 event 0) carries the corpus-unique type-97 slot
//! (self-variable 1 against value 0), which a fresh state
//! satisfies; the shell runs that page explicitly at new game.

use lanhua_data::model::{MapEvent, MapPage};

pub const TRIGGER_ACTION: i64 = 0;
pub const TRIGGER_PLAYER_TOUCH: i64 = 1;
pub const TRIGGER_EVENT_TOUCH: i64 = 2;
pub const TRIGGER_AUTORUN: i64 = 3;
pub const TRIGGER_PARALLEL: i64 = 4;

/// The page's trigger code (first conditions byte).
pub fn trigger(page: &MapPage) -> i64 {
    page.conditions.first().copied().unwrap_or(0)
}

/// True when none of the page's four condition slots is set.
pub fn conditions_empty(page: &MapPage) -> bool {
    page.conditions.len() >= 5 && page.conditions[1..5].iter().all(|&b| b == 32)
}

/// Index of the event's active page under the shell rule, if any.
pub fn active_page(event: &MapEvent) -> Option<usize> {
    event.pages.iter().rposition(conditions_empty)
}

#[cfg(test)]
mod tests {
    use super::*;
    use lanhua_data::model::MapPage;

    fn page(trigger_byte: i64, slots: [i64; 4]) -> MapPage {
        let mut conditions = vec![trigger_byte];
        conditions.extend_from_slice(&slots);
        conditions.extend(std::iter::repeat_n(0, 32));
        MapPage {
            collision_height: 0,
            collision_width: 0,
            commands: Vec::new(),
            conditions,
            features: 0,
            flags: 0,
            graphic: String::new(),
            graphic_direction: 2,
            graphic_frame: 2,
            graphic_opacity: 0,
            graphic_render_mode: 0,
            movement: Vec::new(),
            page_transfer: None,
            route: Vec::new(),
            route_flags: 0,
            shadow_graphic_num: 0,
            unknown1: 0,
        }
    }

    #[test]
    fn last_unconditional_page_wins() {
        let ev = MapEvent {
            id: 0,
            name: "chest".to_string(),
            pages: vec![
                page(0, [32, 32, 32, 32]),
                page(0, [33, 32, 32, 32]), // gated: already opened
            ],
            x: 0,
            y: 0,
        };
        assert_eq!(active_page(&ev), Some(0));
        assert_eq!(trigger(&ev.pages[0]), TRIGGER_ACTION);
        let gated_only = MapEvent {
            pages: vec![page(0, [33, 32, 32, 32])],
            ..ev
        };
        assert_eq!(active_page(&gated_only), None);
    }
}
