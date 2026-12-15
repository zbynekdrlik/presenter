//! The `GET /listen/ws` wire (#852 C3, spec §4, plan Decision 8): on connect
//! ONE [`ListenWsMessage::Snapshot`], then `sentence` / `tail` / `session`
//! messages. Shared by the server, presenter-ui and the E2E assertions, so the
//! JSON shape lives here once.

use crate::listen::transcription::MicTranscription;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// One closed sentence of a mic's transcript; times are session ms.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptSentence {
    /// Increasing per process, never reused.
    pub id: u64,
    pub mic_id: String,
    pub text: String,
    pub start_ms: u64,
    pub end_ms: u64,
    pub closed_at: DateTime<Utc>,
    pub language: Option<String>,
    /// Its Slovak translation (#852, Soniox one-way translation), shown when
    /// the interpreter taps one of its words; absent = none (translation off,
    /// an older server, a sentence stored before).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub translation: Option<String>,
}

/// The open sentence of a mic: its final words and the live (non-final) rest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptTail {
    pub mic_id: String,
    pub final_text: String,
    pub partial_text: String,
    pub updated_at: DateTime<Utc>,
    /// The open sentence's language (#852 T1; absent from an older server).
    #[serde(default)]
    pub language: Option<String>,
    /// The open sentence's start (session ms): the closed sentence keeps it as
    /// its `startMs`, so a word tapped in the tail finds its sentence (#852).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_ms: Option<u64>,
    /// The translation of its words so far (#852).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub translation: Option<String>,
    /// Where its first Slovak-tagged word starts (byte offset into
    /// `finalText` + `partialText`, #1031 round 3); absent = none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slovak_at: Option<usize>,
}

impl TranscriptTail {
    /// The tail as the interpreter may see it (#1031 round 3, ROZHODNUTÉ
    /// 15.12.2026): cut where its first Slovak-tagged word starts, so the
    /// interpreter's words heard on the guest's handheld are never appended
    /// to the guest's English. A prefix: the byte offsets of the words kept
    /// (tap-a-word) stay those of the whole sentence.
    pub fn without_slovak(mut self) -> Self {
        let Some(at) = self.slovak_at.take() else {
            return self;
        };
        let final_len = self.final_text.len();
        if at <= final_len {
            truncate_at(&mut self.final_text, at);
            self.partial_text.clear();
            let kept = self.final_text.trim_end().len();
            self.final_text.truncate(kept);
        } else {
            truncate_at(&mut self.partial_text, at - final_len);
            let kept = self.partial_text.trim_end().len();
            self.partial_text.truncate(kept);
        }
        self
    }
}

/// Cut `text` at `at` bytes, never inside a character (an offset inside one
/// keeps the text before it).
fn truncate_at(text: &mut String, at: usize) {
    let mut at = at.min(text.len());
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    text.truncate(at);
}

/// What a reader gets first: the newest sentences, every tail and every
/// mic's session state.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptSnapshot {
    pub sentences: Vec<TranscriptSentence>,
    pub tails: Vec<TranscriptTail>,
    pub sessions: Vec<MicTranscription>,
}

