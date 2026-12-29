//! The fields of the form: each shows one value of the draft and writes it there
//! while somebody types or drags, so the picture follows at once.
//!
//! What is being typed belongs to its field until the field is left: `1.` or an
//! empty field is no number yet, and nothing takes it away under the fingers
//! (#776). Then the field shows what the draft has.

use leptos::prelude::*;
use presenter_core::StreamElementProps;

use crate::components::icon::icon;

/// One value of the draft.
pub struct Value<T: Send + Sync + 'static> {
    pub now: Memo<T>,
    pub set: Callback<T>,
}

impl<T: Send + Sync> Clone for Value<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: Send + Sync> Copy for Value<T> {}

/// The value that `read` finds in the draft and `write` puts there.
pub fn value<T>(
    draft: RwSignal<StreamElementProps>,
    read: impl Fn(&StreamElementProps) -> T + Send + Sync + 'static,
    write: impl Fn(&mut StreamElementProps, T) + Send + Sync + 'static,
) -> Value<T>
where
    T: PartialEq + Send + Sync + 'static,
{
    Value {
        now: Memo::new(move |_| draft.with(|props| read(props))),
        set: Callback::new(move |new| draft.update(|props| write(props, new))),
    }
}

/// 0..=1 as whole per cent, and back.
pub fn to_percent(part: f32) -> f32 {
    (part * 100.0).round()
}

pub fn from_percent(percent: f32) -> f32 {
    percent / 100.0
}

/// The opacity byte of a colour as whole per cent, and back.
pub fn alpha_to_percent(alpha: u8) -> f32 {
    to_percent(f32::from(alpha) / 255.0)
}

pub fn percent_to_alpha(percent: f32) -> u8 {
    (percent * 2.55).round() as u8
}

/// What is typed as a number: `None` for an empty field and for what is none yet.
fn typed_number(text: &str) -> Option<f32> {
    text.trim().parse::<f32>().ok().filter(|n| n.is_finite())
}

/// What a number may be, and how far one press of an arrow key goes.
#[derive(Clone, Copy)]
pub struct Range {
    pub min: f32,
    pub max: f32,
    pub step: f32,
    /// A number outside goes to the nearest end, and the field says so. Without
    /// it the server decides.
    pub holds: bool,
}

pub const fn range(min: f32, max: f32, step: f32) -> Range {
    Range {
        min,
        max,
        step,
        holds: false,
    }
}

pub const fn held(min: f32, max: f32, step: f32) -> Range {
    Range {
        min,
        max,
        step,
        holds: true,
    }
}

pub const PERCENT: Range = held(0.0, 100.0, 1.0);

impl Range {
    fn hold(self, number: f32) -> f32 {
        if self.holds {
            number.clamp(self.min, self.max)
        } else {
            number
        }
    }
}

/// The field alone, for a place that has a name of its own.
#[component]
fn NumberInput(
    role: &'static str,
    label: &'static str,
    value: Value<Option<f32>>,
    range: Range,
    #[prop(default = "")] when_empty: &'static str,
    #[prop(default = Signal::stored(false), into)] disabled: Signal<bool>,
    is_out: RwSignal<bool>,
) -> impl IntoView {
    let typed = RwSignal::new(None::<String>);
    let shown = move || {
        typed.get().unwrap_or_else(|| {
            let now = value.now.get();
            now.map_or(String::new(), |now| now.to_string())
        })
    };
    let write = move |text: String| {
        let is_empty = text.trim().is_empty();
        let number = typed_number(&text);
        typed.set(Some(text));
        if is_empty || number.is_some() {
            value.set.run(number.map(|number| range.hold(number)));
        }
    };
    let leave = move || {
        let left = typed.try_update(Option::take).flatten();
        if let Some(number) = left.as_deref().and_then(typed_number) {
            is_out.set(range.hold(number) != number);
        }
    };
    view! {
        <input
            type="number"
            class="ws-field"
            data-role=role
            aria-label=label
            min=range.min.to_string()
            max=range.max.to_string()
            step=range.step.to_string()
            placeholder=when_empty
            prop:value=shown
            prop:disabled=disabled
            on:input=move |ev| {
                is_out.set(false);
                write(event_target_value(&ev));
            }
            on:change=move |_| leave()
            on:blur=move |_| leave()
        />
    }
}

/// A number. An emptied field writes `None`; most values stay as they are then.
#[component]
pub fn Number(
    label: &'static str,
    role: &'static str,
    value: Value<Option<f32>>,
    range: Range,
    #[prop(default = "")] class: &'static str,
    /// What holds while the field is empty.
    #[prop(default = "")]
    when_empty: &'static str,
    #[prop(default = Signal::stored(false), into)] disabled: Signal<bool>,
) -> impl IntoView {
    let is_out = RwSignal::new(false);
    let hint = format!("Rozsah {}–{}", range.min, range.max);
    view! {
        <label class=format!("ws-named {class}")>
            <span>{label}</span>
            <NumberInput
                role=role
                label=label
                value=value
                range=range
                when_empty=when_empty
                disabled=disabled
                is_out=is_out
            />
            <Show when=move || is_out.get()>
                <small class="field-hint" data-role="stream-field-hint">{hint.clone()}</small>
            </Show>
        </label>
    }
}

