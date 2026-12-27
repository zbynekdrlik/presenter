---
paths:
  - "crates/presenter-core/src/audio/**"
  - "crates/presenter-core/src/listen/**"
  - "crates/presenter-listen/src/**"
  - "crates/presenter-server/src/state/listen.rs"
  - "crates/presenter-server/src/router/listen.rs"
  - "crates/presenter-server/src/router/listen_ws.rs"
  - "crates/presenter-server/src/router/listen_ws/**"
  - "tests/e2e/test-mics.ts"
---

# The microphones: Presenter's own Dante device (#852, #933, #1142)

Four mono channels `mic 1` … `mic 4`, one per handheld, post-fader (a muted one is digital silence).
What feeds them is Dante patching, never a setting (owner 11.11.2026): there is no microphone list, no
language or role to set. VBAN went with #1142 step 4b; it had never carried a service.

- **The crate `presenter-listen`** is all of it: device, recorder, transcription, guests' translation,
  transcript. The server hands it a folder, the guests' host, the Soniox key and a place to store (`Given`,
  `TranscriptionStore`, `TranscriptRows`) and uses what `lib.rs` exports. Its tests take seconds, also on
  dev2: `cargo test -p presenter-listen`. Scripted providers for the server's tests: `presenter_listen::testing`.
- **The device** (`dante/`): one in-process `dlink` device for as long as the server lives, on a
  box that names `PRESENTER_LISTEN_DANTE_IFACE`. No interface = no device and no microphones (CI).
- **dlink facts read in its source:** the app rate `16_000` needs `.network_rate(<site rate>)` too, or the
  DEVICE runs at 16 kHz. `Link::start` must run outside any tokio runtime, so the link lives on its own
  std thread. `process` is called with SILENCE when no flow arrives, so a channel lives only while
  `RxChannel.written` advances, never because blocks arrive. Never set `rx_port_base` (another slot's
  block) and never `Config::subscribe` (dcontroller patches).
- **`dante-listen.toml`** next to the database holds the device's name AND its subscriptions: never delete,
  edit or copy it. Every site's name carries the site, because SNV and PP meet on one Dante network.
- **Latency:** `RECEIVE_BUFFER_NS` 3 ms, so the device advertises 4 ms; `split()` refuses less for an
  RX-only device. dstack decides the value (dstack#381); a late packet from the network means back to 5 ms.
- **The media thread** (`Tap`) takes no lock, allocates nothing and logs nothing. A jump up to 1 s is
  heard as silence (`lostPackets`), a longer one is a `resync`, a full ring drops and counts.
- **Readers** subscribe to a mic's 20 ms chunks (guests' translation, `pulpit`: lowest latency) or its
  100 ms frames (transcription, recorder), both cut from one stream. A send never waits; a slow reader
  gets `Lagged(n)` and counts it. Never let a reader hold the drain up.
- **Status:** `packets` = pieces of sound the 20 ms drain took from a LIVE channel. "žiadny zvuk" comes 3 s
  after the last one. One INFO `mic minute summary` per mic and minute (dstack#261); a silent mic gets one
  `packets=0` line, then none.
- **Dev hides** the targets `presenter::listen::mic` and `::recorder` (`gst-debug.conf`): read them on SNV.

## `pulpit`

- A SELECTOR, never a sum: a guest preacher and his live interpreter speak on two handhelds, and a mix
  blends both voices. It stays on a mic until that has been quiet 2 s, then prefers a foreign speaker,
  then an unknown one, then a Slovak one (the interpreter), then the loudest.
- **Guest first** (owner 6.12.2026): the mic the transcription chose as the guest's is forwarded alone
  while it spoke within 30 s. Without it the sermon of 2.12. switched 264 times, because the
  interpreter's handheld hears the guest too. Test fixture: `replay_sermon`.

## Recorder

- One file is continuous audio from the time in its name: a pause, a lag or a clock more than 1 s off
  starts a new file. Never reopen, append to or cut an existing one.
- The switch names a DAY: a restart the same day records on, at midnight it is off. A stored day after
  today (the clock was ahead) is cleared at the start and by a running server.
- The first retention pass waits 10 min after the start: a box that boots with a wrong clock would delete
  every recording. The writers do not wait for it.
- A failed writer starts again 1, 2, 4 … 60 min after the FAILURE; its file is closed, one that holds only
  its header is removed.
- Dev never inherits production's switch: `pipeline.yml` deletes `listen.recorder` from the snapshot.

## Sound in tests, and replaying a sermon

A test build whose interface is called `test` has a device that plays what it is given into a channel, round
and round, through the real rings, frames and health (`dante/played.rs`). In the browser tests:
`tests/e2e/test-mics.ts`. The dev instance is such a build, so a recording replaces a live service there
(it costs money while the transcription or a guest page is open):

```bash
ffmpeg -nostdin -v error -ss 120 -t 600 -i sermon.wav -f s16le -ac 1 -ar 16000 - |
  curl -sf -H 'content-type: application/octet-stream' --data-binary @- http://dev2.lan:8080/test/listen/dante-mic-1
curl -sf -X POST http://dev2.lan:8080/test/listen/dante-mic-1      # an empty body stops it
```

A downloaded sermon is copyrighted: keep it in `~/.claude/work-products/presenter/eval-audio/`, never in git.
