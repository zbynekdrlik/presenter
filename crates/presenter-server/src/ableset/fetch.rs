//! The HTTP side of reading AbleSet's setlist (#1095).
//!
//! The setlist is 1.6 MB and names the active song at its very end, so it is
//! downloaded only when it changed: every request carries the `ETag` of the
//! last one (`If-None-Match`), and AbleSet answers `304` without a body when
//! nothing changed. That confirms the song in one round trip.
//!
//! The limits tell a host that does not answer from a slow network: at SNV the
//! body alone needs up to 2.5 s because packets get lost on the way.

use std::sync::Arc;
use std::time::Duration;

use reqwest::header::{HeaderValue, ETAG, IF_NONE_MATCH};
use reqwest::{Client, Response, StatusCode};
use serde::Deserialize;

const SETLIST_ENDPOINT: &str = "/api/setlist";

/// The longest wait for the headers, and for the next bytes of a body.
const IDLE_LIMIT: Duration = Duration::from_secs(2);

/// The longest a whole read may take, however steadily its body arrives.
const READ_LIMIT: Duration = Duration::from_secs(10);

#[derive(Debug, Deserialize)]
pub(super) struct SetlistResponse {
    #[serde(rename = "activeSongId")]
    pub(super) active_song_id: Option<String>,
    #[serde(default)]
    pub(super) songs: Vec<SetlistSong>,
}

#[derive(Debug, Deserialize)]
pub(super) struct SetlistSong {
    #[serde(default)]
    pub(super) id: Option<String>,
    #[serde(default)]
    pub(super) meta: Option<SetlistSongMeta>,
    #[serde(rename = "internalMeta")]
    #[serde(default)]
    pub(super) internal_meta: Option<SetlistSongInternalMeta>,
    #[serde(default)]
    pub(super) cue: Option<SetlistCue>,
}

#[derive(Debug, Deserialize)]
pub(super) struct SetlistSongMeta {
    #[serde(default)]
    pub(super) name: Option<String>,
    #[serde(default)]
    pub(super) raw: Option<String>,
}

#[derive(Debug, Deserialize)]
pub(super) struct SetlistSongInternalMeta {
    #[serde(default)]
    pub(super) order: Option<u32>,
    #[serde(default)]
    pub(super) skipped: bool,
}

#[derive(Debug, Deserialize)]
pub(super) struct SetlistCue {
    #[serde(default)]
    pub(super) name: Option<String>,
}

