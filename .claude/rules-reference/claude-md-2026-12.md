Text moved out of CLAUDE.md on 22.12.2026. Not loaded automatically; grep it.

# CLAUDE.md

> **Version:** 2025.7 | **Last Updated:** 2026-03-16

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

<!-- Global rules applied via airuleset modules (~/devel/airuleset/):
     core/complete-planned-work, core/completion-report, core/autonomous-verification,
     core/ci-monitoring, core/ci-push-discipline, core/pr-merge-policy,
     core/tdd-workflow, core/git-fetch-first, core/version-bumping,
     git/two-branch-workflow, git/commit-conventions,
     ci/test-strictness, ci/no-continue-on-error, ci/e2e-real-user-testing,
     ci/browser-console-zero-errors, quality/rust-web-stack, quality/mvp-philosophy,
     quality/architecture-first, quality/security-basics,
     deploy/post-deploy-verification, deploy/ssh-deployment
-->

---

## Playbook Router

| Topic | Where to look |
|---|---|
| NDI pipeline, WebRTC testing, cleanup | `.claude/skills/ndi/SKILL.md` |
| Companion plugin, /etc/hosts, batching | `.claude/skills/companion/SKILL.md` |
| Companion action option rename ⇒ append-only upgrade script + handler fallback; testing the real `index.js` via `lib/test-support.js` (#805) | `.claude/rules/companion-upgrade-scripts.md` (auto-loads on `ops/companion/presenter/**`) |
| Companion dropdown choices (layouts, stream outputs/scenes/overlays) = the server `catalog` push, never a hardcoded list (#814): `companion/catalog.rs` snapshot + change-gated re-send on `StreamConfigChanged`, `lib/catalog.js` builders, same option ids + `allowCustom` so saved buttons keep working | `.claude/rules/companion-catalog.md` (auto-loads on `ops/companion/presenter/**`, `crates/presenter-server/src/companion/**`) |
| Runner management, GPU wedge, probe cleanup, branch-sync-after-merge | `.claude/skills/ci/SKILL.md` |
| Local build/deploy workflow | `.claude/skills/deploy/SKILL.md` |
| Leptos/WASM frontend gotchas (view! macro, keyed `<For>`) | `.claude/skills/ui/SKILL.md` |
| Database schema, migrations, settings audit, library import | `.claude/skills/database/SKILL.md` |
| Repository refusal → HTTP 404/409/422 typed pattern (RepositoryError) | `.claude/rules/repository-error-pattern.md` (auto-loads on `repository/**`, `router/**`, `state/**`) |
| Stream-graphics subsystem (epic #718): serde tag, i32/i64 ids, config_revision vs activation, error taxonomy, test idiom; playback element (#843) = a keyless Google Drive folder mirror (`drive/` client + `playback/` sync worker, id-addressed Range-served cache, H.264 E2E only in real Chrome `@video-codec`); composition presets (#1022) = owner preset + linked scene references, off-air writes never bump the live revision | `.claude/rules/stream-graphics.md` (auto-loads on `**/*stream*.rs`, `drive/**`, `playback/**`) |
| Stream-graphics WASM operator editor `/ui/stream` (#713): ONE `.ui-topbar` row + shared `ui-button`/`ui-toggle` from `controls.css` (#875 H4), def+events client model, generic ws/api reuse, reorder full-id-set, untracked handler reads, canvas gesture state machine + output-switch def reset (#787), async-list `<select>` = `prop:selected` per option (#827), Scény/Menovky/Písma tabs = mounted panels + merged URL params (#829), output bar = create/rename outputs with the slug derived from the name + the OBS URL (#842), CI clippy-excludes presenter-ui | `.claude/rules/stream-editor-ui.md` (auto-loads on `pages/stream_editor.rs`, `components/stream_editor/**`) |
| Nameplate plate list = ONE shared component (#871): `components/nameplates` (`NameplateStore` = every plate REST call + DTOs + paths, `plate_list.rs` views, pure `numbering.rs` = Stream Deck button 1 song / i+2 persons / 12-button grid), used by the editor's Menovky tab (+ Prehrať, create layer) and the operator's Menovky view (`/ui/operator/menovky`, tab after AI, `stream` only, lazy mount, live via `apply_event`); row numbers = a `Memo` over the position, never captured; per-field drafts saved when the field was LEFT (active element AND `document.hasFocus()`; a window blur or a hidden page saves, a reorder never saves early, a deleted half-typed plate toasts); a row move keeps the focus + caret (`focus::keep_focus`); list responses sequenced (`list_gen`), reorder PUTs and per-plate saves (`SaveQueue`) serialized; drag = pointer events on a `touch-action:none` handle, the drop line read from the current list | `.claude/rules/nameplates-ui.md` (auto-loads on `components/nameplates/**`, `editor_nameplates.rs`, `output_switch.rs`, `styles/nameplates.css`, the specs) |
| Adding a `LiveEvent` variant → the one exhaustive match (`companion/variables.rs`) that breaks (E0004) | `.claude/rules/live-events.md` (auto-loads on `live.rs`, `companion/variables.rs`) |
| Sync/LWW invariants (synthetic tombstones, clock bumps, best-effort recon) | `.claude/rules/sync-lww.md` (auto-loads on `repository/sync*`, `library_sync*`, `state/sync.rs`) |
| AI-eval harness (lib.rs split, Cargo autobins gotcha, minimal pub widening) | `.claude/rules/ai-eval-harness.md` (auto-loads on `bin/ai_eval/**`, `lib.rs`, `scripts/dev/ai-eval/**`) |
| Local quality-gate gotchas (fn-length counts wrapped signature lines, file-size cap) | `.claude/rules/quality-gates.md` (auto-loads on `crates/**/*.rs`) |
| Down-dependency log floods → resolume #484 backoff + power-of-two log gate (AbleSet/Resolume/NDI/ADB pollers); a timer-driven repeat is counted where the outcome is decided — the #858 silent-start streak (`SourceSilent { attempt }`, INFO on attempts 1,2,4,8…, build-time lines DEBUG, ONE INFO `NDI pipeline streaming` on recovery); log tests use the one `tracing_capture` helper | `.claude/rules/log-flood-backoff.md` (auto-loads on `ableset.rs`, `resolume/**`, `manager/**`, `pipeline/build.rs`, `pipeline/encoder_timing.rs`, `state/integrations.rs`, `state/background_tasks.rs`, `android_stage.rs`) |
| Bible page DOM contract (#850 B2c): the Live tab IS the verse console (the old book list, chapter/verse fields and header verse search removed; #1025 brought back four selectors kniha/kapitola/od/do verša on the console's own model), settle marker `data-books-translation` on `[data-role=bible-console]` over expect.poll (#727), `selectPassage` E2E helper, desktop layout = mockup v3 section 3 (34 px sub-tabs, 52 px field, 36 px translation buttons, 48/1fr/48 bar), selection controls in the grid toolbar | `.claude/rules/bible-page.md` (auto-loads on `pages/bible.rs`, `pages/bible_slides.rs`, `state/bible*.rs`, `bible.css`, `wasm-bible.spec.ts`) |
| NDI on a multi-homed host (#925): the finder's address on a side network (SNV Dante NIC) → mDNS `<machine>.local` + bounded TCP probe → `ndisrc` `url-address` ALONE; an advertised address that answers is ALSO dialled as `url-address` (by name the SDK may pick another sender address — SNV 10.77.7.115, 2026-11-10); ONE WARN per silent streak for a source the finder still sees; `/healthz` `advertisedAddress`/`connectAddress` | `.claude/rules/ndi-connect-route.md` (auto-loads on `connect_route.rs`, `discovery.rs`, `pipeline/build.rs`, `manager/lifecycle.rs`, `manager/supervisor.rs`, `silent_streak.rs`, `state/integrations.rs`) |
| NdiManager active-map locking: never hold `active` across build/wait/stop; the #741 reservation activation pattern; seam testing without libndi | `.claude/rules/ndi-manager-locking.md` (auto-loads on `manager/**`) |
| NDI shared-encoder timestamp guard (#854): no frame leaves the encoder more than D = 50 ms later than the clock (vah264enc 1.24 frame-counter lead; most SNV pipelines stay untouched, a start-up lead above D (late first frame, NDI burst) is cut to D once, drift is capped), convert through running time + the OUTPUT segment never a raw PTS, commit only after the conversion, identity on PTS-preserving encoders; CI can't see the bug → the x264enc frame-counter emulator test + its unguarded negative control + the SNV start-up burst test; drift self-heal reads only the pipeline lead (never `dropRatio30s`), counted per pipeline generation, recorded only once confirmed, ≥ 5 min apart, ≤ 3/h; `futureTimestamps` verdict | `.claude/rules/ndi-encoder-timestamps.md` (auto-loads on `pipeline/build.rs`, `encoder_timing.rs`, `time_window.rs`, `link_probe.rs`, `manager/supervisor.rs`, `drift_guard.rs`) |
| Presenter Stage APK stable-signing: committed debug keystore + guard, don't delete it (#740) | `.claude/rules/android-stage-signing.md` (auto-loads on `android/presenter-stage/**`) |
| Resolume clip triggers (#807): one `trigger_clips` batch is CONCURRENT, so same-layer clips race (last wins); sequence with two calls. Bible clear (#841) = opacity FADE of every Bible lane clip over its layer's transition, NO trigger, no lane flip; `TrackedOpacities` entered before the first fade PUT and kept after the restore (a fetch at 0 must not decide later fades), synced to each fetch's values, restored before the next connect; every connected clip is remembered so a clear after a deck switch still fades the clip Resolume keeps playing (unmapped 404 = forget, not a stale mapping); the A/B lanes are seeded once from the clips' `connected` state after a start (`lane_seed.rs`); `#bible-clear` (#848) = an optional COVER (not in `destinations()`), never triggered: a successful clear schedules a fade UP to its base, a connected verse a fade DOWN to 0, DEFERRED in `bible_clear_cover.rs` (worker `select!` branch after commands, 50 ms steps, pushes interleave, a new schedule replaces), first step reads `GET /parameter/by-id` (PUTs nothing), each cover fades over 0.5 s fixed (#987, owner ruling; NOT its layer's transition) `× distance left / base`, best-effort (never fails a push/status/backoff; a failed step gets ONE final step at the target; a 404 leaves only that cover out, mapped = one stale-id refetch per mapping and per id, later ones WARN through the #563h limiter), covers remembered as a set of ≤4 per layer (`bible_clear_cover_memory.rs`: a fetch collapses a layer once, to all the covers it saw PLAYING there, others are added, the oldest not playing goes); tests drive the real worker | `.claude/rules/resolume-clip-triggers.md` (auto-loads on `resolume/handlers.rs`, `bible_clear*.rs`, `lane_seed.rs`, `driver.rs`, `clip_map.rs`, `types.rs`) |
| Resolume port drift (#564/#744/#813): never adopt a port another host on the same machine owns (same host string or a shared resolved IP, re-checked every tick; a disabled host still owns its configured port, an enabled one also its adopted port; `port_claims.rs` table rebuilt by `set_hosts`, a persisted `active_port` is only a seed: kept unless another host owns it, else dropped before the worker is seeded; check-and-claim on adopt; a running host's sibling-owned port dropped + persisted on `SiblingsChanged`); tests use `free_port_pair()` / `free_port_triple()`, never `free_port()+N` | `.claude/rules/resolume-port-drift.md` (auto-loads on `resolume/port_drift*.rs`, `resolume/port_claims.rs`, `resolume/mod.rs`, `resolume/driver.rs`, `resolume/mapping_refresh.rs`) |
| Resolume composition fetches (#808): NEVER read `/composition` (16 MB on SNV) on a timer — the 10 s tick (and the Test button) is a `/product` probe; fetch only on missing / error-invalidated (#563b threshold = recovery) / stale-id (push 404 → typed `StaleIdError`, invalidate + retry once; 404 on a fresh mapping → 60 s pause) / manual ("Refresh mapping" endpoint + settings button); every new PUT/connect maps 404 → `StaleIdError`; keep pushes idempotent until success (flip/dedup after OK); one `resolume_http_client()`, no connection reuse; a fetch can hit Arena MID-LOAD (PP: 27 tag-less clips) and a deck switch changes every clip id, both with NO 404 → `provisional_mapping.rs`: per-deck last-good kinds, suspect → follow-ups 2/5/15/30/60 s (select! deadline, never a timer), deck check `decks/by-id/{id}` in `ensure_mapping_for_push` + on the tick (switch → inline refetch, failed check → push anyway), lane refetch re-armed on every follow-up step, a used one waits only 3 s (owner: no text skipped; only a deck accepted as lacking a kind stops refetching), an unchanged composition settles as the deck's content; mock Arenas listing `decks` must serve the deck route | `.claude/rules/resolume-mapping-refresh.md` (auto-loads on `resolume/driver.rs`, `resolume/mod.rs`, `resolume/mapping_refresh*.rs`, `resolume/provisional_*.rs`, `resolume/keepalive_tests.rs`, `handlers.rs`, `bible_clear.rs`, `port_drift.rs`, the mocks + settings card) |
| NDI `ndi_frames_live` per-session Cell vs shared-signal desync (#757/#732/#500): never write the shared signal `false` without resetting the `FrameStats` Cell; same-source reactivation must not reset the gate; ticker self-heal + pure/clock-wired host-test split | `.claude/rules/ndi-frames-live-desync.md` (auto-loads on `pages/stage.rs`, `pages/stage_events.rs`, `components/stage/ndi_frame_stats.rs`, `ndi_health_ticker.rs`, `ndi_video.rs`) |
| Settings tab (#819): shared `ui-button`/`ui-toggle` + field look from `controls.css`, Slovak copy, state text via `row_status::state_label` (#875 H4); ONE `.settings__form-row` system (never a per-card override — the 220 px-gap bug), list rows/badges/editor in `settings_lists.css`; list cards = thin cards over the shared `list_card::ListCard` (fetch/save/delete/rows) + `host_editor::ListEditor<F>` state machine over the card's `EditorForm` (#852 C1b-1: `connection_form::ConnectionForm` for Resolume/Android, all copy in `CardText`; one editor per card, card-level draft, `trigger_lock` saving/unsaved guards, removed-elsewhere toast); row text ≥4.5:1 on #334155; row key = id + shown/edited fields, never status or `updated_at` (port drift bumps it); listening mics card (#852 C1b-6) = `MicForm` over the whole-list `GET|PUT /listen/mics` (read-change-PUT per mic, race accepted for ≤ 4 mics, server 422 inline, ids from the role, quiet `GET /listen/mics`; C1b-7: 2 s `/listen/status` poll only while on screen (a hidden panel forgets the status), stale after 2 failures, per-day recorder switch bound to a `Memo<bool>`, locked without a mic, indeterminate while unknown) | `.claude/rules/settings-ui.md` (auto-loads on `pages/settings/**`, `styles/settings*.css`, `tests/e2e/settings*.spec.ts`) |
| Stage displays drop-out (#793): launcher adb reads tri-state (never install/uninstall on an adb error), never churn a `device` target (disconnect only after 3 stuck cycles), stage WS applies EVERY event via a handler (no coalescing last-event signal), snapshot-driven layout reconcile + reconnect resync, `routeWebSocket` lost-frame E2E, WS end-reason / real peer IP / layout-switch logs, per-display layout adopted from heartbeat ACK + diag frames (#797); a dead page heals (#990): inline boot guard in `index.html` reloads a failed/stuck start, the keep-alive re-fires the VIEW intent after 3 min with no live connection from the display IP (back-off 5 → 60 min), APK recreates a dead WebView; a TV's new address is picked up by itself (#1062): the page's persistent `client_id` binds to the Android row, only a direct LAN peer announces (never the tunnel), a bound display that connects from a new IPv4 moves an IP-literal row's host unless another row has that address (`display_announce` audit, write re-checked against the row, `RefreshConfig` only), a foreign id never steals or re-binds a row | `.claude/rules/stage-live-sync.md` (auto-loads on `ws/stage.rs`, `pages/stage*.rs`, `pages/camera.rs`, `live.rs`, `stage_connections.rs`, `android_stage*`, `index.html`, `build-ui.sh`) |
| Song start (#1010, #1095): a snapshot describes ONE song; the stage belongs to whoever showed the slide (AbleSet's notes / the operator, saved as `feature.stage.driver`, the broom keeps the owner) and a song change clears ONLY AbleSet's slides; A → B → A under 1.5 s (`STEADY`) brings the text back; an index-0 note waits for a read ASKED after it (`SETTLE` 0.4 s, `MAX_WAIT` 2.5 s after the last, `MAX_TOTAL` 4 s after the first first note; stage shows no song, `songStartPending`), later notes queue in order, mid-song notes never wait; AbleSet confirms the song every 250 ms for the WHOLE song (`If-None-Match` → 304; only a host that sends no headers backs off, ≤ 1 s while notes come), a change found late shows the LAST note since the song's first-slide note for the right song at any slide, header chip "AbleSet: pieseň neoverená" when slides run 5 s unconfirmed; `NoteStamp` = the operator's slide / layout choices are newer than older notes (a newer layout skips only the marker); 100 ms reads only during a wait; from an EMPTY stage → starts only a song the operator opened; no pool (production or test) starts the sqlx maintenance task (`Repository::sqlite_pool`, #1012) | `.claude/rules/song-start.md` (auto-loads on `osc/**`, `ableset.rs`, `ableset/**`, `state/song_start*.rs`, `stage_state.rs`, `stage_display.rs`, `broadcasting.rs`, `pool_tests.rs`, `arrow_step.rs`, the spec) |
| AI status on `/healthz` + `/ai/status` (#760): ONE shared `evaluate_ai_status`; backend-agnostic `{connected,error,model}` (no OAuth fields, OpenRouter-ready); `/healthz` served through a per-AppState SWR cache (30s TTL, background refresh, single in-flight) so operator-tab fan-out never storms the backend — `/ai/status` stays live; render code in `router/ai_health.rs` + cache in `ai/health_cache.rs`, not the over-cap `router/ai.rs`; deploy gate `connected:false`→non-blocking `::error::`, `modelValid:false`→hard-fail | `.claude/rules/ai-health-endpoint.md` (auto-loads on `router/ai.rs`, `router/ai_health.rs`, `router.rs`) |
| AI chat conversations (#1076): one per browser (`conversationId` on chat / conversation / clear, 422 without it, no shared fallback), UUID in `localStorage` (`api::ai::conversation_id`), server map of 32 evicting the longest idle not in a turn, one turn at a time per conversation (`Turn`), clear in place + generation (a running turn never brings messages back), reads never wait, deploy gates use `deploy-ai-check` | `.claude/rules/ai-conversations.md` (auto-loads on `ai/conversations.rs`, `router/ai.rs`, the UI's `api/ai.rs` + `pages/ai.rs`, the AI specs) |
| AI agent loop + bible validator (#784): composer emits the reference the validator sees (`format_verse_range` comma-lists) so `normalize_reference` must accept every composer output; `run_agent_with_guard` seam for race-free budget tests; `##`-marker trick for a deterministic rejection; GaveUp is not an outage (no `AiCallHealth` write); chip fold/probe cross-crate prefix `posledné AI volanie zlyhalo` | `.claude/rules/ai-agent-loop.md` (auto-loads on `ai/agent*.rs`, `ai/bible_validator.rs`, `ai/tools/bible_presentation.rs`, `components/ai_status.rs`) |
| API stage layouts (#799): `api` + `api-ambient` (fullscreen NDI/CG + lyric overlay only while text), optional `currentTranslation`/`nextTranslation`, persisted text mode original/translation/both carried in the api snapshot (`textMode`) + `LiveEvent::StageTextMode`; ONE `is_api_stage_layout` predicate; layout+mode stamped under the layout read lock | `.claude/rules/api-stage-layouts.md` (auto-loads on `state/api_stage.rs`, `state/stage_text_mode.rs`, `router/api_stage.rs`, `components/stage/api_*.rs`) |
| Deploy workflow SSH alias safety (#795): shared runner `~/.ssh/config` — write `Host deploy-target` BEFORE ssh-keyscan (`id: ssh_setup`), always()/failure() remote steps gated on `steps.ssh_setup.outcome == 'success'`; a running Cloudflare tunnel with an unchanged token is never restarted, nor one systemd is restarting; a failed change puts the tunnel back as it was; one run at a time (flock), child output in a root-only log (#1009, `ensure_cloudflared.sh`, invariant 9); enforced by `scripts/ci/check_deploy_workflows.py` in the quality job | `.claude/rules/deploy-workflow-ssh.md` (auto-loads on the 4 deploy workflows) |
| Rig PC NICs = dstack's NIC standard (#1045): pinned tag + sha256 of the standard + Linux checker, `nic_standard.py apply` writes only the checker's FAILs (never a copied value, never a guess), early + online boot units, value changes asked of dstack | `.claude/rules/nic-standard.md` (auto-loads on `scripts/deploy/nic_standard*`, the two units, `deploy-site.yml`) |
| Bible slide composer (#828, #824): split by the LONGER of main/translation in `chars()` (never `.len()` bytes), the limit is a HARD maximum: a verse that does not fit alone is split into the fewest parts that do, main + translation into the same N, `16a. `/`16b. ` lines, one shared `verse_split.rs` for both composers + no lone-verse exception in the validator (#1026, reverses #434); a whole chapter loaded without an end verse labels each slide with its OWN verses (`ReferenceScope::EachSlide`, `4:14`, `4:3a`), an explicit start+end keeps start-end (#1028); per-slide char-count badges share the same rule; the secondary reference names the SECONDARY book on the live AND the legacy `/bible/trigger` path (`state/bible_labels.rs`), legacy lookups by canonical code; one wall path for every show (`show_bible_on_wall`, `BibleUpdate` = `slide_output` only, #850 A2b); saved presentations re-packed to a new limit on request (#1039, `slides/repack.rs`, same `SlideDraft` + `split_verse`) | `.claude/rules/bible-slide-composer.md` (auto-loads on `slides/compose.rs`, `state/bible.rs`, `state/bible_labels.rs`, `resolume/handlers.rs`, `pages/bible_slides.rs`) |
| Operator slide grids (#832): per-browser slides per row 1–8 via the inherited `--operator-slide-columns-choice` on `body` (phone query sets only the default), non-throwing `state/session.rs` (JSON strings kept), stepper follows the phone default, dense cards at 6+, nothing may assume 3 columns (`slide_list_scroll` reads the computed tracks); ←/→ move song slides only on Piesne in Live mode (#850 B2d, `state::global_keys`); Edit mode is never moved by stage changes (#853): stage auto-scroll Live-only, AbleSet Follow never switches songs in Edit (`components/stage_follow.rs`, catches up on the switch back to Live, an explicit Follow ON click still syncs; an open waits in `follow_pending` and moves the selection only when its song is shown — never before; songless API-layout frames are not stage changes and the catch-up paths read `follow_stage`), no late answer replaces a newer song and an unshowable one never stays selected (`song_load::show_when_loaded` + `OnFailure`, `is_still_selected`, structural edits via `apply_structural_slides` / `is_shown`), a newly shown song opens at the top unless a Follow open showed it (`follow_landing` → the stage slide), card classes derived from signals (never DOM-poked), song list reads the stage song via a `Memo` | `.claude/rules/operator-slide-grid.md` (auto-loads on `components/slide_columns.rs`, `slide_list.rs`, `slide_list_scroll.rs`, `slide_save.rs`, `slide_reorder.rs`, `slide_selection.rs`, `presentation_list.rs`, `search.rs`, `stage_follow.rs`, `stage_preview.rs`, `pages/operator.rs`, `state/mod.rs`, `state/song_load.rs`, `state/slide_columns.rs`, `state/session.rs`, `styles/operator.css`, the two specs) |
| Remote Bible translation NLT (#826): `eng-nlt` fetched on demand from Tyndale's NLT API (`api.nlt.to`), never stored/bulk-copied/committed; ONE dispatch in `state/bible_source.rs` (never call the repository's Bible reads elsewhere); books/chapters + book names from `eng-kjv`, listed last and only with eng-kjv; ≤50-verse chunks, the API clamps out-of-range requests (filter!), `1Thes`/`1Jn` abbreviations; `RemoteBibleError` → 503/502 "NLT nedostupné" for NLT as main, while an unavailable NLT SECONDARY loads main-only + a `warning` toast (30 s fail-fast after the API was unreachable); `NLT_LONGER_CHAPTERS` extends the KJV structure (3 John 1, Revelation 12) | `.claude/rules/bible-remote-translations.md` (auto-loads on `bible_remote/**`, `state/bible_source*`, `state/bible.rs`) |
| AI backend config (#761, bundled proxy removed #762): OpenRouter via env; `PRESENTER_AI_*` WIN over the DB `ai-settings` row on the EFFECTIVE path only (`resolve_effective_settings` + `router/ai_env.rs`), never the raw persist/display path; effective `apiUrl` = env → DB → default `https://openrouter.ai/api/v1` (`DEFAULT_AI_API_URL`); deploy writes 0600 `/etc/presenter/ai.env` (`EnvironmentFile=-`) from `OPENROUTER_API_KEY`+`AI_MODEL` in all three workflows; `DEFAULT_AI_MODEL`=OpenRouter slug; attribution headers in `ai/client.rs` | `.claude/rules/ai-backend-config.md` (auto-loads on `router/ai.rs`, `router/ai_env.rs`, `ai/mod.rs`, `ai/client.rs`, the 3 deploy workflows, the 2 units) |
| Šepkár tips (#852 S1a/S1b): site-local `interpreter_tips` (no sync), rules + limits once in core `interpreter_tips.rs`, state-layer `TipRefusal` → 422 / 429 + Retry-After, duplicate = pair + its note (or the note alone) within 2 min not dismissed, create = one at a time (`create_lock`), full-list `LiveEvent::InterpreterTips` after every write + the minute boundary task (publishes serialized), injected `TipClock`, retention by `service_date` | `.claude/rules/interpreter-tips.md` (auto-loads on core `interpreter_tips.rs`, the migration, the entity, repository/state/router `interpreter_tips*`, the two pages, `components/interpreter/**`, `ws/passive.rs`, `state/interpreter.rs`, the two stylesheets, the spec) |
| Listening ingest (#852 C1a; Dante via in-process `dlink`, `listen/dante/`: #933 two FIXED mono RX channels `mic 1`/`mic 2` = mics `dante-mic-1`/`-2` published after the saved VBAN list whenever the iface env is set, never a setting, rtrb tap → same chain): VBAN codec ported from songplayer `vban_packet.rs` @ dd551b7d + typed-reject decode, mic list ships EMPTY (no socket until saved, validate mode never binds, startup read under the save lock), the receive loop never waits (drop-oldest chain queue), sender IP parsed once and peer IP canonicalised, counter rule gap ≤ 1 s = silence / late = drop / > 1 s = resync, a second sender locked out until the first is silent 3 s, a rename keeps the mic and its chain (generation-gated chain writes), rubato `=5.0.1` `Fft` 20 ms chunks → 16 kHz frames counted with their level and sent to ONE never-waiting `broadcast` per mic id (C1b-2, 128 frames), WARN gates read the health counters, whole-list `GET|PUT /listen/mics`, quiet `GET /listen/status`; recorder (C1b): `<root>/<YYYY-MM-DD>/<mic>_<HHMMSS>.wav`, root env or `recordings` next to the DB, 30-day retention once per local date, the first pass 10 min after the start (own files only, never a link), per-DAY toggle `listen.recorder` `{enabledFor}` via `PUT /listen/recorder` (a restart resumes only the same day; audited; a day after today is cleared at startup AND by the running supervisor), one writer per mic: lazy file, ≤ 50-frame batches in `spawn_blocking`, header patched per batch, `create_new` only, lag counted + gated WARN, a lag ends a batch; a new file when the audio is > 1 s from the wall clock either way (never on the batch gap alone), frames after midnight dropped, restart back-off 1…60 min counted from the failure | `.claude/rules/listen-vban.md` (auto-loads on core `audio/**` + `listen/**`, server `listen/**`, `state/listen.rs`, `router/listen.rs`, `scripts/dev/listen/**`) |
| Guest transcription, Soniox (#852 C3): never a client WS ping (keepalive while gated), key only in the upgrade's Bearer header, the measured `stt-rt-v6` config, gate 10 s / park 5 min / resend from the last FINAL (≤ 5 s) / rollover 280–295 min / stop on 401·402·403·400 and > 20 connections in 10 min, guest mic only, the daily cap counts connected time; tests reach Soniox only through the scripted mock / a fake `StreamingAsr` (E2E default: dead loopback `ws://127.0.0.1:9`, no key); deploy writes the 0600 `<etc>/listen.env` from the `LISTEN_SONIOX_API_KEY` secret (empty secret removes it, deploy goes on; invariant 7 of `check_deploy_workflows.py`), the dev deploy deletes prod's transcription rows; the live check of Soniox + Gemini after each deploy (C7a, a job of its own per site that no job needs, `POST /listen/providers/check`, no audio): Soniox's pass is the 400 "No audio received.", and `ok` never proves a balance | `.claude/rules/listen-asr.md` (auto-loads on `listen/providers*`, `check-listen-providers.yml`, `check_listen_providers.py`, `listen/soniox/**`, `listen/asr.rs`, `listen/transcription/**`, `transcript_hub.rs`, core `listen/{transcript,ws,transcription,context}.rs`, `router/listen_ws.rs`, `state/listen_transcription.rs`, the fake-Soniox E2E files) |
| Guest live translation (#999): a guest-only LISTENER (`PRESENTER_GUEST_PORT`, SNV 8099; the public no-login tunnel points there, never at 80 — fail closed, arch review): `router::build_guest_router` serves ONLY `/` = the WASM page `pages::guest` + manifest/SW/icons/`/ui-pkg`/`/healthz`/`/listen/guest/*`, everything else 404; the main port's `/` stays the SSR home — phone first, English copy, language names in English with their own name in brackets (owner 28.11: "Ukrainian (Українська)"), Play = the iOS audio unlock, AudioWorklet `guest-player.js` with a 150 ms jitter buffer, Wake Lock; operator QR page `/ui/guest-qr` (`https://<PRESENTER_GUEST_HOST>/`); server `listen/translate/` = ONE Gemini Live Translate session per ACTIVE language shared by its listeners (≤ 4 languages, 480 language-minutes/day, LINGER 60 s), audio sent only while the mic is voiced (+2 s hangover, 1 s pre-roll), 1007 = key stop, 1008 inactivity = reconnect at once with the handle, `goAway` = next connection with the handle then a 4 s drain; `GET /listen/guest/ws?lang=xx` (core `listen::guest` wire); the page shows the language's hourly price and this device's share (C1: Gemini's `usageMetadata` increments added up, split between the listeners of that moment in `CostMeter`, the day's sum in `localStorage`); key in `listen.env` (invariant 7); the hostname is a public tunnel with NO Access app (airuleset publish-app) | `.claude/rules/listen-guest-translate.md` (auto-loads on `listen/translate/**`, `router/listen_guest*`, `main.rs`, `pages/guest/**`, `state/guest.rs`, `ws/guest.rs`, core `listen/guest.rs`, `guest-player.js`, the guest spec + fake) |
| Tablet verse switching (#1009): hard budget tap → verse on `/stage` and Resolume clip connect (median ≤ 300 ms, each < 1 s, CPU 4× slower, no retry), E2E in the ordinary shards; the newest tap wins = per-page `seq` + a server time the tap is PROVEN to come after (never a device clock, an arrival or a "fresh enough" limit), an id per server start and only an ANSWER to a request sent while the page knew server K switches to another (a late live event or overtaken answer only triggers rate-limited `/bible/wall` reads), one 10 s deadline the server holds too, judged and applied under ONE lock (`change_wall`, nothing under it waits for a device) in a task an abort cannot cancel, idempotent retry, ≤ 64 pages, no `tap` in the body = the old behaviour; rules change only with `wall_tap/scenarios.rs` (the real server order against the real page, 11 000 random timelines, clocks drifting 0.1 % and set); an older server's `{"success":true}` / 204 = final; pending / failed card ≠ on the wall, next attempt after 2 s, the limit is a timer race (Safari 12); previous tap's time in `presenter::bible::tap` | `.claude/rules/tablet-verse-switch.md` (auto-loads on core `wall_*`, server + UI `wall_tap*`, `server_clock.rs`, `state/bible.rs`, `resolume/mod.rs`, `pages/tablet/**`, `api/limited.rs`, the spec) |
| Interpreter's Bible places (#1042): ONLY the guest's speech (core `guest_mic::interpreter_hears`, the column's rule), detected on the TAIL on a detector clone (≤ 1 s to the tablet), own list `listen/places.rs` + `LiveEvent::InterpreterPlaces` + `GET /interpreter/places`, translation named, history ≥ 3; his OWN reader in the right column (`/bible/study/chapter`, ◀ ▶ across books), never the wall; the place's words underlined in the transcript (`PlaceDto::said` + pure `mark_runs`) | `.claude/rules/interpreter-places.md` (auto-loads on `listen/places*`, `guest_mic.rs`, `state/interpreter_places*`, `components/interpreter/{places,reader,transcript}.rs`, the page, the spec) |
| Interpreter tap-a-word (#852, owner 07.12 + 08.12.2026): the column stays English only; a tapped word shows its SENTENCE in Slovak in the right column (`PREKLAD VETY`, ≤ 3 taps) — Soniox one-way translation `sk` in the same stream (`PRESENTER_LISTEN_SONIOX_TRANSLATION`, on unless `off`), translated tokens are final, untimed and follow their originals run by run (measured 08.12); alignment per segment, never per word (a sentence waits ≤ 3 s for its last segment's translation); `translation` on sentence + tail (+ tail `startMs`), stored in `listen_transcript.translation` | `.claude/rules/interpreter-words.md` (auto-loads on `listen/transcript*`, `listen/ws.rs`, `soniox/{wire,config}.rs`, `transcript_hub.rs`, the repo, `components/interpreter/{transcript,words}.rs`, `state/interpreter_words.rs`, the page, the spec + fake) |
| Verse suggestions from the mics (#852 C4): pure core `listen/detect/` (numbers per word, the A resolver's table only, translation names = a barrier, 2-min per-mic memory, sk → main / else eng-kjv numbering), server `state/bible_suggestions.rs` (hub task, a 3 h / 30-card history, `LiveEvent::BibleSuggestions` full list = the T3 wire), console "Návrhy AI" (tap previews, only ZOBRAZIŤ sends); #1043: a 3 h history with speaker + passage text, the per-operator "AI tipy" switch (off by default, every switch off at midnight, `listen.aiTips`) and the transcription demand gate (an interpreter screen open or tips on) | `.claude/rules/verse-suggestions.md` (auto-loads on `listen/detect/**`, `bible_suggestions*`, `suggested.rs`, the spec) |
| Request log + `presenter::bible::show` (#850 O1): TraceLayer span on tower-http's `make_span` target, quiet poll/asset paths = no span, 5xx = WARN, client strings quoted, client IP = the #793 rule, `sqlx=warn` in every default `RUST_LOG`, drop-ins override `RUST_LOG` (dev's `gst-debug.conf` hides request lines; deploy.yml/release.yml fail when the running service's `RUST_LOG` is not the unit's), timer-polled GETs quiet (writes on the same paths stay logged), a silent WHEP poll (POST 204) has no response line, the request span prefixes every handler line, `src/tracing_capture.rs` = the ONE log-test helper | `.claude/rules/observability.md` (auto-loads on `router/request_log.rs`, `tracing_capture.rs`, `router/integrations/ndi_whep.rs`, `router.rs`, `state/bible_show_log.rs`, `main.rs`, the units, `deploy.yml`, `release.yml`) |
| Cloudflare Access reconcile (#850 §9): config outside the public repo, dry run first (4× `ok`), never deletes, `update_app` unverified live | `.claude/rules/cloudflare-access.md` (auto-loads on `ops/cloudflare/**`) |
| Bible reference resolver (#850 A): generated name table (never hand-edit; generator `--check` in CI), Python↔Rust fold parity via `fold-cases.json`, data decisions (Ab = Habakkuk, P.Š. no-fold, Mr); A1b: structure filter, SHORT_DEFAULTS + `<=` ambiguity, corpus alternatives rule | `.claude/rules/bible-resolver.md` (auto-loads on `bible/resolver/**`, `canonical.rs`, the generator, `data/bible-book-names/**`) |
| Bible import (#851 D1): MySword `<FI>[…]<Fi>` notes go with the space before them, bare `[…]` stays (translation text), `<TS>` headings go, no space before `. , ; : ! ?`; USFM `\f`/`\x` go with their text, leading `¶` goes after the markers, `\s1`/`\d`/`\ms` lines never join a verse; every parse change bumps `PARSER_VERSION`; synthetic archives + the bundled-KJV corpus test; T1 post-deploy SQL; only the public-domain KJV is in `data/bibles/` — SEB/ROH/SEVP/MIL come from the private repo `zbynekdrlik/presenter-bibles`, checked out into the gitignored `data/bibles-private/` (deploy key `BIBLES_DEPLOY_KEY`, never in the public release tarball), guarded by `scripts/ci/check_public_bibles.py` (#859) | `.claude/rules/bible-import.md` (auto-loads on `presenter-bible/src/**`, `bible_digest.rs`, `ingest_bibles.rs`, `repository/bible/import.rs`, `data/bibles/**`, `check_public_bibles.py`) |
| Study page `/ui/study` (#851 S1–S5): never reaches a wall (T11); ONE chapter read `api/study.rs::load_chapter` (`POST /bible/resolve` with `characterLimit: 1`, `/bible/passage` cannot answer a chapter) until D4; every view and sheet has a URL (`StudyRoute`); named bookmarks (#915) = server list per Access e-mail, `s=zalozky`, "Pridať záložku" adds in one tap (#932), `nav.rs` owns the moves, `StudyHistory` mirrors the browser list; settle marker `data-loaded-for`; field = the console's row builder; no dead buttons, no client-side scope filter; S5: `VerseBody` = the ONE verse renderer, word sheet `w`/`wv` (a place naming no word closes it), Strong's list kept for Back | `.claude/rules/bible-study.md` (auto-loads on `pages/study/**`, `state/study*.rs`, `api/study.rs`, `styles/study.css`, `router/study_pwa.rs`, `tests/e2e/study-*`) |
| Study read-aloud (#1051): Soniox TTS verse by verse → ONE MP3 per chapter + verse starts (ID3/Xing stripped, frame-counted), cached next to the DB (sha256 key, LRU, `usage.json` monthly characters), one synthesis at a time, cap checked first, the Soniox key of `listen.env`; UI = `VerseAction::Listen` first, page-level `<audio>` unlocked in the tap (iOS), player bar in the chapter bar's place, `data-reading=now|done`, `s=citanie` sheet, next chapter at the end | `.claude/rules/study-audio.md` (auto-loads on `study_audio/**`, `pages/study/audio.rs`, `state/study_audio.rs`, the specs) |
| Reading plan in Study (#1067): references-only data from the owner's xlsx (`gen_reading_plan.py`), bound on the server by the one resolver (MIL first, SEB for non-Gospel passages), `view=plan` / `view=plan&day=N` from the ☰ row (today's day opened), the day read aloud = a playlist of verse ranges over the #1051 chapter recordings (seek inside a loaded chapter); a bookmark folder reads and plays the same way (#1070: shared `pages/study/passages.rs`, `view=folder`) | `.claude/rules/reading-plan.md` (auto-loads on `data/reading-plans/**`, `reading_plan*`, `study_plan*`, `pages/study/plan*`, `passages.rs`, `folder_view.rs`, `audio/playlist.rs`, the specs) |
| Talk summaries in Study (#1080): YouTube link → pinned yt-dlp json3 captions (none → audio → Soniox `stt-async-v6`, same key as listening) → ~30 s stamped paragraphs → ONE structured `ai::client::call_structured` → verses bound by the one resolver (main translation, then KJV) → `talk_summaries`; job in its own task, page polls `view=zhrnutie&id=N`; paid-AI gate `PRESENTER_TALK_SUMMARY=on` only via deploy input `talk_summary` (SNV), never PP | `.claude/rules/talk-summary.md` (auto-loads on the talk-summary files, the pin, the spec) |
| Bible places in the study reader (#1048, sheet v2 #1089): OpenBible geocoding (CC BY 4.0, pinned; + modern/image jsonl for up to 4 Commons photos and the Wikidata id) → generated `data/places/places.json` (Slovak stems found in SEB/Roháček, names only; `gen_study_places.py --check` in e2e shard 1/5), one matching rule in generator + `presenter_core::bible::places` (stem + table endings, case-sensitive, chapter then neighbours), `/bible/study/chapter` `places` + `GET /bible/study/places/{id}`, sheet `s=miesto-<id>`; v2 (#1089): AI stories made at the FIRST tap, stored, remade on Aktualizovať — article per place (ONE call with OpenRouter web search + strict schema, news cited by the search's URLs, oEmbed-checked videos, open-licence photos) and era scene per KJV chapter (areas/routes/points dropped-not-fixed), `place_stories` + `place_ai_calls` (daily cap 40), peer copy before a paid call; era map = vendored MapLibre 5.24.1 driven from Rust, `era-style.json` with no symbol layer, no 3D terrain (ReadPixels console warnings); verses come in the READ translation's numbering (#1052, `?translation=`, `kjv_numbering` from verse counts only: titled psalms, moved chapter boundaries) | `.claude/rules/study-places.md` (auto-loads on the generator, `data/places/**`, the matcher, the sheet + map + story files, the specs) |
| Sermon preparation (#851 P/E): core = deletions + emphasis on token indices, `render_item` is the only truth for wall text, labels mark only run edges (`16b-18a`, `5-7, 9`), one `translation_short_code`; E1/E2 study views: all writes in one queue on the sermon revision | `.claude/rules/sermon-prep.md` (auto-loads on `bible/sermon/**` and the later sermon files) |
| Operator on a phone (#850 B1): ONE phone-shell query → `body[data-shell]` + `AppContext::phone_shell`; bottom tab bar (left rail in landscape) + shared `view_nav` (Slovak labels), burger gone; 16 px fields under a coarse pointer (`!important`); touch slides trigger on click unless moved > 10 px; no stage-preview iframe on phones; U8: Viac sheet (one mount, every close goes back once, stage confirm from a phone), a poller that can unmount cancels its timer through `StoredValue::new_local` | `.claude/rules/phone-shell.md` (auto-loads on the shell files, `header.rs`, `slide_list.rs`, `phone_shell.css`, the two specs) |
| Verse console (#850 B2): selectors kniha · kapitola · od · do verša (#1025, `bible_console_pick`: preview / after a show the wall; a change = a `Picked`, preview only); the ▾ translation list portalled to `<body>`, `position: fixed` (#1027); the reference resolved in the browser against the MAIN translation's `/bible/books`; pure half in `state/bible_console*.rs` (host tests over the core's structure fixtures); row keys carry label + detail; `Picked` valid for its input + main translation only; preview answers applied only while their key is current; settle markers on `[data-role=bible-console]`; the console is the whole Live tab on phone and desktop (B2c), the only writer of the grid; words without a reference search the main translation (U9, the only verse search), a tap only previews; window keys on Biblia (B2d, `state::global_keys`): ←/→ step the preview, never the song, Space or `/` focus the field | `.claude/rules/bible-console.md` (auto-loads on `pages/bible_console/**`, `state/bible_console*.rs`, `bible_console.css`, the spec) |
| GUI usage log (#913, #1061): read `GET /ui/usage` on SNV before deciding what a screen shows or gives room to, the phone first; per control count / kinds / distinct days / first+last use; ONE gesture = one count (click / change / typing run / submit), every control needs its OWN `data-role` (`ui-usage.spec.ts` walks the pages), roles only, never text, nothing in an automated browser (specs that count hide `navigator.webdriver`) | `.claude/rules/ui-usage.md` (auto-loads on `pages/**`, `components/**`, `styles/**`, the usage files) |
| Reader identity (#915): only a verified Cloudflare Access JWT names a person (RS256, site AUD, team issuer; the bare e-mail header is ignored), then a signed `presenter_device` cookie remembers the browser for the church Access bypass; one middleware + `AccessEmail` extractor; per-site `access.conf` drop-in | `.claude/rules/access-identity.md` (auto-loads on `access/**`, `router/access_identity*`, bookmarks/sermons routers, the spec) |
| Dependency bumps + advisory ignores (#522): every RUSTSEC ignore is listed in BOTH `deny.toml` and `.cargo/audit.toml`; run `cargo tree -i` for every holder (direct ones too); `cargo update -p <parent>` from the committed lock, never `-p crate@old`; prove an import parser's output is identical before skipping a parser-version bump | `.claude/rules/dependency-updates.md` (auto-loads on `Cargo.lock`, `Cargo.toml`s, `deny.toml`, `.cargo/audit.toml`) |
| Running Playwright specs locally (CI artifact or local build, the 8091 clash with presenter-dev, the build-ui tools) | `.claude/rules/local-e2e.md` (auto-loads on `tests/e2e/**`, `playwright.config.ts`, `build-ui.sh`) |
| Local HTTPS (#1011): the main router also on 443 for ONE name (`https/`, opt-in, off in validate mode, never the guest router, port 80 and the tunnel untouched, no redirect, no HSTS); exact SNI + `Host`, foreign `Origin` writes/WS = 403, every proxy header removed + `DirectHttps` (never a tunnel request); Let's Encrypt over DNS-01, direct or delegated `_acme-challenge` (public CNAME followed over DoH, never the LAN resolver; a second resolver checks the TXT; only our own TXT is ever added or removed; production = direct); due by ARI, else at 1/3 of the lifetime; a wait on disk before EVERY question to the CA; release builds unwind, but only the supervised HTTPS runs (`panic_policy::contained`) survive a panic, everywhere else the hook aborts (`panic_policy.rs`); every URL is still checked with `http::Uri` before instant-acme gets it; files per CA and name, key + chain in one 0600 file; a new chain must verify to the pinned ISRG Root X1 (iOS 12.5), else it is held back (`held.pem`) until an hour before the old one ends; `https.ok` / `problem` / `state` on `/healthz`; `tls.env` only from the canonical deploy step (invariant 8), replaced as a whole; opt-in 443 check in a job of its own that fails on any bad state in `https.states`; the held certificate is served from memory only, never over a trusted `certificate.pem`; router entry = a CNAME, never an A (`check_lan_dns.py`); rollback = the router entry FIRST; behind dcontroller's HAProxy `mode tcp` SNI pass-through (#1078): loopback bind + a REQUIRED PROXY v2 header read before TLS (`https/proxy.rs`, `ppp`), its source = the `ConnectInfo` peer, guard + one-name rule unchanged | `.claude/rules/local-https.md` (auto-loads on `https/**`, `main.rs`, `check_lan_dns.py`, the spec) |
| UI payload (#850 B1c): `build-ui.sh` = `wasm-opt -Oz` (MVP features — the Safari 12 gate) + brotli/gzip siblings; size profile in the crate's `.cargo/config.toml` (a manifest profile loses to the root config); `wasm_ui.rs` picks by Accept-Encoding (LAN http = gzip, HTTPS = brotli), never a runtime compression layer; `ui_size_budget.json` checked in the build job; `@perf-phone` only via `ui-perf.yml` | `.claude/rules/ui-payload.md` (auto-loads on `build-ui.sh`, `wasm_ui.rs`, the budget files, the payload specs) |

## Always-Rules

- **Box dimensions** — NEVER change stage layout box sizes or positions without explicit user instruction. Explain the constraint and ask what dimensions they want.
- **Tablet triggers** — Tablet sends only `(presentation_id, slide_id)` to server; server looks up and broadcasts full data. NEVER reconstruct slide data in the tablet. Fixes go in WASM Rust (`tablet.rs`), not CSS.
- **Hardware features** — If a feature depends on external hardware/SDK (NDI, cameras, audio), ask the user about availability BEFORE implementing. Write tests for the real pipeline, not just the fallback path. Never report hardware features as done based only on CI green.
- **External API integration** — Always WebSearch + WebFetch official docs BEFORE writing integration code. Never guess API behavior. (AbleSet `/api/setlist` returns the full session; `internalMeta.skipped: true` marks songs not in the active set.)
- **Drag-drop** — A single middle-position E2E test is insufficient. Before claiming complete, verify in Playwright: empty list, drop above first entry, drop below last entry, middle-position drop.

---

## Project Overview

Presenter is a monolithic Rust application for church worship services, providing lyrics display, Bible passages, timers, and stage displays.

**Key Documentation:**

- Domain specifics: `docs/functional-needs.md`
- System architecture: `docs/architecture.md`
- Configuration reference: `docs/configuration.md`

---

## Versioning

The project uses **Semantic Versioning** with a single `X.Y.Z` format on both branches.

**Version location:** `Cargo.toml` workspace `[workspace.package].version` (always clean semver `X.Y.Z`)

**Build channel:** Dev vs production is distinguished via a compile-time `PRESENTER_BUILD_CHANNEL` env var (defaults to `"dev"`). Deploy workflows set this to `"dev"` or `"release"`.

**Version display:**

- `/healthz` returns `{"status":"ok","version":"0.1.2","channel":"dev"}`
- UI footer shows `v0.1.2 (dev)` or `v0.1.2` (release)

**CI enforcement:** `version-check.yml` validates version is valid semver and greater than the latest GitHub release.

**Release lifecycle:**

1. Dev work: version is `X.Y.Z`, push to dev, CI passes, dev deploy shows `vX.Y.Z (dev)`
2. Release: create PR dev->main, no version change needed, all checks green
3. Merge: Claude merges autonomously once every gate is green (user directive 2026-07-24), main deploys, production shows `vX.Y.Z`
4. Post-release: bump to next version on dev, continue
5. **PP (`companion-pp.lan`) is NOT upgraded with every release** (owner directive 2026-11-05: „nevydávať hneď do PP, až keď sa overia v SNV … kontrolovaný proces“). A merge to main deploys SNV only. A GitHub Release (→ `release.yml` → PP) is created only when the owner asks for it or PP needs a specific fix, and only for a version that has already run on SNV. Never run `gh release create` as a routine release step.

See `docs/architecture.md` for full versioning and release strategy.

---

## GitHub Actions (Primary CI/CD)

### Runner Architecture

This project uses a **mixed runner strategy**:

- **GitHub-hosted runners** (`ubuntu-latest`): All compilation, linting, testing, and security scans. Free for public repos.
- **One bare-metal local runner** (`self-hosted`): E2E tests (need running binary) and deployments (SSH to LAN hosts).

**Local runner host:** dev2, LAN name `dev2.lan` (same machine as dev server; its DHCP address moves, so never dial a 10.77.x literal — jobs on it reach the dev server as `127.0.0.1`)
**Local runner name:** `presenter-local`
**Local runner label:** `self-hosted`
**Config location:** `~/actions-runner/`

The local runner does NOT compile Rust — it only runs pre-built artifacts downloaded from GitHub-hosted build jobs. It needs: Node.js 22, Playwright chromium, rsync, and SSH access to LAN deploy targets.

**Deploy workflows** use SSH from the local runner to application hosts (`presenter-snv.lan` (10.77.9.25, static since 2026-12-09; was 10.77.9.205) for production, `127.0.0.1` (the runner itself) for dev, `companion-pp.lan` for PP releases).

Runner management commands (status, restart, re-register) live in the ci skill — see the Playbook Router.

### Workflows

| Workflow                | Trigger                    | Purpose                                                   |
| ----------------------- | -------------------------- | --------------------------------------------------------- |
| `pipeline.yml`          | Push to `dev`              | Full pipeline: checks → build → E2E → deploy-dev          |
| `deploy.yml`            | Push to `main`             | Build on GH runner, deploy to production via SSH          |
| `release.yml`           | GitHub Release published   | Build release, upload tarball, deploy to companion-pp.lan |
| `security-schedule.yml` | Weekly (Sunday) + manual   | Scheduled vulnerability scanning                          |
| `deploy-watch.yml`      | Every 15 min + after Deploy + manual | #1038: SNV/PRBA `/healthz` version vs main → redeploy (deploy.yml) or report issue; never PP |
| `import-data.yml`       | Manual (workflow_dispatch) | Re-import ProPresenter/Bible data                         |
| `mutation-full.yml`     | Manual (workflow_dispatch) | On-demand full-tree mutation sweep (`/mutation-sweep`)    |
| `ndi-latency.yml`       | Manual (workflow_dispatch) | On-demand NDI glass-to-glass latency guard on a quiet box (#386) |
| `pr-labeler.yml`        | PR opened/edited           | Auto-label PRs by changed paths                           |

**Pipeline dependency chain:** `branch-sync → [fmt, clippy, companion, version-check, security] → [test, quality] → coverage → build → e2e → deploy-dev`

Deploy-dev **cannot run** unless every check, test, build, and E2E job succeeds.

**NDI E2E split (load-sensitivity, #386):** The per-PR `e2e-ndi` lane runs the load-INSENSITIVE
NDI guards (decode / freeze / console / straggler / reactivate / reload in
`ndi-webrtc-synthetic.spec.ts`) — PRs still fail if NDI video is actually broken. The
load-SENSITIVE glass-to-glass latency assertion (`ndi-latency.spec.ts`, tag `@latency-ndi`) is
NOT in the per-PR pipeline: on the shared dev2 runner, concurrent CPU load (another project's
cargo-mutants / rebuilds) starves the in-browser sampling loop + GPU encoder and false-reds the
timing bound. Its bounds are unchanged — it runs on-demand on a quiet box via `ndi-latency.yml`
(same pattern as the #488 mutation full-sweep). Run it after NDI/WebRTC pipeline changes.

---

## Build & Run

```bash
# Development server
cargo run -p presenter-server

# With environment variables
PRESENTER_PORT=8080 cargo run -p presenter-server

# Release build (what CI produces)
cargo build --release -p presenter-server
./target/release/presenter-server
```

### Deployed Instances

Three instances run on separate hosts:

| Instance   | URL                     | Host             | Port | Service                 | Deploy Dir           | Trigger        |
| ---------- | ----------------------- | ---------------- | ---- | ----------------------- | -------------------- | -------------- |
| Production | http://presenter-snv.lan | presenter-snv.lan (10.77.9.25) | 80   | `presenter.service`     | `/opt/presenter`     | push to `main` |
| Dev        | http://dev2.lan:8080    | dev2.lan         | 8080 | `presenter-dev.service` | `/opt/presenter-dev` | push to `dev`  |
| PP         | http://companion-pp.lan | companion-pp.lan | 80   | `presenter.service`     | `/opt/presenter`     | GitHub Release |

```bash
# Check both services
systemctl status presenter presenter-dev

# View dev logs
sudo journalctl -u presenter-dev -f

# Restart dev only
sudo systemctl restart presenter-dev
```

---

## Banned Patterns (Production Code)

| Pattern              | Why Banned                      | Alternative                                   |
| -------------------- | ------------------------------- | --------------------------------------------- |
| `unwrap()`           | Panics in production            | Use `?`, `ok_or()`, or handle `None`/`Err`    |
| `expect()`           | Panics in production            | Use `?` with context via `anyhow`/`thiserror` |
| `panic!`             | Crashes the service             | Return `Result` or `Option`                   |
| `std::thread::sleep` | Blocks async runtime            | Use `tokio::time::sleep`                      |

**Note:** Test code (`#[cfg(test)]` modules) and WASM code (`presenter-ui` crate) are exempt from panic rules. WASM panics become browser-side JavaScript errors rather than server crashes.

---

## File/Function Limits (Enforced by CI)

| Metric         | Warning | Hard Fail | Exempt                                  |
| -------------- | ------- | --------- | --------------------------------------- |
| File lines     | >800    | >1000     | Migrations, tests                       |
| Function lines | >80     | >120      | Migrations, UI renders, router builders |

**Exempt patterns:**

- `m*_create_*.rs` - Migration files (declarative schema definitions)
- `render_*_ui` functions - Leptos component renders (HTML-like DSL)
- `build_router` functions - Route declarations

---

## Testing

### Test Commands

```bash
# Rust unit tests
cargo test

# Single test
cargo test test_name

# Playwright E2E (MUST pass before any merge)
npm run test:playwright
npm run test:playwright:headed  # Browser visible

# View Playwright report
scripts/dev/show-playwright-report.sh
```

### E2E Notes

- Tests must be deterministic: fixed seeds, stable timeouts
- Prefer retry-with-assert poll helpers over arbitrary sleeps
- **E2E timeout = build failure** - Optimize build caching, not extend timeouts

---

## Architecture

### Project Structure

```
data/
├── libraries/             # ProPresenter libraries (single source of truth)
└── bibles/                # Bible translation files
crates/
├── presenter-core/        # Domain logic (no server deps)
├── presenter-server/      # Axum HTTP/WS + Leptos SSR
├── presenter-persistence/ # SeaORM repository layer
├── presenter-migration/   # Schema evolution
├── presenter-importer/    # ProPresenter import
└── presenter-bible/       # Bible translation ingestion
```

### Key HTTP Endpoints

| Endpoint        | Purpose                      |
| --------------- | ---------------------------- |
| `/healthz`      | Readiness probe              |
| `/ui/operator`  | Desktop control surface      |
| `/ui/tablet`    | Touch-optimized controller   |
| `/ui/bible`     | Bible search/trigger UI      |
| `/stage`        | HTML stage display           |
| `/live/ws`      | Live updates (timers, stage) |
| `/companion/ws` | Bitfocus Companion control   |

---

## Environment Variables

| Variable                      | Default                 | Purpose                 |
| ----------------------------- | ----------------------- | ----------------------- |
| `PRESENTER_PORT`              | 80                      | Server port                                                          |
| `PRESENTER_DB_URL`            | `sqlite://presenter.db` | Database connection                                                  |
| `PRESENTER_COMPANION_ENABLED` | 0                       | Enable Companion socket                                              |
| `PRESENTER_COMPANION_PORT`    | 18175                   | Companion listen port                                                |
| `PRESENTER_LOCAL_PUBLIC_IP`   | unset                   | Church's public egress IP for LAN/WAN detection via Cloudflare Tunnel |
| `PRESENTER_ANDROID_STAGE_URL` | unset                   | Stage URL the launcher opens on every Android stage display via `am start -a VIEW -d <url> <package>`. Set per env in deploy units (prod `http://10.77.9.25/stage`, dev `http://dev2.lan:8080/stage`). Unset → launcher warns + skips. |
| `PRESENTER_STARTUP_MODE`      | `normal`                | `normal` = full boot. `validate` (#771) = deploy schema-validation probe: migrate + open DB + serve `/healthz`, but start NO integration/background task (NDI restore, Companion, OSC, AbleSet, Resolume, sync, Android launcher, tickers) and no AI probe. Used by the "Validate database schema" step in deploy.yml/pipeline.yml/release.yml so the probe never collides with the live service. Unknown value → `normal` (WARN). |
| `PRESENTER_NLT_API_KEY`       | `TEST`                  | Tyndale NLT API key for the remote `eng-nlt` translation (#826). `TEST` = anonymous: ≤50 verses/request, ≤500 requests/day; a registered key ≤500 verses, ≤5000 requests. |
| `PRESENTER_NLT_API_URL`       | `https://api.nlt.to`    | NLT API base URL (tests point it at a mock; the E2E default is a dead loopback). |
| `PRESENTER_DRIVE_URL`         | `https://drive.google.com` | Google Drive folder-listing base URL for the stream playback mirror (#843; tests/E2E point it at a mock, the E2E default is a dead loopback). |
| `PRESENTER_DRIVE_DOWNLOAD_URL` | `https://drive.usercontent.google.com` | Google Drive download base URL for the playback mirror (#843; same test treatment). |
| `PRESENTER_PLAYBACK_MAX_GB`   | `20`                    | Byte budget of the whole playback mirror in GiB (#843); a download that would pass it is refused with a Slovak status error. |
| `PRESENTER_LISTEN_VBAN_ADDR`  | `0.0.0.0:6980`          | Bind address of the VBAN receive socket for the listening microphones (#852 C1a); bound only while `listen.mics` is non-empty (it ships empty). The E2E harness uses `127.0.0.1:0`. |
| `PRESENTER_LISTEN_RECORDINGS_DIR` | `recordings` next to the sqlite file | Folder of the listening recordings (#852 C1b): `<dir>/<YYYY-MM-DD>/<mic id>_<HHMMSS>.wav`, a day folder is kept 30 days and deleted on the 31st. Prod / PP `/opt/presenter/recordings`, dev `/opt/presenter-dev/recordings`. |
| `PRESENTER_LISTEN_DANTE_IFACE` | unset | #852/#933: the box's Dante interface (SNV + PP `enp2s0.70`, VLAN 70; PP from its first release with #1004). Set → the Dante device runs with four fixed mono RX channels `mic 1` … `mic 4` (mics `dante-mic-1` … `dante-mic-4`, one per handheld; an unpatched one is silent), whatever the saved list holds; the source is Dante patching. Unset → no Dante device, no Dante mics (dev / CI / PRBA). Per-site like `DANTE_SUBNET`. |
| `PRESENTER_LISTEN_DANTE_NAME` | `presenter-listen` | #852: the in-process Dante device's name in Dante Controller (dlink). Each site's deploy sets its own: `presenter-listen-pp` / `presenter-listen-snv` (#1017, #1019). |
| `PRESENTER_LISTEN_DANTE_RATE` | `96000` | #852: the Dante network's sample rate (dstack #90: the site runs 96 kHz); dlink converts to 16 kHz on the device clock. |
| `PRESENTER_LISTEN_SONIOX_API_KEY` | unset | #852 C3: the Soniox key of the guest transcription (Bearer header only, never logged). Unset/empty → "Chýba kľúč", nothing connects. Deployed from the `LISTEN_SONIOX_API_KEY` secret into the 0600 `<etc>/listen.env` (`EnvironmentFile=-`); empty secret removes the file. |
| `PRESENTER_STUDY_TTS_VOICES` / `_MODEL` / `_MONTHLY_CHARS` / `_DIR` / `_CACHE_MB` / `_URL` | `sk:Adrian;en:Adrian;cs:Adrian` / `tts-rt-v2` / `1000000` / `study-audio` next to the DB / unset / `https://tts-rt.soniox.com` | #1051: the study read-aloud (Soniox TTS, the SAME `PRESENTER_LISTEN_SONIOX_API_KEY`; unset key = "Čítanie nahlas nie je nastavené"). Voice per translation language (owner pick 08.12: Adrian), monthly character cap, cache folder (durable; `_CACHE_MB` = an opt-in LRU cap, unset = none), API base; the sync peer (`PRESENTER_SYNC_PEER_URL`) is asked for a recording before any synthesis (E2E: dead loopback / a fake). See `.claude/rules/study-audio.md`. |
| `PRESENTER_STUDY_TTS_ANSWER_WITHIN_MS` | `20000` | #1067: how long `POST /bible/study/audio/chapter` waits for a synthesis before it answers 202 "preparing" (the page asks again; the Cloudflare tunnel cuts a request at 100 s). Never set it in a deploy; `study-plan.spec.ts` sets `0`. |
| `PRESENTER_LISTEN_SONIOX_MODEL` | `stt-rt-v6` | #852 C3: the Soniox real-time model; deployed from the `LISTEN_SONIOX_MODEL` variable via `listen.env`. |
| `PRESENTER_LISTEN_SONIOX_URL` | `wss://stt-rt.soniox.com/transcribe-websocket` | #852 C3: the Soniox WebSocket (`ws://` allowed; tests use a mock, the E2E harness a dead loopback `ws://127.0.0.1:9` with no key). |
| `PRESENTER_LISTEN_SONIOX_ENDPOINT_DELAY_MS` | unset | #852 C3: unset = endpoint detection off (the measured config); any whole number, 0 included, = on with `max_endpoint_delay_ms` clamped 500–3000. |
| `PRESENTER_LISTEN_SONIOX_TRANSLATION` | on | #852 tap-a-word: the Soniox one-way translation into Slovak in the same stream (the tapped word's sentence in Slovak on `/ui/interpreter`); `off` / `0` / `false` / `no` = off, unset = on, an unknown value = on + WARN. |
| `PRESENTER_LISTEN_GEMINI_API_KEY` | unset | #999: the Gemini key of the guests' live translation (`x-goog-api-key` upgrade header only, never logged). Unset/empty → the guest page says "Translation is not set up here", nothing connects. Deployed from the `LISTEN_GEMINI_API_KEY` secret into the same 0600 `<etc>/listen.env` as the Soniox key. |
| `PRESENTER_LISTEN_GEMINI_MODEL` | `gemini-4-live-translate` | #999: the Gemini Live Translate model (R3 decision #1033; a model id churns, so it is a setting); deployed from the `LISTEN_GEMINI_MODEL` variable via `listen.env`. |
| `PRESENTER_LISTEN_GEMINI_URL` | `wss://generativelanguage.googleapis.com/ws/google.ai.generativelanguage.v1beta.GenerativeService.BidiGenerateContent` | #999: the Gemini Live WebSocket (`ws://` allowed; tests use a scripted fake, the E2E harness a dead loopback `ws://127.0.0.1:9` with no key). |
| `PRESENTER_LISTEN_GEMINI_CONTEXT` | the built-in church context (`config::DEFAULT_CONTEXT`) | #999 L6c: the setup's `systemInstruction` (translation context: the name "Newlevel Church" kept as the church's name, sermon register, Bible terms). Per-site override (a drop-in); no IPs / e-mails in it, the repo is public. |
| `PRESENTER_LISTEN_GUEST_MIC` | `pulpit` | #999: the mic whose 16 kHz chunks are translated for the guests. `pulpit` (#852 28.11) = the virtual mic that forwards ONE voiced Dante handheld at a time (sticky while it speaks + 2 s, then the loudest other voiced one; never a mix), present whenever the box has Dante mics; Gemini detects the spoken language. A box without it refuses guests ("The preacher's microphone is not connected"); the dev box points it at a VBAN mic for the replay measurement. |
| `PRESENTER_GUEST_PORT` | unset | #999: the guest-only listener's port (per-site drop-in, SNV + PP 8099). It serves ONLY the guest surface (`/` = the guest page, its manifest / SW / icons / `/ui-pkg` assets, a version-only `/healthz`, `/listen/guest/*`), every other path 404; the public no-login tunnel points HERE, never at the main port. Unset → no guest listener, no guest page (INFO). |
| `PRESENTER_GUEST_HOST` | unset | #999: the guests' public hostname (SNV `listen.newlevel.media`, from the `SNV_GUEST_HOST` repository variable) — only what the operator's QR page `/ui/guest-qr` prints; it routes nothing. |
| `PRESENTER_TALK_SUMMARY` / `PRESENTER_TALK_YTDLP` / `PRESENTER_TALK_DAILY_MAX` | unset / `yt-dlp` next to the binary / `20` | #1080: `on` = this site makes talk summaries (paid AI; the deploy's `talk_summary` input, SNV only); the pinned yt-dlp the deploy installs as `<deploy dir>/yt-dlp`. Off = the Study view says so and nothing reaches YouTube or the AI. |
| `PRESENTER_TALK_STT_MODEL` / `PRESENTER_TALK_STT_URL` | `stt-async-v6` / `https://api.soniox.com` | #1080: a video without English captions is transcribed from its audio by Soniox async with `PRESENTER_LISTEN_SONIOX_API_KEY` (no key = refused); tests point the URL at a fake, the E2E default is a dead loopback. |
| `PRESENTER_STUDY_PLACES_AI` / `_DAILY_MAX` / `_OEMBED_URL` / `_WIKIDATA_URL` / `_COMMONS_URL` | unset / `40` / YouTube oEmbed / Wikidata API / Commons API | #1089: `on` = this site makes the place sheet's AI stories (paid AI with web search; deploy input `study_places_ai`, SNV + PP); paid AI calls per local day; the three read APIs (tests point them at fakes, the E2E default is a dead loopback). Before a paid call the site copies the story from `PRESENTER_SYNC_PEER_URL`. |
| `PRESENTER_TLS_NAME`          | unset                   | #1011: the one public name the main app is also served under over local HTTPS. Unset = no local HTTPS at all. Deployed as the 0600 `/etc/presenter/tls.env` from the repository variable `SNV_TLS_NAME` / `PP_TLS_NAME` (both unset = off; PRBA and dev have none). |
| `PRESENTER_TLS_PORT` / `PRESENTER_TLS_DIR` | `443` / `tls` next to the sqlite file | #1011: the port, and the 0700 folder of the certificate, the ACME account and the attempts (0600). |
| `PRESENTER_TLS_BIND` / `PRESENTER_TLS_PROXY_PROTOCOL` | the main port's address / unset | #1078: behind dcontroller's HAProxy `mode tcp` SNI pass-through on 443: bind `127.0.0.1` (with port `4443`) and `v2` = a PROXY protocol v2 header is REQUIRED before TLS and its source is the client's address. From the site variables `SNV_TLS_PORT/BIND/PROXY_PROTOCOL` (`PP_…`) via `tls.env`; unset = as before. |
| `PRESENTER_ACME_DNS_TOKEN`    | unset                   | #1011: the Cloudflare token (Zone Read + DNS Edit on the zone of the public name: the direct challenge). airuleset owns it. Never logged; on no host while the site's `*_TLS_NAME` is unset. Unset = a stored certificate is served, none is renewed. From the secret of the same name, which a deploy can do without. |
| `PRESENTER_ACME_DIRECTORY` / `PRESENTER_ACME_CONTACT` | Let's Encrypt production / unset | #1011: the CA's ACME directory (its staging URL for a trial; `http` only on loopback) and an optional account e-mail address (never logged). |
| `PRESENTER_ACCESS_TEAM_DOMAIN` / `PRESENTER_ACCESS_AUD` | unset | #915: the site's Cloudflare Access app; the server verifies the login token and remembers the device. Unset → nobody identified by a login (WARN). Per-site `access.conf` drop-in. See `docs/configuration.md`. |
| `DANTE_SUBNET`                | unset                   | #925 / dstack two-networks.md §4: the site's Dante VLAN subnet (CIDR), never used for NDI even on a host without a Dante leg. SNV + PP + dev `10.77.7.0/24` (deploy-site drop-in `dante-subnet.conf` on every hardware site, dev unit); PRBA unset. Malformed → WARN, ignored. |
| `RUST_LOG`                    | `info,tower_http=debug,sqlx=warn` | Tracing filter                                                       |

---

## Code Quality Standards

### Format & Lint (CI enforces)

Pre-push quality gate: `scripts/dev/quality-check.sh --strict --against origin/main` (what CI runs) — details in the ci skill.

---

## Documentation Standards

### ADR Process

1. Copy `docs/adr/template.md` to `docs/adr/NNNN-<slug>.md`
2. Fill all sections; set status to "Proposed"
3. Link from PR description
4. Change status to "Accepted" when implemented

---

## Design Philosophy

- **Reliability over breadth**: Offline-ready, sub-100ms latency
- **Church-specific**: Solve exact requirements for our workflows
- **Greenfield redesigns**: Treat redesigns as fresh starts
- **CI-first**: GitHub Actions validates everything, local testing confirms

---

## User Preferences

### LAN IP (NOT localhost)

The user accesses the server from another machine on the same network. **Always provide LAN IP URLs, never localhost.** (IPs are in the Deployed Instances table above.)

**Never use localhost** — always use the LAN IP.
