use chrono::{DateTime, Utc};
use presenter_core::{
    extract_song_prefix, AbleSetSettings, AbleSetSettingsDraft, AbleSetSongSnapshot,
    AbleSetTitleMismatch, PresentationId,
};
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::Ordering;
use tracing::{info, warn};

use super::stage::StageResolution;
use super::AppState;
use crate::ableset::{AbleSetStatusSnapshot, StageSongNames};

/// Maximum number of recent resolution attempts retained in the ring buffer
/// (#600). Enough to cover a typical worship set (15-20 songs) while bounding
/// memory on a long-running instance.
const MAX_RECENT_ATTEMPTS: usize = 20;

/// Number of sample mismatches carried in the #655 F5b summary WARN — the
/// full list is still available in full on the status endpoint (bounded
/// separately, see `cap_mismatches_for_status`).
const MISMATCH_LOG_SAMPLE_SIZE: usize = 5;

/// An empty table is read again only after so long (#655): with a typing error
/// in the library's name every note would otherwise read all the songs.
const EMPTY_TABLE_KEPT: chrono::Duration = chrono::Duration::seconds(5);

/// A single AbleSet song-resolution attempt, retained for diagnostic purposes
/// (#600). Surfaced read-only via `/integrations/ableset/status` so operators
/// can answer "it didn't work 30 min ago" from data instead of memory.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AbleSetResolutionAttempt {
    /// ISO-8601 timestamp of the resolution attempt.
    pub(crate) timestamp: DateTime<Utc>,
    /// The incoming prefix (trimmed) that was looked up.
    pub(crate) input: String,
    /// Whether the prefix resolved to a known presentation (`true`) or was a
    /// cache miss (`false`).
    pub(crate) found: bool,
}

/// Internal tri-state result of an AbleSet prefix resolution attempt (#655
/// F16) — lets `osc::handler::trigger_slide` log the ACCURATE reason a
/// trigger produced no presentation instead of always claiming "prefix
/// missing in library" even when the integration was simply disabled. The
/// public `resolve_ableset_presentation` (used by the existing ~15 call
/// sites/tests) keeps its `Option<PresentationId>` signature unchanged —
/// this is an additive internal API, not a breaking one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AbleSetResolution {
    Resolved(PresentationId),
    Disabled,
    NoMatch,
}

/// AbleSet's songs by their number, as they were read last.
///
/// Nobody tells it of a change. It remembers for which settings and at which
/// [`names_version`](presenter_library::Songbook::names_version) it was read,
/// and whoever asks it compares both first.
#[derive(Default)]
pub(crate) struct AbleSetLibraryCache {
    songs: SongTable,
    last_updated: Option<DateTime<Utc>>,
    recent_attempts: VecDeque<AbleSetResolutionAttempt>,
}

#[derive(Default)]
struct SongTable {
    /// `None` = never read.
    library_name: Option<String>,
    song_prefix_length: u8,
    /// From before the songs were read: a change during the reading makes the
    /// table an old one at once.
    names_version: u64,
    entries: HashMap<String, PresentationId>,
    error: Option<String>,
    /// Per-number AbleSet<->Presenter title disagreements (#601).
    mismatches: Vec<AbleSetTitleMismatch>,
}

impl SongTable {
    fn is_for(&self, library_name: &str, prefix_length: u8) -> bool {
        let library = self.library_name.as_deref();
        library.is_some_and(|name| name.eq_ignore_ascii_case(library_name))
            && self.song_prefix_length == prefix_length
    }
}

impl AbleSetLibraryCache {
    /// It has the songs of this library as they are named now.
    fn is_current(&self, library_name: &str, prefix_length: u8, names_version: u64) -> bool {
        self.songs.is_for(library_name, prefix_length) && self.songs.names_version == names_version
    }

    fn just_read(&self) -> bool {
        let read = self.last_updated;
        read.is_some_and(|at| Utc::now().signed_duration_since(at) < EMPTY_TABLE_KEPT)
    }

    /// Two notes may read the songs at the same time, and the first to ask may be
    /// the last to get them (#639): an older reading never replaces a newer one.
    fn keep(&mut self, songs: SongTable) -> bool {
        let same = songs.library_name.as_deref();
        let same = same.is_some_and(|name| self.songs.is_for(name, songs.song_prefix_length));
        if same && songs.names_version < self.songs.names_version {
            return false;
        }
        self.songs = songs;
        self.last_updated = Some(Utc::now());
        true
    }

