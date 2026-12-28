//! Token → sentence assembly for the guest's live transcript (#852 C3,
//! spec §22.6, plan Decision 7). Pure: the Soniox session feeds it one
//! [`TokenBatch`] per response and publishes what [`AssemblyOutput`] reports.
//!
//! - Final tokens append to the open sentence; non-final tokens are the live
//!   tail, replaced by every batch of the current connection.
//! - Sub-word tokens join as written (their own leading spaces); the first
//!   token of a sentence is left-trimmed.
//! - A sentence closes at `. ! ? …` (a closing quote or bracket allowed) when
//!   the NEXT final token starts a new word, at [`MAX_SENTENCE_WORDS`] (at a
//!   word boundary), at [`END_MARKER`] / [`FIN_MARKER`] or at [`flush`]; a
//!   pause alone never closes one. Markers are never text.
//! - Token times are per connection; session ms = `offset_ms` + token ms.
//! - Every closed sentence has its words with the time each was spoken (#1163),
//!   by the clock: session ms leave the silence out. A token that starts a word
//!   opens one, the others belong to the word before them, punctuation too.
//! - A batch of a connection older than the current one (a draining rollover
//!   connection) contributes its finals only.
//! - **Translation (#852, Soniox one-way to Slovak):** Soniox sends the
//!   translation as FINAL tokens (`translation_status: "translation"`) right
//!   after the final originals they translate, run by run — measured 08.12.2026
//!   on an English sermon: final originals and translations strictly
//!   alternate, a translation run follows its originals in ~50 ms, `finalize`
//!   answers the last translation before `<fin>`. So a SEGMENT = the final
//!   originals since the last translation token, and its translation = the
//!   translation tokens that follow them; a sentence's translation = the
//!   translations of every segment that touched it (a segment that runs into
//!   the next sentence gives its translation to both — alignment is per
//!   segment, never per word). A sentence that closes while its last segment
//!   is not translated yet is HELD until that segment's translation ended (the
//!   next final original, a marker, [`flush`]) or its end is [`HOLD_MAX_MS`]
//!   behind the newest word; usually it closes at the next word, which comes
//!   after the translation, so nothing waits. Non-final translation tokens
//!   (never seen) are ignored. A session without translation tokens never holds.
//!   A spoken token Soniox will not translate (`none`) joins no segment. A
//!   segment belongs to ONE connection: a final of another connection, or the
//!   end of the segment's connection, ends it without its translation (the
//!   dead connection's translation never comes; a draining connection's late
//!   one is dropped, never put on the new connection's words).
//!
//! [`flush`]: TranscriptAssembler::flush

use crate::listen::language::SpokenLanguage;
use crate::listen::ws::TranscriptSentence;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// Soniox's endpoint marker (only with endpoint detection).
pub const END_MARKER: &str = "<end>";
/// Soniox's answer to a `finalize` request (the silence gate, a rollover).
pub const FIN_MARKER: &str = "<fin>";
/// Songplayer's cap: a sentence closes at the next word boundary after this.
pub const MAX_SENTENCE_WORDS: usize = 20;
/// A closed sentence waits for its translation at most until a word this many
/// session ms after its end arrives.
pub const HOLD_MAX_MS: u64 = 3_000;
/// At most this many closed sentences wait for their translation; an older
/// one goes out without the rest of it.
pub const HELD_MAX: usize = 4;

/// From when to when something was said, in ms since 1970.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Spoken {
    pub start_ms: i64,
    pub end_ms: i64,
}

/// One word as it was said, its punctuation with it (#1163).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HeardWord {
    pub text: String,
    /// In ms since 1970, the clock the pictures of a recording have.
    pub start_ms: i64,
    pub end_ms: i64,
}

/// A sentence as it is stored: with its words, which the live pages do not get.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeptSentence {
    pub sentence: TranscriptSentence,
    pub words: Vec<HeardWord>,
}

