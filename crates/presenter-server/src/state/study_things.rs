//! The things a reader can tap (#1129), embedded at build time from
//! `data/things/things.json` (`scripts/dev/gen_study_things.py`) and parsed once
//! on first use.

use std::sync::OnceLock;

use presenter_core::bible::things::{ThingIndex, ThingRecord};
use tracing::{error, info};

const TABLE: &str = include_str!("../../../../data/things/things.json");

static INDEX: OnceLock<ThingIndex> = OnceLock::new();

fn load(json: &str) -> ThingIndex {
    match ThingIndex::parse(json) {
        Ok(index) => {
            info!(things = index.len(), "study things table loaded");
            index
        }
        Err(err) => {
            // The reader still works, it only marks no thing.
            error!(error = %err, "study things table unreadable: nothing is marked");
            ThingIndex::default()
        }
    }
}

pub(crate) fn thing_index() -> &'static ThingIndex {
    INDEX.get_or_init(|| load(TABLE))
}

pub(crate) fn thing(id: &str) -> Option<&'static ThingRecord> {
    thing_index().thing(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_broken_table_marks_nothing_and_does_not_panic() {
        assert!(load("{not json").is_empty());
        assert!(thing("cedar").is_some());
    }
}
