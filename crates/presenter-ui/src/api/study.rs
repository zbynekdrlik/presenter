//! The study page's reads (#851). [`load_chapter`] is the ONE place a chapter
//! is fetched; every verse read of the server goes through `bible_source`, so
//! the NLT arrives here like any other translation.

use std::collections::VecDeque;

use presenter_core::bible::people::{Family, PersonYears, Sex};
use presenter_core::bible::place_story::{
    CaptionTexts, PersonStory, PlaceArticle, PlaceScene, QuestionList,
};
use presenter_core::bible::places::{PlaceFact, PlacePhoto, PlaceVerse};
use presenter_core::bible::text_refs::ArticleLinks;
use presenter_core::bible::VerseMarkup;
use serde::Deserialize;

use super::{delete_json_refusal, get_json_detail, post_json_refusal, put_json_refusal, ApiError};
use crate::state::study::StudyVerse;
use crate::state::study_word::OCCURRENCES_PAGE;

/// The last chapters kept in memory (spec §6.3).
const CACHED_CHAPTERS: usize = 30;
/// The most cross-references the server answers for a verse.
const MAX_CROSS_REFERENCES: u32 = 500;

/// A chapter next to another (`prev` / `next` of the answer).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChapterPlace {
    pub book_code: String,
    pub chapter: u16,
}

/// One chapter of one translation, as the reader shows it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ChapterText {
    /// The name this translation gives the book.
    pub book: String,
    pub verses: Vec<StudyVerse>,
    /// The chapters before and after, across book bounds (the interpreter's
    /// reader walks them, #1042; the study page has its own structures).
    #[serde(default)]
    pub prev: Option<ChapterPlace>,
    #[serde(default)]
    pub next: Option<ChapterPlace>,
}

/// Every verse of a chapter. An empty `verses` = this translation does not
/// have the chapter. A failure carries the server's message ("NLT nedostupné…").
pub async fn load_chapter(
    translation: &str,
    book_code: &str,
    chapter: u16,
) -> Result<ChapterText, ApiError> {
    get_json_detail(&chapter_path(translation, book_code, chapter)).await
}

/// A reading plan, every passage bound to its translation (#1067).
pub async fn load_reading_plan(
    id: &str,
) -> Result<presenter_core::bible::reading_plan::BoundPlan, ApiError> {
    get_json_detail(&format!("/bible/study/plans/{}", urlencoding::encode(id))).await
}

fn chapter_path(translation: &str, book_code: &str, chapter: u16) -> String {
    format!(
        "/bible/study/chapter?translation={}&book_code={}&chapter={chapter}",
        urlencoding::encode(translation),
        urlencoding::encode(book_code),
    )
}

/// A passage that shares a theme with a verse (OpenBible.info).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrossReference {
    pub label: String,
    pub book_code: String,
    pub chapter: u16,
    pub verse: u16,
    pub chapter_end: u16,
    pub verse_end: u16,
    pub votes: i32,
    pub text: String,
    /// Whose text this is, when the asked translation has none here.
    #[serde(default)]
    pub fallback_translation: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct CrossReferences {
    pub total: usize,
    pub items: Vec<CrossReference>,
}

/// All the cross-references of a verse, the most voted first.
pub async fn load_cross_references(
    translation: &str,
    book_code: &str,
    (chapter, verse): (u16, u16),
) -> Result<CrossReferences, ApiError> {
    get_json_detail(&crossrefs_path(translation, book_code, chapter, verse)).await
}

fn crossrefs_path(translation: &str, book_code: &str, chapter: u16, verse: u16) -> String {
    format!(
        "/bible/study/crossrefs?translation={}&book_code={}&chapter={chapter}&verse={verse}&limit={MAX_CROSS_REFERENCES}",
        urlencoding::encode(translation),
        urlencoding::encode(book_code),
    )
}

/// A Bible place's sheet (#1048): `GET /bible/study/places/{id}`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaceDetail {
    pub id: String,
    pub name: String,
    pub english: String,
    pub kind: String,
    pub facts: Vec<PlaceFact>,
    /// `[longitude, latitude]`; none = no location known.
    #[serde(default)]
    pub lonlat: Option<[f64; 2]>,
    #[serde(default)]
    pub sure: Option<bool>,
    #[serde(default)]
    pub radius: Option<u32>,
    #[serde(default)]
    pub today: Option<String>,
    #[serde(default)]
    pub photos: Vec<PlacePhoto>,
    #[serde(default)]
    pub wikidata: Option<String>,
    pub verses: Vec<PlaceVerse>,
    pub source: String,
}

