//! The three menus in a computer's bar (#875): Stránky (the sections without a
//! button of their own, and the study page), Obrazovky (the other surfaces, each
//! in a new tab) and Pripojenia (the server, Resolume and AI). How a menu opens
//! and closes is wstack's.
//!
//! Mounted only on a desktop (`header.rs`): the phone shell keeps its tab bar
//! and "Viac" sheet, and the chips must exist once, or their polls double
//! (`.claude/rules/phone-shell.md`). What is in a menu stays in the page, so the
//! chips keep polling and the Pripojenia button reads their state while closed.

use leptos::attr::any_attribute::IntoAnyAttribute;
use leptos::attr::custom::custom_attribute;
use leptos::prelude::*;
use presenter_api::devices::walls::ResolumeConnectionState;
use wstack_look::page::Menu;

use crate::components::ai_status::AiStatusChip;
use crate::components::resolume_status::{HostLink, ResolumeStatusChips};
use crate::components::surface_nav::SurfaceNav;
use crate::components::talk::role_of;
use crate::state::app_context::AppContext;
use crate::state::view_nav::{set_view, VIEWS};
use crate::utils::dom_attr::bool_attr;
use crate::utils::keyboard::let_go_of_the_pressed_button;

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
        .filter(|h| h.state == Some(ResolumeConnectionState::Error))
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
            .all(|h| h.state == Some(ResolumeConnectionState::Connected))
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

#[component]
fn HeaderMenu(
    id: &'static str,
    label: ViewFn,
    /// `data-state` of the button (Pripojenia: ok / checking / down).
    #[prop(default = Signal::stored("idle"), into)]
    state: Signal<&'static str>,
    /// The section shown is one of this menu's items.
    #[prop(default = Signal::stored(false), into)]
    active: Signal<bool>,
    #[prop(optional, into)] title: Signal<String>,
    children: Children,
) -> impl IntoView {
    let button = vec![
        role_of("header-menu-toggle"),
        custom_attribute("data-menu", id).into_any_attr(),
        custom_attribute("data-state", move || state.get()).into_any_attr(),
        custom_attribute("data-active", move || bool_attr(active.get())).into_any_attr(),
        custom_attribute("title", move || title.get()).into_any_attr(),
    ];
    view! {
        <Menu label=label button_attrs=button attr:data-role="header-menu" attr:data-menu=id>
            // The menu has given the focus to its button before the row does anything.
            <div
                data-role="header-menu-panel"
                data-menu=id
                on:click=|_| let_go_of_the_pressed_button()
            >
                {children()}
            </div>
        </Menu>
    }
}

/// Stránky, Obrazovky and Pripojenia, in this order (after Piesne and Biblia).
#[component]
pub fn HeaderMenus(version: RwSignal<String>) -> impl IntoView {
    let ctx = use_ctx!(AppContext);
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
                label=ViewFn::from(|| view! { <span>"Obrazovky"</span> })
            >
                <SurfaceNav />
            </HeaderMenu>
            <HeaderMenu
                id="connections"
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
            state: Some(state),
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
    fn a_host_nobody_knows_about_is_neither_well_nor_down() {
        let not_known = HostLink {
            label: "Bridge SNV".to_string(),
            state: None,
        };
        assert_eq!(summarize(false, &[not_known], "ok"), Health::Checking);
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
