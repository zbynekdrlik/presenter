//! The addresses of the fonts. Which font is taken, and what weight a face
//! gets, the crate of the graphics tests.

use super::MAX_BYTES;
use crate::router::asked::{asked, bytes_of, raw, request, respond, sent, upload, with};
use crate::state::AppState;
use axum::http::{header, Method, Request, StatusCode};
use axum::response::Response;
use presenter_api::stream::files::{DeleteFont, ListFonts};
use presenter_core::stream::StreamFont;
use presenter_graphics::test_fonts::{mislabelled, with_os2_italic, with_os2_version, GRUPPO_TTF};

const UPLOAD: &str = "/stream/fonts";
const CSS: &str = "/stream/fonts.css";

async fn server() -> (AppState, tempfile::TempDir) {
    let folder = tempfile::tempdir().unwrap();
    let state = AppState::in_memory_with_files(folder.path()).await;
    (state.unwrap(), folder)
}

async fn font(state: &AppState, name: &str, bytes: &[u8]) -> StreamFont {
    let (status, font) = sent(state, upload(UPLOAD, name, bytes)).await;
    assert_eq!(status, StatusCode::OK, "{font}");
    serde_json::from_value(font).unwrap()
}

async fn text(response: Response) -> String {
    String::from_utf8(bytes_of(response).await).unwrap()
}

fn sheet() -> Request<axum::body::Body> {
    request(Method::GET, CSS, None)
}

#[tokio::test]
async fn a_font_is_kept_by_the_browser_for_ever() {
    let (state, _folder) = server().await;
    let font = font(&state, "Gruppo-Regular.ttf", GRUPPO_TTF).await;
    assert_eq!(
        (font.family.as_str(), font.format.as_str()),
        ("Gruppo", "ttf")
    );
    let list = asked(&state, ListFonts, (), ()).await.unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].id, font.id);

    let address = format!("/stream/fonts/{}", font.id);
    let served = respond(&state, request(Method::GET, &address, None)).await;
    assert_eq!(served.status(), StatusCode::OK);
    let headers = served.headers();
    let for_ever = "public, max-age=31536000, immutable";
    assert_eq!(headers[header::CACHE_CONTROL], for_ever);
    assert_eq!(headers[header::CONTENT_TYPE], "font/ttf");
    assert_eq!(headers[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
    assert_eq!(bytes_of(served).await, GRUPPO_TTF);

    asked(&state, DeleteFont, font.id, ()).await.unwrap();
    for method in [Method::GET, Method::DELETE] {
        let (status, _) = raw(&state, method, &address, None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }
}

#[tokio::test]
async fn what_cannot_be_used_is_refused_and_its_fault_said() {
    let (state, _folder) = server().await;
    // As the font 71 at both halls: a browser throws it away.
    let broken = with_os2_version(GRUPPO_TTF, 5);
    let (status, refusal) = sent(&state, upload(UPLOAD, "a.ttf", &broken)).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let detail = refusal["detail"].as_str().unwrap_or_default();
    assert!(detail.contains("OS/2"), "{refusal}");

    let mut large = GRUPPO_TTF.to_vec();
    large.resize(MAX_BYTES + 1, 0);
    let (status, refusal) = sent(&state, upload(UPLOAD, "a.ttf", &large)).await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(refusal["message"], "Písmo je priveľké, najviac 5 MB");
    assert!(asked(&state, ListFonts, (), ()).await.unwrap().is_empty());
}

/// #830: every face with its own weight, or the browser takes one for them all.
#[tokio::test]
async fn the_sheet_has_a_rule_for_every_face() {
    let (state, _folder) = server().await;
    let light = mislabelled("Rodina", "Light");
    let light = font(&state, "Rodina-Light.ttf", &light).await.id;
    let black = with_os2_italic(&mislabelled("Rodina", "Black Italic"));
    let black = font(&state, "Rodina-BlackItalic.ttf", &black).await.id;

    let css = text(respond(&state, sheet()).await).await;
    let rules: Vec<&str> = css.split("@font-face").collect();
    assert_eq!(rules.len(), 3, "{css}");
    for (id, weight, style) in [(light, 300, "normal"), (black, 900, "italic")] {
        let source = format!("url(\"/stream/fonts/{id}\") format(\"truetype\")");
        let rule = rules.iter().find(|rule| rule.contains(&source)).unwrap();
        assert!(rule.contains("font-family: \"Rodina\";"), "{rule}");
        assert!(rule.contains(&format!("font-weight: {weight};")), "{rule}");
        assert!(rule.contains(&format!("font-style: {style};")), "{rule}");
    }
}

#[tokio::test]
async fn the_sheet_is_sent_again_only_when_it_is_another_one() {
    let (state, _folder) = server().await;
    font(&state, "Gruppo-Regular.ttf", GRUPPO_TTF).await;
    let first = respond(&state, sheet()).await;
    assert_eq!(first.headers()[header::CACHE_CONTROL], "no-cache");
    let tag = first.headers()[header::ETAG].to_str().unwrap().to_string();
    assert!(text(first).await.contains("\"Gruppo\""));

    let has = [("if-none-match", tag.as_str())];
    let same = respond(&state, with(sheet(), &has)).await;
    assert_eq!(same.status(), StatusCode::NOT_MODIFIED);
    font(&state, "Rodina.ttf", &mislabelled("Rodina", "Light")).await;
    let changed = respond(&state, with(sheet(), &has)).await;
    assert_eq!(changed.status(), StatusCode::OK);
    assert!(text(changed).await.contains("\"Rodina\""));
}
