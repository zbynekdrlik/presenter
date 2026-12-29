//! The values of the chosen element (#714). Every field writes into the draft, so
//! the picture and the frames in it follow at once; the stream follows with
//! „Uložiť“ (`element_list.rs` has the keys).

use leptos::prelude::*;
use presenter_core::{
    AnimationPreset, Frame, ImageFit, StreamElementProps, TextBox, STREAM_DEFAULT_FADE_MS,
    STREAM_FRAME_POS_MAX_PCT, STREAM_FRAME_POS_MIN_PCT, STREAM_FRAME_SIZE_MAX_PCT,
};

use super::fields::{
    from_percent, held, range, to_percent, value, Colour, Number, One, OneOf, Part, Pick, Range,
    Tick, Value, PERCENT,
};
use super::frame_math::{round1, MIN_SIZE_PCT};
use super::image_picker::ImageKey;
use super::playback_fields::PlaybackFields;
use super::props_access::{
    default_text_box, join_color, read_frame, read_opacity, read_transition, split_color,
    with_frame_mut, with_opacity_mut, with_transition_mut, TsSlot,
};
use super::text_style_form::TextStyleForm;
use super::transition_choice::{self, TransitionChoice};
use super::StreamEditorCtx;

type Draft = RwSignal<StreamElementProps>;

/// The two timers of Presenter. The output shows the countdown to the start
/// whichever is chosen (#709).
const TIMERS: [i64; 2] = [1, 2];
const TIMER_NAMES: &[(&str, &str)] = &[("1", "Odpočet do začiatku"), ("2", "Časomiera kázne")];

const FITS: [ImageFit; 3] = [ImageFit::Contain, ImageFit::Cover, ImageFit::Stretch];
const FIT_NAMES: &[(&str, &str)] = &[
    ("contain", "Celý obrázok"),
    ("cover", "Vyplniť (orezať)"),
    ("stretch", "Roztiahnuť"),
];

const ANIMATIONS: [AnimationPreset; 3] = [
    AnimationPreset::SlideLeft,
    AnimationPreset::SlideUp,
    AnimationPreset::Wipe,
];
const ANIMATION_NAMES: &[(&str, &str)] = &[
    ("slide_left", "Zľava"),
    ("slide_up", "Zdola"),
    ("wipe", "Odkrytie"),
];

const MILLISECONDS: Range = range(0.0, 10_000.0, 50.0);

#[component]
pub fn ElementForm(ctx: StreamEditorCtx) -> impl IntoView {
    let draft = ctx.draft;
    let fonts = ctx.fonts;
    let kind = Memo::new(move |_| draft.with(|props| props.kind_str()));
    let of_kind = move || {
        match kind.get() {
        "image" => view! { <ImageFields ctx=ctx /> }.into_any(),
        "color" => view! { <ColourFields draft=draft /> }.into_any(),
        "countdown" => view! { <CountdownFields ctx=ctx /> }.into_any(),
        "lyrics" => view! {
            <div data-role="stream-lyrics-fields">
                <LyricsTicks draft=draft />
                <TextStyleForm draft=draft ts_slot=TsSlot::LyricsMain label="Hlavný text" role="main" fonts=fonts />
                <TextStyleForm draft=draft ts_slot=TsSlot::LyricsTranslation label="Preklad" role="translation" fonts=fonts />
            </div>
        }
        .into_any(),
        "verse" => view! {
            <div data-role="stream-verse-fields">
                <VerseTicks draft=draft />
                <TextStyleForm draft=draft ts_slot=TsSlot::VerseText label="Text verša" role="text" fonts=fonts />
                <TextStyleForm draft=draft ts_slot=TsSlot::VerseSecondary label="Druhý jazyk" role="secondary" fonts=fonts />
                <TextStyleForm draft=draft ts_slot=TsSlot::VerseReference label="Odkaz" role="reference" fonts=fonts />
            </div>
        }
        .into_any(),
        "lower_third" => view! { <PlateFields ctx=ctx /> }.into_any(),
        "playback" => view! { <PlaybackFields ctx=ctx /> }.into_any(),
        _ => ().into_any(),
    }
    };
    // A countdown has one in the model but changes every second, and a fade would
    // flicker (#776).
    let changes = move || matches!(kind.get(), "lyrics" | "verse" | "playback");
    view! {
        <div class="element-form" data-role="stream-prop-form">
            <FrameFields draft=draft />
            {of_kind}
            <Show when=changes>
                <ChangeFields draft=draft />
            </Show>
        </div>
    }
}

