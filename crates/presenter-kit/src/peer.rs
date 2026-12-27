//! Another server of ours asked over HTTP: the other hall's, or the
//! development one. What it does not give is made here.

use std::time::Duration;

use reqwest::{Client, Response, StatusCode};
use serde::de::DeserializeOwned;

const LOG: &str = "presenter::peer";
/// They stand on one private network: a slow connection is a dead one.
const CONNECT: Duration = Duration::from_secs(4);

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
    pub async fn get(&self, path: &str, within: Duration) -> Result<Option<Response>, String> {
        let request = self.http.get(format!("{}{path}", self.base));
        let response = request.timeout(within).send().await.map_err(said)?;
        match response.status() {
            StatusCode::NOT_FOUND => Ok(None),
            status if status.is_success() => Ok(Some(response)),
            status => Err(format!("HTTP {}", status.as_u16())),
        }
    }

    /// The JSON at `path`. `Ok(None)`: it has nothing there.
    pub async fn read<T: DeserializeOwned>(
        &self,
        path: &str,
        within: Duration,
    ) -> Result<Option<T>, String> {
        match self.get(path, within).await? {
            Some(response) => response.json().await.map(Some).map_err(said),
            None => Ok(None),
        }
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

fn said(err: reqwest::Error) -> String {
    err.without_url().to_string()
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
        assert_eq!(peer.get("/broken", SOON).await.unwrap_err(), "HTTP 500");
    }
}