/// One token as the provider sent it; times in ms of its connection.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct AsrToken {
    pub text: String,
    pub start_ms: Option<u64>,
    pub end_ms: Option<u64>,
    /// The same by the clock (#1163).
    pub spoken: Option<Spoken>,
    pub confidence: f32,
    pub is_final: bool,
    pub language: Option<String>,
    /// A translation token (`translation_status: "translation"`): the
    /// translation of the final originals before it (#852).
    pub is_translation: bool,
    /// A spoken token Soniox will NOT translate (`translation_status:
    /// "none"`, e.g. speech already in the target language): never part of a
    /// segment, so it never waits for a translation (#852).
    pub untranslated: bool,
}

/// One provider response.
#[derive(Debug, Clone, PartialEq)]
pub struct TokenBatch {
    /// Increasing per session: a reconnect or a rollover opens the next one.
    pub connection: u32,
    /// The session ms of the connection's first audio byte.
    pub offset_ms: u64,
    pub tokens: Vec<AsrToken>,
    pub received_at: DateTime<Utc>,
}

/// A sentence that will not change any more; times are session ms.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClosedSentence {
    pub text: String,
    pub start_ms: u64,
    pub end_ms: u64,
    pub closed_at: DateTime<Utc>,
    pub language: Option<String>,
    /// Its Slovak translation (#852), `None` when none came.
    pub translation: Option<String>,
    pub words: Vec<HeardWord>,
}

/// The open sentence: its final words and the live rest.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TailText {
    pub final_text: String,
    pub partial_text: String,
    pub start_ms: Option<u64>,
    /// Its first tagged token's language (Soniox language identification,
    /// #852 T1): the reader can hide the Slovak interpreter's words.
    pub language: Option<String>,
    /// The translation of its words so far (#852), `None` = none yet.
    pub translation: Option<String>,
    /// Where (byte offset into `final_text` + `partial_text`) its first
    /// token tagged Slovak starts (#1031 round 3): the interpreter heard on
    /// the guest's handheld. A reader that must not show his words cuts the
    /// tail there (`ws::TranscriptTail::without_slovak`).
    pub slovak_at: Option<usize>,
}

/// What one call changed.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct AssemblyOutput {
    pub closed: Vec<ClosedSentence>,
    /// `Some` = the tail changed (an empty tail = nothing open).
    pub tail: Option<TailText>,
}

/// `text` ends a sentence: `. ! ? …`, then optional closing quotes / `)`.
pub fn ends_sentence(text: &str) -> bool {
    text.trim_end()
        .trim_end_matches(['”', '"', '’', '\'', ')'])
        .ends_with(['.', '!', '?', '…'])
}

/// `text` opens with punctuation that belongs to the word before it.
fn attaches_to_previous(text: &str) -> bool {
    text.starts_with(['.', ',', ';', ':', '!', '?', '…', ')', '”', '"', '’', '\''])
}

fn session_ms(offset_ms: u64, ms: Option<u64>) -> Option<u64> {
    ms.map(|ms| offset_ms.saturating_add(ms))
}

#[derive(Debug, Default)]
struct OpenSentence {
    text: String,
    start_ms: Option<u64>,
    end_ms: u64,
    words: usize,
    heard: Vec<HeardWord>,
    language: Option<String>,
    /// Where its first Slovak-tagged token starts in `text`.
    slovak_at: Option<usize>,
    /// The connection of the last final appended.
    connection: Option<u32>,
    /// The newest connection with a final in this sentence.
    newest: Option<u32>,
    /// The translation of its segments so far.
    translation: String,
    /// It holds originals of the segment whose translation is still due.
    in_segment: bool,
}

