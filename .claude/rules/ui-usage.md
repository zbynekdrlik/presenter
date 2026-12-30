---
paths:
  - "crates/presenter-ui/src/pages/**"
  - "crates/presenter-ui/src/components/**"
  - "crates/presenter-ui/styles/**"
  - "crates/presenter-ui/src/state/ui_usage.rs"
  - "crates/presenter-server/src/router/ui_usage.rs"
  - "crates/presenter-server/src/records.rs"
  - "crates/presenter-persistence/src/repository/ui_usage.rs"
  - "crates/presenter-server/src/ui/home.rs"
  - "crates/presenter-server/src/ui/styles/home.css"
  - "tests/e2e/ui-usage.spec.ts"
---

# GUI usage: read it before deciding what gets a place (#913, #1061)

Owner, 2026-11-07: "mas mat inmplementovany zber pouzivania gui aby si sa spravne rozhodol co je dolezite a comu si dal dolezite misto no nikdy sa to nepouziva!!"

- **Before any change of what is shown, moved, hidden or given room, read the counters from SNV and cite them in the ticket's design comment:**
  `curl -s 'http://presenter-snv.lan/ui/usage?days=90'` (`days` 1–400, default 30). One row per control,
  most used first: `{page, shell, role, count, days, firstDay, lastDay, firstAt, lastAt, kinds}`;
  `shell` = `phone` or `desktop`, `days` = distinct days used, `kinds` = the count per action kind
  (`click`, `change`, `submit`, `input`), `count` = their sum = the uses (ONE gesture counts once,
  see below), `firstAt` / `lastAt` = RFC 3339 local, the SERVER's time of the batch (≤ 10 s late).
  `firstAt` is `null` while the first day holds a #913 day row (no time before 09.12.2026, those rows
  count as `click`; a later use that day never invents one). Adding or removing a control is judged
  from these rows (fleet rule airuleset#1450). Before 09.12.2026 a field's own click was counted too:
  compare across that date with care.
- **The phone comes first** (owner, same day): the phone rows decide, then the desktop follows.
- **Few counts decide nothing.** Say how many there are. The owner's own words beat a thin count. The SNV request log (`journalctl -u presenter`, user agent + URI) adds what a request shows: which translations a chapter was read in, for example.
- **What is counted:** one document listener (capture) per kind — `click`, `change`, `submit`,
  `input` — in `state/ui_usage.rs` takes the role of the pressed button or link, whatever part of it
  was pressed, else the nearest `[data-role]` (`role_of`); no control has code of its own. Until
  1.15.0 words with a role of their own inside a button counted under that role.
  **One gesture = one count** (`field_of` + `counted`): a button / link by its click, a choice
  (`select`, checkbox, radio, range, date…) by its change only, a text field / textarea by its typing
  only, a form by its submit. Typing counts ONCE per run (`InputRun`: a run ends on focusout, on a
  submit, or when the field is empty again), never per key. Scrolling is not counted. A row without
  `kind` (a page loaded before #1061) is a click; an unknown kind is dropped.
- **Every control has its OWN `data-role`** (a button inside a `data-role` row would count as the
  row): `ui-usage.spec.ts` walks the pages on desktop AND phone and fails any `button / a / input /
  select / textarea / summary / [role=button|tab]` without one — a new page goes in its `WASM_PAGES`
  list. Sheets / modals / popovers are not walked (they need a press to open): give their controls a
  role when you add them. Page, shell, role, kind and a count leave the browser, never text, so a
  `data-role` never holds user text, and the server's `is_name` drops a row that does.
- **An automated browser counts nothing** (`navigator.webdriver`, every Playwright run, the
  post-deploy checks on SNV too): nothing is installed. A spec that counts plays a person with
  `page.addInitScript(() => Object.defineProperty(navigator, "webdriver", { get: () => false }))`.
- **Sent by `sendBeacon`** after 10 s, on `pagehide` and when the page goes hidden, so the body is `text/plain`. The leave listeners come with the first press: a stage display nobody presses holds none, and `stage-ndi-*` specs count its listeners exactly. `/ui/usage` is a quiet path in the request log.
- **The home page `/` (#938, `presenter-server/src/ui/home.rs`)** orders its "Najčastejšie" tiles by
  these counters (90 days, 2026-11-12: operator 440, study 302, tablet 69; the operator's AI tab, 19
  presses (15 from a phone), sits above the tablet because the owner asked for it on his phone). The order is
  fixed in the code on purpose (tiles never move under the thumb); re-read the counters before
  changing it. The page is SSR, not WASM: each link carries `data-role="home<path with - for />"`
  (`home-ui-operator-ai`) and an inline script (`USAGE_SCRIPT`) sends a click at once by
  `sendBeacon` (the link leaves the page), the same phone query (`presenter_core::phone_shell`, shared
  with the WASM shell), webdriver excluded.
- **Stored per day** in `ui_usage`, key `(day, page, shell, role, kind)` + `first_ms` / `last_ms`
  (m20261209 rebuilt the #913 table, every count kept), site-local (no sync, PP keeps its own), kept
  400 days.