/// Where it is. It may lie outside the picture, for something that comes in; the
/// numbers hold to what the server takes, so it never refuses a frame (#777).
#[component]
fn FrameFields(draft: Draft) -> impl IntoView {
    const PLACE: Range = held(STREAM_FRAME_POS_MIN_PCT, STREAM_FRAME_POS_MAX_PCT, 0.1);
    const SIZE: Range = held(MIN_SIZE_PCT, STREAM_FRAME_SIZE_MAX_PCT, 0.1);
    let side = move |read: fn(&Frame) -> f32, write: fn(&mut Frame, f32)| {
        value(
            draft,
            move |props| Some(round1(read(&read_frame(props)))),
            move |props, new: Option<f32>| {
                if let Some(new) = new {
                    with_frame_mut(props, |frame| write(frame, round1(new)));
                }
            },
        )
    };
    let x = side(|frame| frame.x_pct, |frame, new| frame.x_pct = new);
    let y = side(|frame| frame.y_pct, |frame, new| frame.y_pct = new);
    let w = side(|frame| frame.w_pct, |frame, new| frame.w_pct = new);
    let h = side(|frame| frame.h_pct, |frame, new| frame.h_pct = new);
    view! {
        <Part name="Poloha a veľkosť (% obrazu)" role="stream-frame">
            <div class="fields">
                <Number label="Zľava" role="stream-frame-x" value=x range=PLACE />
                <Number label="Zhora" role="stream-frame-y" value=y range=PLACE />
                <Number label="Šírka" role="stream-frame-w" value=w range=SIZE />
                <Number label="Výška" role="stream-frame-h" value=h range=SIZE />
            </div>
        </Part>
    }
}

/// The opacity of a whole element (#776).
#[component]
pub(super) fn Opacity(draft: Draft, role: &'static str) -> impl IntoView {
    let opacity = value(
        draft,
        |props| read_opacity(props).map(to_percent),
        |props, new: Option<f32>| {
            if let Some(new) = new {
                with_opacity_mut(props, |opacity| *opacity = from_percent(new));
            }
        },
    );
    view! { <Number label="Krytie v %" role=role value=opacity range=PERCENT class="wide" /> }
}

/// How a picture lies in its frame.
#[component]
pub(super) fn Fit(draft: Draft, role: &'static str) -> impl IntoView {
    let fit = value(
        draft,
        |props| match props {
            StreamElementProps::Image { fit, .. } | StreamElementProps::Playback { fit, .. } => {
                FITS.iter().position(|one| one == fit).unwrap_or(0)
            }
            _ => 0,
        },
        |props, nr| match props {
            StreamElementProps::Image { fit, .. } | StreamElementProps::Playback { fit, .. } => {
                *fit = FITS[nr];
            }
            _ => {}
        },
    );
    view! { <Pick label="V ráme" role=role value=fit options=FIT_NAMES /> }
}

#[component]
fn ImageFields(ctx: StreamEditorCtx) -> impl IntoView {
    let draft = ctx.draft;
    view! {
        <Part name="Obrázok" role="stream-image-fields">
            <ImageKey ctx=ctx />
            <div class="fields">
                <Fit draft=draft role="stream-image-fit" />
                <Opacity draft=draft role="stream-image-opacity" />
            </div>
        </Part>
    }
}

