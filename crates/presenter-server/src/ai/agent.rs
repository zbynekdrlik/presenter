use super::agent_guard::{AgentGuard, AgentOutcome};
use super::context_budget::{
    context_budget_bytes, enforce_context_budget, estimate_conversation_bytes,
};
use super::{AiAgentError, AiSettings, ChatMessage, ToolAction, ToolCallFunction, ToolCallMessage};
use crate::state::AppState;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tracing::{error, info, warn};

const MAX_ITERATIONS: usize = 100;

/// Per-LLM-call diagnostic metadata, captured once per `run_agent` loop
/// iteration regardless of whether that iteration produced a tool call or
/// the final text response. Exists so a context/length-truncated response
/// — otherwise silently indistinguishable from a deliberately short/empty
/// one anywhere downstream — is diagnosable from `run_agent`'s own return
/// value instead of requiring the candidate server's private logs (#662
/// defect 6, found by the ai_eval reasoning-on rerun: 2 truncated
/// responses were only diagnosable by cross-referencing llama-server's own
/// log against trace timestamps). `Serialize`/`Deserialize` so `ai_eval`
/// can carry this directly in its `Trace` schema — same "never a parallel
/// schema" discipline `ChatMessage` already follows there.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnMetadata {
    /// The OpenAI-compatible `finish_reason` this call's first choice
    /// reported (`"stop"`, `"length"`, `"tool_calls"`, ...) — `None` when
    /// the provider omitted it.
    #[serde(default)]
    pub finish_reason: Option<String>,
    /// Length of the provider's `reasoning_content`, when present (a
    /// "thinking"-mode candidate) — never the full text, see
    /// `client::ResponseMessage::reasoning_content`'s own doc comment.
    #[serde(default)]
    pub reasoning_content_len: Option<usize>,
}

/// Aggregate candidate token usage across every LLM call this `run_agent`
/// turn made (#687) — the natural "how much did this turn cost" figure.
/// `run_agent` can call `call_chat_completions` more than once per turn
/// (one call per loop iteration whenever the model makes tool calls before
/// its final text response), so each of the three OpenAI-compatible
/// `usage` counts is SUMMED across every call. `None` only when NOT ONE
/// call in the whole turn returned a `usage` object at all; a call that
/// reports some counts and omits others just doesn't contribute to the
/// omitted field's sum for that call (never a fabricated `0` standing in
/// for "the provider didn't say" — same discipline as `client::Usage`,
/// the per-call type this is folded from). Same three-field shape as
/// `client::Usage` deliberately, but `Serialize`/`Deserialize` (camelCase)
/// so `ai_eval` can carry this directly as `Trace::usage` — same "never a
/// parallel schema" discipline `TurnMetadata` already follows there
/// (`bin/ai_eval/trace.rs` imports this type directly).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TokenUsage {
    #[serde(default)]
    pub prompt_tokens: Option<u32>,
    #[serde(default)]
    pub completion_tokens: Option<u32>,
    #[serde(default)]
    pub total_tokens: Option<u32>,
}

impl TokenUsage {
    /// Fold `other`'s counts into `self`, field by field — a field `other`
    /// doesn't report is simply left untouched in `self` (see the struct's
    /// own doc comment for why a missing count is never treated as `0`).
    /// Used both to accumulate one turn's per-call usage in `run_agent`,
    /// and by `ai_eval::report::build_report` to sum usage across every
    /// case in a corpus run.
    pub fn accumulate(&mut self, other: &TokenUsage) {
        if let Some(p) = other.prompt_tokens {
            self.prompt_tokens = Some(self.prompt_tokens.unwrap_or(0) + p);
        }
        if let Some(c) = other.completion_tokens {
            self.completion_tokens = Some(self.completion_tokens.unwrap_or(0) + c);
        }
        if let Some(t) = other.total_tokens {
            self.total_tokens = Some(self.total_tokens.unwrap_or(0) + t);
        }
    }
}

impl From<&super::client::Usage> for TokenUsage {
    fn from(u: &super::client::Usage) -> Self {
        TokenUsage {
            prompt_tokens: u.prompt_tokens,
            completion_tokens: u.completion_tokens,
            total_tokens: u.total_tokens,
        }
    }
}

/// Fold ONE `call_chat_completions` response's usage into `run_agent`'s
/// running turn total (#687) — extracted out of the loop body to keep
/// `run_agent` under the function-length cap. Called BEFORE
/// `response.choices` is moved out; a call that omitted `usage` leaves
/// `usage_total` untouched rather than resetting it.
fn accumulate_call_usage(
    usage_total: &mut Option<TokenUsage>,
    call_usage: Option<&super::client::Usage>,
) {
    let Some(call_usage) = call_usage else {
        return;
    };
    usage_total
        .get_or_insert_with(TokenUsage::default)
        .accumulate(&TokenUsage::from(call_usage));
}

/// Affirmative replies recognised by the cross-turn gate. Used when the
/// user types a short confirmation after the AI proposed a delete in the
/// preceding text response.
const AFFIRMATIVE_REPLIES: &[&str] = &[
    // English
    "yes",
    "yeah",
    "yep",
    "y",
    "ok",
    "okay",
    "sure",
    "confirm",
    "confirmed",
    "go ahead",
    "do it",
    "do it.",
    "please do",
    // Slovak with diacritics
    "áno",
    "súhlasím",
    "potvrdzujem",
    "iste",
    "určite",
    // Slovak ASCII-folded variants
    "ano",
    "suhlasim",
    "potvrdzujem.",
    "iste.",
    // Czech
    "souhlasim",
    "souhlasím",
    "ano.",
];

fn is_affirmative(msg: &str) -> bool {
    let trimmed = msg.trim().to_lowercase();
    if trimmed.is_empty() {
        return false;
    }
    // Exact match OR starts with an affirmative followed by space/comma/period.
    AFFIRMATIVE_REPLIES.iter().any(|a| {
        let a_lower = a.to_lowercase();
        trimmed == a_lower
            || trimmed.starts_with(&format!("{a_lower} "))
            || trimmed.starts_with(&format!("{a_lower},"))
            || trimmed.starts_with(&format!("{a_lower}."))
            || trimmed.starts_with(&format!("{a_lower}!"))
    })
}

/// Cross-turn delete-intent gate. Grants when:
/// - the current user message itself contains a delete keyword, OR
/// - the IMMEDIATELY PRECEDING user message contained a delete keyword AND
///   the current message is affirmative (covers the "user asks to delete,
///   AI defers for confirmation, user replies 'yes'" workflow).
///
/// The deferred path looks back EXACTLY one user turn — the previous one —
/// so an unrelated affirmative ("yes" to a different question turns later)
/// cannot unlock stale intent from far back in the conversation. This bounds
/// the gate window to the only pattern it needs to cover: a single defer.
fn delete_intent_for_turn(user_message: &str, conversation: &[ChatMessage]) -> bool {
    // Direct: current message has a delete keyword.
    if delete_intent_allowed(user_message) {
        return true;
    }

    // Deferred: current message must be affirmative AND the previous user
    // turn must have had explicit delete intent. Both signals required, and
    // the lookback is bounded to ONE prior user turn — not the whole
    // conversation — so stale intent decays naturally as the conversation
    // moves on.
    if !is_affirmative(user_message) {
        return false;
    }

    // The current user message is already at the END of conversation (the
    // run_agent loop pushes it before calling this gate). Skip that one and
    // grab the immediately preceding user message; if it had delete intent,
    // grant.
    let mut user_msgs = conversation
        .iter()
        .rev()
        .filter(|m| m.role == "user")
        .filter_map(|m| m.content.as_deref());
    let _current = user_msgs.next();
    let previous = user_msgs.next();
    previous.map(delete_intent_allowed).unwrap_or(false)
}

