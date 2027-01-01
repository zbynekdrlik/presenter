//! #1051: the read-aloud service against a fake Soniox (wiremock): what is
//! sent, what is paid, what is cached. Never a real Soniox call.

use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

use serde_json::json;
use wiremock::matchers::{body_string_contains, header, method, path};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

use presenter_api::study::audio::VerseStart;
use presenter_kit::{Account, ApiKey, Peer};

use super::cache::Usage;
use super::config::{ANSWER_WITHIN, PLACE_WITHIN};
use super::mp3::silent_frames;
use super::recordings::{chapter_key, request_parts, spoken_text};
use super::*;

const VOICE: &str = "Adrian";

fn config(dir: &Path, url: &str, account: Option<Account>, cap: u64) -> AloudConfig {
    let mut voices = BTreeMap::new();
    voices.insert(
        "sk".to_string(),
        vec![VOICE.to_string(), "Iris".to_string()],
    );
    AloudConfig {
        account,
        model: "tts-rt-v2".to_string(),
        voices,
        monthly_chars: cap,
        cache_bytes: 1 << 30,
        dir: dir.to_path_buf(),
        api_url: url.to_string(),
        peer: None,
        answer_within: ANSWER_WITHIN,
        place_within: PLACE_WITHIN,
    }
}

fn key_credential() -> Option<Account> {
    Some(Account {
        key: ApiKey("test-key-not-real".to_string()),
        holder: "presenter snv".to_string(),
    })
}

fn chapter(verses: &[(u16, &str)]) -> ChapterSource {
    ChapterSource {
        translation: "slk-seb".to_string(),
        language: "sk".to_string(),
        book_code: "GEN".to_string(),
        chapter: 1,
        verses: verses
            .iter()
            .map(|(verse, text)| VerseText {
                verse: *verse,
                text: (*text).to_string(),
            })
            .collect(),
        silence_after: Duration::ZERO,
    }
}

/// A fake answer: as many silent frames as the text has characters, so each
/// verse has its own known length (24 ms per character).
fn answer(request: &Request) -> ResponseTemplate {
    let body: serde_json::Value = serde_json::from_slice(&request.body).unwrap_or_default();
    let text = body["text"].as_str().unwrap_or_default();
    ResponseTemplate::new(200)
        .insert_header("content-type", "audio/mpeg")
        .set_body_bytes(silent_frames(text.chars().count()))
}

fn month() -> String {
    chrono::Local::now().format("%Y-%m").to_string()
}

fn used(audio: &Recordings) -> u64 {
    let text = std::fs::read_to_string(audio.cache_dir().join("usage.json")).unwrap_or_default();
    serde_json::from_str::<Usage>(&text).map_or(0, |usage| usage.characters)
}

#[tokio::test]
async fn a_chapter_is_read_verse_by_verse_joined_and_paid_once() {
    let soniox = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/tts"))
        .and(header("authorization", "Bearer test-key-not-real"))
        .and(body_string_contains("\"audio_format\":\"mp3\""))
        .and(body_string_contains("\"sample_rate\":24000"))
        .and(body_string_contains("\"language\":\"sk\""))
        .and(body_string_contains("\"model\":\"tts-rt-v2\""))
        .and(body_string_contains("\"voice\":\"Adrian\""))
        .and(body_string_contains(
            "\"client_reference_id\":\"presenter snv study-audio\"",
        ))
        .respond_with(answer)
        .expect(3)
        .mount(&soniox)
        .await;
    let dir = tempfile::tempdir().unwrap();
    let audio = Recordings::shared(config(dir.path(), &soniox.uri(), key_credential(), 1_000));
    let source = chapter(&[(1, "abcde"), (2, "  "), (3, "abcdefghij"), (4, "ab")]);

    let first = audio.chapter(source.clone(), None).await.unwrap();
    assert!(!first.cached);
    assert_eq!(first.timing.voice, VOICE);
    // Verse 2 has no text: it is no request and no entry.
    let verses: Vec<u16> = first.timing.verses.iter().map(|v| v.verse).collect();
    assert_eq!(verses, vec![1, 3, 4]);
    let starts: Vec<f64> = first.timing.verses.iter().map(|v| v.start).collect();
    assert!((starts[1] - 5.0 * 0.024).abs() < 1e-9, "{starts:?}");
    assert!((starts[2] - 15.0 * 0.024).abs() < 1e-9, "{starts:?}");
    assert!((first.timing.duration - 17.0 * 0.024).abs() < 1e-9);
    assert_eq!(first.timing.characters, 17);
    assert_eq!(used(&audio), 17);

    let file = audio.recording(&first.key).await.unwrap().unwrap();
    // The joined frames behind a Xing seek header (#1051 review: VBR-safe seeking).
    assert_eq!(&file[13..17], b"Xing");
    assert_eq!(
        super::mp3::audio_frames(&file).unwrap().bytes,
        silent_frames(17)
    );

    // The second ask (another phone) comes from the cache: no request, no cost.
    let again = audio.chapter(source, None).await.unwrap();
    assert!(again.cached);
    assert_eq!(again.key, first.key);
    assert_eq!(used(&audio), 17);
}

