//! The pages of the interface and their files, embedded in the server.

use axum::{
    extract::Path,
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::{Html, IntoResponse, Response},
};
use include_dir::{include_dir, Dir};

/// What `scripts/build-ui.sh` made. A server built without it still compiles;
/// its pages answer 503.
static WASM_UI_DIR: Dir<'_> = include_dir!("$CARGO_MANIFEST_DIR/../presenter-ui/dist");

/// The programs of the interface, `src/bin` of `presenter-ui` (#1142). A device
/// downloads the one of its page; an address has the program its route names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Program {
    /// The stage displays, the stream's graphics and the camera crew's page.
    Display,
    Tablet,
    Operator,
    Study,
    Settings,
    /// The editor of the stream's graphics.
    Editor,
    /// The guests, their QR code, the interpreter and the prompter.
    Listen,
}

impl Program {
    #[cfg(test)]
    pub(super) const ALL: [Self; 7] = [
        Self::Display,
        Self::Tablet,
        Self::Operator,
        Self::Study,
        Self::Settings,
        Self::Editor,
        Self::Listen,
    ];

    const fn file(self) -> &'static str {
        match self {
            Self::Display => "display.html",
            Self::Tablet => "tablet.html",
            Self::Operator => "operator.html",
            Self::Study => "study.html",
            Self::Settings => "settings.html",
            Self::Editor => "editor.html",
            Self::Listen => "listen.html",
        }
    }

    /// The page. `no-store` is deliberate: it names the program's files by the
    /// hash of their content, so a kept page (an always-on stage TV above all)
    /// would go on asking for the old ones after a deploy.
    pub(super) async fn page(self) -> Response {
        match WASM_UI_DIR.get_file(self.file()) {
            Some(file) => {
                let html = String::from_utf8_lossy(file.contents());
                ([(header::CACHE_CONTROL, "no-store")], Html(html)).into_response()
            }
            None => {
                let html = format!(
                    "<!DOCTYPE html><html><body>\
                     <h1>The interface is not built</h1>\
                     <p><code>{}</code> is missing: run <code>scripts/build-ui.sh</code> \
                     before building the server.</p>\
                     </body></html>",
                    self.file()
                );
                (StatusCode::SERVICE_UNAVAILABLE, Html(html)).into_response()
            }
        }
    }
}

/// Serve static assets from the embedded WASM build directory.
/// Handles paths like `/ui-pkg/tablet-<hash>_bg.wasm`, `/ui-pkg/tablet-<hash>.js`, CSS files, etc.
/// #850 B1c: `scripts/build-ui.sh` writes `.br` and `.gz` siblings of every
/// `.wasm` / `.js` / `.css`; the one the client accepts is sent as it is (a
/// 5.4 MB wasm is 1.3 MB as brotli, 1.9 MB as gzip), never compressed per
/// request on the N100.
///
/// The pages are not among them: each has its address, a page kept for a year
/// would go stale, and the guests' port must not know the operator's.
pub(super) async fn wasm_ui_asset(Path(path): Path<String>, headers: HeaderMap) -> Response {
    if path.ends_with(".html") {
        return (StatusCode::NOT_FOUND, "Asset not found").into_response();
    }
    let accept = headers
        .get(header::ACCEPT_ENCODING)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("");
    let Some(asset) = pick_asset(&path, accept, |p| {
        WASM_UI_DIR.get_file(p).map(|file| file.contents())
    }) else {
        return (StatusCode::NOT_FOUND, "Asset not found").into_response();
    };
    // Trunk fingerprints asset filenames (tablet-<hash>.js/.wasm),
    // so a given URL's bytes never change — cache them aggressively. A file
    // copied as it is (#999 `guest-player.js`) has no hash: revalidated, or a
    // fix would never reach a phone.
    let mut response = (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, mime_from_path(&path)),
            (header::CACHE_CONTROL, asset_cache_control(&path)),
        ],
        asset.body,
    )
        .into_response();
    let response_headers = response.headers_mut();
    if let Some(coding) = asset.encoding {
        response_headers.insert(header::CONTENT_ENCODING, HeaderValue::from_static(coding));
    }
    if asset.varies {
        response_headers.insert(header::VARY, HeaderValue::from_static("accept-encoding"));
    }
    response
}

