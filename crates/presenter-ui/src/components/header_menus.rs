//! The three menus in a computer's bar (#875): Stránky (the sections without a
//! button of their own, and the study page), Obrazovky (the other surfaces, each
//! in a new tab) and Pripojenia (the server, Resolume and AI). One menu is open
//! at a time; Escape, a press outside and picking an item close it.
//!
//! Mounted only on a desktop (`header.rs`): the phone shell keeps its tab bar
//! and "Viac" sheet, and the chips must exist once, or their polls double
//! (`.claude/rules/phone-shell.md`). Panels are hidden, never unmounted, so the
//! chips keep polling and the Pripojenia button reads their state while closed.

use leptos::prelude::*;
use presenter_api::devices::walls::ResolumeConnectionState;
use wasm_bindgen::JsCast;

use crate::components::ai_status::AiStatusChip;
use crate::components::icon::{icon, CARET};
use crate::components::resolume_status::{HostLink, ResolumeStatusChips};
use crate::components::surface_nav::SurfaceNav;
use crate::state::app_context::AppContext;
use crate::state::view_nav::{set_view, VIEWS};
use crate::utils::dom_attr::bool_attr;

/// Sections with their own button in the header row.
pub const DIRECT_VIEWS: [&str; 2] = ["worship", "bible"];
/// The section behind the ⚙ button.
pub const SETTINGS_VIEW: &str = "settings";

/// The sections the Stránky menu lists: every view without its own button.
pub fn menu_views() -> impl Iterator<Item = (&'static str, &'static str)> {
    VIEWS
        .into_iter()
        .filter(|(id, _)| !DIRECT_VIEWS.contains(id) && *id != SETTINGS_VIEW)
}

/// What the Pripojenia button says without being opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Health {
    /// Every connection answered.
    Ok,
    /// Nothing is down, but something has not answered yet.
    Checking,
    /// These connections are down (Resolume host labels, "AI").
    Down(Vec<String>),
}

/// A Resolume host is down once the server reports `error` (the chip's yellow
/// and red); AI once its chip says `unavailable`. A failed last call or a
/// first poll still on its way is not an outage. A server that does not answer
/// says nothing about the others: what is known of them is old.
pub(crate) fn summarize(server_lost: bool, hosts: &[HostLink], ai_state: &str) -> Health {
    if server_lost {
        return Health::Down(vec!["server".to_string()]);
    }
    let mut down: Vec<String> = hosts
        .iter()
        .filter(|h| h.state == ResolumeConnectionState::Error)
        .map(|h| h.label.clone())
        .collect();
    if ai_state == "unavailable" {
        down.push("AI".to_string());
    }
    if !down.is_empty() {
        Health::Down(down)
    } else if ai_state == "ok"
        && hosts
            .iter()
            .all(|h| h.state == ResolumeConnectionState::Connected)
    {
        Health::Ok
    } else {
        Health::Checking
    }
}

pub(crate) fn health_label(health: &Health) -> String {
    match health {
        Health::Down(names) => format!("Odpojené: {}", names.join(", ")),
        _ => "Pripojenia".to_string(),
    }
}

pub(crate) fn health_state(health: &Health) -> &'static str {
    match health {
        Health::Ok => "ok",
        Health::Checking => "checking",
        Health::Down(_) => "down",
    }
}

