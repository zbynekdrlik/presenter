//! What the server answers to the pages and to the programs outside, written
//! down address by address (#1142). `presenter-api` moves the types of these
//! answers; the files say that nobody who reads them notices.

use reqwest::Method;
use serde_json::Value;

use super::church::{self, Church};
use super::render::{an_answer, Names};
use super::service::Service;
use super::text;

mod bible;
mod bibles;
mod listening;
mod sermons;
mod settings;
mod songs;
mod stage;
mod stories;
mod stream;
mod study;

pub(super) struct Answers {
    file: String,
    _home: tempfile::TempDir,
    service: Service,
    http: reqwest::Client,
    names: Names,
    written: Vec<String>,
    church: Church,
}

impl Answers {
    /// A server with the test church.
    async fn start(area: &str) -> Self {
        let home = tempfile::tempdir().unwrap();
        let database = home.path().join("church.db");
        bibles::import(&database).await;
        let service = Service::start(&database).await;
        let http = text::client();
        let mut names = Names::default();
        let church = church::seed(&http, &format!("http://{}", service.pages), &mut names).await;
        Self {
            file: format!("answers/{area}"),
            _home: home,
            service,
            http,
            names,
            written: Vec::new(),
            church,
        }
    }

    async fn get(&mut self, path: &str) -> Value {
        self.ask(Method::GET, path, Value::Null).await
    }

    async fn post(&mut self, path: &str, body: Value) -> Value {
        self.ask(Method::POST, path, body).await
    }

    async fn put(&mut self, path: &str, body: Value) -> Value {
        self.ask(Method::PUT, path, body).await
    }

    async fn patch(&mut self, path: &str, body: Value) -> Value {
        self.ask(Method::PATCH, path, body).await
    }

    async fn delete(&mut self, path: &str) -> Value {
        self.ask(Method::DELETE, path, Value::Null).await
    }

    /// Ask one address and write down the question and the answer.
    async fn ask(&mut self, method: Method, path: &str, body: Value) -> Value {
        let mut question = format!("== {method} {}", self.names.replace_in(path));
        if !body.is_null() {
            let body = an_answer(&body, &mut self.names);
            question = format!("{question}\n{body}");
        }
        let mut request = self.request(method, path);
        if !body.is_null() {
            request = request.json(&body);
        }
        self.write(question, request).await
    }

    /// Send a file the way a form of the page does.
    async fn upload(&mut self, path: &str, field: &str, file: &[u8]) -> Value {
        const EDGE: &str = "the-edge-of-a-part";
        let question = format!(
            "== POST {}\n(a file as {field:?})",
            self.names.replace_in(path)
        );
        let head = format!(
            "--{EDGE}\r\nContent-Disposition: form-data; name=\"{field}\"; filename=\"song.pro\"\r\n\r\n"
        );
        let end = format!("\r\n--{EDGE}--\r\n");
        let form = [head.as_bytes(), file, end.as_bytes()].concat();
        let request = self
            .request(Method::POST, path)
            .header(
                "content-type",
                format!("multipart/form-data; boundary={EDGE}"),
            )
            .body(form);
        self.write(question, request).await
    }

    fn request(&self, method: Method, path: &str) -> reqwest::RequestBuilder {
        let url = format!("http://{}{path}", self.service.pages);
        self.http.request(method, url)
    }

    async fn write(&mut self, question: String, request: reqwest::RequestBuilder) -> Value {
        let response = request.send().await;
        let response = response.unwrap_or_else(|err| panic!("{question}: {err:?}"));
        let status = response.status().as_u16();
        let answer = response.text().await.unwrap();
        let answer: Value = serde_json::from_str(&answer).unwrap_or(Value::String(answer));
        let written = match &answer {
            Value::String(nothing) if nothing.is_empty() => String::new(),
            answer => format!("\n{}", text::of(&an_answer(answer, &mut self.names))),
        };
        self.written
            .push(format!("{question}\n< {status}{written}\n"));
        answer
    }

    fn finish(self) {
        text::finish(&self.file, &self.written.join("\n"));
    }
}

/// A request that nobody recorded could change unnoticed. The sockets
/// (`presenter_api::live`) are what the recordings of the commands listen to.
#[test]
fn every_request_of_the_contract_is_recorded() {
    use presenter_api::bible::{console, prepared, sermons, wall};
    use presenter_api::devices::{ableton, buttons, cameras, displays, walls};
    use presenter_api::library::{libraries, playlists, slides, songs};
    use presenter_api::stream::{files as stream_files, nameplates, outputs, presets, scenes};
    use presenter_api::study::{audio, bookmarks, reading, sheets, stories, talks, words};
    use presenter_api::{assistant, interpreter, listening, pages, picture, stage, timers};

    let files = [
        "study_reading",
        "study_words",
        "study_bookmarks",
        "bible_console",
        "bible_wall",
        "bible_presentations",
        "sermons",
        "libraries",
        "songs",
        "playlists",
        "stage",
        "timers",
        "stream_outputs",
        "stream_scenes",
        "stream_presets",
        "stream_nameplates",
        "stream_files",
        "listening",
        "interpreter",
        "settings_devices",
        "settings_values",
        "ai",
    ];
    let recorded = files.map(|file| text::recorded(&format!("answers/{file}")).unwrap_or_default());
    let asked: Vec<(&str, &str)> = recorded
        .iter()
        .flat_map(|file| file.lines())
        .filter_map(|line| line.strip_prefix("== ")?.split_once(' '))
        .map(|(method, address)| (method, address.split('?').next().unwrap_or(address)))
        .collect();
    let same = |pattern: &str, address: &str| {
        let (mut parts, mut given) = (pattern.split('/'), address.split('/'));
        parts.by_ref().all(|part| {
            let given = given.next();
            given.is_some_and(|given| part.starts_with('{') || part == given)
        }) && given.next().is_none()
    };
    let contract = [
        audio::ALL,
        bookmarks::ALL,
        reading::ALL,
        sheets::ALL,
        stories::ALL,
        talks::ALL,
        words::ALL,
        console::ALL,
        wall::ALL,
        prepared::ALL,
        sermons::ALL,
        libraries::ALL,
        songs::ALL,
        slides::ALL,
        playlists::ALL,
        stage::ALL,
        timers::ALL,
        outputs::ALL,
        scenes::ALL,
        presets::ALL,
        nameplates::ALL,
        stream_files::ALL,
        listening::ALL,
        interpreter::ALL,
        walls::ALL,
        displays::ALL,
        cameras::ALL,
        picture::ALL,
        ableton::ALL,
        buttons::ALL,
        pages::ALL,
        assistant::ALL,
    ];
    let missing: Vec<_> = contract
        .into_iter()
        .flatten()
        .filter(|(method, pattern)| {
            let method = format!("{method:?}").to_uppercase();
            !asked
                .iter()
                .any(|(name, address)| *name == method && same(pattern, address))
        })
        .collect();
    assert_eq!(missing, Vec::<&(presenter_api::Method, &str)>::new());
}
