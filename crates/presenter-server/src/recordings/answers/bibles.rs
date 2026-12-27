//! What the importer leaves for the study pages. The Slovak words are ours,
//! no licensed text.

use std::path::Path;

use presenter_core::bible::{
    BibleIngestionBatch, CrossReference, LexiconEntry, MarkupSegment, StudySource, VerseMarkup,
};
use presenter_core::{BiblePassage, BibleReference, BibleTranslation};
use presenter_persistence::{DatabaseSettings, Repository};

use crate::recordings::service::url_of;

const KJV: [(u16, &str); 3] = [
    (12, "And the great court round about was with three rows."),
    (13, "And king Solomon sent and fetched Hiram out of Tyre."),
    (14, "He worked in brass and cedar, an hundred cubits long."),
];
const SEB: [(u16, &str); 3] = [
    (12, "Okolo dvora boli tri rady."),
    (13, "Šalamún poslal po Chírama do Týru."),
    (14, "Robil s bronzom a s cédrom, sto lakťov."),
];

pub(super) async fn import(database: &Path) {
    let settings = DatabaseSettings::new(url_of(database));
    let repository = Repository::connect(&settings).await.unwrap();
    let kjv = BibleTranslation::new("eng-kjv", "King James Version", "en");
    let kjv = batch(kjv, "1 Kings", &KJV);
    let marked = kjv.with_markup(KJV.map(|(_, text)| hiram(text)).to_vec());
    let seb = BibleTranslation::new("slk-seb", "Slovenský ekumenický preklad", "sk");
    for batch in [marked.unwrap(), batch(seb, "1. Kráľov", &SEB)] {
        let written = repository.replace_bible_translation_passages(&batch);
        written.await.unwrap();
    }
    let entry = LexiconEntry {
        strongs: "H2438".to_string(),
        lemma: "חִירָם".to_string(),
        transliteration: "Chîyrâm".to_string(),
        definition: "Chiram, the name of two Tyrians".to_string(),
        kjv_renderings: "Hiram, Huram".to_string(),
        related: vec!["H2361".to_string()],
        ..LexiconEntry::default()
    };
    let strongs = source("strongs-hebrew");
    let written = repository.replace_bible_lexicon(&strongs, std::slice::from_ref(&entry));
    written.await.unwrap();
    let rows = [(14, 14, 9), (12, 13, 4)].map(|(verse, end, votes)| CrossReference {
        from_book: 11,
        from_chapter: 7,
        from_verse: 13,
        to_book: 11,
        to_chapter: 7,
        to_verse: verse,
        to_book_end: 11,
        to_chapter_end: 7,
        to_verse_end: end,
        votes,
    });
    let openbible = source("openbible-xref");
    let written = repository.replace_bible_cross_references(&openbible, &rows);
    written.await.unwrap();
    super::stories::store(&repository).await;
}

fn batch(translation: BibleTranslation, book: &str, verses: &[(u16, &str)]) -> BibleIngestionBatch {
    let passage = |(verse, text): &(u16, &str)| {
        let place = BibleReference::new_with_code(book, "1KI", 11, 7, *verse, *verse);
        BiblePassage::new(place.unwrap(), translation.clone(), text.to_string())
    };
    let passages = verses.iter().map(passage).collect();
    BibleIngestionBatch::new(translation.clone(), passages).unwrap()
}

/// The verse as one piece that carries Hiram's number.
fn hiram(text: &str) -> Option<VerseMarkup> {
    text.contains("Hiram").then(|| {
        VerseMarkup(vec![MarkupSegment {
            text: text.to_string(),
            strongs: vec!["H2438".to_string()],
            ..MarkupSegment::default()
        }])
    })
}

fn source(code: &str) -> StudySource {
    StudySource {
        code: code.to_string(),
        name: code.to_string(),
        license: "Public Domain".to_string(),
        source_digest: "test".to_string(),
    }
}
