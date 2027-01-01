//! The chapter recordings on the site box (#1051): `<key>.mp3` + `<key>.json`
//! (the verse starts) in one folder — kept for good (a recording is paid once,
//! owner 08.12), least recently used evicted only under an explicit size cap —
//! and `usage.json`, the characters sent to Soniox this month (never
//! evicted). Plain `std::fs`: the caller runs it on a blocking thread.

use std::collections::BTreeSet;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

use presenter_api::study::audio::VerseStart;
use serde::{Deserialize, Serialize};

const USAGE_FILE: &str = "usage.json";

/// The model of the recordings made before the file named it (#1213).
fn first_model() -> String {
    "tts-rt-v2".to_string()
}

/// Who speaks in a recording.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Speaker {
    pub voice: String,
    pub model: String,
}

/// What `<key>.json` holds, and what the other hall reads before the file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChapterTiming {
    pub voice: String,
    #[serde(default = "first_model")]
    pub model: String,
    pub duration: f64,
    pub characters: u64,
    pub verses: Vec<VerseStart>,
}

/// #1067: where the verses `from..=to` start and end in a chapter's file
/// (seconds; end `None` = the file's end): from the first verse with a
/// recording at or after `from`, to the next verse's start after `to`.
/// `None` for a reversed range or one with no recorded verse.
pub(super) fn range_times(verses: &[VerseStart], from: u16, to: u16) -> Option<(f64, Option<f64>)> {
    if from == 0 || to < from {
        return None;
    }
    let first = verses.iter().find(|v| v.verse >= from)?;
    if first.verse > to {
        return None;
    }
    let end = verses.iter().find(|v| v.verse > to).map(|v| v.start);
    Some((first.start, end))
}

/// The characters of one calendar month (`2026-12`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub(super) struct Usage {
    pub(super) month: String,
    pub(super) characters: u64,
}

impl Usage {
    /// This month's count: a stored count of another month starts over.
    pub(super) fn of_month(self, month: &str) -> Self {
        if self.month == month {
            self
        } else {
            Self {
                month: month.to_string(),
                characters: 0,
            }
        }
    }
}

