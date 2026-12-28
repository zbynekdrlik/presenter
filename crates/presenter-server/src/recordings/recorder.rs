//! Sends a command the way its sender does and writes down what left the
//! server for each output.

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::time::{Duration, Instant};

use futures_util::stream::{SplitSink, SplitStream};
use futures_util::{SinkExt, StreamExt};
use reqwest::Method;
use serde_json::{json, Value};
use tokio::net::TcpStream;
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{connect_async, MaybeTlsStream, WebSocketStream};

use super::ableset::AbleSet;
use super::church::{self, Church};
use super::fake_resolume;
use super::render::{a_clock, values_of, Names, Step, Values};
use super::service::{free_port, Service};
use super::text;

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// Something that left the server.
pub(super) enum Seen {
    /// A message on `/live/ws`: what the TVs, stream pages and tablets follow.
    Live(Value),
    /// A message to Companion.
    Buttons(Value),
    /// A request to Resolume.
    Wall { lane: String, what: String },
}

/// Messages that belong to no command: the pulse of the connection, and what the
/// listening and the interpreter's page tell whenever the server starts.
const ON_THEIR_OWN: [&str; 4] = [
    "heartbeat",
    "stage_connection",
    "transcription_demand",
    "interpreter_tips",
];
/// Messages that say "something happened", with no state of their own.
const EVENTS: [&str; 6] = [
    "bible_slides_changed",
    "stream_nameplates_changed",
    "stream_config_changed",
    "stream_presets_changed",
    "bible_cleared",
    "ndi_source_deactivated",
];

/// Recording: nothing more came for this long, so the command is done.
const QUIET: Duration = Duration::from_millis(1500);
/// Comparing: the expected lines came; is there anything more?
const EXTRA: Duration = Duration::from_millis(60);
/// How long a slow machine may take for one command.
const SLOWEST: Duration = Duration::from_secs(10);
/// What the stream page loads when it is told that its scenes changed.
const RELOAD: &str = "the stream page loads again";
/// The variables of the module.
const BUTTONS: &str = "buttons";
/// The part of a step that compares with a screen switched on now.
const LATE: &str = "a screen switched on now";

struct Written {
    title: String,
    lines: Vec<String>,
}

pub(super) struct Recorder {
    file: &'static str,
    /// The folder of the database, removed at the end.
    home: tempfile::TempDir,
    service: Service,
    base: String,
    http: reqwest::Client,
    heard: UnboundedSender<Seen>,
    seen: UnboundedReceiver<Seen>,
    buttons: SplitSink<Socket, Message>,
    /// What each screen shows, as it follows the messages.
    shown: BTreeMap<String, Values>,
    /// What the buttons showed before the command. They take the newest state
    /// and may skip one that lasted a moment, so only its end is written.
    buttons_before: Values,
    /// How each screen opened now differs from that, as last written.
    late: BTreeMap<String, Vec<String>>,
    /// The stream page was told to load its scenes again.
    stream_reloads: bool,
    /// The countdown on the wall, written every second.
    wall_clock: String,
    names: Names,
    step: Step,
    expected: Option<Vec<Written>>,
    written: Vec<Written>,
    pub(super) church: Church,
}

impl Recorder {
    /// A server with the test church, a wall, a button box and a TV on it.
    pub(super) async fn start(file: &'static str) -> Self {
        let home = tempfile::tempdir().unwrap();
        let database = home.path().join("church.db");
        church::import_bibles(&database).await;
        let service = Service::start(&database).await;
        let base = format!("http://{}", service.pages);
        let http = text::client();
        let mut names = Names::default();
        let church = church::seed(&http, &base, &mut names).await;
        let (heard, seen) = unbounded_channel();
        let wall = fake_resolume::start(heard.clone()).await;
        church::add_wall(&http, &base, wall).await;
        let buttons = follow(&service, &heard).await;

        let mut recorder = Self {
            file,
            home,
            service,
            heard,
            base,
            http,
            seen,
            buttons,
            shown: BTreeMap::new(),
            buttons_before: Values::new(),
            late: BTreeMap::new(),
            stream_reloads: false,
            wall_clock: String::new(),
            names,
            step: Step::default(),
            expected: read_recording(file),
            written: Vec::new(),
            church,
        };
        recorder.open_screens().await;
        recorder
    }

