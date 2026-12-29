//! HTTP client for Tyndale's NLT API (#826).
//!
//! `GET {base}/api/passages?ref=<Book>.<ch>.<start>-<end>&version=NLT&key=<key>`
//! returns one HTML page per range. Limits: the anonymous key `TEST` allows
//! ≤50 verses per request and ≤500 requests per day; a registered key ≤500
//! verses and ≤5000 requests. A chapter is therefore asked for in whole
//! fifties (1-50, 51-100, …), whatever verses of it are wanted, and each fifty
//! is kept in memory: a passage, its whole chapter and every step in it are one
//! request. The API CLAMPS an out-of-range request (verses past the end of a
//! chapter come back as the chapter's last verse, a missing chapter as the
//! book's last chapter), so every page is filtered to the requested range.
//!
//! After the API was UNREACHABLE (timeout, no connection) the client fails
//! fast for `UNREACHABLE_BACKOFF`, so with the venue's internet down a load
//! with an NLT secondary degrades at once instead of waiting out the timeout
//! on every passage.
//!
//! The request URL carries the API key: it is never logged, and transport
//! errors are reported without their URL.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use super::books::nlt_book_abbreviation;
use super::cache::{ChunkCache, ChunkKey};
use super::parse::{parse_verses, NltVerse};
use super::{RemoteBibleError, LOG_TARGET};
use presenter_core::BibleReference;
use presenter_kit::Env;

/// Tyndale's NLT API.
const DEFAULT_API_URL: &str = "https://api.nlt.to";
/// The anonymous key (≤50 verses per request, ≤500 requests per day).
const DEFAULT_API_KEY: &str = "TEST";
/// Verses per request: the anonymous limit, which a registered key also accepts.
pub(super) const MAX_VERSES_PER_REQUEST: u16 = 50;
/// Longest range one fetch requests (Psalm 119, the longest chapter, has 176
/// verses) — bounds the request count of a nonsense range like `1-9999`.
pub(super) const MAX_VERSES_PER_FETCH: u16 = 200;
/// Bound on one API request, connect to last body byte.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
/// Cached chunks (≤50 verses each), least recently used evicted first.
const CACHE_CAPACITY: usize = 256;
/// How long requests fail fast after the API was unreachable.
const UNREACHABLE_BACKOFF: Duration = Duration::from_secs(30);

/// Where and how the client talks to the API.
#[derive(Clone)]
pub struct NltConfig {
    pub(super) base_url: String,
    pub(super) api_key: String,
    pub(super) timeout: Duration,
    pub(super) unreachable_backoff: Duration,
}

impl NltConfig {
    /// `PRESENTER_NLT_API_URL` (default `https://api.nlt.to`; tests point it
    /// at a mock) and `PRESENTER_NLT_API_KEY` (default `TEST`, anonymous).
    pub fn read(env: &Env) -> Self {
        Self {
            base_url: env.text_or("PRESENTER_NLT_API_URL", DEFAULT_API_URL),
            api_key: env.text_or("PRESENTER_NLT_API_KEY", DEFAULT_API_KEY),
            timeout: REQUEST_TIMEOUT,
            unreachable_backoff: UNREACHABLE_BACKOFF,
        }
    }

    /// A mock API at `base_url`, with the anonymous key.
    #[cfg(any(test, feature = "test-helpers"))]
    pub fn for_test(base_url: &str, timeout: Duration) -> Self {
        Self {
            base_url: base_url.to_string(),
            api_key: DEFAULT_API_KEY.to_string(),
            timeout,
            unreachable_backoff: UNREACHABLE_BACKOFF,
        }
    }
}

/// One for the whole server: it is asked by all and its verses are kept.
pub(crate) struct NltClient {
    http: reqwest::Client,
    config: NltConfig,
    cache: Mutex<ChunkCache>,
    /// Until when requests fail fast (set by an unreachable API).
    unreachable_until: Mutex<Option<Instant>>,
}

