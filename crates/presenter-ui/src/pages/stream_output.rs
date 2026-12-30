//! Transparent stream-graphics OUTPUT page (`/stream/{slug}`, #709, epic #718).
//!
//! The OBS browser source: a transparent page that shows the active BASE scene
//! and any active OVERLAY scenes of one output inside a fixed 16:9 canvas.
//!
//! What is on (the scenes, the song, the verse, the timers, the nameplate) comes
//! over the page's line ([`crate::state::on_now`]). How the scenes look is the
//! output's definition: it is read when the line opens and when it was changed.
//!
//! Transitions (#716): a base-scene switch CROSSFADES — the outgoing scene stays
//! mounted (fading out) while the incoming fades in; overlays fade in/out on
//! toggle; `duration = scene.transition_ms ?? kind-level ?? default` (#752
//! kind-level via `StreamOutputDef::resolve_transition_ms`). The
//! scene layers are tracked in a keyed list (`SceneLayer`) with scheduled removal
//! after each fade (no node leaks). Per-element content changes (the whole
//! lyrics / verse block, #863) crossfade, fade through empty (#834) or cut via
//! `transition::Crossfade`; the countdown swaps its digits in place (#776).

use gloo_timers::callback::Timeout;
use leptos::prelude::*;
use presenter_api::stream::nameplates::ReadSample;
use presenter_api::stream::outputs::{InPreset, ReadOutput};
use presenter_core::{
    ActiveNameplate, LiveEvent, SceneKind, StreamElementProps, StreamOutputDef, StreamSceneDef,
};

use crate::api::call::call;
use crate::components::stream::draft_preview::{install_preview_listener, StreamDraftOverride};
use crate::components::stream::fonts::OutputFonts;
use crate::components::stream::kept_films::KeptFilms;
use crate::components::stream::music::{self, Music};
use crate::components::stream::nameplate_preview::install_nameplate_preview_listener;
use crate::components::stream::scene_render::SceneRender;
use crate::components::stream::StreamContext;
use crate::live;
use crate::state::newest::Newest;
use crate::state::on_now::{OnNow, StreamShown};

mod preview_layers;
use preview_layers::{forced_top_overlay, layer_scenes, move_overlay_to_top, PreviewForce};

/// Countdown re-derivation cadence (smooth ticking between server `Timers`
/// pushes). 250 ms is well under one second so the displayed value never lags a
/// visible tick.
const TICK_INTERVAL_MS: u32 = 250;

/// A leaving scene layer is removed this many ms AFTER its fade duration, so the
/// opacity transition finishes before the node leaves the DOM (#716).
const SCENE_FADE_REMOVE_BUFFER_MS: u32 = 80;

/// One mounted scene copy on the canvas — the active base and/or overlays, plus
/// (transiently, during a switch) an outgoing scene still fading out. Keyed on
/// `seq` (a monotonic instance id — NOT the scene id) so a scene re-entering
/// while its previous copy is still leaving (A→B→A) never key-collides (#716).
#[derive(Clone)]
struct SceneLayer {
    seq: u64,
    scene: StreamSceneDef,
    kind: SceneKind,
    leaving: bool,
    duration_ms: u32,
}

/// Build a fresh (non-leaving) scene layer, bumping the instance counter.
fn make_layer(next_seq: StoredValue<u64>, scene: StreamSceneDef, duration_ms: u32) -> SceneLayer {
    let seq = next_seq.get_value();
    next_seq.set_value(seq + 1);
    let kind = scene.kind;
    SceneLayer {
        seq,
        scene,
        kind,
        leaving: false,
        duration_ms,
    }
}

/// Mark a layer as fading out and schedule its removal once the fade completes.
/// `try_update` makes the removal a safe no-op if the page disposed first (the
/// crate cannot use `on_cleanup` for a `!Send` gloo timer — ui skill).
fn mark_leaving(layers: RwSignal<Vec<SceneLayer>>, seq: u64, duration_ms: u32) {
    layers.update(|ls| {
        if let Some(l) = ls.iter_mut().find(|l| l.seq == seq) {
            l.leaving = true;
            l.duration_ms = duration_ms;
        }
    });
    Timeout::new(duration_ms + SCENE_FADE_REMOVE_BUFFER_MS, move || {
        let _ = layers.try_update(|ls| ls.retain(|l| l.seq != seq));
    })
    .forget();
}

