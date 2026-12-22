//! #1100: the Bible references of a stored article as links the reader can
//! open. Found when the article is READ, so a stored one needs no remake. The
//! article numbers like the KJV; a link carries the numbers of the translation
//! being read, and its label where they differ.

use presenter_core::bible::text_refs::{text_refs, ArticleLinks, TextLink, TextRef};
use serde_json::Value;

use crate::state::study_places::Numbering;

/// The links of a stored article's body (`sections[].text`, `news[].text`).
pub(crate) fn article_links(body: &Value, numbering: Option<&Numbering>) -> ArticleLinks {
    let of = |list: &str| {
        body[list]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default()
            .iter()
            .map(|item| text_links(item["text"].as_str().unwrap_or_default(), numbering))
            .collect()
    };
    ArticleLinks {
        sections: of("sections"),
        news: of("news"),
    }
}

pub(crate) fn text_links(text: &str, numbering: Option<&Numbering>) -> Vec<TextLink> {
    text_refs(text)
        .into_iter()
        .map(|found| link(text, found, numbering))
        .collect()
}

fn link(text: &str, found: TextRef, numbering: Option<&Numbering>) -> TextLink {
    let own = TextLink {
        start: found.start,
        end: found.end,
        label: None,
        book_code: found.book_code.clone(),
        chapter: found.chapter,
        verse: found.verse,
        verse_end: found.verse_end,
    };
    let at = |verse| numbering.and_then(|n| n.clamped(&found.book_code, (found.chapter, verse)));
    let Some(first) = at(found.verse) else {
        return own;
    };
    let last = found.verse_end.and_then(at).unwrap_or(first);
    let last_verse = last.verse_end.unwrap_or(last.verse);
    // A range that runs into the next chapter here opens at its start; the
    // label still says how far it goes.
    let crosses = last.chapter != first.chapter;
    let end = if crosses { first.verse } else { last_verse };
    let verse_end = (end > first.verse).then_some(end);
    let same = !crosses
        && (first.chapter, first.verse, verse_end) == (own.chapter, own.verse, own.verse_end);
    if same {
        return own;
    }
    let name = &text[found.start..found.numbers];
    let range = if crosses {
        format!("\u{2013}{}:{last_verse}", last.chapter)
    } else {
        verse_end
            .map(|v| format!("\u{2013}{v}"))
            .unwrap_or_default()
    };
    TextLink {
        label: Some(format!("{name}{}:{}{range}", first.chapter, first.verse)),
        chapter: first.chapter,
        verse: first.verse,
        verse_end,
        ..own
    }
}