/// #1171: the place of the verses is a recording like a chapter's, with one
/// sentence and a silence after it.
#[tokio::test]
async fn a_place_is_recorded_once_with_its_silence() {
    let soniox = MockServer::start().await;
    Mock::given(method("POST"))
        .and(body_string_contains("\"text\":\"0123456789\""))
        .respond_with(answer)
        .expect(1)
        .mount(&soniox)
        .await;
    let dir = tempfile::tempdir().unwrap();
    let audio = Recordings::shared(config(dir.path(), &soniox.uri(), key_credential(), 1_000));
    let mut source = chapter(&[(36, "0123456789")]);
    source.silence_after = Duration::from_millis(480);
    let place = audio.chapter(source.clone(), None).await.unwrap();
    assert!((place.timing.duration - 30.0 * 0.024).abs() < 1e-9);
    let file = audio.recording(&place.key).await.unwrap().unwrap();
    assert_eq!(
        super::mp3::audio_frames(&file).unwrap().bytes,
        silent_frames(30)
    );
    assert!(audio.chapter(source, None).await.unwrap().cached);
    assert_eq!(used(&audio), 10, "a silence costs nothing");
}

/// #1171: a place is recorded beside a long chapter, and both are counted.
#[tokio::test]
async fn a_place_does_not_wait_for_a_chapter_being_made() {
    let soniox = MockServer::start().await;
    Mock::given(method("POST"))
        .and(body_string_contains("a long chapter"))
        .respond_with(|request: &Request| answer(request).set_delay(Duration::from_millis(1_500)))
        .mount(&soniox)
        .await;
    Mock::given(method("POST"))
        .respond_with(answer)
        .with_priority(10)
        .mount(&soniox)
        .await;
    let dir = tempfile::tempdir().unwrap();
    let audio = Recordings::shared(config(dir.path(), &soniox.uri(), key_credential(), 1_000));
    let long = tokio::spawn({
        let audio = audio.clone();
        async move { audio.chapter(chapter(&[(1, "a long chapter")]), None).await }
    });
    while soniox_calls(&soniox).await == 0 {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let mut place = chapter(&[(1, "0123456789")]);
    place.silence_after = Duration::from_millis(500);
    audio.chapter(place, None).await.unwrap();
    assert!(!long.is_finished(), "the place was there first");
    assert_eq!(used(&audio), 10);
    long.await.unwrap().unwrap();
    assert_eq!(used(&audio), 24);
}

#[tokio::test]
async fn two_phones_at_once_pay_one_synthesis() {
    let soniox = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(answer)
        .expect(2)
        .mount(&soniox)
        .await;
    let dir = tempfile::tempdir().unwrap();
    let audio = Recordings::shared(config(dir.path(), &soniox.uri(), key_credential(), 1_000));
    let source = chapter(&[(1, "abc"), (2, "def")]);
    let (a, b) = tokio::join!(
        audio.chapter(source.clone(), None),
        audio.chapter(source, None)
    );
    let (a, b) = (a.unwrap(), b.unwrap());
    assert_eq!(a.key, b.key);
    assert!(a.cached != b.cached);
    assert_eq!(used(&audio), 6);
}

#[tokio::test]
async fn the_monthly_cap_refuses_before_any_request() {
    let soniox = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(answer)
        .expect(0)
        .mount(&soniox)
        .await;
    let dir = tempfile::tempdir().unwrap();
    let audio = Recordings::shared(config(dir.path(), &soniox.uri(), key_credential(), 20));
    std::fs::write(
        dir.path().join("usage.json"),
        json!({"month": month(), "characters": 15}).to_string(),
    )
    .unwrap();
    let refused = audio
        .chapter(chapter(&[(1, "abcdef")]), None)
        .await
        .unwrap_err();
    assert_eq!(refused.why, Why::Spent);
    let words = "Mesačný limit čítania nahlas je vyčerpaný (15 z 20 znakov)";
    assert!(refused.words.starts_with(words), "{refused}");
}

#[tokio::test]
async fn the_count_of_last_month_does_not_hold_this_month_back() {
    let soniox = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(answer)
        .mount(&soniox)
        .await;
    let dir = tempfile::tempdir().unwrap();
    let audio = Recordings::shared(config(dir.path(), &soniox.uri(), key_credential(), 20));
    std::fs::write(
        dir.path().join("usage.json"),
        json!({"month": "2000-01", "characters": 15}).to_string(),
    )
    .unwrap();
    let source = chapter(&[(1, "abcdef")]);
    audio.chapter(source, None).await.unwrap();
    assert_eq!(used(&audio), 6);
}

#[tokio::test]
async fn a_failed_verse_fails_the_chapter_but_what_soniox_billed_is_counted() {
    let soniox = MockServer::start().await;
    Mock::given(method("POST"))
        .and(body_string_contains("broken"))
        .respond_with(ResponseTemplate::new(402).set_body_json(json!({
            "error_code": 402, "error_type": "payment_required",
            "error_message": "Organization balance exhausted.", "request_id": "r1"
        })))
        .mount(&soniox)
        .await;
    Mock::given(method("POST"))
        .respond_with(answer)
        .mount(&soniox)
        .await;
    let dir = tempfile::tempdir().unwrap();
    let audio = Recordings::shared(config(dir.path(), &soniox.uri(), key_credential(), 1_000));
    let failed = audio
        .chapter(chapter(&[(1, "abcd"), (2, "broken"), (3, "xy")]), None)
        .await
        .unwrap_err();
    assert_eq!(failed.why, Why::Provider);
    let message = &failed.words;
    assert!(message.contains("HTTP 402"), "{message}");
    assert!(
        message.contains("Organization balance exhausted. (payment_required)"),
        "{message}"
    );
    assert!(!message.contains("test-key-not-real"));
    assert_eq!(used(&audio), 6, "verses 1 and 3 were billed");
    let stored: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .filter_map(Result::ok)
        .filter(|e| e.file_name().to_string_lossy().ends_with(".mp3"))
        .collect();
    assert!(stored.is_empty(), "nothing cached from a failed chapter");

    // Asked again once Soniox answers: only the missing verse is paid.
    soniox.reset().await;
    Mock::given(method("POST"))
        .respond_with(answer)
        .mount(&soniox)
        .await;
    let done = audio
        .chapter(chapter(&[(1, "abcd"), (2, "broken"), (3, "xy")]), None)
        .await
        .unwrap();
    assert_eq!(done.timing.verses.len(), 3);
    assert_eq!(
        soniox_calls(&soniox).await,
        1,
        "verses 1 and 3 came from their stored parts"
    );
    assert_eq!(used(&audio), 12);
    let parts = std::fs::read_dir(dir.path().join("verses"))
        .unwrap()
        .count();
    assert_eq!(parts, 0, "the parts go once the chapter is stored");
}

#[tokio::test]
async fn voices_off_and_unknown_are_refused_without_a_request() {
    let dir = tempfile::tempdir().unwrap();
    let off = Recordings::shared(config(dir.path(), "http://127.0.0.1:9", None, 1_000));
    assert_eq!(
        off.chapter(chapter(&[(1, "a")]), None).await.unwrap_err(),
        Refusal::new(Why::Off, "Čítanie nahlas nie je nastavené")
    );
    let status = off.offer();
    assert!(!status.enabled);
    assert_eq!(
        status.reason.as_deref(),
        Some("Čítanie nahlas nie je nastavené")
    );
    assert!(status.voices.is_empty());

    let on = Recordings::shared(config(
        dir.path(),
        "http://127.0.0.1:9",
        key_credential(),
        1_000,
    ));
    assert_eq!(
        on.chapter(chapter(&[(1, "a")]), Some("Puck"))
            .await
            .unwrap_err(),
        Refusal::unfit("Tento hlas tu nie je")
    );
    let mut english = chapter(&[(1, "a")]);
    english.language = "de".to_string();
    assert_eq!(
        on.chapter(english, None).await.unwrap_err(),
        Refusal::unfit(NO_VOICE)
    );
    assert_eq!(
        on.chapter(chapter(&[(1, " ")]), None).await.unwrap_err(),
        Refusal::unfit("Kapitola nemá text na čítanie")
    );
    assert!(on.offer().enabled);
}

#[tokio::test]
async fn another_voice_or_text_is_another_recording() {
    let source = chapter(&[(1, "abc")]);
    let verses = source.verses.clone();
    let base = chapter_key(&source, "tts-rt-v2", VOICE, &verses);
    assert_eq!(base.len(), 64);
    assert_ne!(base, chapter_key(&source, "tts-rt-v2", "Iris", &verses));
    let changed = chapter(&[(1, "abd")]);
    assert_ne!(
        base,
        chapter_key(&changed, "tts-rt-v2", VOICE, &changed.verses)
    );
    assert_ne!(base, chapter_key(&source, "tts-rt-v3", VOICE, &verses));
    assert_eq!(base, chapter_key(&source, "tts-rt-v2", VOICE, &verses));
}

// #1213: on 10.12.2026 `spoken_text` changed, so each stored chapter with a
// verse that ends open got another name and was paid again. The keys below are
// of paid recordings: a change that fails here belongs after the key, in
// `read_verse`, where only what is recorded anew hears it.
#[test]
fn the_name_of_a_paid_recording_never_changes() {
    let key = |source: &ChapterSource| chapter_key(source, "tts-rt-v2", VOICE, &source.verses);
    assert_eq!(
        key(&chapter(&[(1, "abc.")])),
        "f576ce3e947667d759dec5823fff4b827feb3179f7f21505d264f5277738c283"
    );
    assert_eq!(
        key(&chapter(&[
            (1, "kde bolo napísané:"),
            (2, "„Poďte,“"),
            (3, "Poďte!")
        ])),
        "03549c5c868027da3d99fb1fb41e1733e59aaaef246ca01df500726d37a6dc87"
    );
    let mut place = chapter(&[(1, "Genezis, kapitola 1.")]);
    place.silence_after = Duration::from_millis(500);
    assert_eq!(
        key(&place),
        "4ae0caaba3a609e6acc84d1b10c6849e6a05beef46a1b83fac82d2b794deefa4"
    );
}

/// A Soniox that reads anything.
async fn soniox() -> MockServer {
    let soniox = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(answer)
        .mount(&soniox)
        .await;
    soniox
}

/// The same hall after the owner chose `voices` and Soniox has a new model.
fn changed(mut config: AloudConfig, voices: &[&str], model: &str) -> Arc<Recordings> {
    let voices = voices.iter().map(ToString::to_string).collect();
    config.voices.insert("sk".to_string(), voices);
    config.model = model.to_string();
    Recordings::shared(config)
}

// #1213: another default voice or the provider's next model would have paid for
// every stored chapter again.
#[tokio::test]
async fn a_stored_chapter_is_played_whatever_voice_and_model_made_it() {
    let soniox = soniox().await;
    let dir = tempfile::tempdir().unwrap();
    let here = || config(dir.path(), &soniox.uri(), key_credential(), 1_000);
    let source = chapter(&[(1, "abc")]);
    let first = Recordings::shared(here());
    let first = first.chapter(source.clone(), None).await.unwrap();
    assert_eq!(soniox_calls(&soniox).await, 1);

    let later = changed(here(), &["Iris", VOICE], "tts-rt-v3");
    for asked in [None, Some(VOICE)] {
        let played = later.chapter(source.clone(), asked).await.unwrap();
        assert!(played.cached);
        assert_eq!(
            (played.key, played.timing),
            (first.key.clone(), first.timing.clone())
        );
    }
    assert_eq!(soniox_calls(&soniox).await, 1, "nothing paid again");

    // A voice somebody chose is that voice, and then it is the nearest one.
    let chosen = later.chapter(source.clone(), Some("Iris")).await.unwrap();
    assert!(!chosen.cached);
    let played = later.chapter(source, None).await.unwrap();
    assert_eq!(played.timing.voice, "Iris");
    // Another text is another chapter.
    let other = later.chapter(chapter(&[(1, "abd")]), None).await.unwrap();
    assert!(!other.cached);
    assert_eq!(other.timing.voice, "Iris");
}

/// The recordings made before the files named the model.
#[tokio::test]
async fn a_recording_that_does_not_say_its_model_is_of_the_first_one() {
    let soniox = soniox().await;
    let dir = tempfile::tempdir().unwrap();
    let here = || config(dir.path(), &soniox.uri(), key_credential(), 1_000);
    let source = chapter(&[(1, "abc")]);
    let first = Recordings::shared(here());
    let first = first.chapter(source.clone(), None).await.unwrap();
    let file = dir.path().join(format!("{}.json", first.key));
    let mut stored: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    let model = stored.as_object_mut().unwrap().remove("model");
    assert_eq!(model, Some(json!("tts-rt-v2")));
    std::fs::write(&file, stored.to_string()).unwrap();

    let later = changed(here(), &[VOICE], "tts-rt-v3");
    let played = later.chapter(source, None).await.unwrap();
    assert_eq!((played.cached, played.key), (true, first.key));
}

#[test]
fn a_long_verse_is_split_at_spaces() {
    assert_eq!(request_parts("a  bb ccc", 4), vec!["a bb", "ccc"]);
    assert_eq!(request_parts("one", 100), vec!["one"]);
    assert!(request_parts("   ", 10).is_empty());
}

#[tokio::test]
async fn a_rate_limit_is_asked_again() {
    let soniox = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(
            ResponseTemplate::new(429)
                .insert_header("retry-after", "0")
                .set_body_json(
                    json!({"error_type": "rate_limit", "error_message": "Too many requests."}),
                ),
        )
        .up_to_n_times(1)
        .with_priority(1)
        .mount(&soniox)
        .await;
    Mock::given(method("POST"))
        .respond_with(answer)
        .with_priority(2)
        .mount(&soniox)
        .await;
    let dir = tempfile::tempdir().unwrap();
    let audio = Recordings::shared(config(dir.path(), &soniox.uri(), key_credential(), 1_000));
    let done = audio.chapter(chapter(&[(1, "abc")]), None).await.unwrap();
    assert_eq!(done.timing.verses.len(), 1);
    assert_eq!(soniox.received_requests().await.unwrap().len(), 2);
}

async fn holds(peer: &MockServer, key: &str, timing: &cache::ChapterTiming, bytes: &[u8]) {
    for (at, answer) in [
        (
            format!("timing/{key}"),
            ResponseTemplate::new(200).set_body_json(timing),
        ),
        (
            format!("file/{key}.mp3"),
            ResponseTemplate::new(200).set_body_bytes(bytes),
        ),
    ] {
        Mock::given(method("GET"))
            .and(path(format!("/bible/study/audio/{at}")))
            .respond_with(answer)
            .mount(peer)
            .await;
    }
}

/// What a peer with recordings of these voices answers for `voices`.
async fn peer_of(voices: &[&str]) -> MockServer {
    let peer = MockServer::start().await;
    let speaker = |voice: &&str| json!({ "voice": voice, "model": "tts-rt-v2" });
    let voices: Vec<_> = voices.iter().map(speaker).collect();
    Mock::given(method("GET"))
        .and(path("/bible/study/audio/voices"))
        .respond_with(ResponseTemplate::new(200).set_body_json(voices))
        .mount(&peer)
        .await;
    peer
}

/// A fake sync peer holding `held` (or nothing): what `voices`, `timing/<key>`
/// and `file/<key>.mp3` answer.
async fn peer_with(held: Option<(String, cache::ChapterTiming, Vec<u8>)>) -> MockServer {
    let voice = held.as_ref().map(|(_, timing, _)| timing.voice.as_str());
    let peer = peer_of(voice.as_slice()).await;
    if let Some((key, timing, bytes)) = held {
        holds(&peer, &key, &timing, &bytes).await;
    }
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(404))
        .with_priority(10)
        .mount(&peer)
        .await;
    peer
}