impl NltClient {
    pub(crate) fn new(config: NltConfig) -> Self {
        tracing::info!(
            target: LOG_TARGET,
            api_url = %config.base_url,
            anonymous_key = config.api_key == DEFAULT_API_KEY,
            "NLT: eng-nlt is served on demand from the NLT API"
        );
        Self {
            http: reqwest::Client::new(),
            config,
            cache: Mutex::new(ChunkCache::new(CACHE_CAPACITY)),
            unreachable_until: Mutex::new(None),
        }
    }

    /// The NLT's verses of `at` in the book `book_code`, in order.
    /// Empty when the book is outside the canon or the range lies past the
    /// end of the chapter (the repository's "no rows" answer). An error when
    /// the API cannot be reached or answers without any verse.
    pub(crate) async fn fetch_verses(
        &self,
        book_code: &str,
        at: &BibleReference,
    ) -> Result<Vec<NltVerse>, RemoteBibleError> {
        let Some(abbreviation) = nlt_book_abbreviation(book_code) else {
            tracing::debug!(target: LOG_TARGET, book_code, "NLT: book outside the canon — no verses");
            return Ok(Vec::new());
        };
        let start = at.verse_start.max(1);
        let end = at
            .verse_end
            .min(start.saturating_add(MAX_VERSES_PER_FETCH - 1));
        let mut verses = Vec::new();
        for (from, to) in whole_fifties(start, end) {
            let key = ChunkKey {
                book_code: book_code.trim().to_ascii_uppercase(),
                chapter: at.chapter,
                verse_start: from,
                verse_end: to,
            };
            let chunk = self
                .fetch_chunk(key, &api_reference(abbreviation, at.chapter, from, to))
                .await?;
            if chunk.is_empty() {
                // The chapter ended before `from`; later chunks are empty too.
                break;
            }
            let wanted = chunk
                .iter()
                .filter(|verse| (start..=end).contains(&verse.verse));
            verses.extend(wanted.cloned());
        }
        Ok(verses)
    }

    async fn fetch_chunk(
        &self,
        key: ChunkKey,
        reference: &str,
    ) -> Result<Arc<Vec<NltVerse>>, RemoteBibleError> {
        let cached = self.lock_cache().get(&key);
        if let Some(verses) = cached {
            tracing::debug!(target: LOG_TARGET, reference, verses = verses.len(), "NLT cache hit");
            return Ok(verses);
        }
        if let Some(retry_in) = self.backoff_remaining() {
            tracing::debug!(
                target: LOG_TARGET,
                reference,
                ?retry_in,
                "NLT API was unreachable — failing fast"
            );
            return Err(RemoteBibleError::Backoff {
                reference: reference.to_string(),
                retry_secs: retry_in.as_secs().max(1),
            });
        }
        tracing::debug!(target: LOG_TARGET, reference, "NLT cache miss");
        let fetched = self.request(&key, reference).await;
        self.note_reachability(&fetched);
        let verses = Arc::new(fetched?);
        self.lock_cache().insert(key, Arc::clone(&verses));
        Ok(verses)
    }

    /// Time left in the fail-fast pause, if one is running.
    fn backoff_remaining(&self) -> Option<Duration> {
        let until = (*self.lock_unreachable())?;
        until.checked_duration_since(Instant::now())
    }

    /// An unreachable API starts the fail-fast pause; any answer ends it.
    fn note_reachability(&self, fetched: &Result<Vec<NltVerse>, RemoteBibleError>) {
        let mut until = self.lock_unreachable();
        match fetched {
            Err(err) if err.is_unreachable() => {
                *until = Instant::now().checked_add(self.config.unreachable_backoff);
            }
            _ => *until = None,
        }
    }

