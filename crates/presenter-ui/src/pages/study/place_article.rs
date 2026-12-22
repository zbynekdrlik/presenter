//! The place sheet's article and videos (#1089): what the AI gathered with web
//! search at the first tap (sections, dated news, sources), labelled as AI
//! work; videos play inside the app (YouTube's privacy-enhanced embed), never
//! leave it.

use leptos::prelude::*;
use presenter_core::bible::place_story::{ArticleSource, ArticleVideo, PlaceArticle};
use presenter_core::bible::text_refs::{link_pieces, ArticleLinks, LinkPiece, TextLink};

use crate::api::study::StoryView;

/// What the article area shows.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum ArticleState {
    /// The first read is on its way.
    Asking,
    View(StoryView<PlaceArticle>),
    /// The read or the start failed (the server's Slovak reason).
    Failed(String),
}

impl ArticleState {
    pub(super) fn marker(&self) -> &'static str {
        match self {
            Self::Asking => "loading",
            Self::View(view) if view.body.is_some() => "ready",
            Self::View(view) if view.state == "off" => "off",
            Self::View(view) if view.running() => "loading",
            Self::View(_) | Self::Failed(_) => "error",
        }
    }

    pub(super) fn article(&self) -> Option<&PlaceArticle> {
        match self {
            Self::View(view) => view.body.as_ref(),
            _ => None,
        }
    }
}

fn gathering() -> impl IntoView {
    view! {
        <div class="study-place__gathering" data-role="place-article-loading">
            <p class="study-place__busy"><span class="study-place__spin"></span>"Zbieram informácie o mieste\u{2026}"</p>
            <div class="study-place__skeleton" style="width:92%"></div>
            <div class="study-place__skeleton" style="width:84%"></div>
            <div class="study-place__skeleton" style="width:95%"></div>
            <div class="study-place__skeleton" style="width:60%"></div>
        </div>
    }
}

/// The stretch `range` of a text, its Bible references tappable (#1100).
fn linked(
    text: &str,
    links: &[TextLink],
    range: (usize, usize),
    open: Callback<TextLink>,
) -> impl IntoView {
    link_pieces(text, links, range)
        .into_iter()
        .map(|piece| match piece {
            LinkPiece::Text(words) => words.to_string().into_any(),
            LinkPiece::Link(words, link) => {
                let label = link.label.clone().unwrap_or_else(|| words.to_string());
                let (tapped, entered) = (link.clone(), link.clone());
                // Inline text, not a button: a button's box breaks the line
                // between "(" and the reference.
                view! {
                    <span
                        class="study-place__ref"
                        data-role="place-text-ref"
                        role="link"
                        tabindex="0"
                        on:click=move |_| open.run(tapped.clone())
                        on:keydown=move |ev| {
                            if ev.key() == "Enter" {
                                open.run(entered.clone());
                            }
                        }
                    >
                        {label}
                    </span>
                }
                .into_any()
            }
        })
        .collect_view()
}

pub(super) fn paragraphs(
    text: &str,
    links: &[TextLink],
    open: Callback<TextLink>,
) -> impl IntoView {
    let mut from = 0;
    text.split("\n\n")
        .map(|part| {
            let range = (from, from + part.len());
            from = range.1 + 2;
            (part, range)
        })
        .filter(|(part, _)| !part.trim().is_empty())
        .map(|(_, range)| view! { <p>{linked(text, links, range, open)}</p> })
        .collect_view()
}

/// The article area's label; a section the model also calls so shows no
/// heading of its own under it (live on SNV, 18.12.2026: "O mieste" twice).
const LABEL: &str = "O mieste";

/// The numbered web sources of an AI text; `role` marks their links.
pub(super) fn sources_view(sources: &[ArticleSource], role: &'static str) -> impl IntoView {
    (!sources.is_empty()).then(|| {
        let items = sources
            .iter()
            .map(|source| {
                let title = if source.title.is_empty() {
                    source.url.clone()
                } else {
                    source.title.clone()
                };
                view! {
                    <li>
                        <a href=source.url.clone() target="_blank" rel="noopener" data-role=role>
                            {title}
                        </a>
                        {format!(" · {}", source.site)}
                    </li>
                }
            })
            .collect_view();
        view! { <ol class="study-place__sources">{items}</ol> }
    })
}

fn article_body(
    article: &PlaceArticle,
    links: &ArticleLinks,
    open: Callback<TextLink>,
    added: AnyView,
) -> impl IntoView {
    let of = |list: &'_ [Vec<TextLink>], at: usize| list.get(at).cloned().unwrap_or_default();
    let sections = article
        .sections
        .iter()
        .enumerate()
        .map(|(at, section)| {
            let heading = (!section.heading.trim().eq_ignore_ascii_case(LABEL))
                .then(|| view! { <h4>{section.heading.clone()}</h4> });
            view! {
                {heading}
                {paragraphs(&section.text, &of(&links.sections, at), open)}
            }
        })
        .collect_view();
    let news = (!article.news.is_empty()).then(|| {
        let items = article
            .news
            .iter()
            .enumerate()
            .map(|(at, item)| {
                let text = linked(&item.text, &of(&links.news, at), (0, item.text.len()), open);
                let mark = item.source.map(|n| view! { <sup>{n}</sup> });
                view! {
                    <li><time>{item.date.clone()}</time><span>{text}{mark}</span></li>
                }
            })
            .collect_view();
        view! {
            <h4>"Novinky"</h4>
            <ul class="study-place__news" data-role="place-news">{items}</ul>
        }
    });
    let note = if article.sources.is_empty() {
        "\u{2726} Pripravila AI · AI nenašla zdroje — text je z vedomostí modelu"
    } else {
        "\u{2726} Pripravila AI z webových zdrojov · môže obsahovať chyby"
    };
    view! {
        {sections}
        {added}
        {news}
        <p class="study-place__ai" data-role="place-article-ai-note">{note}</p>
        {sources_view(&article.sources, "place-article-source")}
    }
}

