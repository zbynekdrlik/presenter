//! The home page `/` (#938): the way in on a phone. The most used surfaces
//! first as big tiles, the rest as full-width rows below, Slovak labels. The
//! order of the tiles was read from SNV's `GET /ui/usage` (90 days, 2026-11-12:
//! operator 440 presses + its tabs, study 302, tablet 69). The AI tab (19
//! presses, 15 of them from a phone) sits above the tablet because the owner
//! asked for it on the phone (#938); read the counters again before reordering
//! (`ui-usage.md`).

use axum::response::Html;
use leptos::prelude::*;
use reactive_graph::owner::Owner;

use super::styles;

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
    surface("/ui/study", "Štúdium", "Biblia na čítanie a príprava kázne"),
    surface(
        "/ui/operator/ai",
        "AI asistent",
        "Operátor rovno na karte AI",
    ),
    surface(
        "/ui/tablet",
        "Tablet",
        "Piesne a kázeň na dotykovom tablete",
    ),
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

fn link(surface: &Surface, class: &'static str) -> impl IntoView {
    let (target, rel) = if surface.new_tab {
        (Some("_blank"), Some("noopener"))
    } else {
        (None, None)
    };
    view! {
        <li>
            <a class=class href=surface.href target=target rel=rel data-role=role(surface.href)>
                <span class="home__label">{surface.label}</span>
                <span class="home__hint">{surface.hint}</span>
            </a>
        </li>
    }
}

#[component]
fn HomeDocument() -> impl IntoView {
    view! {
        <html lang="sk">
            <head>
                <meta charset="utf-8" />
                <meta name="viewport" content="width=device-width, initial-scale=1" />
                <title>"Presenter"</title>
                <style>{styles::HOME}</style>
            </head>
            <body class="home">
                <main class="home__container">
                    <header class="home__header">
                        <h1>"Presenter"</h1>
                    </header>
                    <section class="home__section">
                        <h2>"Najčastejšie"</h2>
                        <ul class="home__tiles">
                            {MOST_USED.iter().map(|s| link(s, "home__tile")).collect_view()}
                        </ul>
                    </section>
                    {SECTIONS
                        .iter()
                        .map(|(title, links)| {
                            view! {
                                <section class="home__section">
                                    <h2>{*title}</h2>
                                    <ul class="home__links">
                                        {links.iter().map(|s| link(s, "home__link")).collect_view()}
                                    </ul>
                                </section>
                            }
                        })
                        .collect_view()}
                </main>
                <script>{usage_script()}</script>
            </body>
        </html>
    }
}

pub async fn render_home_ui() -> anyhow::Result<Html<String>> {
    let owner = Owner::new_root(None);
    let html = owner.with(|| view! { <HomeDocument /> }.into_view().to_html());
    Ok(Html(format!("<!DOCTYPE html>{html}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn every_link_has_a_control_id_and_the_page_counts_its_presses() {
        let html = render_home_ui().await.unwrap().0;
        let links = html.matches("<a ").count();
        assert!(links >= 12, "{links} links");
        assert_eq!(html.matches("data-role=\"home-").count(), links);
        assert!(html.contains("data-role=\"home-ui-operator-ai\""));
        // The script is served as written: no HTML escaping inside `<script>`.
        assert!(html.contains(&usage_script()));
        assert!(html.contains(presenter_core::phone_shell::PHONE_SHELL_QUERY));
    }
}