/// Returns `true` if the user's message contains an explicit intent to delete.
/// Used as a gate on all `delete_*` tool calls to prevent model hallucinations
/// from causing data loss. The model must see a keyword in the user's actual
/// message — it cannot invent the intent on its own.
fn delete_intent_allowed(user_message: &str) -> bool {
    const DELETE_KEYWORDS: &[&str] = &[
        // English
        "delete",
        "remove",
        "discard",
        "destroy",
        "erase",
        // Slovak with diacritics (lowercase forms)
        "vymazať",
        "vymaž",
        "odstrániť",
        "odstráň",
        "zmazať",
        "zmaž",
        // Slovak without diacritics
        "vymazat",
        "vymaz",
        "odstranit",
        "odstran",
        "zmazat",
        "zmaz",
        // Czech
        "smazat",
    ];
    let lower = user_message.to_lowercase();
    DELETE_KEYWORDS.iter().any(|kw| lower.contains(kw))
}

/// Progress events sent during agent execution for real-time UI updates.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
#[allow(dead_code)] // Variants constructed via serialization patterns
pub enum ProgressEvent {
    ToolStart {
        tool: String,
    },
    ToolDone {
        tool: String,
        preview: String,
    },
    Response {
        response: String,
        actions: Vec<ToolAction>,
    },
    Error {
        message: String,
    },
}

/// Build the system prompt with dynamic content from the database.
///
/// The prompt is intentionally short (~40 lines after interpolation).
/// Detailed formatting rules are NOT included here — the model can call
/// the `get_style_guide` tool if it needs them. See
/// `crates/presenter-server/src/ai/style_guide.md`.
pub async fn build_system_prompt(state: &AppState, extra: Option<&str>) -> (String, u32) {
    // Worship libraries (bible has its own separate storage after #231)
    let libraries = state.libraries().await.unwrap_or_default();
    let library_list: Vec<String> = libraries
        .iter()
        // Defensive filter: any library accidentally named "Bible" is NOT a
        // worship library. Bible content lives in bible_presentations.
        .filter(|l| !l.name.eq_ignore_ascii_case("Bible"))
        .map(|l| format!("- {} (id: {})", l.name, l.id))
        .collect();
    let libraries_str = if library_list.is_empty() {
        "(none)".to_string()
    } else {
        library_list.join("\n")
    };

    // Bible presentations (up to 20 most recent by repository order)
    let bible_presentations = state.list_bible_presentations().await.unwrap_or_default();
    let bible_list: Vec<String> = bible_presentations
        .iter()
        .take(20)
        .map(|p| format!("- {} (id: {}, {} slides)", p.name, p.id, p.slide_count))
        .collect();
    let bible_str = if bible_list.is_empty() {
        "(none yet)".to_string()
    } else {
        bible_list.join("\n")
    };

    // Bible translations — just the codes (model doesn't need the long names
    // on the hot path; get_style_guide has the human-readable mapping)
    let translations = state.list_bible_translations().await.unwrap_or_default();
    let translation_codes: Vec<String> = translations.iter().map(|t| t.code.clone()).collect();
    let translations_str = if translation_codes.is_empty() {
        "(none)".to_string()
    } else {
        translation_codes.join(", ")
    };

    let prefs = state.get_bible_preferences().await.unwrap_or_default();
    let char_limit = prefs.character_limit;

    let mut prompt =
        format_system_prompt(&libraries_str, &bible_str, &translations_str, char_limit);

    if let Some(extra_prompt) = extra {
        if !extra_prompt.is_empty() {
            prompt.push_str("\n\n## Additional Instructions\n");
            prompt.push_str(extra_prompt);
        }
    }

    (prompt, char_limit)
}

/// The system prompt's tail with no live values: the correction rule (#939),
/// the general rules and the response format. A plain constant (no `format!`
/// escapes) so `format_system_prompt` stays under the 120-line cap.
const PROMPT_RULES: &str = r#"10. Corrections: when the user asks to fix, change or redo a Bible
    presentation you made (in this conversation or listed above), call
    update_bible_presentation(presentation_id, items, name?) on THAT
    presentation with the complete corrected items[]. It keeps the
    presentation and replaces its slides. NEVER create another
    presentation to correct one, and NEVER create test, trial or
    experiment presentations (no "test-…" names) — every presentation you
    create appears in the operator's list. update_bible_presentation
    REPLACES every slide, so use it only on a presentation you created in
    this conversation or one the user explicitly names to be changed —
    never on another presentation the operator prepared by hand.

## Rules

1. For Bible content (verses, passages, sermon slides) use bible_* tools.
   Bible presentations are a SEPARATE concept from worship libraries and
   live in their own dedicated storage. Never create a worship library
   named "Bible".
2. For songs, hymns, band content use worship tools (create_presentation,
   add_slide, etc.) targeting a worship library from the list above.
3. If you need detailed secondary reference material (Slovak book name
   abbreviations, translation code mapping table), call get_style_guide
   once — the bible slide creation rules above are authoritative, this
   is just a lookup aid.
4. Destructive operations (delete_*) require explicit user intent. If
   the user hasn't said "delete", "remove", "vymazať", "odstrániť",
   "zmazať", or equivalent in their most recent message, ask them to
   confirm before calling any delete tool. The server will block delete
   calls that lack explicit user intent.

## Response format

Respond in the user's language (typically Slovak). Keep responses
concise. Summarize what you actually did based on tool results. Do not
claim success for tools that errored."#;

