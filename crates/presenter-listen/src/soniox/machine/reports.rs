//! The connection reports: connected, responses, closes, failed connects
//! and what each error class does (#852 C3-4).

use presenter_core::listen::transcript::{AsrToken, Spoken};

use super::super::wire::{classify, classify_close, classify_status, to_tokens, ErrorClass};
use super::*;

impl SonioxCore {
    pub(super) fn on_connected(&mut self, conn: u32, at: Instant, out: &mut Vec<Action>) {
        let (offset_ms, kind) = match self.phase {
            Phase::Connecting {
                id,
                offset_ms,
                kind,
            } if id == conn => (offset_ms, kind),
            _ => return,
        };
        self.phase = Phase::Live(Live {
            id: conn,
            offset_ms,
            connected_at: at,
            last_response_at: at,
            audio_since_response_ms: 0,
            gate: None,
        });
        for frame in self.resend_frames(offset_ms) {
            let ms = frame_ms(&frame);
            self.send_audio(frame, ms, out);
        }
        let onset_ms = self.sent_end_ms;
        self.pending_ms = 0;
        for frame in std::mem::take(&mut self.pending) {
            self.send_new(frame, out);
        }
        self.next_usage_at.get_or_insert(at + USAGE_EVERY);
        if self.speaking(at) {
            if kind == ConnectKind::Lazy {
                self.onset = Some((at, onset_ms));
            }
            self.set_state(TranscriptionState::Streaming, None, out);
        } else {
            self.gate(at, out);
        }
    }

    pub(super) fn on_response(
        &mut self,
        conn: u32,
        resp: SonioxResponse,
        at: Instant,
        received_at: DateTime<Utc>,
        out: &mut Vec<Action>,
    ) {
        if self.drained(conn, resp.finished, out) {
            return;
        }
        let Some(live) = self.live_mut().filter(|live| live.id == conn) else {
            return;
        };
        live.last_response_at = at;
        live.audio_since_response_ms = 0;
        let offset_ms = live.offset_ms;
        if let Some(error) = &resp.error {
            let text = format!("Soniox chyba {}", error.describe());
            self.on_error(classify(error), text, at, out);
            return;
        }
        self.backoff_step = 0;
        let mut tokens = to_tokens(&resp);
        for token in &mut tokens {
            token.spoken = self.spoken(token, offset_ms, (at, received_at));
        }
        let fin = self.take_tokens(conn, offset_ms, tokens, at, received_at, out);
        if fin {
            if let Some(covered) = self.finalizes.pop_front() {
                self.confirm(covered);
            }
        }
        if resp.finished {
            self.on_finished(at, out);
        } else if fin && matches!(self.phase, Phase::Rolling { .. }) {
            self.switch_rollover(at, true, out);
        }
    }

    /// When a token was spoken: `now` is the same moment on both clocks. Its
    /// length is its own, so a word before a pause does not end after it.
    fn spoken(
        &self,
        token: &AsrToken,
        offset_ms: u64,
        now: (Instant, DateTime<Utc>),
    ) -> Option<Spoken> {
        let start = token.start_ms?;
        let heard = self.clock.heard(offset_ms.saturating_add(start))?;
        let ago = ms_i64(now.0.saturating_duration_since(heard));
        let start_ms = now.1.timestamp_millis().saturating_sub(ago);
        let length = token.end_ms.unwrap_or(start).saturating_sub(start);
        Some(Spoken {
            start_ms,
            end_ms: start_ms.saturating_add(ms_i64(Duration::from_millis(length))),
        })
    }

    /// Emits the batch; returns whether it holds `<fin>`.
    pub(super) fn take_tokens(
        &mut self,
        conn: u32,
        offset_ms: u64,
        tokens: Vec<AsrToken>,
        at: Instant,
        received_at: DateTime<Utc>,
        out: &mut Vec<Action>,
    ) -> bool {
        let mut fin = false;
        let mut onset_heard = false;
        for token in &tokens {
            if token.text == FIN_MARKER {
                fin = true;
            }
            if token.text == FIN_MARKER || token.text == END_MARKER || token.is_translation {
                continue;
            }
            // Only a word of the onset's own audio answers it (not the
            // late finals of speech before a gate, not a resend).
            if let (Some((_, onset_ms)), Some(start)) = (self.onset, token.start_ms) {
                onset_heard |= offset_ms.saturating_add(start) >= onset_ms;
            }
            if token.is_final {
                self.stats.tokens_final += 1;
                if let Some(end) = token.end_ms {
                    self.confirm(offset_ms.saturating_add(end));
                }
            }
        }
        if let Some((sent_at, _)) = self.onset.filter(|_| onset_heard) {
            self.onset = None;
            out.push(Action::Onset {
                latency_ms: ms_u32(at.saturating_duration_since(sent_at)),
            });
        }
        if !tokens.is_empty() {
            out.push(Action::Emit(TokenBatch {
                connection: conn,
                offset_ms,
                tokens,
                received_at,
            }));
        }
        fin
    }

    /// `finished: true` on the active connection.
    pub(super) fn on_finished(&mut self, at: Instant, out: &mut Vec<Action>) {
        match self.phase {
            Phase::Stopping { .. } => self.finish(None, None, at, out),
            Phase::Rolling { .. } => self.switch_rollover(at, false, out),
            _ => self.lose(at, Retry::Now, None, out),
        }
    }

    pub(super) fn on_closed(
        &mut self,
        conn: u32,
        code: Option<u16>,
        reason: &str,
        at: Instant,
        out: &mut Vec<Action>,
    ) {
        if self.drained(conn, true, out) || self.active_id() != Some(conn) {
            return;
        }
        if matches!(self.phase, Phase::Stopping { .. }) {
            self.finish(None, None, at, out);
            return;
        }
        let class = code.map_or(ErrorClass::Unknown, |code| classify_close(code, reason));
        let error = match code {
            Some(code) => format!("Soniox zatvoril spojenie ({code}) \"{reason}\""),
            None => format!("spojenie so Soniox sa prerušilo \"{reason}\""),
        };
        self.on_error(class, error, at, out);
    }

    pub(super) fn on_connect_failed(
        &mut self,
        conn: u32,
        status: Option<u16>,
        error: &str,
        at: Instant,
        out: &mut Vec<Action>,
    ) {
        if !matches!(self.phase, Phase::Connecting { id, .. } if id == conn) {
            return;
        }
        let class = classify_status(status);
        let error = format!("pripojenie k Soniox zlyhalo \"{error}\"");
        self.on_error(class, error, at, out);
    }

    pub(super) fn on_error(
        &mut self,
        class: ErrorClass,
        error: String,
        at: Instant,
        out: &mut Vec<Action>,
    ) {
        if matches!(self.phase, Phase::Stopping { .. }) {
            self.finish(None, None, at, out);
            return;
        }
        match class.stop_reason() {
            Some(reason) => self.finish(Some(reason), Some(error), at, out),
            None if class == ErrorClass::TooLong => {
                self.lose(at, Retry::Now, Some(error), out);
            }
            None => self.lose(at, Retry::Backoff, Some(error), out),
        }
    }

    /// A report of a draining connection: `true` = handled (ignored, or
    /// its end aborts the task).
    pub(super) fn drained(&mut self, conn: u32, ended: bool, out: &mut Vec<Action>) -> bool {
        let Some(index) = self.draining.iter().position(|(id, _)| *id == conn) else {
            return false;
        };
        if ended {
            self.draining.swap_remove(index);
            out.push(Action::Drop { conn });
        }
        true
    }
}
