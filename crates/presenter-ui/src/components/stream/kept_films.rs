//! The films that the page of the stream has in its own memory (#1206).
//!
//! A film comes round again and again. Each time the browser would ask the server for
//! it anew, some dozens of megabytes in the same cable as the live picture. So the page
//! fetches every film of its lists once, whole, and plays it from memory from then on;
//! until it is there, it plays over the network. The page owns them, not the element:
//! an element is made anew with every change of its scene. Pictures and songs are small
//! and go over the network.

use std::collections::{HashMap, HashSet};

use gloo_net::http::Request;
use leptos::prelude::*;
use leptos::web_sys::{AbortController, Blob, RequestCache, Url};
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;

/// What all of them may have together.
const ROOM: u64 = 512 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
enum State {
    Awaited,
    /// Under this address of the browser.
    Here {
        address: String,
        size: u64,
    },
    /// Awaited again once another film leaves.
    TooLarge,
    /// Awaited again when a list is read.
    Failed,
    /// It did not play from memory.
    Broken,
}

impl State {
    fn address(self) -> Option<String> {
        match self {
            Self::Here { address, .. } => Some(address),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
struct Film {
    url: String,
    state: State,
    /// How many play it from memory now. It must not go away under them.
    players: usize,
}

#[derive(Debug, Default)]
struct Shelf {
    films: Vec<Film>,
    /// What each element has in its list.
    lists: HashMap<i64, Vec<String>>,
}

impl Shelf {
    fn film(&mut self, url: &str) -> Option<&mut Film> {
        self.films.iter_mut().find(|film| film.url == url)
    }

    fn is_wanted(&self, url: &str) -> bool {
        let mut lists = self.lists.values().flatten();
        lists.any(|wanted| wanted == url)
    }

    /// The list of `element` is this one now. Returns what goes out of memory.
    fn want(&mut self, element: i64, urls: Vec<String>) -> Vec<String> {
        for url in &urls {
            if self.film(url).is_none() {
                self.films.push(Film {
                    url: url.clone(),
                    state: State::Awaited,
                    players: 0,
                });
            }
        }
        self.lists.insert(element, urls);
        self.await_again(&State::Failed);
        self.sweep()
    }

    /// The output has these elements now, in all its scenes.
    fn only(&mut self, elements: &HashSet<i64>) -> Vec<String> {
        self.lists.retain(|element, _| elements.contains(element));
        self.sweep()
    }

    fn await_again(&mut self, those: &State) {
        for film in self.films.iter_mut().filter(|film| film.state == *those) {
            film.state = State::Awaited;
        }
    }

    /// Lets go of what nobody wants and nobody plays.
    fn sweep(&mut self) -> Vec<String> {
        let films = std::mem::take(&mut self.films);
        let (kept, gone): (Vec<_>, Vec<_>) = films
            .into_iter()
            .partition(|film| film.players > 0 || self.is_wanted(&film.url));
        self.films = kept;
        let gone = gone.into_iter().filter_map(|film| film.state.address());
        let gone: Vec<_> = gone.collect();
        if !gone.is_empty() {
            self.await_again(&State::TooLarge);
        }
        gone
    }

    /// The next film to fetch, and how large it may be.
    fn next(&self) -> Option<(String, u64)> {
        let awaited = |film: &&Film| film.state == State::Awaited;
        let film = self.films.iter().find(awaited)?;
        let taken = self.films.iter().map(|film| match film.state {
            State::Here { size, .. } => size,
            _ => 0,
        });
        let room = ROOM.saturating_sub(taken.sum());
        Some((film.url.clone(), room))
    }

    /// Returns whether it is still wanted.
    fn set(&mut self, url: &str, state: State) -> bool {
        let film = self.film(url);
        film.map(|film| film.state = state).is_some()
    }

    fn has(&self, url: &str) -> bool {
        let mut films = self.films.iter();
        films.any(|film| film.url == url && matches!(film.state, State::Here { .. }))
    }

    fn take(&mut self, url: &str) -> Option<String> {
        let film = self.film(url)?;
        let State::Here { address, .. } = &film.state else {
            return None;
        };
        film.players += 1;
        Some(address.clone())
    }

    /// Over the network from now on. Returns what goes out of memory.
    fn leave(&mut self, url: &str) -> Option<String> {
        let film = self.film(url)?;
        let address = std::mem::replace(&mut film.state, State::Broken).address()?;
        self.await_again(&State::TooLarge);
        Some(address)
    }

    fn give_back(&mut self, url: &str) -> Vec<String> {
        if let Some(film) = self.film(url) {
            film.players = film.players.saturating_sub(1);
        }
        self.sweep()
    }
}

fn let_go(addresses: Vec<String>) {
    for address in addresses {
        let _ = Url::revoke_object_url(&address);
    }
}

#[derive(Clone, Copy, Default)]
pub struct KeptFilms {
    shelf: RwSignal<Shelf>,
    is_fetching: StoredValue<bool>,
}

impl KeptFilms {
    /// The output has these elements now, in all its scenes.
    pub fn only(self, elements: &HashSet<i64>) {
        let gone = self
            .shelf
            .try_update_untracked(|shelf| shelf.only(elements));
        let_go(gone.unwrap_or_default());
    }

    /// The films in the list of `element`, each time the list is read: what could not
    /// be fetched before is tried again.
    pub(super) fn want(self, element: i64, urls: Vec<String>) {
        let want = |shelf: &mut Shelf| shelf.want(element, urls);
        let_go(self.shelf.try_update_untracked(want).unwrap_or_default());
        let is_fetching = self.is_fetching.try_get_value().unwrap_or(true);
        if !is_fetching {
            let _ = self.is_fetching.try_set_value(true);
            leptos::task::spawn_local(async move {
                self.fetch_all().await;
                let _ = self.is_fetching.try_set_value(false);
            });
        }
    }

    /// One after another: the cable is not theirs alone.
    async fn fetch_all(self) {
        while let Some((url, room)) = self.shelf.try_with_untracked(Shelf::next).flatten() {
            let state = match fetch(&url, room).await {
                Ok(Some(film)) => match Url::create_object_url_with_blob(&film) {
                    Ok(address) => State::Here {
                        address,
                        size: film.size() as u64,
                    },
                    Err(_) => State::Broken,
                },
                Ok(None) => State::TooLarge,
                Err(why) => {
                    leptos::logging::log!("stream playback: a film was not kept: {why}");
                    State::Failed
                }
            };
            let came = state.clone().address();
            let put = |shelf: &mut Shelf| shelf.set(&url, state);
            if !self.shelf.try_update(put).unwrap_or_default() {
                let_go(came.into_iter().collect());
            }
        }
    }

    /// Followed: whether the film is in memory.
    pub(super) fn has(self, url: &str) -> bool {
        self.shelf.with(|shelf| shelf.has(url))
    }

    /// The film's address in memory, for somebody who plays it now and gives it back.
    pub(super) fn take(self, url: &str) -> Option<String> {
        let take = |shelf: &mut Shelf| shelf.take(url);
        self.shelf.try_update_untracked(take).flatten()
    }

    pub(super) fn give_back(self, url: &str) {
        let give_back = |shelf: &mut Shelf| shelf.give_back(url);
        let gone = self.shelf.try_update_untracked(give_back);
        let_go(gone.unwrap_or_default());
    }

    /// It did not play from memory: over the network from now on.
    pub(super) fn leave(self, url: &str) {
        let gone = self.shelf.try_update_untracked(|shelf| shelf.leave(url));
        let_go(gone.flatten().into_iter().collect());
    }
}

/// `None` for a film larger than `room`. The browser's cache is left out: a second
/// copy there would only push out other files.
async fn fetch(url: &str, room: u64) -> Result<Option<Blob>, String> {
    let said = |err: wasm_bindgen::JsValue| format!("{err:?}");
    let stop = AbortController::new().map_err(said)?;
    let request = Request::get(url)
        .cache(RequestCache::NoStore)
        .abort_signal(Some(&stop.signal()));
    let answer = request.send().await.map_err(|err| err.to_string())?;
    if !answer.ok() {
        return Err(answer.status().to_string());
    }
    let size = answer.headers().get("content-length");
    let size = size.and_then(|size| size.parse::<u64>().ok());
    if size.is_none_or(|size| size > room) {
        stop.abort();
        return Ok(None);
    }
    let answer: web_sys::Response = answer.into();
    let film = answer.blob().map_err(said)?;
    let film = JsFuture::from(film).await.map_err(said)?;
    film.dyn_into::<Blob>().map(Some).map_err(said)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn urls(urls: &[&str]) -> Vec<String> {
        urls.iter().map(|url| url.to_string()).collect()
    }

    fn here(address: &str, size: u64) -> State {
        State::Here {
            address: address.to_string(),
            size,
        }
    }

    #[test]
    fn each_film_is_fetched_once() {
        let mut shelf = Shelf::default();
        assert!(shelf.want(1, urls(&["a", "b", "a"])).is_empty());
        assert_eq!(shelf.next(), Some(("a".to_string(), ROOM)));
        assert_eq!(shelf.take("a"), None, "not there yet");
        assert!(shelf.set("a", here("blob:a", 100)));
        assert_eq!(shelf.next(), Some(("b".to_string(), ROOM - 100)));
        assert!(shelf.set("b", State::TooLarge));
        // The list is read again, and another element has the same film.
        assert!(shelf.want(1, urls(&["a", "b", "a"])).is_empty());
        assert!(shelf.want(2, urls(&["a"])).is_empty());
        assert_eq!(shelf.next(), None);
        assert!(shelf.has("a") && !shelf.has("b"));
        assert_eq!(shelf.take("a").as_deref(), Some("blob:a"));
        assert_eq!(shelf.take("b"), None);
    }

    #[test]
    fn a_film_leaves_with_the_last_list_that_has_it() {
        let mut shelf = Shelf::default();
        for element in [1, 2] {
            shelf.want(element, urls(&["a"]));
        }
        shelf.set("a", here("blob:a", 1));
        assert!(shelf.want(1, urls(&[])).is_empty(), "the other one has it");
        assert_eq!(shelf.want(2, urls(&["b"])), ["blob:a"]);
        assert!(!shelf.set("a", here("blob:late", 1)), "nobody waits for it");
        assert_eq!(shelf.next().map(|(url, _)| url).as_deref(), Some("b"));
    }

    #[test]
    fn a_film_leaves_with_its_element() {
        let mut shelf = Shelf::default();
        shelf.want(1, urls(&["a"]));
        shelf.want(2, urls(&["b"]));
        shelf.set("a", here("blob:a", ROOM));
        shelf.set("b", State::TooLarge);
        assert!(shelf.only(&HashSet::from([1, 2])).is_empty());
        assert_eq!(shelf.next(), None);
        // Now there is room for the other one.
        assert_eq!(shelf.only(&HashSet::from([2, 3])), ["blob:a"]);
        assert_eq!(shelf.next(), Some(("b".to_string(), ROOM)));
    }

    #[test]
    fn a_film_that_did_not_come_holds_up_no_other() {
        let mut shelf = Shelf::default();
        shelf.want(1, urls(&["a", "b"]));
        shelf.set("a", State::Failed);
        assert_eq!(shelf.next().map(|(url, _)| url).as_deref(), Some("b"));
        shelf.set("b", here("blob:b", 1));
        assert_eq!(shelf.next(), None, "not again at once");
        shelf.want(1, urls(&["a", "b"]));
        assert_eq!(shelf.next().map(|(url, _)| url).as_deref(), Some("a"));
    }

    #[test]
    fn a_film_stays_as_long_as_it_plays() {
        let mut shelf = Shelf::default();
        shelf.want(1, urls(&["a"]));
        shelf.set("a", here("blob:a", 1));
        shelf.take("a");
        shelf.take("a");
        assert!(shelf.want(1, urls(&[])).is_empty());
        assert!(shelf.give_back("a").is_empty(), "the other one plays on");
        assert_eq!(shelf.give_back("a"), ["blob:a"]);
        assert!(shelf.give_back("a").is_empty());
    }

    #[test]
    fn a_film_that_did_not_play_makes_room_for_another() {
        let mut shelf = Shelf::default();
        shelf.want(1, urls(&["a", "b"]));
        shelf.set("a", here("blob:a", ROOM));
        shelf.set("b", State::TooLarge);
        assert_eq!(shelf.leave("a").as_deref(), Some("blob:a"));
        assert_eq!(shelf.next(), Some(("b".to_string(), ROOM)));
    }

    #[test]
    fn a_film_that_does_not_play_from_memory_leaves_it() {
        let mut shelf = Shelf::default();
        shelf.want(1, urls(&["a"]));
        shelf.set("a", here("blob:a", 1));
        shelf.take("a");
        assert_eq!(shelf.leave("a").as_deref(), Some("blob:a"));
        shelf.want(1, urls(&["a"]));
        assert_eq!((shelf.take("a"), shelf.next()), (None, None));
        assert!(shelf.give_back("a").is_empty());
    }
}
