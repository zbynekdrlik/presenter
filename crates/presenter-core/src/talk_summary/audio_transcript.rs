//! A talk without captions (#1080): the speech-to-text transcript of its audio
//! (Soniox async, `stt-async-v6`) as the same timed lines the captions give, so
//! the rest of the summary (paragraphs → the model) does not care where the
//! text came from.
//!
//! Measured 14.12.2026 against TED's human captions (iG9CE55wbtY, 20 min):
//! YouTube's automatic captions 12.0 % word error, Soniox `stt-async-v6`
//! 8.1 % (the ticket's finding comment has the numbers).

use serde::{Deserialize, Serialize};

use super::CaptionLine;

/// A new line starts at a word once the open line spans this long.
pub const LINE_SECONDS: u32 = 5;

/// One token of Soniox's transcript (`GET /v1/transcriptions/{id}/transcript`):
/// a piece of a word, a leading space where a new word starts.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct SttToken {
    pub text: String,
    #[serde(default)]
    pub start_ms: u64,
    /// `translation` tokens (never asked for here) are left out.
    #[serde(default)]
    pub translation_status: Option<String>,
}

/// Soniox's transcript body.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct SttTranscript {
    #[serde(default)]
    pub tokens: Vec<SttToken>,
}

/// Where a summary's text came from.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TranscriptSource {
    /// The video's English captions (manual, else YouTube's automatic ones).
    #[default]
    Captions,
    /// No captions: the transcript of the video's audio.
    Audio,
}

/// Tokens → timed lines: a line starts at the first token of a word once the
/// open line spans [`LINE_SECONDS`]; whitespace is tidied, empty lines go.
pub fn token_lines(tokens: &[SttToken]) -> Vec<CaptionLine> {
    let mut lines: Vec<CaptionLine> = Vec::new();
    for token in tokens
        .iter()
        .filter(|token| token.translation_status.as_deref() != Some("translation"))
    {
        let start_s = u32::try_from(token.start_ms / 1000).unwrap_or(u32::MAX);
        let new_word = token.text.starts_with(char::is_whitespace);
        match lines.last_mut() {
            Some(open) if !(new_word && start_s >= open.start_s.saturating_add(LINE_SECONDS)) => {
                open.text.push_str(&token.text);
            }
            _ => lines.push(CaptionLine {
                start_s,
                text: token.text.clone(),
            }),
        }
    }
    lines
        .into_iter()
        .map(|line| CaptionLine {
            start_s: line.start_s,
            text: line.text.split_whitespace().collect::<Vec<_>>().join(" "),
        })
        .filter(|line| !line.text.is_empty())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn token(text: &str, start_ms: u64) -> SttToken {
        SttToken {
            text: text.into(),
            start_ms,
            translation_status: None,
        }
    }

    #[test]
    fn words_join_into_lines_of_about_five_seconds() {
        let tokens = [
            token("Where", 1_000),
            token(" there", 1_400),
            token(" is", 2_000),
            token(" no", 3_000),
            token(" vis", 6_200),
            token("ion", 6_500),
            token(" the", 9_000),
            token(" people", 12_100),
            token(" per", 13_000),
            token("ish.", 13_200),
        ];
        let lines = token_lines(&tokens);
        assert_eq!(
            lines,
            vec![
                CaptionLine {
                    start_s: 1,
                    text: "Where there is no".into()
                },
                CaptionLine {
                    start_s: 6,
                    text: "vision the".into()
                },
                CaptionLine {
                    start_s: 12,
                    text: "people perish.".into()
                },
            ]
        );
    }

    #[test]
    fn a_word_is_never_split_across_lines() {
        // "ion" starts 6 s after the line, but it is not a new word.
        let lines = token_lines(&[token("vis", 0), token("ion", 6_000), token(" ok", 6_100)]);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].text, "vision");
        assert_eq!(lines[1].text, "ok");
    }

    #[test]
    fn translation_tokens_and_blank_lines_are_left_out() {
        let mut translated = token(" ahoj", 500);
        translated.translation_status = Some("translation".into());
        let lines = token_lines(&[token(" ", 0), translated, token(" hi", 9_000)]);
        assert_eq!(
            lines,
            vec![CaptionLine {
                start_s: 9,
                text: "hi".into()
            }]
        );
    }

    #[test]
    fn the_transcript_body_parses_and_an_old_summary_reads_as_captions() {
        let body: SttTranscript = serde_json::from_str(
            r#"{"id":"x","text":"Hi","tokens":[{"text":"Hi","start_ms":120,"end_ms":300,"confidence":0.9}]}"#,
        )
        .unwrap();
        assert_eq!(body.tokens, vec![token("Hi", 120)]);
        assert_eq!(TranscriptSource::default(), TranscriptSource::Captions);
        assert_eq!(
            serde_json::to_string(&TranscriptSource::Audio).unwrap(),
            "\"audio\""
        );
    }
}
