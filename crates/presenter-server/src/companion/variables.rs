//! The variables of the module, and what they are written from.
use super::*;

#[derive(Debug, Clone, Serialize)]
pub(super) struct CompanionVariable {
    pub(super) name: String,
    pub(super) value: String,
}

#[derive(Default, Clone)]
pub(super) struct CompanionVariableState {
    screens: Screens,
    stream: Option<super::stream::StreamVariables>,
    /// #779: the output's person-plate list (drives per-plate variables).
    nameplates: Vec<super::nameplates::NameplatePlate>,
    /// #779: the plate currently on air (drives `nameplate_active_*`).
    nameplate_active: Option<presenter_core::ActiveNameplate>,
    /// #814: the module catalog (stage layouts + stream outputs/scenes) last
    /// sent to this session — kept so a re-send happens only on a real change.
    catalog: super::catalog::CompanionCatalog,
}

/// What the screens show, as far as a button can say it.
#[derive(Debug, Default, Clone, PartialEq)]
struct Screens {
    layout: Option<StageDisplayLayout>,
    stage: StageVariables,
    /// The texts of the song's plate: the title without its number, and the
    /// library, the same as the plate shows (#956). They are those of the song
    /// also under the layouts of another program.
    song_plate: (String, String),
    timers: Option<TimersOverview>,
    verse: VerseVariables,
    live: bool,
}