/// Keep base layers before overlay layers (stable) so cross-scene stacking is
/// correct: with each scene an `isolation:isolate` context, layering is DOM
/// order, so base must render before overlays.
fn sort_layers_base_first(layers: RwSignal<Vec<SceneLayer>>) {
    layers.update(|ls| {
        ls.sort_by_key(|l| match l.kind {
            SceneKind::Base => 0u8,
            SceneKind::Overlay => 1u8,
        })
    });
}

#[component]
pub fn StreamOutputPage(slug: String) -> impl IntoView {
    // OBS alpha: the output must be transparent. `base.css` has a bare global
    // `html { background:#1e293b }`, so overriding only `body` is not enough —
    // mark BOTH the body (class) and the html element (data attr) so
    // `stream_output.css` can force each transparent.
    if let Some(body) = crate::utils::window::document_body() {
        let _ = body.set_attribute("class", "stream");
    }
    if let Some(html) = crate::utils::window::document().document_element() {
        let _ = html.set_attribute("data-stream", "true");
    }

    // Preview mode (editor iframe, `?preview=1&scene=<id>&overlays=<id,id>`, #715
    // extends): force a specific base scene + overlay set and skip the wake lock
    // (mirrors the `/stage?preview=1` precedent, #460 — a preview iframe is not a
    // real display).
    let preview = crate::utils::window::url_flag_enabled("preview");
    let forced_scene: Option<i64> = if preview {
        crate::utils::window::url_param("scene").and_then(|s| s.trim().parse::<i64>().ok())
    } else {
        None
    };
    let forced_overlays: Option<Vec<i64>> = if preview {
        crate::utils::window::url_param("overlays").map(|s| parse_id_list(&s))
    } else {
        None
    };

    let kept = (!preview).then(KeptFilms::default);
    if let Some(kept) = kept {
        crate::components::stage::wake_lock::start_wake_lock_guard();
        provide_context(kept);
    }

    // Live draft preview (#777): ONLY on a `?preview=1` page (the editor iframe),
    // install the origin-checked `postMessage` listener and expose the override to
    // `scene_render` via context. A production output installs nothing and provides
    // no context, so it renders purely from the saved def.
    if preview {
        let draft_override = RwSignal::new(None::<(i64, StreamElementProps)>);
        install_preview_listener(draft_override);
        provide_context(StreamDraftOverride(draft_override));
    }

    let on_now = OnNow::new();
    let look = Look::of(slug.clone(), on_now);

    // #779: in preview mode the editor's "Prehrať" button drives the plate via
    // postMessage and a real broadcast must not fight it; an output shows what
    // is on air.
    let sample = StoredValue::new(None::<RwSignal<Option<ActiveNameplate>>>);
    let nameplate = if preview {
        let plate = RwSignal::new(None::<ActiveNameplate>);
        install_nameplate_preview_listener(plate);
        sample.set_value(Some(plate));
        plate.into()
    } else {
        let slug = slug.clone();
        Memo::new(move |_| on_now.nameplates.with(|plates| plates.get(&slug).cloned())).into()
    };
    let ctx = StreamContext {
        on_now,
        now_ms: RwSignal::new(js_sys::Date::now()),
        nameplate,
    };
    provide_context(ctx);

    // Tick `now_ms` so the countdown re-derives its remaining time smoothly.
    {
        let now_ms = ctx.now_ms;
        let interval = gloo_timers::callback::Interval::new(TICK_INTERVAL_MS, move || {
            now_ms.set(js_sys::Date::now());
        });
        interval.forget();
    }

    let line = {
        let slug = slug.clone();
        live::events("stream", move |event| {
            on_now.take(&event);
            match &event {
                LiveEvent::StreamState { output, .. } if *output == slug => look.told(),
                LiveEvent::StreamConfigChanged { output, .. } if *output == slug => look.read(),
                _ => {}
            }
        })
    };
    let connects = line.connects();
    {
        let slug = slug.clone();
        Effect::new(move |_| {
            if connects.get() > 0 {
                look.read();
                if let Some(plate) = sample.get_value() {
                    load_sample_nameplate(slug.clone(), plate);
                }
            }
        });
    }

    let line_state = line.state();
    let Look { def, on, fonts, .. } = look;
    let config_rev_attr = move || {
        def.with(|def| def.as_ref().map(|def| def.config_revision.to_string()))
            .unwrap_or_default()
    };
    let slug_attr = slug.clone();

    // Scene-switch crossfade (#716): a stateful list of mounted scene layers with
    // enter/leave, replacing the old instant swap. `next_seq` gives each mount a
    // unique key; `last_rev` distinguishes an ACTIVATION (crossfade reconcile)
    // from a CONFIG edit (rebuild). Both live for the page's lifetime.
    let layers = RwSignal::new(Vec::<SceneLayer>::new());
    let next_seq = StoredValue::new(0u64);
    let last_rev = StoredValue::new(None::<u64>);

    // Reconcile the layer list against the effective (preview-aware) show-state.
    {
        let forced_overlays = forced_overlays.clone();
        Effect::new(move |_| {
            let Some(d) = def.get() else {
                layers.set(Vec::new());
                last_rev.set_value(None);
                return;
            };
            let (live_base, live_overlays) = on
                .get()
                .map(|on| (on.active_scene_id, on.active_overlay_ids))
                .unwrap_or_default();
            let force = if preview {
                PreviewForce {
                    scene: forced_scene,
                    overlays: forced_overlays.clone(),
                }
            } else {
                PreviewForce::default()
            };
            let (base_scene, overlay_scenes) = layer_scenes(&d, &force, live_base, &live_overlays);

            // A CONFIG change (revision bump) rebuilds fresh — config edits are
            // not the smooth broadcast path; the new nodes still fade IN via
            // `@starting-style`. An ACTIVATION (same revision) crossfades below.
            if last_rev.get_value() != Some(d.config_revision) {
                last_rev.set_value(Some(d.config_revision));
                if let Some(kept) = kept {
                    let elements = d.scenes.iter().flat_map(|scene| &scene.elements);
                    kept.only(&elements.map(|element| element.id).collect());
                }
                let mut fresh = Vec::new();
                if let Some(bs) = base_scene.clone() {
                    let dur = d.resolve_transition_ms(&bs);
                    fresh.push(make_layer(next_seq, bs, dur));
                }
                for os in &overlay_scenes {
                    let dur = d.resolve_transition_ms(os);
                    fresh.push(make_layer(next_seq, os.clone(), dur));
                }
                layers.set(fresh);
                return;
            }

            // Track whether a new base was pushed — only then does the vec need a
            // re-sort (a new base is pushed at the END, after existing overlays,
            // so it must be moved back before them; overlays pushed at the end are
            // already in the correct base-then-overlay order).
            let mut added_base = false;

            // Base: fade the old out + the new in when the active base changes.
            // The INCOMING scene's `transition_ms ?? kind-level ?? default`
            // governs both fades (#752 kind-level via `resolve_transition_ms`);
            // a clear (no incoming) uses the OUTGOING scene's own resolved
            // duration — its kind is base, so it falls back to the base level.
            let cur_base = layers.with_untracked(|ls| {
                ls.iter()
                    .find(|l| !l.leaving && l.kind == SceneKind::Base)
                    .map(|l| (l.seq, l.scene.id, l.scene.transition_ms))
            });
            let want_base_id = base_scene.as_ref().map(|s| s.id);
            if cur_base.map(|(_, id, _)| id) != want_base_id {
                let switch_dur = match &base_scene {
                    Some(bs) => d.resolve_transition_ms(bs),
                    None => cur_base
                        .and_then(|(_, _, t)| t)
                        .unwrap_or_else(|| d.kind_transition_ms(SceneKind::Base)),
                };
                if let Some((seq, _, _)) = cur_base {
                    mark_leaving(layers, seq, switch_dur);
                }
                if let Some(bs) = base_scene.clone() {
                    let dur = d.resolve_transition_ms(&bs);
                    let layer = make_layer(next_seq, bs, dur);
                    layers.update(|ls| ls.push(layer));
                    added_base = true;
                }
            }

            // Overlays: fade each one in/out individually on toggle.
            let cur_overlays: Vec<(u64, i64, Option<u32>)> = layers.with_untracked(|ls| {
                ls.iter()
                    .filter(|l| !l.leaving && l.kind == SceneKind::Overlay)
                    .map(|l| (l.seq, l.scene.id, l.scene.transition_ms))
                    .collect()
            });
            let want_overlay_ids: Vec<i64> = overlay_scenes.iter().map(|s| s.id).collect();
            for &(seq, id, t) in &cur_overlays {
                if !want_overlay_ids.contains(&id) {
                    mark_leaving(
                        layers,
                        seq,
                        t.unwrap_or_else(|| d.kind_transition_ms(SceneKind::Overlay)),
                    );
                }
            }
            for os in &overlay_scenes {
                if !cur_overlays.iter().any(|(_, id, _)| *id == os.id) {
                    let dur = d.resolve_transition_ms(os);
                    let layer = make_layer(next_seq, os.clone(), dur);
                    layers.update(|ls| ls.push(layer));
                }
            }

            if added_base {
                sort_layers_base_first(layers);
            }
            // #1071: an overlay turned on live while the preview runs is pushed
            // last; the overlay being edited stays the top layer.
            if let Some(top) = forced_top_overlay(&force, &overlay_scenes) {
                layers.update(|ls| move_overlay_to_top(ls, top, |l| (l.scene.id, l.leaving)));
            }
        });
    }

    let layers_each = move || layers.get();
    // #1185: also of a scene that is just leaving, until it is gone. The preview
    // is seen, not heard.
    let music = Memo::new(move |_| {
        layers.with(|layers| music::wanted(layers.iter().map(|layer| &layer.scene)))
    });

    view! {
        <div
            class="stream-canvas"
            data-role="stream-canvas"
            data-slug=slug_attr
            data-ws-state=move || line_state.get().as_str()
            data-config-revision=config_rev_attr
            data-fonts-ready=move || if fonts.ready.get() { "true" } else { "false" }
        >
            <For
                each=layers_each
                key=|l| l.seq
                children=move |l: SceneLayer| {
                    let seq = l.seq;
                    // #496/#693: read `leaving` AND `duration_ms` REACTIVELY by
                    // seq — a keyed `<For>` does not re-run children when only a
                    // field flips, so `mark_leaving` re-pointing the outgoing
                    // base to the incoming scene's duration must be read live.
                    let leaving = Signal::derive(move || {
                        layers.with(|ls| {
                            ls.iter().find(|x| x.seq == seq).map(|x| x.leaving).unwrap_or(true)
                        })
                    });
                    let duration = Signal::derive(move || {
                        layers.with(|ls| {
                            ls.iter().find(|x| x.seq == seq).map(|x| x.duration_ms).unwrap_or(0)
                        })
                    });
                    view! {
                        <SceneRender
                            scene=l.scene
                            leaving=leaving
                            duration_ms=duration
                        />
                    }
                }
            />
            {(!preview).then(|| view! { <Music wanted=music /> })}
        </div>
    }
}

