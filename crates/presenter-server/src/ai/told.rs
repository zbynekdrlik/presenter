//! What a person is told when the AI gave no answer. The real cause is in the
//! log (`presenter::ai`).

use presenter_ai::AiError;

/// Trying again cannot help (#1133).
pub(crate) const OUT_OF_CREDIT: &str =
    "Na účte AI došiel kredit. Nové texty sa vytvoria až po jeho dobití, uložené fungujú ďalej.";

/// The operator, when a turn of the chat fails. A conversation that is too
/// long has its own advice in the error (#665).
pub(crate) fn to_operator(err: &anyhow::Error) -> String {
    match err.downcast_ref::<AiError>() {
        Some(AiError::OutOfCredit(_)) => OUT_OF_CREDIT.to_string(),
        Some(err) => err.to_string(),
        None => err.to_string(),
    }
}

/// The reader of a page that asked one question.
pub(crate) struct Words {
    pub(crate) failed: &'static str,
    /// The AI answered, and the answer cannot be used.
    pub(crate) unusable: &'static str,
}

impl Words {
    pub(crate) fn told(&self, err: &AiError) -> &'static str {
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
    use presenter_ai::Refusal;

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
        assert!(told(AiError::TooLong).contains("Click \"Clear\""));
        assert_eq!(told(empty_account()), OUT_OF_CREDIT);
        let refused = anyhow::anyhow!("connection refused");
        assert_eq!(to_operator(&refused), "connection refused");
    }
}
