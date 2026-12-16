//! #1087: a clip whose presenter tag the operator removed in Arena is no
//! longer Presenter's to drive. PP, 16.12.2026: the `#bible-clear` sermon
//! title was renamed and "Refresh mapping" pressed, yet every verse still
//! faded it out, because the #848 cover memory (and the #841 memory of the
//! clips a verse connected) keep clips the mapping no longer lists, to
//! survive a deck switch. A deck switch takes the old deck's clips OUT of the
//! composition; a rename leaves the clip IN it, without the tag. So a fetch
//! that lists a remembered clip without its tag forgets it.
//!
//! The REAL worker against the stateful mock Arena. A rename is
//! `server.reset()` + a new mount whose clip keeps its id and parameters and
//! only loses the tag, then "Refresh mapping".

use super::bible_clear::FADE_STEP;
use super::bible_clear_cover_tests::{
    cover_layers, cover_layers_on, COVER, COVER_OPACITY, RULED_COVER_FADE,
};
use super::bible_clear_cover_worker_tests::{
    param_requests, wait_for, wait_for_opacity, Worker, DECK_TWO,
};
use super::bible_clear_tests::{
    clear_update, connects, deck_layers, mount_arena, opacities_put, start_arena, verse_update,
    A_SIDE_OPACITY, BIBLE_A,
};
use serde_json::{json, Value};
use wiremock::{MockServer, Request};

/// `layers` with the clip `clip_id` renamed to `name` (same id, same
/// parameters): what an operator's rename in Arena does.
fn renamed(mut layers: Vec<Value>, clip_id: i64, name: &str) -> Vec<Value> {
    let clips = layers
        .iter_mut()
        .filter_map(|layer| layer["clips"].as_array_mut())
        .flatten();
    for clip in clips.filter(|clip| clip["id"] == json!(clip_id)) {
        clip["name"] = json!({ "value": name });
    }
    layers
}

/// Serve `layers` from now on (the parameters keep `kept` levels) and press
/// "Refresh mapping".
async fn remount(
    server: &MockServer,
    worker: &Worker,
    layers: Vec<Value>,
    kept: &[(i64, f64)],
) -> usize {
    server.reset().await;
    let params = mount_arena(server, layers).await;
    for &(param, opacity) in kept {
        params.set(param, opacity);
    }
    worker.refresh_mapping().await;
    received(server).await.len()
}

async fn received(server: &MockServer) -> Vec<Request> {
    server.received_requests().await.expect("requests")
}

/// Every request to the opacity parameter `param` from `since` on, any method.
fn touches(requests: &[Request], since: usize, param: i64) -> usize {
    let later = &requests[since.min(requests.len())..];
    param_requests(later, "GET", param) + param_requests(later, "PUT", param)
}

/// Long enough for a deferred cover fade the push would schedule to have read
/// and stepped its cover: its first step comes at once, its last after the
/// 0.5 s cover fade. Proving an ABSENCE is the one wait that is not a poll.
async fn past_a_cover_fade(server: &MockServer) -> Vec<Request> {
    tokio::time::sleep(RULED_COVER_FADE * 2 + FADE_STEP * 5).await;
    received(server).await
}

/// The PP case: the title shown by a clear, renamed in Arena, the mapping
/// refreshed; the next verse must not read or fade it, and neither may the
/// clear after it.
#[tokio::test]
async fn a_renamed_cover_is_never_faded_again_after_a_refresh() {
    let (server, _params) = start_arena(cover_layers(None, None, 0.0)).await;
    let worker = Worker::spawn(&server);
    worker.bible(clear_update()).await;
    wait_for_opacity(&server, COVER_OPACITY, 1.0).await;

    let layers = renamed(cover_layers(None, None, 1.0), COVER, "Názov kázne");
    let since = remount(&server, &worker, layers, &[(COVER_OPACITY, 1.0)]).await;
    worker.bible(verse_update()).await;
    wait_for(&server, "the verse's clip connects", |requests| {
        !connects(&requests[since.min(requests.len())..]).is_empty()
    })
    .await;
    worker.bible(clear_update()).await;
    let requests = past_a_cover_fade(&server).await;

    assert_eq!(
        touches(&requests, since, COVER_OPACITY),
        0,
        "the renamed title is no longer a cover: no read, no fade"
    );
}

/// A deck switch must still keep the title: the old deck's title is not in
/// the new deck's composition at all, so it is remembered and hidden by the
/// verse there (the #848 behaviour the forgetting must not break).
#[tokio::test]
async fn a_title_of_another_deck_is_still_hidden_after_a_deck_switch() {
    let (server, _params) = start_arena(cover_layers(None, None, 0.0)).await;
    let worker = Worker::spawn(&server);
    worker.bible(clear_update()).await;
    wait_for_opacity(&server, COVER_OPACITY, 1.0).await;

    let deck_two = cover_layers_on(DECK_TWO, None, None, 0.0);
    remount(&server, &worker, deck_two, &[(COVER_OPACITY, 1.0)]).await;
    worker.bible(verse_update()).await;
    let requests = wait_for_opacity(&server, COVER_OPACITY, 0.0).await;

    assert_eq!(
        opacities_put(&requests, COVER_OPACITY).last(),
        Some(&0.0),
        "the first deck's title is hidden by the verse on the second deck"
    );
}

/// The same for the #841 memory of the clips a verse connected: a `#bible-a`
/// clip renamed after a verse connected it is not faded by the next clear.
#[tokio::test]
async fn a_renamed_bible_clip_is_not_faded_by_the_next_clear() {
    let (server, _params) = start_arena(deck_layers(0, None)).await;
    let worker = Worker::spawn(&server);
    worker.bible(verse_update()).await;
    wait_for(&server, "the verse's clip connects", |requests| {
        !connects(requests).is_empty()
    })
    .await;
    let bible_a_opacity = A_SIDE_OPACITY[0];

    let layers = renamed(deck_layers(0, None), BIBLE_A, "Pozadie");
    let since = remount(&server, &worker, layers, &[]).await;
    worker.bible(clear_update()).await;
    let requests = past_a_cover_fade(&server).await;

    assert_eq!(
        touches(&requests, since, bible_a_opacity),
        0,
        "the renamed clip is no longer a Bible clip: the clear leaves it alone"
    );
}