    /// The oldest one goes when there are too many.
    fn record_attempt(&mut self, input: &str, found: bool) {
        if self.recent_attempts.len() >= MAX_RECENT_ATTEMPTS {
            self.recent_attempts.pop_front();
        }
        self.recent_attempts.push_back(AbleSetResolutionAttempt {
            timestamp: Utc::now(),
            input: input.to_string(),
            found,
        });
    }
}

impl AppState {
    pub async fn ableset_settings(&self) -> anyhow::Result<AbleSetSettings> {
        self.repository.get_ableset_settings().await
    }

    pub async fn update_ableset_settings(
        &self,
        draft: AbleSetSettingsDraft,
        source: presenter_persistence::SettingsAuditSource,
        actor: &str,
    ) -> anyhow::Result<AbleSetSettings> {
        let settings = self
            .repository
            .upsert_ableset_settings(&draft, source, actor)
            .await?;
        self.ableset_bridge.apply_settings(settings.clone()).await?;
        if settings.enabled {
            // #655 F16: re-arm the edge-triggered disabled-WARN so the NEXT
            // disable is logged again, instead of staying silently
            // suppressed forever by a flag left over from a previous disable.
            self.ableset_disabled_warn_shown
                .store(false, Ordering::SeqCst);
        }
        {
            let mut cache = self.caches.ableset.write().await;
            cache.songs = SongTable::default();
            cache.last_updated = None;
        }
        Ok(settings)
    }

    /// Build the status snapshot, enriched with library-cache state (#600)
    /// and the title-mismatch report (#601). The bridge contributes the live
    /// AbleSet connection/tracking fields; the cache layer contributes
    /// `cache_size`, `cache_last_updated`, `cache_last_error`, the recent
    /// resolution attempts, and `mismatches`. This merged snapshot is what
    /// `GET /integrations/ableset/status` returns. An old table is told as an
    /// empty one: the next note reads the songs again.
    pub async fn ableset_status_snapshot(&self) -> AbleSetStatusSnapshot {
        let mut snapshot = self.ableset_bridge.status_snapshot().await;
        let version = self.songbook.names_version();
        let cache = self.caches.ableset.read().await;
        let (library, length) = (&snapshot.library_name, snapshot.song_prefix_length);
        let old = SongTable::default();
        let current = cache.is_current(library, length, version);
        let songs = if current { &cache.songs } else { &old };
        snapshot.cache_size = Some(songs.entries.len());
        snapshot.cache_last_updated = cache.last_updated;
        snapshot.cache_last_error = songs.error.clone();
        snapshot.recent_attempts = cache
            .recent_attempts
            .iter()
            .map(|a| presenter_core::AbleSetResolutionAttempt {
                timestamp: a.timestamp,
                input: a.input.clone(),
                found: a.found,
            })
            .collect();
        let (mismatches, mismatch_count) = cap_mismatches_for_status(&songs.mismatches);
        snapshot.mismatches = mismatches;
        snapshot.mismatch_count = mismatch_count;
        snapshot
    }

    pub async fn set_ableset_follow(&self, enabled: bool) -> AbleSetStatusSnapshot {
        self.ableset_bridge.set_follow_enabled(enabled).await
    }

    pub async fn current_ableset_song(&self) -> Option<AbleSetSongSnapshot> {
        self.ableset_bridge.song_snapshot().await
    }

    /// #655 F16: kept as a thin `Option<PresentationId>` wrapper over
    /// [`Self::resolve_ableset_presentation_detailed`] so the ~15 existing
    /// call sites/tests need no change. Production code (`osc::handler`) now
    /// calls the `_detailed` tri-state directly for accurate logging; this
    /// wrapper's only remaining callers are tests, hence the dead-code
    /// allowance outside `cfg(test)`.
    #[cfg_attr(not(test), allow(dead_code))]
    pub async fn resolve_ableset_presentation(
        &self,
        prefix: &str,
    ) -> anyhow::Result<Option<PresentationId>> {
        Ok(
            match self.resolve_ableset_presentation_detailed(prefix).await? {
                AbleSetResolution::Resolved(id) => Some(id),
                AbleSetResolution::Disabled | AbleSetResolution::NoMatch => None,
            },
        )
    }

