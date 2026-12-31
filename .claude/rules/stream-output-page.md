---
paths:
  - "crates/presenter-ui/src/pages/stream_output.rs"
  - "crates/presenter-ui/src/pages/stream_output/**"
  - "crates/presenter-ui/src/components/stream/**"
  - "crates/presenter-ui/styles/stream_output.css"
  - "crates/presenter-ui/fonts/**"
  - "tests/e2e/stream-output*.spec.ts"
  - "tests/e2e/stream-verse-block-fade.spec.ts"
  - "tests/e2e/stream-font*.spec.ts"
  - "tests/e2e/stream-countdown-flicker.spec.ts"
  - "tests/e2e/stream-timer-overlay.spec.ts"
  - "tests/e2e/stream-uploads-output.spec.ts"
---

# The page that OBS shows (`/stream/{slug}`, #718)

Each file says at its top what it draws and why. The server's side is in `stream-graphics.md`.

## What must hold

- **Nothing on it but the graphics:** it goes out with the stream, so no version, no message, no notice of
  a failure. The version is on the operator's pages.
- **It is transparent.** `base.css` gives `html` a colour, so the page takes it away from `html` and `body`.
  Every rule is written under `html[data-stream]`, `body.stream` or `.stream-*`: the stage displays are in
  the same program.
- **Every length is a part of the picture** (`vh`, `%`), also a shadow (#860, px of a 1080-line picture →
  `vh`): the editor shows the same page in a small frame.
- **A layer is keyed by a growing number, never by its scene or text:** A → B → A brings A back while its
  old copy still leaves. A keyed `<For>` does not run its children again, so what changes in a layer
  (`leaving`, the duration) is read by its number inside the child.
- A layer that leaves stays in the list until its fade is over and is taken out with `try_update`. It comes
  in through `@starting-style`, with one animated property, so a change in the middle of a fade goes on
  smoothly.
- **The verse and the lyrics fade as one block (#863), never line by line:** a line that stayed jumped when
  the line above it was taken away.
- A translucent bar or box is a colour with an alpha, never `opacity`, which would fade its text too.
- The outline of a text (#1185) is a stroke of twice its width under the letter. `paint-order` for a text of HTML
  needs Chromium 123; OBS 32.2 at both halls has 127.
- **Which fade applies:** the scene's own, then the output's for its kind of scenes, then the output's
  (`resolve_transition_ms`). When only the kind is known (a scene that leaves): `kind_transition_ms`.
- **The page may be hidden for hours** (OBS hides a source that no view shows, #868): the loop of photographs
  rests, and a removed film lets its media go at once, or the browser of the strih grows by gigabytes.
- **Films belong to the page too (#1206):** it fetches each film of its lists once, whole, and plays it from
  memory (`kept_films.rs`, at most 512 MB together). The browser's own cache does not keep a film: at Poprad
  each round was 14 MB at the full speed of the cable, and the card of the stream computer lost packets of
  the live picture. The server therefore also sends the files of Playback slowly (`REST` in
  `router/stream/playback.rs`). The editor's preview keeps nothing, it may be a phone on its own data.
  The photograph that comes next is loaded while this one is seen, because it too comes slowly.
- The only film of a list goes round with `loop`; at the end of the round in which it came into memory it is
  put on the page anew, over its last picture.
- **Music belongs to the page (#1185):** an element is built anew at each change of the output. A player goes
  on when its songs changed (#1202): the song that plays stays, unless it was an uploaded one that is not in
  the list any more. `components/stream/music.rs::players` decides which player is whose.
- A list of files comes from Drive or from the uploaded ones; `playlist.rs` is the one place that knows.
- What a film or a song cannot do is written with `console.log`: the plain Chromium of the tests cannot play
  H.264, and a warning would fail every test that wants a clean console.
- **A page that stays open keeps its old program.** After a release that changes what it draws, the browser
  sources of OBS and streamer have to be refreshed; until then they do not know a new kind of values.
- Only the faces of a font that the output uses are loaded (#1112): all 396 kept two cores busy for 27 s.

## Fonts in the program

`crates/presenter-ui/fonts/`: Inter, Bebas Neue, Oswald, each in two files (`latin` and `latin-ext`, the
Slovak letters, #1180), so the hall needs no internet. Google gives `woff2` only to a browser's User-Agent.
The name in `@font-face` (`base.css`) is the one `style.rs::css_font_family` writes. Bebas Neue has only
weight 400.

## A new kind of element

The compiler finds most places. These it does not: `default_element_props` in the editor's
`props_access.rs` needs its arm **before** the last one, or the button silently makes a verse; `KINDS` in
`element_list.rs`; the form in `element_form.rs`. The column `kind` is free text: no migration.

## Browser tests

- A line's `data-role` goes away when its layer begins to leave, so a role is always the text that stays.
  Look for the leaving copy by its class.
- The first verse or song is put on **before** the page is opened: what is read at the opening could arrive
  after a live change and take it back.
- A hidden page is made by own properties `visibilityState` and `hidden` on `document`, and an event
  `visibilitychange` that bubbles.
- `@video-codec` runs in Chrome (`chrome-video`), because Chromium has no H.264.
- `support.ts` sends both addresses of Drive nowhere; `stream-playback.spec.ts` has its own small Drive.
- Up and down in the list of elements: "up" is a lower `z_order`, drawn behind.
