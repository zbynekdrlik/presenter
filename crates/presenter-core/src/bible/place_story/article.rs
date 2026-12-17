//! #1089: the article of a place and the check its answer passes.

use serde::{Deserialize, Serialize};

use super::{json_body, tidy, StoryParseError};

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
struct RawNews {
    #[serde(default)]
    date: String,
    #[serde(default)]
    text: String,
    #[serde(default)]
    source: i64,
}

/// At most this many sections, news items and videos are kept.
const MAX_SECTIONS: usize = 8;
const MAX_NEWS: usize = 6;
const MAX_VIDEO_URLS: usize = 8;

/// Check an article answer; `sources` = how many sources the search found
/// (a news item naming another number loses its source).
pub fn parse_article(text: &str, sources: usize) -> Result<ArticleDraft, StoryParseError> {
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
            date: tidy(&n.date),
            text: n.text.trim().to_string(),
            source: usize::try_from(n.source)
                .ok()
                .filter(|at| *at >= 1 && *at <= sources),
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