/// The place with its verses numbered as `translation` numbers them (#1052).
pub async fn load_place(id: &str, translation: &str) -> Result<PlaceDetail, ApiError> {
    get_json_detail(&format!(
        "/bible/study/places/{}?translation={}",
        urlencoding::encode(id),
        urlencoding::encode(translation)
    ))
    .await
}

/// A person's sheet (#1102): `GET /bible/study/people/{id}`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersonDetail {
    pub id: String,
    pub name: String,
    pub sex: Sex,
    #[serde(default)]
    pub other_names: Vec<String>,
    #[serde(default)]
    pub role: Option<String>,
    #[serde(default)]
    pub tribe: Option<String>,
    #[serde(default)]
    pub years: Option<PersonYears>,
    pub family: Family,
    pub verses: Vec<PlaceVerse>,
    pub source: String,
}

fn person_path(id: &str, part: &str, translation: &str) -> String {
    format!(
        "/bible/study/people/{}{part}?translation={}",
        urlencoding::encode(id),
        urlencoding::encode(translation)
    )
}

/// The person with their verses numbered as `translation` numbers them.
pub async fn load_person(id: &str, translation: &str) -> Result<PersonDetail, ApiError> {
    get_json_detail(&person_path(id, "", translation)).await
}

/// The stored AI text on the person.
pub async fn load_person_story(
    id: &str,
    translation: &str,
) -> Result<StoryView<PersonStory>, ApiError> {
    get_json_detail(&person_path(id, "/story", translation)).await
}

/// Make (or, `update`, remake) it; answers at once.
pub async fn start_person_story(
    id: &str,
    translation: &str,
    update: bool,
) -> Result<StoryView<PersonStory>, ApiError> {
    post_json_refusal(
        &with_update(person_path(id, "/story", translation), update),
        &serde_json::json!({}),
    )
    .await
}

/// A Strong's entry and how many KJV verses use it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WordEntry {
    pub strongs: String,
    pub lemma: String,
    pub transliteration: String,
    pub pronunciation: String,
    pub definition: String,
    pub derivation: String,
    pub kjv_renderings: String,
    pub occurrence_count: u64,
}

/// One Strong's entry. A 404 = no such entry on this box.
pub async fn load_word_entry(strongs: &str) -> Result<WordEntry, ApiError> {
    get_json_detail(&lexicon_path(strongs)).await
}

fn lexicon_path(strongs: &str) -> String {
    format!("/bible/study/lexicon/{}", urlencoding::encode(strongs))
}

/// A verse using a number. Its markup marks the words.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Occurrence {
    pub book_code: String,
    pub book: String,
    pub chapter: u16,
    pub verse: u16,
    pub text: String,
    #[serde(default)]
    pub markup: Option<VerseMarkup>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BookCount {
    pub book_code: String,
    pub count: u64,
}

/// One page of a number's verses. `total` follows the scope, `per_book` is
/// always the whole Bible.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OccurrencePage {
    pub total: u64,
    pub per_book: Vec<BookCount>,
    pub items: Vec<Occurrence>,
}

pub async fn load_occurrences(
    strongs: &str,
    scope: &str,
    offset: usize,
) -> Result<OccurrencePage, ApiError> {
    get_json_detail(&occurrences_path(strongs, scope, offset)).await
}

fn occurrences_path(strongs: &str, scope: &str, offset: usize) -> String {
    format!(
        "/bible/study/strongs/{}?scope={}&offset={offset}&limit={OCCURRENCES_PAGE}",
        urlencoding::encode(strongs),
        urlencoding::encode(scope),
    )
}

/// The most recently read chapters by [`crate::state::study::chapter_key`].
#[derive(Debug, Default)]
pub struct ChapterCache {
    chapters: VecDeque<(String, ChapterText)>,
}

impl ChapterCache {
    /// A chapter read again counts as the newest.
    pub fn get(&mut self, key: &str) -> Option<ChapterText> {
        let index = self.chapters.iter().position(|(held, _)| held == key)?;
        let entry = self.chapters.remove(index)?;
        let text = entry.1.clone();
        self.chapters.push_back(entry);
        Some(text)
    }