/// Why a read failed. Only a host that does not answer is worth a back-off.
#[derive(Debug, thiserror::Error)]
pub(super) enum ReadError {
    /// No connection, or no headers within [`IDLE_LIMIT`].
    #[error("AbleSet does not answer at {url}")]
    NoAnswer {
        url: String,
        #[source]
        source: reqwest::Error,
    },
    /// It answered, but the setlist did not arrive whole in time.
    #[error("the AbleSet setlist did not arrive")]
    Body(#[source] reqwest::Error),
    #[error("failed to parse AbleSet setlist payload")]
    Payload(#[source] serde_json::Error),
    #[error("AbleSet responded with status {0}")]
    Status(StatusCode),
    /// A `304` although no setlist is stored: there is nothing to confirm.
    #[error("AbleSet says the setlist is unchanged, but none was read yet")]
    NothingStored,
}

impl ReadError {
    /// For the page; the journal has the whole cause.
    pub(super) fn words(&self) -> String {
        match self {
            Self::NoAnswer { .. } => "AbleSet neodpovedá".to_string(),
            Self::Status(status) => format!("AbleSet odpovedal chybou {}", status.as_u16()),
            Self::Body(_) | Self::Payload(_) | Self::NothingStored => {
                "Zoznam piesní z AbleSetu sa nedá prečítať".to_string()
            }
        }
    }

    pub(super) fn is_no_answer(&self) -> bool {
        matches!(self, Self::NoAnswer { .. })
    }
}

/// AbleSet's answer, known from its headers.
pub(super) enum Answer {
    /// `304`: the setlist read last still holds, its active song included.
    Unchanged(Arc<SetlistResponse>),
    /// `404`: no setlist is loaded.
    NoSetlist,
    /// A new setlist, whose body is still to come ([`SetlistClient::receive`]).
    Arriving(Response),
}

/// Reads the setlist of one host.
pub(super) struct SetlistClient {
    http: Client,
    url: String,
    /// The last setlist with the `ETag` it came with, never one without the
    /// other. `None` from a server that sends no `ETag`.
    stored: Option<(HeaderValue, Arc<SetlistResponse>)>,
}

impl SetlistClient {
    pub(super) fn new(host: &str, http_port: u16) -> reqwest::Result<Self> {
        let http = Client::builder()
            .read_timeout(IDLE_LIMIT)
            .timeout(READ_LIMIT)
            .build()?;
        Ok(Self {
            http,
            url: format!("http://{host}:{http_port}{SETLIST_ENDPOINT}"),
            stored: None,
        })
    }

    /// Ask whether the setlist changed, up to the headers of the answer.
    pub(super) async fn ask(&mut self) -> Result<Answer, ReadError> {
        let mut request = self.http.get(&self.url);
        if let Some((etag, _)) = &self.stored {
            request = request.header(IF_NONE_MATCH, etag);
        }
        let response = request.send().await.map_err(|source| ReadError::NoAnswer {
            url: self.url.clone(),
            source,
        })?;
        match response.status() {
            StatusCode::NOT_MODIFIED => match &self.stored {
                Some((_, setlist)) => Ok(Answer::Unchanged(setlist.clone())),
                None => Err(ReadError::NothingStored),
            },
            StatusCode::NOT_FOUND => {
                self.stored = None;
                Ok(Answer::NoSetlist)
            }
            status if status.is_success() => Ok(Answer::Arriving(response)),
            status => Err(ReadError::Status(status)),
        }
    }

    /// Read the body of [`Answer::Arriving`]. Until it is whole, the setlist
    /// stored before stays with its own `ETag`.
    pub(super) async fn receive(
        &mut self,
        response: Response,
    ) -> Result<Arc<SetlistResponse>, ReadError> {
        let etag = response.headers().get(ETAG).cloned();
        let body = response.bytes().await.map_err(ReadError::Body)?;
        let setlist: SetlistResponse = serde_json::from_slice(&body).map_err(ReadError::Payload)?;
        let setlist = Arc::new(setlist);
        self.stored = etag.map(|etag| (etag, setlist.clone()));
        Ok(setlist)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::{header, header_exists, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn client(server: &MockServer) -> SetlistClient {
        let address = server.address();
        SetlistClient::new(&address.ip().to_string(), address.port()).unwrap()
    }

    fn setlist(active: &str) -> ResponseTemplate {
        ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "songs": [{ "id": "a", "meta": { "name": "001 A" } }],
            "activeSongId": active,
        }))
    }

    async fn serve(server: &MockServer, answer: ResponseTemplate) {
        Mock::given(method("GET"))
            .and(path("/api/setlist"))
            .respond_with(answer)
            .up_to_n_times(1)
            .mount(server)
            .await;
    }

    async fn read(client: &mut SetlistClient) -> Result<Arc<SetlistResponse>, ReadError> {
        match client.ask().await? {
            Answer::Arriving(response) => client.receive(response).await,
            Answer::Unchanged(setlist) => Ok(setlist),
            Answer::NoSetlist => panic!("no setlist"),
        }
    }

    #[tokio::test]
    async fn the_etag_of_the_last_setlist_is_asked_for_and_a_304_confirms_it() {
        let server = MockServer::start().await;
        let mut client = client(&server);
        // As Express sends it; the request repeats it byte for byte.
        serve(&server, setlist("a").insert_header("ETag", "W/\"1-x\"")).await;
        assert_eq!(
            read(&mut client).await.unwrap().active_song_id.as_deref(),
            Some("a")
        );
        Mock::given(header("If-None-Match", "W/\"1-x\""))
            .respond_with(ResponseTemplate::new(304))
            .expect(2)
            .mount(&server)
            .await;
        for _ in 0..2 {
            let Ok(Answer::Unchanged(setlist)) = client.ask().await else {
                panic!("not confirmed");
            };
            assert_eq!(setlist.active_song_id.as_deref(), Some("a"));
        }
    }

    #[tokio::test]
    async fn a_304_without_a_stored_setlist_is_an_error() {
        let server = MockServer::start().await;
        serve(&server, ResponseTemplate::new(304)).await;
        let error = client(&server).ask().await.err().unwrap();
        assert!(matches!(error, ReadError::NothingStored), "{error:?}");
        assert!(!error.is_no_answer());
    }

    /// No `ETag`, a 404 or a body that does not parse: the next request asks
    /// for exactly what is still stored.
    #[tokio::test]
    async fn the_stored_setlist_and_its_etag_go_together() {
        let server = MockServer::start().await;
        let mut client = client(&server);
        let stored = |client: &SetlistClient| client.stored.as_ref().map(|(etag, _)| etag.clone());

        serve(&server, setlist("a").insert_header("ETag", "\"1\"")).await;
        read(&mut client).await.unwrap();
        assert_eq!(stored(&client).unwrap(), "\"1\"");

        // Broken: the old pair stays whole.
        let broken = ResponseTemplate::new(200).set_body_string("{\"songs\":[");
        serve(&server, broken.insert_header("ETag", "\"2\"")).await;
        let error = read(&mut client).await.err().unwrap();
        assert!(matches!(error, ReadError::Payload(_)), "{error:?}");
        assert_eq!(stored(&client).unwrap(), "\"1\"");

        serve(&server, ResponseTemplate::new(404)).await;
        assert!(matches!(client.ask().await, Ok(Answer::NoSetlist)));
        assert_eq!(stored(&client), None);

        serve(&server, setlist("a").insert_header("ETag", "\"3\"")).await;
        read(&mut client).await.unwrap();
        // A server that stops sending one is read in full again.
        serve(&server, setlist("b")).await;
        read(&mut client).await.unwrap();
        assert_eq!(stored(&client), None);
        Mock::given(header_exists("If-None-Match"))
            .respond_with(ResponseTemplate::new(500))
            .expect(0)
            .with_priority(1)
            .mount(&server)
            .await;
        serve(&server, setlist("b")).await;
        assert_eq!(
            read(&mut client).await.unwrap().active_song_id.as_deref(),
            Some("b")
        );
    }

    /// Which failures mean that AbleSet is away (#735), and which do not.
    #[tokio::test]
    async fn only_a_host_that_sends_no_headers_does_not_answer() {
        let closed = presenter_kit::ClosedPort::take().unwrap();
        let away = SetlistClient::new("127.0.0.1", closed.number().unwrap());
        let refused = away.unwrap().ask().await;
        assert!(refused.err().unwrap().is_no_answer());

        let server = MockServer::start().await;
        serve(&server, ResponseTemplate::new(500)).await;
        let error = client(&server).ask().await.err().unwrap();
        assert_eq!(
            error.to_string(),
            "AbleSet responded with status 500 Internal Server Error"
        );
        assert!(!error.is_no_answer());

        let silent = setlist("a").set_delay(IDLE_LIMIT + Duration::from_secs(1));
        serve(&server, silent).await;
        assert!(client(&server).ask().await.err().unwrap().is_no_answer());
    }
}
