use super::client::ClientIp;
use super::contract::Call;
use super::AppError;
use crate::ai::AI_SETTINGS;
use crate::state::AppState;
use axum::extract::State;
use axum::response::sse::{Event, Sse};
use axum::response::IntoResponse;
use presenter_ai::{told, Health};
use presenter_api::assistant::{
    self, AiStatus, ChangeAiSettings, ClearConversation, Message, ReadAiSettings, ReadAiStatus,
    ReadConversation, Say, Speaker, Step, ToolAction,
};
use presenter_persistence::SettingsAuditSource;
use std::convert::Infallible;
use std::time::{Duration, SystemTime};
use tracing::{error, info_span, instrument, warn, Instrument};

/// The conversation of the deploy workflows' own check of the AI, and the
/// purpose its price is kept under.
const DEPLOY_CHECK_CONVERSATION: &str = "deploy-ai-check";
const DEPLOY_CHECK: &str = "deploy_check";

/// Pure decision function: given when the AI conversation was last touched
/// and "now", should it be cleared before appending the new message?
/// Extracted so a test can inject both timestamps directly (#665 AC6)
/// without needing a real clock or a live handler.
pub(super) fn should_idle_clear(
    last_activity: Option<SystemTime>,
    now: SystemTime,
    idle_window: Duration,
) -> bool {
    match last_activity {
        // Never used yet (fresh conversation) — nothing to clear.
        None => false,
        Some(last) => now.duration_since(last).unwrap_or(Duration::ZERO) > idle_window,
    }
}

/// SSE streaming chat endpoint. Sends progress events as tools execute,
/// then a final response event with the assistant's reply.
#[instrument(skip_all)]
pub(super) async fn chat(
    State(state): State<AppState>,
    Call { ask: said, .. }: Call<Say>,
) -> Result<impl IntoResponse, AppError> {
    let (message, id) = (said.message, said.conversation_id);
    if message.trim().is_empty() {
        return Err(AppError::bad_request_message("message cannot be empty"));
    }

    let extra = state.ai_service().stored().await?.system_prompt_extra;
    let mut ai = state.ai().await?;
    if id.as_str() == DEPLOY_CHECK_CONVERSATION {
        ai = ai.only_for(DEPLOY_CHECK);
    }

    let conversation = state.ai_conversations().get_or_create(&id).await;
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<Step>();

    // Spawn the agent loop in a background task. The span puts the
    // conversation id's prefix on every agent log line (#1076).
    let span = info_span!("ai_chat", conversation = id.prefix());
    let state_clone = state.clone();
    let agent_handle = tokio::spawn(
        async move {
            // #1076: one turn at a time per conversation — a second turn
            // waits here, so no turn's messages are lost. #665: a conversation
            // idle past the window is cleared first.
            let window = state_clone.ai_config().idle_clear;
            let (turn, mut messages) = conversation
                .begin_turn(|last| should_idle_clear(last, SystemTime::now(), window))
                .await;
            let result = crate::ai::agent::run_agent(
                &message,
                &mut messages,
                &state_clone,
                &ai,
                extra.as_deref(),
                Some(tx),
            )
            .await;
            turn.finish(messages).await;
            result
        }
        .instrument(span),
    );

    // Build SSE stream from the progress channel
    let stream = async_stream::stream! {
        // Yield progress events as they arrive
        while let Some(event) = rx.recv().await {
            yield Ok::<_, Infallible>(event_of("progress", &event));
        }

        // Agent is done — get the final result
        match agent_handle.await {
            // `_turn_metadata` (#662 defect 6) and `_usage` (#687):
            // per-LLM-call diagnostic metadata (finish_reason,
            // reasoning_content_len) and summed token usage — not needed
            // by the live SSE chat endpoint today; `ai_eval`'s driver is
            // the current consumer (crates/presenter-server/src/bin/ai_eval/drive.rs).
            // The JSON sent to the browser below is unaffected either way.
            Ok(Ok((response, actions, _turn_metadata, _usage))) => {
                yield Ok(event_of("done", &Step::Response { response, actions }));
            }
            Ok(Err(e)) => {
                error!(error = %format!("{e:#}"), "AI chat request failed");
                let message = told::to_operator(&e);
                yield Ok(event_of("error", &Step::Error { message }));
            }
            Err(e) => {
                error!(error = %e, "AI chat request task panicked or was cancelled");
                yield Ok(event_of("error", &Step::Error { message: e.to_string() }));
            }
        }
    };

    Ok(Sse::new(stream))
}

fn event_of(name: &str, step: &Step) -> Event {
    let json = serde_json::to_string(step).unwrap_or_default();
    Event::default().event(name).data(json)
}

// ── Conversation history ──

