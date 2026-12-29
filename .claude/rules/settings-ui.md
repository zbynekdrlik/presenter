---
paths:
  - "crates/presenter-ui/src/pages/settings/**"
  - "crates/presenter-ui/styles/settings.css"
  - "crates/presenter-ui/styles/settings_lists.css"
  - "tests/e2e/settings*.spec.ts"
  - "tests/e2e/operator-settings-native.spec.ts"
  - "tests/e2e/operator-labels-h4.spec.ts"
---

# Settings tab — form CSS system + inline list editor (#819)

## One form system — never restyle `.settings__form-row` for one card

`settings.css` has exactly ONE `.settings__form-row`: a caption above its input (6 px),
fields in `grid-template-columns: repeat(auto-fit, minmax(180px, 1fr))`, 12 px gaps,
`align-items: end`. Modifiers: `--connection` (Label | Host | narrow 110 px Port),
`--port-middle` (Host | Port | Library), `--inline` / `--single` (flex, auto-width
items: a checkbox, a `--tiny` number input, buttons).

The #819 "huge gaps" bug was a SECOND, global `.settings__form-row { flex-direction:
column }` added for the Video Sources form: every label's `flex: 1 1 220px` became a
220 px HEIGHT (Companion card 720 px, tab 8452 px). A card that needs a different
field layout gets its OWN class (Video Sources: `.settings__ndi-field`), never an
override of the shared one.

A class in the markup needs a rule, and a rule needs markup: when you delete a CSS
rule, grep `src/pages/settings/` for its class and drop it there too, and never add
a class without CSS. The status and badge modifiers are built in code
(`format!("settings__status--{}")`): grep for the stem before calling one dead.

## The look is the operator's (#1142 step 8), Slovak copy (#875 H4)

- A section is its name and what it is for on the left, its content on the right (from 1000 px of
  width; narrower, one above the other). Sections are parted by a line, not by frames; what belongs
  together lies on one surface (`--panel`), its rows parted by lines.
- Buttons, fields and one-of-a-few choices are the parts of wstack-look: `ws-button` (`go` = what
  the form is for, `ws-quiet` = in a row, `settings__delete` = takes something away), `ws-field`,
  `ws-modes`. Something that is on or off is a `ws-button` with ONE label, `aria-pressed` and
  `data-state="on|off"` („Aktívny", `video-source-active`). No look of a button in the settings'
  own sheets. The one exception is the chip of a discovered NDI name (`settings__discovered-name`).
- wstack-look's own rules come after ours with the same weight: a margin or a width for a part
  needs a selector that says more (`.settings-layout .settings__form-row--inline > *`).
- No colour is written as a number: the theme's variables (`theme.css`), so both themes work.
  Secondary text is `--muted`, trouble `--warn`; red is only for taking away and a failed save.
- Every label is Slovak, in sentence case. The copy lives with its card (`CardText`, the form's
  labels, `row_status.rs`). A server state token stays the `data-state` / CSS modifier; its TEXT is
  `row_status::state_label` (an unknown token is shown capitalised). A count takes its form from
  `utils/text.rs` (`plural`, `counted`), the one place for it in the whole interface. Server text
  (an error tail, `HTTP 500: …`, adb / pipeline errors), host labels and addresses, NDI names and
  the clip-name tokens stay as they come.
- The Resolume button is „Načítať klipy" (`host-refresh-mapping`); the card hint and the
  operator chip's `MISSING_CLIPS_HINT` name it the same way.
- `operator-labels-h4.spec.ts` pins the labels and the sizes (operator panel + standalone page).

List rows, status badges and the inline editor live in `settings_lists.css`. A new status state
needs its `.settings__status--<state>` colour there. Both sheets belong to the programs `operator`
and `settings` (`programs.json`).

## Row text contrast: at least 4.5:1 (#819)

`--muted` on `--panel` keeps it in both themes (5.4:1 blue, 5.7:1 turquoise). A disabled row says so
with the colour of its name and its status, never with `opacity`: that once took the warning and
the secondary text below 4.5:1.

## List cards: `list_card::ListCard` + `host_editor::ListEditor<F>` over an `EditorForm`

The list cards are thin (Resolume, Android; from #852 C1b-6 the listening
microphones). Each implements `CardItem` for its DTO (id, key, label, `address()`,
`values()` for the editor, optional `timestamps()`, status, and the `list` /
`save` / `delete` API calls as `async fn`s), gives a `static CardText<Form>` (ALL
copy — buttons, delete question, tooltips, editor texts — plus the form's config),
and builds the card-specific row parts (`RowParts`: status badge + aside, meta
lines, warning, extra buttons). What the editor edits is the card's `EditorForm`
(#852 C1b-1): `connection_form::ConnectionForm` (label / host / port
/ "Enabled", config `ConnectionSpec`) for the connection cards. A new kind of item
gets its own `EditorForm` (values, `validate`, `render_fields`), never fields
bolted onto `DraftValues`; `host_editor.rs` holds only the shared editor (state machine,
`render_editor`, focus), and form-specific copy lives with its form (the connection cards' lock
tooltips are in `connection_form.rs`).
Everything else is shared: put a new list behaviour or guard in `list_card.rs` /
`host_editor.rs`, never in one card. A failed save / delete line is
`failure_text` (the server's own message for `ApiError::Refused` / `NotFound`).

- The editor `<form>` is `novalidate` (#852): every form's own `validate` answers an empty
  field in the message line; a native `required` bubble would block the submit and the line
  would stay empty. Keep `required` / `aria-required` on the inputs for assistive tech.
- **Edit** renders the editor IN the row; "+ Add …" renders it as the first `<li>`
  (`<role>-new-item`). `EditTarget` = Closed / New / Item(id). The draft lives at
  CARD level (`ListEditor`), outside the keyed rows, so a poll can never reset typing.
- What a stage TV opens is never asked for (#879): the server launches the Presenter Stage
  app, `launchComponent` is optional in the API (create = ours, update = the stored one stays).
- Field `data-role`s (`host-label`, `android-label`, …) and the message ids
  (`resolume-form-status`, `android-form-status`) stay unique ONLY because one
  editor per card is open. Keep it that way, or the #459 aria-describedby specs
  break.
- Every list fetch goes through `ListCard::fetch`, the only writer of the private
  `items` signal; cards read it through `items()` (a `ReadSignal`).
  - It is numbered by `list_sync::ResponseOrder`, so a poll sent before a save and
    landing after the save's reload is dropped instead of reverting the row.
  - It calls `forget_missing`. When the open editor's row was deleted elsewhere,
    the editor closes, the toast `CardText.removed_elsewhere` („Toto pripojenie
    medzitým niekto odstránil.") says why, and focus goes to "+ Add" (once the save
    settles, if one of that row is in flight).
- Save flow (`ListCard::save`): `begin_save` (no editor / busy / invalid → `None`),
  `mark_saving`, request, on success reload the list, THEN `finish_save`. A failed
  request goes straight to `finish_save`, with no reload; a row deleted elsewhere is
  closed by the next list fetch's `forget_missing` (normally the 5 s poll), save in
  flight or not. `finish_save` re-enables Save last (a held Enter must not POST
  twice) and closes, or on failure shows the error, only if the save's ticket still
  matches the editor: same open generation AND same target (`save_is_current`,
  unit-tested); otherwise the card toasts the error.

## Microphones card "Počúvanie" (#852 C1b, #933)

`listen.rs` (the poll, the recorder switch), `listen_mics.rs` (the device line and the four read-only rows)
and `listen_transcription.rs` (the paid transcript) share ONE `GET /listen/status` poll. There is nothing
to add or edit: what feeds a channel is patched in Dante.

The poll and the recorder:
- One `GET /listen/status` poll every 2 s (`start_status_poll`), numbered by
  `ResponseOrder`. `tick(visible, holds_status)` decides each tick (pure, unit-tested):
  the card is on screen (`offsetParent`) → fetch; hidden → fetch NOTHING and drop the
  status it held (the operator mounts Settings at its first opening, #850 S8, and then keeps
  it under `display: none`, so an hours-old "prijíma" or a checked switch would greet whoever reopens Settings;
  the badges read "—" until the first visible tick). Dropping also numbers a request
  nobody sends, so an answer still in flight is discarded. After 2 failed polls in a
  row the status is `None` too (`video_sources::is_stale`, one console warn when it
  goes stale): every badge shows "—" and the lines are empty rather than old numbers.
  The status never enters a row's key; a row reads its own mic through `Memo`s over
  the one signal.
- The recorder switch "Nahrávať dnes" is a checkbox bound to a `Memo<bool>` of
  `recorder.enabled` ONLY (`prop:checked`), so a poll that changes bytes or files
  never re-renders it. It PUTs `/listen/recorder`; once the PUT is answered the box
  shows what the server stored (`enabled_for.is_some()`), a failed PUT restores the
  state from before the click, and the next fetch confirms. It is disabled with no
  status, and when it is off and the box has no microphones — an ON
  switch always stays switchable off. With no status it is `indeterminate`
  (`prop:indeterminate` on a `Memo<bool>`) and the line says "Stav nahrávania nie je
  známy." — a disabled, unchecked box must never read as "not recording". The
  retention in its text is core's `RECORDING_RETENTION_DAYS`, not a copy.
- Badges reuse the existing `.settings__status--<state>` modifiers (`live`,
  `not-broadcasting`, `error`, `checking`, `unknown`); add none for the card.
- The E2E plays a tone into the first microphone (`tests/e2e/test-mics.ts`), waits until the status shows > 16 000 recorded bytes BEFORE it
  switches off, then reads the WAV header from the temp folder. A stall on a loaded
  runner can split the recording: assert ONE day folder and ≥ 1 file, check every
  header against its file, and compare the status's last `file` / `bytes` with THAT
  file's data size — never `toHaveLength(1)` on the files. Waits use the config's
  expect timeout, no per-assertion `timeout` overrides.
- Two more tests cover the poll. The failing poll serves a MALFORMED 200
  (`body: "not-json"`), never a mocked non-2xx — Chrome logs its own
  `Failed to load resource` line for those (ui skill #598) — and sees the badge,
  lines and switch fall back to unknown / indeterminate, then recover; exactly ONE
  console line may match the stale warn (`listen status poll failed 2x in a row`),
  then `toEqual([])` on the rest. The operator test opens `/ui/operator/settings`,
  switches to Worship (the card is hidden, its badge becomes `unknown`, no
  `/listen/status` request over more than one 2 s tick), then back to Settings with
  the first answer held by `page.route`: the card still claims nothing until it
  arrives.

## The editor's guards: `trigger_lock` (pure, unit-tested)

Every row's Edit and "+ Add" read `ListEditor::trigger_lock(target)` through a
`Memo`. It sets `prop:disabled`, `data-lock` and the tooltip. `open()` checks the
same lock, so a locked trigger can never open the editor:

- **`saving`** — a save is in flight (`busy`). Every trigger is locked, Cancel is
  disabled and Escape is ignored (`ListEditor::cancel`). The late result can then
  never land on a different editor.
- **`unsaved`** — the draft differs from what the editor was opened with (the
  `dirty` Memo: the form's current `Values` != `loaded`, every field). Every OTHER trigger is locked, with the card's
  `EditorSpec.unsaved_title` („Najprv ulož alebo zruš otvorenú úpravu", the same on
  every card). Typing the stored value back unlocks again.
- **`open`** — the trigger's own editor is already open ("+ Add" while adding).
- A clean editor locks nothing: Edit on another row switches in one click.

Focus:
- Label is focused once per open (`take_first_focus`, `takes_focus`). The editor
  remounts when its row is re-keyed, for example by an edit in another tab, and a
  remount must not pull the caret back to Label.
- On close, focus returns to the row's Edit button or to "+ Add" via
  `focus_on_close`, but only when it fell back to `<body>`: the save's close is
  async, and the operator may already be typing elsewhere.
- `focus_on_close` takes the request only while `trigger_lock(target)` is `None`
  (a disabled button ignores `focus()`). The lock is tracked, so the Effect re-runs
  when a save settles: a row deleted elsewhere mid-save gets "+ Add" focused then.
- It defers `el.focus()` with `spawn_local`, so the focus runs after the render
  effects the same change already queued (the button's `disabled`, the editor's
  removal). A newly woken Effect is NOT ordered against them. Keep both the gate
  and the deferral; neither is redundant.

## Row `<For>` key: id + the fields the row shows or edits — never status, never `updated_at`

Status, latency, warnings and Updated/Created are read through per-row `Memo`s
(`ListCard::render_row`). Do NOT key on `updated_at` for Resolume: the #564
port-drift writer (`update_resolume_host_active_port`) bumps it in the background,
which rebuilt the row mid-edit. `resolume.rs` / `android.rs` keep `row_key` (used
by `CardItem::key`) with unit tests for this.

## E2E: race guards are tested with `page.route`

`settings-inline-edit.spec.ts`:
- To test "slow response lands last", hold one GET: call `route.fetch()` at once
  (that captures the pre-save body), wait for a test promise, then
  `route.fulfill({ response })`. A `MutationObserver` on the list records any
  transient old label. Without it, a stale list that the next poll corrects would
  pass.
- Hold the save's PUT the same way (`route.continue()` after the checks) to assert
  the `saving` locks.
- Fulfil or continue with the REAL answer, never a mocked non-2xx: Chrome logs
  `Failed to load resource` for it and the zero-console assertion fails (ui skill
  #598). When a real non-2xx IS the behaviour under test (the mid-save delete spec:
  the held PUT reaches a server without the row and gets a 404), keep it and
  count-assert exactly that one `Failed to load resource … 404\b` line, then
  `toEqual([])` on the rest (ui skill #718).
- Delete through `page.request`, which is not routed and does not log to the console.

## Measuring layout (E2E and live checks)

- `.settings-layout` is the page's scroll container (`height: 100%;
  overflow-y: auto`, so overflow-x computes to `auto`). It absorbs every overflow:
  `document.documentElement.scrollWidth` stays at the viewport width even when the
  page scrolls sideways. Measure `.settings-layout`'s `scrollWidth` vs
  `clientWidth`.
- The bundled Inter font uses `font-display: swap`. Read every rect you compare in
  ONE `page.evaluate` after `await document.fonts.ready`. Two `boundingBox()`
  calls can straddle the swap and mix two layouts (a false red measured: gap 6 px,
  centres 3 px apart).
- Phone widths (the standalone page, `operator-settings-native.spec.ts` checks
  360 and 320 px): a flex row with a text input needs `width: 0; min-width: 0`
  on the input (`min-width: 0` alone is not enough). Its ~20-character intrinsic
  width otherwise counts towards the card's minimum width (the NDI name input made
  the page 404 px on a 360 px phone).
- The standalone header is the operator's bar (56 px, `--bar`). Title and nav keep a gap of 16 px
  at every width. On a phone only its side padding shrinks; the top / bottom padding stays. The header nav is `flex-wrap: wrap` +
  `white-space: nowrap`.
- Every row text that can carry a long unbroken token needs `overflow-wrap:
  anywhere` (`.settings__list-meta`, `-aside`, `.settings__host-addr`). The Android
  warning names `PRESENTER_ANDROID_STAGE_URL` (27 chars). That alone set the row's
  min-content to 248 px, and the standalone page measured 328 px on a 320 px phone.
  It reproduces only with seeded rows, as in CI, never with an empty DB.
- Video Sources rows (`.settings__source-item`) wrap: `flex-wrap: wrap`, and the
  info column is `flex: 1 1 160px; min-width: 0`. A not-found row on ONE line
  (name, hint, the nowrap badge „Nie je v sieti", Aktívny, Odstrániť) was
  about 510 px with the old English copy. Measured on prod v0.4.304: SNV 589/320, PP 427/320. CI seeds no
  not-found row, so the guard for it is in `ndi-source-status.spec.ts` (synthetic
  NDI lane). After a release, also check the standalone page on BOTH prod sites at
  320 px. Real data catches what seeded data cannot.
- To find what sets a minimum width, set `width: min-content` on each card and
  compare. Overflow checks on a forced narrow width miss shrinkable content.

## Checking layout

- For CSS, inject the candidate stylesheet into the LIVE dev page with your own
  isolated chromium (deploy skill), then measure. Delete only the rules whose
  `selectorText` contains `.settings`, recursing into `@media`. Deleting every rule
  that mentions "settings" also removes the operator's
  `[data-view="settings"]` panel rule, and every card then measures 0 px.
- **Run the CI-built binary.** It is faster than a mock and exact for markup.
  `gh run download <run> -n build-artifacts` gives the binary, built with
  `mock-integrations` + `test-helpers`. It hard-binds `127.0.0.1:8091`, which the
  deployed `presenter-dev` holds, so start it in its own network namespace:
  `sudo unshare -n bash -c "ip link set lo up; sudo -u newlevel <script>"`. The
  script starts the binary (`PRESENTER_PORT=18399`, throwaway
  `PRESENTER_DB_URL=sqlite://<tmp>/t.db?mode=rwc`) and then the node Playwright
  probe against `127.0.0.1:18399`. `unshare -rn` (an unprivileged user namespace)
  is blocked on dev2.
- For new markup, use a static HTML mock with the same classes and both
  stylesheets, screenshotted at 1600 px and 600 px.
- The E2E layout guard (`settings-inline-edit.spec.ts`) checks that the Companion
  card is under 300 px, no form-row label is over 90 px, and a list row is under
  160 px.

## Toast timing (#875)

Every toast's timer restarts on each message: the operator `Toast` owns its own, settings and the
stream editor call `toast::hide_after_last_message` once where the signals are made. Never a
`Timeout…forget()` per call. On prod, „Hľadať" (the old "Scan") on the video sources card is a read-only way to
raise a settings toast (it only GETs the status).