async fn soniox_calls(server: &MockServer) -> usize {
    server.received_requests().await.unwrap().len()
}

#[tokio::test]
async fn a_chapter_the_peer_holds_is_copied_and_never_paid() {
    // The peer synthesised it once (same text, same key).
    let other = tempfile::tempdir().unwrap();
    let soniox_there = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(answer)
        .mount(&soniox_there)
        .await;
    let source = chapter(&[(1, "abcde"), (2, "fgh")]);
    let there = Recordings::shared(config(
        other.path(),
        &soniox_there.uri(),
        key_credential(),
        1_000,
    ));
    let made = there.chapter(source.clone(), None).await.unwrap();
    let bytes = there.recording(&made.key).await.unwrap().unwrap();
    let peer = peer_with(Some((made.key.clone(), made.timing.clone(), bytes.clone()))).await;

    let soniox = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(answer)
        .mount(&soniox)
        .await;
    let dir = tempfile::tempdir().unwrap();
    let mut here_config = config(dir.path(), &soniox.uri(), key_credential(), 1_000);
    here_config.peer = Peer::at(&peer.uri());
    let here = Recordings::shared(here_config);
    let copied = here.chapter(source.clone(), None).await.unwrap();
    assert_eq!(copied.key, made.key, "both sites name the chapter alike");
    assert_eq!(copied.timing, made.timing);
    assert_eq!(soniox_calls(&soniox).await, 0, "a peer hit pays nothing");
    assert_eq!(used(&here), 0);
    assert_eq!(here.recording(&made.key).await.unwrap().unwrap(), bytes);
    // Played again: from this site's own cache, neither asked.
    let peer_asks = peer.received_requests().await.unwrap().len();
    assert!(here.chapter(source, None).await.unwrap().cached);
    assert_eq!(soniox_calls(&soniox).await, 0);
    assert_eq!(peer.received_requests().await.unwrap().len(), peer_asks);
}