/// Close the open menu on Escape (focus back on its button) and on a press
/// outside every menu. Removed when the menus unmount (a window crossing to
/// the phone shell).
fn close_on_escape_and_outside(open: RwSignal<Option<&'static str>>) {
    let escape = window_event_listener_untyped("keydown", move |ev| {
        let Some(key) = ev.dyn_ref::<web_sys::KeyboardEvent>().map(|k| k.key()) else {
            return;
        };
        if key != "Escape" {
            return;
        }
        let Some(id) = open.try_get_untracked().flatten() else {
            return;
        };
        open.set(None);
        let selector = format!("[data-role=\"header-menu-toggle\"][data-menu=\"{id}\"]");
        if let Ok(Some(button)) = crate::utils::window::document().query_selector(&selector) {
            if let Ok(button) = button.dyn_into::<web_sys::HtmlElement>() {
                let _ = button.focus();
            }
        }
    });
    let outside = window_event_listener_untyped("pointerdown", move |ev| {
        if open.try_get_untracked().flatten().is_none() {
            return;
        }
        let inside = ev
            .target()
            .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
            .and_then(|el| el.closest("[data-role=\"header-menu\"]").ok().flatten())
            .is_some();
        if !inside {
            open.set(None);
        }
    });
    on_cleanup(move || {
        escape.remove();
        outside.remove();
    });
}

/// A picked item (a link or a button) closes its menu; a status chip that is
/// only text does not.
fn close_on_item(ev: leptos::ev::MouseEvent, open: RwSignal<Option<&'static str>>) {
    let on_item = ev
        .target()
        .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
        .and_then(|el| el.closest("a, button").ok().flatten())
        .is_some();
    if on_item {
        open.set(None);
    }
}

#[component]
fn HeaderMenu(
    id: &'static str,
    open: RwSignal<Option<&'static str>>,
    label: ViewFn,
    /// `data-state` of the button (Pripojenia: ok / checking / down).
    #[prop(optional, into)]
    state: Option<Signal<&'static str>>,
    /// The section shown is one of this menu's items.
    #[prop(optional, into)]
    active: Option<Signal<bool>>,
    #[prop(optional, into)] title: Option<Signal<String>>,
    children: Children,
) -> impl IntoView {
    let is_open = move || open.get() == Some(id);
    let toggle = move |_| {
        open.update(|current| *current = if *current == Some(id) { None } else { Some(id) });
    };
    let panel_id = format!("header-menu-{id}");
    view! {
        <div class="menu" data-role="header-menu" data-menu=id data-open=move || bool_attr(is_open())>
            <button
                type="button"
                class="ws-button ws-quiet"
                data-role="header-menu-toggle"
                data-menu=id
                data-state=move || state.map(|s| s.get()).unwrap_or("idle")
                data-active=move || bool_attr(active.is_some_and(|a| a.get()))
                aria-expanded=move || bool_attr(is_open())
                aria-controls=panel_id.clone()
                title=move || title.map(|t| t.get()).unwrap_or_default()
                on:click=toggle
            >
                {label.run()}
                {icon(CARET)}
            </button>
            <div
                class="menu-panel"
                id=panel_id
                data-role="header-menu-panel"
                data-menu=id
                hidden=move || !is_open()
                on:click=move |ev| close_on_item(ev, open)
            >
                {children()}
            </div>
        </div>
    }
}