/// Parse a comma-separated id list (`"3,7,9"`) into i64s, dropping unparseable
/// entries. Used only for the preview `overlays=` query param.
fn parse_id_list(s: &str) -> Vec<i64> {
    s.split(',')
        .filter_map(|p| p.trim().parse::<i64>().ok())
        .collect()
}

/// How the scenes of the output look, and which of them are on.
#[derive(Clone, Copy)]
struct Look {
    slug: StoredValue<String>,
    on_now: OnNow,
    def: RwSignal<Option<StreamOutputDef>>,
    /// The scenes that are on, all of them in `def`.
    on: RwSignal<Option<StreamShown>>,
    answers: StoredValue<Newest>,
    /// How many reads have no answer yet.
    reads: StoredValue<u32>,
    /// #778/#1112: the faces the text uses. The text stays hidden until they are
    /// loaded (no fallback-font flash on a scene take); each read of the
    /// definition loads what it names. The logic is in `components/stream/fonts.rs`.
    fonts: OutputFonts,
}

impl Look {
    fn of(slug: String, on_now: OnNow) -> Self {
        Self {
            slug: StoredValue::new(slug),
            on_now,
            def: RwSignal::new(None),
            on: RwSignal::new(None),
            answers: StoredValue::new(Newest::default()),
            reads: StoredValue::new(0),
            fonts: OutputFonts::default(),
        }
    }