// #1213: also by a hall that never had anything in the old voice.
#[tokio::test]
async fn the_peers_recording_in_the_old_voice_is_copied_before_anything_is_paid() {
    let soniox = soniox().await;
    let there = tempfile::tempdir().unwrap();
    let theirs = config(there.path(), &soniox.uri(), key_credential(), 1_000);
    let theirs = Recordings::shared(theirs);
    let source = chapter(&[(1, "abcde")]);
    let made = theirs.chapter(source.clone(), None).await.unwrap();
    let bytes = theirs.recording(&made.key).await.unwrap().unwrap();
    let peer = peer_with(Some((made.key.clone(), made.timing, bytes))).await;

    let dir = tempfile::tempdir().unwrap();
    let mut here = config(dir.path(), &soniox.uri(), key_credential(), 1_000);
    here.peer = Peer::at(&peer.uri());
    let here = changed(here, &["Iris", VOICE], "tts-rt-v3");
    let copied = here.chapter(source.clone(), None).await.unwrap();
    assert_eq!((copied.cached, copied.key), (true, made.key));
    assert_eq!(soniox_calls(&soniox).await, 1, "only theirs was paid");
    // A chosen voice is that one: nobody has it.
    let chosen = here.chapter(source, Some("Iris")).await.unwrap();
    assert_eq!(
        (chosen.cached, chosen.timing.voice.as_str()),
        (false, "Iris")
    );
}