    pub fn put(&mut self, key: String, text: ChapterText) {
        self.chapters.retain(|(held, _)| *held != key);
        self.chapters.push_back((key, text));
        if self.chapters.len() > CACHED_CHAPTERS {
            self.chapters.pop_front();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chapter_is_read_by_book_code() {
        assert_eq!(
            chapter_path("slk-seb", "HEB", 11),
            "/bible/study/chapter?translation=slk-seb&book_code=HEB&chapter=11"
        );
    }

    #[test]
    fn the_server_chapter_becomes_the_reader_text() {
        let chapter: ChapterText = serde_json::from_value(serde_json::json!({
            "translation": "slk-seb", "bookCode": "HEB", "bookNumber": 58,
            "book": "Hebrejom", "chapter": 11, "verseCount": 40,
            "prev": null, "next": null,
            "verses": [
                { "verse": 1, "text": "Viera" },
                { "verse": 2, "text": "faith", "markup": [{ "t": "faith", "s": ["G4102"] }] }
            ]
        }))
        .expect("a chapter");
        assert_eq!(chapter.book, "Hebrejom");
        assert_eq!(
            chapter.verses[0],
            StudyVerse {
                verse: 1,
                text: "Viera".to_string(),
                markup: None,
                places: Vec::new(),
                people: Vec::new(),
                things: Vec::new(),
            }
        );
        let markup = chapter.verses[1].markup.as_ref().expect("the markup");
        assert_eq!(markup.0[0].strongs, ["G4102"]);
    }

    #[test]
    fn the_word_reads_ask_by_number_and_scope() {
        assert_eq!(lexicon_path("G4102"), "/bible/study/lexicon/G4102");
        assert_eq!(
            occurrences_path("G4102", "HEB", 100),
            "/bible/study/strongs/G4102?scope=HEB&offset=100&limit=100"
        );
    }

    #[test]
    fn an_occurrence_page_reads_the_servers_answer() {
        let page: OccurrencePage = serde_json::from_value(serde_json::json!({
            "strongs": "G4102", "total": 1,
            "perBook": [{ "bookCode": "HEB", "count": 1 }],
            "items": [{
                "bookCode": "HEB", "book": "Hebrews", "chapter": 11, "verse": 1,
                "text": "faith", "markup": null
            }]
        }))
        .expect("a page");
        assert_eq!(page.per_book[0].book_code, "HEB");
        assert_eq!(page.items[0].markup, None);
    }

    #[test]
    fn cross_references_ask_for_every_row_of_the_verse() {
        assert_eq!(
            crossrefs_path("slk-seb", "JHN", 3, 16),
            "/bible/study/crossrefs?translation=slk-seb&book_code=JHN&chapter=3&verse=16&limit=500"
        );
    }

    #[test]
    fn a_cross_reference_knows_whose_text_it_carries() {
        let answer: CrossReferences = serde_json::from_value(serde_json::json!({
            "total": 1,
            "items": [{
                "label": "Joel 2:28", "bookCode": "JOL", "chapter": 2, "verse": 28,
                "chapterEnd": 2, "verseEnd": 28, "votes": 9, "text": "And it shall",
                "fallbackTranslation": "eng-kjv"
            }]
        }))
        .expect("cross references");
        assert_eq!(
            answer.items[0].fallback_translation.as_deref(),
            Some("eng-kjv")
        );
    }

    #[test]
    fn the_cache_keeps_the_30_newest_and_a_read_renews_a_chapter() {
        let mut cache = ChapterCache::default();
        let text = ChapterText {
            book: "Ján".to_string(),
            verses: Vec::new(),
            prev: None,
            next: None,
        };
        for chapter in 0..30 {
            cache.put(format!("k{chapter}"), text.clone());
        }
        assert!(cache.get("k0").is_some());
        cache.put("k30".to_string(), text.clone());
        assert!(cache.get("k0").is_some(), "renewed by the read");
        assert!(cache.get("k1").is_none(), "the oldest left");
    }

    #[test]
    fn the_same_chapter_put_twice_is_one_entry() {
        let mut cache = ChapterCache::default();
        let text = |book: &str| ChapterText {
            book: book.to_string(),
            verses: Vec::new(),
            prev: None,
            next: None,
        };
        cache.put("k".to_string(), text("a"));
        cache.put("k".to_string(), text("b"));
        assert_eq!(cache.get("k").expect("cached").book, "b");
        assert_eq!(cache.chapters.len(), 1);
    }
}

/// One stored place story as the sheet reads it (#1089): `state` =
/// `missing` / `running` / `ready` / `failed` / `off`; `updating` = a stored
/// one is being remade (it stays shown meanwhile).
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoryView<T> {
    pub state: String,
    #[serde(default)]
    pub updating: bool,
    #[serde(default = "Option::default")]
    pub body: Option<T>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub ready_at: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
    /// The article's Bible references (#1100); a scene has none.
    #[serde(default)]
    pub links: ArticleLinks,
}

impl<T> StoryView<T> {
    /// A job makes it now (first made or remade).
    pub fn running(&self) -> bool {
        self.state == "running" || self.updating
    }
}

/// Whose article and Slovak texts are asked for: a place, or a thing (#1129).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Subject(String);

impl Subject {
    pub fn place(id: &str) -> Self {
        Self(format!("/bible/study/places/{}", urlencoding::encode(id)))
    }

    pub fn thing(id: &str) -> Self {
        Self(format!("/bible/study/things/{}", urlencoding::encode(id)))
    }
}

/// A thing's sheet (#1129): `GET /bible/study/things/{id}`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThingDetail {
    pub name: String,
    /// "kov", "zviera".
    pub kind_label: String,
    /// Other words of the Slovak Bibles for it.
    #[serde(default)]
    pub also: Vec<String>,
    pub verses: Vec<PlaceVerse>,
}

/// The thing with its verses numbered as `translation` numbers them.
pub async fn load_thing(id: &str, translation: &str) -> Result<ThingDetail, ApiError> {
    let Subject(path) = Subject::thing(id);
    let translation = urlencoding::encode(translation);
    get_json_detail(&format!("{path}?translation={translation}")).await
}

fn article_path(Subject(path): &Subject, translation: &str) -> String {
    format!(
        "{path}/article?translation={}",
        urlencoding::encode(translation)
    )
}

fn scene_path(id: &str, book: &str, chapter: u16, translation: &str) -> String {
    format!(
        "/bible/study/places/{}/scene?book={}&chapter={chapter}&translation={}",
        urlencoding::encode(id),
        urlencoding::encode(book),
        urlencoding::encode(translation)
    )
}

fn with_update(path: String, update: bool) -> String {
    match (update, path.contains('?')) {
        (false, _) => path,
        (true, true) => format!("{path}&update=1"),
        (true, false) => format!("{path}?update=1"),
    }
}

/// The stored article: `GET …/{id}/article`.
pub async fn load_article(
    subject: &Subject,
    translation: &str,
) -> Result<StoryView<PlaceArticle>, ApiError> {
    get_json_detail(&article_path(subject, translation)).await
}

/// Make (or, `update`, remake) the article; answers at once.
pub async fn start_article(
    subject: &Subject,
    translation: &str,
    update: bool,
) -> Result<StoryView<PlaceArticle>, ApiError> {
    post_json_refusal(
        &with_update(article_path(subject, translation), update),
        &serde_json::json!({}),
    )
    .await
}

/// `…/questions` (`one` = `None`) or `…/questions/{one}` (#1101).
fn questions_path(id: &str, translation: &str, one: Option<i32>) -> String {
    let one = one.map(|one| format!("/{one}")).unwrap_or_default();
    format!(
        "/bible/study/places/{}/questions{one}?translation={}",
        urlencoding::encode(id),
        urlencoding::encode(translation)
    )
}

/// The place's questions; every change below answers with the new list too.
pub async fn load_questions(id: &str, translation: &str) -> Result<QuestionList, ApiError> {
    get_json_detail(&questions_path(id, translation, None)).await
}

pub async fn ask_question(
    id: &str,
    translation: &str,
    question: &str,
    replaces: Option<i32>,
) -> Result<QuestionList, ApiError> {
    let body = serde_json::json!({ "question": question, "replaces": replaces });
    post_json_refusal(&questions_path(id, translation, None), &body).await
}

/// Put an answer into the place's information (`kept`) or take it out.
pub async fn keep_question(
    id: &str,
    translation: &str,
    question: i32,
    kept: bool,
) -> Result<QuestionList, ApiError> {
    let body = serde_json::json!({ "kept": kept });
    put_json_refusal(&questions_path(id, translation, Some(question)), &body).await
}

pub async fn drop_question(
    id: &str,
    translation: &str,
    question: i32,
) -> Result<QuestionList, ApiError> {
    delete_json_refusal(&questions_path(id, translation, Some(question))).await
}

/// The era scene of the chapter being read, in its translation's numbers.
pub async fn load_scene(
    id: &str,
    book: &str,
    chapter: u16,
    translation: &str,
) -> Result<StoryView<PlaceScene>, ApiError> {
    get_json_detail(&scene_path(id, book, chapter, translation)).await
}

/// Make (or, `update`, remake) the chapter's scene; answers at once.
pub async fn start_scene(
    id: &str,
    book: &str,
    chapter: u16,
    translation: &str,
    update: bool,
) -> Result<StoryView<PlaceScene>, ApiError> {
    let path = with_update(scene_path(id, book, chapter, translation), update);
    post_json_refusal(&path, &serde_json::json!({})).await
}

fn captions_path(Subject(path): &Subject) -> String {
    format!("{path}/captions")
}

/// The photo captions and video titles in Slovak, as stored (#1117).
pub async fn load_captions(subject: &Subject) -> Result<CaptionTexts, ApiError> {
    get_json_detail(&captions_path(subject)).await
}

/// Bring the ones still missing; answers at once.
pub async fn start_captions(subject: &Subject) -> Result<CaptionTexts, ApiError> {
    post_json_refusal(&captions_path(subject), &serde_json::json!({})).await
}
