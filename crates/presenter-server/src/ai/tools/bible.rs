//! Bible lookup, verse-loading, slide-resolution and trigger tools.

use super::{slides_said, str_field, u64_field};
use crate::state::bible::BibleTriggerOverrides;
use crate::state::bible_show_log::{BibleShowOrigin, BibleShowSource};
use crate::state::AppState;
use presenter_api::bible::console::PassageAsk;
use presenter_core::bible::sermon::translation_short_code;
use presenter_core::bible::{BookScope, SearchOrder};
use presenter_core::words::counted;
use presenter_core::BibleReference;
use serde_json::{json, Value};

/// The verses as the model names them: the book by its name.
fn named_verses(book: &str, chapter: u16, (first, last): (u16, u16)) -> BibleReference {
    BibleReference {
        book: book.to_string(),
        book_code: None,
        book_number: None,
        chapter,
        verse_start: first,
        verse_end: last,
    }
}

/// The verses a tool is asked for: the book by its name, the chapter, the first
/// and the last verse. No end, or one before the start, is the first verse.
fn asked_verses(args: &Value) -> anyhow::Result<(String, u16, (u16, u16))> {
    let book = str_field(args, "book")?;
    let chapter = u64_field(args, "chapter")? as u16;
    let first = u64_field(args, "verse_start")? as u16;
    let last = args["verse_end"].as_u64().map_or(first, |end| end as u16);
    Ok((book, chapter, (first, last.max(first))))
}

pub(super) async fn search_bible(
    args: &Value,
    state: &AppState,
) -> anyhow::Result<(String, String)> {
    let query = str_field(args, "query")?;
    let translation = match args["translation"].as_str() {
        Some(named) => Some(state.scripture().translation(named).await?.code),
        None => None,
    };
    let passages = state
        .scripture()
        .search(
            translation.as_deref(),
            &query,
            (BookScope::All, SearchOrder::Relevance),
            10,
        )
        .await?;
    let results: Vec<Value> = passages
        .iter()
        .map(|p| {
            json!({
                "reference": format!("{} {}:{}", p.reference.book, p.reference.chapter, p.reference.verse_start),
                "translation": p.translation.code,
                "text": p.text
            })
        })
        .collect();
    let preview = counted(results.len(), "miesto", "miesta", "miest");
    Ok((serde_json::to_string(&results)?, preview))
}

pub(super) async fn get_bible_passage(
    args: &Value,
    state: &AppState,
) -> anyhow::Result<(String, String)> {
    let translation = state
        .scripture()
        .translation(&str_field(args, "translation")?)
        .await?
        .code;
    let (book, chapter, (verse_start, verse_end)) = asked_verses(args)?;

    let reference = named_verses(&book, chapter, (verse_start, verse_end));

    let passage = state.scripture().passage(&translation, &reference).await?;
    match passage {
        Some(p) => {
            let preview = format!("{} {}:{}", book, chapter, verse_start);
            Ok((
                json!({
                    "reference": format!("{} {}:{}", p.reference.book, p.reference.chapter, p.reference.verse_start),
                    "translation": p.translation.code,
                    "text": p.text
                })
                .to_string(),
                preview,
            ))
        }
        None => Ok((
            json!({"error": "passage not found"}).to_string(),
            "Verš sa nenašiel".to_string(),
        )),
    }
}

pub(super) async fn list_bible_translations(state: &AppState) -> anyhow::Result<(String, String)> {
    let translations = state.scripture().translations().await?;
    let results: Vec<Value> = translations
        .iter()
        .map(|t| {
            json!({
                "code": t.code,
                "name": t.name,
                "language": t.language
            })
        })
        .collect();
    let preview = counted(results.len(), "preklad", "preklady", "prekladov");
    Ok((serde_json::to_string(&results)?, preview))
}