/// `immutable` for a fingerprinted file (`name-<up to 16 hex>.ext`), else
/// `no-cache` for a script (a copied file like the guest's AudioWorklet); fonts
/// and other copied media keep the long cache (they never change in place).
fn asset_cache_control(path: &str) -> &'static str {
    let name = path.rsplit('/').next().unwrap_or(path);
    let stem = name.split('.').next().unwrap_or(name);
    let hashed = stem.rsplit_once('-').is_some_and(|(_, hash)| {
        (8..=16).contains(&hash.len()) && hash.chars().all(|c| c.is_ascii_hexdigit())
    });
    if hashed || !name.ends_with(".js") {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    }
}

/// The bytes one asset request gets.
#[derive(Debug, PartialEq, Eq)]
struct PickedAsset<'a> {
    body: &'a [u8],
    /// `br` / `gzip` for a precompressed sibling, `None` for the file itself.
    encoding: Option<&'static str>,
    /// A sibling exists, so the answer depends on Accept-Encoding.
    varies: bool,
}

/// `<path>.br` when the client accepts brotli, else `<path>.gz` when it
/// accepts gzip, else the file; `None` when the file does not exist.
fn pick_asset<'a>(
    path: &str,
    accept: &str,
    lookup: impl Fn(&str) -> Option<&'a [u8]>,
) -> Option<PickedAsset<'a>> {
    let original = lookup(path)?;
    let mut varies = false;
    for (coding, suffix) in [("br", ".br"), ("gzip", ".gz")] {
        if let Some(body) = lookup(&format!("{path}{suffix}")) {
            varies = true;
            if accepts(accept, coding) {
                return Some(PickedAsset {
                    body,
                    encoding: Some(coding),
                    varies,
                });
            }
        }
    }
    Some(PickedAsset {
        body: original,
        encoding: None,
        varies,
    })
}

/// Whether an Accept-Encoding value allows `coding`: named without `q=0`,
/// or not named and allowed by `*`. An explicit entry wins over `*`.
fn accepts(accept: &str, coding: &str) -> bool {
    let mut wildcard = false;
    for entry in accept.split(',') {
        let mut parts = entry.split(';');
        let name = parts.next().unwrap_or_default().trim();
        let allowed = !parts.any(is_zero_quality);
        if name.eq_ignore_ascii_case(coding) {
            return allowed;
        }
        if name == "*" {
            wildcard = allowed;
        }
    }
    wildcard
}

fn is_zero_quality(parameter: &str) -> bool {
    let parameter = parameter.trim();
    parameter
        .strip_prefix("q=")
        .or_else(|| parameter.strip_prefix("Q="))
        .and_then(|q| q.trim().parse::<f32>().ok())
        .is_some_and(|q| q <= 0.0)
}

