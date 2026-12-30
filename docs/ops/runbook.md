# Runbook

What to do on the machines. Deploys, rollback and a hotfix are in the `deploy` skill, the database in the
`database` skill (`.claude/skills/`).

| Machine | Service | Files |
|---|---|---|
| SNV and PP, each its own PC | `presenter.service` | `/opt/presenter` |
| dev2 | `presenter-dev.service` | `/opt/presenter-dev` |

```bash
systemctl status presenter
journalctl -u presenter -f
curl http://<host>/healthz        # version, channel, NDI pipelines, AI
```

The unit files and their drop-ins are installed by the deploy workflows from `scripts/deploy/`; a change made
by hand on a machine is overwritten or forgotten. Every deploy first backs the database up to `backups/`
beside it and keeps the last five.

## A new machine

`scripts/ops/bootstrap-host.sh` installs the system libraries, GStreamer, `adb`, Rust and the browsers for
the tests. It can be run again.

## Stage TVs (Android)

- The TVs run our own app, `sk.newlevel.presenterstage` (`android/presenter-stage`). Presenter connects to
  each one over wireless ADB, starts the app and starts it again when it is not in front.
- The list of TVs, their addresses and the last error are in Settings.
- A new TV must allow wireless debugging: `adb pair HOST:PORT PIN`, then `adb connect HOST:5555`.
- `bootstrap-host.sh` creates adb's key in `~/.android` when it is missing (#393). The service cannot do it,
  because it may not write to the home folder; without the key the first connection fails with "ADB server
  didn't ACK".
- `PRESENTER_ANDROID_ADB_BIN` names another `adb` than the one on the path.

## AbleSet and OSC

- AbleSet's local status API defaults to port 80. If AbleSet picked a different HTTP port (it will auto-increment when 80 is busy), check the AbleSet status card in Settings → Ableton Bridge and update the host/port fields accordingly.
- A slide note carries only its slide number; which song it belongs to comes from AbleSet's `GET /api/setlist` (1.6 MB, read in full only when it changed: `If-None-Match` → `304`). While the header says **AbleSet: pieseň neoverená**, slides come (the last one under a minute ago) but AbleSet has not confirmed their song for 5 s, so they run under the last known one. `curl http://<presenter>/integrations/ableset/status` → `confirmationAgeMs` is normally under 1000, `lastError` says what fails. `curl -o /dev/null -w '%{time_total}\n' http://<ableset>/api/setlist` from the Presenter host should take well under 0.5 s: if it does not, look for lost packets on the way (`ping -c 2000 -i 0.2`), not at Presenter. In the journal: `journalctl -u presenter | grep presenter::song_start` (a gap, its `gap_ms`, a corrected slide).
- **Ableton: noty neprichádzajú** in the header: Presenter could not take the port of the notes when it started, because another program has it (`sudo ss -ulpn | grep 39051` names it). The songs still change, but no slide comes. Free the port, then switch **Ableton** off and on.
- A 75 ms suppression window prevents tight Ableton loops from re-triggering the same slide; if you need intentional repeats, stagger cues or adjust the loop length accordingly.
- The stage preview of the operator page has two switches: **Ableton** lets the notes change the slides, **Sledovať** lets the page follow the song that plays. With **Sledovať** off the page stays where it is and the slides change all the same. Both are one switch for every page that is open: what one device switches, all of them have within two seconds, and a restart of the server keeps it.

## Ableton Live OSC bridge

Load Ableton's Connection Kit “OSC Send” Max for Live device on the automation track, point it at the Presenter controller (`presenter.lan` on port 39051 by default), and store a default preset so the host/port survive reopening the Live Set. Step-by-step setup guidance lives in [docs/ops/ableton-osc-device.md](ableton-osc-device.md).

- The address is `/note`. Notes 19 and 20 mean a slide; every other note is ignored.
- The velocity is the number of the slide, counted from one: velocity 1 is the first slide. Velocity 0 is the end
  of a note and does nothing.

## Companion Automation Checklist

- Generate the packaged Companion profile by running `node ops/companion/generate-profile.mjs`, then import the resulting file under `ops/companion/generated/` into your Companion workspace (v3.2+). It provisions the Presenter module with the default timer/stage/Bible pages.
- Install or refresh the native Companion module by copying `ops/companion/presenter/` into `/companion/modules/user/presenter/` on the Companion host, running `npm install --prefix /companion/modules/user/presenter`, and restarting the container. The module handles the websocket handshake, variables feed, and HH:MM countdown conversion automatically.
- Refresh the module tarball before deployments: run `scripts/companion/package-module.sh` to produce `ops/companion/releases/presenter-companion-ws-<version>.tgz` and `latest.json`. The companion-docker build in `nl-infrastructure` pulls those artefacts during image creation.
- In Presenter, enable “Companion WebSocket” under **Settings → Companion** and assign a unique port for each environment. Update the module’s host/port accordingly and paste the shared secret if `PRESENTER_COMPANION_TOKEN` is set. A wrong or missing token gets an error message (`unauthorised`) and the connection is closed.
- Buttons ship with feedback bindings for `stage_current_main`, `stage_next_main`, `timer_countdown_state`, and both `timer_countdown_remaining_hhmm` / `timer_countdown_remaining_seconds`. Keep those variables intact when cloning buttons so colour/state logic continues to work.
- Enable Companion’s “Run Macro on Connection State” option and tie the provided `macro_presenter_alert` to the Presenter module instance so operators see a red panic indicator whenever `live_ws_connected` flips to false.
- After modifying Presenter commands or adding new cues, run `npm run test:playwright -- --grep @companion` to exercise the simulated Companion session and verify acks/variable updates still flow end-to-end.

