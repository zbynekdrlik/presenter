---
paths:
  - "crates/presenter-server/src/ai/conversations.rs"
  - "crates/presenter-server/src/router/ai.rs"
  - "crates/presenter-server/src/router/ai_tests.rs"
  - "crates/presenter-server/src/router/ai_conversation_tests.rs"
  - "crates/presenter-ui/src/api/ai.rs"
  - "crates/presenter-ui/src/pages/ai.rs"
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
  gets an error, never someone else's history. A new caller (a deploy gate, a spec, a tool) sends
  its own fixed id (the deploy gates use `deploy-ai-check`).
- **The browser's id** = `api::ai::conversation_id()`: a UUID v4 in `localStorage`
  (`presenter:aiConversationId`, through the non-throwing `state/session.rs`), else one per page
  load. A Playwright `page` is a fresh context = a fresh id, so specs never need a reset.
- **Server (`ai/conversations.rs`):** a map of ≤ 32 conversations behind a tokio `Mutex`; a new id
  evicts the slot used the longest ago (a use counter, never a clock: two uses never tie) that no
  turn holds. Never return a conversation from a read (`get` never creates).
- **One turn at a time per conversation:** the spawned turn holds `Conversation::turn` from the idle
  check (#665, per conversation) to the store; the agent works on a copy that is stored at the end —
  safe because only the turn holder writes. `GET /ai/conversation` reads the committed messages and
  never waits for a running turn (a page load must not hang behind a 60-s turn). Clear removes the
  conversation from the map; a running turn finishes into the forgotten one.
- **Logs:** the spawned turn runs in the `ai_chat{conversation=<first 8 chars>}` span, so every
  agent line carries it (a `tokio::spawn` does not inherit the request span); start, idle clear,
  eviction and clear log INFO with the same prefix.
- **Tests:** `router/ai_conversation_tests.rs` (isolation, clear, two concurrent turns, 422) and
  `ai-conversation-per-browser.spec.ts` (two browser contexts, reload, clear). Tests that seed a
  conversation go through `state.ai_conversations().get_or_create(&id)`.