    /// Tri-state resolution (#655 F16) — see [`AbleSetResolution`]. Lets
    /// `osc::handler::trigger_slide` distinguish "integration disabled" from
    /// a genuine cache miss and log the accurate reason for each, instead of
    /// always claiming "prefix missing in library".
    pub(crate) async fn resolve_ableset_presentation_detailed(
        &self,
        prefix: &str,
    ) -> anyhow::Result<AbleSetResolution> {
        let key = prefix.trim();
        if key.is_empty() {
            return Ok(AbleSetResolution::NoMatch);
        }
        let settings = self.ableset_bridge.status_snapshot().await;
        if !settings.enabled {
            // #655 F16: edge-triggered — WARN only on the enabled->disabled
            // transition (previously this fired on EVERY OSC event while
            // disabled — up to once per slide advance — with zero new
            // information after the first).
            if !self
                .ableset_disabled_warn_shown
                .swap(true, Ordering::SeqCst)
            {
                warn!(
                    prefix = key,
                    "AbleSet resolution skipped — AbleSet integration is disabled"
                );
            }
            // #655 F16: record the attempt even on the disabled path so
            // `recentAttempts` shows evidence instead of silence.
            self.caches.ableset.write().await.record_attempt(key, false);
            return Ok(AbleSetResolution::Disabled);
        }
        self.ensure_ableset_cache(&settings).await?;
        let lookup = key.to_ascii_lowercase();

        let result = {
            let cache = self.caches.ableset.read().await;
            cache.songs.entries.get(&lookup).copied()
        };

        // Record the attempt in the ring buffer and log misses at WARN (#600).
        // The buffer read-lock is released before acquiring the write-lock to
        // avoid holding both halves of the RwLock simultaneously.
        {
            let mut cache = self.caches.ableset.write().await;
            cache.record_attempt(key, result.is_some());
            if result.is_none() {
                warn!(
                    prefix = key,
                    cache_size = cache.songs.entries.len(),
                    library_name = cache.songs.library_name.as_deref().unwrap_or("?"),
                    last_updated = ?cache.last_updated,
                    last_error = cache.songs.error,
                    "AbleSet prefix resolution miss — prefix not in cache"
                );
            }
        }

        Ok(match result {
            Some(id) => AbleSetResolution::Resolved(id),
            None => AbleSetResolution::NoMatch,
        })
    }

    /// The presentation of AbleSet's song `prefix`. Unlike
    /// [`Self::resolve_ableset_presentation_detailed`] this is no note, so a
    /// miss is neither recorded nor logged.
    pub(super) async fn find_ableset_presentation(
        &self,
        prefix: &str,
    ) -> anyhow::Result<Option<PresentationId>> {
        let settings = self.ableset_bridge.status_snapshot().await;
        self.ensure_ableset_cache(&settings).await?;
        let cache = self.caches.ableset.read().await;
        Ok(cache
            .songs
            .entries
            .get(&prefix.trim().to_ascii_lowercase())
            .copied())
    }

    /// Whether `resolution` shows AbleSet's song `names` (#1010) — only then
    /// may AbleSet's names label it. No DB read: this runs for every stage
    /// snapshot. The table answers with the exact presentation (two songs can
    /// share a number); while it is empty or older than a new name, the number
    /// and the library answer.
    pub(super) async fn shows_ableset_song(
        &self,
        resolution: &StageResolution,
        names: &StageSongNames,
    ) -> bool {
        let Some(presentation_id) = resolution.presentation_id else {
            return true; // Nothing else is on the stage.
        };
        let prefix = names.prefix.trim().to_ascii_lowercase();
        let length = names.song_prefix_length;
        {
            let version = self.songbook.names_version();
            let cache = self.caches.ableset.read().await;
            let entries = &cache.songs.entries;
            if cache.is_current(&names.library_name, length, version) && !entries.is_empty() {
                return entries.get(&prefix) == Some(&presentation_id);
            }
        }
        let shown_prefix = resolution
            .presentation_name
            .as_deref()
            .and_then(|name| extract_song_prefix(name, length));
        let same_library = resolution
            .library_name
            .as_deref()
            .is_some_and(|name| name.eq_ignore_ascii_case(&names.library_name));
        same_library && shown_prefix.is_some_and(|shown| shown == prefix)
    }

    async fn ensure_ableset_cache(&self, settings: &AbleSetStatusSnapshot) -> anyhow::Result<()> {
        let (library, length) = (&settings.library_name, settings.song_prefix_length);
        let fresh = {
            let version = self.songbook.names_version();
            let cache = self.caches.ableset.read().await;
            let useful = !cache.songs.entries.is_empty() || cache.just_read();
            useful && cache.is_current(library, length, version)
        };
        if !fresh {
            self.refresh_ableset_cache(settings).await?;
        }
        Ok(())
    }

