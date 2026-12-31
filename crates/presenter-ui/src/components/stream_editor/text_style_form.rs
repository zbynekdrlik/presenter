//! How one text of an element looks (#714): its letters, their place in the
//! frame, their shadow and their outline. A verse has three such texts, and each stands in a
//! part of its own; the names of the fields inside are the same in all.

use leptos::prelude::*;
use presenter_core::{
    Outline, Shadow, StreamElementProps, StreamFont, TextAlign, TextStyle, STREAM_OUTLINE_MAX_PX,
};

use super::fields::{
    alpha_to_percent, percent_to_alpha, range, value, Colour, Number, One, OneOf, Part, Tick, Value,
};
use super::font_faces::{family_options, has_italic_face, weight_options};
use super::props_access::{
    default_outline, default_shadow, join_color, read_ts, split_color, with_ts_mut, TsSlot,
};
use crate::components::icon::{LEFT, MIDDLE, RIGHT};

const ALIGNS: [TextAlign; 3] = [TextAlign::Left, TextAlign::Center, TextAlign::Right];

/// One text's values in the draft.
#[derive(Clone, Copy)]
struct Style {
    draft: RwSignal<StreamElementProps>,
    slot: TsSlot,
}

impl Style {
    fn value<T: Default + PartialEq + Send + Sync + 'static>(
        self,
        read: impl Fn(&TextStyle) -> T + Send + Sync + 'static,
        write: impl Fn(&mut TextStyle, T) + Send + Sync + 'static,
    ) -> Value<T> {
        let slot = self.slot;
        value(
            self.draft,
            move |props| read_ts(props, slot).map_or(T::default(), |style| read(&style)),
            move |props, new| with_ts_mut(props, slot, |style| write(style, new)),
        )
    }

    /// A number that is never empty.
    fn number(
        self,
        read: impl Fn(&TextStyle) -> f32 + Send + Sync + 'static,
        write: impl Fn(&mut TextStyle, f32) + Send + Sync + 'static,
    ) -> Value<Option<f32>> {
        self.value(
            move |style| Some(read(style)),
            move |style, new| {
                if let Some(new) = new {
                    write(style, new);
                }
            },
        )
    }

    /// Yes is stored, no is left out: a style nobody touched stays as it was.
    fn tick(
        self,
        field: impl Fn(&mut TextStyle) -> &mut Option<bool> + Copy + Send + Sync + 'static,
        read: impl Fn(&TextStyle) -> Option<bool> + Send + Sync + 'static,
    ) -> Value<bool> {
        self.value(
            move |style| read(style) == Some(true),
            move |style, on| *field(style) = on.then_some(true),
        )
    }

    fn shadow(
        self,
        read: impl Fn(&Shadow) -> f32 + Send + Sync + 'static,
        write: impl Fn(&mut Shadow, f32) + Send + Sync + 'static,
    ) -> Value<Option<f32>> {
        self.value(
            move |style| style.shadow.as_ref().map(&read),
            move |style, new| {
                if let (Some(shadow), Some(new)) = (style.shadow.as_mut(), new) {
                    write(shadow, new);
                }
            },
        )
    }

    fn outline(
        self,
        read: impl Fn(&Outline) -> f32 + Send + Sync + 'static,
        write: impl Fn(&mut Outline, f32) + Send + Sync + 'static,
    ) -> Value<Option<f32>> {
        self.value(
            move |style| style.outline.as_ref().map(&read),
            move |style, new| {
                if let (Some(outline), Some(new)) = (style.outline.as_mut(), new) {
                    write(outline, new);
                }
            },
        )
    }
}

