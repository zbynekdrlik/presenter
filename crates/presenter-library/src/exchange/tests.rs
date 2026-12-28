//! What a round does with another hall that behaves badly. Two whole servers
//! exchange their songs in the server's own tests.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock};

use presenter_kit::capture::Capture;
use presenter_kit::Peer;
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Notify;

use super::*;
use crate::fixture::Site;

/// What the other hall does when it is asked for something.
#[derive(Clone)]
enum Answer {
    Json(Value),
    /// It is there and has a problem.
    Fails,
    /// It is gone.
    HangsUp,
    /// As `Json`, once `go` is told; tells `asked` when the question came.
    Waits {
        asked: Arc<Notify>,
        go: Arc<Notify>,
        json: Value,
    },
}

/// The other hall with these answers; everything else it does not have.
/// `heard` = the addresses it was asked for.
struct Other {
    peer: Peer,
    heard: Arc<Mutex<Vec<String>>>,
}

impl Other {
    async fn with(answers: HashMap<String, Answer>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let heard = Arc::new(Mutex::new(Vec::new()));
        let (answers, asked) = (Arc::new(answers), heard.clone());
        tokio::spawn(async move {
            while let Ok((socket, _)) = listener.accept().await {
                tokio::spawn(answer(socket, answers.clone(), asked.clone()));
            }
        });
        let peer = Peer::at(&base).unwrap();
        Self { peer, heard }
    }

    /// It has the songs `0`, `1`, … and answers for each as given.
    async fn having(songs: Vec<Answer>) -> Self {
        let marks = (0..songs.len()).map(|number| mark(&number.to_string()));
        let marks = Answer::Json(marks.collect());
        let version = Answer::Json(json!({ "version": "9.9.9" }));
        let mut answers = HashMap::from([
            ("/sync/manifest".to_string(), marks),
            ("/healthz".to_string(), version),
        ]);
        let songs = songs.into_iter().enumerate();
        answers.extend(songs.map(|(number, song)| (address(number), song)));
        Self::with(answers).await
    }

    fn songs_asked(&self) -> usize {
        let heard = self.heard.lock().unwrap();
        heard
            .iter()
            .filter(|at| at.contains("/presentations/"))
            .count()
    }
}

async fn answer(
    mut socket: TcpStream,
    answers: Arc<HashMap<String, Answer>>,
    heard: Arc<Mutex<Vec<String>>>,
) {
    let mut question = vec![0; 4096];
    let length = socket.read(&mut question).await.unwrap();
    let question = String::from_utf8_lossy(&question[..length]).to_string();
    let at = question.split(' ').nth(1).unwrap_or_default().to_string();
    heard.lock().unwrap().push(at.clone());
    let (status, json) = match answers.get(&at).cloned() {
        Some(Answer::Json(json)) => (200, json),
        Some(Answer::Waits { asked, go, json }) => {
            asked.notify_one();
            go.notified().await;
            (200, json)
        }
        Some(Answer::Fails) => (500, json!({ "message": "no" })),
        Some(Answer::HangsUp) => return,
        None => (404, json!({ "message": "not found" })),
    };
    let json = json.to_string();
    let length = json.len();
    let answer = format!(
        "HTTP/1.1 {status} -\r\nContent-Type: application/json\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n{json}"
    );
    socket.write_all(answer.as_bytes()).await.unwrap();
}

fn address(number: usize) -> String {
    format!("/sync/presentations/{number}")
}

/// Every song there was changed at this moment: later than whatever a test
/// writes here.
static CHANGED: LazyLock<DateTime<Utc>> =
    LazyLock::new(|| Utc::now() + chrono::TimeDelta::hours(1));

fn mark(sync_id: &str) -> Value {
    json!({
        "syncId": sync_id,
        "libraryName": "Songs",
        "name": format!("Song {sync_id}"),
        "updatedAt": *CHANGED,
        "deletedAt": null,
    })
}

fn song(sync_id: &str) -> Answer {
    let mut song = mark(sync_id);
    song["slides"] = json!([]);
    Answer::Json(song)
}

/// It is asked for three songs and not for a whole night's worth of them.
#[tokio::test]
async fn a_hall_that_left_is_not_asked_for_every_song() {
    let site = Site::empty().await;
    let gone = vec![Answer::HangsUp; 8];
    let other = Other::having([vec![song("0")], gone].concat()).await;
    let before = site.songbook.changes.names_version();

    let broken_off = site.songbook.exchange.pull(&other.peer).await.unwrap_err();
    assert_eq!(
        broken_off.to_string(),
        "the other hall stopped answering: 1 stored, 3 failed before that"
    );
    assert_eq!(other.songs_asked(), 4);
    let songs = site.songbook.exchange.songs().await.unwrap();
    assert_eq!(songs.len(), 1, "what came before stays");
    assert!(site.songbook.changes.names_version() > before);
}

/// #1142: AbleSet's next note reads all the songs again when a name is new, and
/// a word corrected in the other hall during the service is none.
#[tokio::test]
async fn a_word_from_the_other_hall_is_no_new_name() {
    let site = Site::empty().await;
    site.song("Song", &["A"]).await;
    let exchange = &site.songbook.exchange;
    let sync_id = exchange.songs().await.unwrap()[0].sync_id.clone();
    let from_there = async |name: &str, later: i64| {
        let mut song = mark(&sync_id);
        song["name"] = json!(name);
        song["updatedAt"] = json!(*CHANGED + chrono::TimeDelta::minutes(later));
        song["slides"] = json!([]);
        let address = format!("/sync/presentations/{sync_id}");
        let other = Other::with(HashMap::from([
            ("/sync/manifest".to_string(), Answer::Json(json!([song]))),
            (address, Answer::Json(song)),
        ]));
        let before = site.songbook.changes.names_version();
        let round = exchange.pull(&other.await.peer).await.unwrap();
        assert_eq!(round.applied, 1);
        site.songbook.changes.names_version() - before
    };

    assert_eq!(from_there("Song", 0).await, 0, "other words");
    assert_eq!(from_there("Another", 1).await, 1, "another name");
}

