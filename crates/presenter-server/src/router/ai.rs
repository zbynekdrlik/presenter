use super::integrations::extract_actor;
use super::AppError;
use crate::ai::agent::ProgressEvent;
use crate::ai::conversations::{Conversation, ConversationId};
use crate::ai::{AiAgentError, AiSettings, ChatMessage, ToolAction, AI_SETTINGS_KEY};
use crate::state::AppState;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::sse::{Event, Sse};
use axum::response::IntoResponse;
use axum::Json;
use presenter_persistence::SettingsAuditSource;
use serde::{Deserialize, Serialize};
use std::convert::Infallible;
use std::time::{Duration, SystemTime};
use tracing::{error, info, info_span, instrument, warn, Instrument};

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ChatRequest {
    pub message: String,
    /// The browser's own conversation (#1076); required.
    #[serde(default)]
    pub conversation_id: Option<String>,
}

/// The conversation a `/ai/conversation` read or a `/ai/clear` names (#1076).
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ConversationRef {
    #[serde(default)]
    pub conversation_id: Option<String>,
}

/// The request's conversation id, or 422: there is no shared conversation to
/// fall back to (#1076 — a shared one let two people steer each other's
/// presentations).
fn required_conversation_id(raw: Option<&str>) -> Result<ConversationId, AppError> {
    raw.and_then(ConversationId::parse).ok_or_else(|| {
        AppError::unprocessable(
            "conversationId is required: 8-64 characters of A-Z, a-z, 0-9, '-' or '_'",
        )
    })
}

/// Idle window after which a conversation is auto-cleared on its next
/// `chat()` call, when `PRESENTER_AI_IDLE_CLEAR_MINUTES` is unset. A
/// conversation left untouched between services shouldn't silently keep
/// growing toward its next question (#665; per conversation since #1076).
pub(super) const DEFAULT_IDLE_CLEAR_MINUTES: u64 = 30;

/// Pure parser for the idle-clear-window env var — takes the raw value
/// directly rather than reading `std::env` itself, so it is unit-testable
/// without mutating process-global state (which would race against every
/// OTHER test in this binary reading the same key; #665 review finding,
/// same rationale as `context_budget::parse_context_budget_bytes`).
pub(super) fn parse_idle_clear_minutes(raw: Option<&str>) -> u64 {
    raw.and_then(|v| v.parse::<u64>().ok())
        .filter(|&n| n > 0)
        .unwrap_or(DEFAULT_IDLE_CLEAR_MINUTES)
}

/// Read the configured idle-clear window: env override, else the
/// conservative default. `saturating_mul` avoids an overflow panic (debug)
/// or silent wraparound (release) if an operator sets an absurdly large
/// minute count.
pub(super) fn idle_clear_window() -> Duration {
    let minutes = parse_idle_clear_minutes(
        std::env::var("PRESENTER_AI_IDLE_CLEAR_MINUTES")
            .ok()
            .as_deref(),
    );
    Duration::from_secs(minutes.saturating_mul(60))
}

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

/// Translate a `run_agent` failure into the message shown to the operator.
/// `AiAgentError::ContextBudgetExceeded` already carries a friendly message
/// (see its `#[error(...)]`); every other failure is forwarded via its
/// normal `Display` as before. This is the ONE place that used to leak the
/// provider's raw "prompt is too long" text straight to the browser — the
/// typed-error downcast (same pattern as `.claude/rules/repository-error-pattern.md`)
/// ensures that specific case now shows the friendly wording instead (#665).
pub(super) fn friendly_ai_error_message(e: &anyhow::Error) -> String {
    match e.downcast_ref::<AiAgentError>() {
        Some(agent_err) => agent_err.to_string(),
        None => e.to_string(),
    }
}