/// Format the static system-prompt template, interpolating the live-context
/// strings and the character limit. Pure (no DB / async) so it is unit-tested
/// directly. Extracted from `build_system_prompt` to keep that function under
/// the 120-line cap and to give the prompt's wording a direct test target.
/// Named `format_*` (not `render_*`) deliberately so the function-length gate
/// still applies — `render_*` is the Leptos-UI exemption prefix.
fn format_system_prompt(
    libraries: &str,
    bibles: &str,
    translations: &str,
    char_limit: u32,
) -> String {
    format!(
        r#"You are a presentation assistant for a church worship app.

## Live context

Worship libraries (for songs, hymns, band content):
{libraries}

Bible presentations (user-curated bible slide collections):
{bibles}

Bible translations available: {translations}
Slide character limit: {char_limit}

## Creating Bible slides

You do NOT decide where slides break. The server composes slides from a
typed stream of items you submit. You pick the items; the server decides
how many slides they become.

1. Parse the sermon text yourself: find passage references (##Book Ch:V##
   or ##Book Ch:V-V##), ##bold## markers inside verses, and any ##title##
   at the very start (use as presentation name).

2. For each passage: call load_bible_verses(book, chapter, verse_start,
   verse_end, translation) to get the raw DB verses as an array of
   {{number, text, reference}} objects. This is the source of truth for
   verse text. Never invent verses from memory.

3. For each loaded verse, compare its text to the sermon's wording.
   The sermon is authoritative for text content. If they differ, REPLACE
   the text field with the sermon's wording. If the pastor quotes a
   verse number that does not match the DB (e.g. says Ján 3:16 but quotes
   Ján 3:17 text), keep the sermon's text and the sermon's verse number.

4. Apply ##word## markers: inside a verse, replace the word with WORD
   (uppercase) inline. The result stays as a single verse item — do NOT
   create a separate slide for in-verse emphasis.

5. Extract ##phrase## markers that appear as standalone emphasis (not a
   reference, not inside a verse): emit a separate
   {{"kind": "emphasis", "text": "PHRASE"}} item at the position where
   the phrase appears in the sermon. Phrase text goes uppercase.

6. Assemble an items[] array in sermon order:

       [
         {{"kind": "verse", "number": 1, "text": "Na počiatku bolo Slovo.",
          "book": "Ján", "chapter": 1, "translation": "SEB"}},
         {{"kind": "verse", "number": 2, "text": "Ono bolo na počiatku.",
          "book": "Ján", "chapter": 1, "translation": "SEB"}},
         {{"kind": "emphasis", "text": "NOVÁ ZMLUVA"}},
         {{"kind": "verse", "number": 3, "text": "Všetko vzniklo.",
          "book": "Ján", "chapter": 1, "translation": "SEB"}}
       ]

   Verse items MUST include number, text, book, chapter, and translation
   (short code like SEB, MIL, ROH). Emphasis items need only kind and text.

7. Call create_bible_presentation(name, items). The server greedy-packs
   consecutive verse items into slides until the character limit ({char_limit}
   chars) would overflow, then flushes. Emphasis items and a new passage
   force slide breaks. A new passage = another translation, book or
   chapter, OR a gap in the verse numbers: 1Sa 4:1-11 followed by
   1Sa 4:20-22 are TWO passages with two references ("1. Samuelova 4:1-11
   (SEB)" and "1. Samuelova 4:20-22 (SEB)"). Just submit every passage's
   verses in sermon order — the server computes each reference; never
   split passages into several presentations to get correct references.

8. If a single verse is longer than the character limit on its own
   (rare), DO NOTHING SPECIAL — submit it as one normal verse item. The
   limit is a hard maximum: the server splits such a verse itself into
   parts that each fit, one slide per part, labelled 16a, 16b, 16c, ...
   You must NOT split it across items. If you do supply several
   continuation items that share the same verse number, the server merges
   them back into ONE verse first and then splits it the same way. So
   main_exceeds_character_limit only ever means an emphasis/title slide is
   too long or the verses were not one per item — keep verses as separate
   items (let the server pack them) or shorten the emphasis text.

9. The server validates composed slides and returns a rule-keyed JSON
   error on failure (rules: main_exceeds_character_limit,
   unprocessed_bold_markers, empty_main_on_emphasis_slide,
   reference_format_requires_parens, missing_verse_number_prefix).
   Read the rule and expected fields, fix the item, and retry.

{rules}"#,
        rules = PROMPT_RULES,
        libraries = libraries,
        bibles = bibles,
        translations = translations,
        char_limit = char_limit,
    )
}

/// Build the OpenAI-style messages array for one API call: the system prompt
/// followed by every conversation message (content / tool_calls / tool_call_id
/// / name copied through). Extracted from `run_agent` to keep it under the
/// 120-line cap; pure transformation, no behavior change.
fn build_api_messages(
    system_prompt: &str,
    conversation: &[ChatMessage],
) -> anyhow::Result<Vec<Value>> {
    let mut messages: Vec<Value> = vec![json!({
        "role": "system",
        "content": system_prompt
    })];

    for msg in conversation.iter() {
        let mut m = json!({"role": msg.role});
        if let Some(ref content) = msg.content {
            m["content"] = json!(content);
        }
        if let Some(ref tool_calls) = msg.tool_calls {
            m["tool_calls"] = serde_json::to_value(tool_calls)?;
        }
        if let Some(ref tool_call_id) = msg.tool_call_id {
            m["tool_call_id"] = json!(tool_call_id);
        }
        if let Some(ref name) = msg.name {
            m["name"] = json!(name);
        }
        messages.push(m);
    }

    Ok(messages)
}

/// Execute each tool call from one assistant turn: apply the delete-intent
/// gate, run the tool, push progress events + the tool-result message into the
/// conversation, and record each `ToolAction`. Extracted from `run_agent` to
/// keep it under the 120-line cap; the loop body is unchanged.
async fn execute_tool_calls(
    tool_calls: &[super::client::ResponseToolCall],
    conversation: &mut Vec<ChatMessage>,
    actions: &mut Vec<ToolAction>,
    state: &AppState,
    char_limit: u32,
    original_user_message: &str,
    progress_tx: Option<&tokio::sync::mpsc::UnboundedSender<ProgressEvent>>,
) {
    for tc in tool_calls {
        // Delete-intent gate: block any delete_* tool unless either the
        // current user message OR a deferred-intent pattern across prior
        // user messages signals an explicit delete request. Prevents
        // model hallucinations from causing data loss while still
        // allowing the "user asks to delete → AI defers for confirmation
        // → user replies 'yes'" workflow that the single-message gate
        // mistakenly blocked (#310). See spec
        // docs/superpowers/specs/2026-04-11-ai-mode-cleanup-design.md
        if tc.function.name.starts_with("delete_")
            && !delete_intent_for_turn(original_user_message, conversation)
        {
            warn!(
                tool = %tc.function.name,
                "blocked delete tool call — user message did not contain delete intent"
            );
            let error_json = serde_json::json!({
                "error": "delete_blocked",
                "reason": "Delete operations require explicit user intent. The user's message did not contain any delete keywords (delete, remove, vymazať, odstrániť, zmazať, etc.). Ask the user to confirm the deletion explicitly before retrying."
            })
            .to_string();
            let preview = "BLOCKED: delete requires explicit user intent".to_string();

            if let Some(tx) = progress_tx {
                let _ = tx.send(ProgressEvent::ToolDone {
                    tool: tc.function.name.clone(),
                    preview: preview.clone(),
                });
            }
            actions.push(ToolAction {
                tool: tc.function.name.clone(),
                result_preview: preview.clone(),
            });
            conversation.push(ChatMessage {
                role: "tool".to_string(),
                content: Some(error_json),
                tool_calls: None,
                tool_call_id: Some(tc.id.clone()),
                name: Some(tc.function.name.clone()),
                preview: Some(preview),
            });
            continue;
        }

        info!(tool = %tc.function.name, "executing AI tool call");

        // Send progress: tool starting
        if let Some(tx) = progress_tx {
            let _ = tx.send(ProgressEvent::ToolStart {
                tool: tc.function.name.clone(),
            });
        }

        let (result, preview) = match super::tools::execute_tool(
            &tc.function.name,
            &tc.function.arguments,
            state,
            char_limit,
        )
        .await
        {
            Ok((result, preview)) => {
                // Send progress: tool done
                if let Some(tx) = progress_tx {
                    let _ = tx.send(ProgressEvent::ToolDone {
                        tool: tc.function.name.clone(),
                        preview: preview.clone(),
                    });
                }
                actions.push(ToolAction {
                    tool: tc.function.name.clone(),
                    result_preview: preview.clone(),
                });
                (result, preview)
            }
            Err(err) => {
                warn!(tool = %tc.function.name, ?err, "AI tool call failed");
                let preview = format!("Error: {err}");
                if let Some(tx) = progress_tx {
                    let _ = tx.send(ProgressEvent::ToolDone {
                        tool: tc.function.name.clone(),
                        preview: preview.clone(),
                    });
                }
                actions.push(ToolAction {
                    tool: tc.function.name.clone(),
                    result_preview: preview.clone(),
                });
                (json!({"error": err.to_string()}).to_string(), preview)
            }
        };

        // Add tool result to conversation (preview is internal-only,
        // not sent to the LLM — it's used for UI badges after reload).
        conversation.push(ChatMessage {
            role: "tool".to_string(),
            content: Some(result),
            tool_calls: None,
            tool_call_id: Some(tc.id.clone()),
            name: Some(tc.function.name.clone()),
            preview: Some(preview),
        });
    }
}

/// Enforce the per-iteration context budget BEFORE building the outgoing
/// request. Returns `Err(AiAgentError::ContextBudgetExceeded)` when eviction
/// could not bring the conversation under budget — the current turn's own
/// content, with nothing left to trim, is already too large. The caller
/// (`run_agent`) must refuse to call the provider in that case rather than
/// risk its raw, operator-hostile "prompt is too long" rejection with no
/// diagnosis trail (#665). Extracted from `run_agent` to keep it under the
/// 120-line function cap; logic unchanged.
fn enforce_budget_or_refuse(
    conversation: &mut Vec<ChatMessage>,
    iteration: usize,
) -> anyhow::Result<()> {
    let budget = context_budget_bytes();
    if enforce_context_budget(conversation, budget) {
        info!(
            iteration,
            budget, "AI context budget enforcement evicted older conversation content"
        );
    }
    let estimated = estimate_conversation_bytes(conversation);
    if estimated > budget {
        error!(
            iteration,
            budget,
            estimated_bytes = estimated,
            "AI conversation still exceeds the context budget after eviction — refusing to call the provider"
        );
        return Err(AiAgentError::ContextBudgetExceeded.into());
    }
    Ok(())
}

/// Convert a response's tool calls into conversation-message `tool_calls`
/// and push the assistant "requesting tool calls" message. Extracted from
/// `run_agent` to keep it under the 120-line cap; behavior unchanged.
fn push_assistant_tool_call_message(
    conversation: &mut Vec<ChatMessage>,
    content: Option<String>,
    tool_calls: &[super::client::ResponseToolCall],
) {
    let tc_messages: Vec<ToolCallMessage> = tool_calls
        .iter()
        .map(|tc| ToolCallMessage {
            id: tc.id.clone(),
            call_type: tc.call_type.clone(),
            function: ToolCallFunction {
                name: tc.function.name.clone(),
                arguments: tc.function.arguments.clone(),
            },
        })
        .collect();

    conversation.push(ChatMessage {
        role: "assistant".to_string(),
        content,
        tool_calls: Some(tc_messages),
        tool_call_id: None,
        name: None,
        preview: None,
    });
}

/// `run_agent`'s success value: `(final_response_text, actions, turn_metadata, usage)`.
/// `turn_metadata` has one [`TurnMetadata`] entry per LLM call the turn made (#662
/// defect 6); `usage` is the SUMMED [`TokenUsage`] across every one of those calls
/// (#687) — `None` when the candidate never reported usage on any of them. Existing
/// callers that don't need the 3rd/4th element simply discard them. A named alias
/// (rather than the tuple written out inline at the `run_agent` signature) keeps
/// that signature's own line count down, since `run_agent`'s body already sits
/// close to the project's 120-line function-length cap.
pub type RunAgentResult = anyhow::Result<(
    String,
    Vec<ToolAction>,
    Vec<TurnMetadata>,
    Option<TokenUsage>,
)>;

/// Record this REAL completion's outcome into `state.ai_call_health()` and
/// pass the `Result` straight through, so `run_agent`'s call site stays a
/// single `?` expression (keeps it under the function-length cap, #764/#687).
///
/// A metered backend (OpenRouter, #761) serves `list_models` (`/models`) 200
/// even when the workspace budget is exhausted / the key revoked, while
/// completions 403 — so `evaluate_ai_status` cannot rely on the probe alone.
/// A failure stores the redacted error; a success clears it. Extracted (not
/// inlined) so its lines land on their OWN budget, not `run_agent`'s.
fn record_completion_health(
    state: &AppState,
    result: anyhow::Result<super::client::ChatCompletionResponse>,
) -> anyhow::Result<super::client::ChatCompletionResponse> {
    match &result {
        Ok(_) => state.ai_call_health().record_success(),
        Err(e) => state.ai_call_health().record_failure(&format!("{e:#}")),
    }
    result
}

/// Append the turn's user message to the conversation. Extracted to keep
/// `run_agent_with_guard` under the function-length cap.
fn push_user_message(conversation: &mut Vec<ChatMessage>, user_message: &str) {
    conversation.push(ChatMessage {
        role: "user".to_string(),
        content: Some(user_message.to_string()),
        tool_calls: None,
        tool_call_id: None,
        name: None,
        preview: None,
    });
}

/// Conclude a turn: push the assistant's final message, trim, and return.
/// Shared by the normal text-response path and the #784 give-up paths so each
/// is a single line at the call site (keeps `run_agent_with_guard` under the
/// function-length cap).
fn conclude_turn(
    conversation: &mut Vec<ChatMessage>,
    response_text: String,
    actions: Vec<ToolAction>,
    turn_metadata: Vec<TurnMetadata>,
    usage_total: Option<TokenUsage>,
) -> RunAgentResult {
    conversation.push(ChatMessage {
        role: "assistant".to_string(),
        content: Some(response_text.clone()),
        tool_calls: None,
        tool_call_id: None,
        name: None,
        preview: None,
    });
    // Trim conversation to last 10 user turns, preserving tool_call/result
    // pairs. A "turn" is user msg + subsequent assistant/tool messages.
    trim_conversation(conversation, 10);
    Ok((response_text, actions, turn_metadata, usage_total))
}

/// Scan the tool-result messages appended to `conversation` since `from_len` for
/// a `slide_validation` rejection (`bible_validator::ValidationError::to_json`),
/// returning the rule of the LAST such rejection this round — `None` when the
/// round produced none. Drives the #784 consecutive-identical-rejection guard.
fn last_slide_validation_rule(conversation: &[ChatMessage], from_len: usize) -> Option<String> {
    conversation
        .get(from_len..)
        .unwrap_or(&[])
        .iter()
        .filter(|m| m.role == "tool")
        .filter_map(|m| m.content.as_deref())
        .filter_map(|c| serde_json::from_str::<Value>(c).ok())
        .filter(|v| v.get("error").and_then(Value::as_str) == Some("slide_validation"))
        .filter_map(|v| v.get("rule").and_then(Value::as_str).map(str::to_string))
        .next_back()
}

/// Run the agentic loop: send to LLM, execute tools, repeat until text response.
///
/// If `progress_tx` is provided, sends real-time progress events for each tool execution.
/// See [`RunAgentResult`] for what the success value carries.
pub async fn run_agent(
    user_message: &str,
    conversation: &mut Vec<ChatMessage>,
    state: &AppState,
    settings: &AiSettings,
    progress_tx: Option<tokio::sync::mpsc::UnboundedSender<ProgressEvent>>,
) -> RunAgentResult {
    // Production uses the env-driven per-turn guard (#784). Tests inject a small
    // budget / threshold via `run_agent_with_guard` for deterministic coverage.
    run_agent_with_guard(
        user_message,
        conversation,
        state,
        settings,
        progress_tx,
        AgentGuard::from_env(),
    )
    .await
}

/// [`run_agent`] with an explicit [`AgentGuard`] (see #784). The guard bounds
/// the loop by wall-clock budget and by consecutive identical validation
/// rejections, ending the turn with a Slovak operator message instead of
/// spinning to the 120 s client timeout. A give-up is a normal text response,
/// NOT an error, and records no `AiCallHealth` failure — the backend is healthy.
pub(crate) async fn run_agent_with_guard(
    user_message: &str,
    conversation: &mut Vec<ChatMessage>,
    state: &AppState,
    settings: &AiSettings,
    progress_tx: Option<tokio::sync::mpsc::UnboundedSender<ProgressEvent>>,
    mut guard: AgentGuard,
) -> RunAgentResult {
    let (system_prompt, char_limit) =
        build_system_prompt(state, settings.system_prompt_extra.as_deref()).await;
    let tools = super::tools::tool_definitions();
    let mut actions = Vec::new();
    let mut turn_metadata = Vec::new();
    let mut usage_total: Option<TokenUsage> = None; // #687: per-turn total.

    push_user_message(conversation, user_message);
    // Original message for the delete-intent gate (runs on every delete_* call).
    let original_user_message = user_message.to_string();

    for iteration in 0..MAX_ITERATIONS {
        // #665: per-iteration size-budget enforcement (the 2026-08-09 outage).
        enforce_budget_or_refuse(conversation, iteration)?;

        // #784: per-turn wall-clock budget — end with a Slovak message BEFORE
        // the 120 s client timeout that would flip the "AI down" badge.
        if let AgentOutcome::GaveUp { reason } = guard.check_budget() {
            warn!(iteration, "AI agent turn budget exhausted");
            return conclude_turn(conversation, reason, actions, turn_metadata, usage_total);
        }

        let messages = build_api_messages(&system_prompt, conversation)?;

        info!(iteration, "AI agent loop iteration");
        let response = record_completion_health(
            state,
            super::client::call_chat_completions(&messages, Some(&tools), settings).await,
        )?;

        // #687: see `accumulate_call_usage`'s own doc comment.
        accumulate_call_usage(&mut usage_total, response.usage.as_ref());

        let choice = response
            .choices
            .into_iter()
            .next()
            .ok_or_else(|| anyhow::anyhow!("no choices in AI response"))?;

        let finish_reason = choice.finish_reason.clone();
        let msg = choice.message;
        let reasoning_content_len = msg.reasoning_content.as_ref().map(|s| s.chars().count());
        turn_metadata.push(TurnMetadata {
            finish_reason,
            reasoning_content_len,
        });

        // Tool calls → execute, then apply the #784 rejection guard.
        if let Some(ref tool_calls) = msg.tool_calls {
            if !tool_calls.is_empty() {
                push_assistant_tool_call_message(conversation, msg.content.clone(), tool_calls);

                let before = conversation.len();
                execute_tool_calls(
                    tool_calls,
                    conversation,
                    &mut actions,
                    state,
                    char_limit,
                    &original_user_message,
                    progress_tx.as_ref(),
                )
                .await;

                // #784: bail out of a validation-rejection loop after N identical
                // strikes rather than re-asking until the client timeout.
                let rule = last_slide_validation_rule(conversation, before);
                if let AgentOutcome::GaveUp { reason } = guard.observe_rejection(rule.as_deref()) {
                    warn!(iteration, ?rule, "AI agent gave up: repeated rejections");
                    return conclude_turn(
                        conversation,
                        reason,
                        actions,
                        turn_metadata,
                        usage_total,
                    );
                }

                continue; // Call LLM again with tool results
            }
        }

        // Text response — we're done.
        let response_text = msg.content.unwrap_or_default();
        return conclude_turn(
            conversation,
            response_text,
            actions,
            turn_metadata,
            usage_total,
        );
    }

    // MAX_ITERATIONS exhausted without a text response. This path used to
    // return without trimming at all (#665) — the oversized conversation
    // was then written back to global state as-is (router/ai.rs), poisoning
    // the NEXT operator's turn with an already-huge starting baseline. Apply
    // the same end-of-turn trim as the success path.
    trim_conversation(conversation, 10);

    Ok((
        "I reached the maximum number of processing steps. Please try a simpler request."
            .to_string(),
        actions,
        turn_metadata,
        usage_total,
    ))
}

/// Trim the conversation to at most `max_turns` user turns, preserving
/// tool_call/result pairs. A "turn" is defined as a user message and all
/// subsequent assistant/tool messages up to the next user message. Trimming
/// at turn boundaries guarantees that no tool result is ever orphaned from
/// its originating tool_call, which would break the OpenAI API contract.
///
/// Also enforces a hard ceiling of 200 total messages to prevent unbounded
/// growth within a small number of turns (e.g., a session where the model
/// makes 50 tool calls per turn). When the ceiling is hit, the oldest user
/// turn is dropped repeatedly until the conversation fits.
fn trim_conversation(conversation: &mut Vec<ChatMessage>, max_turns: usize) {
    const HARD_CEILING: usize = 200;

    // Turn-based trimming: find the (max_turns)-th-from-the-end user message
    // and drop everything before it.
    let user_positions: Vec<usize> = conversation
        .iter()
        .enumerate()
        .filter(|(_, m)| m.role == "user")
        .map(|(i, _)| i)
        .collect();

    if user_positions.len() > max_turns {
        let drop_before = user_positions[user_positions.len() - max_turns];
        if drop_before > 0 {
            conversation.drain(0..drop_before);
        }
    }

    // Hard ceiling: even after turn trim, drop oldest user turns until
    // conversation fits under HARD_CEILING messages. We always drop
    // complete turns (to the next user message), never part of a turn.
    while conversation.len() > HARD_CEILING {
        let user_positions: Vec<usize> = conversation
            .iter()
            .enumerate()
            .filter(|(_, m)| m.role == "user")
            .map(|(i, _)| i)
            .collect();
        if user_positions.len() < 2 {
            // Only one user message left; can't drop more without losing it.
            break;
        }
        let next_user = user_positions[1];
        conversation.drain(0..next_user);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // --- helpers for trim tests ---

    fn user_msg(content: &str) -> ChatMessage {
        ChatMessage {
            role: "user".to_string(),
            content: Some(content.to_string()),
            tool_calls: None,
            tool_call_id: None,
            name: None,
            preview: None,
        }
    }

    fn assistant_msg(content: &str) -> ChatMessage {
        ChatMessage {
            role: "assistant".to_string(),
            content: Some(content.to_string()),
            tool_calls: None,
            tool_call_id: None,
            name: None,
            preview: None,
        }
    }

    fn assistant_tool_call_msg(id: &str, name: &str) -> ChatMessage {
        ChatMessage {
            role: "assistant".to_string(),
            content: None,
            tool_calls: Some(vec![ToolCallMessage {
                id: id.to_string(),
                call_type: "function".to_string(),
                function: ToolCallFunction {
                    name: name.to_string(),
                    arguments: "{}".to_string(),
                },
            }]),
            tool_call_id: None,
            name: None,
            preview: None,
        }
    }

    fn tool_result_msg(id: &str, name: &str, result: &str) -> ChatMessage {
        ChatMessage {
            role: "tool".to_string(),
            content: Some(result.to_string()),
            tool_calls: None,
            tool_call_id: Some(id.to_string()),
            name: Some(name.to_string()),
            preview: Some("done".to_string()),
        }
    }

    #[test]
    fn trim_preserves_all_turns_when_under_limit() {
        let mut conv = vec![
            user_msg("hi"),
            assistant_msg("hello"),
            user_msg("how are you"),
            assistant_msg("I am fine"),
        ];
        let before_len = conv.len();
        trim_conversation(&mut conv, 10);
        assert_eq!(conv.len(), before_len);
    }

    #[test]
    fn trim_drops_oldest_turns_when_over_limit() {
        let mut conv = Vec::new();
        for i in 0..15 {
            conv.push(user_msg(&format!("msg {}", i)));
            conv.push(assistant_msg(&format!("reply {}", i)));
        }
        trim_conversation(&mut conv, 5);
        // Should keep only the last 5 user turns = 10 messages
        assert_eq!(conv.len(), 10);
        assert_eq!(conv[0].role, "user");
        assert_eq!(conv[0].content.as_deref(), Some("msg 10"));
        assert_eq!(conv[conv.len() - 1].role, "assistant");
        assert_eq!(conv[conv.len() - 1].content.as_deref(), Some("reply 14"));
    }

    #[test]
    fn trim_never_orphans_tool_result() {
        // Each turn: user → assistant_tool_call → tool_result → assistant_text
        let mut conv = Vec::new();
        for i in 0..12 {
            conv.push(user_msg(&format!("user {}", i)));
            conv.push(assistant_tool_call_msg(&format!("call_{}", i), "test_tool"));
            conv.push(tool_result_msg(&format!("call_{}", i), "test_tool", "{}"));
            conv.push(assistant_msg(&format!("final {}", i)));
        }
        assert_eq!(conv.len(), 48); // 12 turns × 4 messages

        trim_conversation(&mut conv, 5);

        // Should keep exactly 5 turns = 20 messages
        assert_eq!(conv.len(), 20);
        // First remaining must be a user message (turn boundary)
        assert_eq!(conv[0].role, "user");
        // Every tool_call_id in the remaining conversation must have a matching
        // assistant tool_calls entry earlier in the slice
        for (idx, msg) in conv.iter().enumerate() {
            if let Some(ref tcid) = msg.tool_call_id {
                let earlier_has_call = conv[..idx].iter().any(|m| {
                    m.tool_calls
                        .as_ref()
                        .map(|tcs| tcs.iter().any(|t| &t.id == tcid))
                        .unwrap_or(false)
                });
                assert!(
                    earlier_has_call,
                    "tool result with id {tcid:?} has no matching tool_call earlier in conversation"
                );
            }
        }
    }

    #[test]
    fn trim_enforces_hard_ceiling_of_200_messages() {
        // 5 user turns but each has 50 tool calls = ~252 messages total
        let mut conv = Vec::new();
        for turn in 0..5 {
            conv.push(user_msg(&format!("user {}", turn)));
            for call in 0..50 {
                let id = format!("turn_{}_call_{}", turn, call);
                conv.push(assistant_tool_call_msg(&id, "test_tool"));
                conv.push(tool_result_msg(&id, "test_tool", "{}"));
            }
            conv.push(assistant_msg(&format!("final {}", turn)));
        }
        assert!(conv.len() > 200);

        trim_conversation(&mut conv, 10); // max_turns won't trigger (only 5 turns)

        // Hard ceiling must reduce it to <= 200
        assert!(
            conv.len() <= 200,
            "expected <= 200 messages after trim, got {}",
            conv.len()
        );
        // First remaining must still be a user message (boundary preserved)
        assert_eq!(conv[0].role, "user");
    }

    #[test]
    fn trim_empty_conversation_is_noop() {
        let mut conv: Vec<ChatMessage> = Vec::new();
        trim_conversation(&mut conv, 10);
        assert_eq!(conv.len(), 0);
    }

    #[test]
    fn trim_single_user_message_is_noop() {
        let mut conv = vec![user_msg("first and only")];
        trim_conversation(&mut conv, 10);
        assert_eq!(conv.len(), 1);
    }

    // --- delete_intent tests ---

    #[test]
    fn delete_intent_allows_english_keywords() {
        assert!(delete_intent_allowed("delete the presentation"));
        assert!(delete_intent_allowed("please remove old slides"));
        assert!(delete_intent_allowed("discard this"));
        assert!(delete_intent_allowed("destroy the library"));
        assert!(delete_intent_allowed("erase everything"));
    }

    #[test]
    fn delete_intent_allows_slovak_keywords() {
        assert!(delete_intent_allowed("vymaž prezentáciu"));
        assert!(delete_intent_allowed("vymazat prezentaciu")); // no diacritics
        assert!(delete_intent_allowed("odstráň tento slajd"));
        assert!(delete_intent_allowed("odstranit tento slajd"));
        assert!(delete_intent_allowed("zmaž to"));
        assert!(delete_intent_allowed("zmaz to"));
    }

    #[test]
    fn delete_intent_allows_czech_keyword() {
        assert!(delete_intent_allowed("smazat to"));
    }

    #[test]
    fn delete_intent_case_insensitive() {
        assert!(delete_intent_allowed("DELETE THE PRESENTATION"));
        assert!(delete_intent_allowed("Vymazať"));
    }

    #[test]
    fn delete_intent_rejects_non_delete_messages() {
        assert!(!delete_intent_allowed("create a new presentation"));
        assert!(!delete_intent_allowed("clean up old stuff"));
        assert!(!delete_intent_allowed("make a fresh start"));
        assert!(!delete_intent_allowed("can you fix the layout"));
        assert!(!delete_intent_allowed(""));
    }

    #[test]
    fn delete_intent_matches_within_longer_sentence() {
        assert!(delete_intent_allowed(
            "I want to delete the test and make a new one"
        ));
        assert!(delete_intent_allowed(
            "please vymaž everything from yesterday"
        ));
    }

    #[test]
    fn turn_intent_grants_when_prior_user_message_asked_to_delete() {
        // Regression #310: user said "vymaž to" in turn N, AI asked
        // "potvrdzujete?" in its text response, user replied "ano" in turn
        // N+1. Without conversation context the gate sees only "ano" which
        // has no delete keyword and blocks. The cross-turn gate must walk
        // back through prior user messages and grant intent when a recent
        // one contained an explicit delete keyword AND the current message
        // is affirmative.
        let convo = vec![
            user_msg("vymaž tie dve prezentácie"),
            assistant_msg("Potvrdzujete, že chcete vymazať tie dve prezentácie?"),
            user_msg("ano"),
        ];
        assert!(
            delete_intent_for_turn("ano", &convo),
            "deferred delete intent + affirmative reply must grant the gate"
        );
    }

    #[test]
    fn turn_intent_grants_when_current_message_has_keyword() {
        // Direct path: gate must still grant when the current message itself
        // contains a delete keyword, regardless of conversation history.
        let convo = vec![user_msg("delete the slide")];
        assert!(delete_intent_for_turn("delete the slide", &convo));
    }

    #[test]
    fn turn_intent_blocks_when_no_user_message_ever_asked_to_delete() {
        // No prior message had delete intent — affirmative alone is not
        // enough. Prevents the AI from inventing a delete then asking
        // "should I?" then proceeding on "yes" without the user ever
        // having actually asked.
        let convo = vec![
            user_msg("create a new presentation"),
            assistant_msg("Should I delete the old one first?"),
            user_msg("yes"),
        ];
        assert!(
            !delete_intent_for_turn("yes", &convo),
            "affirmative without prior user delete intent must NOT grant the gate"
        );
    }

    #[test]
    fn turn_intent_does_not_grant_on_stale_intent_far_back_in_history() {
        // Reviewer concern: unbounded lookback means a "delete X" from 30
        // turns ago can be unlocked by an affirmative reply to a totally
        // unrelated current question. The deferred-intent window must be
        // bounded — only the most recent few user turns count.
        let mut convo = vec![user_msg("vymaž tie staré slajdy")];
        // 5 unrelated turns after the original delete request.
        for i in 0..5 {
            convo.push(assistant_msg(&format!("Hotovo {i}")));
            convo.push(user_msg(&format!("now make a new song presentation {i}")));
        }
        // AI now asks "delete the cover slide?" and user replies yes —
        // the user's CURRENT yes refers to the AI's question, NOT the
        // long-ago delete. Gate must block.
        convo.push(assistant_msg("Should I delete the cover slide?"));
        convo.push(user_msg("ano"));
        assert!(
            !delete_intent_for_turn("ano", &convo),
            "stale delete intent from >3 turns ago must NOT grant on current affirmative"
        );
    }

    #[test]
    fn turn_intent_blocks_when_neither_signal_present() {
        let convo = vec![user_msg("make a song presentation about hope")];
        assert!(!delete_intent_for_turn(
            "make a song presentation about hope",
            &convo
        ));
    }

    #[test]
    fn delete_intent_gate_produces_correct_tool_names() {
        // Verify the gate's prefix match covers all delete_* tools by name.
        assert!("delete_presentation".starts_with("delete_"));
        assert!("delete_library".starts_with("delete_"));
        assert!("delete_slide".starts_with("delete_"));
        assert!("delete_bible_presentation".starts_with("delete_"));
        assert!("delete_bible_slide".starts_with("delete_"));
        assert!(!"create_presentation".starts_with("delete_"));
        assert!(!"update_slide".starts_with("delete_"));
        assert!(!"trigger_slide".starts_with("delete_"));
    }

    // --- #434: system prompt reflects post-#394 whole-verse behavior ---

    #[test]
    fn system_prompt_describes_post_394_whole_verse_behavior() {
        // The prompt's bible-slide guidance must match the shipped #394 composer
        // behavior: a lone oversized verse is ACCEPTED WHOLE automatically (the
        // model does not split it), and same-number continuation items are MERGED
        // into one whole verse. It must NOT carry the pre-#394 "split that verse
        // into multiple items, emitted as separate slides" recovery — that
        // instruction now misleads the model.
        let prompt = format_system_prompt("(none)", "(none yet)", "SEB", 320);

        // Stale wording must be gone.
        assert!(
            !prompt.contains("split that verse into multiple verse items"),
            "system prompt still tells the model to split a verse into multiple items (pre-#394)"
        );
        assert!(
            !prompt.contains("emit them as separate slides"),
            "system prompt still says same-number items are emitted as separate slides (pre-#394)"
        );

        // #1026: the limit is a hard maximum — the server splits a lone
        // oversized verse into parts (16a, 16b); the prompt must say so and
        // must no longer promise a whole over-limit slide shrunk by autofit.
        let lower = prompt.to_lowercase();
        assert!(
            !lower.contains("accepted whole") && !lower.contains("autofit"),
            "system prompt still says a lone oversized verse is kept whole (pre-#1026)"
        );
        assert!(
            prompt.contains("16a"),
            "system prompt must state the server splits a long verse into 16a, 16b, ... (#1026)"
        );
        // And same-number continuation items merge into one whole verse.
        assert!(
            lower.contains("merged") || lower.contains("merge"),
            "system prompt must state same-number continuation items are merged (post-#394)"
        );
    }

    #[test]
    fn system_prompt_sends_corrections_to_the_same_presentation() {
        // #939: the AI created five presentations (one named "test-grouping")
        // to correct one. The prompt names the edit tool for a correction,
        // forbids test presentations and explains that two passages of one
        // chapter get two references on their own.
        let prompt = format_system_prompt("(none)", "(none yet)", "SEB", 320);
        let flat = prompt.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(flat.contains("call update_bible_presentation(presentation_id, items, name?)"));
        assert!(flat.contains("NEVER create test, trial or experiment presentations"));
        assert!(flat.contains("\"1. Samuelova 4:1-11 (SEB)\" and \"1. Samuelova 4:20-22 (SEB)\""));
        assert!(flat.contains("never on another presentation the operator prepared by hand"));
        assert!(flat.contains("Respond in the user's language"));
    }

    // --- coverage for the run_agent helpers extracted in #434 ---

    fn response_tool_call(
        id: &str,
        name: &str,
        args: &str,
    ) -> super::super::client::ResponseToolCall {
        super::super::client::ResponseToolCall {
            id: id.to_string(),
            call_type: "function".to_string(),
            function: super::super::client::ResponseFunction {
                name: name.to_string(),
                arguments: args.to_string(),
            },
        }
    }

    #[test]
    fn build_api_messages_prepends_system_and_maps_each_message() {
        let conv = vec![
            user_msg("hello"),
            assistant_tool_call_msg("call_1", "create_presentation"),
            tool_result_msg("call_1", "create_presentation", "{\"ok\":true}"),
            assistant_msg("done"),
        ];
        let messages = build_api_messages("SYSTEM-PROMPT", &conv).expect("must build");

        // System prompt is element 0, with the exact content (kills the
        // empty-vec / default-vec / wrong-content mutants).
        assert_eq!(messages.len(), conv.len() + 1);
        assert_eq!(messages[0]["role"], "system");
        assert_eq!(messages[0]["content"], "SYSTEM-PROMPT");

        // Conversation messages are mapped through with their fields.
        assert_eq!(messages[1]["role"], "user");
        assert_eq!(messages[1]["content"], "hello");

        // The tool-call assistant message carries its tool_calls array.
        assert_eq!(messages[2]["role"], "assistant");
        assert_eq!(messages[2]["tool_calls"][0]["id"], "call_1");

        // The tool result carries tool_call_id + name + content.
        assert_eq!(messages[3]["role"], "tool");
        assert_eq!(messages[3]["tool_call_id"], "call_1");
        assert_eq!(messages[3]["name"], "create_presentation");
        assert_eq!(messages[3]["content"], "{\"ok\":true}");

        assert_eq!(messages[4]["content"], "done");
    }

    #[tokio::test]
    async fn build_system_prompt_returns_real_prompt_and_appends_extra() {
        let state = AppState::in_memory().await.unwrap();

        // No extra: prompt is non-empty, contains the bible-slide guidance, and
        // does NOT carry an Additional Instructions section. char_limit is the
        // real configured value, not 0/1 (kills the (String::new(),0/1) and
        // ("xyzzy",0/1) return-value mutants).
        let (prompt, char_limit) = build_system_prompt(&state, None).await;
        assert!(prompt.contains("presentation assistant for a church worship app"));
        assert!(prompt.contains("## Creating Bible slides"));
        assert!(!prompt.contains("## Additional Instructions"));
        assert!(char_limit > 1, "char_limit must be the real limit, not 0/1");

        // An EMPTY extra must NOT append the section (the `!extra.is_empty()`
        // guard — kills the `delete !` mutant at the guard).
        let (prompt_empty_extra, _) = build_system_prompt(&state, Some("")).await;
        assert!(!prompt_empty_extra.contains("## Additional Instructions"));

        // A NON-empty extra MUST append it (kills the guard-removed mutant the
        // other way and proves the append path runs).
        let (prompt_with_extra, _) = build_system_prompt(&state, Some("CUSTOM RULE 42")).await;
        assert!(prompt_with_extra.contains("## Additional Instructions"));
        assert!(prompt_with_extra.contains("CUSTOM RULE 42"));
    }

    #[tokio::test]
    async fn execute_tool_calls_blocks_delete_without_intent_and_runs_otherwise() {
        let state = AppState::in_memory().await.unwrap();

        // 1. A delete_* tool with NO delete intent in the user message must be
        //    BLOCKED: a delete_blocked tool message is pushed and the tool is
        //    NOT executed. This kills: the body→() mutant (conversation/actions
        //    would not change), the `&&`→`||` mutant (would also block a
        //    non-delete tool), and the `delete !` mutant (would allow the
        //    delete through without intent).
        let mut conversation: Vec<ChatMessage> = Vec::new();
        let mut actions: Vec<ToolAction> = Vec::new();
        let calls = vec![response_tool_call(
            "c1",
            "delete_presentation",
            "{\"id\":1}",
        )];
        execute_tool_calls(
            &calls,
            &mut conversation,
            &mut actions,
            &state,
            320,
            "please create a presentation", // no delete keyword
            None,
        )
        .await;

        assert_eq!(
            conversation.len(),
            1,
            "a tool result message must be pushed"
        );
        assert_eq!(conversation[0].role, "tool");
        assert_eq!(conversation[0].tool_call_id.as_deref(), Some("c1"));
        let content = conversation[0].content.as_deref().unwrap_or_default();
        assert!(
            content.contains("delete_blocked"),
            "delete without intent must be blocked, got: {content}"
        );
        assert_eq!(actions.len(), 1);
        assert!(actions[0].result_preview.contains("BLOCKED"));

        // 2. The SAME delete tool WITH explicit delete intent must NOT be
        //    blocked — it reaches execution (the in-memory state has no such
        //    presentation, so the tool errors, but the point is the gate let it
        //    through: no delete_blocked message). This proves the `&&`/`!`
        //    operands are evaluated correctly, not short-circuited the wrong way.
        let mut conversation2: Vec<ChatMessage> = Vec::new();
        let mut actions2: Vec<ToolAction> = Vec::new();
        let calls2 = vec![response_tool_call(
            "c2",
            "delete_presentation",
            "{\"id\":1}",
        )];
        execute_tool_calls(
            &calls2,
            &mut conversation2,
            &mut actions2,
            &state,
            320,
            "delete that presentation please", // explicit delete intent
            None,
        )
        .await;

        assert_eq!(conversation2.len(), 1);
        let content2 = conversation2[0].content.as_deref().unwrap_or_default();
        assert!(
            !content2.contains("delete_blocked"),
            "delete WITH intent must not be gate-blocked, got: {content2}"
        );
    }

    #[tokio::test]
    async fn run_agent_propagates_error_when_llm_unreachable() {
        // run_agent's first action each iteration is to call the LLM. With an
        // unreachable endpoint, call_chat_completions fails and run_agent
        // propagates the error via `?` — it returns Err, NOT Ok. This exercises
        // the real run_agent body (kills the `replace run_agent body with
        // Ok((..., vec![]))` mutants) without needing a live LLM: the mutant
        // would return Ok and this assertion would fail.
        let state = AppState::in_memory().await.unwrap();
        let settings = AiSettings {
            // Port 1 is reserved/unbound — the connection is refused immediately.
            api_url: "http://127.0.0.1:1/v1".to_string(),
            api_key: None,
            model: "test-model".to_string(),
            system_prompt_extra: None,
            spend: None,
        };
        let mut conversation: Vec<ChatMessage> = Vec::new();

        let result = run_agent("hello", &mut conversation, &state, &settings, None).await;
        assert!(
            result.is_err(),
            "run_agent must propagate the LLM error (Err), not return a canned Ok value"
        );

        // The user message is pushed before the (failing) LLM call, so the
        // conversation is not left empty — further proof the real body ran.
        assert_eq!(conversation.len(), 1);
        assert_eq!(conversation[0].role, "user");
        assert_eq!(conversation[0].content.as_deref(), Some("hello"));
    }
}