/// A cache key is 64 hex characters (a sha256), nothing else ever reaches a path.
pub(super) fn is_key(key: &str) -> bool {
    key.len() == 64
        && key
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

#[derive(Debug, Clone)]
pub(super) struct AudioCache {
    dir: PathBuf,
    max_bytes: u64,
}

impl AudioCache {
    pub(super) fn new(dir: PathBuf, max_bytes: u64) -> Self {
        Self { dir, max_bytes }
    }

    #[cfg(test)]
    pub(super) fn dir(&self) -> &Path {
        &self.dir
    }

    fn path(&self, key: &str, extension: &str) -> PathBuf {
        self.dir.join(format!("{key}.{extension}"))
    }

    /// The timing of a stored chapter (its file is there too), marked as used.
    pub(super) fn timing(&self, key: &str) -> io::Result<Option<ChapterTiming>> {
        let json = self.path(key, "json");
        let mp3 = self.path(key, "mp3");
        let text = match fs::read_to_string(&json) {
            Ok(text) => text,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(err) => return Err(err),
        };
        if !mp3.is_file() {
            return Ok(None);
        }
        let Ok(timing) = serde_json::from_str(&text) else {
            return Ok(None);
        };
        touch(&mp3)?;
        Ok(Some(timing))
    }

    /// Who speaks in the stored recordings.
    pub(super) fn voices(&self) -> io::Result<BTreeSet<Speaker>> {
        let mut voices = BTreeSet::new();
        let files = match fs::read_dir(&self.dir) {
            Ok(files) => files,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(voices),
            Err(err) => return Err(err),
        };
        for file in files {
            let path = file?.path();
            let is_json = path
                .extension()
                .is_some_and(|extension| extension == "json");
            let named = path.file_stem().and_then(|name| name.to_str());
            if !is_json || !named.is_some_and(is_key) {
                continue;
            }
            // One that cannot be read says nothing, and the others still do.
            let text = fs::read(&path).unwrap_or_default();
            if let Ok(timing) = serde_json::from_slice::<ChapterTiming>(&text) {
                voices.insert(Speaker {
                    voice: timing.voice,
                    model: timing.model,
                });
            }
        }
        Ok(voices)
    }

    /// A stored recording's file, marked as used.
    pub(super) fn recording_path(&self, key: &str) -> io::Result<Option<PathBuf>> {
        let mp3 = self.path(key, "mp3");
        match touch(&mp3) {
            Ok(()) => Ok(Some(mp3)),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(err) => Err(err),
        }
    }

    #[cfg(test)]
    pub(super) fn recording(&self, key: &str) -> io::Result<Option<Vec<u8>>> {
        match self.recording_path(key)? {
            Some(path) => fs::read(path).map(Some),
            None => Ok(None),
        }
    }

    fn verse_path(&self, key: &str) -> PathBuf {
        self.dir.join("verses").join(format!("{key}.mp3"))
    }

    /// A verse already paid for a chapter that did not finish (#1051 review:
    /// a retry pays only the verses still missing).
    pub(super) fn verse_part(&self, key: &str) -> io::Result<Option<Vec<u8>>> {
        match fs::read(self.verse_path(key)) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(err) => Err(err),
        }
    }

    pub(super) fn store_verse_part(&self, key: &str, bytes: &[u8]) -> io::Result<()> {
        fs::create_dir_all(self.dir.join("verses"))?;
        write_whole(&self.verse_path(key), bytes)
    }

    /// The parts of a chapter now stored whole.
    pub(super) fn drop_verse_parts(&self, keys: &[String]) -> io::Result<()> {
        for key in keys {
            remove_if_there(&self.verse_path(key))?;
        }
        Ok(())
    }

    /// Stores a chapter (each file written whole, then renamed into place),
    /// then evicts the least recently used others past the cap. Answers the
    /// keys evicted.
    pub(super) fn store(
        &self,
        key: &str,
        mp3: &[u8],
        timing: &ChapterTiming,
    ) -> io::Result<Vec<String>> {
        fs::create_dir_all(&self.dir)?;
        let json = serde_json::to_vec(timing).map_err(io::Error::other)?;
        write_whole(&self.path(key, "mp3"), mp3)?;
        write_whole(&self.path(key, "json"), &json)?;
        self.evict(key)
    }

    /// Oldest recordings out until the folder fits the cap; `keep` stays. A cap
    /// of 0 = no cap (the default): nothing is ever evicted.
    fn evict(&self, keep: &str) -> io::Result<Vec<String>> {
        if self.max_bytes == 0 {
            return Ok(Vec::new());
        }
        let mut entries = Vec::new();
        let mut total = 0_u64;
        for entry in fs::read_dir(&self.dir)? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            let Some(key) = name.strip_suffix(".mp3").filter(|key| is_key(key)) else {
                continue;
            };
            let meta = entry.metadata()?;
            let json = fs::metadata(self.path(key, "json")).map_or(0, |m| m.len());
            let size = meta.len() + json;
            total += size;
            let used = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            entries.push((used, key.to_string(), size));
        }
        entries.sort();
        let mut evicted = Vec::new();
        for (_, key, size) in entries {
            if total <= self.max_bytes {
                break;
            }
            if key == keep {
                continue;
            }
            remove_if_there(&self.path(&key, "mp3"))?;
            remove_if_there(&self.path(&key, "json"))?;
            total = total.saturating_sub(size);
            evicted.push(key);
        }
        Ok(evicted)
    }

    pub(super) fn usage(&self, month: &str) -> io::Result<Usage> {
        match fs::read_to_string(self.dir.join(USAGE_FILE)) {
            // An unreadable count is no zero: the cap would be bypassed.
            Ok(text) => serde_json::from_str::<Usage>(&text)
                .map(|usage| usage.of_month(month))
                .map_err(|err| {
                    io::Error::new(io::ErrorKind::InvalidData, format!("usage.json: {err}"))
                }),
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                Ok(Usage::default().of_month(month))
            }
            Err(err) => Err(err),
        }
    }

    pub(super) fn save_usage(&self, usage: &Usage) -> io::Result<()> {
        fs::create_dir_all(&self.dir)?;
        let bytes = serde_json::to_vec(usage).map_err(io::Error::other)?;
        write_whole(&self.dir.join(USAGE_FILE), &bytes)
    }
}