    /// The cache lock is never held across an `.await`; a poisoned lock still
    /// holds a consistent cache (every mutation is a single push/pop).
    fn lock_cache(&self) -> MutexGuard<'_, ChunkCache> {
        self.cache.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Same discipline as [`Self::lock_cache`]; never held with it.
    fn lock_unreachable(&self) -> MutexGuard<'_, Option<Instant>> {
        self.unreachable_until
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// One logged API request for `key`'s range.
    async fn request(
        &self,
        key: &ChunkKey,
        reference: &str,
    ) -> Result<Vec<NltVerse>, RemoteBibleError> {
        let started = Instant::now();
        let answer = self.request_page(reference).await;
        let elapsed_ms = started.elapsed().as_millis() as u64;
        let (status, page) = match answer {
            Ok(answer) => answer,
            Err(err) => {
                let status = match &err {
                    RemoteBibleError::Status { status, .. } => Some(*status),
                    _ => None,
                };
                tracing::warn!(target: LOG_TARGET, reference, ?status, elapsed_ms, error = %err, "NLT API request failed");
                return Err(err);
            }
        };
        let parsed = parse_verses(&page);
        if parsed.is_empty() {
            let err = RemoteBibleError::NoVerses {
                reference: reference.to_string(),
            };
            tracing::warn!(
                target: LOG_TARGET,
                reference,
                status,
                elapsed_ms,
                body_bytes = page.len(),
                error = %err,
                "NLT API request failed"
            );
            return Err(err);
        }
        let verses = in_range(parsed, key);
        tracing::info!(
            target: LOG_TARGET,
            reference,
            verses = verses.len(),
            status,
            elapsed_ms,
            "NLT API request"
        );
        Ok(verses)
    }

    /// The HTTP status (always a success status) and the page body.
    async fn request_page(&self, reference: &str) -> Result<(u16, String), RemoteBibleError> {
        let url = format!(
            "{}/api/passages",
            self.config.base_url.trim_end_matches('/')
        );
        let response = self
            .http
            .get(url)
            .query(&[
                ("ref", reference),
                ("version", "NLT"),
                ("key", self.config.api_key.as_str()),
            ])
            .timeout(self.config.timeout)
            .send()
            .await
            .map_err(|err| self.transport_error(reference, err))?;
        let status = response.status();
        if !status.is_success() {
            return Err(RemoteBibleError::Status {
                reference: reference.to_string(),
                status: status.as_u16(),
            });
        }
        let page = response
            .text()
            .await
            .map_err(|err| self.transport_error(reference, err))?;
        Ok((status.as_u16(), page))
    }

    fn transport_error(&self, reference: &str, err: reqwest::Error) -> RemoteBibleError {
        if err.is_timeout() {
            RemoteBibleError::Timeout {
                reference: reference.to_string(),
                timeout: self.config.timeout,
            }
        } else {
            RemoteBibleError::Network {
                reference: reference.to_string(),
                detail: describe(err),
            }
        }
    }
}

/// `err` WITHOUT its URL (the URL carries the API key), plus its causes.
fn describe(err: reqwest::Error) -> String {
    let err = err.without_url();
    let mut text = err.to_string();
    let mut source = std::error::Error::source(&err);
    while let Some(cause) = source {
        text.push_str(": ");
        text.push_str(&cause.to_string());
        source = std::error::Error::source(cause);
    }
    text
}

/// The page's verses that belong to `key`'s chapter and range.
fn in_range(page: Vec<NltVerse>, key: &ChunkKey) -> Vec<NltVerse> {
    page.into_iter()
        .filter(|verse| {
            verse.chapter == key.chapter && (key.verse_start..=key.verse_end).contains(&verse.verse)
        })
        .collect()
}

/// The API's `ref` for one chunk: `1Jn.1.1-50`.
pub(super) fn api_reference(abbreviation: &str, chapter: u16, start: u16, end: u16) -> String {
    format!("{abbreviation}.{chapter}.{start}-{end}")
}

/// The fifties of a chapter that hold the verses `start..=end`.
pub(super) fn whole_fifties(start: u16, end: u16) -> Vec<(u16, u16)> {
    let size = MAX_VERSES_PER_REQUEST;
    let fifty_of = |verse: u16| verse.max(1).saturating_sub(1) / size;
    let first_verse = |fifty: u16| fifty * size + 1;
    (fifty_of(start)..=fifty_of(end))
        .take_while(|_| start <= end)
        .map(|fifty| {
            let from = first_verse(fifty);
            (from, from.saturating_add(size - 1))
        })
        .collect()
}
