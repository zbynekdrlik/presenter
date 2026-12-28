use leptos::prelude::*;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::JsCast;
use web_sys::HtmlElement;

/// A letter of each file a bundled font comes in (`styles/base.css`): a font asked for
/// with this text is there for every text.
pub const EVERY_FILE: &str = "a\u{13e}";

/// Goes up whenever every text has to be measured again although none changed:
/// the window has another size, or a font arrived after the text.
#[derive(Clone, Copy)]
struct MeasuredAgain(ReadSignal<u32>);

/// The texts below the caller are measured again when the window or a font
/// changes what fits.
pub fn provide_measuring() {
    let (times, set_times) = signal(0_u32);
    let again = move || {
        let _ = set_times.try_update(|times| *times += 1);
    };
    let resized = window_event_listener(leptos::ev::resize, move |_| again());
    on_cleanup(move || resized.remove());
    let fonts = crate::utils::window::document().fonts();
    let arrived = Closure::<dyn Fn()>::new(again);
    let _ = fonts.add_event_listener_with_callback("loadingdone", arrived.as_ref().unchecked_ref());
    // The set of fonts lives as long as the page.
    arrived.forget();
    // Before the first song, so that a line is not drawn twice in front of people.
    let _ = fonts.load_with_text("1em Inter", EVERY_FILE);
    provide_context(MeasuredAgain(times));
}

/// How often the texts were measured again; tracked.
fn measured_again() -> impl Fn() -> u32 + Copy {
    let again = use_context::<MeasuredAgain>();
    move || again.map_or(0, |MeasuredAgain(times)| times.get())
}

/// Reactive autofit effect: re-runs autofit whenever the trigger signal changes,
/// or something else changes what fits ([`provide_measuring`]).
///
/// Schedules autofit via `requestAnimationFrame` to ensure DOM is updated before
/// measuring. Use this for PROPORTIONAL text (lyrics) where two strings of the
/// same length can render to different widths — every change must re-fit.
pub fn autofit_effect<T: 'static>(
    node_ref: NodeRef<leptos::html::Div>,
    max_font: f64,
    trigger: impl Fn() -> T + 'static,
) {
    let measured_again = measured_again();
    Effect::new(move |_| {
        let _trigger = trigger();
        measured_again();
        if let Some(el) = node_ref.get() {
            let html_el: &HtmlElement = &el;
            let el_clone = html_el.clone();
            let cb = wasm_bindgen::closure::Closure::once_into_js(move || {
                autofit_text(&el_clone, max_font);
            });
            let _ = web_sys::window()
                .expect("window")
                .request_animation_frame(cb.as_ref().unchecked_ref());
        }
    });
}

/// Like [`autofit_effect`], but only re-fits when the trigger TEXT changes
/// LENGTH — for FIXED-WIDTH / tabular-nums content (the status bar's clock,
/// song number and connection+latency text).
///
/// # Why
///
/// [`autofit_text`] binary-searches the font size, forcing ~7 synchronous
/// layout reflows per call. The status-bar clock ticks every second, so an
/// unguarded effect ran that search once a second — on a weak stage TV that
/// stalled the compositor into a ~once-a-second micro-hitch (the original reason
/// the plain-JS lite player was forked off). The status-bar texts are
/// fixed-format / tabular (clock `21:28:07`→`21:28:08`, song `#095`,
/// `CONNECTED · 25 MS`), so equal CHARACTER LENGTH ⇒ equal rendered width ⇒ the
/// already-applied font size still fits. Re-fitting only on a length change
/// removes the per-second reflow while still re-fitting on real content changes
/// (`CONNECTED`→`CONNECTING…`, a different-length song number). This must NOT be
/// used for proportional text (lyrics) — there, same length ≠ same width.
///
/// COUPLING: the "equal char-length ⇒ equal width" optimization REQUIRES the
/// status-bar texts to render in a tabular/monospace face. `stage.css` supplies
/// `font-variant-numeric: tabular-nums` on `.stage__clock`, `.stage__song-number`
/// and `.stage__connection`; dropping that CSS would silently break this autofit
/// (proportional digits → unequal width at equal length → clipped text).
pub fn autofit_effect_tabular(
    node_ref: NodeRef<leptos::html::Div>,
    max_font: f64,
    trigger: impl Fn() -> String + 'static,
) {
    let last_fit = std::cell::Cell::new(None::<(usize, u32)>);
    let measured_again = measured_again();
    Effect::new(move |_| {
        let fit = Some((trigger().chars().count(), measured_again()));
        if fit == last_fit.replace(fit) {
            return; // same width as the last fit — skip the reflow search
        }
        if let Some(el) = node_ref.get() {
            let html_el: &HtmlElement = &el;
            let el_clone = html_el.clone();
            let cb = wasm_bindgen::closure::Closure::once_into_js(move || {
                autofit_text(&el_clone, max_font);
            });
            let _ = web_sys::window()
                .expect("window")
                .request_animation_frame(cb.as_ref().unchecked_ref());
        }
    });
}

/// Auto-fit text to fill a container by binary-searching font size.
///
/// Sets the element's `font-size` style to the largest value in `[1, max_font_px]`
/// where the content does not overflow the container.
pub fn autofit_text(element: &HtmlElement, max_font_px: f64) {
    let style = element.style();

    // Try max first — if it fits, done
    let _ = style.set_property("font-size", &format!("{max_font_px}px"));
    if !is_overflowing(element) {
        return;
    }

    // Binary search between 1px and max
    let mut lo: f64 = 1.0;
    let mut hi: f64 = max_font_px;

    while (hi - lo) > 0.5 {
        let mid = (lo + hi) / 2.0;
        let _ = style.set_property("font-size", &format!("{mid}px"));
        if is_overflowing(element) {
            hi = mid;
        } else {
            lo = mid;
        }
    }

    let _ = style.set_property("font-size", &format!("{lo}px"));
}

fn is_overflowing(el: &HtmlElement) -> bool {
    el.scroll_height() > el.client_height() || el.scroll_width() > el.client_width()
}