/// Return the current conversation as display-ready messages.
/// Filters out internal tool messages, only returns user + assistant.
#[instrument(skip_all)]
pub(super) async fn get_conversation(
    State(state): State<AppState>,
    call: Call<ReadConversation>,
) -> Result<assistant::Conversation, AppError> {
    let id = call.ask.conversation_id;
    // A conversation the server does not have (new browser, evicted, cleared)
    // reads as empty. The committed messages never wait for a running turn.
    let messages = match state.ai_conversations().get(&id).await {
        Some(conversation) => conversation.messages().await,
        None => Vec::new(),
    };
    let mut display_messages = Vec::new();

    // Walk through messages, collecting tool actions for assistant messages
    let mut pending_actions: Vec<ToolAction> = Vec::new();

    for msg in &messages {
        match msg.role.as_str() {
            "user" => {
                display_messages.push(Message {
                    role: Speaker::User,
                    content: msg.content.clone().unwrap_or_default(),
                    actions: Vec::new(),
                });
            }
            "assistant" => {
                // If this assistant message has tool_calls, collect action names
                // and wait for the next text-only assistant message
                if msg.tool_calls.is_some() {
                    // Tool call message — actions will be filled from subsequent tool results
                    continue;
                }
                // Text response from assistant — include accumulated actions
                display_messages.push(Message {
                    role: Speaker::Assistant,
                    content: msg.content.clone().unwrap_or_default(),
                    actions: std::mem::take(&mut pending_actions),
                });
            }
            "tool" => {
                // Accumulate tool results as actions for the next assistant text.
                // Prefer the persisted preview field (populated in agent.rs at tool
                // execution time). Fall back to extracting from content for legacy
                // messages that were stored before the preview field existed.
                if let Some(ref name) = msg.name {
                    let preview = msg.preview.clone().unwrap_or_else(|| {
                        // Legacy fallback: best-effort extraction from tool result JSON.
                        let Some(content) = msg.content.as_deref() else {
                            return "done".to_string();
                        };
                        let Ok(json) = serde_json::from_str::<serde_json::Value>(content) else {
                            return "done".to_string();
                        };
                        if let Some(err) = json.get("error").and_then(|v| v.as_str()) {
                            return format!("Error: {err}");
                        }
                        if let Some(arr) = json.as_array() {
                            return format!("{} results", arr.len());
                        }
                        "done".to_string()
                    });
                    let result = msg.content.as_deref().unwrap_or_default();
                    pending_actions.push(ToolAction {
                        tool: name.clone(),
                        result_preview: preview,
                        failed: crate::ai::tools::has_failed(result),
                    });
                }
            }
            _ => {}
        }
    }

    Ok(assistant::Conversation {
        messages: display_messages,
    })
}

#[instrument(skip_all)]
pub(super) async fn get_settings(
    State(state): State<AppState>,
    _: Call<ReadAiSettings>,
) -> Result<assistant::AiSettings, AppError> {
    let settings = state.ai_service().stored().await?;
    Ok(assistant::AiSettings {
        api_url: settings.api_url,
        api_key_set: settings.api_key.as_ref().is_some_and(|k| !k.is_empty()),
        model: settings.model,
        system_prompt_extra: settings.system_prompt_extra,
    })
}

#[instrument(skip_all)]
pub(super) async fn update_settings(
    State(state): State<AppState>,
    ClientIp(actor): ClientIp,
    Call { ask, .. }: Call<ChangeAiSettings>,
) -> Result<(), AppError> {
    let mut settings = state.ai_service().stored().await?;

    if let Some(url) = ask.api_url {
        settings.api_url = url;
    }
    if let Some(key) = ask.api_key {
        settings.api_key = if key.is_empty() { None } else { Some(key) };
    }
    if let Some(model) = ask.model {
        settings.model = model;
    }
    if ask.system_prompt_extra.is_some() {
        settings.system_prompt_extra = ask.system_prompt_extra;
    }

    let by = SettingsAuditSource::HttpSetter;
    state
        .repository()
        // The chat reads the stored settings each time.
        .change_setting(&AI_SETTINGS, &settings, by, &actor, || ())
        .await?;
    Ok(())
}

#[instrument(skip_all)]
pub(super) async fn clear_conversation(
    State(state): State<AppState>,
    call: Call<ClearConversation>,
) -> Result<(), AppError> {
    let id = call.ask.conversation_id;
    state.ai_conversations().clear(&id).await;
    Ok(())
}

#[instrument(skip_all)]
pub(super) async fn check_status(
    State(state): State<AppState>,
    _: Call<ReadAiStatus>,
) -> Result<AiStatus, AppError> {
    let status = state.ai().await?.status().await;
    Ok(AiStatus {
        connected: status.connected,
        error: status.error,
        last_call_failed: status.last_call_failed,
        model_valid: status.model_valid,
    })
}

/// The AI in `/healthz` (#760). A server started only to try the migrations
/// asks nobody outside (#771).
pub(super) async fn health(state: &AppState) -> Health {
    if state.startup_mode().is_validate() {
        return Health::unknown();
    }
    let looking = state.clone();
    let look = || async move {
        match looking.ai().await {
            Ok(ai) => Some(ai.health().await),
            Err(err) => {
                warn!(?err, "/healthz AI status refresh failed");
                None
            }
        }
    };
    state.ai_service().health.read(look).await
}