    /// The screens load what is on now; that is the first entry.
    async fn open_screens(&mut self) {
        for (screen, values) in self.loaded_screens().await {
            self.step.screen_changed(&screen, &Values::new(), &values);
            self.shown.insert(screen, values);
        }
        self.finish_step("the screens are switched on", Vec::new())
            .await;
    }

    pub(super) async fn post(&mut self, title: &str, path: &str, body: Value) -> Value {
        self.request(title, Method::POST, path, body).await
    }

    pub(super) async fn put(&mut self, title: &str, path: &str, body: Value) -> Value {
        self.request(title, Method::PUT, path, body).await
    }

    pub(super) async fn patch(&mut self, title: &str, path: &str, body: Value) -> Value {
        self.request(title, Method::PATCH, path, body).await
    }

    pub(super) async fn delete(&mut self, title: &str, path: &str) -> Value {
        self.request(title, Method::DELETE, path, Value::Null).await
    }

    /// One command over HTTP, as a page sends it. Returns its answer.
    async fn request(&mut self, title: &str, method: Method, path: &str, body: Value) -> Value {
        let command = self.names.replace_in(&format!("{method} {path}"));
        let mut head = vec![format!("> {command}{}", self.body_line(&body))];
        let mut request = self.http.request(method, format!("{}{path}", self.base));
        if !body.is_null() {
            request = request.json(&body);
        }
        let response = request.send().await;
        let response = response.unwrap_or_else(|err| panic!("{title}: {err:?}"));
        let status = response.status();
        let answer = response.text().await.unwrap();
        let refusal = if status.is_success() {
            String::new()
        } else {
            format!(" {}", self.names.replace_in(&answer))
        };
        head.push(format!("< {}{refusal}", status.as_u16()));
        self.finish_step(title, head).await;
        serde_json::from_str(&answer).unwrap_or(Value::Null)
    }

    /// One press of a Companion button.
    pub(super) async fn press(&mut self, title: &str, command: &str, payload: Value) {
        let head = vec![format!("> button {command}{}", self.body_line(&payload))];
        let message = json!({ "type": "command", "command": command, "payload": payload });
        send(&mut self.buttons, &message).await;
        self.finish_step(title, head).await;
    }

    /// AbleSet with these songs, the first one active, and its notes.
    pub(super) async fn connect_ableset(&mut self, songs: &[&str]) -> AbleSet {
        let ableset = AbleSet::start(songs, free_port()).await;
        church::follow_ableset(&self.http, &self.base, &ableset).await;
        ableset.is_read().await;
        let head = vec![format!("> AbleSet plays {}", songs[0])];
        self.finish_step("AbleSet is connected", head).await;
        ableset
    }

    /// AbleSet's active song changes.
    pub(super) async fn plays(&mut self, title: &str, ableset: &AbleSet, song: &str) {
        ableset.play(song).await;
        self.finish_step(title, vec![format!("> AbleSet plays {song}")])
            .await;
    }

    /// AbleSet sends the note of a slide.
    pub(super) async fn note(&mut self, title: &str, ableset: &AbleSet, slide: i32) {
        ableset.note(slide).await;
        self.finish_step(title, vec![format!("> note {slide}")])
            .await;
    }

    /// The service ends and starts again on the same database. The screens
    /// connect to the new one and load what is on.
    pub(super) async fn restart(&mut self) {
        self.service.end().await;
        self.service = Service::start(&self.home.path().join("church.db")).await;
        self.base = format!("http://{}", self.service.pages);
        self.buttons = follow(&self.service, &self.heard).await;
        for (screen, values) in self.loaded_screens().await {
            self.show_values(&screen, values);
        }
        self.finish_step("the server is restarted", Vec::new())
            .await;
    }

    fn body_line(&mut self, body: &Value) -> String {
        if body.is_null() {
            return String::new();
        }
        format!(" {}", self.names.replace_in(&body.to_string()))
    }

