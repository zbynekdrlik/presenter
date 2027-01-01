---
paths:
  - "crates/presenter-ui/src/pages/stream_editor.rs"
  - "crates/presenter-ui/src/components/stream_editor/**"
  - "crates/presenter-ui/styles/editor.css"
  - "tests/e2e/stream-editor*.ts"
  - "tests/e2e/stream-presets.spec.ts"
  - "tests/e2e/operator-labels-h4.spec.ts"
  - "tests/e2e/stream-uploads.spec.ts"
  - "tests/e2e/stream-uploads-mishaps.spec.ts"
---

# The editor of the stream's graphics (`/ui/stream`, #713, redrawn in #1142)

A page of its own. What it draws is `pages/stream_editor.rs` and `components/stream_editor/`; the page
that OBS shows (`/stream/{slug}`) is `components/stream/` (`stream-output-page.md`). The approved picture:
`docs/mockups/look-stream-v1.html` (owner, 29.12.2026). Each file says at its top what it holds.

## What the owner decided

- A tap on a scene's **name opens it**; the **mark** before the name puts it on the stream or takes it
  off. So in the row „Žiadna (priehľadné)“ only the mark is a key (#1214). What is on the stream is always seen at the lower left, whatever is being edited.
- #777: an element is moved and resized on the picture and every change is seen at once, before it is
  stored. #787: a press moves nothing until 4 px; Escape while dragging gives the frame back, Escape
  otherwise lets the element go; unsaved values are asked about before they are lost.
- #829: Scény, Menovky and Písma are three areas; „Prehrať“ of a plate plays in a picture that is seen.
- #842, #855: an output's address comes from its first name and never changes; `stream` and the last
  output cannot be deleted. The question before a deletion names the output, its address in OBS and what
  goes with it.
- #1022: a preset is chosen for editing only; „Prepnúť všetky výstupy“ alone puts it on the stream. A
  scene of another preset is only looked at, until „Upraviť samostatne“ makes a copy.
- #738: every value can be reached: „Vrátiť“ and „Uložiť“ stay in sight while the values scroll.

## What must hold

- **Two sources.** `def` (the configuration) is read anew when its `config_revision` grew; `active`
  (what is on) comes with the live line and with the answer of our own command. A def that is older than
  the one here (`def_sync.rs`) or of an output left meanwhile (`mod.rs`) is dropped.
- **One draft** for the chosen element (`ctx.draft`): the form, the frames on the picture and the picture
  itself show that one. The picture gets it by `postMessage` (`components/stream/draft_preview.rs`), also
  after the frame has loaded anew. While the picture shows what is on the stream it gets none.
- **Two people may edit one element, and a save sends all its values.** With each new def every value that
  nobody changed here takes the stored one (`def_sync::follow`); only what was changed here stays in the draft.
- **Everything that would lose the draft goes through `without_draft`** (`selection_intent.rs`), before it
  asks the server for anything. What chooses something when its answer comes takes a ticket first
  (`bump_selection`) and chooses only while no newer choice was made and no question or dialog is open
  (`may_open`). An answer closes a dialog only when it is still open for the same thing (`OutputForm::answered`).
- The form is one for one element (`<For>` keyed by its id): what is typed or said in a field is about that one.
- `close_scene` and `enter_output` ask nothing: only for a caller that has asked, or when the thing is gone.
- **A stored save changes `def` at once**, or the values would still count as unsaved until the next def.
- An `Effect` runs later than the event: a finger that goes on moving would move the element before. So
  `take_element` sets the draft and the choice in one step.
- **The chosen frame keeps its place in the order** and only its grips lie over the others: with a
  `z-index` on the frame, a chosen background takes every press meant for what lies on it (#787).
- An option of a list that arrives later gets `prop:selected` on each `<option>`, never `prop:value` on
  the `<select>` (#827).
- The three areas stay in the page (`data-active`), so nothing half typed is lost and nothing is asked.
- A key that turns into its opposite („Zobraziť“ → „Naživo“) rests for a moment (`TurningKey` in
  `state/tap_shield.rs`), or a double tap would take back what the first tap did.
- An editor stays open for days: the strip of a new version (`components/new_version.rs`) is here as at the
  operator's.
- On a phone an open scene, a sheet and a dialog lie over the lists; `lies_over.rs` is the page's half of
  `state/page_history.rs`, the one owner of Back.
- **A picture with a new address is a new `<iframe>`** (`<For>` keyed by the address): a frame whose `src`
  changes adds a step to the tab's history, and Back has to be pressed twice.
- A plate that is on the stream and in no list (it was deleted) has a row of its own with „Naživo“
  (`LooseNameplate`, also at the operator's): whatever is on can be taken off.
- The stored keys `stream-editor-output` and `stream-editor-tab` are plain values without `presenter:`.

## Files sent into Playback (#1202)

- A new element begins with „Nahrané“; Google Drive is the other choice and both keep what they hold.
- **The files are here at once, the list of the element only after „Uložiť“.** So a removal, an order and
  „Vrátiť“ touch no file, and whoever leaves is asked also while files are being sent (`draft_has_work`).
- `uploads.rs` sends one file after another, sorted by name as a Slovak reads it, with numbers as numbers. A
  lost connection ends nothing: the same piece again until it is answered. An `AbortController` that ran out
  of time is used up. A piece that did not get through in its time is halved, down to 256 KiB.
- **What is being sent and the „Späť“ belong to the form** (`uploaded_files.rs::Uploads`), not to the list that
  is seen: they outlive a look at Google Drive and an emptied list. „Vrátiť“ ends both (`ctx.restored`).
- **Of a list both changes are kept** (`def_sync::both_changes`): what one of two people added or took away is
  so for both. The order is that of the one who changed it, and ours when both did.
- A mouse drags any file of the list; a finger only the chosen one, or the page could not be scrolled. The
  drag holds only from where and to where, so a file that arrives meanwhile is not lost.
- The line with the name lies over the end of the list. `scrollIntoView({block: "nearest"})` does not look
  at `scroll-margin` when the row is whole in the window, so `keep_in_sight` compares the two itself.
- The pointer is captured by the list, not by the file: a keyed `<For>` moves a row with `insertBefore`,
  which takes its capture and its focus away.
- A file dropped beside its place must not open instead of the page (`utils/file_drop.rs`).

## Live checks at SNV and PP

Never „Vytvoriť“ with a fresh name (it makes a real output), never „Zmazať“, „Zobraziť“, a scene's mark
or „Prepnúť všetky výstupy“. Look at the menus, open the dialogs and cancel them.

## Browser tests

- Helpers in `tests/e2e/stream-editor-support.ts`; a page's question is answered with `answerQuestion`.
- The element is chosen when `stream-overlay-element` has `data-selected="true"`; a save is through when
  `stream-prop-save` has `data-dirty="false"`. The server's own def says nothing about the page.
- `[data-role="stream-editor"][data-preset-id]` follows the edited preset.
- `GET /stream/{slug}` answers 200 for any slug; only `/stream/api/outputs/{slug}/def` proves a deletion.
- A refusal that the browser would log is avoided or counted apart: the page refuses a taken name itself.
- A fresh database has no scene: make them through the API before measuring sizes.