/// SSE streaming chat endpoint. Sends progress events as tools execute,
/// then a final response event with the assistant's reply.
#[instrument(skip_all)]
pub(super) async fn chat(
    State(state): State<AppState>,
    Json(payload): Json<ChatRequest>,
) -> Result<impl IntoResponse, AppError> {
    if payload.message.trim().is_empty() {
        return Err(AppError::bad_request_message("message cannot be empty"));
    }

    let id = required_conversation_id(payload.conversation_id.as_deref())?;

    // The agent loop needs the EFFECTIVE (env-overridden) settings (#761).
    let settings = resolve_effective_settings(&state).await?;

    let conversation = state.ai_conversations().get_or_create(&id).await;
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<ProgressEvent>();

    // Spawn the agent loop in a background task. The span puts the
    // conversation id's prefix on every agent log line (#1076).
    let span = info_span!("ai_chat", conversation = id.prefix());
    let state_clone = state.clone();
    let message = payload.message.clone();
    let agent_handle = tokio::spawn(
        async move {
            // #1076: one turn at a time per conversation — a second turn
            // waits here, so no turn's messages are lost.
            let _turn = conversation.turn.lock().await;
            let mut messages = begin_turn(&conversation).await;
            let result = crate::ai::agent::run_agent(
                &message,
                &mut messages,
                &state_clone,
                &settings,
                Some(tx),
            )
            .await;
            *conversation.messages.write().await = messages;
            // Re-stamp activity now that the turn actually finished — a long
            // turn followed by a pause must not be treated as idle from the
            // moment it STARTED (#665 review finding).
            *conversation.last_activity.write().await = Some(SystemTime::now());
            result
        }
        .instrument(span),
    );

    // Build SSE stream from the progress channel
    let stream = async_stream::stream! {
        // Yield progress events as they arrive
        while let Some(event) = rx.recv().await {
            let json = serde_json::to_string(&event).unwrap_or_default();
            yield Ok::<_, Infallible>(Event::default().event("progress").data(json));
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
                let done = serde_json::json!({
                    "type": "response",
                    "response": response,
                    "actions": actions,
                });
                yield Ok(Event::default().event("done").data(done.to_string()));
            }
            Ok(Err(e)) => {
                // #665: translate through friendly_ai_error_message so a
                // context-budget refusal shows its friendly wording instead
                // of a raw provider/internal error string, and log the real
                // error server-side — before this fix an AI failure reached
                // only the browser's SSE stream with nothing in journalctl,
                // which is why the 2026-08-09 outage was undiagnosable.
                error!(error = %e, "AI chat request failed");
                let message = friendly_ai_error_message(&e);
                let err = serde_json::json!({"type": "error", "message": message});
                yield Ok(Event::default().event("error").data(err.to_string()));
            }
            Err(e) => {
                error!(error = %e, "AI chat request task panicked or was cancelled");
                let err = serde_json::json!({"type": "error", "message": e.to_string()});
                yield Ok(Event::default().event("error").data(err.to_string()));
            }
        }
    };

    Ok(Sse::new(stream))
}

/// Start a turn of `conversation` (the caller holds its `turn` lock): clear
/// it when it has gone idle (#665), stamp the activity, and return the
/// messages the agent works on. Only the turn holder writes the conversation,
/// so storing that copy back at the end of the turn loses nothing (#1076).
async fn begin_turn(conversation: &Conversation) -> Vec<ChatMessage> {
    let now = SystemTime::now();
    let mut last_activity = conversation.last_activity.write().await;
    let mut messages = conversation.messages.write().await;
    if should_idle_clear(*last_activity, now, idle_clear_window()) {
        info!(
            dropped = messages.len(),
            "AI conversation idle-cleared before the new turn"
        );
        messages.clear();
    }
    *last_activity = Some(now);
    messages.clone()
}