// Until the other hall has this version too.
#[tokio::test]
async fn a_peer_that_cannot_name_its_voices_is_asked_for_the_wanted_one() {
    let source = chapter(&[(1, "abc")]);
    let key = chapter_key(&source, "tts-rt-v2", VOICE, &source.verses);
    let older = MockServer::start().await;
    assert_eq!(asks_before_paying(&older).await, 1 + 1);
    let asked = older.received_requests().await.unwrap();
    assert!(asked[0].url.path().ends_with(&key));
}

/// The peer's chapter "abc" by `voice`.
fn theirs(voice: &str) -> (String, cache::ChapterTiming) {
    let source = chapter(&[(1, "abc")]);
    let timing = cache::ChapterTiming {
        voice: voice.to_string(),
        model: "tts-rt-v2".to_string(),
        duration: 0.072,
        characters: 3,
        verses: vec![VerseStart {
            verse: 1,
            start: 0.0,
        }],
    };
    let key = chapter_key(&source, "tts-rt-v2", voice, &source.verses);
    (key, timing)
}

/// "abc" asked for here with this peer: whether the peer's recording was played.
async fn is_copied(peer: &MockServer) -> bool {
    let soniox = soniox().await;
    let dir = tempfile::tempdir().unwrap();
    let mut here = config(dir.path(), &soniox.uri(), key_credential(), 1_000);
    here.peer = Peer::at(&peer.uri());
    let here = Recordings::shared(here);
    let made = here.chapter(chapter(&[(1, "abc")]), None).await.unwrap();
    assert_eq!(made.cached, soniox_calls(&soniox).await == 0);
    made.cached
}

