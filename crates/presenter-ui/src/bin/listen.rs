//! The pages of those who listen: the guests' translation, its QR code, the
//! interpreter and the prompter (šepkár), who sends the interpreter hints.

use leptos::prelude::*;
use presenter_ui::pages::guest::{GuestPage, GuestQrPage};
use presenter_ui::pages::interpreter::InterpreterPage;
use presenter_ui::pages::sepkar::SepkarPage;
use presenter_ui::state::theme;
use presenter_ui::utils::window::current_pathname;
use presenter_ui::{not_found, start};

/// The guests' page stands at `/` of an address of its own (#999).
const GUESTS: &str = "/";

fn main() {
    theme::put_on();
    let address = current_pathname();
    // The guests' page is public and counts nothing.
    let name = (address != GUESTS).then_some(current_pathname as fn() -> String);
    start(name, || match current_pathname().as_str() {
        GUESTS => view! { <GuestPage /> }.into_any(),
        "/ui/guest-qr" => view! { <GuestQrPage /> }.into_any(),
        "/ui/interpreter" => view! { <InterpreterPage /> }.into_any(),
        "/ui/sepkar" => view! { <SepkarPage /> }.into_any(),
        _ => not_found(),
    });
}