/// #753: the colour is solid, the opacity stands beside it.
#[component]
fn ColourFields(draft: Draft) -> impl IntoView {
    let colour = value(
        draft,
        |props| match props {
            StreamElementProps::Color { color, .. } => split_color(color).0,
            _ => String::new(),
        },
        |props, rgb| {
            if let StreamElementProps::Color { color, .. } = props {
                *color = rgb;
            }
        },
    );
    view! {
        <Part name="Farba" role="stream-color-fields">
            <div class="fields">
                <Colour label="Farba" role="stream-color-value" value=colour />
                <Opacity draft=draft role="stream-color-opacity" />
            </div>
        </Part>
    }
}

/// Yes or no in one field of the props.
fn tick(
    draft: Draft,
    field: impl Fn(&mut StreamElementProps) -> Option<&mut bool> + Send + Sync + 'static,
    read: impl Fn(&StreamElementProps) -> bool + Send + Sync + 'static,
) -> Value<bool> {
    value(draft, read, move |props, on| {
        if let Some(field) = field(props) {
            *field = on;
        }
    })
}

#[component]
fn LyricsTicks(draft: Draft) -> impl IntoView {
    use StreamElementProps::Lyrics;
    let main = tick(
        draft,
        |props| match props {
            Lyrics { show_main, .. } => Some(show_main),
            _ => None,
        },
        |props| {
            matches!(
                props,
                Lyrics {
                    show_main: true,
                    ..
                }
            )
        },
    );
    let translation = tick(
        draft,
        |props| match props {
            Lyrics {
                show_translation, ..
            } => Some(show_translation),
            _ => None,
        },
        |props| {
            matches!(
                props,
                Lyrics {
                    show_translation: true,
                    ..
                }
            )
        },
    );
    view! {
        <Part name="Čo sa ukáže" role="stream-lyrics-shown">
            <div class="ticks">
                <Tick label="Hlavný text" role="stream-lyrics-show-main" value=main />
                <Tick label="Preklad" role="stream-lyrics-show-translation" value=translation />
            </div>
        </Part>
    }
}

#[component]
fn VerseTicks(draft: Draft) -> impl IntoView {
    use StreamElementProps::Verse;
    let secondary = tick(
        draft,
        |props| match props {
            Verse { show_secondary, .. } => Some(show_secondary),
            _ => None,
        },
        |props| {
            matches!(
                props,
                Verse {
                    show_secondary: true,
                    ..
                }
            )
        },
    );
    view! {
        <Part name="Čo sa ukáže" role="stream-verse-parts">
            <div class="ticks">
                <Tick label="Druhý jazyk" role="stream-verse-show-secondary" value=secondary />
            </div>
        </Part>
    }
}

#[component]
fn CountdownFields(ctx: StreamEditorCtx) -> impl IntoView {
    let draft = ctx.draft;
    let timer = value(
        draft,
        |props| match props {
            StreamElementProps::Countdown { timer_id, .. } => {
                TIMERS.iter().position(|one| one == timer_id).unwrap_or(0)
            }
            _ => 0,
        },
        |props, nr| {
            if let StreamElementProps::Countdown { timer_id, .. } = props {
                *timer_id = TIMERS[nr];
            }
        },
    );
    view! {
        <div data-role="stream-countdown-fields">
            <Part name="Časovač" role="stream-countdown-source">
                <div class="fields">
                    <Pick
                        label="Ktorý čas"
                        role="stream-countdown-timer"
                        value=timer
                        options=TIMER_NAMES
                        class="whole"
                    />
                </div>
            </Part>
            <TextStyleForm draft=draft ts_slot=TsSlot::CountdownStyle label="Číslice" role="countdown" fonts=ctx.fonts />
            <CountdownBox draft=draft />
        </div>
    }
}