/// Written beside `path` under a name nobody else writes to, then renamed: two
/// may store the same chapter at once.
fn write_whole(path: &Path, bytes: &[u8]) -> io::Result<()> {
    static WRITTEN: AtomicU64 = AtomicU64::new(0);
    let nth = WRITTEN.fetch_add(1, Ordering::Relaxed);
    let partial = path.with_extension(format!("{nth}.part"));
    let mut file = fs::File::create(&partial)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    fs::rename(&partial, path)
}

fn touch(path: &Path) -> io::Result<()> {
    fs::File::options()
        .write(true)
        .open(path)?
        .set_modified(SystemTime::now())
}

fn remove_if_there(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(err) if err.kind() != io::ErrorKind::NotFound => Err(err),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn key(n: u8) -> String {
        format!("{:064x}", n)
    }

    fn timing() -> ChapterTiming {
        ChapterTiming {
            model: "tts-rt-v2".to_string(),
            voice: "Adrian".to_string(),
            duration: 1.5,
            characters: 42,
            verses: vec![
                VerseStart {
                    verse: 1,
                    start: 0.0,
                },
                VerseStart {
                    verse: 2,
                    start: 0.9,
                },
            ],
        }
    }

    fn age(cache: &AudioCache, key: &str, seconds: u64) {
        let file = fs::File::options()
            .write(true)
            .open(cache.path(key, "mp3"))
            .unwrap();
        file.set_modified(SystemTime::now() - Duration::from_secs(seconds))
            .unwrap();
    }

    #[test]
    fn a_stored_chapter_reads_back() {
        let dir = tempfile::tempdir().unwrap();
        let cache = AudioCache::new(dir.path().join("audio"), 1 << 20);
        assert_eq!(cache.timing(&key(1)).unwrap(), None);
        assert!(cache
            .store(&key(1), b"mp3 bytes", &timing())
            .unwrap()
            .is_empty());
        assert_eq!(cache.timing(&key(1)).unwrap(), Some(timing()));
        assert_eq!(cache.recording(&key(1)).unwrap().unwrap(), b"mp3 bytes");
        assert_eq!(cache.recording(&key(2)).unwrap(), None);
    }

    /// Two asks may copy one chapter from the other hall at the same moment.
    #[test]
    fn a_chapter_stored_twice_at_once_is_whole() {
        let dir = tempfile::tempdir().unwrap();
        let cache = AudioCache::new(dir.path().to_path_buf(), 0);
        let mp3 = vec![7; 200_000];
        for n in 0..20 {
            std::thread::scope(|scope| {
                for _ in 0..4 {
                    scope.spawn(|| cache.store(&key(n), &mp3, &timing()).unwrap());
                }
            });
            assert_eq!(cache.timing(&key(n)).unwrap(), Some(timing()));
            assert!(cache.recording(&key(n)).unwrap().unwrap() == mp3, "{n}");
        }
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 40);
    }

    #[test]
    fn a_timing_without_its_file_is_no_hit() {
        let dir = tempfile::tempdir().unwrap();
        let cache = AudioCache::new(dir.path().to_path_buf(), 1 << 20);
        cache.store(&key(1), b"x", &timing()).unwrap();
        fs::remove_file(cache.path(&key(1), "mp3")).unwrap();
        assert_eq!(cache.timing(&key(1)).unwrap(), None);
    }

    #[test]
    fn the_least_recently_used_goes_first() {
        let dir = tempfile::tempdir().unwrap();
        let json_len = serde_json::to_vec(&timing()).unwrap().len() as u64;
        // Room for two recordings of 100 bytes, not three.
        let cache = AudioCache::new(dir.path().to_path_buf(), 2 * (100 + json_len));
        cache.store(&key(1), &[0; 100], &timing()).unwrap();
        cache.store(&key(2), &[0; 100], &timing()).unwrap();
        age(&cache, &key(1), 300);
        age(&cache, &key(2), 600);
        // Reading 2 makes it the newest: 1 is now the oldest.
        cache.recording(&key(2)).unwrap();
        let evicted = cache.store(&key(3), &[0; 100], &timing()).unwrap();
        assert_eq!(evicted, vec![key(1)]);
        assert!(cache.timing(&key(1)).unwrap().is_none());
        assert!(cache.timing(&key(2)).unwrap().is_some());
        assert!(cache.timing(&key(3)).unwrap().is_some());
    }

    #[test]
    fn the_new_recording_stays_even_over_the_cap() {
        let dir = tempfile::tempdir().unwrap();
        let cache = AudioCache::new(dir.path().to_path_buf(), 10);
        let evicted = cache.store(&key(1), &[0; 100], &timing()).unwrap();
        assert!(evicted.is_empty());
        assert!(cache.timing(&key(1)).unwrap().is_some());
    }

    #[test]
    fn no_cap_keeps_every_paid_recording() {
        let dir = tempfile::tempdir().unwrap();
        let cache = AudioCache::new(dir.path().to_path_buf(), 0);
        for n in 1..=5 {
            assert!(cache
                .store(&key(n), &[0; 1000], &timing())
                .unwrap()
                .is_empty());
        }
        for n in 1..=5 {
            assert!(cache.timing(&key(n)).unwrap().is_some());
        }
    }

    #[test]
    fn usage_counts_per_month_and_survives_eviction() {
        let dir = tempfile::tempdir().unwrap();
        let cache = AudioCache::new(dir.path().to_path_buf(), 10);
        assert_eq!(cache.usage("2026-12").unwrap().characters, 0);
        cache
            .save_usage(&Usage {
                month: "2026-12".to_string(),
                characters: 900,
            })
            .unwrap();
        cache.store(&key(1), &[0; 100], &timing()).unwrap();
        cache.store(&key(2), &[0; 100], &timing()).unwrap();
        assert_eq!(cache.usage("2026-12").unwrap().characters, 900);
        assert_eq!(
            cache.usage("2027-01").unwrap(),
            Usage {
                month: "2027-01".to_string(),
                characters: 0
            }
        );
    }

    #[test]
    fn an_unreadable_count_refuses_instead_of_starting_over() {
        let dir = tempfile::tempdir().unwrap();
        let cache = AudioCache::new(dir.path().to_path_buf(), 0);
        fs::write(dir.path().join(USAGE_FILE), "{broken").unwrap();
        assert_eq!(
            cache.usage("2026-12").unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
    }

    #[test]
    fn verse_parts_wait_for_their_chapter() {
        let dir = tempfile::tempdir().unwrap();
        let cache = AudioCache::new(dir.path().to_path_buf(), 0);
        assert_eq!(cache.verse_part(&key(1)).unwrap(), None);
        cache.store_verse_part(&key(1), b"part").unwrap();
        assert_eq!(cache.verse_part(&key(1)).unwrap().unwrap(), b"part");
        cache.drop_verse_parts(&[key(1), key(2)]).unwrap();
        assert_eq!(cache.verse_part(&key(1)).unwrap(), None);
    }

    #[test]
    fn only_lowercase_hex_keys_are_keys() {
        assert!(is_key(&key(0xab)));
        assert!(!is_key("../etc/passwd"));
        assert!(!is_key(&key(0xab).to_uppercase()));
        assert!(!is_key(&key(0xab)[1..]));
    }

    #[test]
    fn a_verse_range_runs_from_its_first_recorded_verse_to_the_next_verse() {
        let verses: Vec<VerseStart> = [(1, 0.0), (2, 3.0), (4, 6.0), (5, 8.0)]
            .into_iter()
            .map(|(verse, start)| VerseStart { verse, start })
            .collect();
        assert_eq!(range_times(&verses, 1, 1), Some((0.0, Some(3.0))));
        // Verse 3 has no recording: 2-3 runs to verse 4, 3-4 starts at verse 4.
        assert_eq!(range_times(&verses, 2, 3), Some((3.0, Some(6.0))));
        assert_eq!(range_times(&verses, 3, 4), Some((6.0, Some(8.0))));
        assert_eq!(range_times(&verses, 4, 5), Some((6.0, None)));
        assert_eq!(range_times(&verses, 3, 3), None);
        assert_eq!(range_times(&verses, 2, 1), None);
        assert_eq!(range_times(&verses, 6, 9), None);
        assert_eq!(range_times(&verses, 0, 2), None);
    }
}