impl OpenSentence {
    /// Add a token to the words. One without a time was said right after the
    /// word before it, or just now.
    fn hear(&mut self, token: &AsrToken, starts_word: bool, now: DateTime<Utc>) {
        let text = token.text.trim();
        if text.is_empty() {
            return;
        }
        let after = self.heard.last().map(|word| word.end_ms);
        match self.heard.last_mut().filter(|_| !starts_word) {
            Some(word) => {
                word.text.push_str(text);
                let end = token.spoken.map_or(word.end_ms, |spoken| spoken.end_ms);
                word.end_ms = word.end_ms.max(end);
            }
            None => {
                let at = after.unwrap_or_else(|| now.timestamp_millis());
                let spoken = token.spoken.unwrap_or(Spoken {
                    start_ms: at,
                    end_ms: at,
                });
                self.heard.push(HeardWord {
                    text: text.to_owned(),
                    start_ms: spoken.start_ms,
                    end_ms: spoken.end_ms,
                });
            }
        }
    }
}

/// A closed sentence waiting for the rest of its translation.
#[derive(Debug)]
struct Held {
    sentence: ClosedSentence,
    translation: String,
    in_segment: bool,
}

/// Turns token batches into closed sentences and a live tail. One per
/// transcription session: after [`flush`](Self::flush) the next session may
/// number its connections from the start again.
#[derive(Debug, Default)]
pub struct TranscriptAssembler {
    connection: u32,
    open: OpenSentence,
    /// The open sentence ends with sentence punctuation: the next final
    /// token decides (a new word closes it, a continuation like `5.13` not).
    pending_close: bool,
    /// The non-final tokens of the current connection's last batch.
    partial: String,
    partial_start_ms: Option<u64>,
    partial_language: Option<String>,
    /// Where the first Slovak-tagged token starts in `partial`.
    partial_slovak_at: Option<usize>,
    /// The newest session ms seen; a token without times takes it.
    last_ms: u64,
    reported: TailText,
    /// Closed sentences waiting for their segment's translation, oldest first.
    held: Vec<Held>,
    /// A translation token came after the last final original: the next final
    /// original starts a new segment.
    segment_translated: bool,
    /// The session sends translations (a translation token was seen).
    translating: bool,
    /// The connection whose originals the current segment holds.
    segment_connection: Option<u32>,
}

impl TranscriptAssembler {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn apply(&mut self, batch: TokenBatch) -> AssemblyOutput {
        let current = batch.connection >= self.connection;
        self.connection = self.connection.max(batch.connection);
        let mut closed = Vec::new();
        let mut partial = String::new();
        let mut partial_start_ms = None;
        let mut partial_language = None;
        let mut partial_slovak_at = None;
        for token in &batch.tokens {
            if token.text.is_empty() {
                continue;
            }
            if token.is_translation {
                if token.is_final && self.segment_connection == Some(batch.connection) {
                    self.push_translation(&token.text);
                }
                continue;
            }
            if token.text == END_MARKER || token.text == FIN_MARKER {
                // A late marker of a draining older connection never closes
                // a sentence that already holds a newer connection's words.
                let ours = self.open.newest.is_none_or(|c| c <= batch.connection);
                if token.is_final && ours {
                    self.release_held(&mut closed);
                    self.close_into(&mut closed, batch.received_at, false);
                }
                continue;
            }
            if token.is_final {
                self.push_final(token, &batch, &mut closed);
            } else if current {
                if partial_start_ms.is_none() {
                    partial_start_ms = session_ms(batch.offset_ms, token.start_ms);
                }
                if partial_language.is_none() {
                    partial_language.clone_from(&token.language);
                }
                if partial_slovak_at.is_none()
                    && SpokenLanguage::tags_slovak(token.language.as_deref())
                {
                    partial_slovak_at = Some(partial.len());
                }
                partial.push_str(&token.text);
            }
        }
        if current {
            self.partial = partial;
            self.partial_start_ms = partial_start_ms;
            self.partial_language = partial_language;
            self.partial_slovak_at = partial_slovak_at;
        }
        AssemblyOutput {
            closed,
            tail: self.tail_change(),
        }
    }

