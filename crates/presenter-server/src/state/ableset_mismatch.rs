//! The songs AbleSet and Presenter name differently under one number (#601).
//!
//! The number is the only link between the two, so a wrong one puts the words of
//! another song on the wall without any warning; it happened at SNV four times on
//! 27.7.2026. This is a report to read before the service (in the settings, and
//! in the journal after every change of the setlist). It never stops a song.

use std::collections::{BTreeSet, HashMap};

use presenter_core::{normalize_title_for_mismatch, strip_song_prefix, AbleSetTitleMismatch};

/// How many the settings page gets; it asks every 5 s (#655).
const IN_THE_STATUS: usize = 25;

/// How many the journal names in its one line.
const IN_THE_LOG: usize = 5;

/// Ordered by the number.
#[derive(Debug, Default)]
pub(super) struct Mismatches(Vec<AbleSetTitleMismatch>);

impl Mismatches {
    pub(super) fn count(&self) -> usize {
        self.0.len()
    }

    /// The first ones; [`count`](Self::count) says how many there are.
    pub(super) fn for_the_status(&self) -> Vec<AbleSetTitleMismatch> {
        self.0.iter().take(IN_THE_STATUS).cloned().collect()
    }

    /// The numbers only one side has.
    fn gaps(&self) -> usize {
        let gap = |one: &&AbleSetTitleMismatch| {
            one.ableset_title.is_empty() || one.presenter_title.is_empty()
        };
        self.0.iter().filter(gap).count()
    }

    /// One line, and none when all agree.
    pub(super) fn log(&self) {
        if self.0.is_empty() {
            return;
        }
        let gaps = self.gaps();
        tracing::warn!(
            mismatch_count = self.count(),
            gaps,
            title_disagreements = self.count() - gaps,
            sample = ?self.0.iter().take(IN_THE_LOG).collect::<Vec<_>>(),
            "AbleSet/Presenter numbering disagreement — verify before the service (#601)"
        );
    }
}

/// Compare AbleSet's setlist with the songs of the library. Three outcomes per
/// number:
///
/// - both sides present and agree once normalised (diacritics/whitespace/
///   punctuation/case folded — see `normalize_title_for_mismatch`) → silent.
/// - both sides present, titles genuinely differ → reported.
/// - present on only one side → reported: a missing number is a gap.
pub(super) fn compute_ableset_mismatches(
    presenter_titles: &HashMap<String, String>,
    ableset_songs: &[(String, String)],
    prefix_length: u8,
) -> Mismatches {
    let ableset_by_number: HashMap<&str, &str> = ableset_songs
        .iter()
        .map(|(number, title)| (number.as_str(), title.as_str()))
        .collect();

    let mut numbers: BTreeSet<&str> = presenter_titles.keys().map(String::as_str).collect();
    numbers.extend(ableset_by_number.keys().copied());

    let mismatches = numbers.into_iter().filter_map(|number| {
        let presenter_title = presenter_titles.get(number).map(String::as_str);
        let ableset_title = ableset_by_number.get(number).copied();
        mismatch_for_number(number, ableset_title, presenter_title, prefix_length)
    });
    Mismatches(mismatches.collect())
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
        let Mismatches(mismatches) = compute_ableset_mismatches(&presenter, &ableset, 3);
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
        let Mismatches(mismatches) = compute_ableset_mismatches(&presenter, &ableset, 3);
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
        let Mismatches(mismatches) = compute_ableset_mismatches(&presenter, &ableset, 3);
        assert_eq!(mismatches.len(), 1);
        assert_eq!(mismatches[0].presenter_title, "");
    }

    #[test]
    fn number_missing_from_ableset_is_always_reported() {
        let presenter = HashMap::from([("055".to_string(), "055 Only In Presenter".to_string())]);
        let Mismatches(mismatches) = compute_ableset_mismatches(&presenter, &[], 3);
        assert_eq!(mismatches.len(), 1);
        assert_eq!(mismatches[0].ableset_title, "");
    }

    #[test]
    fn matching_titles_produce_no_mismatch() {
        let presenter = HashMap::from([("001".to_string(), "001 Amazing Grace".to_string())]);
        let ableset = vec![("001".to_string(), "001 Amazing Grace".to_string())];
        let Mismatches(mismatches) = compute_ableset_mismatches(&presenter, &ableset, 3);
        assert!(mismatches.is_empty());
    }

    fn differs(number: usize, ableset: &str, presenter: &str) -> AbleSetTitleMismatch {
        AbleSetTitleMismatch {
            number: format!("{number:03}"),
            ableset_title: ableset.to_string(),
            presenter_title: presenter.to_string(),
        }
    }

    /// #655: the settings page asks every 5 s, and 160 numbers can differ after
    /// a change of the library.
    #[test]
    fn the_status_gets_the_first_ones_and_how_many_there_are() {
        let all = Mismatches((0..30).map(|number| differs(number, "A", "B")).collect());
        let status = all.for_the_status();
        assert_eq!((status.len(), all.count()), (25, 30));
        assert_eq!(status[0].number, "000");
        let one = Mismatches(vec![differs(1, "A", "B")]);
        assert_eq!((one.for_the_status().len(), one.count()), (1, 1));
    }

    /// #655: one line, whatever is wrong; none when nothing is.
    #[test]
    fn the_journal_gets_one_line_with_a_few_examples() {
        let log = presenter_kit::capture::Capture::install();
        Mismatches::default().log();
        let gaps = [differs(1, "A", ""), differs(2, "", "B")];
        let titles = (3..10).map(|number| differs(number, "C", "D"));
        Mismatches(gaps.into_iter().chain(titles).collect()).log();
        let lines = log.events_with_message("numbering disagreement");
        assert_eq!(lines.len(), 1);
        let field = |name: &str| lines[0].fields.get(name).cloned().unwrap_or_default();
        assert_eq!(field("mismatch_count"), "9");
        assert_eq!(
            (field("gaps"), field("title_disagreements")),
            ("2".into(), "7".into())
        );
        assert_eq!(field("sample").matches("number:").count(), 5);
    }
}
