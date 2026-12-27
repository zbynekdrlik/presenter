---
paths:
  - "crates/presenter-ui/src/pages/stream_editor.rs"
  - "crates/presenter-ui/src/components/stream_editor/**"
  - "tests/e2e/stream-editor*.spec.ts"
  - "tests/e2e/stream-presets.spec.ts"
  - "crates/presenter-ui/styles/controls.css"
  - "crates/presenter-ui/styles/stream_editor.css"
  - "tests/e2e/operator-labels-h4.spec.ts"
---

# Stream-graphics WASM operator editor (`/ui/stream`, #713, epic #718)

The editor is a standalone Leptos page (NOT an operator.rs tab). Built layers so
far: #713 v1 skeleton (scene columns + overlay row + activation + add/remove/
rename/reorder). Element CRUD + property panel = #714; preview iframe + assets =
#715. The companion OUTPUT page `/stream/{slug}` is a SEPARATE lane
(`components/stream/**`, `pages/stream_output.rs`, `ws/stream.rs`) — do NOT edit
those from an editor ticket.

The full text of this rule is in `.claude/rules-reference/stream-editor-ui.md`, which is not loaded automatically: before you change this area, grep that file for the topic, or take the line number from the index, and read that section there.

## Index of the full text (line number: section)

- 12: One top row, shared controls, Slovak copy (#875 H4)
- 38: def + events reconciliation (the client model)
- 52: Reuse the GENERIC ws + api layers — no bespoke client
- 63: Reorder wants the FULL id set (base ++ overlay), 422 on a partial set
- 70: Read signals UNTRACKED inside event handlers
- 76: Active highlight via `data-active`, not a `class:` toggle
- 82: CI does NOT clippy `presenter-ui` — but it MUST fmt + compile
- 88: `#[component]` fns are EXEMPT from the function-length gate
- 93: Property panel (#714): ONE draft `RwSignal<StreamElementProps>` + field accessors
- 106: Surface a 422/409 body inline: a refusal of `call` carries the server's words (`ApiError::Refused`)
- 113: Element reorder needs the FULL element-id set (like scene reorder)
- 120: Countdown `timer_id`: fixed 2-timer dropdown, conventional ids 1/2
- 128: Output switcher — design ANY output, `ctx.output_slug` not `DEFAULT_OUTPUT_SLUG` (#785)
- 160: Preview iframe + assets (#715) are RUNTIME-coupled to parallel lanes
- 172: Inline `move ||` is fine for attributes / `<Show when>` — only `<For each>` needs a `let`
- 177: Live preview = a draft-override `postMessage` channel, ONE shared module (#777)
- 197: Forced-scene preview resolves `scene=` by KIND (#1071)
- 208: Downloading an uploaded graphic (#1071)
- 218: Canvas overlay: pointer capture on the container, `page.mouse` emits real pointer events
- 227: Buffered frame numeric field MUST commit on `input`, not only `change`/`blur` (#777)
- 237: Canvas gestures = the pure `gesture.rs` state machine; a drag must never outlive the button (#787)
- 268: Output switch clears `def` first; `reload_def` drops a stale slug's response (#787)
- 276: A late async response must never overwrite a newer local edit — `SelectionIntent` (#787 reopen)
  - 283: An action that SELECTS something when its response lands must release the current selection BEFORE it awaits.
  - 286: It first captures the ticket from `bump_selection()`, and applies its selection only if `selection_is_current(ticket)` still holds.
  - 288: Every selection change bumps the counter: `select_scene`, `close_panel`, `select_element`, `deselect_element`, `delete_element` of the…
  - 292: E2E settle signal after adding an element: wait for `overlayEl(newId)` to have `data-selected="true"`.
  - 296: To reproduce the window, gate the page's `POST /stream/api/scenes/{id}/elements` with `page.route`.
  - 298: The local def must match the operator's own writes (`def_sync.rs`, pure + host-tested). - `save_props` applies the element returned by the…
  - 312: E2E settle signal for "the add decided its selection": the „Prvok pridaný." toast.
  - 315: E2E settle signal after a SAVE: wait for the Save button to have `data-dirty="false"` (`saveFrame`).
  - 317: While a create is in flight nothing is selected, so Escape or an empty-canvas click is a no-op and does not cancel the late auto-select.
- 321: EVERY path that drops the element draft asks first; save errors are tagged (#787 reopen, gaps 2+3)
  - 322: The selection-changing ctx methods live in `selection_intent.rs`, next to the one guard `confirm_discard_draft`.
  - 330: `close_panel()` is the RAW reset, with no question.
  - 335: A declined output switch leaves `output_slug` unchanged, so no option's `prop:selected` re-fires and the `<select>` would keep showing the…
  - 338: `ctx.prop_error` is `RwSignal<Option<PropError>>`.
  - 343: `set_prop_error` / `clear_prop_error_of` live in `prop_error.rs` (an `impl StreamEditorCtx` block next to the pure helpers).
  - 347: E2E for "something is ABSENT after a late response": the settle signal must be one that fires on the buggy code too.
  - 352: E2E for a real 422 on a non-frame field: a text `size_pct` of 5000 (countdown `[data-role="stream-ts-countdown"]…
  - 355: Dialog handling in E2E: an un-handled `confirm()` is auto-DISMISSED by Playwright, which silently aborts a guarded action.
- 359: A `<select>` fed by an async list: `prop:selected` on each OPTION, never `prop:value` (#827)
- 373: Scény | Menovky | Písma tabs (#829): panels stay MOUNTED, URL params are merged
  - 374: `editor_tabs.rs` owns `EditorTab` (ids `scenes|nameplates|fonts`), `initial_tab()` (`?tab=` → localStorage `stream-editor-tab` → Scény)…
  - 379: Any editor URL param goes through `crate::utils::window::replace_url_param(name, value)`.
  - 384: The two editor keys `stream-editor-output` / `stream-editor-tab` are RAW localStorage values (no `presenter:` prefix, no JSON).
  - 388: E2E: the scene body `[data-role="stream-editor"]` is VISIBLE only on the Scény tab.
  - 392: „Prehrať" (nameplate preview) plays in the Menovky tab's OWN preview, `[data-role="stream-nameplate-preview-frame"]`, not in the Scény…
  - 409: Phone width: - the top row `flex-wrap`s (between its groups); - the font `<input type=file>` gets `max-width:100%` (its ~300 px intrinsic…
- 418: Slovak quotes in a TS string: „…" closes on an ASCII `"` (#829)
- 424: Uploaded-family weight picker + Kurzíva (#830)
- 448: Content-transition control = three radios (#834)
- 456: Output bar: create / rename outputs + the OBS URL (#842, `output_manage.rs`)
  - 457: „Nový výstup" asks for a NAME only. `presenter_core::slug_from_name` (`stream/slug.rs`, pure, host-tested) derives the slug: diacritics…
  - 464: A created output is pushed into `ctx.outputs` (sorted by slug, like the server list) BEFORE `switch_output`, then `reload_outputs` confirms…
  - 467: Names are capped at 100 characters on BOTH sides (`maxlength` + `checked_name`; the repository's `output_name` refuses longer ones with…
  - 471: The rename form belongs to the output it was opened for.
  - 475: While a request is in flight, the bar buttons and „Zrušiť" are disabled.
  - 477: Every `StreamConfigChanged` (any output) calls `reload_outputs`, so a second editor sees outputs created or renamed elsewhere.
  - 484: A refusal that arrives after the form was closed (output switched meanwhile) shows as a toast.
  - 485: „Premenovať" PATCHes `{name}` only. The slug NEVER changes, so Companion buttons (they store the slug, default `stream`) and OBS sources…
  - 488: The OBS URL is a read-only input that stays fully selected on every click: `focus` selects (first click / Tab), `mousedown` on the ALREADY…
  - 495: `slug_from_name` pulls the NFD tables of `unicode-normalization` into the WASM bundle: +50.8 KB (0.9 % of 5.6 MB, measured dev vs prod…
  - 498: `components/stream_editor/mod.rs` is at ~680 production lines (800 = warning; #855 moved the output list / switch methods to…
  - 501: Live check on SNV/PP: never press „Vytvoriť" with a fresh name.
  - 505: E2E `stream-editor-outputs.spec.ts`: create (preview, selected, `?output=`, URL, server name), duplicate refused inline, rename (prefilled…
  - 510: Delete an output (#855, `output_manage.rs`)
    - 511: „Zmazať výstup" (`stream-output-delete`) opens an INLINE confirmation, not `window.confirm`: a `ManageMode::Delete` of the same…
    - 517: Not deletable from the UI
    - 523: Success (`drop_output`): drop the output from `ctx.outputs`, move to the FIRST remaining output of the list (`next_output_after_delete`)…
    - 527: The dirty-draft question comes BEFORE the request
    - 533: A path that leaves an output because it NO LONGER EXISTS uses `enter_output`, never `switch_output`:
    - 537: `reload_outputs`, `switch_output` and `enter_output` live in `output_switch.rs` (split out of `mod.rs` in #855, #742 pattern…
    - 539: A refusal is a toast and the output stays (`refusal_message(ManageMode::Delete, …)`; the create/rename-only 409 / 422 texts are guarded…
    - 542: The server's `delete_output` broadcasts NOTHING for an editor-deletable output, so a second editor on the deleted output only finds out at…
    - 547: E2E (`stream-editor-outputs.spec.ts`): a real-UI delete (confirmation text, Zrušiť, Escape, Zmazať → gone from the bar and…
    - 557: CSS: a long output name must shrink the header select (`max-width:100%; min-width:0` on `__header-nav`, `__output-select` and its `select`…
    - 561: Live check on SNV/PP: never press „Zmazať" on a real output
- 565: Playback form (#843, `playback_fields.rs` + pure `playback_status.rs`)
- 590: Preset bar (#1022, `preset_bar.rs`)

<!-- rules-split 28408f03 333866ca bbb19af7 9ce6bc9e 37f7eb25 9dc9b1aa 00042ef8 365e42c7 3e906a77 928ecc7f 48aca1ec 4f981c0c ff3074df 88d4badd 9a2597b2 dc634b8d 9a4e4c4d c3d42d25 fad6d82d 976f09c9 9becc532 80ac5bd0 0c0f63b1 219bb942 475b317e 21105c71 b9ee42ff 54fa1d0b a1801243 8f443e1e 8acc1662 58b2de62 -->

## Newest sections, in full

## Output bar: create / rename outputs + the OBS URL (#842, `output_manage.rs`)

[… the earlier parts of this section are in the reference file]

- `slug_from_name` pulls the NFD tables of `unicode-normalization` into the WASM bundle: +50.8 KB
  (0.9 % of 5.6 MB, measured dev vs prod 2026-10-12). Accepted; a hand-written fold table would
  save that if the bundle size ever matters.
- `components/stream_editor/mod.rs` is at ~680 production lines (800 = warning; #855 moved the
  output list / switch methods to `output_switch.rs`). Move something into a sibling module (the
  #742 split pattern) BEFORE it nears 800 again.
- **Live check on SNV/PP: never press „Vytvoriť" with a fresh name.** The duplicate refusal
  only fires for a name or slug that already exists, so a "test" name creates a real output, and
  deleting prod data needs the owner (2026-10-12: a check created „Stream 2" / `stream-2` on SNV).
  Check the preview, the prefill and a duplicate ("strih"), then Zrušiť.
- E2E `stream-editor-outputs.spec.ts`: create (preview, selected, `?output=`, URL, server name),
  duplicate refused inline, rename (prefilled, option text, slug + URL unchanged), the rename form
  closes on an output switch, a click selects the whole URL, an empty rename is refused, 360 px no
  horizontal overflow with the form open.

### Delete an output (#855, `output_manage.rs`)
- „Zmazať výstup" (`stream-output-delete`) opens an INLINE confirmation, not `window.confirm`: a
  `ManageMode::Delete` of the same `OutputForm` (one mode signal, so it closes on an output switch,
  on Escape and when Nový / Premenovať opens). Roles: `stream-output-delete-confirm` (box),
  `-delete-name` / `-delete-url` / `-delete-effects` (the question with the name, the OBS address,
  what goes with it) and `-delete-confirm-yes` / `-delete-confirm-cancel`. „Zrušiť" is focused on
  open, so Enter cancels. It is NOT a `<form>`: only the name form submits on Enter.
- **Not deletable from the UI** (`delete_blocked`, pure + host-tested): the seeded `stream` output
  (`DEFAULT_OUTPUT_SLUG`: Companion's stream commands default to it, so deleting it silently breaks
  every such button) and the last output (the editor needs one to show). The button is `disabled`,
  its `title` carries the reason (a disabled button shows no tooltip on a phone: accepted). The
  server DELETE stays unrestricted for scripted cleanup. This is the one legitimate use of
  `DEFAULT_OUTPUT_SLUG` besides the default value; every output-scoped call still reads `ctx.slug()`.
- Success (`drop_output`): drop the output from `ctx.outputs`, move to the FIRST remaining output
  of the list (`next_output_after_delete`) through `StreamEditorCtx::enter_output` (the switch body
  split out of `switch_output` in #855: persist, `?output=`, `close_panel`, def reset, refetch),
  then `reload_outputs` confirms. An editor that was moved elsewhere meanwhile stays put.
- **The dirty-draft question comes BEFORE the request** (`confirm_discard_draft` in
  `submit_delete`): the draft dies with the output, and declining must keep the output. Once it is
  answered, `submit_delete` calls `ctx.close_panel()` BEFORE awaiting (the #787 rule), so no draft
  stays editable during the request and nothing typed meanwhile is dropped silently. After the
  DELETE `enter_output` asks nothing, so the operator is never asked twice. Cost: a refused
  (non-404) DELETE has already closed the panel.
- **A path that leaves an output because it NO LONGER EXISTS uses `enter_output`, never
  `switch_output`:** a declined question would leave the editor on a deleted output. That covers
  the delete itself, a 404 on it (`drop_output`, no second question), and the `reload_outputs`
  fallback (#827). `switch_output` stays the guarded path for operator choices.
- `reload_outputs`, `switch_output` and `enter_output` live in `output_switch.rs` (split out of
  `mod.rs` in #855, #742 pattern: `enter_output` is `pub(super)`). `mod.rs` is ~728 production lines.
- A refusal is a toast and the output stays (`refusal_message(ManageMode::Delete, …)`; the
  create/rename-only 409 / 422 texts are guarded out). A 404 (another operator was first) is the
  same toast, but the output IS gone, so it is dropped from the bar like a success.
- The server's `delete_output` broadcasts NOTHING for an editor-deletable output, so a second
  editor on the deleted output only finds out at its next list reload / failed request. (#870:
  deleting `stream`, which the UI blocks, publishes `StreamNameplatesChanged` for Companion's slot
  labels. Never widen that to every output: the editor would refetch the deleted output's plate
  list and log a 404 that the real-404 E2E below counts.)
- E2E (`stream-editor-outputs.spec.ts`): a real-UI delete (confirmation text, Zrušiť, Escape,
  Zmazať → gone from the bar and `/stream/api/outputs/{slug}/def` 404, editor on the first
  remaining output, survives a reload), `stream` disabled with the tooltip and the button follows
  the select, a REAL 404 (the output deleted via `page.request` first) = error toast + re-sync
  with exactly that one console line collected apart by its URL (never a mocked non-2xx in a
  zero-console spec; `openEditorSettled` waits for the editor's own def / plate-list mount reads
  first, so none of them races the behind-the-back delete), the dirty-draft order (decline keeps
  output + edit, accept = exactly one question per click), 360 px no overflow with a ~90-character
  unspaced name in the header select and the confirmation open. `GET /stream/{slug}` is the WASM
  shell and answers 200 for any slug, so only the def endpoint proves a delete.
- CSS: a long output name must shrink the header select (`max-width:100%; min-width:0` on
  `__header-nav`, `__output-select` and its `select`; measured 74 px overflow at 360 px without),
  and the confirmation body wraps anywhere. The shared `:hover` rules skip `:disabled`
  (controls.css), so a disabled / busy button never lights up.
- **Live check on SNV/PP: never press „Zmazať" on a real output** — deleting prod data needs the
  owner. Check the disabled `stream` button + tooltip, open the confirmation on a throwaway
  output the owner named, then Zrušiť.

## Playback form (#843, `playback_fields.rs` + pure `playback_status.rs`)
- The kind wiring follows "Adding a new element KIND" (stream-graphics.md): `+ Prehrávanie`
  (`stream-add-element-playback`), `kind_label_sk` "Prehrávanie", `default_element_props("playback")`
  BEFORE `_ => Verse` (empty link, centred 50 %×50 % box, contain, 5 s, muted, `Fade{300}`), the
  frame / opacity / transition accessor arms, and the `TransitionFields` guard widened to playback.
  Opacity reuses `PercentInput` because `read_opacity` now covers playback.
- The link is a `Memo` over the draft: the status Effect re-runs only when the LINK changes, not on
  every frame drag or keystroke elsewhere. An unusable link gets a Slovak inline hint
  (`stream-playback-link-error`, `link_problem` per `DriveLinkError`) and NO request at all — a
  GET of a bad link would 422 and log `Failed to load resource` in a zero-console spec.
- Status (`stream-playback-status`, `data-state` = loading | syncing | error | synced | unsynced):
  `N fotiek / M videí, synchronizované HH:MM` (Slovak plurals 1 / 2–4 / 5+, local time via
  `chrono::Local`). It polls while `should_poll` (syncing, or a saved link the worker has not
  reached — the save's `StreamConfigChanged` pass starts after a 2 s debounce, so the first status
  after Save is still "unsynced"), backing off 2 s → 5 s → 15 s (`poll_delay_ms`) and NEVER giving
  up (review finding: a fixed 60-poll cap left a slow sync stuck on "Synchronizujem…"). The status
  Effect also tracks a `Memo` of `ctx.def`'s `config_revision`, so every Save reloads it (a new
  link clears the line, a new revision keeps it while reloading). A request counter drops a late
  response for an older link and ends an older poll chain.
- „Obnoviť" (`stream-playback-refresh`) POSTs `{url}` to `/stream/api/playback/refresh`; the
  server syncs that folder even before the element is saved and marks it `syncing` at once.
- E2E (`stream-playback.spec.ts`, editor test): invalid / file link → inline hint and no status;
  folder link → status; Save → props in the def; status reaches `synced` with
  "2 fotky / 1 video"; Obnoviť → the mock serves one more listing.

## Preset bar (#1022, `preset_bar.rs`)
- `ctx.preset` = the preset being EDITED (never what is on air), `ctx.presets` the list
  (`StreamPresetsChanged` reloads it). Picking a preset goes through the dirty-draft guard, clears
  `def` and refetches `def?preset=<id>`; `data-preset-id` on `[data-role="stream-editor"]` is the
  E2E settle signal after a pick.
- Only „Prepnúť všetky výstupy" (confirm) puts a preset on air. While the edited preset is not on air
  the „Naživo" toggles and „Vyčistiť" are disabled, `StreamState` events are NOT applied to `active`
  (the def shows the preset's remembered look), and scene create / reorder send `presetId`.
- A linked scene (`sharedFrom`) shows „zdieľaná z …" and offers „Upraviť samostatne" / „Odobrať z
  predvoľby" instead of rename / „Upraviť prvky" / delete; an own copy (`forkedFromSceneId`) also
  „Znova zdieľať". Deleting an own scene names the presets that link it (`sharedWith`).
- E2E `stream-presets.spec.ts`: an edit in an off-air preset must leave the OBS page's scene NODE
  connected (a rebuild = blink); an edit of a scene on air disconnects it (proof the OBS page followed).
- `None` (before the list) and the active preset's id are the SAME def (`same_preset_def`): the
  first preset list must not refetch, and a def read for `None` stays valid once the id is known.
  Otherwise a list landing before the outputs list reads `gone/def?preset=N` for a missing output
  (the #827 fallback test's third 404; E2E holds the outputs list to force that order).