#[tokio::test]
async fn the_wanted_recording_is_copied_though_the_peer_cannot_name_its_voices() {
    let peer = MockServer::start().await;
    let (key, timing) = theirs(VOICE);
    holds(&peer, &key, &timing, &silent_frames(3)).await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(500))
        .with_priority(10)
        .mount(&peer)
        .await;
    assert!(is_copied(&peer).await);
}

#[tokio::test]
async fn a_broken_copy_in_one_voice_does_not_hide_a_good_one_in_another() {
    let peer = peer_of(&["Iris", "Nina", VOICE]).await;
    for (voice, bytes) in [(VOICE, b"{}".to_vec()), ("Nina", silent_frames(3))] {
        let (key, timing) = theirs(voice);
        holds(&peer, &key, &timing, &bytes).await;
    }
    // Of this one the file is gone.
    let (key, timing) = theirs("Iris");
    Mock::given(method("GET"))
        .and(path(format!("/bible/study/audio/timing/{key}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(timing))
        .mount(&peer)
        .await;
    assert!(is_copied(&peer).await);
}

// The verses wait 4 s for their place, and a sentence costs next to nothing.
#[tokio::test]
async fn a_place_does_not_wait_long_for_a_silent_peer() {
    let peer = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(404).set_delay(Duration::from_secs(10)))
        .mount(&peer)
        .await;
    let soniox = soniox().await;
    let dir = tempfile::tempdir().unwrap();
    let mut here = config(dir.path(), &soniox.uri(), key_credential(), 1_000);
    here.peer = Peer::at(&peer.uri());
    let mut place = chapter(&[(1, "a place")]);
    place.silence_after = Duration::from_millis(500);
    let started = std::time::Instant::now();
    let here = Recordings::shared(here);
    here.chapter(place, None).await.unwrap();
    assert!(started.elapsed() < PLACE_WITHIN / 2);
}

/// How often this peer was asked before a chapter was paid here.
async fn asks_before_paying(peer: &MockServer) -> usize {
    let soniox = soniox().await;
    let dir = tempfile::tempdir().unwrap();
    let mut here = config(dir.path(), &soniox.uri(), key_credential(), 1_000);
    here.peer = Peer::at(&peer.uri());
    let here = Recordings::shared(here);
    let made = here.chapter(chapter(&[(1, "abc")]), None).await.unwrap();
    assert!(!made.cached);
    soniox_calls(peer).await
}

// However many voices it has: the chapter waits for a peer that fails, or that
// needs 1.5 s for each answer, no longer than for a dead one (4 s).
#[tokio::test]
async fn a_failing_or_slow_peer_holds_a_chapter_up_only_once() {
    let voices = ["A", "B", "C", "D", "E"];
    let failing = peer_of(&voices).await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(500))
        .with_priority(10)
        .mount(&failing)
        .await;
    let slow = peer_of(&voices).await;
    let nothing = ResponseTemplate::new(404).set_delay(Duration::from_millis(1_500));
    Mock::given(method("GET"))
        .respond_with(nothing)
        .with_priority(10)
        .mount(&slow)
        .await;
    let (failing, slow) = tokio::join!(asks_before_paying(&failing), asks_before_paying(&slow));
    assert_eq!((failing, slow), (1, 1 + 3));
}

// Somebody chose Adrian, and the chapter was being made when somebody else asked
// for it in no voice.
#[tokio::test]
async fn a_chapter_made_in_another_voice_meanwhile_is_not_paid_again() {
    let soniox = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(|request: &Request| answer(request).set_delay(Duration::from_millis(500)))
        .mount(&soniox)
        .await;
    let dir = tempfile::tempdir().unwrap();
    let here = config(dir.path(), &soniox.uri(), key_credential(), 1_000);
    let here = changed(here, &["Iris", VOICE], "tts-rt-v2");
    let source = chapter(&[(1, "abc")]);
    let chosen = tokio::spawn({
        let (here, source) = (here.clone(), source.clone());
        async move { here.chapter(source, Some(VOICE)).await }
    });
    while soniox_calls(&soniox).await == 0 {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let any = here.chapter(source, None).await.unwrap();
    assert_eq!((any.cached, any.timing.voice.as_str()), (true, VOICE));
    assert_eq!(chosen.await.unwrap().unwrap().key, any.key);
    assert_eq!(soniox_calls(&soniox).await, 1);
}

#[tokio::test]
async fn a_chapter_the_peer_lacks_is_synthesised_once() {
    let peer = peer_with(None).await;
    let soniox = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(answer)
        .mount(&soniox)
        .await;
    let dir = tempfile::tempdir().unwrap();
    let mut with_peer = config(dir.path(), &soniox.uri(), key_credential(), 1_000);
    with_peer.peer = Peer::at(&peer.uri());
    let audio = Recordings::shared(with_peer);
    let source = chapter(&[(1, "abc"), (2, "def")]);
    assert!(!audio.chapter(source.clone(), None).await.unwrap().cached);
    assert_eq!(
        soniox_calls(&soniox).await,
        2,
        "one synthesis, a request per verse"
    );
    assert!(audio.chapter(source, None).await.unwrap().cached);
    assert_eq!(
        soniox_calls(&soniox).await,
        2,
        "the second play pays nothing"
    );
}

#[tokio::test]
async fn an_unreachable_or_broken_peer_falls_back_to_synthesis() {
    let soniox = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(answer)
        .mount(&soniox)
        .await;
    let dir = tempfile::tempdir().unwrap();
    let mut dead = config(dir.path(), &soniox.uri(), key_credential(), 1_000);
    dead.peer = Peer::at("http://127.0.0.1:9");
    let audio = Recordings::shared(dead);
    audio.chapter(chapter(&[(1, "abc")]), None).await.unwrap();
    assert_eq!(soniox_calls(&soniox).await, 1);

    // A peer whose file does not last what its timing says is not trusted.
    let source = chapter(&[(1, "xyz")]);
    let key = chapter_key(&source, "tts-rt-v2", VOICE, &source.verses);
    let lying = cache::ChapterTiming {
        voice: VOICE.to_string(),
        model: "tts-rt-v2".to_string(),
        duration: 9.0,
        characters: 3,
        verses: vec![VerseStart {
            verse: 1,
            start: 0.0,
        }],
    };
    let peer = peer_with(Some((key, lying, silent_frames(3)))).await;
    let other = tempfile::tempdir().unwrap();
    let mut broken = config(other.path(), &soniox.uri(), key_credential(), 1_000);
    broken.peer = Peer::at(&peer.uri());
    let audio = Recordings::shared(broken);
    let made = audio.chapter(source, None).await.unwrap();
    assert!((made.timing.duration - 3.0 * 0.024).abs() < 1e-9);
    assert_eq!(soniox_calls(&soniox).await, 2);
}

#[tokio::test]
async fn a_request_dropped_half_way_still_counts_and_stores_what_was_paid() {
    let soniox = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(move |request: &Request| {
            answer(request).set_delay(std::time::Duration::from_millis(300))
        })
        .mount(&soniox)
        .await;
    let dir = tempfile::tempdir().unwrap();
    let audio = Recordings::shared(config(dir.path(), &soniox.uri(), key_credential(), 1_000));
    let source = chapter(&[
        (1, "ab"),
        (2, "cd"),
        (3, "ef"),
        (4, "gh"),
        (5, "ij"),
        (6, "kl"),
    ]);
    // The phone locks: the request goes away while Soniox is still answering.
    let dropped = tokio::time::timeout(
        std::time::Duration::from_millis(100),
        audio.chapter(source.clone(), None),
    )
    .await;
    assert!(dropped.is_err(), "the request was dropped half way");
    // The synthesis goes on by itself: counted and stored.
    let mut tries = 0;
    while used(&audio) == 0 && tries < 100 {
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        tries += 1;
    }
    assert_eq!(used(&audio), 12);
    let again = audio.chapter(source, None).await.unwrap();
    assert!(again.cached);
    assert_eq!(soniox_calls(&soniox).await, 6, "paid once");
}

/// #1067 owner 10.12.2026: Luke 4:17 (MIL) ends "…kde bolo napísané:" and the
/// voice went on with ~1 s of invented speech after the colon. A verse that
/// ends open (`:` `;` `,` a dash) is spoken as a finished sentence; the text
/// on screen is untouched.
#[tokio::test]
async fn a_verse_ending_open_is_spoken_as_a_finished_sentence() {
    let soniox = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(answer)
        .mount(&soniox)
        .await;
    let dir = tempfile::tempdir().unwrap();
    let audio = Recordings::shared(config(dir.path(), &soniox.uri(), key_credential(), 1_000));
    let source = chapter(&[
        (1, "kde bolo napísané:"),
        (2, "Duch Pána je na mne;"),
        (3, "a povedal,"),
        (4, "Poďte, už je všetko pripravené."),
        (5, "Poďte, lebo je už všetko hotové!"),
        (6, "„Poďte,“"),
    ]);
    audio.chapter(source.clone(), None).await.unwrap();
    // Verses may be asked concurrently: compare the set, not the order.
    let mut sent: Vec<String> = soniox
        .received_requests()
        .await
        .unwrap()
        .iter()
        .map(|r| {
            let body: serde_json::Value = serde_json::from_slice(&r.body).unwrap_or_default();
            body["text"].as_str().unwrap_or_default().to_string()
        })
        .collect();
    sent.sort();
    let mut want = vec![
        "kde bolo napísané.",
        "Duch Pána je na mne.",
        "a povedal.",
        "Poďte, už je všetko pripravené.",
        "Poďte, lebo je už všetko hotové!",
        "„Poďte.“",
    ];
    want.sort();
    assert_eq!(sent, want);
    assert_eq!(
        spoken_text("Poďte, už je všetko pripravené."),
        "Poďte, už je všetko pripravené."
    );
}
