//! The section AI: a talk with the assistant that prepares presentations.

mod paste;
mod settings;
mod steps;
mod tools;

use leptos::prelude::*;
use presenter_api::assistant::{
    ClearConversation, ConversationId, Message, ReadAiStatus, ReadConversation, Said, Say, Speaker,
    Step, ToolAction, WhichConversation,
};
use wasm_bindgen::JsCast;

use crate::api::call::{call, call_within, stream};
use crate::api::ApiError;
use crate::components::icon::{icon, BIN, SETTINGS};
use crate::utils::dom_attr::bool_attr;
use settings::AiSettingsPanel;
use steps::Steps;

/// A tool the assistant uses for the answer that is on its way; what came of it
/// once it is done.
#[derive(Clone)]
struct ToolRun {
    tool: String,
    done: Option<ToolAction>,
}

/// The talk on the page.
#[derive(Clone, Copy)]
struct Talk {
    messages: RwSignal<Vec<Message>>,
    tools: RwSignal<Vec<ToolRun>>,
    /// An answer is on its way.
    waits: RwSignal<bool>,
    /// The server is asked to forget it.
    clearing: RwSignal<bool>,
    error: RwSignal<Option<String>>,
    /// Does the AI answer? Not known before it was asked.
    connected: RwSignal<Option<bool>>,
    /// How many times the conversation was cleared.
    clears: RwSignal<u32>,
}

impl Talk {
    fn new() -> Self {
        Self {
            messages: RwSignal::new(Vec::new()),
            tools: RwSignal::new(Vec::new()),
            waits: RwSignal::new(false),
            clearing: RwSignal::new(false),
            error: RwSignal::new(None),
            connected: RwSignal::new(None),
            clears: RwSignal::new(0),
        }
    }

    /// The conversation this browser had, from the server. What was said or
    /// cleared before it came is newer.
    fn restore(self) {
        leptos::task::spawn_local(async move {
            let answer = call(ReadConversation, (), this_conversation()).await;
            if self.clears.get_untracked() > 0 || !self.messages.with_untracked(Vec::is_empty) {
                return;
            }
            match answer {
                Ok(conversation) if conversation.messages.is_empty() => {}
                Ok(conversation) => {
                    self.messages.set(conversation.messages);
                    scroll_to_the_end();
                }
                Err(err) => {
                    let words = err.told("Predošlý rozhovor sa nenačítal");
                    self.error.set(Some(words));
                }
            }
        });
    }

    /// Does the AI answer? One that cannot be asked does not.
    fn look_at_status(self) {
        self.connected.set(None);
        leptos::task::spawn_local(async move {
            let status = call(ReadAiStatus, (), ()).await;
            self.connected
                .set(Some(status.is_ok_and(|status| status.connected)));
        });
    }

    fn say(self, text: String) {
        self.error.set(None);
        self.waits.set(true);
        self.tools.set(Vec::new());
        self.messages.update(|messages| {
            messages.push(Message {
                role: Speaker::User,
                content: text.clone(),
                actions: Vec::new(),
            });
        });
        let clears_before = self.clears.get_untracked();
        let cleared = move || self.clears.get_untracked() != clears_before;
        leptos::task::spawn_local(async move {
            if let (Err(err), false) = (self.hear(text, cleared).await, cleared()) {
                self.error.set(Some(err.told("AI neodpovedala")));
            }
            self.waits.set(false);
            self.tools.set(Vec::new());
            scroll_to_the_end();
        });
        scroll_to_the_end();
    }

    /// Sends the message and shows what the assistant does and answers, as it
    /// comes. After the conversation was `cleared` nothing of it is shown any
    /// more: the server drops that turn too.
    async fn hear(self, message: String, cleared: impl Fn() -> bool) -> Result<(), ApiError> {
        let said = Said {
            message,
            conversation_id: conversation_id(),
        };
        let mut incoming = Steps::default();
        stream(Say, (), said, |piece| {
            let steps = incoming.take(piece).into_iter();
            steps
                .filter(|_| !cleared())
                .for_each(|step| self.take(step));
        })
        .await
    }