impl From<&Shown> for Screens {
    fn from(shown: &Shown) -> Self {
        let title = shown.song.presentation_name.as_deref();
        let title = presenter_core::song_plate_title(title).unwrap_or_default();
        let library = shown.song.library_name.clone().unwrap_or_default();
        let verse = shown.verse.as_ref();
        Self {
            layout: Some(shown.layout.clone()),
            stage: StageVariables::from_snapshot(&shown.on_the_displays()),
            song_plate: (title, library),
            timers: Some(shown.timers()),
            verse: verse.map_or_else(VerseVariables::default, |verse| (&verse.slide).into()),
            live: shown.live,
        }
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
struct VerseVariables {
    translation: String,
    reference: String,
    text: String,
    shown_at: String,
}

impl From<&BibleSlideOutput> for VerseVariables {
    fn from(slide: &BibleSlideOutput) -> Self {
        Self {
            translation: translation_in(&slide.main_reference),
            reference: slide.main_reference.clone(),
            text: slide.main_text.clone(),
            shown_at: slide.triggered_at.to_rfc3339(),
        }
    }
}

/// `KJV` of "John 3:16 (KJV)".
fn translation_in(reference: &str) -> String {
    let after = reference.rsplit_once('(').map(|(_, after)| after);
    let code = after.and_then(|after| after.split_once(')'));
    code.map(|(code, _)| code.to_string()).unwrap_or_default()
}

impl CompanionVariableState {
    /// Take over what the screens show. Returns whether a button changes.
    pub(super) fn apply_shown(&mut self, shown: &Shown) -> bool {
        let screens = Screens::from(shown);
        let changed = self.screens != screens;
        self.screens = screens;
        changed
    }

    /// Store the resolved stream variables (base scene + overlay names). Returns
    /// whether they changed. Resolution happens in `stream.rs`; this only holds
    /// the result.
    pub(super) fn apply_stream_state(&mut self, vars: super::stream::StreamVariables) -> bool {
        if self.stream.as_ref() == Some(&vars) {
            false
        } else {
            self.stream = Some(vars);
            true
        }
    }

    /// Store the plate list (#779). Returns whether it changed.
    pub(super) fn apply_nameplates(
        &mut self,
        plates: Vec<super::nameplates::NameplatePlate>,
    ) -> bool {
        if self.nameplates == plates {
            false
        } else {
            self.nameplates = plates;
            true
        }
    }

    /// Store the on-air plate (#779). Returns whether it changed.
    pub(super) fn apply_nameplate_active(
        &mut self,
        active: Option<presenter_core::ActiveNameplate>,
    ) -> bool {
        if self.nameplate_active == active {
            false
        } else {
            self.nameplate_active = active;
            true
        }
    }

    /// Store the module catalog (#814). Returns whether its content changed
    /// (→ the caller re-sends the `catalog` message).
    pub(super) fn apply_catalog(&mut self, catalog: super::catalog::CompanionCatalog) -> bool {
        if self.catalog == catalog {
            false
        } else {
            self.catalog = catalog;
            true
        }
    }

    /// The module catalog (for the outgoing `catalog` message, #814).
    pub(super) fn catalog(&self) -> &super::catalog::CompanionCatalog {
        &self.catalog
    }

    /// The plate list (for the outgoing `nameplates` message + per-plate vars).
    pub(super) fn nameplate_plates(&self) -> &[super::nameplates::NameplatePlate] {
        &self.nameplates
    }

    /// The on-air plate, if any (#779).
    pub(super) fn nameplate_active(&self) -> Option<&presenter_core::ActiveNameplate> {
        self.nameplate_active.as_ref()
    }

    pub(super) fn song_plate(&self) -> &(String, String) {
        &self.screens.song_plate
    }

    pub(super) fn to_variables(&self) -> Vec<CompanionVariable> {
        let mut builder = VariableBuilder::default();
        let on = &self.screens;
        write_layout_variables(&mut builder, on.layout.as_ref());
        on.stage.write(&mut builder);
        write_timer_variables(&mut builder, on.timers.as_ref());
        on.verse.write(&mut builder);
        super::stream::write_stream_variables(&mut builder, self.stream.as_ref());
        super::nameplates::write_nameplate_variables(&mut builder, self);
        builder.set("broadcast_live", on.live.to_string());
        builder.finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(super) struct StageVariables {
    pub(super) presentation_id: Option<String>,
    pub(super) presentation_name: String,
    pub(super) band_name: String,
    pub(super) song_name: String,
    pub(super) current_slide_id: Option<String>,
    pub(super) current_main: String,
    pub(super) current_translation: String,
    pub(super) current_stage: String,
    pub(super) current_group: String,
    pub(super) next_slide_id: Option<String>,
    pub(super) next_main: String,
    pub(super) next_translation: String,
    pub(super) next_stage: String,
    pub(super) next_group: String,
}

impl StageVariables {
    fn from_snapshot(snapshot: &StageDisplaySnapshot) -> Self {
        let current = snapshot.current.as_ref();
        let next = snapshot.next.as_ref();

        Self {
            presentation_id: snapshot.presentation_id.map(|id| id.to_string()),
            presentation_name: snapshot.presentation_name.clone().unwrap_or_default(),
            band_name: snapshot.library_name.clone().unwrap_or_default(),
            song_name: snapshot.song_name.clone().unwrap_or_default(),
            current_slide_id: snapshot.current_slide_id.map(|id| id.to_string()),
            current_main: current.map(|slide| slide.main.clone()).unwrap_or_default(),
            current_translation: current
                .map(|slide| slide.translation.clone())
                .unwrap_or_default(),
            current_stage: current.map(|slide| slide.stage.clone()).unwrap_or_default(),
            current_group: current
                .and_then(|slide| slide.group.clone())
                .unwrap_or_default(),
            next_slide_id: snapshot.next_slide_id.map(|id| id.to_string()),
            next_main: next.map(|slide| slide.main.clone()).unwrap_or_default(),
            next_translation: next
                .map(|slide| slide.translation.clone())
                .unwrap_or_default(),
            next_stage: next.map(|slide| slide.stage.clone()).unwrap_or_default(),
            next_group: next
                .and_then(|slide| slide.group.clone())
                .unwrap_or_default(),
        }
    }

    fn write(&self, builder: &mut VariableBuilder) {
        builder.set_opt("stage_presentation_id", self.presentation_id.clone());
        builder.set("stage_presentation_name", self.presentation_name.clone());
        builder.set_opt("stage_current_slide_id", self.current_slide_id.clone());
        builder.set("song_name", self.song_name.clone());
        builder.set("band_name", self.band_name.clone());
        builder.set("stage_current_main", self.current_main.clone());
        builder.set(
            "stage_current_translation",
            self.current_translation.clone(),
        );
        builder.set("stage_current_stage", self.current_stage.clone());
        builder.set("stage_current_group", self.current_group.clone());
        builder.set_opt("stage_next_slide_id", self.next_slide_id.clone());
        builder.set("stage_next_main", self.next_main.clone());
        builder.set("stage_next_translation", self.next_translation.clone());
        builder.set("stage_next_stage", self.next_stage.clone());
        builder.set("stage_next_group", self.next_group.clone());
    }
}

impl VerseVariables {
    fn write(&self, builder: &mut VariableBuilder) {
        builder.set("bible_translation_code", self.translation.clone());
        // A slide does not say the long name of its translation.
        builder.set("bible_translation_name", self.translation.clone());
        builder.set("bible_reference", self.reference.clone());
        builder.set("bible_text", self.text.clone());
        builder.set("bible_triggered_at", self.shown_at.clone());
    }
}

#[derive(Default)]
pub(super) struct VariableBuilder {
    values: Vec<CompanionVariable>,
}

impl VariableBuilder {
    pub(super) fn set(&mut self, name: &str, value: String) {
        self.values.push(CompanionVariable {
            name: name.to_string(),
            value,
        });
    }

    pub(super) fn set_opt(&mut self, name: &str, value: Option<String>) {
        self.set(name, value.unwrap_or_default());
    }

    pub(super) fn finish(self) -> Vec<CompanionVariable> {
        self.values
    }
}

fn write_layout_variables(builder: &mut VariableBuilder, layout: Option<&StageDisplayLayout>) {
    let layout = layout.cloned();
    let (code, name, description) = layout
        .map(|layout| (layout.code, layout.name, layout.description))
        .unwrap_or_default();
    builder.set("stage_layout_code", code);
    builder.set("stage_layout_name", name);
    builder.set("stage_layout_description", description);
}

pub(super) fn write_timer_variables(
    builder: &mut VariableBuilder,
    overview: Option<&TimersOverview>,
) {
    match overview {
        Some(timers) => {
            builder.set(
                "timer_countdown_state",
                timer_state_to_string(timers.countdown_to_start.state),
            );
            builder.set(
                "timer_countdown_target",
                timers.countdown_to_start.target.to_rfc3339(),
            );
            builder.set(
                "timer_countdown_remaining_seconds",
                timers.countdown_to_start.seconds_remaining.to_string(),
            );
            builder.set(
                "timer_countdown_remaining_hms",
                format_duration_hms(timers.countdown_to_start.seconds_remaining),
            );
            builder.set(
                "timer_countdown_remaining_mmss",
                format_duration_mmss(timers.countdown_to_start.seconds_remaining),
            );
            builder.set(
                "timer_countdown_remaining_hhmm",
                format_duration_hhmm(timers.countdown_to_start.seconds_remaining),
            );
            builder.set(
                "timer_countdown_remaining_readable",
                format_duration_readable(timers.countdown_to_start.seconds_remaining),
            );
            builder.set(
                "timer_preach_state",
                timer_state_to_string(timers.preach_timer.state),
            );
            builder.set(
                "timer_preach_elapsed_seconds",
                timers.preach_timer.seconds_elapsed.to_string(),
            );
            builder.set(
                "timer_preach_elapsed_hms",
                format_duration_hms(timers.preach_timer.seconds_elapsed),
            );
            builder.set(
                "timer_preach_elapsed_mmss",
                format_duration_mmss(timers.preach_timer.seconds_elapsed),
            );
            builder.set(
                "timer_preach_elapsed_hhmm",
                format_duration_hhmm(timers.preach_timer.seconds_elapsed),
            );
            builder.set(
                "timer_preach_elapsed_readable",
                format_duration_readable(timers.preach_timer.seconds_elapsed),
            );
            builder.set(
                "timer_preach_limit_seconds",
                match timers.preach_timer.limit_seconds {
                    Some(s) => s.to_string(),
                    None => "".into(),
                },
            );
        }
        None => {
            builder.set("timer_countdown_state", "idle".into());
            builder.set("timer_countdown_target", "".into());
            builder.set("timer_countdown_remaining_seconds", "0".into());
            builder.set("timer_countdown_remaining_hms", "00:00:00".into());
            builder.set("timer_countdown_remaining_mmss", "0:00".into());
            builder.set("timer_countdown_remaining_hhmm", "00:00".into());
            builder.set("timer_countdown_remaining_readable", "0s".into());
            builder.set("timer_preach_state", "idle".into());
            builder.set("timer_preach_elapsed_seconds", "0".into());
            builder.set("timer_preach_elapsed_hms", "00:00:00".into());
            builder.set("timer_preach_elapsed_mmss", "0:00".into());
            builder.set("timer_preach_elapsed_hhmm", "00:00".into());
            builder.set("timer_preach_elapsed_readable", "0s".into());
            builder.set("timer_preach_limit_seconds", "".into());
        }
    }
}

pub(super) fn format_duration_hms(seconds: i64) -> String {
    let sign = if seconds < 0 { "-" } else { "" };
    let total = seconds.abs();
    let hours = total / 3600;
    let minutes = (total % 3600) / 60;
    let secs = total % 60;
    format!("{sign}{hours:02}:{minutes:02}:{secs:02}")
}

pub(super) fn format_duration_hhmm(seconds: i64) -> String {
    let sign = if seconds < 0 { "-" } else { "" };
    let total = seconds.abs();
    let hours = total / 3600;
    let minutes = (total % 3600) / 60;
    format!("{sign}{hours:02}:{minutes:02}")
}

pub(super) fn format_duration_mmss(seconds: i64) -> String {
    let sign = if seconds < 0 { "-" } else { "" };
    let total = seconds.abs();
    let minutes = total / 60;
    let secs = total % 60;
    format!("{sign}{minutes}:{secs:02}")
}

pub(super) fn format_duration_readable(seconds: i64) -> String {
    let sign = if seconds < 0 { "-" } else { "" };
    let total = seconds.abs();

    let hours = total / 3600;
    let minutes = (total % 3600) / 60;
    let secs = total % 60;

    let mut parts = Vec::new();

    if hours > 0 {
        parts.push(format!("{}h", hours));
        parts.push(format!("{:02}m", minutes));
        parts.push(format!("{:02}s", secs));
    } else if minutes > 0 {
        parts.push(format!("{}m", minutes));
        parts.push(format!("{:02}s", secs));
    } else {
        parts.push(format!("{}s", secs));
    }

    format!("{}{}", sign, parts.join(" "))
}

pub(super) fn timer_state_to_string(state: TimerState) -> String {
    match state {
        TimerState::Idle => "idle",
        TimerState::Running => "running",
        TimerState::Paused => "paused",
        TimerState::Completed => "completed",
    }
    .into()
}