// ── Conversation history ──

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ConversationMessage {
    pub role: String,
    pub content: String,
    pub actions: Vec<ToolAction>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ConversationResponse {
    pub messages: Vec<ConversationMessage>,
}

/// Return the current conversation as display-ready messages.
/// Filters out internal tool messages, only returns user + assistant.
#[instrument(skip_all)]
pub(super) async fn get_conversation(
    State(state): State<AppState>,
    Query(query): Query<ConversationRef>,
) -> Result<Json<ConversationResponse>, AppError> {
    let id = required_conversation_id(query.conversation_id.as_deref())?;
    // A conversation the server does not have (new browser, evicted, cleared)
    // reads as empty. The committed messages never wait for a running turn.
    let messages = match state.ai_conversations().get(&id).await {
        Some(conversation) => conversation.messages.read().await.clone(),
        None => Vec::new(),
    };
    let mut display_messages = Vec::new();

    // Walk through messages, collecting tool actions for assistant messages
    let mut pending_actions: Vec<ToolAction> = Vec::new();

    for msg in &messages {
        match msg.role.as_str() {
            "user" => {
                display_messages.push(ConversationMessage {
                    role: "user".to_string(),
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
                display_messages.push(ConversationMessage {
                    role: "assistant".to_string(),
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
                    pending_actions.push(ToolAction {
                        tool: name.clone(),
                        result_preview: preview,
                    });
                }
            }
            _ => {}
        }
    }

    Ok(Json(ConversationResponse {
        messages: display_messages,
    }))
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct SettingsResponse {
    pub api_url: String,
    pub api_key_set: bool,
    pub model: String,
    pub system_prompt_extra: Option<String>,
}

#[instrument(skip_all)]
pub(super) async fn get_settings(
    State(state): State<AppState>,
) -> Result<Json<SettingsResponse>, AppError> {
    let settings = get_settings_internal(&state).await?;
    Ok(Json(SettingsResponse {
        api_url: settings.api_url,
        api_key_set: settings.api_key.as_ref().is_some_and(|k| !k.is_empty()),
        model: settings.model,
        system_prompt_extra: settings.system_prompt_extra,
    }))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct UpdateSettingsRequest {
    pub api_url: Option<String>,
    pub api_key: Option<String>,
    pub model: Option<String>,
    pub system_prompt_extra: Option<String>,
}

/// The generic `app_settings` table's actual name — used as the audit
/// trail's `setting_table` label (#661). ai-settings has no dedicated table
/// of its own (unlike ableset/osc/resolume/android/video-source), so this
/// names the REAL underlying table rather than a domain name that doesn't
/// exist in the schema.
const AI_SETTINGS_AUDIT_TABLE: &str = "app_settings";

/// Audit-safe JSON snapshot of `AiSettings` (#661) — `api_key` is NEVER
/// persisted verbatim into the `settings_audit` table. This project's
/// standing "never log token contents" discipline (see `ai::redact`) applies
/// equally to the AI provider API key: the
/// audit trail's whole point is a forensic "who changed what, when", not a
/// second place a credential could leak from. Only WHETHER a key is set is
/// preserved — the same signal `GET /ai/settings`'s `SettingsResponse`
/// already exposes as `api_key_set`, never the raw value.
fn redact_settings_for_audit(settings: &AiSettings) -> serde_json::Value {
    serde_json::json!({
        "apiUrl": settings.api_url,
        "apiKeySet": settings.api_key.as_ref().is_some_and(|k| !k.is_empty()),
        "model": settings.model,
        "systemPromptExtra": settings.system_prompt_extra,
    })
}

#[instrument(skip_all)]
pub(super) async fn update_settings(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(payload): Json<UpdateSettingsRequest>,
) -> Result<StatusCode, AppError> {
    let mut settings = get_settings_internal(&state).await?;
    let before_json = redact_settings_for_audit(&settings);

    if let Some(url) = payload.api_url {
        settings.api_url = url;
    }
    if let Some(key) = payload.api_key {
        settings.api_key = if key.is_empty() { None } else { Some(key) };
    }
    if let Some(model) = payload.model {
        settings.model = model;
    }
    if payload.system_prompt_extra.is_some() {
        settings.system_prompt_extra = payload.system_prompt_extra;
    }

    let json = serde_json::to_string(&settings).map_err(|e| anyhow::anyhow!(e))?;
    state
        .repository()
        .set_app_setting(AI_SETTINGS_KEY, &json)
        .await?;

    // #661: bring ai-settings under the same append-only audit trail every
    // OTHER settings family already has — before this, ai-settings was the
    // ONE family that could never produce a settings_audit row, which is
    // why the undiagnosed 2026-08-02 prod model-id edit left no forensic
    // trail of who/what made it.
    //
    // Deliberately NOT wrapped in the same transaction as the
    // `set_app_setting` write above (unlike the `*_on` variants
    // ableset/osc use) — `set_app_setting` is a generic single-statement
    // upsert with no transactional variant, and adding one purely for this
    // call is out of this ticket's scope (see the design comment). A best-
    // effort audit failure is therefore logged, not propagated: the
    // setting write itself already succeeded by this point, and returning
    // a 500 to the caller here would misleadingly suggest their change was
    // rejected when it was not.
    let actor = extract_actor(&headers);
    let after_json = redact_settings_for_audit(&settings);
    if let Err(err) = state
        .repository()
        .record_settings_audit(
            AI_SETTINGS_AUDIT_TABLE,
            AI_SETTINGS_KEY,
            SettingsAuditSource::HttpSetter,
            &actor,
            Some(before_json),
            after_json,
        )
        .await
    {
        warn!(
            ?err,
            "failed to record ai-settings audit row (the settings write itself already succeeded)"
        );
    }

    Ok(StatusCode::NO_CONTENT)
}

#[instrument(skip_all)]
pub(super) async fn clear_conversation(
    State(state): State<AppState>,
    Json(payload): Json<ConversationRef>,
) -> Result<StatusCode, AppError> {
    let id = required_conversation_id(payload.conversation_id.as_deref())?;
    state.ai_conversations().remove(&id).await;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct StatusResponse {
    pub connected: bool,
    pub error: Option<String>,
    /// Whether the CONFIGURED `model` is present in the backend's own catalog
    /// (#661), surfaced as its OWN field (#675 review finding 2) — a caller
    /// that ANDs it into `connected` (like the deploy workflows used to)
    /// cannot tell "the model is misconfigured" apart from a transient
    /// connectivity blip, even though only the former is a regression a
    /// CODE/CONFIG change could have caused. Permissive default `true` when
    /// the catalog itself couldn't be fetched — see `check_status` below — so
    /// a caller gating on this field alone never mistakes "couldn't check"
    /// for "checked and invalid".
    pub model_valid: bool,
}

/// Compute AI `connected` status by ANDing TWO signals: TCP-level
/// connectivity and whether the CONFIGURED `model` is actually present in the
/// backend's model catalog (#661). (Since #762 removed the bundled CLIProxyAPI
/// proxy + Claude OAuth, there is no third auth signal — the effective backend
/// is an OpenAI-compatible API-key endpoint; a metered backend's real
/// completion outcome is folded in separately by `evaluate_ai_status` via
/// `apply_last_completion_failure`, #764.)
///
/// The connectivity check (`list_models`) pings the backend's `/models`
/// endpoint — it succeeds whenever the endpoint is reachable and answering,
/// regardless of whether the configured model id is one it actually serves. A
/// real incident (2026-08-02 → 2026-08-06) had `connected: true` for four days
/// with an invalid model id, discovered only when a real chat call 502'd.
///
/// `model_valid` is the caller's job to compute FROM the same `/models`
/// response `connectivity_ok` came from — when connectivity itself failed
/// (no model list to check against), the caller should pass `true` here so
/// this function's result still reflects the CONNECTIVITY failure, not a
/// misleading "model not found".
///
/// Extracted as a pure function so the truth-table is unit-testable without
/// network connectivity.
pub(super) fn compute_ai_connected(connectivity_ok: bool, model_valid: bool) -> bool {
    connectivity_ok && model_valid
}

/// Build the `/ai/status` `error` message (#624, extended #661).
///
/// `check_status` used to discard the real underlying error from
/// `check_connectivity` (removed #661 -- superseded by `list_models`) via
/// `.is_ok()`, replacing it with a constant "unreachable" string — which is
/// misleading when the actual failure is an HTTP-level error such as 401
/// (bad/expired API key) or 500 (backend-side crash). `connectivity_error`
/// carries that real message (`list_models`'s `anyhow::Error` rendered via
/// `render_connectivity_error`, see below) so the caller can see WHY the
/// backend is unreachable, not just that it is.
///
/// `model_valid`/`configured_model` (#661): names the exact invalid model id
/// when connectivity is fine but the configured model isn't in the backend's
/// catalog — this is the case that used to sit silently `connected: true` for
/// days. (Since #762 removed the bundled proxy + Claude OAuth, there is no
/// "Claude not authenticated" branch — the backend is an API-key endpoint.)
///
/// Extracted as a pure function so the branch logic is unit-testable without
/// network connectivity (same rationale as `compute_ai_connected` above).
pub(super) fn compute_ai_status_error(
    connected: bool,
    model_valid: bool,
    configured_model: &str,
    connectivity_error: Option<&str>,
) -> Option<String> {
    if connected {
        None
    } else if !model_valid {
        Some(format!(
            "Configured AI model '{configured_model}' is not available in the backend's model catalog — check AI settings"
        ))
    } else {
        Some(match connectivity_error {
            Some(err) => format!("AI backend unreachable: {err}"),
            None => "AI backend unreachable".to_string(),
        })
    }
}

/// Render a `list_models` connectivity failure for the `/ai/status` `error` field (#624).
///
/// `list_models` wraps the underlying transport failure (DNS, TLS,
/// timeout, connection refused) in an outer `.context("failed to reach AI
/// API")`. Rendering it with `.to_string()` shows only that outermost
/// context and silently drops the real cause — this uses anyhow's
/// alternate-mode formatting (`{:#}`) to render the full chain instead.
pub(super) fn render_connectivity_error(e: &anyhow::Error) -> String {
    format!("{e:#}")
}

#[instrument(skip_all)]
pub(super) async fn check_status(
    State(state): State<AppState>,
) -> Result<Json<StatusResponse>, AppError> {
    let (status, _model) = evaluate_ai_status(&state).await?;
    Ok(Json(status))
}

/// Compute the `/ai/status` verdict AND the configured model id, so the
/// `/ai/status` handler and the `/healthz` `ai` summary (#760) share ONE
/// computation, never a duplicate. Cost: one `list_models` round trip bounded
/// by `connectivity_client`'s 3s timeout, so the readiness path (`/healthz`)
/// can never hang; there is no on-disk cache because an API-key backend (the
/// #762 OpenRouter direction) has no on-disk freshness signal to read. The
/// verdict is backend-agnostic — `connected`/`error` never name OAuth state.
pub(super) async fn evaluate_ai_status(
    state: &AppState,
) -> Result<(StatusResponse, String), AppError> {
    // The connectivity/model check runs against the EFFECTIVE settings — the
    // stored DB row with the `PRESENTER_AI_*` env overrides applied (#761).
    let settings = resolve_effective_settings(state).await?;

    // #661: list_models (not the old bare check_connectivity) so the SAME
    // HTTP round trip that proves the backend is reachable also gives us the
    // catalog to validate the configured model against — one call, two
    // signals, keeping the 5s-polled status chip's cost unchanged.
    let models_result = crate::ai::client::list_models(&settings).await;
    let connectivity_ok = models_result.is_ok();
    let connectivity_err_msg = models_result.as_ref().err().map(render_connectivity_error);
    // Permissive default (`true`) when the model list itself couldn't be
    // fetched — the CONNECTIVITY branch already covers that case, and a
    // defaulted-false model_valid here would produce a misleading "model
    // not found" message instead of the real connectivity failure.
    let model_valid = models_result
        .as_ref()
        .map(|models| models.iter().any(|id| id == &settings.model))
        .unwrap_or(true);

    let connected = compute_ai_connected(connectivity_ok, model_valid);

    let error = compute_ai_status_error(
        connected,
        model_valid,
        &settings.model,
        connectivity_err_msg.as_deref(),
    );

    // #764: `list_models` (the probe above) is NOT a liveness proof for a
    // metered backend — OpenRouter 200s `/models` even with an exhausted
    // budget / revoked key while completions 403. Fold in the most recent
    // REAL completion failure (recorded by `run_agent`) so a falsely-green
    // probe verdict flips to `connected:false`. `/healthz.ai` inherits this
    // via the shared computation — no second code path.
    let active_failure = state
        .ai_call_health()
        .active_failure(crate::ai::last_error::AI_LAST_FAILURE_WINDOW);
    let (connected, error) =
        super::ai_health::apply_last_completion_failure(connected, error, active_failure);

    let model = settings.model.clone();
    Ok((
        StatusResponse {
            connected,
            error,
            model_valid,
        },
        model,
    ))
}

/// Read the RAW stored AI settings (or the default, if nothing is stored
/// yet) — a pure database read that NEVER mutates `api_url`. This is the
/// function to use for anything that gets PERSISTED (`update_settings`) or
/// DISPLAYED for editing (`get_settings`); the env-override path lives in
/// `resolve_effective_settings` and must never leak into a saved/displayed
/// row (the #679/#683 data-loss class).
pub(super) async fn get_settings_internal(state: &AppState) -> anyhow::Result<AiSettings> {
    let settings = match state.repository().get_app_setting(AI_SETTINGS_KEY).await? {
        Some(json) => serde_json::from_str(&json)?,
        None => AiSettings::default(),
    };
    Ok(settings)
}

/// Resolve the EFFECTIVE settings for actually reaching the AI provider
/// (`chat`'s agent loop, `check_status`'s connectivity/model check): the raw
/// stored settings (DB row or default) with the `PRESENTER_AI_*` env-var
/// overrides applied on top (#761). Since #762 removed the bundled CLIProxyAPI
/// proxy, the effective `apiUrl` is simply env → DB → default
/// (`https://openrouter.ai/api/v1`) — no proxy substitution.
///
/// NEVER use this for a settings value that will be PERSISTED or DISPLAYED
/// for editing — env must not leak into a saved/displayed row (#679/#683).
async fn resolve_effective_settings(state: &AppState) -> anyhow::Result<AiSettings> {
    let mut settings = get_settings_internal(state).await?;

    // #761: `PRESENTER_AI_*` env vars win over the stored DB row for the
    // EFFECTIVE path. Prod DBs still hold the pre-migration bundled-proxy
    // `apiUrl`, so the deploy-written `/etc/presenter/ai.env` (the OpenRouter
    // switch) must take effect without a DB write.
    super::ai_env::apply_env_overrides(&mut settings);

    Ok(settings)
}