/// NOTE: `ts_slot`, not `slot`: Leptos has a meaning of its own for that name.
#[component]
pub fn TextStyleForm(
    draft: RwSignal<StreamElementProps>,
    ts_slot: TsSlot,
    label: &'static str,
    /// Which text it is, in the part's `data-role`.
    role: &'static str,
    fonts: RwSignal<Vec<StreamFont>>,
) -> impl IntoView {
    let style = Style {
        draft,
        slot: ts_slot,
    };
    let size = style.number(|ts| ts.size_pct, |ts, new| ts.size_pct = new);
    let line_height = style.number(|ts| ts.line_height, |ts, new| ts.line_height = new);
    let spacing = style.value(
        |ts| ts.letter_spacing_em,
        |ts, new| ts.letter_spacing_em = new,
    );
    let colour = style.value(
        |ts| split_color(&ts.color).0,
        |ts, rgb| ts.color = join_color(&rgb, split_color(&ts.color).1),
    );
    let opacity = style.number(
        |ts| alpha_to_percent(split_color(&ts.color).1),
        |ts, new| ts.color = join_color(&split_color(&ts.color).0, percent_to_alpha(new)),
    );
    let align = style.value(
        |ts| ALIGNS.iter().position(|one| *one == ts.align).unwrap_or(0),
        |ts, nr| ts.align = ALIGNS[nr],
    );
    let aligns = vec![
        One {
            role: "stream-ts-align-left",
            name: "Zarovnať vľavo",
            drawing: Some(LEFT),
        },
        One {
            role: "stream-ts-align-center",
            name: "Zarovnať na stred",
            drawing: Some(MIDDLE),
        },
        One {
            role: "stream-ts-align-right",
            name: "Zarovnať vpravo",
            drawing: Some(RIGHT),
        },
    ];
    let capitals = style.tick(|ts| &mut ts.uppercase, |ts| ts.uppercase);
    let has_shadow = style.value(
        |ts| ts.shadow.is_some(),
        |ts, on| ts.shadow = on.then(default_shadow),
    );
    let has_outline = style.value(
        |ts| ts.outline.is_some(),
        |ts, on| ts.outline = on.then(default_outline),
    );
    view! {
        <Part name=label role=format!("stream-ts-{role}")>
            <div class="fields">
                <Letters style=style fonts=fonts />
                <Number label="Veľkosť %" role="stream-ts-size" value=size range=range(0.0, 100.0, 0.1) />
                <Colour
                    label="Farba a krytie"
                    role="stream-ts-color"
                    value=colour
                    opacity=("stream-ts-alpha", opacity)
                />
                <Number
                    label="Riadky"
                    role="stream-ts-line-height"
                    value=line_height
                    range=range(0.5, 3.0, 0.1)
                />
                <OneOf label="Zarovnanie" value=align options=aligns />
                <Number
                    label="Rozostup písmen"
                    role="stream-ts-letter-spacing"
                    value=spacing
                    range=range(-0.2, 1.0, 0.01)
                    class="wide"
                    when_empty="0"
                />
            </div>
            <div class="ticks">
                <Italic style=style fonts=fonts />
                <Tick label="VEĽKÉ" role="stream-ts-uppercase" value=capitals />
                <Tick label="Obrys" role="stream-ts-outline-enable" value=has_outline />
                <Tick label="Tieň" role="stream-ts-shadow-enable" value=has_shadow />
            </div>
            <Show when=move || has_outline.now.get()>
                <OutlineFields style=style />
            </Show>
            <Show when=move || has_shadow.now.get()>
                <ShadowFields style=style />
            </Show>
        </Part>
    }
}

/// The font and the weight. An uploaded font has the weights that were uploaded
/// (#778); a built-in one takes any number.
#[component]
fn Letters(style: Style, fonts: RwSignal<Vec<StreamFont>>) -> impl IntoView {
    let family = style.value(|ts| ts.font_family.clone(), |ts, new| ts.font_family = new);
    let weight = style.value(|ts| ts.weight, |ts, new| ts.weight = new);
    let typed_weight = style.number(|ts| f32::from(ts.weight), |ts, new| ts.weight = new as u16);
    // #827, #830: the choice lies on the options, and a font that the list does
    // not have (yet) is there too, so the field never shows another one.
    let families = move || {
        let current = family.now.get();
        let options = fonts.with(|fonts| family_options(fonts, &current));
        let option = |option: super::font_faces::FamilyOption| {
            let own_letters = format!("font-family:\"{}\";", option.family.replace('"', ""));
            let is_chosen = option.family == current;
            view! {
                <option value=option.family style=own_letters prop:selected=is_chosen>
                    {option.label}
                </option>
            }
        };
        options.into_iter().map(option).collect_view()
    };
    let is_uploaded = Memo::new(move |_| {
        let family = family.now.get();
        fonts.with(|fonts| fonts.iter().any(|font| font.family == family))
    });
    let weights = move || {
        let (family, current) = (family.now.get(), weight.now.get());
        let options = fonts.with(|fonts| weight_options(fonts, &family, current));
        let option = |option: super::font_faces::WeightOption| {
            let is_chosen = option.weight == current;
            view! {
                <option value=option.weight.to_string() prop:selected=is_chosen>{option.label}</option>
            }
        };
        options.into_iter().map(option).collect_view()
    };
    view! {
        <label class="ws-named wide">
            <span>"Písmo"</span>
            <span class="ws-select">
                <select
                    class="ws-field"
                    data-role="stream-ts-font"
                    on:change=move |ev| family.set.run(event_target_value(&ev))
                >
                    {families}
                </select>
            </span>
        </label>
        <Show
            when=move || is_uploaded.get()
            fallback=move || view! {
                <Number
                    label="Hrúbka"
                    role="stream-ts-weight"
                    value=typed_weight
                    range=range(1.0, 1000.0, 1.0)
                    class="wide"
                />
            }
        >
            <label class="ws-named wide">
                <span>"Hrúbka"</span>
                <span class="ws-select">
                    <select
                        class="ws-field"
                        data-role="stream-ts-weight"
                        on:change=move |ev| {
                            if let Ok(new) = event_target_value(&ev).parse() {
                                weight.set.run(new);
                            }
                        }
                    >
                        {weights}
                    </select>
                </span>
            </label>
        </Show>
    }
}

