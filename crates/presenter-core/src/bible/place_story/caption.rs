//! Which photo captions say something to a reader (#1098).

/// What Commons descriptions start with when they describe the record, not
/// the photo: a contest's template, a scanned book, a catalogue line.
const BOILERPLATE: [&str; 5] = [
    "This is a photo of a place that is recognized",
    "This is a photo of a cultural heritage monument",
    "Identifier :",
    "Identifier:",
    "*",
];

/// What cameras and phones call their files.
const FILE_WORDS: [&str; 12] = [
    "img", "dsc", "dscn", "dscf", "dji", "pict", "foto", "mg", "wp", "jpg", "jpeg", "png",
];

/// The caption worth showing under a photo: `None` for boilerplate, a file
/// name, and a text without one word in Latin letters. Applied when a photo
/// is shown, so the stories already stored need no remake.
#[must_use]
pub fn photo_caption(raw: &str) -> Option<&str> {
    saying(raw, |part| is_word(part) && part.chars().all(is_latin))
}

/// The caption or video title worth translating (#1117): the same sieve for
/// a text of any alphabet.
#[must_use]
pub fn translatable(raw: &str) -> Option<&str> {
    saying(raw, is_word)
}

fn saying(raw: &str, word: impl Fn(&str) -> bool) -> Option<&str> {
    let text = raw.trim();
    if BOILERPLATE.iter().any(|start| text.starts_with(start)) {
        return None;
    }
    text.split(|c: char| !c.is_alphanumeric())
        .any(word)
        .then_some(text)
}

fn is_latin(c: char) -> bool {
    c < '\u{250}'
}

fn is_word(part: &str) -> bool {
    part.chars().count() >= 2
        && part.chars().all(char::is_alphabetic)
        && !FILE_WORDS.contains(&part.to_ascii_lowercase().as_str())
}

#[cfg(test)]
mod tests {
    use super::{photo_caption, translatable};

    // Captions of the photos stored on SNV on 22.12.2026 (Gibeon, Dan, City of David, Capernaum).
    #[test]
    fn a_caption_that_says_what_is_in_the_photo_stays() {
        for caption in [
            "well at El Jib",
            "Tel Dan",
            "Ur",
            "Die List der Gibeoniter",
            "Entrance to the Tel Dan Nature Reserve, 1 km in north direction from Kibbutz Dan.",
            "main staircase to Hezekiah's Tunnel המדרגות היורדות",
        ] {
            assert_eq!(photo_caption(caption), Some(caption));
        }
        assert_eq!(photo_caption("  Tel Dan \n"), Some("Tel Dan"));
    }

    const RECORDS: [&str; 13] = [
        "",
        "  ",
        "This is a photo of a place that is recognized as a heritage site by the Council for Conservation of Heritage Sites in Israel . The site's ID in Wiki Loves Monum",
        "Identifier : fromdantobeershe00newmuoft ( find matches ) Title : \"From Dan to Beersheba\"; or, The Land of promise",
        "* Colonel Wilson, ed.",
        "P1080405",
        "IMG_5895.JPG",
        "DSC 0042",
        "DJI_0042",
        "_MG_1234.JPG",
        "WP_20150101_001",
        "Foto 12",
        "This is a photo of a cultural heritage monument in Jordan, number 42",
    ];

    #[test]
    fn boilerplate_file_names_and_unreadable_captions_go() {
        for caption in RECORDS {
            assert_eq!(photo_caption(caption), None, "{caption}");
        }
        assert_eq!(photo_caption("שמורת טבע מקסימה עם 2 מסלולים"), None);
    }

    #[test]
    fn a_text_of_any_alphabet_is_translated_a_record_never() {
        for text in [
            "well at El Jib",
            "Die List der Gibeoniter",
            "שמורת טבע מקסימה עם 2 מסלולים",
            "مدينة صوعر القديمة",
            "Мегиддо",
            "伯利恒",
        ] {
            assert_eq!(translatable(text), Some(text));
        }
        for text in RECORDS {
            assert_eq!(translatable(text), None, "{text}");
        }
    }
}