    /// Give a thing a command made a name, also on the screens that show it.
    pub(super) fn name(&mut self, id: &Value, name: &str) {
        let Some(before) = self.names.add(id.as_str().unwrap(), name) else {
            return;
        };
        let (before, name) = (format!("<{before}>"), format!("<{name}>"));
        let shown = self
            .shown
            .values_mut()
            .chain([&mut self.buttons_before])
            .flat_map(|values| values.values_mut());
        for value in shown.chain(self.late.values_mut().flatten()) {
            *value = value.replace(&before, &name);
        }
    }

    async fn finish_step(&mut self, title: &str, head: Vec<String>) {
        let number = self.written.len();
        let expected = self
            .expected
            .as_ref()
            .and_then(|all| all.get(number))
            .filter(|step| step.title == title)
            .map(|step| step.lines.clone());
        self.settle(&head, expected.as_deref()).await;
        let mut lines = head;
        lines.extend(std::mem::take(&mut self.step).lines());
        lines.extend(self.load_the_stream_again().await);
        let late = self.compare_with_a_late_screen().await;
        lines.extend(late);
        // After the first difference nothing that follows can be waited for.
        if expected.is_some_and(|expected| expected != lines) {
            self.expected = None;
        }
        if let Some(buttons) = self.shown.get(BUTTONS) {
            self.buttons_before.clone_from(buttons);
        }
        let title = title.to_string();
        self.written.push(Written { title, lines });
    }

    /// Take what arrives until the command is done.
    async fn settle(&mut self, head: &[String], expected: Option<&[String]>) {
        let live: Option<Vec<&String>> = expected.map(|lines| {
            let lines = lines.iter().skip(head.len());
            let arrives = |line: &&String| !line.starts_with(LATE) && !line.starts_with(RELOAD);
            lines.take_while(arrives).collect()
        });
        let started = Instant::now();
        let mut last = started;
        loop {
            let next = tokio::time::timeout(Duration::from_millis(20), self.seen.recv());
            if let Ok(Some(seen)) = next.await {
                let before = self.step.lines();
                self.take(seen);
                // A heartbeat or a ticking clock is no part of the command.
                if self.step.lines() != before {
                    last = Instant::now();
                }
            }
            let quiet = last.elapsed();
            let done = match &live {
                Some(live) => quiet >= EXTRA && self.step.lines().iter().eq(live.iter().copied()),
                None => quiet >= QUIET,
            };
            if done || started.elapsed() >= SLOWEST {
                return;
            }
        }
    }

    fn take(&mut self, seen: Seen) {
        match seen {
            Seen::Wall { lane, what } if lane == "timer" => {
                let what = a_clock(&what);
                if self.wall_clock != what {
                    self.wall_clock.clone_from(&what);
                    self.step.wall(lane, what);
                }
            }
            Seen::Wall { lane, what } => {
                let what = self.names.replace_in(&what);
                self.step.wall(lane, what);
            }
            Seen::Live(message) => self.take_live(message),
            Seen::Buttons(message) => self.take_buttons(message),
        }
    }

    fn take_live(&mut self, mut message: Value) {
        let kind = message["type"].as_str().unwrap().to_string();
        if ON_THEIR_OWN.contains(&kind.as_str()) {
            return;
        }
        message.as_object_mut().unwrap().remove("type");
        if EVENTS.contains(&kind.as_str()) {
            let values = values_of(&message, &mut self.names);
            let detail: Vec<String> = values.iter().map(|(k, v)| format!("{k} {v}")).collect();
            let what = format!("{kind} {}", detail.join(", "));
            self.step.event("message to the screens", what.trim_end());
            self.stream_reloads |= kind == "stream_config_changed";
            if kind == "bible_cleared" {
                self.show("verse", &Value::Null);
                self.show("verse, old form", &Value::Null);
            }
            return;
        }
        let output = message["output"].as_str().map(ToString::to_string);
        match (kind.as_str(), output) {
            ("stage", _) => self.show_tv(&message["snapshot"]),
            ("timers", _) => self.take_timers(&message["overview"]),
            ("bible_slide", _) => self.show("verse", &message["output"]),
            ("bible", _) => self.show("verse, old form", &message["broadcast"]),
            ("stream_state", Some(output)) => self.show(&format!("stream {output}"), &message),
            ("stream_nameplate", Some(output)) => {
                self.show(&format!("stream {output}, nameplate"), &message);
            }
            _ => self.show(&kind.replace('_', " "), &message),
        }
    }