/// The article area: a skeleton while gathered, the text once stored, the
/// reason when it failed (with a retry), or the note when AI is off here.
#[component]
pub(super) fn PlaceArticleView(
    #[prop(into)] state: Signal<ArticleState>,
    retry: Callback<()>,
    /// A Bible reference of the text was tapped.
    open: Callback<TextLink>,
    /// The answers added to the information (#1101), shown with the text.
    #[prop(into)]
    added: ViewFn,
) -> impl IntoView {
    let added_alone = added.clone();
    let body = move || {
        state.with(|held| match held {
            ArticleState::Asking => gathering().into_any(),
            ArticleState::View(view) => match (&view.body, view.state.as_str()) {
                (Some(article), _) => {
                    let failed_update =
                        view.error.clone().filter(|_| !view.updating).map(|reason| {
                            view! {
                                <p class="study-place__warning" data-role="place-update-failed">
                                    "Aktualizácia zlyhala — zostáva uložený stav. "
                                    <small>{reason}</small>
                                </p>
                            }
                        });
                    view! { {failed_update} {article_body(article, &view.links, open, added.run())} }.into_any()
                }
                (None, "off") => view! {
                    <p class="study-sheet__hint" data-role="place-article-off">
                        "AI tu nie je zapnutá — zobrazujem len mapu, fotky a verše."
                    </p>
                }
                .into_any(),
                (None, _) if view.running() => gathering().into_any(),
                (None, _) => failed(view.error.clone().unwrap_or_default(), retry).into_any(),
            },
            ArticleState::Failed(message) => failed(message.clone(), retry).into_any(),
        })
    };
    // No article (not made, failed): the added answers stay readable.
    let without_article = Memo::new(move |_| state.with(|held| held.article().is_none()));
    let alone = move || without_article.get().then(|| added_alone.run());
    view! {
        <section
            class="study-place__section study-place__article"
            data-role="place-article"
            data-article-state=move || state.with(ArticleState::marker)
        >
            <h3 class="study-place__label">{LABEL}</h3>
            {body}
            {alone}
        </section>
    }
}

fn failed(message: String, retry: Callback<()>) -> impl IntoView {
    view! {
        <div class="study-error" data-role="place-article-error" role="alert">
            <p>{message}</p>
            <button
                type="button"
                class="study-button"
                data-role="place-retry"
                on:click=move |_| retry.run(())
            >
                "Skúsiť znova"
            </button>
        </div>
    }
}

/// The videos the AI found and YouTube confirmed; a tap plays one in place.
#[component]
pub(super) fn PlaceVideos(#[prop(into)] videos: Signal<Vec<ArticleVideo>>) -> impl IntoView {
    let playing = RwSignal::new(None::<ArticleVideo>);
    let cards = move || {
        videos
            .get()
            .into_iter()
            .map(|video| {
                let shown = video.clone();
                let thumb = format!(
                    "background-image:url('{}')",
                    video.thumbnail.replace('\'', "%27")
                );
                view! {
                    <button
                        type="button"
                        class="study-videos__card"
                        data-role="place-video"
                        on:click=move |_| playing.set(Some(shown.clone()))
                    >
                        <span class="study-videos__thumb" style=thumb></span>
                        <b>{video.title.clone()}</b>
                        <small>{video.channel.clone()}</small>
                    </button>
                }
            })
            .collect_view()
    };
    let player = move || {
        playing.get().map(|video| {
            let src = format!(
                "https://www.youtube-nocookie.com/embed/{}?autoplay=1&playsinline=1&rel=0",
                video.id
            );
            view! {
                <div class="study-player-sheet" data-role="place-video-player" role="dialog" aria-label=video.title.clone()>
                    <iframe
                        src=src
                        title=video.title.clone()
                        allow="autoplay; encrypted-media; picture-in-picture"
                        allowfullscreen=true
                    ></iframe>
                    <button
                        type="button"
                        class="study-button"
                        data-role="place-video-close"
                        on:click=move |_| playing.set(None)
                    >
                        "Zavrieť"
                    </button>
                </div>
            }
        })
    };
    view! {
        <Show when=move || !videos.with(Vec::is_empty)>
            <section class="study-place__section" data-role="place-videos">
                <h3 class="study-place__label">
                    "Videá" <span class="study-place__count">{move || videos.with(Vec::len)}</span>
                </h3>
                <div class="study-videos">{cards}</div>
            </section>
        </Show>
        {player}
    }
}
