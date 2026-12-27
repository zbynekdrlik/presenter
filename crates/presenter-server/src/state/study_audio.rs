//! The study page's read-aloud (#1051) on `AppState`: the chapter's text comes
//! through `bible_source` like every other study read, the NLT never (its text
//! is never stored, so it is never synthesised either).

use presenter_api::study::reading::ChapterAsk;

use super::AppState;
use crate::bible_remote;
use crate::study_audio::{
    AudioStatus, ChapterOutcome, ChapterSource, StudyAudioError, VerseText, NO_VOICE,
};

/// Why a chapter cannot be read aloud before any synthesis: a typed refusal
/// for the router, or a fault reading the text.
#[derive(Debug)]
pub(crate) enum AudioRefusal {
    Audio(StudyAudioError),
    /// No such translation or book.
    NotFound,
    Read(anyhow::Error),
}

impl From<StudyAudioError> for AudioRefusal {
    fn from(err: StudyAudioError) -> Self {
        Self::Audio(err)
    }
}

impl AppState {
    pub(crate) async fn study_audio_status(&self) -> AudioStatus {
        self.bible.study_audio.status().await
    }

    /// A stored recording's verse starts, for the sync peer (never synthesises).
    pub(crate) async fn study_audio_timing(
        &self,
        key: &str,
    ) -> Result<Option<crate::study_audio::cache::ChapterTiming>, StudyAudioError> {
        self.bible.study_audio.stored_timing(key).await
    }

    pub(crate) async fn study_audio_recording(
        &self,
        key: &str,
    ) -> Result<Option<std::path::PathBuf>, StudyAudioError> {
        self.bible.study_audio.recording_path(key).await
    }

    /// The recording of a chapter, or "preparing" while a synthesis runs on
    /// in its own task (#1067: never one request past the tunnel's 100 s).
    pub(crate) async fn study_chapter_audio(
        &self,
        translation: &str,
        book_code: &str,
        chapter: u16,
        voice: Option<&str>,
    ) -> Result<ChapterOutcome, AudioRefusal> {
        if bible_remote::is_remote_translation(translation) {
            return Err(AudioRefusal::Audio(StudyAudioError::Off(format!(
                "{NO_VOICE} (NLT sa nikdy neukladá)"
            ))));
        }
        let translations = self
            .list_bible_translations()
            .await
            .map_err(AudioRefusal::Read)?;
        let Some(found) = translations.iter().find(|t| t.code == translation) else {
            return Err(AudioRefusal::NotFound);
        };
        let language = found.language.clone();
        let ask = ChapterAsk {
            translation: translation.to_string(),
            book_code: book_code.to_string(),
            chapter,
        };
        let text = self
            .study_chapter(&ask)
            .await
            .map_err(AudioRefusal::Read)?
            .ok_or(AudioRefusal::NotFound)?;
        let source = ChapterSource {
            translation: ask.translation,
            language,
            book_code: text.book_code,
            chapter,
            verses: text
                .verses
                .into_iter()
                .map(|verse| VerseText {
                    verse: verse.verse,
                    text: verse.text,
                })
                .collect(),
        };
        Ok(self.bible.study_audio.ask(source, voice).await?)
    }

    #[cfg(test)]
    pub(crate) fn set_test_study_audio(&mut self, audio: crate::study_audio::StudyAudio) {
        self.bible.study_audio = std::sync::Arc::new(audio);
    }
}