pub(super) async fn load_bible_verses(
    args: &Value,
    state: &AppState,
) -> anyhow::Result<(String, String)> {
    let translation = str_field(args, "translation")?;
    let (book, chapter, (verse_start, verse_end)) = asked_verses(args)?;

    // Resolve the translation to get its short code for reference labels.
    let main_trans = match state.scripture().find_translation(&translation).await? {
        Some(found) => found,
        None => {
            return Ok((
                json!({"error": "translation not found", "translation": translation}).to_string(),
                format!("Preklad {translation} tu nie je"),
            ));
        }
    };
    let short_code = translation_short_code(&main_trans.code);

    // No code from us: `Scripture::verses` reads the translation's own
    // stored name first and only on a miss asks the resolver, so
    // "1. Mojžišova" still finds SEB's "Genezis" (#310) and a stored name
    // the resolver would read as another book keeps working.
    // Single range query instead of per-verse round trips. The
    // repository returns only the verses that exist, so we walk
    // the requested range and fill gaps with explicit not-found
    // entries — the LLM sees exactly which verses are missing
    // and can decide whether to use the sermon's text as-is,
    // shorten the range, or report back to the user.
    let at = named_verses(&book, chapter, (verse_start, verse_end));
    let loaded = state.scripture().verses(&main_trans.code, &at).await?;
    let loaded_by_number: std::collections::HashMap<u16, &presenter_core::BiblePassage> = loaded
        .iter()
        .map(|p| (p.reference.verse_start, p))
        .collect();

    let mut verses: Vec<Value> = Vec::with_capacity((verse_end - verse_start + 1) as usize);
    let mut found_count: usize = 0;
    for v in verse_start..=verse_end {
        match loaded_by_number.get(&v) {
            Some(p) => {
                found_count += 1;
                verses.push(json!({
                    "number": p.reference.verse_start,
                    "text": p.text,
                    "reference": format!(
                        "{} {}:{} ({})",
                        p.reference.book,
                        p.reference.chapter,
                        p.reference.verse_start,
                        short_code,
                    ),
                }));
            }
            None => {
                verses.push(json!({
                    "number": v,
                    "error": "not_found",
                    "reference": format!(
                        "{} {}:{} ({})",
                        book, chapter, v, short_code
                    ),
                }));
            }
        }
    }

    let count = match verses.len() {
        all if all == found_count => counted(all, "verš", "verše", "veršov"),
        all => format!("nájdených {found_count} z {all} veršov"),
    };
    let preview = format!("{} ({short_code}), {count}", at.to_human_readable());
    Ok((serde_json::to_string(&verses)?, preview))
}

pub(super) async fn resolve_bible_slides(
    args: &Value,
    state: &AppState,
    default_char_limit: u32,
) -> anyhow::Result<(String, String)> {
    let translation = str_field(args, "translation")?;
    let (book, chapter, (verse_start, verse_end)) = asked_verses(args)?;
    let char_limit = args["character_limit"]
        .as_u64()
        .map_or(default_char_limit, |asked| {
            u32::try_from(asked).unwrap_or(u32::MAX)
        });

    let ask = PassageAsk {
        main_translation: translation,
        book: book.clone(),
        chapter,
        verse_start,
        verse_end: Some(verse_end),
        character_limit: Some(char_limit),
        ..PassageAsk::default()
    };
    let found = state.preparation().passages.resolve(&ask).await?;

    let slides = found.slides.iter();
    let slide_data: Vec<Value> = slides
        .map(|slide| {
            json!({
                "id": slide.id.to_string(),
                "order": slide.order,
                "main": slide.bible_main,
                "translation": slide.bible_translation,
                "stage": slide.bible_main_reference,
                "group": slide.bible_main_reference,
            })
        })
        .collect();

    let asked = named_verses(&book, chapter, (verse_start, verse_end)).to_human_readable();
    let preview = format!(
        "{asked} ({}), {}",
        found.main_translation.code,
        slides_said(slide_data.len())
    );
    Ok((serde_json::to_string(&slide_data)?, preview))
}

pub(super) async fn trigger_bible_verse(
    args: &Value,
    state: &AppState,
) -> anyhow::Result<(String, String)> {
    let translation = str_field(args, "translation")?;
    let (book, chapter, (verse_start, verse_end)) = asked_verses(args)?;

    let reference = named_verses(&book, chapter, (verse_start, verse_end));

    let overrides = BibleTriggerOverrides::default();
    state
        .trigger_bible_passage(
            &translation,
            &reference,
            overrides,
            BibleShowOrigin::internal(BibleShowSource::Ai),
        )
        .await?;
    let preview = format!("{book} {chapter}:{verse_start}");
    Ok((json!({"ok": true}).to_string(), preview))
}