    fn take_buttons(&mut self, message: Value) {
        match message["type"].as_str().unwrap() {
            "variables" => {
                let values = values_of(&message["values"], &mut self.names);
                self.step
                    .screen_ends(BUTTONS, &self.buttons_before, &values);
                self.shown.insert(BUTTONS.to_string(), values);
            }
            "catalog" => self.show("buttons, lists", &message),
            "nameplates" => self.show("buttons, nameplates", &message),
            "welcome" => {}
            kind => {
                let detail = self.names.replace_in(&message.to_string());
                let what = format!("{kind} {detail}");
                self.step.event("message to the button", &what);
            }
        }
    }

    fn show_tv(&mut self, snapshot: &Value) {
        let (screen, values) = tv(snapshot, &mut self.names);
        self.show_values(&screen, values);
    }

    /// Every TV puts them into the picture it has.
    fn take_timers(&mut self, overview: &Value) {
        self.show("timers", overview);
        let timers = values_of(&json!({ "timers": overview }), &mut self.names);
        for (screen, shown) in &mut self.shown {
            if screen.starts_with("TV ") {
                shown.retain(|path, _| !path.starts_with("timers."));
                shown.extend(timers.clone());
            }
        }
    }

    fn show(&mut self, screen: &str, message: &Value) {
        let values = values_of(message, &mut self.names);
        self.show_values(screen, values);
    }

    fn show_values(&mut self, screen: &str, values: Values) {
        let before = self.shown.insert(screen.to_string(), values);
        let before = before.unwrap_or_default();
        self.step
            .screen_changed(screen, &before, &self.shown[screen]);
    }

    /// What each screen loads when it is opened now.
    async fn loaded_screens(&mut self) -> Vec<(String, Values)> {
        let mut out = Vec::new();
        for path in ["/stage/snapshot", "/stage/snapshot?layout=camera-crew"] {
            let snapshot = self.get(path).await;
            out.push(tv(&snapshot, &mut self.names));
        }
        for (screen, path) in [
            ("timers", "/timers/overview"),
            ("verse", "/bible/active-slide"),
            ("verse, old form", "/bible/active"),
        ] {
            let loaded = self.get(path).await;
            out.push((screen.to_string(), values_of(&loaded, &mut self.names)));
        }
        for (screen, message) in self.loaded_stream().await {
            out.push((screen.to_string(), values_of(&message, &mut self.names)));
        }
        out
    }

