//! Another server of ours asked over HTTP: the other hall's, or the
//! development one. What it does not give is made here.

use std::error::Error;
use std::time::Duration;

use reqwest::{Client, Response, StatusCode};
use serde::de::DeserializeOwned;

const LOG: &str = "presenter::peer";
/// They stand on one private network: a slow connection is a dead one.
const CONNECT: Duration = Duration::from_secs(4);

/// Why another server gave no usable answer.
/// Why a request failed. Its own words are only "error sending request": why is in
/// the causes. Without the address, which may carry a key.
pub fn why_not_sent(err: reqwest::Error) -> String {
    let err = err.without_url();
    let words: Vec<_> = causes(&err).map(ToString::to_string).collect();
    words.join(": ")
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{words}")]
pub struct NoAnswer {
    /// It is not there, or it left in the middle. Otherwise it did answer, only
    /// not with what was asked.
    pub unreachable: bool,
    pub words: String,
}

impl NoAnswer {
    fn of(unreachable: bool, err: reqwest::Error) -> Self {
        Self {
            unreachable,
            words: why_not_sent(err),
        }
    }
}

/// For who only writes it down.
impl From<NoAnswer> for String {
    fn from(why: NoAnswer) -> Self {
        why.words
    }
}

#[derive(Debug, Clone)]
pub struct Peer {
    http: Client,
    base: String,
}

impl Peer {
    /// `None`: no address, so there is no such server.
    pub fn at(base: &str) -> Option<Self> {
        let base = base.trim().trim_end_matches('/');
        if base.is_empty() {
            return None;
        }
        let http = Client::builder().connect_timeout(CONNECT).build();
        let http = http
            .inspect_err(|err| tracing::error!(target: LOG, %err, "no HTTP client"))
            .ok()?;
        Some(Self {
            http,
            base: base.to_string(),
        })
    }

    pub fn base(&self) -> &str {
        &self.base
    }

    /// The whole answer must come `within`. `Ok(None)`: it has nothing at `path`.
    ///
    /// # Errors
    /// It did not answer, or with a failure.
    pub async fn get(&self, path: &str, within: Duration) -> Result<Option<Response>, NoAnswer> {
        let request = self.http.get(format!("{}{path}", self.base));
        let response = request.timeout(within).send().await;
        let response = response.map_err(|err| NoAnswer::of(true, err))?;
        match response.status() {
            StatusCode::NOT_FOUND => Ok(None),
            status if status.is_success() => Ok(Some(response)),
            status => Err(NoAnswer {
                unreachable: false,
                words: format!("HTTP {}", status.as_u16()),
            }),
        }
    }

    /// The JSON at `path`. `Ok(None)`: it has nothing there.
    ///
    /// # Errors
    /// It did not answer, with a failure, or not with a `T`.
    pub async fn read<T: DeserializeOwned>(
        &self,
        path: &str,
        within: Duration,
    ) -> Result<Option<T>, NoAnswer> {
        let Some(response) = self.get(path, within).await? else {
            return Ok(None);
        };
        let read = response.json().await;
        read.map(Some)
            .map_err(|err| NoAnswer::of(broke_off(&err), err))
    }

    /// The JSON at `path`. `None` for any reason: which one is in the log.
    pub async fn ask<T: DeserializeOwned>(&self, path: &str, within: Duration) -> Option<T> {
        let answer = self.read(path, within).await;
        match &answer {
            Ok(Some(_)) => {}
            Ok(None) => {
                tracing::info!(target: LOG, peer = %self.base, path, "it has nothing there")
            }
            Err(error) => {
                tracing::warn!(target: LOG, peer = %self.base, path, %error, "no usable answer");
            }
        }
        answer.ok().flatten()
    }
}

/// Whether the answer stopped in the middle. reqwest names that and a text that
/// is no JSON the same (`is_decode`); only the first has an I/O error inside.
fn broke_off(err: &reqwest::Error) -> bool {
    err.is_timeout() || causes(err).any(|cause| cause.is::<std::io::Error>())
}

/// The error itself, then what caused it.
fn causes(err: &reqwest::Error) -> impl Iterator<Item = &(dyn Error + 'static)> {
    std::iter::successors(Some(err as &(dyn Error + 'static)), |cause| {
        (*cause).source()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;
    use wiremock::matchers::path;
    use wiremock::{Mock, MockServer, ResponseTemplate};

    const SOON: Duration = Duration::from_millis(500);

    async fn answering(server: &MockServer, at: &str, answer: ResponseTemplate) {
        Mock::given(path(at))
            .respond_with(answer)
            .mount(server)
            .await;
    }

    #[test]
    fn no_address_is_no_server() {
        assert!(Peer::at(" ").is_none());
        let peer = Peer::at(" http://snv:80/ ").unwrap();
        assert_eq!(peer.base(), "http://snv:80");
    }

    #[tokio::test]
    async fn only_a_good_answer_in_time_is_one() {
        let server = MockServer::start().await;
        let number = ResponseTemplate::new(200).set_body_json(7);
        answering(&server, "/number", number.clone()).await;
        answering(&server, "/late", number.set_delay(SOON * 20)).await;
        let page = ResponseTemplate::new(200).set_body_string("<html>");
        answering(&server, "/page", page).await;
        answering(&server, "/broken", ResponseTemplate::new(500)).await;
        let peer = Peer::at(&server.uri()).unwrap();
        let started = Instant::now();

        assert_eq!(peer.ask("/number", SOON).await, Some(7));
        for path in ["/late", "/page", "/broken", "/nothing"] {
            assert_eq!(peer.ask::<u32>(path, SOON).await, None, "{path}");
        }
        assert!(started.elapsed() < SOON * 10, "it waited for the late one");
        assert!(peer.get("/nothing", SOON).await.unwrap().is_none());
        let broken = peer.get("/broken", SOON).await.unwrap_err();
        assert_eq!(broken.to_string(), "HTTP 500");
    }

    /// One server that answers every request with `bytes` and hangs up.
    async fn saying(bytes: &'static [u8]) -> Peer {
        saying_and_staying(bytes, Duration::ZERO).await
    }

    /// The same, but it hangs up only after `stays`.
    async fn saying_and_staying(bytes: &'static [u8], stays: Duration) -> Peer {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                // An answer before the question would be another failure.
                let _ = socket.read(&mut [0u8; 1024]).await;
                let _ = socket.write_all(bytes).await;
                tokio::time::sleep(stays).await;
            }
        });
        Peer::at(&base).unwrap()
    }

    #[tokio::test]
    async fn a_server_that_left_is_told_from_one_that_answered_wrong() {
        let nobody = Peer::at("http://127.0.0.1:1").unwrap();
        let hung_up = saying(b"").await;
        let in_the_middle = saying(b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\n{").await;
        let no_json = saying(b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\nhmm!").await;
        let failed = saying(b"HTTP/1.1 500 No\r\nContent-Length: 0\r\n\r\n").await;

        for (left, peer) in [
            (true, nobody),
            (true, hung_up),
            (true, in_the_middle),
            (false, no_json),
            (false, failed),
        ] {
            let answer = peer.read::<u32>("/number", SOON * 10).await.unwrap_err();
            assert_eq!(answer.unreachable, left, "{answer}");
        }
    }

    #[tokio::test]
    async fn a_server_that_froze_in_the_middle_is_one_that_left() {
        let half = b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\n{";
        let frozen = saying_and_staying(half, SOON * 20).await;
        let answer = frozen.read::<u32>("/number", SOON).await.unwrap_err();
        assert!(answer.unreachable, "{answer}");
    }

    /// The journal is all there is of it the day after.
    #[tokio::test]
    async fn the_words_say_what_went_wrong() {
        let nobody = Peer::at("http://127.0.0.1:1").unwrap();
        let no_number = saying(b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\n\"7\" ").await;
        for (peer, cause) in [(nobody, "refused"), (no_number, "expected u32")] {
            let answer = peer.read::<u32>("/number", SOON * 10).await.unwrap_err();
            assert!(answer.words.contains(cause), "{answer}");
            assert!(!answer.words.contains("/number"), "{answer}");
        }
    }
}
