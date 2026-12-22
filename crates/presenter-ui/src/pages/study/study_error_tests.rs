use super::study_error;
use crate::api::ApiError;

// #1101 review: the daily cap's sentence was shown as "Skontroluj pripojenie".
#[test]
fn a_refusal_is_told_in_the_servers_words() {
    let cap = "Dnes už bolo použitých 40 AI volaní pre miesta (denný limit) — skús zajtra.";
    assert_eq!(study_error(&ApiError::Refused(429, cap.to_string())), cap);
    let lost = "Nepodarilo sa načítať. Skontroluj pripojenie.";
    assert_eq!(
        study_error(&ApiError::Refused(500, "db: x".to_string())),
        lost
    );
    assert_eq!(study_error(&ApiError::Refused(429, " ".to_string())), lost);
    assert_eq!(
        study_error(&ApiError::Status(503, "HTTP 503".to_string())),
        lost
    );
}