    /// Read the definition. The first one is shown at once, its text waits for
    /// the faces behind `fonts.ready`. A later one is shown when the faces it
    /// adds are loaded (#1112).
    fn read(self) {
        let Some(number) = self.answers.try_update_value(Newest::ask) else {
            return;
        };
        self.reads.update_value(|reads| *reads += 1);
        leptos::task::spawn_local(async move {
            let first = !self.fonts.ready.get_untracked();
            if !first {
                self.fonts.refresh_rules().await;
            }
            let answer = call(ReadOutput, self.slug.get_value(), InPreset::default()).await;
            self.reads.update_value(|reads| *reads -= 1);
            let Ok(def) = answer else {
                return;
            };
            if first {
                self.show(number, def.clone());
                self.fonts.refresh_rules().await;
                self.fonts.load_for(&def).await;
            } else {
                self.fonts.load_for(&def).await;
                self.show(number, def);
            }
        });
    }

    /// Put a definition on the page, unless a newer one is there already.
    fn show(self, number: u64, def: StreamOutputDef) {
        let newest = self
            .answers
            .try_update_value(|answers| answers.is_newest(number));
        if newest != Some(true) {
            return;
        }
        self.on.set(Some(on_with(&def, self.told_last())));
        self.def.set(Some(def));
    }

