//! The sheet about one thing of the server's tables: a place, a person, a
//! metal. It is read when the sheet opens, again when the reader changes the
//! translation (the verses come numbered as it does), and when somebody asks for
//! it once more.

use leptos::attr::custom::custom_attribute;
use leptos::prelude::*;
use presenter_api::study::sheets::Reader;
use presenter_api::Endpoint;

use super::sheet::Sheet;
use super::Study;
use crate::api::call::call;
use crate::components::unread::Unread;
use crate::state::read::{if_there, Read};

/// What the sheet calls itself, for the reader and for tests and styles.
#[derive(Clone, Copy)]
pub(super) struct Named {
    pub(super) role: &'static str,
    /// The attribute with the id of what it shows.
    pub(super) of: &'static str,
    /// Its title until the name is here.
    pub(super) title: &'static str,
    pub(super) loading: &'static str,
    pub(super) missing: (&'static str, &'static str),
    pub(super) error: &'static str,
}

pub(super) fn sheet_of<E>(
    s: Study,
    endpoint: E,
    id: String,
    named: Named,
    name: fn(&E::Answer) -> &str,
    detail: impl Fn(&E::Answer) -> AnyView + Send + Sync + 'static,
) -> impl IntoView
where
    E: Endpoint<At = String, Ask = Reader> + Copy + Send + Sync + 'static,
    E::Answer: Sync,
{
    let read = RwSignal::new(Read::<Option<E::Answer>>::Underway);
    let translation = Memo::new(move |_| {
        let read = s.route.with(|route| route.translation.clone());
        read.unwrap_or_default()
    });
    let asked_for = id.clone();
    Effect::new(move |_| {
        s.retry.track();
        let reader = translation.get();
        read.set(Read::Underway);
        let id = asked_for.clone();
        leptos::task::spawn_local(async move {
            let answer = call(endpoint, id, Reader::of(&reader)).await;
            // The sheet may be gone, or another translation read by now.
            if translation.try_get_untracked().as_ref() == Some(&reader) {
                let _ = read.try_set(Read::of(if_there(answer)));
            }
        });
    });
    let title = Signal::derive(move || {
        read.with(|read| match read {
            Read::Here(Some(answer)) => name(answer).to_string(),
            _ => named.title.to_string(),
        })
    });
    let state = Signal::derive(move || {
        read.with(|read| match read {
            Read::Here(None) => "missing",
            read => read.marker(),
        })
    });
    let hint = |role, words| view! { <p class="study-sheet__hint" data-role=role>{words}</p> };
    let body = move || {
        read.with(|read| match read {
            Read::Underway => hint(named.loading, "Načítavam…").into_any(),
            Read::Here(None) => hint(named.missing.0, named.missing.1).into_any(),
            Read::Here(Some(answer)) => detail(answer),
            Read::Failed(words) => {
                let again = move |()| s.read_again();
                view! {
                    <Unread
                        role=named.error
                        words=words.clone()
                        key_role="study-retry"
                        again=again
                    />
                }
                .into_any()
            }
        })
    };
    let of = custom_attribute(named.of, id);
    view! {
        <Sheet s=s role=named.role title=title modal=true state=state>
            <div class="study-place" {..of}>{body}</div>
        </Sheet>
    }
}