/// One message on `/listen/ws`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ListenWsMessage {
    Snapshot { snapshot: TranscriptSnapshot },
    Sentence { sentence: TranscriptSentence },
    Tail { tail: TranscriptTail },
    Session { session: MicTranscription },
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::listen::language::SpokenLanguage;
    use crate::listen::transcription::{OffReason, TranscriptionState};
    use chrono::TimeZone;
    use serde_json::{json, Value};

    fn at() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 11, 22, 9, 30, 5)
            .single()
            .unwrap()
    }

    fn sentence() -> TranscriptSentence {
        TranscriptSentence {
            id: 7,
            mic_id: "guest".into(),
            text: "Turn with me to John 3:16.".into(),
            start_ms: 61_200,
            end_ms: 63_450,
            closed_at: at(),
            language: Some("en".into()),
            translation: None,
        }
    }

    fn tail() -> TranscriptTail {
        TranscriptTail {
            mic_id: "guest".into(),
            final_text: "For God so".into(),
            partial_text: " loved the".into(),
            updated_at: at(),
            language: Some("en".into()),
            start_ms: None,
            translation: None,
            slovak_at: None,
        }
    }

    #[test]
    fn a_translated_sentence_and_tail_carry_it_and_an_older_one_has_none() {
        let mut translated = sentence();
        translated.translation = Some("Otvorte so mnou Jána 3:16.".into());
        let value = encode(&ListenWsMessage::Sentence {
            sentence: translated.clone(),
        });
        assert_eq!(
            value["sentence"]["translation"],
            "Otvorte so mnou Jána 3:16."
        );
        assert_eq!(
            decode(value),
            ListenWsMessage::Sentence {
                sentence: translated
            }
        );
        let mut open = tail();
        open.start_ms = Some(61_200);
        open.translation = Some("Lebo Boh tak".into());
        let value = encode(&ListenWsMessage::Tail { tail: open.clone() });
        assert_eq!(value["tail"]["startMs"], 61_200);
        assert_eq!(value["tail"]["translation"], "Lebo Boh tak");
        assert_eq!(decode(value), ListenWsMessage::Tail { tail: open });
        let older = decode(json!({"type": "sentence", "sentence": sentence_json()}));
        assert_eq!(
            older,
            ListenWsMessage::Sentence {
                sentence: sentence()
            },
            "no translation field = none"
        );
    }

    /// #1031 round 3: the interpreter's view of a tail ends where its first
    /// Slovak-tagged word starts (a prefix: tapped word offsets stay valid).
    #[test]
    fn without_slovak_cuts_the_tail_where_the_slovak_starts() {
        // "For God so" + " loved the"
        assert_eq!(tail().without_slovak(), tail(), "no mark = unchanged");
        let mut in_partial = tail();
        in_partial.slovak_at = Some("For God so loved".len());
        let cut = in_partial.without_slovak();
        assert_eq!(cut.final_text, "For God so");
        assert_eq!(cut.partial_text, " loved");
        assert_eq!(cut.slovak_at, None);
        let mut in_final = tail();
        in_final.slovak_at = Some("For God ".len());
        let cut = in_final.without_slovak();
        assert_eq!(cut.final_text, "For God");
        assert_eq!(cut.partial_text, "");
        let mut all = tail();
        all.slovak_at = Some(0);
        let cut = all.without_slovak();
        assert!(cut.final_text.is_empty() && cut.partial_text.is_empty());
        let mut past = tail();
        past.slovak_at = Some(500);
        assert_eq!(past.without_slovak().partial_text, " loved the");
        // an offset inside a character never splits it
        let mut multibyte = tail();
        multibyte.final_text = "Áno".into();
        multibyte.partial_text = String::new();
        multibyte.slovak_at = Some(1);
        assert_eq!(multibyte.without_slovak().final_text, "");
    }

    #[test]
    fn a_tail_carries_its_slovak_mark_and_an_older_one_has_none() {
        let mut marked = tail();
        marked.slovak_at = Some(10);
        let value = encode(&ListenWsMessage::Tail {
            tail: marked.clone(),
        });
        assert_eq!(value["tail"]["slovakAt"], 10);
        assert_eq!(decode(value), ListenWsMessage::Tail { tail: marked });
        let older = decode(json!({"type": "tail", "tail": tail_json()}));
        assert_eq!(older, ListenWsMessage::Tail { tail: tail() });
    }

    fn session() -> MicTranscription {
        MicTranscription {
            mic_id: "guest".into(),
            state: TranscriptionState::Reconnecting,
            reason: Some(OffReason::TooManyConnections),
            error: Some("Služba prepisu nedostupná".into()),
            audio_ms_today: 120_000,
            connected_ms_today: 180_000,
            cap_ms: 14_400_000,
            cost_usd_today: 0.006,
            connections: 2,
            reconnects: 1,
            latency_last_ms: Some(640),
            latency_p50_ms: Some(700),
            latency_p90_ms: None,
            spoken_language: Some(SpokenLanguage::Foreign),
            guest: true,
        }
    }

    fn sentence_json() -> Value {
        json!({"id": 7, "micId": "guest", "text": "Turn with me to John 3:16.", "startMs": 61200,
               "endMs": 63450, "closedAt": "2026-11-22T09:30:05Z", "language": "en"})
    }

    fn tail_json() -> Value {
        json!({"micId": "guest", "finalText": "For God so", "partialText": " loved the",
               "updatedAt": "2026-11-22T09:30:05Z", "language": "en"})
    }

    fn session_json() -> Value {
        json!({"micId": "guest", "state": "reconnecting", "reason": "tooManyConnections",
               "error": "Služba prepisu nedostupná", "audioMsToday": 120000,
               "connectedMsToday": 180000, "capMs": 14400000, "costUsdToday": 0.006,
               "connections": 2, "reconnects": 1, "latencyLastMs": 640, "latencyP50Ms": 700,
               "latencyP90Ms": null, "spokenLanguage": "foreign",
               "guest": true})
    }

    fn encode(message: &ListenWsMessage) -> Value {
        serde_json::to_value(message).unwrap()
    }

    fn decode(value: Value) -> ListenWsMessage {
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn a_sentence_message_has_the_shared_shape() {
        let message = ListenWsMessage::Sentence {
            sentence: sentence(),
        };
        let expected = json!({"type": "sentence", "sentence": sentence_json()});
        assert_eq!(encode(&message), expected);
        assert_eq!(decode(expected), message);
    }

    #[test]
    fn a_tail_message_has_the_shared_shape() {
        let message = ListenWsMessage::Tail { tail: tail() };
        let expected = json!({"type": "tail", "tail": tail_json()});
        assert_eq!(encode(&message), expected);
        assert_eq!(decode(expected), message);
    }

    #[test]
    fn a_tail_without_a_language_still_decodes() {
        let mut older = tail_json();
        older.as_object_mut().unwrap().remove("language");
        let decoded = decode(json!({"type": "tail", "tail": older}));
        let ListenWsMessage::Tail { tail } = decoded else {
            panic!("a tail message");
        };
        assert_eq!(tail.language, None);
        assert_eq!(tail.final_text, "For God so");
    }

    #[test]
    fn a_session_message_has_the_shared_shape() {
        let message = ListenWsMessage::Session { session: session() };
        let expected = json!({"type": "session", "session": session_json()});
        assert_eq!(encode(&message), expected);
        assert_eq!(decode(expected), message);
    }

    #[test]
    fn a_snapshot_message_has_the_shared_shape() {
        let snapshot = TranscriptSnapshot {
            sentences: vec![sentence()],
            tails: vec![tail()],
            sessions: vec![session()],
        };
        let message = ListenWsMessage::Snapshot { snapshot };
        let expected = json!({"type": "snapshot", "snapshot": {"sentences": [sentence_json()], "tails": [tail_json()], "sessions": [session_json()]}});
        assert_eq!(encode(&message), expected);
        assert_eq!(decode(expected), message);
    }

    #[test]
    fn an_empty_snapshot_and_an_off_session_serialise_plainly() {
        let message = ListenWsMessage::Snapshot {
            snapshot: TranscriptSnapshot::default(),
        };
        let expected =
            json!({"type": "snapshot", "snapshot": {"sentences": [], "tails": [], "sessions": []}});
        assert_eq!(encode(&message), expected);
        assert_eq!(decode(expected), message);
        let off = MicTranscription {
            mic_id: "guest".into(),
            reason: Some(OffReason::NoKey),
            ..MicTranscription::default()
        };
        let value = serde_json::to_value(&off).unwrap();
        assert_eq!(value["state"], "off");
        assert_eq!(value["reason"], "noKey");
    }

    #[test]
    fn a_session_names_its_mics_spoken_language_and_an_older_one_none() {
        let mut older = session_json();
        let _removed = older.as_object_mut().unwrap().remove("spokenLanguage");
        let decoded: MicTranscription = serde_json::from_value(older).unwrap();
        assert_eq!(decoded.spoken_language, None, "an older server sends none");
        let slovak = MicTranscription {
            spoken_language: Some(SpokenLanguage::Slovak),
            ..MicTranscription::default()
        };
        let value = serde_json::to_value(&slovak).unwrap();
        assert_eq!(value["spokenLanguage"], "slovak");
        assert_eq!(
            serde_json::to_value(MicTranscription::default()).unwrap()["spokenLanguage"],
            Value::Null
        );
    }

    #[test]
    fn a_session_says_whether_the_column_follows_its_mic_and_an_older_one_no() {
        // #1031 round 2: `guest` = the mic chosen as the guest preacher's
        let mut older = session_json();
        let _removed = older.as_object_mut().unwrap().remove("guest");
        let decoded: MicTranscription = serde_json::from_value(older).unwrap();
        assert!(!decoded.guest, "an older server chooses no guest mic");
        assert_eq!(
            serde_json::to_value(MicTranscription::default()).unwrap()["guest"],
            Value::Bool(false)
        );
    }

    #[test]
    fn every_state_and_reason_has_a_camel_case_name() {
        let states = [
            (TranscriptionState::Off, "off"),
            (TranscriptionState::Armed, "armed"),
            (TranscriptionState::Connecting, "connecting"),
            (TranscriptionState::Streaming, "streaming"),
            (TranscriptionState::Gated, "gated"),
            (TranscriptionState::Parked, "parked"),
            (TranscriptionState::Reconnecting, "reconnecting"),
            (TranscriptionState::Stopped, "stopped"),
        ];
        for (state, name) in states {
            assert_eq!(serde_json::to_value(state).unwrap(), name);
        }
        let reasons = [
            (OffReason::Disabled, "disabled"),
            (OffReason::NoGuestMic, "noGuestMic"),
            (OffReason::GuestMicMissing, "guestMicMissing"),
            (OffReason::NoKey, "noKey"),
            (OffReason::CapReached, "capReached"),
            (OffReason::OverrideOff, "overrideOff"),
            (OffReason::Auth, "auth"),
            (OffReason::Payment, "payment"),
            (OffReason::Refused, "refused"),
            (OffReason::TooManyConnections, "tooManyConnections"),
            (OffReason::NoDemand, "noDemand"),
        ];
        for (reason, name) in reasons {
            assert_eq!(serde_json::to_value(reason).unwrap(), name);
            let back: OffReason = serde_json::from_value(Value::from(name)).unwrap();
            assert_eq!(back, reason);
        }
    }
}