    /// A connection ended (close, reconnect, rollover): its live tail goes
    /// (the resend recreates it), its finals stay in the open sentence.
    pub fn connection_ended(&mut self, connection: u32) -> AssemblyOutput {
        if connection >= self.connection {
            self.clear_partial();
        }
        let mut closed = Vec::new();
        if self.segment_connection == Some(connection) {
            // Its translation will never come: the waiting sentences go out.
            self.end_segment(&mut closed);
        }
        AssemblyOutput {
            closed,
            tail: self.tail_change(),
        }
    }

    /// The session ended: the open sentence closes, the tail empties and the
    /// connection numbering starts again.
    pub fn flush(&mut self, at: DateTime<Utc>) -> AssemblyOutput {
        let mut closed = Vec::new();
        self.release_held(&mut closed);
        self.close_into(&mut closed, at, false);
        self.segment_translated = false;
        self.segment_connection = None;
        self.clear_partial();
        self.connection = 0;
        self.last_ms = 0;
        AssemblyOutput {
            closed,
            tail: self.tail_change(),
        }
    }

    fn push_final(
        &mut self,
        token: &AsrToken,
        batch: &TokenBatch,
        closed: &mut Vec<ClosedSentence>,
    ) {
        let spaced = token.text.starts_with(char::is_whitespace)
            || self.open.text.ends_with(char::is_whitespace);
        // A connection's first token carries no leading space: a final of
        // another connection than the open sentence's last one starts a word.
        let other_connection = self.open.connection.is_some_and(|c| c != batch.connection)
            && !attaches_to_previous(&token.text);
        let starts_word = spaced || other_connection;
        if self.segment_translated
            || self
                .segment_connection
                .is_some_and(|c| c != batch.connection)
        {
            self.end_segment(closed);
        }
        let token_start = session_ms(batch.offset_ms, token.start_ms).unwrap_or(self.last_ms);
        self.release_stale(token_start, closed);
        if !self.open.text.is_empty()
            && starts_word
            && (self.pending_close || self.open.words >= MAX_SENTENCE_WORDS)
        {
            self.close_into(closed, batch.received_at, true);
        }
        let text = if self.open.text.is_empty() {
            token.text.trim_start()
        } else {
            token.text.as_str()
        };
        if text.is_empty() {
            return;
        }
        if (self.open.text.is_empty() || starts_word) && !text.trim().is_empty() {
            self.open.words += 1;
        }
        if !self.open.text.is_empty() && other_connection && !spaced {
            self.open.text.push(' ');
        }
        let start = session_ms(batch.offset_ms, token.start_ms)
            .or(session_ms(batch.offset_ms, token.end_ms))
            .unwrap_or(self.last_ms);
        let end = session_ms(batch.offset_ms, token.end_ms).unwrap_or(start);
        self.last_ms = self.last_ms.max(end);
        self.open.start_ms.get_or_insert(start);
        self.open.end_ms = self.open.end_ms.max(end);
        if self.open.language.is_none() {
            self.open.language.clone_from(&token.language);
        }
        if self.open.slovak_at.is_none() && SpokenLanguage::tags_slovak(token.language.as_deref()) {
            self.open.slovak_at = Some(self.open.text.len());
        }
        self.open.hear(token, starts_word, batch.received_at);
        self.open.connection = Some(batch.connection);
        self.open.newest = self.open.newest.max(Some(batch.connection));
        if !token.untranslated {
            self.open.in_segment = true;
            self.segment_connection = Some(batch.connection);
        }
        self.open.text.push_str(text);
        self.pending_close = ends_sentence(&self.open.text);
    }

    /// Close the open sentence. `may_hold`: it waits when its last segment's
    /// translation is still due, and behind every sentence already waiting
    /// (the order never changes); a marker or a flush never holds.
    fn close_into(&mut self, closed: &mut Vec<ClosedSentence>, at: DateTime<Utc>, may_hold: bool) {
        let open = std::mem::take(&mut self.open);
        self.pending_close = false;
        let text = open.text.trim_end();
        if text.is_empty() {
            return;
        }
        let sentence = ClosedSentence {
            text: text.to_owned(),
            start_ms: open.start_ms.unwrap_or(open.end_ms),
            end_ms: open.end_ms,
            closed_at: at,
            language: open.language,
            translation: None,
            words: open.heard,
        };
        let due = self.translating && open.in_segment && !self.segment_translated;
        if may_hold && (due || !self.held.is_empty()) {
            self.held.push(Held {
                sentence,
                translation: open.translation,
                in_segment: open.in_segment,
            });
            if self.held.len() > HELD_MAX {
                let oldest = self.held.remove(0);
                closed.push(finish(oldest.sentence, &oldest.translation));
            }
            return;
        }
        closed.push(finish(sentence, &open.translation));
    }