    /// The songs of the library by their number, their titles, and what is wrong
    /// with them. A library that is not there means that every note will miss, so
    /// it is said in the journal (#623).
    async fn resolve_ableset_library_entries(
        &self,
        library_name: &str,
        prefix_length: u8,
    ) -> anyhow::Result<(
        HashMap<String, PresentationId>,
        HashMap<String, String>,
        Option<String>,
    )> {
        let summaries = self.songbook.libraries.list(None).await?;
        let target = summaries
            .into_iter()
            .find(|summary| summary.name.eq_ignore_ascii_case(library_name));
        Ok(match target {
            Some(summary) => build_ableset_entries(summary.presentations, prefix_length),
            None => {
                warn!(
                    library_name = %library_name,
                    "AbleSet cache rebuild found no library with this name — \
                     resolution will keep missing every song"
                );
                (
                    HashMap::new(),
                    HashMap::new(),
                    Some("library not found".to_string()),
                )
            }
        })
    }

    /// Read the songs of AbleSet's library again, with the report on numbers that
    /// AbleSet and Presenter name differently (#601).
    pub(super) async fn refresh_ableset_cache(
        &self,
        settings: &AbleSetStatusSnapshot,
    ) -> anyhow::Result<()> {
        let ableset_songs = self.ableset_bridge.setlist_song_titles().await;
        let names_version = self.songbook.names_version();
        let (library, length) = (&settings.library_name, settings.song_prefix_length);
        let read = self.resolve_ableset_library_entries(library, length).await;
        let (entries, presenter_titles, error) = read?;

        // #655 F3: without AbleSet or its setlist nothing says which numbers
        // should be there.
        let idle = !settings.enabled || !settings.tracking || ableset_songs.is_empty();
        let mismatches = if idle {
            info!(
                library_name = %library,
                "AbleSet setlist empty or integration disabled — mismatch check idle (#655 F3)"
            );
            Vec::new()
        } else {
            super::ableset_mismatch::compute_ableset_mismatches(
                &presenter_titles,
                &ableset_songs,
                length,
            )
        };

        let entries_found = entries.len();
        let summary = summarize_mismatches(&mismatches);
        let kept = self.caches.ableset.write().await.keep(SongTable {
            library_name: Some(library.clone()),
            song_prefix_length: length,
            names_version,
            entries,
            error,
            mismatches,
        });
        if kept {
            log_ableset_rebuild_summary(library, length, entries_found, &summary);
        }
        Ok(())
    }
}

/// #655 F5b: bounded summary of a mismatch list for logging — replaces the
/// old per-mismatch WARN loop (up to 166 lines on a badly mis-numbered
/// setlist) with ONE line carrying the counts and a small sample. The full
/// list stays available on the status endpoint (capped separately at 25 —
/// see `cap_mismatches_for_status`).
struct MismatchSummary {
    total: usize,
    gaps: usize,
    title_disagreements: usize,
    sample: Vec<AbleSetTitleMismatch>,
}

/// #655 F5b/F3: splits a mismatch list into structural gaps (one side
/// missing entirely — F3's "split the WARN into two distinct messages")
/// versus genuine title disagreements (both sides present but differ), plus
/// a small ordered sample for the summary WARN.
fn summarize_mismatches(mismatches: &[AbleSetTitleMismatch]) -> MismatchSummary {
    let gaps = mismatches
        .iter()
        .filter(|m| m.ableset_title.is_empty() || m.presenter_title.is_empty())
        .count();
    MismatchSummary {
        total: mismatches.len(),
        gaps,
        title_disagreements: mismatches.len() - gaps,
        sample: mismatches
            .iter()
            .take(MISMATCH_LOG_SAMPLE_SIZE)
            .cloned()
            .collect(),
    }
}

/// No line about the numbers when they all agree.
fn log_ableset_rebuild_summary(
    library_name: &str,
    prefix_length: u8,
    entries_found: usize,
    summary: &MismatchSummary,
) {
    // #623: the rebuild itself was previously silent end-to-end.
    info!(
        library_name = library_name,
        prefix_length = prefix_length,
        entries_found = entries_found,
        mismatch_count = summary.total,
        "AbleSet cache rebuild complete"
    );
    if summary.total > 0 {
        warn!(
            mismatch_count = summary.total,
            gaps = summary.gaps,
            title_disagreements = summary.title_disagreements,
            sample = ?summary.sample,
            "AbleSet/Presenter numbering disagreement — verify before the service (#601)"
        );
    }
}

