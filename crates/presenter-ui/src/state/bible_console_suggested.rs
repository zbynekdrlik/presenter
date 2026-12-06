//! "Návrhy AI" (#852 C4, spec §7.4): a verse heard from the mics as the
//! console's preview target, and the card's lines. Pure — host-tested.

use presenter_core::bible::resolver::{segment_label, BookRef, Segment};
use presenter_core::listen::detect::suggestions::SuggestionDto;

use super::bible_console::PreviewTarget;

/// The note of §7.3 for a KJV-numbered reference.
pub const NUMBERING_NOTE: &str = "číslovanie sa môže líšiť";

pub fn suggestion_target(item: &SuggestionDto) -> PreviewTarget {
    let segment = match (item.verse_start, item.verse_end) {
        (Some(first), last) => Segment::verses(item.chapter, first, last.unwrap_or(first)),
        (None, _) => Segment::whole(item.chapter),
    };
    PreviewTarget {
        book: BookRef {
            code: item.book_code.clone(),
            number: item.book_number,
            name: item.book.clone(),
        },
        label: segment_label(&item.book, &segment),
        segment,
    }
}

/// `počul som: „…turn with me to John 3:16…“ (mic 1)`.
pub fn heard_line(item: &SuggestionDto) -> String {
    format!("počul som: „{}“ ({})", item.heard, item.mic_label)
}

/// The card's key: a refreshed card (new words heard, now shown, fused, a
/// new text, speaker or hearing time, #1043) renders again.
pub fn suggestion_key(item: &SuggestionDto) -> String {
    format!(
        "{}:{}:{:?}:{}:{}:{}:{}:{:?}-{:?}:{:?}:{}:{}",
        item.id,
        item.label,
        item.confidence,
        item.heard,
        item.already_shown,
        item.mic_label,
        item.numbering_may_differ,
        item.verse_start,
        item.verse_end,
        item.speaker,
        item.text,
        item.detected_at.timestamp_millis()
    )
}

/// What identifies one hearing of a card: a republished list (an expiry, a
/// show that marked it) must not show the same hearing again.
pub type HearingKey = (u64, chrono::DateTime<chrono::Utc>);

/// The interpreter's Bible area (#852 T3 seam `show_detected`): the newest
/// card when it is a NEW hearing since `last`, as (reference with the
/// translation's short code, text in the main translation, the §7.3 note).
pub fn newest_for_interpreter(
    items: &[SuggestionDto],
    last: Option<HearingKey>,
) -> Option<(HearingKey, String, String, Option<String>)> {
    let newest = items.first()?;
    let key = (newest.id, newest.detected_at);
    if last == Some(key) {
        return None;
    }
    let short = presenter_core::bible::sermon::translation_short_code(&newest.translation_code);
    let note = newest
        .numbering_may_differ
        .then(|| NUMBERING_NOTE.to_string());
    Some((
        key,
        format!("{} ({short})", newest.label),
        newest.text.clone(),
        note,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{TimeZone, Utc};
    use presenter_core::listen::detect::Confidence;

    fn item(verses: Option<(u16, u16)>) -> SuggestionDto {
        let at = Utc
            .with_ymd_and_hms(2026, 11, 29, 10, 0, 0)
            .single()
            .unwrap();
        SuggestionDto {
            id: 3,
            book_code: "JHN".to_string(),
            book_number: 43,
            book: "Ján".to_string(),
            chapter: 3,
            verse_start: verses.map(|v| v.0),
            verse_end: verses.map(|v| v.1),
            label: "Ján 3:16".to_string(),
            text: "Lebo tak Boh miloval svet".to_string(),
            translation_code: "slk-seb".to_string(),
            confidence: Confidence::Medium,
            heard: "…turn with me to John three sixteen…".to_string(),
            mic_ids: vec!["dante-mic-1".to_string()],
            mic_label: "mic 1".to_string(),
            language: Some("en".to_string()),
            numbering_may_differ: false,
            already_shown: false,
            detected_at: at,
            expires_at: at,
            speaker: None,
        }
    }

    #[test]
    fn a_suggestion_previews_its_own_book_and_verses() {
        let target = suggestion_target(&item(Some((16, 18))));
        assert_eq!(target.book.code, "JHN");
        assert_eq!(target.book.number, 43);
        assert_eq!(target.segment, Segment::verses(3, 16, 18));
        assert_eq!(target.label, "Ján 3:16-18");
    }

    #[test]
    fn a_chapter_suggestion_previews_the_whole_chapter() {
        let target = suggestion_target(&item(None));
        assert_eq!(target.segment, Segment::whole(3));
        assert_eq!(target.label, "Ján 3");
    }

    #[test]
    fn the_heard_line_quotes_the_words_and_names_the_mic() {
        assert_eq!(
            heard_line(&item(Some((16, 16)))),
            "počul som: „…turn with me to John three sixteen…“ (mic 1)"
        );
    }

    #[test]
    fn the_interpreter_gets_each_new_hearing_once_with_its_note() {
        let mut card = item(Some((16, 16)));
        let (key, reference, text, note) = newest_for_interpreter(&[card.clone()], None).unwrap();
        assert_eq!(reference, "Ján 3:16 (SEB)");
        assert_eq!(text, "Lebo tak Boh miloval svet");
        assert_eq!(note, None);
        // The same hearing republished (marked shown, an expiry): nothing.
        card.already_shown = true;
        assert!(newest_for_interpreter(&[card.clone()], Some(key)).is_none());
        // Heard again, now with differing numbering: shown again, with the note.
        card.detected_at += chrono::Duration::seconds(5);
        card.numbering_may_differ = true;
        let (_, _, _, note) = newest_for_interpreter(&[card], Some(key)).unwrap();
        assert_eq!(note.as_deref(), Some(NUMBERING_NOTE));
        assert!(newest_for_interpreter(&[], None).is_none());
    }

    #[test]
    fn a_card_shown_since_has_another_key() {
        let before = item(Some((16, 16)));
        let mut after = before.clone();
        after.already_shown = true;
        assert_ne!(suggestion_key(&before), suggestion_key(&after));
    }

    #[test]
    fn a_new_hearing_text_or_speaker_renders_the_card_again() {
        let before = item(Some((16, 16)));
        let mut heard_again = before.clone();
        heard_again.detected_at = before.detected_at + chrono::Duration::seconds(90);
        assert_ne!(
            suggestion_key(&before),
            suggestion_key(&heard_again),
            "its 'pred N min' must restart (#1043)"
        );
        let mut named = before.clone();
        named.speaker = Some(presenter_core::listen::ai_tips::Speaker::Guest);
        assert_ne!(suggestion_key(&before), suggestion_key(&named));
        let mut read = before.clone();
        read.text = "Iný text verša".into();
        assert_ne!(suggestion_key(&before), suggestion_key(&read));
    }
}