    /// A final translation token: its text belongs to every sentence holding
    /// originals of the current segment.
    fn push_translation(&mut self, text: &str) {
        self.translating = true;
        self.segment_translated = true;
        if self.open.in_segment {
            self.open.translation.push_str(text);
        }
        for held in self.held.iter_mut().filter(|h| h.in_segment) {
            held.translation.push_str(text);
        }
    }

    /// A final original after translation tokens: the segment is translated,
    /// every waiting sentence goes out and a new segment begins.
    fn end_segment(&mut self, closed: &mut Vec<ClosedSentence>) {
        self.segment_translated = false;
        self.segment_connection = None;
        self.open.in_segment = false;
        self.release_held(closed);
    }

    fn release_held(&mut self, closed: &mut Vec<ClosedSentence>) {
        for held in self.held.drain(..) {
            closed.push(finish(held.sentence, &held.translation));
        }
    }

    /// Waiting sentences that ended [`HOLD_MAX_MS`] before `now_ms` go out
    /// (oldest first, so the order stays).
    fn release_stale(&mut self, now_ms: u64, closed: &mut Vec<ClosedSentence>) {
        let stale = self
            .held
            .iter()
            .take_while(|h| h.sentence.end_ms.saturating_add(HOLD_MAX_MS) <= now_ms)
            .count();
        for held in self.held.drain(..stale) {
            closed.push(finish(held.sentence, &held.translation));
        }
    }

    fn clear_partial(&mut self) {
        self.partial.clear();
        self.partial_start_ms = None;
        self.partial_language = None;
        self.partial_slovak_at = None;
    }

    fn tail_change(&mut self) -> Option<TailText> {
        let mut partial_text = if self.open.text.is_empty() {
            self.partial.trim_start().to_owned()
        } else {
            self.partial.clone()
        };
        // The partial's Slovak mark, moved like its text.
        let mut partial_slovak_at = self
            .partial_slovak_at
            .map(|at| at.saturating_sub(self.partial.len() - partial_text.len()));
        // The current connection's tail after another connection's finals.
        let other_connection = self.open.connection.is_some_and(|c| c != self.connection);
        if other_connection
            && !partial_text.is_empty()
            && !partial_text.starts_with(char::is_whitespace)
            && !attaches_to_previous(&partial_text)
            && !self.open.text.ends_with(char::is_whitespace)
        {
            partial_text.insert(0, ' ');
            partial_slovak_at = partial_slovak_at.map(|at| at + 1);
        }
        let slovak_at = self
            .open
            .slovak_at
            .or_else(|| partial_slovak_at.map(|at| self.open.text.len() + at));
        let tail = TailText {
            final_text: self.open.text.clone(),
            partial_text,
            start_ms: self.open.start_ms.or(self.partial_start_ms),
            language: self
                .open
                .language
                .clone()
                .or_else(|| self.partial_language.clone()),
            translation: translation_text(&self.open.translation),
            slovak_at,
        };
        if tail == self.reported {
            return None;
        }
        self.reported = tail.clone();
        Some(tail)
    }
}

/// A sentence's translation as shown: trimmed, `None` when empty.
fn translation_text(translation: &str) -> Option<String> {
    let text = translation.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

fn finish(mut sentence: ClosedSentence, translation: &str) -> ClosedSentence {
    sentence.translation = translation_text(translation);
    sentence
}

#[cfg(test)]
mod tests;