/// Build the resolved `prefix -> presentation` map and the parallel
/// `prefix -> title` map (the latter feeds the #601 mismatch report) from a
/// resolved library's presentations. Extracted from `refresh_ableset_cache`
/// to keep that function under the repo's per-function line cap. Returns
/// `error` set when the library has no presentation with a valid prefix, OR
/// (#655 F14) when two or more presentations collide on the SAME numeric
/// prefix — a silent `HashMap::insert` overwrite there means whichever
/// presentation is scanned LAST wins non-deterministically, with zero
/// operator visibility. A collision takes priority over the "no valid
/// prefix" message since it is the more actionable diagnosis.
fn build_ableset_entries(
    presentations: Vec<presenter_core::PresentationSummary>,
    prefix_length: u8,
) -> (
    HashMap<String, PresentationId>,
    HashMap<String, String>,
    Option<String>,
) {
    let mut entries = HashMap::new();
    let mut presenter_titles = HashMap::new();
    let mut colliding_numbers = Vec::new();
    for presentation in presentations {
        if let Some(prefix) = extract_song_prefix(&presentation.name, prefix_length) {
            let key = prefix.to_ascii_lowercase();
            presenter_titles.insert(key.clone(), presentation.name.clone());
            if entries.insert(key.clone(), presentation.id).is_some() {
                colliding_numbers.push(key);
            }
        }
    }
    let error = if colliding_numbers.is_empty() {
        entries
            .is_empty()
            .then_some("no presentations with valid prefix".to_string())
    } else {
        colliding_numbers.sort();
        colliding_numbers.dedup();
        warn!(
            numbers = ?colliding_numbers,
            "AbleSet cache rebuild found presentations with DUPLICATE song numbers — \
             resolution for these numbers is non-deterministic (#655 F14)"
        );
        Some(format!(
            "duplicate song number(s): {}",
            colliding_numbers.join(", ")
        ))
    };
    (entries, presenter_titles, error)
}

/// Cap the mismatch list surfaced on the 5s-polled `GET
/// /integrations/ableset/status` endpoint at 25 entries (#655 F15) — an
/// unbounded list scales with the size of the pre-service checklist gap,
/// which can briefly be large right after a library switch. Returns the
/// capped slice (the FIRST 25, stable order) plus the TRUE total count so
/// the operator can tell "showing 25 of N".
fn cap_mismatches_for_status(
    mismatches: &[AbleSetTitleMismatch],
) -> (Vec<AbleSetTitleMismatch>, usize) {
    const MAX_STATUS_MISMATCHES: usize = 25;
    let total = mismatches.len();
    let capped = mismatches
        .iter()
        .take(MAX_STATUS_MISMATCHES)
        .cloned()
        .collect();
    (capped, total)
}

#[cfg(test)]
mod cache_tests {
    use super::*;

    // #655 F15 — RED (this commit): `cap_mismatches_for_status` does not
    // exist yet, so this fails to compile — the established pattern in this
    // codebase for a new API being introduced (see the #601 strip_song_prefix
    // precedent in presenter-core). GREEN adds the function and wires it
    // into `ableset_status_snapshot`.
    #[test]
    fn cap_mismatches_for_status_caps_at_25_and_reports_total_count() {
        let mismatches: Vec<AbleSetTitleMismatch> = (0..30)
            .map(|i| AbleSetTitleMismatch {
                number: format!("{i:03}"),
                ableset_title: format!("AbleSet {i}"),
                presenter_title: format!("Presenter {i}"),
            })
            .collect();

        let (capped, total) = cap_mismatches_for_status(&mismatches);

        assert_eq!(
            capped.len(),
            25,
            "a 5s-polled status endpoint must cap the inline mismatch list at 25"
        );
        assert_eq!(
            total, 30,
            "the total count must reflect ALL mismatches, not just the capped slice"
        );
        assert_eq!(
            capped[0].number, "000",
            "the capped slice must be the FIRST 25, not an arbitrary subset"
        );
    }

    #[test]
    fn cap_mismatches_for_status_does_not_truncate_under_the_cap() {
        let mismatches = vec![AbleSetTitleMismatch {
            number: "001".to_string(),
            ableset_title: "A".to_string(),
            presenter_title: "B".to_string(),
        }];
        let (capped, total) = cap_mismatches_for_status(&mismatches);
        assert_eq!(capped.len(), 1);
        assert_eq!(total, 1);
    }

