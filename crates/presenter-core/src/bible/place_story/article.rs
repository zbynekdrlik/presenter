//! #1089: the article of a place and the check its answer passes.

use serde::{Deserialize, Serialize};

use crate::bible::places::PlacePhoto;

use super::{json_body, news_date_label, tidy, StoryParseError};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaceArticle {
    pub sections: Vec<ArticleSection>,
    pub news: Vec<NewsItem>,
    pub sources: Vec<ArticleSource>,
    pub videos: Vec<ArticleVideo>,
    pub photos: Vec<ArticlePhoto>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArticleSection {
    pub heading: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewsItem {
    pub date: String,
    pub text: String,
    /// 1-based into the article's sources.
    #[serde(default)]
    pub source: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArticleSource {
    pub title: String,
    pub url: String,
    pub site: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArticleVideo {
    pub id: String,
    pub title: String,
    pub channel: String,
    pub thumbnail: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArticlePhoto {
    pub thumb: String,
    pub full: String,
    pub page: String,
    pub credit: String,
    pub licence: String,
    pub caption: String,
}

/// A photo of the table of places, which has no large one for each.
impl From<&PlacePhoto> for ArticlePhoto {
    fn from(photo: &PlacePhoto) -> Self {
        let large = [&photo.full, &photo.url]
            .into_iter()
            .find(|url| !url.is_empty());
        Self {
            thumb: photo.url.clone(),
            full: large.cloned().unwrap_or_default(),
            page: photo.page.clone(),
            credit: photo.credit.clone(),
            licence: photo.licence.clone(),
            caption: photo.caption.clone(),
        }
    }
}

/// A checked article answer before the media are gathered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArticleDraft {
    pub sections: Vec<ArticleSection>,
    pub news: Vec<NewsItem>,
    pub video_urls: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawArticle {
    #[serde(default)]
    sections: Vec<RawSection>,
    #[serde(default)]
    news: Vec<RawNews>,
    #[serde(default)]
    video_urls: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct RawSection {
    #[serde(default)]
    heading: String,
    #[serde(default)]
    text: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawNews {
    #[serde(default)]
    date: String,
    #[serde(default)]
    text: String,
    #[serde(default)]
    source_url: String,
}

/// At most this many sections, news items and videos are kept.
const MAX_SECTIONS: usize = 8;
const MAX_NEWS: usize = 6;
const MAX_VIDEO_URLS: usize = 8;

/// Check an article answer. `sources` = what the web search cited; a news
/// item's `sourceUrl` becomes its 1-based place among them, or none (a URL
/// the search never cited is not trusted).
pub fn parse_article(
    text: &str,
    sources: &[ArticleSource],
) -> Result<ArticleDraft, StoryParseError> {
    let raw: RawArticle = serde_json::from_str(json_body(text))
        .map_err(|err| StoryParseError::NotJson(err.to_string()))?;
    let sections: Vec<ArticleSection> = raw
        .sections
        .into_iter()
        .map(|s| ArticleSection {
            heading: tidy(&s.heading),
            text: s.text.trim().to_string(),
        })
        .filter(|s| !s.text.is_empty())
        .take(MAX_SECTIONS)
        .collect();
    if sections.is_empty() {
        return Err(StoryParseError::NoSection);
    }
    let news = raw
        .news
        .into_iter()
        .filter(|n| !n.text.trim().is_empty())
        .map(|n| NewsItem {
            date: news_date_label(&n.date),
            text: n.text.trim().to_string(),
            source: cited(&n.source_url, sources),
        })
        .take(MAX_NEWS)
        .collect();
    let mut video_urls: Vec<String> = Vec::new();
    for url in raw.video_urls {
        let url = url.trim().to_string();
        if !url.is_empty() && !video_urls.contains(&url) && video_urls.len() < MAX_VIDEO_URLS {
            video_urls.push(url);
        }
    }
    Ok(ArticleDraft {
        sections,
        news,
        video_urls,
    })
}

/// The 1-based place of `url` among `sources` (trailing slashes and the
/// fragment ignored).
fn cited(url: &str, sources: &[ArticleSource]) -> Option<usize> {
    let plain = |u: &str| {
        let u = u.trim();
        let u = u.split('#').next().unwrap_or(u);
        u.trim_end_matches('/').to_string()
    };
    let wanted = plain(url);
    if wanted.is_empty() {
        return None;
    }
    sources
        .iter()
        .position(|source| plain(&source.url) == wanted)
        .map(|at| at + 1)
}

/// The sources a reader can open: the web search's citations, each URL once,
/// YouTube links left to the videos.
pub fn article_sources(cited: impl IntoIterator<Item = ArticleSource>) -> Vec<ArticleSource> {
    let mut sources: Vec<ArticleSource> = Vec::new();
    for source in cited {
        let host = host_of(&source.url);
        let video = host.ends_with("youtube.com") || host == "youtu.be";
        if source.url.starts_with("http") && !video && !sources.iter().any(|s| s.url == source.url)
        {
            sources.push(ArticleSource {
                site: host.trim_start_matches("www.").to_string(),
                ..source
            });
        }
    }
    sources.truncate(MAX_SOURCES);
    sources
}

/// At most this many sources are listed.
const MAX_SOURCES: usize = 12;

fn host_of(url: &str) -> String {
    url.split("://")
        .nth(1)
        .unwrap_or("")
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase()
}
