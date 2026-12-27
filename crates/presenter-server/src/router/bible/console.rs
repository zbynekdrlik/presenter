//! The verse console's requests: which Bibles there are, their books, the
//! search and the preferences. A passage as slides is in [`super::resolve`].

use std::collections::HashMap;

use axum::extract::State;
use axum::Router;
use presenter_api::bible::console::{
    Book, BookChapter, ConsoleStart, ListTranslations, ReadBooks, ReadPreferences, ResolvePassage,
    SavePreferences, SearchBible, StartConsole,
};
use presenter_core::bible::BookScope;
use presenter_core::{BiblePassage, BiblePreferences, BibleTranslation};
use tracing::instrument;

use super::super::contract::{Call, Serve};
use super::super::AppError;
use super::resolve::resolve_passage;
use crate::state::AppState;

const MIN_QUERY_BYTES: usize = 2;
const DEFAULT_HITS: u32 = 25;

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .serve(StartConsole, start)
        .serve(ReadPreferences, preferences)
        .serve(SavePreferences, save_preferences)
}

/// What the study asks too, at its own address.
pub(crate) fn study_routes() -> Router<AppState> {
    Router::new()
        .serve(ListTranslations, translations)
        .serve(ReadBooks, books)
        .serve(SearchBible, search)
        .serve(ResolvePassage, resolve_passage)
}

/// The part of the Bible to search in, as the search and the study's word list
/// ask for it.
pub(in crate::router) fn parse_scope(scope: Option<&str>) -> Result<BookScope, AppError> {
    BookScope::parse(scope.unwrap_or_default())
        .ok_or_else(|| AppError::bad_request_message("Neznámy rozsah hľadania"))
}

#[instrument(skip(state))]
async fn translations(
    State(state): State<AppState>,
    _: Call<ListTranslations>,
) -> Result<Vec<BibleTranslation>, AppError> {
    Ok(state.scripture().translations().await?)
}

#[instrument(skip(state))]
async fn books(
    State(state): State<AppState>,
    call: Call<ReadBooks>,
) -> Result<Vec<Book>, AppError> {
    Ok(books_of(&state, &call.ask.translation).await?)
}

/// A failed read of the books is `null`: the page then reads them itself and
/// shows that failure the usual way.
#[instrument(skip(state))]
async fn start(
    State(state): State<AppState>,
    call: Call<StartConsole>,
) -> Result<ConsoleStart, AppError> {
    let preferences = state.scripture().preferences().await?;
    let asked = call.ask.translation.filter(|code| !code.is_empty());
    let translation = asked.or_else(|| preferences.main_translation.clone());
    let books = match &translation {
        Some(code) => books_of(&state, code)
            .await
            .inspect_err(|error| {
                tracing::warn!(translation = %code, %error, "console start: books not read");
            })
            .ok(),
        None => None,
    };
    Ok(ConsoleStart {
        preferences,
        books_translation: translation.filter(|_| books.is_some()),
        books,
    })
}

/// The books in the Bible's order, each with its chapters.
async fn books_of(state: &AppState, translation: &str) -> anyhow::Result<Vec<Book>> {
    let mut books: Vec<Book> = Vec::new();
    let mut places: HashMap<String, usize> = HashMap::new();
    for summary in state.scripture().chapters(translation).await? {
        let key = summary.book_code.clone();
        let key = key.unwrap_or_else(|| summary.book.clone());
        let place = *places.entry(key).or_insert_with(|| {
            books.push(Book {
                book: summary.book,
                code: summary.book_code.unwrap_or_default(),
                number: summary.book_number.unwrap_or(0),
                chapters: Vec::new(),
            });
            books.len() - 1
        });
        books[place].chapters.push(BookChapter {
            number: summary.chapter,
            verse_count: summary.verse_count,
        });
    }
    Ok(books)
}

#[instrument(skip(state))]
async fn search(
    State(state): State<AppState>,
    Call { ask, .. }: Call<SearchBible>,
) -> Result<Vec<BiblePassage>, AppError> {
    let query = ask.query.trim();
    if query.len() < MIN_QUERY_BYTES {
        return Err(AppError::bad_request_message(
            "query must be at least 2 characters",
        ));
    }
    let order = ask.order.unwrap_or_default();
    let limit = ask.limit.unwrap_or(DEFAULT_HITS).min(order.max_limit());
    let translation = ask.translation.as_deref().map(str::trim);
    let translation = translation.filter(|code| !code.is_empty());
    let scope = parse_scope(ask.scope.as_deref())?;
    Ok(state
        .scripture()
        .search(translation, query, (scope, order), limit)
        .await?)
}

#[instrument(skip(state))]
async fn preferences(
    State(state): State<AppState>,
    _: Call<ReadPreferences>,
) -> Result<BiblePreferences, AppError> {
    Ok(state.scripture().preferences().await?)
}

#[instrument(skip(state))]
async fn save_preferences(
    State(state): State<AppState>,
    call: Call<SavePreferences>,
) -> Result<(), AppError> {
    Ok(state.preparation().change_preferences(call.ask).await?)
}