/// Stránky, Obrazovky and Pripojenia, in this order (after Piesne and Biblia).
#[component]
pub fn HeaderMenus(version: RwSignal<String>) -> impl IntoView {
    let ctx = use_ctx!(AppContext);
    let open = RwSignal::new(None::<&'static str>);
    close_on_escape_and_outside(open);

    let hosts = RwSignal::new(Vec::<HostLink>::new());
    let ai_state = RwSignal::new("checking");
    // A page that is only starting has no line yet either; that is not a loss.
    let was_connected = Memo::new(move |was: Option<&bool>| {
        was.copied().unwrap_or(false) || ctx.ws_connected.get()
    });
    let health = Memo::new(move |_| {
        let server_lost = was_connected.get() && !ctx.ws_connected.get();
        hosts.with(|hosts| summarize(server_lost, hosts, ai_state.get()))
    });
    let health_text = Signal::derive(move || health.with(health_label));
    let pages_active = Signal::derive(move || {
        let view = ctx.view.get();
        menu_views().any(|(id, _)| id == view)
    });
    let section = move |(id, label): (&'static str, &'static str)| {
        let is_shown = move || ctx.view.with(|view| view == id);
        view! {
            <button
                type="button"
                class="ws-row"
                data-role="view-toggle"
                data-view=id
                data-active=move || bool_attr(is_shown())
                aria-current=move || is_shown().then_some("page")
                on:click=move |_| set_view(ctx.view, id)
            >
                <span>{label}</span>
            </button>
        }
    };

    view! {
        <div class="bar-menus" data-role="header-menus">
            <HeaderMenu
                id="pages"
                open=open
                active=pages_active
                label=ViewFn::from(|| view! { <span>"Stránky"</span> })
            >
                <a class="ws-row" data-role="header-menu-study" href="/ui/study">
                    <span>"Študovanie Biblie"</span>
                </a>
                {menu_views().map(section).collect_view()}
            </HeaderMenu>
            <HeaderMenu
                id="screens"
                open=open
                label=ViewFn::from(|| view! { <span>"Obrazovky"</span> })
            >
                <SurfaceNav />
            </HeaderMenu>
            <HeaderMenu
                id="connections"
                open=open
                state=Signal::derive(move || health.with(health_state))
                title=health_text
                label=ViewFn::from(move || view! {
                    <span class="status-dot" aria-hidden="true"></span>
                    <span data-role="connections-label">{move || health_text.get()}</span>
                })
            >
                <div data-role="connections-list">
                    <ResolumeStatusChips report=hosts />
                    <AiStatusChip report=ai_state />
                </div>
                <span class="menu-version" data-role="header-version" data-testid="version">{move || version.get()}</span>
            </HeaderMenu>
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn host(label: &str, state: ResolumeConnectionState) -> HostLink {
        HostLink {
            label: label.to_string(),
            state,
        }
    }

    #[test]
    fn the_pages_menu_lists_every_section_without_its_own_button_in_order() {
        let ids: Vec<_> = menu_views().map(|(id, _)| id).collect();
        assert_eq!(ids, ["timers", "ai", "menovky"]);
    }

    #[test]
    fn everything_answered_is_ok() {
        let health = summarize(
            false,
            &[host("Bridge SNV", ResolumeConnectionState::Connected)],
            "ok",
        );
        assert_eq!(health, Health::Ok);
        assert_eq!(health_label(&health), "Pripojenia");
        assert_eq!(health_state(&health), "ok");
    }

    #[test]
    fn no_host_configured_and_ai_up_is_ok() {
        assert_eq!(summarize(false, &[], "ok"), Health::Ok);
    }

    #[test]
    fn a_host_in_error_names_itself_on_the_button() {
        let health = summarize(
            false,
            &[
                host("Bridge SNV", ResolumeConnectionState::Connected),
                host("CG Resolume", ResolumeConnectionState::Error),
            ],
            "ok",
        );
        assert_eq!(health, Health::Down(vec!["CG Resolume".to_string()]));
        assert_eq!(health_label(&health), "Odpojené: CG Resolume");
        assert_eq!(health_state(&health), "down");
    }

    #[test]
    fn ai_unavailable_is_down_and_listed_after_the_hosts() {
        let health = summarize(
            false,
            &[host("CG Resolume", ResolumeConnectionState::Error)],
            "unavailable",
        );
        assert_eq!(health_label(&health), "Odpojené: CG Resolume, AI");
    }

    #[test]
    fn a_lost_server_is_named_alone() {
        let hosts = [host("CG Resolume", ResolumeConnectionState::Error)];
        let health = summarize(true, &hosts, "unavailable");
        assert_eq!(health_label(&health), "Odpojené: server");
        assert_eq!(health_state(&health), "down");
    }

    #[test]
    fn a_first_poll_or_a_failed_last_call_is_not_an_outage() {
        assert_eq!(summarize(false, &[], "checking"), Health::Checking);
        assert_eq!(summarize(false, &[], "last_call_failed"), Health::Checking);
        assert_eq!(
            summarize(
                false,
                &[host("Bridge SNV", ResolumeConnectionState::Connecting)],
                "ok"
            ),
            Health::Checking
        );
    }
}
