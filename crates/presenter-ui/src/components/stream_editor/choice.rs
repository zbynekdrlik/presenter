//! A key that opens a few choices: on a computer a menu under it, on a phone a
//! sheet from the lower edge. What was chosen closes it; a field in it does not.

use leptos::attr::any_attribute::{AnyAttribute, IntoAnyAttribute};
use leptos::attr::custom::custom_attribute;
use leptos::prelude::*;
use wasm_bindgen::JsCast;
use wstack_look::page::{Dialog, Menu};

use super::StreamEditorCtx;
use crate::components::icon::{icon, CARET};
use crate::components::talk::role_of;
use crate::utils::keyboard::let_go_of_the_pressed_button;

#[component]
pub fn Choice(
    ctx: StreamEditorCtx,
    /// Which it is, in `data-menu`; also the sheet's name in `ctx.sheet`.
    id: &'static str,
    /// Over the sheet of a phone, and of a key that is only a drawing.
    name: &'static str,
    /// On the key.
    #[prop(into)]
    label: ViewFn,
    /// The label is a drawing and says no word.
    #[prop(optional)]
    is_drawing: bool,
    children: ChildrenFn,
) -> impl IntoView {
    let children = StoredValue::new(children);
    let inside = move || {
        view! {
            <div data-role="stream-menu" data-menu=id on:click=move |ev| chosen(ctx, &ev)>
                {children.with_value(|children| children())}
            </div>
        }
    };
    let label = StoredValue::new(label);
    let of_a_phone = move || {
        view! {
            <Sheet ctx=ctx id=id name=name label=label.get_value() is_drawing=is_drawing>
                {inside()}
            </Sheet>
        }
        .into_any()
    };
    let of_a_computer = move || {
        let label = label.get_value();
        if is_drawing {
            view! {
                <Menu label=label called=name button_attrs=key_attrs(id)>
                    {inside()}
                </Menu>
            }
            .into_any()
        } else {
            view! {
                <Menu label=label button_attrs=key_attrs(id)>
                    {inside()}
                </Menu>
            }
            .into_any()
        }
    };
    move || {
        if ctx.phone.get() {
            of_a_phone()
        } else {
            of_a_computer()
        }
    }
}

fn key_attrs(id: &'static str) -> Vec<AnyAttribute> {
    vec![
        role_of("stream-menu-toggle"),
        custom_attribute("data-menu", id).into_any_attr(),
    ]
}

/// A press inside. The menu of a computer closes by itself.
fn chosen(ctx: StreamEditorCtx, ev: &web_sys::MouseEvent) {
    let on = ev
        .target()
        .and_then(|on| on.dyn_into::<web_sys::Element>().ok());
    let is_choice = on.is_some_and(|on| matches!(on.closest("a, button"), Ok(Some(_))));
    if is_choice {
        let_go_of_the_pressed_button();
        ctx.sheet.set(None);
    }
}

#[component]
fn Sheet(
    ctx: StreamEditorCtx,
    id: &'static str,
    name: &'static str,
    label: ViewFn,
    is_drawing: bool,
    children: Children,
) -> impl IntoView {
    let is_open = Signal::derive(move || ctx.sheet.get() == Some(id));
    let open = move |_| {
        let_go_of_the_pressed_button();
        ctx.sheet.set(Some(id));
    };
    view! {
        <button
            type="button"
            class="ws-button ws-quiet"
            class:ws-icon=is_drawing
            data-role="stream-menu-toggle"
            data-menu=id
            aria-label=is_drawing.then_some(name)
            aria-haspopup="dialog"
            aria-expanded=move || is_open.get().to_string()
            on:click=open
        >
            {label.run()}
            {(!is_drawing).then(|| icon(CARET))}
        </button>
        <Dialog
            name=name
            open=is_open
            close=move || ctx.sheet.set(None)
            closes="Zavrieť"
            beside=true
            sheet=true
            cross=vec![role_of("stream-menu-close")]
            attr:data-role="stream-menu-sheet"
            attr:data-menu=id
        >
            {children()}
        </Dialog>
    }
}