/// Its turn could not be taken: there was none yet.
#[tokio::test]
async fn a_song_that_is_new_here_is_no_warning() {
    let site = Site::empty().await;
    let other = Other::having(vec![song("0")]).await;
    let log = Capture::install();
    let round = site.songbook.exchange.pull(&other.peer).await.unwrap();
    assert_eq!(round.applied, 1);
    let told = log.events("presenter_library::exchange");
    let levels: Vec<_> = told.iter().map(|line| line.level).collect();
    assert_eq!(levels, [tracing::Level::INFO, tracing::Level::INFO]);
}

/// Whoever answers is there, also when the answer is no good.
#[tokio::test]
async fn songs_that_fail_do_not_stop_the_others() {
    let site = Site::empty().await;
    let no_song = Answer::Json(json!("hmm"));
    let other = Other::having(vec![
        Answer::Fails,
        Answer::Fails,
        Answer::Fails,
        no_song,
        Answer::HangsUp,
        Answer::HangsUp,
        Answer::Fails,
        Answer::HangsUp,
        Answer::HangsUp,
        song("9"),
    ])
    .await;

    let round = site.songbook.exchange.pull(&other.peer).await.unwrap();
    let expected = Pulled {
        pulled: 10,
        applied: 1,
        errors: 9,
    };
    assert_eq!(round, expected);
    assert_eq!(other.songs_asked(), 10);
    let again = site.songbook.exchange.pull(&other.peer).await.unwrap();
    assert_eq!(again.pulled, 9, "what is here is not asked for again");
}

/// #558: the answer may take 15 seconds, and somebody is writing a slide here.
#[tokio::test]
async fn an_edit_does_not_wait_for_the_other_hall() {
    let site = Site::empty().await;
    let ours = site.song("Song", &["A"]).await;
    let (asked, go) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
    let sync_id = site.songbook.exchange.songs().await.unwrap()[0]
        .sync_id
        .clone();
    let mut newer = mark(&sync_id);
    newer["slides"] = json!([]);
    let waits = Answer::Waits {
        asked: asked.clone(),
        go: go.clone(),
        json: newer,
    };
    let other = Other::with(HashMap::from([
        (
            "/sync/manifest".to_string(),
            Answer::Json(json!([mark(&sync_id)])),
        ),
        (format!("/sync/presentations/{sync_id}"), waits),
    ]))
    .await;

    let exchange = site.songbook.exchange.clone();
    let turns = exchange.turns.clone();
    let round = tokio::spawn(async move { exchange.pull(&other.peer).await });
    let question = tokio::time::timeout(Duration::from_secs(20), asked.notified());
    question
        .await
        .expect("the other hall is asked for its newer song");
    assert!(turns.is_free(ours.id));
    go.notify_one();
    let round = round.await.unwrap().unwrap();
    assert_eq!((round.pulled, round.applied), (1, 1));
}

#[tokio::test]
async fn the_status_says_how_the_last_round_went() {
    let site = Site::empty().await;
    let exchange = &site.songbook.exchange;
    let nobody = Peer::at("http://127.0.0.1:1").unwrap();
    exchange.round(&nobody).await;
    let status = exchange.status();
    assert!(status.last_run.is_some() && status.last_success.is_none());
    assert!(status.last_error.is_some() && !status.peer_healthy);

    // Every song failed: such a round once called itself a good one (#558).
    let failing = Other::having(vec![Answer::Fails, Answer::Fails]).await;
    exchange.round(&failing.peer).await;
    let status = exchange.status();
    let error = status.last_error.as_deref();
    assert_eq!(error, Some("2/2 song fetches failed"));
    assert!(status.last_success.is_none());
    assert_eq!(status.last_cycle_errors, 2);

    let good = Other::having(vec![song("0"), Answer::Fails]).await;
    exchange.round(&good.peer).await;
    let status = exchange.status();
    assert_eq!(status.last_error, None);
    assert!(status.last_success.is_some() && status.peer_healthy);
    assert_eq!(status.peer_version.as_deref(), Some("9.9.9"));
    let counts = (status.pulled_last_cycle, status.applied_last_cycle);
    assert_eq!(counts, (2, 1));
}

/// The loop itself: the first round at once, the next ones by the clock.
#[tokio::test]
async fn the_exchange_goes_on_as_long_as_the_server() {
    let site = Site::empty().await;
    let other = Other::having(vec![song("0")]).await;
    let exchange = &site.songbook.exchange;
    assert!(!exchange.status().enabled);
    let runs = |count: usize| async move {
        let ended = tokio::time::Instant::now() + Duration::from_secs(20);
        let mut seen = Vec::new();
        while seen.len() < count {
            assert!(tokio::time::Instant::now() < ended, "rounds {seen:?}");
            if let Some(run) = exchange.status().last_run {
                if !seen.contains(&run) {
                    seen.push(run);
                }
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    exchange.start_every(other.peer.clone(), Duration::from_millis(20));
    runs(3).await;
    let status = exchange.status();
    assert!(status.enabled && status.last_success.is_some());
    assert_eq!(status.peer_url.as_deref(), Some(other.peer.base()));
}
