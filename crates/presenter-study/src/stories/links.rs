//! The Bible references of a stored text as links the reader can open (#1100).
//! Found when the text is READ, so a stored one needs no remake. The text
//! numbers like the KJV; a link carries the numbers of the translation
//! being read, and its label where they differ.

use presenter_core::bible::place_story::{PersonStory, PlaceArticle};
use presenter_core::bible::text_refs::{text_refs, ArticleLinks, TextLink, TextRef};
use presenter_scripture::Numbering;

pub(super) fn article_links(article: &PlaceArticle, numbering: Option<&Numbering>) -> ArticleLinks {
    let links = |text: &str| text_links(text, numbering);
    ArticleLinks {
        sections: article.sections.iter().map(|s| links(&s.text)).collect(),
        news: article.news.iter().map(|n| links(&n.text)).collect(),
    }
}

/// One "section".
pub(super) fn person_links(story: &PersonStory, numbering: Option<&Numbering>) -> ArticleLinks {
    ArticleLinks {
        sections: vec![text_links(&story.text, numbering)],
        news: Vec::new(),
    }
}

pub(super) fn text_links(text: &str, numbering: Option<&Numbering>) -> Vec<TextLink> {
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