/// #830: only where the font has such a face; what is ticked can always be
/// unticked.
#[component]
fn Italic(style: Style, fonts: RwSignal<Vec<StreamFont>>) -> impl IntoView {
    let italic = style.tick(|ts| &mut ts.italic, |ts| ts.italic);
    let face = style.value(|ts| (ts.font_family.clone(), ts.weight), |_, _| {});
    let has_face = Memo::new(move |_| {
        let (family, weight) = face.now.get();
        fonts.with(|fonts| has_italic_face(fonts, &family, weight))
    });
    let title = Signal::derive(move || {
        if has_face.get() {
            ""
        } else {
            "Toto písmo nemá kurzívu v tejto hrúbke"
        }
    });
    let is_off = Signal::derive(move || !has_face.get() && !italic.now.get());
    view! {
        <Tick label="Kurzíva" role="stream-ts-italic" value=italic disabled=is_off title=title />
    }
}

/// In pixels of a picture that is 1080 high.
#[component]
fn ShadowFields(style: Style) -> impl IntoView {
    const MOVE: super::fields::Range = range(-100.0, 100.0, 1.0);
    let x = style.shadow(|shadow| shadow.x_px, |shadow, new| shadow.x_px = new);
    let y = style.shadow(|shadow| shadow.y_px, |shadow, new| shadow.y_px = new);
    let blur = style.shadow(|shadow| shadow.blur_px, |shadow, new| shadow.blur_px = new);
    let colour = style.value(
        |ts| {
            let shadow = ts.shadow.as_ref();
            shadow.map_or("#000000".to_string(), |s| split_color(&s.color).0)
        },
        |ts, rgb| {
            if let Some(shadow) = ts.shadow.as_mut() {
                shadow.color = join_color(&rgb, split_color(&shadow.color).1);
            }
        },
    );
    let opacity = style.shadow(
        |shadow| alpha_to_percent(split_color(&shadow.color).1),
        |shadow, new| {
            shadow.color = join_color(&split_color(&shadow.color).0, percent_to_alpha(new));
        },
    );
    view! {
        <div class="fields" title="V bodoch obrazu vysokého 1080 bodov">
            <Number label="Tieň vpravo" role="stream-ts-shadow-x" value=x range=MOVE />
            <Number label="Tieň dole" role="stream-ts-shadow-y" value=y range=MOVE />
            <Number
                label="Rozmazanie"
                role="stream-ts-shadow-blur"
                value=blur
                range=range(0.0, 200.0, 1.0)
                class="wide"
            />
            <Colour
                label="Farba tieňa"
                role="stream-ts-shadow-color"
                value=colour
                opacity=("stream-ts-shadow-alpha", opacity)
            />
        </div>
    }
}

/// In pixels of a picture that is 1080 high, as the shadow.
#[component]
fn OutlineFields(style: Style) -> impl IntoView {
    let width = style.outline(|o| o.width_px, |o, new| o.width_px = new);
    let colour = style.value(
        |ts| {
            let outline = ts.outline.as_ref();
            outline.map_or("#000000".to_string(), |o| split_color(&o.color).0)
        },
        |ts, rgb| {
            if let Some(outline) = ts.outline.as_mut() {
                outline.color = join_color(&rgb, split_color(&outline.color).1);
            }
        },
    );
    let opacity = style.outline(
        |o| alpha_to_percent(split_color(&o.color).1),
        |o, new| o.color = join_color(&split_color(&o.color).0, percent_to_alpha(new)),
    );
    view! {
        <div class="fields" title="V bodoch obrazu vysokého 1080 bodov">
            <Number
                label="Hrúbka obrysu"
                role="stream-ts-outline-width"
                value=width
                range=range(0.0, STREAM_OUTLINE_MAX_PX, 0.5)
                class="wide"
            />
            <Colour
                label="Farba obrysu"
                role="stream-ts-outline-color"
                value=colour
                opacity=("stream-ts-outline-alpha", opacity)
            />
        </div>
    }
}