/// A colour, with its opacity beside it where it has one.
#[component]
pub fn Colour(
    label: &'static str,
    role: &'static str,
    /// `#rrggbb`: the browser's field takes nothing else.
    value: Value<String>,
    #[prop(optional)] opacity: Option<(&'static str, Value<Option<f32>>)>,
) -> impl IntoView {
    let is_out = RwSignal::new(false);
    let opacity = opacity.map(|(role, value)| {
        view! {
            <NumberInput role=role label="Krytie v percentách" value=value range=PERCENT is_out=is_out />
            <i>"%"</i>
        }
    });
    view! {
        <div class="ws-named wide">
            <span>{label}</span>
            <div class="colour">
                <input
                    type="color"
                    data-role=role
                    aria-label=label
                    prop:value=move || value.now.get()
                    on:input=move |ev| value.set.run(event_target_value(&ev))
                />
                {opacity}
            </div>
            <Show when=move || is_out.get()>
                <small class="field-hint" data-role="stream-field-hint">"Rozsah 0–100"</small>
            </Show>
        </div>
    }
}

/// Yes or no, as a key that stays pressed.
#[component]
pub fn Tick(
    label: &'static str,
    role: &'static str,
    value: Value<bool>,
    #[prop(default = Signal::stored(false), into)] disabled: Signal<bool>,
    #[prop(optional, into)] title: Signal<&'static str>,
) -> impl IntoView {
    view! {
        <label class="tick" title=move || title.get()>
            <input
                type="checkbox"
                data-role=role
                prop:checked=move || value.now.get()
                prop:disabled=disabled
                on:change=move |ev| value.set.run(event_target_checked(&ev))
            />
            <span>{label}</span>
        </label>
    }
}

/// One of a few, in a list that opens.
#[component]
pub fn Pick(
    label: &'static str,
    role: &'static str,
    /// The place in `options`.
    value: Value<usize>,
    /// What each is called in the list's own value, and for people.
    options: &'static [(&'static str, &'static str)],
    #[prop(default = "wide")] class: &'static str,
) -> impl IntoView {
    // #827: the choice lies on the options; a value set on the list itself finds
    // no option yet when it comes first.
    let option = move |(nr, (id, name)): (usize, &(&'static str, &'static str))| {
        let is_chosen = move || value.now.get() == nr;
        view! { <option value=*id prop:selected=is_chosen>{*name}</option> }
    };
    view! {
        <label class=format!("ws-named {class}")>
            <span>{label}</span>
            <span class="ws-select">
                <select
                    class="ws-field"
                    data-role=role
                    on:change=move |ev| {
                        let chosen = event_target_value(&ev);
                        if let Some(nr) = options.iter().position(|(id, _)| *id == chosen) {
                            value.set.run(nr);
                        }
                    }
                >
                    {options.iter().enumerate().map(option).collect_view()}
                </select>
            </span>
        </label>
    }
}

/// One of a few that [`OneOf`] shows.
pub struct One {
    pub role: &'static str,
    pub name: &'static str,
    /// In place of the name.
    pub drawing: Option<&'static str>,
}

/// One of a few, all of them seen.
#[component]
pub fn OneOf(
    label: &'static str,
    /// The place in `options`.
    value: Value<usize>,
    options: Vec<One>,
) -> impl IntoView {
    let key = move |(nr, one): (usize, One)| {
        let is_chosen = move || (value.now.get() == nr).to_string();
        let content = match one.drawing {
            Some(drawing) => icon(drawing).into_any(),
            None => one.name.into_any(),
        };
        view! {
            <button
                type="button"
                data-role=one.role
                title=one.drawing.map(|_| one.name)
                aria-label=one.drawing.map(|_| one.name)
                aria-pressed=is_chosen
                on:click=move |_| value.set.run(nr)
            >
                {content}
            </button>
        }
    };
    view! {
        <div class="ws-modes one-of wide" role="group" aria-label=label>
            {options.into_iter().enumerate().map(key).collect_view()}
        </div>
    }
}

/// Values that belong together, under a name.
#[component]
pub fn Part(
    #[prop(into)] name: String,
    #[prop(into)] role: String,
    children: Children,
) -> impl IntoView {
    view! {
        <section class="part" data-role=role>
            <h3>{name}</h3>
            {children()}
        </section>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_percent_comes_back_from_what_is_stored() {
        for percent in 0..=100 {
            let percent = percent as f32;
            assert_eq!(to_percent(from_percent(percent)), percent);
            assert_eq!(alpha_to_percent(percent_to_alpha(percent)), percent);
        }
        assert_eq!(percent_to_alpha(100.0), 255);
        assert_eq!(to_percent(0.336), 34.0);
    }

    #[test]
    fn a_number_is_one_only_when_it_is_whole_typed() {
        assert_eq!(typed_number(" 12.5 "), Some(12.5));
        assert_eq!(typed_number("-3"), Some(-3.0));
        assert_eq!(typed_number(""), None);
        assert_eq!(typed_number("-"), None);
        assert_eq!(typed_number("inf"), None);
    }

    #[test]
    fn only_a_held_range_changes_a_number() {
        assert_eq!(PERCENT.hold(150.0), 100.0);
        assert_eq!(PERCENT.hold(-5.0), 0.0);
        assert_eq!(PERCENT.hold(35.0), 35.0);
        assert_eq!(range(0.0, 100.0, 1.0).hold(150.0), 150.0);
    }
}
