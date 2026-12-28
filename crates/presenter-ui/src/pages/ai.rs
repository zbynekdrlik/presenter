use leptos::prelude::*;
use wasm_bindgen::JsCast;

use crate::api::call::{call, stream};
use crate::api::ApiError;
use crate::state::AppContext;
use presenter_api::assistant::{
    AiSettingsChange, ChangeAiSettings, ClearConversation, ConversationId, Message, ReadAiSettings,
    ReadAiStatus, ReadConversation, Said, Say, Speaker, Step, WhichConversation,
};

/// A tool progress entry shown during AI processing.
#[derive(Clone)]
struct ToolProgress {
    tool: String,
    status: ToolProgressStatus,
}

#[derive(Clone)]
enum ToolProgressStatus {
    Running,
    Done(String),
}

#[component]
pub fn AiPage() -> impl IntoView {
    let ctx = use_ctx!(AppContext);

    let messages: RwSignal<Vec<Message>> = RwSignal::new(Vec::new());
    let input_text: RwSignal<String> = RwSignal::new(String::new());
    let loading: RwSignal<bool> = RwSignal::new(false);
    let error: RwSignal<Option<String>> = RwSignal::new(None);
    let connected: RwSignal<bool> = RwSignal::new(false);
    let tool_progress: RwSignal<Vec<ToolProgress>> = RwSignal::new(Vec::new());
    // How many times the conversation was cleared.
    let clears: RwSignal<u32> = RwSignal::new(0);

    // Settings signals
    let settings_open: RwSignal<bool> = RwSignal::new(false);
    let api_url: RwSignal<String> = RwSignal::new(String::new());
    let api_key: RwSignal<String> = RwSignal::new(String::new());
    let model: RwSignal<String> = RwSignal::new(String::new());
    let api_key_set: RwSignal<bool> = RwSignal::new(false);

    // Load settings, status, and conversation on mount
    {
        leptos::task::spawn_local(async move {
            if let Ok(s) = call(ReadAiSettings, (), ()).await {
                api_url.set(s.api_url);
                model.set(s.model);
                api_key_set.set(s.api_key_set);
            }
            connected.set(ai_answers().await);
            // Restore conversation from server
            if let Ok(conversation) = call(ReadConversation, (), this_conversation()).await {
                if !conversation.messages.is_empty() {
                    messages.set(conversation.messages);
                    scroll_chat_to_bottom();
                }
            }
        });
    }

    // Send message via SSE streaming
    let send_message = move || {
        let text = input_text.get_untracked();
        if text.trim().is_empty() || loading.get_untracked() {
            return;
        }

        input_text.set(String::new());
        error.set(None);
        loading.set(true);
        tool_progress.set(Vec::new());

        // Add user message to display
        messages.update(|msgs| {
            msgs.push(Message {
                role: Speaker::User,
                content: text.clone(),
                actions: Vec::new(),
            });
        });

        let clears_before = clears.get_untracked();
        let cleared = move || clears.get_untracked() != clears_before;
        leptos::task::spawn_local(async move {
            let answered = say(text, messages, tool_progress, error, connected, cleared).await;
            if let (Err(err), false) = (answered, cleared()) {
                error.set(Some(format!("AI neodpovedala: {err}")));
            }
            loading.set(false);
            tool_progress.set(Vec::new());
            scroll_chat_to_bottom();
        });

        scroll_chat_to_bottom();
    };

    let on_send_click = {
        let send = send_message;
        move |_| send()
    };

    let on_keydown = {
        let send = send_message;
        move |ev: web_sys::KeyboardEvent| {
            if ev.key() == "Enter" && !ev.shift_key() {
                ev.prevent_default();
                send();
            }
        }
    };

    // Paste handler: convert <b>/<strong> from HTML clipboard to ## markers
    let on_paste = move |ev: web_sys::Event| {
        let Ok(clip_ev) = ev.dyn_into::<web_sys::ClipboardEvent>() else {
            return;
        };
        let Some(dt) = clip_ev.clipboard_data() else {
            return;
        };
        let html = dt.get_data("text/html").unwrap_or_default();
        if html.is_empty() {
            return; // No HTML — let default plain-text paste happen
        }
        clip_ev.prevent_default();

        // Parse HTML: convert <b>/<strong> contents to ##...## markers
        let converted = convert_html_bold_to_markers(&html);

        // Insert at cursor position (or replace selection)
        let target = clip_ev
            .target()
            .and_then(|t| t.dyn_into::<web_sys::HtmlTextAreaElement>().ok());
        if let Some(ta) = target {
            let start = ta.selection_start().ok().flatten().unwrap_or(0) as usize;
            let end = ta.selection_end().ok().flatten().unwrap_or(0) as usize;
            let current = input_text.get_untracked();
            let mut new_val = String::with_capacity(current.len() + converted.len());
            new_val.push_str(&current[..start.min(current.len())]);
            new_val.push_str(&converted);
            new_val.push_str(&current[end.min(current.len())..]);
            input_text.set(new_val);
        } else {
            input_text.set(converted);
        }
    };

    let on_clear = move |_| {
        clears.update(|times| *times += 1);
        messages.set(Vec::new());
        tool_progress.set(Vec::new());
        error.set(None);
        leptos::task::spawn_local(async move {
            let _ = call(ClearConversation, (), this_conversation()).await;
        });
    };

    let on_check_status = move |_| {
        leptos::task::spawn_local(async move { connected.set(ai_answers().await) });
    };

    let on_save_settings = move |_| {
        let url = api_url.get_untracked();
        let key = api_key.get_untracked();
        let mdl = model.get_untracked();
        let toast = ctx.toast_message;
        let toast_variant = ctx.toast_variant;

        leptos::task::spawn_local(async move {
            let change = AiSettingsChange {
                api_url: Some(url),
                api_key: if key.is_empty() { None } else { Some(key) },
                model: Some(mdl),
                system_prompt_extra: None,
            };
            match call(ChangeAiSettings, (), change).await {
                Ok(()) => {
                    toast_variant.set("success".to_string());
                    toast.set(Some("Nastavenie AI uložené".to_string()));
                    // Reflect a saved apiUrl/model change in the connection
                    // dot immediately, without waiting for the next poll.
                    connected.set(ai_answers().await);
                }
                Err(e) => {
                    toast_variant.set("error".to_string());
                    toast.set(Some(format!("Uloženie zlyhalo: {e}")));
                }
            }
        });
    };

    let toggle_settings = move |_| {
        settings_open.update(|v| *v = !*v);
    };

    view! {
        <div class="ai-chat" data-role="ai-chat">
            <div class="ai-chat__header">
                <div class="ai-chat__header-left">
                    <h2 class="ai-chat__title">"AI asistent"</h2>
                    <span
                        class="ai-chat__status"
                        data-connected=move || if connected.get() { "true" } else { "false" }
                        on:click=on_check_status
                        title="Kliknutím overíš pripojenie"
                    ></span>
                </div>
                <div class="ai-chat__header-right">
                    <button
                        type="button"
                        class="ai-chat__btn ai-chat__btn--settings"
                        data-role="ai-settings-toggle"
                        on:click=toggle_settings
                        title="Nastavenie"
                        aria-label="Nastavenie"
                    >
                        {"\u{2699}"}
                    </button>
                    <button
                        type="button"
                        class="ai-chat__btn ai-chat__btn--clear"
                        data-role="ai-clear"
                        on:click=on_clear
                        title="Vymazať rozhovor"
                    >
                        "Vymazať"
                    </button>
                </div>
            </div>

            // Settings panel (collapsible)
            <div
                class="ai-chat__settings"
                data-role="ai-settings-panel"
                style=move || if settings_open.get() { "display: block" } else { "display: none" }
            >
                // #677: a real <form> ancestor is required so the API Key
                // password field passes Chrome's form-containment heuristic
                // (fixes the "Password field is not contained in a form"
                // console hint + restores password-manager/screen-reader
                // semantics). Settings are still saved exclusively via the
                // "Save Settings" button's on:click (type="button", never
                // type="submit") — `on:submit` here only cancels the ONE new
                // native path a bare <form> would introduce (Enter key ->
                // implicit submit -> full-page GET reload of the SPA), so
                // behavior is unchanged from before this <form> existed.
                <form
                    class="ai-chat__settings-form"
                    data-role="ai-settings-form"
                    autocomplete="off"
                    on:submit=move |ev| ev.prevent_default()
                >
                    <div class="ai-chat__settings-field">
                        <label>"Adresa API"</label>
                        <input
                            type="text"
                            data-role="ai-api-url"
                            autocomplete="off"
                            placeholder="https://openrouter.ai/api/v1"
                            prop:value=move || api_url.get()
                            on:input=move |ev| api_url.set(event_target_value(&ev))
                        />
                    </div>
                    <div class="ai-chat__settings-field">
                        <label>"Kľúč API"</label>
                        <input
                            type="password"
                            data-role="ai-api-key"
                            autocomplete="off"
                            placeholder=move || if api_key_set.get() { "••••••••" } else { "nepovinné" }
                            prop:value=move || api_key.get()
                            on:input=move |ev| api_key.set(event_target_value(&ev))
                        />
                    </div>
                    <div class="ai-chat__settings-field">
                        <label>"Model"</label>
                        <input
                            type="text"
                            data-role="ai-model"
                            autocomplete="off"
                            placeholder="google/gemini-3.8-flash"
                            prop:value=move || model.get()
                            on:input=move |ev| model.set(event_target_value(&ev))
                        />
                    </div>
                    <button
                        type="button"
                        class="ai-chat__btn ai-chat__btn--save"
                        data-role="ai-save-settings"
                        on:click=on_save_settings
                    >
                        "Uložiť nastavenie"
                    </button>
                </form>
            </div>

            // Chat messages area
            <div class="ai-chat__messages" data-role="ai-messages">
                {move || {
                    let msgs = messages.get();
                    if msgs.is_empty() {
                        view! {
                            <div class="ai-chat__empty">
                                <p>"Vlož sem text od pastora a AI z neho sama pripraví prezentácie."</p>
                                <p class="ai-chat__empty-hint">"Rozumie odkazom na Bibliu (napr. \u{017D}id 4:13 SEB), nadpisom (Názov:) aj obyčajnému textu."</p>
                            </div>
                        }.into_any()
                    } else {
                        view! {
                            <div class="ai-chat__message-list">
                                {msgs.iter().map(|msg| {
                                    let role = msg.role.word();
                                    let content = msg.content.clone();
                                    let actions = msg.actions.clone();
                                    view! {
                                        <div class={format!("ai-chat__message ai-chat__message--{role}")} data-role="ai-message" data-message-role=role>
                                            <div class="ai-chat__message-content">
                                                {content}
                                            </div>
                                            {if !actions.is_empty() {
                                                view! {
                                                    <div class="ai-chat__actions">
                                                        {actions.iter().map(|a| {
                                                            let tool = a.tool.clone();
                                                            let preview = a.result_preview.clone();
                                                            let preview_title = preview.clone();
                                                            view! {
                                                                <span class="ai-chat__action-badge" title=preview_title>
                                                                    {tool} ": " {preview}
                                                                </span>
                                                            }
                                                        }).collect_view()}
                                                    </div>
                                                }.into_any()
                                            } else {
                                                view! { <span></span> }.into_any()
                                            }}
                                        </div>
                                    }
                                }).collect_view()}
                            </div>
                        }.into_any()
                    }
                }}

                // Loading indicator with tool progress
                {move || loading.get().then(|| {
                    let progress = tool_progress.get();
                    view! {
                        <div class="ai-chat__loading" data-role="ai-loading">
                            <span class="ai-chat__loading-dots">"..."</span>
                            " AI pracuje"
                            {if !progress.is_empty() {
                                view! {
                                    <div class="ai-chat__tool-progress">
                                        {progress.iter().map(|tp| {
                                            let icon = match &tp.status {
                                                ToolProgressStatus::Running => "~",
                                                ToolProgressStatus::Done(_) => "+",
                                            };
                                            let detail = match &tp.status {
                                                ToolProgressStatus::Running => "...".to_string(),
                                                ToolProgressStatus::Done(preview) => preview.clone(),
                                            };
                                            let tool = tp.tool.clone();
                                            view! {
                                                <div class="ai-chat__tool-progress-item">
                                                    <span class="ai-chat__tool-progress-icon">{icon}</span>
                                                    " "
                                                    <span class="ai-chat__tool-progress-name">{tool}</span>
                                                    ": "
                                                    <span class="ai-chat__tool-progress-detail">{detail}</span>
                                                </div>
                                            }
                                        }).collect_view()}
                                    </div>
                                }.into_any()
                            } else {
                                view! { <span></span> }.into_any()
                            }}
                        </div>
                    }
                })}
            </div>

            // Error display
            {move || error.get().map(|e| view! {
                <div class="ai-chat__error" data-role="ai-error">{e}</div>
            })}

            // Input area
            <div class="ai-chat__input-area">
                <textarea
                    class="ai-chat__textarea"
                    data-role="ai-input"
                    placeholder="Napíš správu alebo vlož text od pastora…"
                    rows="3"
                    prop:value=move || input_text.get()
                    on:input=move |ev| input_text.set(event_target_value(&ev))
                    on:keydown=on_keydown
                    on:paste=on_paste
                    prop:disabled=move || loading.get()
                ></textarea>
                <button
                    type="button"
                    class="ai-chat__send"
                    data-role="ai-send"
                    on:click=on_send_click
                    prop:disabled=move || loading.get() || input_text.get().trim().is_empty()
                >
                    "Odoslať"
                </button>
            </div>
        </div>
    }
}