    fn told_last(self) -> Option<StreamShown> {
        self.on_now
            .outputs
            .with_untracked(|outputs| outputs.get(&self.slug.get_value()).cloned())
    }

    /// The server said which scenes are on. A scene this page does not know came
    /// with a new definition: the picture stays until that is here.
    fn told(self) {
        let Some(told) = self.told_last() else {
            return;
        };
        let known = self.def.with_untracked(|def| {
            def.as_ref()
                .is_some_and(|def| knows(def, &told) && told.config_revision <= def.config_revision)
        });
        if known {
            self.on.set(Some(told));
        } else if self.reads.get_value() == 0 {
            self.read();
        }
    }
}

/// Every scene that is on is in the definition: the base, and each overlay as
/// an overlay.
fn knows(def: &StreamOutputDef, on: &StreamShown) -> bool {
    let base = match on.active_scene_id {
        None => true,
        Some(id) => def.scenes.iter().any(|scene| scene.id == id),
    };
    let is_overlay = |id: &i64| {
        def.scenes
            .iter()
            .any(|scene| scene.id == *id && scene.kind == SceneKind::Overlay)
    };
    base && on.active_overlay_ids.iter().all(is_overlay)
}

/// What is on when `def` comes on the page: what the server told last. When that
/// was said before the definition (the scenes of another preset), the server
/// tells the new scenes in a moment, and until then the definition's own are on.
fn on_with(def: &StreamOutputDef, told: Option<StreamShown>) -> StreamShown {
    if let Some(told) = told.filter(|told| knows(def, told)) {
        return told;
    }
    let active_overlay_ids = def
        .scenes
        .iter()
        .filter(|scene| scene.kind == SceneKind::Overlay && scene.is_active)
        .map(|scene| scene.id)
        .collect();
    StreamShown {
        active_scene_id: def.active_scene_id,
        active_overlay_ids,
        config_revision: def.config_revision,
    }
}

/// Editor preview only (#970): show the server's sample plate (the last one
/// shown, else the song, else the first person plate) while the preview holds
/// none, so that a change of the design is visible without Prehrať. A plate the
/// editor already put there is never replaced.
fn load_sample_nameplate(slug: String, nameplate: RwSignal<Option<ActiveNameplate>>) {
    leptos::task::spawn_local(async move {
        if let Ok(Some(sample)) = call(ReadSample, slug, ()).await {
            if nameplate.get_untracked().is_none() {
                nameplate.set(Some(sample));
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Base 1 is on in the definition, overlay 2 is off.
    fn def() -> StreamOutputDef {
        let scene = |id: i64, kind: &str| {
            json!({ "id": id, "name": "Scéna", "kind": kind, "isActive": false, "position": id,
                    "transitionMs": null, "elements": [] })
        };
        serde_json::from_value(json!({
            "id": 1, "slug": "stream", "name": "Stream", "activeSceneId": 1,
            "defaultTransitionMs": 500, "configRevision": 7,
            "scenes": [scene(1, "base"), scene(2, "overlay")],
        }))
        .unwrap()
    }

    fn on(base: i64, overlays: &[i64]) -> StreamShown {
        StreamShown {
            active_scene_id: Some(base),
            active_overlay_ids: overlays.to_vec(),
            config_revision: 7,
        }
    }

    #[test]
    fn what_the_server_told_wins_over_the_definition() {
        assert_eq!(on_with(&def(), Some(on(1, &[2]))), on(1, &[2]));
        assert_eq!(on_with(&def(), None), on(1, &[]));
    }

    #[test]
    fn scenes_of_another_preset_are_not_known() {
        assert!(!knows(&def(), &on(9, &[])));
        assert!(!knows(&def(), &on(1, &[1])), "a base is no overlay");
        assert_eq!(on_with(&def(), Some(on(9, &[]))), on(1, &[]));
    }
}