    fn take(self, step: Step) {
        match step {
            Step::ToolStart { tool } => {
                self.tools
                    .update(|tools| tools.push(ToolRun { tool, done: None }));
                scroll_to_the_end();
            }
            Step::ToolDone(done) => self.tools.update(|tools| {
                if let Some(run) = tools.iter_mut().rev().find(|run| run.tool == done.tool) {
                    run.done = Some(done);
                }
            }),
            Step::Response { response, actions } => {
                self.messages.update(|messages| {
                    messages.push(Message {
                        role: Speaker::Assistant,
                        content: response,
                        actions,
                    });
                });
                scroll_to_the_end();
            }
            Step::Error { message } => {
                self.error.set(Some(format!("Chyba AI: {message}")));
                // The AI may have gone away in the middle: the dot says so at once.
                self.look_at_status();
            }
        }
    }

    /// What the server still remembers stays on the page.
    fn clear(self) {
        self.clearing.set(true);
        leptos::task::spawn_local(async move {
            match call_within(
                ClearConversation,
                (),
                this_conversation(),
                CLEARED_WITHIN_MS,
            )
            .await
            {
                Ok(()) => {
                    self.clears.update(|times| *times += 1);
                    self.messages.set(Vec::new());
                    self.tools.set(Vec::new());
                    self.error.set(None);
                }
                Err(err) => self.error.set(Some(err.told("Rozhovor sa nevymazal"))),
            }
            self.clearing.set(false);
        });
    }

    /// Nothing can be said now.
    fn is_busy(self) -> bool {
        self.waits.get() || self.clearing.get()
    }
}

#[component]
pub fn AiPage() -> impl IntoView {
    let talk = Talk::new();
    let settings_open = RwSignal::new(false);
    talk.look_at_status();
    talk.restore();

    view! {
        <div class="talk" data-role="ai-chat">
            <header class="talk-head">
                <h2>"AI asistent"</h2>
                <button
                    type="button"
                    class="ws-button ws-quiet"
                    data-role="ai-connection"
                    title="Kliknutím overíš pripojenie"
                    on:click=move |_| talk.look_at_status()
                >
                    <i class="ws-dot" data-connected=move || talk.connected.get().map(bool_attr)></i>
                    <span>
                        {move || match talk.connected.get() {
                            None => "Overujem…",
                            Some(true) => "Pripojený",
                            Some(false) => "Odpojený",
                        }}
                    </span>
                </button>
                <button
                    type="button"
                    class="ws-button ws-quiet talk-clear"
                    data-role="ai-clear"
                    title="Vymazať rozhovor"
                    prop:disabled=move || talk.clearing.get()
                    on:click=move |_| talk.clear()
                >
                    {icon(BIN)}
                    <span>"Vymazať"</span>
                </button>
                <button
                    type="button"
                    class="ws-button ws-icon"
                    data-role="ai-settings-toggle"
                    title="Nastavenie"
                    aria-label="Nastavenie"
                    aria-pressed=move || bool_attr(settings_open.get())
                    on:click=move |_| settings_open.update(|open| *open = !*open)
                >
                    {icon(SETTINGS)}
                </button>
            </header>
            <AiSettingsPanel open=settings_open saved=Callback::new(move |()| talk.look_at_status()) />
            <Messages talk=talk />
            <Ask talk=talk />
        </div>
    }
}

#[component]
fn Messages(talk: Talk) -> impl IntoView {
    let said = move |message: Message| {
        view! {
            <div class="talk-said" data-role="ai-message" data-message-role=message.role.word()>
                <p>{message.content}</p>
                <Done actions=message.actions />
            </div>
        }
    };
    view! {
        <div class="talk-messages" data-role="ai-messages">
            <Show when=move || talk.messages.with(Vec::is_empty)>
                <div class="talk-empty">
                    <p>"Vlož sem text od pastora a AI z neho sama pripraví prezentácie."</p>
                    <p>"Rozumie odkazom na Bibliu (napr. Žid 4:13 SEB), nadpisom (Názov:) aj obyčajnému textu."</p>
                </div>
            </Show>
            {move || talk.messages.get().into_iter().map(said).collect_view()}
            <Show when=move || talk.waits.get()>
                <div class="talk-waits" data-role="ai-loading">
                    <p>"AI pracuje" <span class="talk-dots" aria-hidden="true"></span></p>
                    <ul class="talk-done">
                        {move || talk.tools.get().into_iter().map(|run| step(&run.tool, run.done)).collect_view()}
                    </ul>
                </div>
            </Show>
            {move || talk.error.get().map(|error| view! {
                <p class="ai-trouble" data-role="ai-error">{error}</p>
            })}
        </div>
    }
}