/// Does the AI answer? One that cannot be asked does not.
async fn ai_answers() -> bool {
    let status = call(ReadAiStatus, (), ()).await;
    status.is_ok_and(|status| status.connected)
}

/// `localStorage` key of this browser's conversation (#1076).
const CONVERSATION_KEY: &str = "aiConversationId";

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

/// Sends `message` and shows what the assistant does and answers, as it comes.
/// After the conversation was `cleared` nothing of it is shown any more: the
/// server drops that turn too.
async fn say(
    message: String,
    messages: RwSignal<Vec<Message>>,
    tool_progress: RwSignal<Vec<ToolProgress>>,
    error: RwSignal<Option<String>>,
    connected: RwSignal<bool>,
    cleared: impl Fn() -> bool,
) -> Result<(), ApiError> {
    let said = Said {
        message,
        conversation_id: conversation_id(),
    };
    let mut incoming = Steps::default();
    let show = |step| match step {
        Step::ToolStart { tool } => {
            tool_progress.update(|items| {
                items.push(ToolProgress {
                    tool,
                    status: ToolProgressStatus::Running,
                });
            });
            scroll_chat_to_bottom();
        }
        Step::ToolDone { tool, preview } => tool_progress.update(|items| {
            if let Some(item) = items.iter_mut().rev().find(|i| i.tool == tool) {
                item.status = ToolProgressStatus::Done(preview);
            }
        }),
        Step::Response { response, actions } => {
            messages.update(|messages| {
                messages.push(Message {
                    role: Speaker::Assistant,
                    content: response,
                    actions,
                });
            });
            scroll_chat_to_bottom();
        }
        Step::Error { message } => {
            error.set(Some(format!("Chyba AI: {message}")));
            // The AI may have gone away in the middle: the dot says so at once.
            leptos::task::spawn_local(async move { connected.set(ai_answers().await) });
        }
    };
    stream(Say, (), said, |piece| {
        let steps = incoming.take(piece).into_iter();
        steps.filter(|_| !cleared()).for_each(&show);
    })
    .await
}

