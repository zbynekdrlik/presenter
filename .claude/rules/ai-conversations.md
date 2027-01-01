---
paths:
  - "crates/presenter-server/src/ai/conversations.rs"
  - "crates/presenter-server/src/router/ai.rs"
  - "crates/presenter-server/src/router/ai_tests.rs"
  - "crates/presenter-server/src/router/ai_conversation_tests.rs"
  - "crates/presenter-ui/src/pages/ai/**"
  - "tests/e2e/wasm-ai-chat.spec.ts"
  - "tests/e2e/ai-conversation-per-browser.spec.ts"
---

# AI chat: one conversation per browser (#1076)

**Why:** on SNV (13.12.2026) two people prepared Bible presentations with the AI at once. The
chat was ONE server-wide conversation, so each saw the other's turns and the model replaced the
slides of the other person's presentation.

- **Every AI call names its conversation.** `POST /ai/chat` + `POST /ai/clear` carry
  `conversationId` in the JSON body, `GET /ai/conversation` as `?conversationId=`. Missing or not
  8–64 of `[A-Za-z0-9_-]` = **422**. There is NO shared fallback: a caller that forgets the id
  gets an error, never someone else's history. A new caller (a spec, a tool) sends its own fixed id.
- **The prompt's beginning never changes (#1213):** the lists of what the church has stand at its end
  (`agent.rs::format_system_prompt`), because the provider gives an unchanged beginning for a tenth of the price. A new
  live value goes there too, never into `INSTRUCTIONS`.
- **The browser's id** = `api::ai::conversation_id()`: a UUID v4 in `localStorage`
  (`presenter:aiConversationId`, through the non-throwing `state/session.rs`), else one per page
  load. A Playwright `page` is a fresh context = a fresh id, so specs never need a reset.
- **Server (`ai/conversations.rs`):** a map of 32 conversations behind a tokio `Mutex`; a new id
  evicts the slot used the longest ago (a use counter, never a clock: two uses never tie) that no
  request or turn holds (`Arc::strong_count == 1`). With every slot in use the map grows past the
  cap (WARN) — never drop a running turn. A read never CREATES a conversation (`get`).
- **One turn at a time per conversation:** `Conversation::begin_turn` returns a `Turn` that holds
  the turn lock from the idle check (#665, per conversation) to `Turn::finish`; the agent works on
  a copy that `finish` stores — safe because only a `Turn` writes (the fields are private).
  `GET /ai/conversation` reads the committed messages (`messages()`) and never waits for a running
  turn (a page load must not hang behind a 60-s turn).
- **Clear empties the conversation in place and bumps its generation**: a turn still running
  drops its messages at `finish` (they never come back), and the next turn still waits for it —
  never remove the entry (a fresh one would let two turns of one browser run at once).
  `/ai/clear` reads its body itself, so no body / no content type = the same 422 as `{}`.
- **Rollout:** a page still running the old WASM after a deploy gets 422 on chat / clear until it
  reloads (no fallback, on purpose).
- **Logs:** the spawned turn runs in the `ai_chat{conversation=<first 8 chars>}` span, so every
  agent line carries it (a `tokio::spawn` does not inherit the request span); start, idle clear,
  eviction and clear log INFO (a dropped turn after a clear too).
- **Tests:** `router/ai_conversation_tests.rs` (isolation, clear, two concurrent turns, 422) and
  `ai-conversation-per-browser.spec.ts` (two browser contexts, reload, clear). Tests that seed a
  conversation go through `state.ai_conversations().get_or_create(&id)` + `Conversation::seed` (test seam).
