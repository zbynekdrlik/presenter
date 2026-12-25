//! #1118: Slovak captions of YouTube's own translation, the pure half: what
//! the page says to the embedded player over `postMessage` and what it
//! understands of the answers. The messages are those of YouTube's own
//! `iframe_api` script; asking for a translated track is undocumented
//! (measured 23.12.2026, ticket #1118), so anything not understood means no
//! command: the video plays as it is.

use serde_json::{json, Map, Value};

use super::study_text_size::TextSize;

/// YouTube's privacy-enhanced player; also the only origin listened to.
pub const PLAYER_ORIGIN: &str = "https://www.youtube-nocookie.com";

const SLOVAK: &str = "sk";
/// A phone's shorter side is below this, upright or not.
const PHONE_SIDE_PX: f64 = 600.0;
/// `playerState` of a video that plays.
const PLAYING: i64 = 1;

/// The languages of an automatic track the player does not name. It ignores a
/// language the video does not have, and the last one it has wins: English.
/// `iw` is YouTube's Hebrew.
const SPOKEN: [&str; 19] = [
    "vi", "id", "hi", "ja", "ko", "tr", "hu", "el", "uk", "pl", "ru", "nl", "pt", "it", "es", "fr",
    "ar", "iw", "de",
];
const ENGLISH: [&str; 2] = ["en-US", "en"];

/// The player's address: `page_origin` is where its answers go.
pub fn player_src(video: &str, page_origin: &str) -> String {
    format!(
        "{PLAYER_ORIGIN}/embed/{}?autoplay=1&playsinline=1&rel=0&enablejsapi=1&origin={}",
        urlencoding::encode(video),
        urlencoding::encode(page_origin)
    )
}

fn message(mut body: Value) -> String {
    body["id"] = json!("study-video");
    body["channel"] = json!("widget");
    body.to_string()
}

/// "Talk to me": the player answers with its state from now on.
pub fn listening() -> String {
    message(json!({ "event": "listening" }))
}

fn show_track(track: Value) -> String {
    message(json!({
        "event": "command",
        "func": "setOption",
        "args": ["captions", "track", track]
    }))
}

/// The captions' size (#1130). The player's own (0) follows the picture: 10 px
/// upright on a phone. Its largest step is 3, there 17 px.
pub fn caption_size(size: TextSize) -> String {
    let step = match size {
        TextSize::Small => 1,
        TextSize::Medium => 2,
        TextSize::Large => 3,
    };
    message(json!({
        "event": "command",
        "func": "setOption",
        "args": ["captions", "fontSize", step]
    }))
}

/// The size a video starts with: the reader's own, else by the `window`.
pub fn first_caption_size(stored: Option<&str>, window: (f64, f64)) -> TextSize {
    match stored {
        None if window.0.min(window.1) < PHONE_SIDE_PX => TextSize::Large,
        stored => TextSize::parse(stored),
    }
}

/// `track` translated into Slovak by YouTube.
fn translated(mut track: Map<String, Value>) -> String {
    track.insert(
        "translationLanguage".to_string(),
        json!({ "languageCode": SLOVAK, "languageName": "Slovak" }),
    );
    show_track(Value::Object(track))
}

fn automatic(language: &str) -> Map<String, Value> {
    Map::from_iter([
        ("languageCode".to_string(), json!(language)),
        ("kind".to_string(), json!("asr")),
    ])
}

fn language(track: &Map<String, Value>) -> &str {
    track
        .get("languageCode")
        .and_then(Value::as_str)
        .unwrap_or("")
}

/// The commands that bring Slovak for what the player says of its captions.
fn commands(captions: &Value) -> Vec<String> {
    let listed: Vec<&Map<String, Value>> = captions
        .get("tracklist")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_object)
        .filter(|track| !language(track).is_empty())
        .collect();
    let of = |code: &str| listed.iter().copied().find(|track| language(track) == code);
    let current = captions
        .get("track")
        .and_then(Value::as_object)
        .filter(|track| !language(track).is_empty());
    if current.is_some_and(|track| language(track) == SLOVAK) {
        return Vec::new();
    }
    if let Some(slovak) = of(SLOVAK) {
        return vec![show_track(Value::Object(slovak.clone()))];
    }
    let source = current
        .or_else(|| of("en"))
        .or_else(|| listed.first().copied());
    match source {
        Some(track) => vec![translated(track.clone())],
        // The player lists no automatic track: ask for them one by one.
        None => SPOKEN
            .iter()
            .chain(&ENGLISH)
            .map(|code| translated(automatic(code)))
            .collect(),
    }
}

/// One player's way to Slovak captions: asked for once, when the video plays
/// and the player has told its captions. The reader's own choice in the
/// player afterwards stays.
#[derive(Debug, Default)]
pub struct SlovakCaptions {
    playing: bool,
    captions: Option<Value>,
    asked: bool,
}

impl SlovakCaptions {
    /// The player plays and has told its captions.
    pub fn asked(&self) -> bool {
        self.asked
    }