/// Cuts what comes from the server into its [`Step`]s.
#[derive(Default)]
struct Steps {
    /// Bytes, not text: a piece may end in the middle of a letter.
    waiting: Vec<u8>,
}

impl Steps {
    fn take(&mut self, piece: &[u8]) -> Vec<Step> {
        const END: &[u8] = b"\n\n";
        self.waiting.extend_from_slice(piece);
        let mut steps = Vec::new();
        while let Some(end) = self.waiting.windows(END.len()).position(|two| two == END) {
            let event: Vec<u8> = self.waiting.drain(..end + END.len()).collect();
            steps.extend(step_of(&String::from_utf8_lossy(&event)));
        }
        steps
    }
}

/// The names of the events say the same as the steps and are not read; an event
/// without data (a keep-alive) is no step.
fn step_of(event: &str) -> Option<Step> {
    let data = event.lines().filter_map(|line| line.strip_prefix("data: "));
    serde_json::from_str(&data.collect::<String>()).ok()
}
fn scroll_chat_to_bottom() {
    // Defer to next frame so DOM is updated
    gloo_timers::callback::Timeout::new(10, || {
        if let Ok(Some(el)) =
            crate::utils::window::document().query_selector("[data-role='ai-messages']")
        {
            let html_el: &web_sys::HtmlElement = el.unchecked_ref();
            html_el.set_scroll_top(html_el.scroll_height());
        }
    })
    .forget();
}

