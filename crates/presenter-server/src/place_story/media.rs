//! The videos and photos of a place article (#1089). Videos = the YouTube
//! links the AI found, each checked through YouTube's oEmbed (it exists and
//! may be embedded; title, channel and thumbnail from there). Photos = the
//! place table's curated Commons photos, then Commons images of the place's
//! Wikidata item (its Commons category), open licences only, author and
//! licence read from Commons' own metadata. Every failure leaves that part
//! out, never the article.

use std::time::Duration;

use axum::http::header::{HeaderMap, RETRY_AFTER};
use axum::http::StatusCode;

use futures_util::future::join_all;
use presenter_core::bible::place_story::{ArticlePhoto, ArticleVideo};
use presenter_core::bible::places::PlaceRecord;
use presenter_core::talk_summary::video_id;
use serde_json::Value;

use super::PlaceStories;

/// At most this many videos and photos are kept.
pub(crate) const MAX_VIDEOS: usize = 4;
pub(crate) const MAX_PHOTOS: usize = 12;
/// One external read may take this long.
const READ_TIMEOUT: Duration = Duration::from_secs(10);
/// Photos kept of one search, and files read to find them.
const PER_SEARCH: usize = 3;
const SEARCHED_FILES: &str = "12";
/// Commons allows few searches at once and answers 429 with `Retry-After`
/// (32 s on 25.12.2026). Longer than this is not waited for.
const LONGEST_PAUSE: Duration = Duration::from_secs(60);
/// Its overloaded search names no time (26.12.2026: busy for minutes).
const BUSY_PAUSE: Duration = Duration::from_secs(20);
/// How many times one article waits for a busy Commons.
const BUSY_WAITS: u32 = 5;