    /// Take a message of the player; the answer is what to send back.
    pub fn hear(&mut self, message: &str) -> Vec<String> {
        if self.asked {
            return Vec::new();
        }
        let Ok(message) = serde_json::from_str::<Value>(message) else {
            return Vec::new();
        };
        let info = &message["info"];
        match message["event"].as_str() {
            Some("onStateChange") => self.playing = info.as_i64() == Some(PLAYING),
            Some("apiInfoDelivery") if info["captions"].is_object() => {
                self.captions = Some(info["captions"].clone());
            }
            _ => {
                if let Some(state) = info["playerState"].as_i64() {
                    self.playing = state == PLAYING;
                }
            }
        }
        match &self.captions {
            Some(captions) if self.playing => {
                self.asked = true;
                commands(captions)
            }
            _ => Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAYS: &str = r#"{"event":"infoDelivery","info":{"playerState":1,"currentTime":0.1}}"#;

    fn captions(track: Value, tracklist: Value) -> String {
        json!({ "event": "apiInfoDelivery", "info": {
            "namespaces": ["captions"],
            "captions": { "track": track, "tracklist": tracklist }
        }})
        .to_string()
    }

    /// The tracks asked for once a video with these captions plays.
    fn asked_for(track: Value, tracklist: Value) -> Vec<Value> {
        let mut player = SlovakCaptions::default();
        assert!(player.hear(&captions(track, tracklist)).is_empty());
        player
            .hear(PLAYS)
            .iter()
            .map(|sent| {
                let sent: Value = serde_json::from_str(sent).expect("json");
                assert_eq!(sent["event"], "command");
                assert_eq!(sent["func"], "setOption");
                assert_eq!(sent["args"][0], "captions");
                assert_eq!(sent["args"][1], "track");
                sent["args"][2].clone()
            })
            .collect()
    }

    #[test]
    fn the_player_answers_to_this_page() {
        assert_eq!(
            player_src("yURJfvnInAU", "http://dev2.lan:8080"),
            "https://www.youtube-nocookie.com/embed/yURJfvnInAU?autoplay=1&playsinline=1&rel=0\
             &enablejsapi=1&origin=http%3A%2F%2Fdev2.lan%3A8080"
        );
    }

    #[test]
    fn the_players_own_track_is_the_source() {
        // P25SuBuTPDY: an uploaded track, not the automatic one.
        let uploaded = json!({ "languageCode": "en", "kind": "", "vss_id": ".en" });
        let hebrew = json!({ "languageCode": "iw", "kind": "", "vss_id": ".iw" });
        let asked = asked_for(uploaded.clone(), json!([uploaded, hebrew]));
        assert_eq!(asked.len(), 1);
        assert_eq!(asked[0]["vss_id"], ".en");
        assert_eq!(asked[0]["translationLanguage"]["languageCode"], "sk");
        // Listed, but none switched on.
        assert_eq!(asked_for(json!({}), json!([hebrew]))[0]["vss_id"], ".iw");
        let both = asked_for(json!({}), json!([hebrew, uploaded]));
        assert_eq!(both[0]["vss_id"], ".en");
    }

    #[test]
    fn with_no_track_told_the_automatic_ones_are_asked_for_english_last() {
        let asked = asked_for(json!({}), json!([]));
        let codes: Vec<&str> = asked
            .iter()
            .filter_map(|track| track["languageCode"].as_str())
            .collect();
        assert_eq!(codes.last(), Some(&"en"));
        assert!(codes.contains(&"iw") && codes.contains(&"de"));
        assert!(asked
            .iter()
            .all(|track| track["kind"] == "asr"
                && track["translationLanguage"]["languageCode"] == "sk"));
    }

    #[test]
    fn a_slovak_track_is_shown_as_it_is() {
        let slovak = json!({ "languageCode": "sk", "vss_id": ".sk" });
        let english = json!({ "languageCode": "en", "vss_id": ".en" });
        assert!(asked_for(slovak.clone(), json!([slovak])).is_empty());
        let asked = asked_for(english.clone(), json!([english, slovak]));
        assert_eq!(asked, [slovak]);
    }

    #[test]
    fn it_asks_once_and_only_when_the_video_plays() {
        let mut player = SlovakCaptions::default();
        assert!(player.hear(PLAYS).is_empty(), "no captions told yet");
        let paused = r#"{"event":"onStateChange","info":2}"#;
        assert!(player.hear(paused).is_empty());
        let told = captions(json!({ "languageCode": "en" }), json!([]));
        assert!(player.hear(&told).is_empty(), "paused");
        assert_eq!(player.hear(PLAYS).len(), 1);
        assert!(player.hear(&told).is_empty(), "the reader's choice stays");
    }

    /// #1130: the player's own scale is unreadable on a phone.
    #[test]
    fn the_captions_have_the_readers_size() {
        let sent: Value = serde_json::from_str(&caption_size(TextSize::Large)).expect("json");
        assert_eq!(sent["args"], json!(["captions", "fontSize", 3]));
        assert_eq!(first_caption_size(None, (390.0, 844.0)), TextSize::Large);
        assert_eq!(first_caption_size(None, (844.0, 390.0)), TextSize::Large);
        assert_eq!(first_caption_size(None, (1280.0, 800.0)), TextSize::Medium);
        let kept = first_caption_size(Some("small"), (390.0, 844.0));
        assert_eq!(kept, TextSize::Small);
    }

    #[test]
    fn what_it_does_not_understand_brings_no_command() {
        let mut player = SlovakCaptions::default();
        for message in [
            "",
            "[]",
            "3",
            r#"{"event":"apiInfoDelivery","info":null}"#,
            r#"{"event":"apiInfoDelivery","info":{"namespaces":[]}}"#,
            PLAYS,
        ] {
            assert!(player.hear(message).is_empty(), "{message}");
        }
        let told = captions(json!({ "languageCode": "en" }), json!([]));
        assert_eq!(player.hear(&told).len(), 1, "still waiting for the player");
    }
}