/// A card behind the time (#785).
#[component]
fn CountdownBox(draft: Draft) -> impl IntoView {
    fn card(props: &StreamElementProps) -> Option<&TextBox> {
        match props {
            StreamElementProps::Countdown { r#box, .. } => r#box.as_ref(),
            _ => None,
        }
    }
    fn card_mut(props: &mut StreamElementProps) -> Option<&mut TextBox> {
        match props {
            StreamElementProps::Countdown { r#box, .. } => r#box.as_mut(),
            _ => None,
        }
    }
    let number = move |read: fn(&TextBox) -> f32, write: fn(&mut TextBox, f32)| {
        value(
            draft,
            move |props| card(props).map(read),
            move |props, new: Option<f32>| {
                if let (Some(card), Some(new)) = (card_mut(props), new) {
                    write(card, new);
                }
            },
        )
    };
    let is_there = value(
        draft,
        |props| card(props).is_some(),
        |props, on| {
            if let StreamElementProps::Countdown { r#box, .. } = props {
                *r#box = on.then(default_text_box);
            }
        },
    );
    let colour = value(
        draft,
        |props| card(props).map_or(String::new(), |card| split_color(&card.color).0),
        |props, rgb| {
            if let Some(card) = card_mut(props) {
                card.color = rgb;
            }
        },
    );
    let opacity = number(
        |card| to_percent(card.opacity),
        |card, new| card.opacity = from_percent(new),
    );
    let padding = number(|card| card.padding_pct, |card, new| card.padding_pct = new);
    let radius = number(|card| card.radius_pct, |card, new| card.radius_pct = new);
    const OF_HEIGHT: Range = range(0.0, 100.0, 0.1);
    view! {
        <Part name="Pozadie" role="stream-countdown-box-fields">
            <div class="ticks">
                <Tick label="Zobraziť pozadie" role="stream-countdown-box-enable" value=is_there />
            </div>
            <Show when=move || is_there.now.get()>
                <div class="fields">
                    <Colour
                        label="Farba a krytie"
                        role="stream-countdown-box-color"
                        value=colour
                        opacity=("stream-countdown-box-opacity", opacity)
                    />
                    <Number label="Okraj %" role="stream-countdown-box-padding" value=padding range=OF_HEIGHT />
                    <Number label="Zaoblenie %" role="stream-countdown-box-radius" value=radius range=OF_HEIGHT />
                </div>
            </Show>
        </Part>
    }
}

/// How the content changes (#834).
#[component]
fn ChangeFields(draft: Draft) -> impl IntoView {
    const CHOICES: [TransitionChoice; 3] = [
        TransitionChoice::Cut,
        TransitionChoice::Crossfade,
        TransitionChoice::FadeThrough,
    ];
    let choice = value(
        draft,
        |props| {
            let now = read_transition(props).map(|now| TransitionChoice::of(&now));
            CHOICES
                .iter()
                .position(|one| Some(*one) == now)
                .unwrap_or(0)
        },
        |props, nr| with_transition_mut(props, |now| *now = CHOICES[nr].apply(now)),
    );
    let duration = value(
        draft,
        |props| {
            let now = read_transition(props).and_then(|now| transition_choice::duration_ms(&now));
            Some(now.unwrap_or(STREAM_DEFAULT_FADE_MS) as f32)
        },
        |props, new: Option<f32>| {
            if let Some(new) = new {
                with_transition_mut(props, |now| {
                    transition_choice::set_duration_ms(now, new as u32);
                });
            }
        },
    );
    let choices = vec![
        One {
            role: "stream-transition-cut",
            name: "Strih",
            drawing: None,
        },
        One {
            role: "stream-transition-fade",
            name: "Prelínať",
            drawing: None,
        },
        One {
            role: "stream-transition-fade-through",
            name: "Cez prázdno",
            drawing: None,
        },
    ];
    view! {
        <Part name="Keď sa obsah zmení" role="stream-transition">
            <OneOf label="Keď sa obsah zmení" value=choice options=choices />
            <Show when=move || choice.now.get() != 0>
                <div class="fields">
                    <Number
                        label="Ako dlho (ms)"
                        role="stream-transition-ms"
                        value=duration
                        range=MILLISECONDS
                        class="wide"
                    />
                </div>
            </Show>
        </Part>
    }
}

/// The look of a nameplate (#779). Its words come from Menovky.
#[component]
fn PlateFields(ctx: StreamEditorCtx) -> impl IntoView {
    use StreamElementProps::LowerThird;
    let draft = ctx.draft;
    // One arm of the enum has all of them: `$field` is read as a number and
    // written back in its own type.
    macro_rules! number {
        ($field:ident, $kind:ty) => {
            value(
                draft,
                |props| match props {
                    LowerThird { $field, .. } => Some(*$field as f32),
                    _ => None,
                },
                |props, new: Option<f32>| {
                    if let (LowerThird { $field, .. }, Some(new)) = (props, new) {
                        *$field = new as $kind;
                    }
                },
            )
        };
    }
    macro_rules! colour {
        ($field:ident) => {
            value(
                draft,
                |props| match props {
                    LowerThird { $field, .. } => split_color($field).0,
                    _ => String::new(),
                },
                |props, rgb: String| {
                    if let LowerThird { $field, .. } = props {
                        *$field = join_color(&rgb, u8::MAX);
                    }
                },
            )
        };
    }
    let bar = colour!(bar_color);
    let bar_opacity = value(
        draft,
        |props| match props {
            LowerThird { bar_opacity, .. } => Some(to_percent(*bar_opacity)),
            _ => None,
        },
        |props, new: Option<f32>| {
            if let (LowerThird { bar_opacity, .. }, Some(new)) = (props, new) {
                *bar_opacity = from_percent(new);
            }
        },
    );
    let stripe = colour!(accent_color);
    let stripe_width = number!(accent_width_pct, f32);
    let padding = number!(padding_pct, f32);
    let animation = value(
        draft,
        |props| match props {
            LowerThird { animation, .. } => ANIMATIONS
                .iter()
                .position(|one| one == animation)
                .unwrap_or(0),
            _ => 0,
        },
        |props, nr| {
            if let LowerThird { animation, .. } = props {
                *animation = ANIMATIONS[nr];
            }
        },
    );
    let in_ms = number!(in_ms, u32);
    let out_ms = number!(out_ms, u32);
    let auto_hide = number!(auto_hide_s, u32);
    const PART_OF_PLATE: Range = range(0.0, 100.0, 0.5);
    view! {
        <div data-role="stream-lower-third-fields">
            <Part name="Pruh" role="stream-lt-bar">
                <div class="fields">
                    <Colour
                        label="Farba a krytie"
                        role="stream-lt-bar-color"
                        value=bar
                        opacity=("stream-lt-bar-opacity", bar_opacity)
                    />
                    <Number label="Okraj textu %" role="stream-lt-padding" value=padding range=PART_OF_PLATE class="wide" />
                    <Colour label="Farba prúžku" role="stream-lt-accent-color" value=stripe />
                    <Number label="Šírka prúžku %" role="stream-lt-accent-width" value=stripe_width range=PART_OF_PLATE class="wide" />
                </div>
            </Part>
            <TextStyleForm draft=draft ts_slot=TsSlot::LowerThirdPrimary label="Meno" role="primary" fonts=ctx.fonts />
            <TextStyleForm draft=draft ts_slot=TsSlot::LowerThirdSecondary label="Pozícia" role="secondary" fonts=ctx.fonts />
            <Part name="Príchod a odchod" role="stream-lt-motion">
                <div class="fields">
                    <Pick label="Ako príde" role="stream-lt-animation" value=animation options=ANIMATION_NAMES />
                    <Number label="Príde za (ms)" role="stream-lt-in-ms" value=in_ms range=MILLISECONDS class="wide" />
                    <Number label="Odíde za (ms)" role="stream-lt-out-ms" value=out_ms range=MILLISECONDS class="wide" />
                    <Number
                        label="Skryť po (s), 0 = nikdy"
                        role="stream-lt-auto-hide"
                        value=auto_hide
                        range=range(0.0, 120.0, 1.0)
                        class="wide"
                    />
                </div>
            </Part>
        </div>
    }
}
