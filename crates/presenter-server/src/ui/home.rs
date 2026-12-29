//! The home page `/` (#938): the way in on a phone. The most used surfaces
//! first as big tiles, the rest as full-width rows below, Slovak labels. The
//! order of the tiles was read from SNV's `GET /ui/usage` (90 days, 2026-11-12:
//! operator 440 presses + its tabs, study 302, tablet 69). The AI tab (19
//! presses, 15 of them from a phone) sits above the tablet because the owner
//! asked for it on the phone (#938); read the counters again before reordering
//! (`ui-usage.md`).

use axum::response::Html;
use presenter_api::pages::version_label;

use super::styles;
use crate::router::{BUILD_CHANNEL, VERSION};

/// One link of the page.
struct Surface {
    href: &'static str,
    label: &'static str,
    hint: &'static str,
    /// Opens in a new tab (the settings page, as before).
    new_tab: bool,
}

const fn surface(href: &'static str, label: &'static str, hint: &'static str) -> Surface {
    Surface {
        href,
        label,
        hint,
        new_tab: false,
    }
}

/// The most used surfaces, in the order of their use.
const MOST_USED: [Surface; 4] = [
    surface(
        "/ui/operator",
        "Operátor",
        "Piesne, Biblia, časovače — ovládanie stien",
    ),
    surface(
        "/ui/study",
        "Študovanie Biblie",
        "Čítanie, miesta, čítací plán a príprava kázne",
    ),
    surface(
        "/ui/operator/ai",
        "AI asistent",
        "Operátor rovno na karte AI",
    ),
    surface("/ui/tablet", "Tablet", "Verše a kázeň na dotykovom tablete"),
];

/// The other sections: a heading and its links.
const SECTIONS: [(&str, &[Surface]); 4] = [
    (
        "Stream",
        &[
            surface("/stream/stream", "Stream výstup (OBS)", "Grafika pre OBS"),
            surface("/ui/stream", "Stream editor", "Scény, menovky, písma"),
        ],
    ),
    (
        "Pódium a obrazovky",
        &[
            surface("/stage", "Pódiový výstup", "Text na obrazovkách pre pódium"),
            surface("/ui/camera", "Kameramani", "Obrazovka pre kameru"),
            surface("/stream/timer", "Časovač", "Časovač pre stream"),
        ],
    ),
    (
        "Tlmočenie",
        &[
            surface("/ui/sepkar", "Šepkár", "Tipy pre tlmočníka"),
            surface(
                "/ui/interpreter",
                "Tlmočník",
                "Obrazovka tlmočníka na tablete",
            ),
        ],
    ),
    (
        "Ďalšie",
        &[
            surface("/ui/bible", "Biblia", "Operátor na karte Biblia"),
            Surface {
                href: "/ui/settings",
                label: "Nastavenia",
                hint: "Zariadenia, integrácie, preklady",
                new_tab: true,
            },
        ],
    ),
];

/// The link's control id for the usage log (#1061): `home` + its path.
fn role(href: &str) -> String {
    format!("home{}", href.replace('/', "-"))
}

/// The colours that were chosen in Nastavenia for this browser, before the first
/// picture (`presenter-ui/src/state/theme.rs` stores them).
const THEME_SCRIPT: &str = r#"(function () {
  try {
    var chosen = JSON.parse(localStorage.getItem("presenter:theme"));
    if (chosen === "turquoise") document.documentElement.setAttribute("data-ws-theme", chosen);
  } catch (_) {}
})();"#;

/// The usage log of this SSR page (#1061, `.claude/rules/ui-usage.md`): the
/// WASM pages' rule in a few lines — a press on a `[data-role]` goes to
/// `POST /ui/usage` by `sendBeacon` (the link then leaves the page), the shell
/// by the WASM phone-shell query (`usage_script` fills it in), nothing in an
/// automated browser.
const USAGE_SCRIPT: &str = r#"(function () {
  if (navigator.webdriver || !navigator.sendBeacon) return;
  var phone = "__PHONE_SHELL_QUERY__";
  document.addEventListener("click", function (ev) {
    var control = ev.target && ev.target.closest && ev.target.closest("[data-role]");
    if (!control) return;
    var shell = window.matchMedia && window.matchMedia(phone).matches ? "phone" : "desktop";
    var row = { page: location.pathname, shell: shell, role: control.getAttribute("data-role"), kind: "click", count: 1 };
    navigator.sendBeacon("/ui/usage", JSON.stringify([row]));
  }, true);
})();"#;

fn usage_script() -> String {
    USAGE_SCRIPT.replace(
        "__PHONE_SHELL_QUERY__",
        presenter_core::phone_shell::PHONE_SHELL_QUERY,
    )
}

/// One link as HTML. Every value comes from the constants above, never from a
/// request or the database, so nothing here needs escaping.
fn link(surface: &Surface, class: &str) -> String {
    let Surface {
        href, label, hint, ..
    } = surface;
    let role = role(href);
    let tab = if surface.new_tab {
        r#" target="_blank" rel="noopener""#
    } else {
        ""
    };
    format!(
        r#"<li><a class="{class}" href="{href}"{tab} data-role="{role}"><span class="home__label">{label}</span><span class="home__hint">{hint}</span></a></li>"#
    )
}

fn section(title: &str, list_class: &str, link_class: &str, links: &[Surface]) -> String {
    let links: String = links.iter().map(|s| link(s, link_class)).collect();
    format!(
        r#"<section class="home__section"><h2>{title}</h2><ul class="{list_class}">{links}</ul></section>"#
    )
}

/// `GET /`.
pub fn render_home_ui() -> Html<String> {
    let mut sections = section("Najčastejšie", "home__tiles", "home__tile", &MOST_USED);
    for (title, links) in SECTIONS {
        sections.push_str(&section(title, "home__links", "home__link", links));
    }
    // The shared tones stand in front: a rule of ours that says as much wins.
    let (tones, style) = (wstack_look::PAGE, styles::HOME);
    let version = version_label(VERSION, BUILD_CHANNEL);
    let script = usage_script();
    Html(format!(
        r#"<!DOCTYPE html><html lang="sk" data-ws-theme="blue"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><title>Presenter</title><style>{tones}{style}</style><script>{THEME_SCRIPT}</script></head><body class="home"><main class="home__container"><header class="home__header"><h1>Presenter</h1><span class="home__version" data-testid="version">{version}</span></header>{sections}</main><script>{script}</script></body></html>"#
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_link_has_a_control_id_and_the_page_counts_its_presses() {
        let html = render_home_ui().0;
        let links = html.matches("<a ").count();
        assert!(links >= 12, "{links} links");
        assert_eq!(html.matches("data-role=\"home-").count(), links);
        assert!(html.contains("data-role=\"home-ui-operator-ai\""));
        // The script is served as written: no HTML escaping inside `<script>`.
        assert!(html.contains(&usage_script()));
        assert!(html.contains(presenter_core::phone_shell::PHONE_SHELL_QUERY));
        assert!(html.contains(THEME_SCRIPT));
    }
}