/// Determine MIME type from file extension.
fn mime_from_path(path: &str) -> &'static str {
    if path.ends_with(".wasm") {
        "application/wasm"
    } else if path.ends_with(".js") {
        "application/javascript"
    } else if path.ends_with(".css") {
        "text/css"
    } else if path.ends_with(".json") {
        "application/json"
    } else if path.ends_with(".woff2") {
        "font/woff2"
    } else if path.ends_with(".woff") {
        "font/woff"
    } else if path.ends_with(".png") {
        "image/png"
    } else if path.ends_with(".svg") {
        "image/svg+xml"
    } else if path.ends_with(".ico") {
        "image/x-icon"
    } else {
        "application/octet-stream"
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_a_copied_script_is_revalidated() {
        const LONG: &str = "public, max-age=31536000, immutable";
        assert_eq!(asset_cache_control("tablet-1a2b3c4d5e6f7a8b.js"), LONG);
        assert_eq!(asset_cache_control("tablet-1a2b3c4d5e6f7a8b_bg.wasm"), LONG);
        assert_eq!(asset_cache_control("app-3e7742a97ced667a.css"), LONG);
        // Trunk writes the number without leading zeros: one build in sixteen has a shorter name.
        assert_eq!(asset_cache_control("operator-ffba220814030a4.js"), LONG);
        assert_eq!(asset_cache_control("fonts/Inter-Regular.woff2"), LONG);
        assert_eq!(asset_cache_control("guest-player.js"), "no-cache");
    }

    #[test]
    fn the_programs_are_those_of_the_interface() {
        let listed: HashMap<String, Vec<String>> =
            serde_json::from_str(include_str!("../../../presenter-ui/programs.json")).unwrap();
        let mut listed: Vec<String> = listed.into_keys().map(|name| name + ".html").collect();
        let mut ours = Program::ALL.map(Program::file);
        listed.sort_unstable();
        ours.sort_unstable();
        assert_eq!(listed, ours);
    }

    use super::*;
    use std::collections::HashMap;

    const WASM: &[u8] = b"raw wasm";
    const WASM_BR: &[u8] = b"brotli";
    const WASM_GZ: &[u8] = b"gzip";

    fn dist(files: &[(&'static str, &'static [u8])]) -> HashMap<&'static str, &'static [u8]> {
        files.iter().copied().collect()
    }

    fn pick(
        files: &HashMap<&'static str, &'static [u8]>,
        path: &str,
        accept: &str,
    ) -> Option<PickedAsset<'static>> {
        pick_asset(path, accept, |p| files.get(p).copied())
    }

    #[test]
    fn brotli_wins_then_gzip_then_the_file_itself() {
        let files = dist(&[
            ("a.wasm", WASM),
            ("a.wasm.br", WASM_BR),
            ("a.wasm.gz", WASM_GZ),
        ]);
        let chrome = pick(&files, "a.wasm", "gzip, deflate, br, zstd").unwrap();
        assert_eq!(
            (chrome.body, chrome.encoding, chrome.varies),
            (WASM_BR, Some("br"), true)
        );
        let old = pick(&files, "a.wasm", "gzip, deflate").unwrap();
        assert_eq!((old.body, old.encoding), (WASM_GZ, Some("gzip")));
        let none = pick(&files, "a.wasm", "").unwrap();
        assert_eq!((none.body, none.encoding, none.varies), (WASM, None, true));
    }

    #[test]
    fn q_zero_refuses_and_an_explicit_entry_beats_the_wildcard() {
        let files = dist(&[("a.js", WASM), ("a.js.br", WASM_BR), ("a.js.gz", WASM_GZ)]);
        assert_eq!(
            pick(&files, "a.js", "br;q=0, gzip").unwrap().encoding,
            Some("gzip")
        );
        assert_eq!(
            pick(&files, "a.js", "br;q=0, *").unwrap().encoding,
            Some("gzip")
        );
        assert_eq!(pick(&files, "a.js", "*").unwrap().encoding, Some("br"));
        assert_eq!(
            pick(&files, "a.js", "BR;q=0.5").unwrap().encoding,
            Some("br")
        );
        assert_eq!(pick(&files, "a.js", "identity").unwrap().encoding, None);
        assert_eq!(
            pick(&files, "a.js", "br;Q=0, gzip").unwrap().encoding,
            Some("gzip")
        );
    }

    #[test]
    fn a_file_without_siblings_is_sent_as_it_is_and_a_missing_one_is_none() {
        let files = dist(&[("icon.png", WASM)]);
        let icon = pick(&files, "icon.png", "br").unwrap();
        assert_eq!((icon.body, icon.encoding, icon.varies), (WASM, None, false));
        assert_eq!(pick(&files, "gone.wasm", "br"), None);
    }
}
