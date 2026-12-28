//! Pure AbleSet<->Presenter song-number/title mismatch comparison (#601).
//!
//! The song NUMBER is the only link between AbleSet and Presenter —
//! `resolve_ableset_presentation` matches purely on the numeric prefix, so a
//! silent numbering disagreement puts the WRONG lyrics on the wall with no
//! warning (the exact failure that hit prod SNV four times on 2026-07-27,
//! see the issue's settled design comments). This module is the pre-service
//! checklist that catches it: it NEVER blocks projection (per the issue's
//! explicit decision — this is a report to read before the service, not a
//! runtime gate). It is recomputed on every AbleSet cache rebuild
//! (`ableset.rs::refresh_ableset_cache`), kept together with the songs it was
//! made from (#639), and surfaced read-only via `GET
//! /integrations/ableset/status`.

use std::collections::{BTreeSet, HashMap};

use presenter_core::{normalize_title_for_mismatch, strip_song_prefix, AbleSetTitleMismatch};

/// Compare the live AbleSet setlist against the resolved Presenter library
/// and report per-number title disagreements (#601). Three outcomes per number:
///
/// - both sides present and agree once normalised (diacritics/whitespace/
///   punctuation/case folded — see `normalize_title_for_mismatch`) → silent.
/// - both sides present, titles genuinely differ → reported.
/// - present on only one side → reported: a missing number is a gap.
pub(crate) fn compute_ableset_mismatches(
    presenter_titles: &HashMap<String, String>,
    ableset_songs: &[(String, String)],
    prefix_length: u8,
) -> Vec<AbleSetTitleMismatch> {
    let ableset_by_number: HashMap<&str, &str> = ableset_songs
        .iter()
        .map(|(number, title)| (number.as_str(), title.as_str()))
        .collect();

    let mut numbers: BTreeSet<&str> = presenter_titles.keys().map(String::as_str).collect();
    numbers.extend(ableset_by_number.keys().copied());

    numbers
        .into_iter()
        .filter_map(|number| {
            let presenter_title = presenter_titles.get(number).map(String::as_str);
            let ableset_title = ableset_by_number.get(number).copied();
            mismatch_for_number(number, ableset_title, presenter_title, prefix_length)
        })
        .collect()
}

/// Single-number decision extracted from `compute_ableset_mismatches` to
/// keep that function under the repo's per-function line cap.
fn mismatch_for_number(
    number: &str,
    ableset_title: Option<&str>,
    presenter_title: Option<&str>,
    prefix_length: u8,
) -> Option<AbleSetTitleMismatch> {
    match (ableset_title, presenter_title) {
        (Some(a), Some(p)) => {
            let differs = normalize_title_for_mismatch(strip_song_prefix(a, prefix_length))
                != normalize_title_for_mismatch(strip_song_prefix(p, prefix_length));
            differs.then(|| AbleSetTitleMismatch {
                number: number.to_string(),
                ableset_title: a.to_string(),
                presenter_title: p.to_string(),
            })
        }
        (Some(a), None) => Some(AbleSetTitleMismatch {
            number: number.to_string(),
            ableset_title: a.to_string(),
            presenter_title: String::new(),
        }),
        (None, Some(p)) => Some(AbleSetTitleMismatch {
            number: number.to_string(),
            ableset_title: String::new(),
            presenter_title: p.to_string(),
        }),
        (None, None) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diacritic_only_difference_is_silent() {
        // #601 acceptance: 130 of 164 SNV songs differ only by diacritics —
        // that must NEVER be reported, or the warning is useless noise.
        let presenter = HashMap::from([("102".to_string(), "102 10 000 armád".to_string())]);
        let ableset = vec![("102".to_string(), "102 10000 armad".to_string())];
        let mismatches = compute_ableset_mismatches(&presenter, &ableset, 3);
        assert!(
            mismatches.is_empty(),
            "a diacritic-only difference must never be reported: {mismatches:?}"
        );
    }

    #[test]
    fn genuinely_different_title_is_reported() {
        // #601 live evidence: prod SNV's real 017 disagreement before the
        // user's correction — Ableton played one song, Presenter would have
        // shown a completely different song's lyrics.
        let presenter =
            HashMap::from([("017".to_string(), "017 Tvoja blízkosť je nebo".to_string())]);
        let ableset = vec![("017".to_string(), "017 Viem, ze Ty Pan".to_string())];
        let mismatches = compute_ableset_mismatches(&presenter, &ableset, 3);
        assert_eq!(
            mismatches.len(),
            1,
            "a genuinely different title must be reported"
        );
        assert_eq!(mismatches[0].number, "017");
    }

    #[test]
    fn number_missing_from_presenter_is_always_reported() {
        let presenter = HashMap::new();
        let ableset = vec![("099".to_string(), "099 Only In AbleSet".to_string())];
        let mismatches = compute_ableset_mismatches(&presenter, &ableset, 3);
        assert_eq!(mismatches.len(), 1);
        assert_eq!(mismatches[0].presenter_title, "");
    }

    #[test]
    fn number_missing_from_ableset_is_always_reported() {
        let presenter = HashMap::from([("055".to_string(), "055 Only In Presenter".to_string())]);
        let mismatches = compute_ableset_mismatches(&presenter, &[], 3);
        assert_eq!(mismatches.len(), 1);
        assert_eq!(mismatches[0].ableset_title, "");
    }

    #[test]
    fn matching_titles_produce_no_mismatch() {
        let presenter = HashMap::from([("001".to_string(), "001 Amazing Grace".to_string())]);
        let ableset = vec![("001".to_string(), "001 Amazing Grace".to_string())];
        let mismatches = compute_ableset_mismatches(&presenter, &ableset, 3);
        assert!(mismatches.is_empty());
    }
}
