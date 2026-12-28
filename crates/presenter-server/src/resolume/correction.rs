//! A word corrected in the slide that is on (#1142; the owner, 28.12.2026): it
//! is written into the clips that show the slide.
//!
//! No clip is started and no side changes. So there is no crossfade from a text
//! to nearly the same one, and a clip somebody took off in Arena stays off.
//!
//! A slide that a failing host missed is followed by the next one. A corrected
//! word is not, so it waits for the host's next good tick, or for a new slide.

use std::sync::Arc;

use tokio::sync::RwLock;

use super::clip_map::{MAIN_KINDS, TRANSLATION_KINDS};
use super::driver::HostDriver;
use super::mapping_refresh::Push;
use super::types::SlotKind;
use super::{ResolumeConnectionSnapshot, StageWords};

impl HostDriver {
    pub(super) async fn handle_correction(
        &mut self,
        words: &StageWords,
        status: &Arc<RwLock<ResolumeConnectionSnapshot>>,
    ) -> anyhow::Result<()> {
        if !self.config.is_enabled {
            return Ok(());
        }
        self.owed_words = Some(words.clone());
        if self.in_backoff() {
            tracing::info!(
                host = %self.config.host,
                next_retry_in_secs = self.next_retry_in_secs(),
                "resolume host in backoff; the corrected words wait for it"
            );
            return Ok(());
        }
        let kinds = [MAIN_KINDS, TRANSLATION_KINDS].concat();
        self.ensure_mapping_for_push(&kinds).await?;
        if let Some(mapping) = self.mapping.clone() {
            let main = self.lane_state.shown(SlotKind::Main);
            let translation = self.lane_state.shown(SlotKind::Translation);
            let (a, b) = (&mapping.main_a, &mapping.main_b);
            let main_clips = self
                .update_lane_text(main, a, b, Some(&words.main), status)
                .await?;
            let (a, b) = (&mapping.translation_a, &mapping.translation_b);
            let translation_clips = self
                .update_lane_text(translation, a, b, Some(&words.translation), status)
                .await?;
            tracing::info!(
                host = %self.config.host,
                main = main.label(),
                main_clips = main_clips.len(),
                translation = translation.label(),
                translation_clips = translation_clips.len(),
                "resolume clips have the corrected words of the slide"
            );
        }
        self.owed_words = None;
        self.mark_connected(status).await;
        Ok(())
    }

    /// The host answers: the words it missed.
    pub(super) async fn write_owed_words(
        &mut self,
        status: &Arc<RwLock<ResolumeConnectionSnapshot>>,
    ) {
        if let Some(words) = self.owed_words.clone() {
            self.dispatch_push(Push::Correct(words), status).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{build_driver, mount_full_composition, stage_all};
    use super::*;
    use std::time::Duration;
    use tokio::time::Instant;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    type Status = Arc<RwLock<ResolumeConnectionSnapshot>>;

    /// What the server wrote and started since the last look, in its order.
    async fn done(server: &MockServer) -> Vec<String> {
        let requests = server.received_requests().await.unwrap();
        let changes = requests.iter().filter(|one| one.method.as_str() != "GET");
        let changes = changes.map(|one| {
            let path = one.url.path().trim_start_matches("/api/v1/");
            let body: serde_json::Value = serde_json::from_slice(&one.body).unwrap_or_default();
            format!("{path} {}", body["value"].as_str().unwrap_or("-"))
        });
        changes.collect()
    }

    fn words(main: &str, translation: &str) -> StageWords {
        StageWords {
            main: main.to_string(),
            translation: translation.to_string(),
        }
    }

    #[tokio::test]
    async fn a_corrected_word_is_written_where_the_slide_is_and_starts_nothing() {
        let server = MockServer::start().await;
        mount_full_composition(&server).await;
        let (mut driver, status) = build_driver(&server);
        for (main, corrected, params) in [("One", "One!", [1, 10]), ("Two", "Two!", [2, 20])] {
            let slide = stage_all(main, "Preklad", "Song", "Library");
            driver.handle_stage(slide, &status).await.unwrap();
            let before = done(&server).await.len();
            let corrected_words = words(corrected, "Preklad");
            for _ in 0..2 {
                driver
                    .handle_correction(&corrected_words, &status)
                    .await
                    .unwrap();
            }
            let [text, translation] = params.map(|param| format!("parameter/by-id/{param}"));
            let once = [
                format!("{text} {corrected}"),
                format!("{translation} Preklad"),
            ];
            let done = done(&server).await.split_off(before);
            assert_eq!(done, [once.clone(), once].concat());
        }
    }

    /// A host that did not take the word: with a slide on it, and what it was
    /// told until then.
    async fn missed(server: &MockServer) -> (HostDriver, Status, usize) {
        mount_full_composition(server).await;
        let (mut driver, status) = build_driver(server);
        let slide = stage_all("One", "Jedna", "Song", "Library");
        driver.handle_stage(slide, &status).await.unwrap();
        Mock::given(method("PUT"))
            .and(path("/api/v1/parameter/by-id/1"))
            .respond_with(ResponseTemplate::new(500))
            .up_to_n_times(1)
            .with_priority(1)
            .mount(server)
            .await;
        let word = Push::Correct(words("One!", "Jedna"));
        driver.dispatch_push(word, &status).await;
        assert!(driver.in_backoff(), "the write failed");
        let told = done(server).await.len();
        (driver, status, told)
    }

    #[tokio::test]
    async fn a_corrected_word_a_failing_host_missed_is_written_when_it_answers() {
        let server = MockServer::start().await;
        let (mut driver, status, told) = missed(&server).await;
        // A newer one while nothing is sent to the host.
        let word = Push::Correct(words("One!!", "Jedna"));
        driver.dispatch_push(word, &status).await;
        driver.tick(&status).await;
        assert_eq!(done(&server).await.len(), told, "the host is left alone");

        driver.next_retry_at = Some(Instant::now() - Duration::from_millis(1));
        for _ in 0..2 {
            driver.tick(&status).await;
        }
        let once = ["parameter/by-id/1 One!!", "parameter/by-id/10 Jedna"];
        assert_eq!(done(&server).await.split_off(told), once);
    }

    #[tokio::test]
    async fn a_missed_word_of_an_older_slide_is_never_written() {
        let server = MockServer::start().await;
        let (mut driver, status, _) = missed(&server).await;
        driver.next_retry_at = None;
        let slide = stage_all("Two", "Dva", "Song", "Library");
        driver.handle_stage(slide, &status).await.unwrap();
        let told = done(&server).await.len();
        driver.tick(&status).await;
        assert_eq!(done(&server).await.len(), told);
    }

    #[tokio::test]
    async fn a_host_that_is_switched_off_gets_no_corrected_word() {
        let server = MockServer::start().await;
        mount_full_composition(&server).await;
        let (mut driver, status) = build_driver(&server);
        driver.config.is_enabled = false;
        let word = words("One!", "");
        driver.handle_correction(&word, &status).await.unwrap();
        assert!(server.received_requests().await.unwrap().is_empty());
    }
}