/// What the assistant did for an answer.
#[component]
fn Done(actions: Vec<ToolAction>) -> impl IntoView {
    let line = |action: ToolAction| step(&action.tool.clone(), Some(action));
    (!actions.is_empty()).then(|| {
        view! { <ul class="talk-done">{actions.into_iter().map(line).collect_view()}</ul> }
    })
}

/// One tool: its name and, once it is done, what came of it.
fn step(tool: &str, done: Option<ToolAction>) -> impl IntoView {
    let state = match &done {
        None => "runs",
        Some(done) if done.failed => "failed",
        Some(_) => "done",
    };
    view! {
        <li data-state=state>
            <b>{tools::said(tool).to_string()}</b>
            <span>{done.map(|done| done.result_preview)}</span>
        </li>
    }
}

/// The field for a message: Enter sends it, Shift+Enter begins a new line.
#[component]
fn Ask(talk: Talk) -> impl IntoView {
    let text = RwSignal::new(String::new());
    let send = move || {
        if text.with_untracked(|text| text.trim().is_empty()) || untrack(|| talk.is_busy()) {
            return;
        }
        talk.say(text.get_untracked());
        text.set(String::new());
    };
    view! {
        <div class="talk-ask">
            <textarea
                class="ws-field"
                data-role="ai-input"
                placeholder="Napíš správu alebo vlož text od pastora…"
                aria-label="Správa pre AI"
                rows="3"
                prop:value=move || text.get()
                on:input=move |ev| text.set(event_target_value(&ev))
                on:keydown=move |ev| {
                    if ev.key() == "Enter" && !ev.shift_key() {
                        ev.prevent_default();
                        send();
                    }
                }
                on:paste=move |ev| {
                    if let Some(whole) = paste::paste(&ev) {
                        text.set(whole);
                    }
                }
                prop:disabled=move || talk.is_busy()
            ></textarea>
            <button
                type="button"
                class="ws-button ws-main"
                data-role="ai-send"
                on:click=move |_| send()
                prop:disabled=move || talk.is_busy() || text.with(|text| text.trim().is_empty())
            >
                "Odoslať"
            </button>
        </div>
    }
}

/// `localStorage` key of this browser's conversation (#1076).
const CONVERSATION_KEY: &str = "aiConversationId";
/// Nothing can be said while the server is asked to forget the conversation.
const CLEARED_WITHIN_MS: u32 = 10_000;

thread_local! {
    /// The id used when the browser cannot store one (private mode, blocked
    /// site data): one conversation per page load.
    static PAGE_CONVERSATION: ConversationId = uuid::Uuid::new_v4().into();
}

/// This browser's own conversation (#1076). Kept in `localStorage`, so a reload
/// keeps the history; storage access never throws (`state::session`).
fn conversation_id() -> ConversationId {
    use crate::state::session::{get_persistent, set_persistent};
    let stored = get_persistent(CONVERSATION_KEY);
    stored
        .as_deref()
        .and_then(ConversationId::parse)
        .unwrap_or_else(|| {
            let id = PAGE_CONVERSATION.with(Clone::clone);
            set_persistent(CONVERSATION_KEY, id.as_str());
            id
        })
}

fn this_conversation() -> WhichConversation {
    WhichConversation {
        conversation_id: conversation_id(),
    }
}

fn scroll_to_the_end() {
    // After the page has drawn what was added.
    gloo_timers::callback::Timeout::new(10, || {
        let document = crate::utils::window::document();
        if let Ok(Some(list)) = document.query_selector("[data-role='ai-messages']") {
            let list: &web_sys::HtmlElement = list.unchecked_ref();
            list.set_scroll_top(list.scroll_height());
        }
    })
    .forget();
}