/// The videos that exist and may be embedded, in the AI's order.
pub(crate) async fn check_videos(
    http: &reqwest::Client,
    oembed_url: &str,
    urls: &[String],
) -> Vec<ArticleVideo> {
    let mut ids: Vec<String> = Vec::new();
    for id in urls.iter().filter_map(|url| video_id(url)) {
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    let checks = ids.iter().map(|id| oembed(http, oembed_url, id));
    join_all(checks)
        .await
        .into_iter()
        .flatten()
        .take(MAX_VIDEOS)
        .collect()
}

async fn oembed(http: &reqwest::Client, oembed_url: &str, id: &str) -> Option<ArticleVideo> {
    let watch = format!("https://www.youtube.com/watch?v={id}");
    let answer = http
        .get(oembed_url)
        .query(&[("format", "json"), ("url", watch.as_str())])
        .timeout(READ_TIMEOUT)
        .send()
        .await;
    let response = match answer {
        Ok(response) if response.status().is_success() => response,
        Ok(response) => {
            tracing::debug!(target: "presenter::study::places", video = id, status = response.status().as_u16(), "video left out");
            return None;
        }
        Err(err) => {
            tracing::warn!(target: "presenter::study::places", video = id, error = %err.without_url(), "video check failed");
            return None;
        }
    };
    let body: Value = response.json().await.ok()?;
    let text = |key: &str| {
        body.get(key)
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string()
    };
    let title = text("title");
    (!title.is_empty()).then(|| ArticleVideo {
        id: id.to_string(),
        title,
        channel: text("author_name"),
        thumbnail: text("thumbnail_url"),
    })
}

/// The table's photos, then the Commons images of its Wikidata item.
pub(crate) async fn photos(stories: &PlaceStories, place: &PlaceRecord) -> Vec<ArticlePhoto> {
    let mut photos: Vec<ArticlePhoto> = place
        .photos
        .iter()
        .map(|photo| ArticlePhoto {
            thumb: photo.url.clone(),
            full: if photo.full.is_empty() {
                photo.url.clone()
            } else {
                photo.full.clone()
            },
            page: photo.page.clone(),
            credit: photo.credit.clone(),
            licence: photo.licence.clone(),
            caption: photo.caption.clone(),
        })
        .collect();
    if let Some(item) = place.wikidata.as_deref() {
        let config = &stories.config;
        let more = commons_photos(
            &stories.http,
            &config.wikidata_url,
            &config.commons_url,
            item,
        )
        .await;
        for photo in more {
            if photos.len() >= MAX_PHOTOS {
                break;
            }
            if !photos.iter().any(|kept| kept.page == photo.page) {
                photos.push(photo);
            }
        }
    }
    photos.truncate(MAX_PHOTOS);
    photos
}

/// What a query of Commons' files asks about each file, after its generator.
const FILE_FIELDS: [(&str, &str); 5] = [
    ("prop", "imageinfo"),
    ("iiprop", "url|extmetadata|size|mime"),
    ("iiurlwidth", "500"),
    ("format", "json"),
    ("formatversion", "2"),
];

/// The files a generator of the Commons API lists.
async fn commons_files(
    http: &reqwest::Client,
    commons_url: &str,
    generator: &[(&str, &str)],
    waits: &mut u32,
) -> Vec<Value> {
    let query = [&[("action", "query")], generator, &FILE_FIELDS].concat();
    let body = get_json(http, commons_url, &query, waits).await;
    body.as_ref()
        .and_then(|body| body.pointer("/query/pages"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

/// The files of one Commons category; none when there is no such category.
async fn category_files(
    http: &reqwest::Client,
    commons_url: &str,
    category: &str,
    waits: &mut u32,
) -> Vec<Value> {
    let title = format!("Category:{category}");
    let generator = [
        ("generator", "categorymembers"),
        ("gcmtitle", title.as_str()),
        ("gcmtype", "file"),
        ("gcmlimit", "30"),
    ];
    commons_files(http, commons_url, &generator, waits).await
}

/// Adds the usable photos of `pages` no group has yet, at most
/// [`PER_SEARCH`] in the group.
fn add_photos(groups: &mut [Vec<ArticlePhoto>], group: usize, pages: &[Value]) {
    for photo in pages.iter().filter_map(commons_photo) {
        if groups[group].len() >= PER_SEARCH {
            return;
        }
        if !groups.iter().flatten().any(|kept| kept.page == photo.page) {
            groups[group].push(photo);
        }
    }
}

/// The photos of the AI's searches, in their order: the first one is about
/// the thing itself. Each is first read as the name of a Commons category,
/// then searched for where that gave too few. The search is overloaded for
/// hours at times (26.12.2026) and is waited for only when there is no photo
/// at all.
pub(crate) async fn searched_photos(
    http: &reqwest::Client,
    commons_url: &str,
    searches: &[String],
) -> Vec<ArticlePhoto> {
    let mut groups: Vec<Vec<ArticlePhoto>> = vec![Vec::new(); searches.len()];
    let mut waits = BUSY_WAITS;
    for (group, search) in searches.iter().enumerate() {
        let mut pages = category_files(http, commons_url, search, &mut waits).await;
        // Photographs before maps and drawings.
        pages.sort_by_key(|page| page.pointer("/imageinfo/0/mime") != Some(&"image/jpeg".into()));
        add_photos(&mut groups, group, &pages);
        tracing::debug!(target: "presenter::study::places", search, files = pages.len(), kept = groups[group].len(), "commons category");
    }
    if groups.iter().any(|photos| !photos.is_empty()) {
        waits = waits.min(1);
    }
    for (group, search) in searches.iter().enumerate() {
        if groups[group].len() >= PER_SEARCH {
            continue;
        }
        let wanted = format!("{search} filetype:bitmap");
        let generator = [
            ("generator", "search"),
            ("gsrsearch", wanted.as_str()),
            ("gsrnamespace", "6"),
            ("gsrlimit", SEARCHED_FILES),
        ];
        let mut pages = commons_files(http, commons_url, &generator, &mut waits).await;
        // The best hit first; the API lists them by page id.
        pages.sort_by_key(|page| page["index"].as_u64().unwrap_or(u64::MAX));
        add_photos(&mut groups, group, &pages);
        tracing::debug!(target: "presenter::study::places", search, files = pages.len(), kept = groups[group].len(), "commons search");
    }
    let mut photos: Vec<ArticlePhoto> = groups.into_iter().flatten().collect();
    photos.truncate(MAX_PHOTOS);
    photos
}

/// One read of a Wikimedia API.
enum Read {
    Answer(Value),
    /// Refused for now: ask again after this long.
    Busy(Duration),
    Failed,
}

/// The pause the answer asks for; `None` when it is too long to wait for.
fn asked_pause(headers: &HeaderMap) -> Option<Duration> {
    let asked = headers
        .get(RETRY_AFTER)
        .and_then(|value| value.to_str().ok());
    let pause = asked
        .and_then(|seconds| seconds.trim().parse().ok())
        .map_or(BUSY_PAUSE, Duration::from_secs);
    (pause <= LONGEST_PAUSE).then_some(pause)
}

async fn read_json(http: &reqwest::Client, url: &str, query: &[(&str, &str)]) -> Read {
    let response = match http
        .get(url)
        .query(query)
        .timeout(READ_TIMEOUT)
        .send()
        .await
    {
        Ok(response) => response,
        Err(err) => {
            tracing::warn!(target: "presenter::study::places", error = %err.without_url(), "photo read failed");
            return Read::Failed;
        }
    };
    let status = response.status();
    let pause = asked_pause(response.headers());
    if !status.is_success() {
        tracing::warn!(target: "presenter::study::places", status = status.as_u16(), "photo read refused");
        return match pause {
            Some(pause) if status == StatusCode::TOO_MANY_REQUESTS => Read::Busy(pause),
            _ => Read::Failed,
        };
    }
    let Ok(body) = response.json::<Value>().await else {
        tracing::warn!(target: "presenter::study::places", "photo read is not JSON");
        return Read::Failed;
    };
    // MediaWiki reports its own errors with status 200.
    let Some(code) = body.pointer("/error/code").and_then(Value::as_str) else {
        return Read::Answer(body);
    };
    tracing::warn!(target: "presenter::study::places", code, "photo read answered with an error");
    match pause {
        Some(pause) if code.contains("too-busy") => Read::Busy(pause),
        _ => Read::Failed,
    }
}

/// The answer of a Wikimedia API; a busy one is asked again while `waits`
/// (shared by the reads of one article) are left.
async fn get_json(
    http: &reqwest::Client,
    url: &str,
    query: &[(&str, &str)],
    waits: &mut u32,
) -> Option<Value> {
    loop {
        match read_json(http, url, query).await {
            Read::Answer(body) => return Some(body),
            Read::Busy(pause) if *waits > 0 => {
                *waits -= 1;
                tracing::info!(target: "presenter::study::places", seconds = pause.as_secs(), waits_left = *waits, "photo read asked to wait");
                tokio::time::sleep(pause).await;
            }
            Read::Busy(_) | Read::Failed => return None,
        }
    }
}

/// The Commons category (P373) of a Wikidata item.
async fn commons_category(
    http: &reqwest::Client,
    wikidata_url: &str,
    item: &str,
    waits: &mut u32,
) -> Option<String> {
    let query = [
        ("action", "wbgetentities"),
        ("ids", item),
        ("props", "claims"),
        ("format", "json"),
    ];
    let body = get_json(http, wikidata_url, &query, waits).await?;
    body.pointer(&format!(
        "/entities/{item}/claims/P373/0/mainsnak/datavalue/value"
    ))
    .and_then(Value::as_str)
    .map(str::to_string)
}

/// Open-licence images of the item's Commons category.
pub(crate) async fn commons_photos(
    http: &reqwest::Client,
    wikidata_url: &str,
    commons_url: &str,
    item: &str,
) -> Vec<ArticlePhoto> {
    let mut waits = BUSY_WAITS;
    let Some(category) = commons_category(http, wikidata_url, item, &mut waits).await else {
        return Vec::new();
    };
    let pages = category_files(http, commons_url, &category, &mut waits).await;
    let photos: Vec<ArticlePhoto> = pages.iter().filter_map(commons_photo).collect();
    tracing::debug!(target: "presenter::study::places", item, category = %category, files = pages.len(), kept = photos.len(), "commons photos");
    photos
}

/// One Commons file as a photo; `None` for another media type or a licence
/// that is not open.
pub(crate) fn commons_photo(page: &Value) -> Option<ArticlePhoto> {
    let info = page.pointer("/imageinfo/0")?;
    let text = |pointer: &str| info.pointer(pointer).and_then(Value::as_str).unwrap_or("");
    let mime = text("/mime");
    if !matches!(mime, "image/jpeg" | "image/png" | "image/webp") {
        return None;
    }
    let licence = plain_text(text("/extmetadata/LicenseShortName/value"));
    if !open_licence(&licence) {
        return None;
    }
    let thumb = text("/thumburl");
    let original = text("/url");
    if thumb.is_empty() || original.is_empty() {
        return None;
    }
    let width = info.get("width").and_then(Value::as_u64).unwrap_or(0);
    let full = if width > 1280 && thumb.contains("/500px-") {
        thumb.replace("/500px-", "/1280px-")
    } else {
        original.to_string()
    };
    let caption: String = plain_text(text("/extmetadata/ImageDescription/value"))
        .chars()
        .take(160)
        .collect();
    Some(ArticlePhoto {
        thumb: thumb.to_string(),
        full,
        page: text("/descriptionurl").to_string(),
        credit: plain_text(text("/extmetadata/Artist/value")),
        licence,
        caption,
    })
}

/// CC0, CC BY, CC BY-SA and public domain; never a non-commercial or
/// no-derivatives licence.
pub(crate) fn open_licence(licence: &str) -> bool {
    let licence = licence.to_ascii_lowercase().replace('-', " ");
    let restricted = licence
        .split_whitespace()
        .any(|word| word == "nc" || word == "nd");
    !restricted
        && (licence.starts_with("cc by")
            || licence.starts_with("cc0")
            || licence.starts_with("public domain")
            || licence.starts_with("pd"))
}

/// Commons metadata is HTML: tags out, the common entities decoded, spaces
/// collapsed.
pub(crate) fn plain_text(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut in_tag = false;
    for c in html.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => {
                in_tag = false;
                out.push(' ');
            }
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    let decoded = out
        .replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">");
    decoded.split_whitespace().collect::<Vec<_>>().join(" ")
}
