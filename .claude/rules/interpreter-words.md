---
paths:
  - "crates/presenter-core/src/listen/transcript.rs"
  - "crates/presenter-core/src/listen/transcript/**"
  - "crates/presenter-core/src/listen/ws.rs"
  - "crates/presenter-server/src/listen/soniox/wire.rs"
  - "crates/presenter-server/src/listen/soniox/config.rs"
  - "crates/presenter-server/src/listen/transcript_hub.rs"
  - "crates/presenter-persistence/src/repository/listen_transcript.rs"
  - "crates/presenter-ui/src/components/interpreter/transcript.rs"
  - "crates/presenter-ui/src/components/interpreter/words.rs"
  - "crates/presenter-ui/src/state/interpreter_words.rs"
  - "crates/presenter-ui/src/pages/interpreter.rs"
  - "tests/e2e/interpreter-words.spec.ts"
  - "tests/e2e/fake-soniox.ts"
  - "tests/e2e/fixtures/listen/soniox-translation.jsonl"
---

# Tap-a-word: the tapped word's sentence in Slovak (#852, owner 07.12 + 08.12.2026)

Owner: the interpreter page shows ONLY the original English transcript (no running Slovak
suggestion, no EN / SK toggle); a word he does not know he taps, and the right column shows the
translation. Main 08.12: no LLM for it — Soniox's own one-way translation in the SAME stream.

- **Config:** `translation: {"type": "one_way", "target_language": "sk"}` (`wire::TRANSLATION_TARGET`)
  on every session unless `PRESENTER_LISTEN_SONIOX_TRANSLATION` is `off` / `0` / `false` / `no`
  (`SonioxEnv::translate`, unset = on, an unknown value = on + WARN). The live provider check sends
  the same start message. It costs more per hour (owner: ~$0.18 vs $0.12) and rides on every
  transcribed handheld: the env is the off switch.
- **Wire facts (measured 08.12.2026, `docs/listen-providers.md`):** translated tokens are FINAL,
  have no times, `translation_status: "translation"`, and follow their final originals run by run
  (~50 ms); `finalize` answers the last translation before `<fin>`. Never treat a translated token
  as a word of the transcript: the session machine (`machine/reports.rs`), the language window
  (`language.rs`) and the onset skip it; only the assembler reads it.
- **Alignment = per SEGMENT, never per word** (core `listen/transcript.rs`): a segment = the final
  originals since the last translation token; a sentence's translation = the translations of every
  segment that touched it (a segment running into the next sentence gives its text to both). A
  sentence closing while its last segment is untranslated is HELD (in order, ≤ `HELD_MAX`) until the
  segment's translation ended (the next final original, a marker, `flush`) or a word
  `HOLD_MAX_MS` (3 s session) after its end arrives. A session that never sent a translation never
  holds. Non-final translation tokens are ignored. A spoken `translation_status: "none"` token
  (`AsrToken::untranslated`) joins no segment, so its sentence never waits. A segment belongs to ONE
  connection (`segment_connection`): a final of another connection or `connection_ended` of its own
  ends it WITHOUT its translation (a dead connection's never comes; a draining connection's late
  translation is dropped, never put on the new connection's words).
- **Carried:** `ClosedSentence` / `TranscriptSentence.translation`, `TailText` /
  `TranscriptTail.translation` (the open sentence's so far) + `TranscriptTail.startMs` (= the closed
  sentence's `startMs`, how a tap in the tail finds its sentence later). Wire fields are
  `#[serde(default, skip_serializing_if = "Option::is_none")]` (an older server / page). Stored in
  `listen_transcript.translation` (migration `m20261208_000001_listen_transcript_translation`,
  nullable, idempotent ADD COLUMN), so a restart's seed keeps them. The hub clears the stored
  tail's translation + start when the sentence closes, like its text.
- **UI:** every word of a sentence / the tail is a `transcript-word` span (`state::interpreter_words::word_runs`:
  starts with a letter; numbers like "3:16" are not words) with `data-at` = its byte offset in the
  WHOLE sentence (a place `<mark>` or the final / live boundary may cut a word into two spans);
  ONE click listener on the list (`tapped_word`) reads `data-at`, takes the whole word there
  (`word_at`) and the holder's `data-id` or `data-mic` + `data-start`. Never a DOM word INDEX:
  the spans and `word_runs` over the whole text count differently where a word is cut. The card (`components/interpreter/words.rs`, `PREKLAD VETY`, top of the side column,
  visible also while he reads, portrait grid area `words`) keeps ≤ 3 taps (`remember`), the newest
  large; `resolve` follows a tail tap to its closed sentence by mic + start (not found yet = the
  sentence is held for its translation → `open`, "Prekladá sa…"). The tapped word is marked only
  in the ENGLISH sentence and only when the word starting at that offset is still that word
  (`mark_tapped`) — never a Slovak word. States: `done` / `open` (more may come) / `pending` ("Prekladá sa…") /
  `none` ("Táto veta nemá preklad.").
- **Tests:** assembler `listen/transcript/tests.rs` (hand-written tokens, never a sermon log),
  `wire` / `config` tests for the config, the repo's migration test, UI host tests in
  `state/interpreter_words.rs`, E2E `interpreter-words.spec.ts` through the REAL server with the
  scripted fake Soniox (`soniox-translation.jsonl`, `translation_status` per token; the fake sends
  translations only to a stream that asked for them).