## NDI Runtime

Presenter finds and receives video sources with our own library, nstack, in `/usr/lib/nstack/libndi.so.6`. Every deploy of SNV, PP and dev puts the version of `scripts/deploy/nstack_pin.json` there and fails when the library does not start. Without it the rest of presenter runs; `/ndi/status` says `{"available":false}` and `/ndi/sources` is empty.

To look:

```bash
curl http://<host>/ndi/status   # {"available":true}
curl http://<host>/ndi/sources  # the sources that are on
journalctl -u presenter | grep -iE 'NDI library|nstack' | tail   # which file, which version, or why it did not start
```

To put it there by hand (outside an event; the restart takes a few seconds), from a checkout on dev2:

```bash
bash scripts/deploy/nstack.sh install newlevel@<host>
ssh newlevel@<host> sudo systemctl restart presenter
```

A version that makes trouble in a hall: put the previous `version` and `sha256` back into the pin (`git log -p scripts/deploy/nstack_pin.json`), run the same two commands, and commit the pin, or the next deploy brings the bad one again. Not below 0.7.1: an older one stays with another source that took the port of a dead one, and presenter has no check of its own for that since 1.7.5.

Source discovery uses mDNS, so `avahi-daemon` must be running on the host (`systemctl is-active avahi-daemon`). An empty list with `available:true` means the library is loaded but no NDI senders are reachable on the target's LAN — verify Resolume / cameras are powered on and not isolated by VLAN/Tailscale.

## Stage display diagnostics (#732)

Each stage display (the `sk.newlevel.presenterstage` APK / any `/stage` page) self-reports its browser
`userAgent` and the live state of the NDI `<video>` element over the same presence/heartbeat socket the
operator's "N stage displays connected" monitor already uses. This is how we get evidence off the real
Vestel/TCL TVs at an event without being at the rig — the recurring grey play-arrow (#732) never
reproduced on emulators, so we need the field TVs to tell us what state their `<video>` is actually in.

**Read it live on prod, during an event:**

```bash
ssh newlevel@presenter.lan "sudo journalctl -u presenter -f | grep 'stage::diag'"
```

Each connecting TV logs one `stage display connected — user agent (#732)` line (the WebView's Chromium
version is in the UA) plus periodic `stage ndi video diagnostics (#732)` snapshot lines. Snapshot
logging is rate-limited: a line is emitted immediately on a change of `paused` / `error_code` /
`cover_visible` / `video_width` (0 vs >0), and otherwise at most once per 30 s per stage — so a healthy,
steady stream is quiet and a stall/error/black-frame TV stands out.

**Read the latest snapshot per TV as JSON** (also what the operator monitor reads):

```bash
curl -s http://presenter-snv.lan/stage/connections | jq .   # prod (dev2.lan:8080 = dev)
```

Each entry carries `userAgent`, `lastDiagAt`, and an `ndiVideo` object:

| Field | Meaning / what to look for |
|---|---|
| `paused` | `true` on a stalled/never-started video — the state that surfaces the native play-arrow |
| `readyState` | `0`/`1` = no data yet; `4` = playing with buffer |
| `videoWidth` / `videoHeight` | `0` = no frame decoded (decode-fail / `NullVideoDecoder` on the 1 GB Vestels) |
| `errorCode` | `MediaError.code` (1..4); non-null = a real media error |
| `hasSrcObject` | `false` = the WHEP MediaStream never attached |
| `muted` / `controls` | `controls:true` would draw the native chrome incl. the play button — should be `false` |
| `framesDecoded` / `framesDropped` | from `getVideoPlaybackQuality()`; rising dropped = decode struggling |
| `lastFrameAgeMs` | ms since the last presented frame; large/None = frozen or never presenting |
| `playbackGuardReplays` | cumulative #568 guard `.play()` retries — a high count = the guard is fighting a paused element |
| `coverVisible` | the neutral "waiting/connecting" cover is over the video |
| `layoutCode` | the active stage layout (`ndi-fullscreen` etc.) |

**Correlating with the play-arrow sighting:** when the owner reports the arrow at an event, grep the
journal for that TV's UA line (identify the box), then read its snapshot around that timestamp. The
arrow almost always coincides with `paused:true` and/or `videoWidth:0` (a non-playing / no-frame
`<video>`), with the vendor WebView drawing a native overlay the page CSS cannot reach. That is the
evidence #732's root-cause fix needs — this slice only reports it; it does NOT fix the arrow.