    fn read_at(names_version: u64, library: &str) -> SongTable {
        SongTable {
            library_name: Some(library.to_string()),
            song_prefix_length: 3,
            names_version,
            ..SongTable::default()
        }
    }

    /// #639: two notes read the songs, and the one that began before a new name
    /// ends last.
    #[test]
    fn an_older_reading_never_replaces_a_newer_one() {
        let mut cache = AbleSetLibraryCache::default();
        assert!(cache.keep(read_at(2, "Hymnal")));
        assert!(!cache.keep(read_at(1, "Hymnal")));
        assert!(cache.is_current("hymnal", 3, 2));
        assert!(cache.keep(read_at(3, "Hymnal")));
        assert!(!cache.is_current("Hymnal", 3, 2));
        // Another library is another table, whenever it was read.
        assert!(cache.keep(read_at(1, "Choir")));
        assert!(cache.is_current("Choir", 3, 1));
        assert!(!cache.is_current("Choir", 4, 1));
    }

    /// #655: with a typing error in the library's name every note would read all
    /// the songs.
    #[test]
    fn a_table_counts_as_just_read_for_a_few_seconds() {
        let mut cache = AbleSetLibraryCache::default();
        assert!(!cache.just_read());
        cache.keep(read_at(1, "Hymnal"));
        assert!(cache.just_read());
        cache.last_updated = Some(Utc::now() - chrono::Duration::seconds(10));
        assert!(!cache.just_read());
    }

    // #655 F5b — RED (this commit): `summarize_mismatches` does not exist
    // yet. GREEN adds it and wires it into `refresh_ableset_cache`'s
    // logging, replacing the old per-mismatch WARN loop.

    #[test]
    fn summarize_mismatches_splits_gaps_from_title_disagreements() {
        let mismatches = vec![
            AbleSetTitleMismatch {
                number: "001".to_string(),
                ableset_title: "A".to_string(),
                presenter_title: String::new(), // gap
            },
            AbleSetTitleMismatch {
                number: "002".to_string(),
                ableset_title: String::new(), // gap
                presenter_title: "B".to_string(),
            },
            AbleSetTitleMismatch {
                number: "003".to_string(),
                ableset_title: "C".to_string(),
                presenter_title: "D".to_string(), // genuine disagreement
            },
        ];
        let summary = summarize_mismatches(&mismatches);
        assert_eq!(summary.total, 3);
        assert_eq!(summary.gaps, 2);
        assert_eq!(summary.title_disagreements, 1);
        assert_eq!(summary.sample.len(), 3);
    }

    #[test]
    fn summarize_mismatches_bounds_the_sample_to_five() {
        let mismatches: Vec<AbleSetTitleMismatch> = (0..10)
            .map(|i| AbleSetTitleMismatch {
                number: format!("{i:03}"),
                ableset_title: "A".to_string(),
                presenter_title: "B".to_string(),
            })
            .collect();
        let summary = summarize_mismatches(&mismatches);
        assert_eq!(summary.total, 10);
        assert_eq!(summary.sample.len(), 5, "the log sample must cap at 5");
    }

    // #655 F14 — RED (this commit): `build_ableset_entries` currently lets a
    // duplicate song number silently overwrite via `HashMap::insert` — no
    // error is set, so `error.expect(...)` below panics. GREEN detects the
    // collision and sets `error`.
    #[test]
    fn build_ableset_entries_reports_duplicate_song_numbers() {
        use presenter_core::PresentationSummary;

        let presentations = vec![
            PresentationSummary {
                id: PresentationId::new(),
                name: "017 First Song".to_string(),
            },
            PresentationSummary {
                id: PresentationId::new(),
                name: "017 Second Song".to_string(),
            },
        ];

        let (entries, _presenter_titles, error) = build_ableset_entries(presentations, 3);
        assert_eq!(
            entries.len(),
            1,
            "the colliding number resolves to exactly one entry"
        );
        let error = error.expect("a duplicate song number must set an error");
        assert!(
            error.contains("017") && error.contains("duplicate"),
            "error must name the colliding number: {error}"
        );
    }

    #[test]
    fn build_ableset_entries_reports_no_valid_prefix_when_none_collide() {
        use presenter_core::PresentationSummary;

        let presentations = vec![PresentationSummary {
            id: PresentationId::new(),
            name: "No Number Intro".to_string(),
        }];
        let (entries, _presenter_titles, error) = build_ableset_entries(presentations, 3);
        assert!(entries.is_empty());
        assert_eq!(error.as_deref(), Some("no presentations with valid prefix"));
    }
}
