//! What a person is told when the AI gave no answer. The real cause is in the
//! log (`presenter::ai`).

use crate::{AiError, Refusal};

/// Trying again cannot help (#1133).
pub const OUT_OF_CREDIT: &str =
    "Na účte AI došiel kredit. Nové texty sa vytvoria až po jeho dobití, uložené fungujú ďalej.";

/// The operator, when a turn of the chat fails. A conversation that is too
/// long has its own advice in the error (#665).
pub fn to_operator(err: &anyhow::Error) -> String {
    if let Some(refusal) = err.downcast_ref::<Refusal>() {
        return refused(refusal);
    }
    match err.downcast_ref::<AiError>() {
        Some(AiError::OutOfCredit(_)) => OUT_OF_CREDIT.to_string(),
        Some(AiError::Failed(cause)) => match cause.downcast_ref::<Refusal>() {
            Some(refusal) => refused(refusal),
            None => cause.to_string(),
        },
        Some(AiError::Unusable(_)) => "Odpoveď AI sa nedá použiť, skús to znova".to_string(),
        Some(err @ AiError::TooLong) => err.to_string(),
        None => "AI sa nepodarilo spustiť".to_string(),
    }
}

/// Without the provider's own words, which are JSON.
fn refused(refusal: &Refusal) -> String {
    format!("AI odpovedala chybou {}", refusal.status.as_u16())
}

/// What the reader of a page that asked one question is told.
pub struct Words {
    pub failed: &'static str,
    /// The AI answered, and the answer cannot be used.
    pub unusable: &'static str,
}

impl Words {
    pub fn told(&self, err: &AiError) -> &'static str {
        match err {
            AiError::OutOfCredit(_) => OUT_OF_CREDIT,
            AiError::Unusable(_) => self.unusable,
            AiError::TooLong | AiError::Failed(_) => self.failed,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn empty_account() -> AiError {
        AiError::OutOfCredit(Refusal {
            status: reqwest::StatusCode::PAYMENT_REQUIRED,
            body: "This request requires more credits".to_string(),
        })
    }

    #[test]
    fn a_page_says_what_can_be_done() {
        let words = Words {
            failed: "zlyhalo",
            unusable: "nepoužiteľné",
        };
        let unusable = AiError::Unusable("invalid digit".to_string());
        assert_eq!(words.told(&empty_account()), OUT_OF_CREDIT);
        assert_eq!(words.told(&unusable), "nepoužiteľné");
        assert_eq!(words.told(&AiError::TooLong), "zlyhalo");
        let failed = AiError::Failed(anyhow::anyhow!("overloaded"));
        assert_eq!(words.told(&failed), "zlyhalo");
    }

    // #665, #1133: never the provider's own text for a too long conversation
    // or an empty account, also under an added context.
    #[test]
    fn the_operator_is_told_what_can_be_done() {
        let told = |err: AiError| to_operator(&anyhow::Error::from(err).context("while asking"));
        assert!(told(AiError::TooLong).contains("Vymaž ho"));
        assert_eq!(told(empty_account()), OUT_OF_CREDIT);
        let silent = anyhow::anyhow!("connection refused").context("AI neodpovedá");
        assert_eq!(told(AiError::Failed(silent)), "AI neodpovedá");
        let busy = Refusal {
            status: reqwest::StatusCode::SERVICE_UNAVAILABLE,
            body: r#"{"error":{"message":"overloaded"}}"#.to_string(),
        };
        let busy = AiError::Failed(busy.into());
        assert_eq!(told(busy), "AI odpovedala chybou 503");
        let empty = AiError::Unusable("no choices in it".to_string());
        assert_eq!(told(empty), "Odpoveď AI sa nedá použiť, skús to znova");
        let broken = anyhow::anyhow!("UNIQUE constraint failed");
        assert_eq!(to_operator(&broken), "AI sa nepodarilo spustiť");
    }
}