/// Convert HTML bold/strong tags to `##...##` markers, strip all other HTML,
/// and normalise whitespace so the result reads like clean plain text.
///
/// Uses a temporary DOM element to parse HTML correctly (handles Gmail's
/// nested spans, style attributes, etc.).
fn convert_html_bold_to_markers(html: &str) -> String {
    let doc = crate::utils::window::document();
    let container = doc.create_element("div").expect("create_element");
    container.set_inner_html(html);

    let mut output = String::new();
    walk_node(&container, &mut output, false);

    // Collapse whitespace per line, remove excessive blank lines
    let mut result = String::new();
    let mut prev_blank = false;
    for line in output.lines() {
        let trimmed = line.split_whitespace().collect::<Vec<_>>().join(" ");
        if trimmed.is_empty() {
            if !prev_blank && !result.is_empty() {
                result.push('\n');
            }
            prev_blank = true;
        } else {
            if prev_blank && !result.is_empty() {
                result.push('\n');
            }
            result.push_str(&trimmed);
            result.push('\n');
            prev_blank = false;
        }
    }
    result.trim().to_string()
}

/// Recursively walk DOM nodes, wrapping bold content in ## markers.
fn walk_node(node: &web_sys::Node, output: &mut String, in_bold: bool) {
    use web_sys::Node;
    let node_type = node.node_type();

    if node_type == Node::TEXT_NODE {
        if let Some(text) = node.text_content() {
            output.push_str(&text);
        }
        return;
    }

    if node_type != Node::ELEMENT_NODE {
        return;
    }

    let el: &web_sys::Element = node.unchecked_ref();
    let tag = el.tag_name().to_uppercase();

    // Detect bold: <b>, <strong>, or font-weight bold/700+ via style
    let is_bold_tag = tag == "B" || tag == "STRONG";
    let is_bold_style = el
        .get_attribute("style")
        .map(|s| {
            let s = s.to_lowercase();
            s.contains("font-weight")
                && (s.contains("bold")
                    || s.contains("700")
                    || s.contains("800")
                    || s.contains("900"))
        })
        .unwrap_or(false);
    let this_bold = is_bold_tag || is_bold_style;
    let child_bold = in_bold || this_bold;

    let is_block = matches!(
        tag.as_str(),
        "P" | "DIV" | "BR" | "LI" | "TR" | "H1" | "H2" | "H3" | "H4" | "H5" | "H6" | "BLOCKQUOTE"
    );

    if is_block && !output.is_empty() && !output.ends_with('\n') {
        output.push('\n');
    }

    // Only emit ## at the outermost bold boundary (avoid nested ##)
    let emit_markers = this_bold && !in_bold;
    if emit_markers {
        output.push_str("##");
    }

    let children = node.child_nodes();
    for i in 0..children.length() {
        if let Some(child) = children.item(i) {
            walk_node(&child, output, child_bold);
        }
    }

    if emit_markers {
        output.push_str("##");
    }
    if is_block && !output.ends_with('\n') {
        output.push('\n');
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_cut_in_the_middle_of_a_letter_is_read_whole() {
        let sent = "event: progress\ndata: {\"type\":\"toolStart\",\"tool\":\"find_song\"}\n\n\
                    :\n\nevent: done\ndata: {\"type\":\"response\",\"response\":\"Žalm je hotový.\",\"actions\":[]}\n\n";
        let (before, after) = sent.as_bytes().split_at(sent.find('Ž').unwrap() + 1);
        let mut steps = Steps::default();
        let tool = "find_song".to_string();
        assert_eq!(steps.take(before), [Step::ToolStart { tool }]);
        let response = "Žalm je hotový.".to_string();
        let actions = Vec::new();
        assert_eq!(steps.take(after), [Step::Response { response, actions }]);
        assert!(steps.waiting.is_empty());
    }
}