    /// What a stream page loads, in the form of the messages it follows later.
    async fn loaded_stream(&self) -> [(&'static str, Value); 3] {
        let path = "/stream/api/outputs/stream";
        let mut page = self.get(&format!("{path}/def")).await;
        let scenes = page["scenes"].as_array().unwrap().iter();
        let overlays: Vec<&Value> = scenes
            .filter(|scene| scene["kind"] == "overlay" && scene["isActive"] == true)
            .map(|scene| &scene["id"])
            .collect();
        let state = json!({ "output": "stream", "active_scene_id": page["activeSceneId"],
            "active_overlay_ids": overlays, "config_revision": page["configRevision"] });
        let plate = self.get(&format!("{path}/nameplates/active")).await;
        let plate = json!({ "output": "stream", "active": plate });
        // Which of them are on is in the state.
        for scene in page["scenes"].as_array_mut().unwrap() {
            scene.as_object_mut().unwrap().remove("isActive");
        }
        let scenes = json!({ "scenes": page["scenes"] });
        [
            ("stream stream, scenes", scenes),
            ("stream stream", state),
            ("stream stream, nameplate", plate),
        ]
    }

    async fn get(&self, path: &str) -> Value {
        let response = self.http.get(format!("{}{path}", self.base)).send();
        let response = response.await;
        let response = response.unwrap_or_else(|err| panic!("{path}: {err:?}"));
        response.json().await.unwrap()
    }

    /// The stream page loads its scenes when a message says they changed.
    async fn load_the_stream_again(&mut self) -> Vec<String> {
        if !std::mem::take(&mut self.stream_reloads) {
            return Vec::new();
        }
        let mut difference = Step::default();
        for (screen, message) in self.loaded_stream().await {
            let loaded = values_of(&message, &mut self.names);
            let before = self.shown.insert(screen.to_string(), loaded);
            difference.screen_changed(screen, &before.unwrap_or_default(), &self.shown[screen]);
        }
        let mut lines = difference.lines();
        if !lines.is_empty() {
            lines.insert(0, RELOAD.to_string());
        }
        lines
    }

    /// A screen that followed the messages and one that is opened now must
    /// show the same. A difference is written when it appears, changes or ends.
    async fn compare_with_a_late_screen(&mut self) -> Vec<String> {
        let mut out = Vec::new();
        for (screen, loaded) in self.loaded_screens().await {
            let followed = self.shown.get(&screen).cloned().unwrap_or_default();
            let mut difference = Step::default();
            difference.screen_changed(&screen, &followed, &loaded);
            let lines = difference.lines();
            let before = self.late.insert(screen.clone(), lines.clone());
            if before.unwrap_or_default() == lines {
                continue;
            }
            let mut lines = lines.into_iter();
            match lines.next() {
                Some(screen) => out.push(format!("{LATE} shows something else: {screen}")),
                None => out.push(format!("{LATE} shows the same again: {screen}")),
            }
            out.extend(lines);
        }
        out
    }

    /// Compare with the recording, or write it when asked to.
    pub(super) fn finish(self) {
        text::finish(self.file, &to_text(&self.written));
    }
}

/// A TV and a button box connect to the server. Returns the way to press.
async fn follow(service: &Service, heard: &UnboundedSender<Seen>) -> SplitSink<Socket, Message> {
    let live = connect(service.pages, "/live/ws?surface=stage").await;
    listen(live.split().1, heard.clone(), Seen::Live);
    let (mut buttons, told) = connect(service.buttons, "/companion/ws").await.split();
    let hello = json!({ "type": "hello", "client": "recording" });
    send(&mut buttons, &hello).await;
    listen(told, heard.clone(), Seen::Buttons);
    buttons
}

/// Every message a TV gets from now on.
pub(super) async fn messages_to_a_tv(pages: SocketAddr) -> UnboundedReceiver<Value> {
    let (heard, mut messages) = unbounded_channel();
    let live = connect(pages, "/live/ws?surface=stage").await;
    listen(live.split().1, heard, |message| message);
    // The timers come every second: with the first message it is connected.
    messages.recv().await.unwrap();
    messages
}

async fn connect(address: SocketAddr, path: &str) -> Socket {
    connect_async(format!("ws://{address}{path}"))
        .await
        .unwrap()
        .0
}

async fn send(socket: &mut SplitSink<Socket, Message>, message: &Value) {
    let message = Message::Text(message.to_string().into());
    socket.send(message).await.unwrap();
}

fn listen<T: Send + 'static>(
    mut socket: SplitStream<Socket>,
    heard: UnboundedSender<T>,
    seen: fn(Value) -> T,
) {
    tokio::spawn(async move {
        while let Some(Ok(message)) = socket.next().await {
            if let Message::Text(text) = message {
                let message = serde_json::from_str(text.as_str()).unwrap();
                if heard.send(seen(message)).is_err() {
                    return;
                }
            }
        }
    });
}

/// A TV by the layout it shows. What the layout is called and how it is
/// described never changes, so only its code is kept.
fn tv(snapshot: &Value, names: &mut Names) -> (String, Values) {
    let mut values = values_of(snapshot, names);
    values.retain(|path, _| !path.starts_with("layout."));
    let code = snapshot["layout"]["code"].as_str().unwrap_or("nothing");
    (format!("TV {code}"), values)
}

fn to_text(steps: &[Written]) -> String {
    let steps: Vec<String> = steps
        .iter()
        .map(|step| format!("== {}\n{}\n", step.title, step.lines.join("\n")))
        .collect();
    steps.join("\n")
}

fn read_recording(file: &str) -> Option<Vec<Written>> {
    let text = text::recorded(file)?;
    let steps = text.split("\n\n").map(|step| {
        let mut lines = step.trim_end().lines().map(ToString::to_string);
        Written {
            title: lines.next().unwrap_or_default().replacen("== ", "", 1),
            lines: lines.collect(),
        }
    });
    Some(steps.collect())
}
