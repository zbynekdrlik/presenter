//! What only a nameplate's save has (#871), pure and tested on the host; the
//! rules of every text are in `state/saves.rs`.
//!
//! - **A plate has two fields and one save.** Each of them settles by itself:
//!   its text is final once the server has it and no save on its way carries
//!   another one.
//! - What the page says of a save that did not go through.

use crate::api::ApiError;
use crate::state::saves::{End, SaveOutcome, Saves, Step};

/// The texts of a plate: (name, role), trimmed.
pub type Texts = (String, String);

/// Texts the rows may stop holding as drafts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Settle {
    /// Each field (`Some`) whose text is final. A field whose draft is this
    /// text drops the draft.
    Fields {
        name: Option<String>,
        role: Option<String>,
    },
    /// The plate is gone (deleted elsewhere): every draft goes.
    Gone,
}

impl Settle {
    /// What is final of plate `id`; `end` = how its last save ended.
    pub fn of(saves: &Saves<i64, Texts>, id: i64, end: Option<&End<Texts>>) -> Option<Self> {
        let (name, role) = match end {
            Some(End::Stored((name, role)) | End::Refused((name, role))) => {
                (Some(name.clone()), Some(role.clone()))
            }
            Some(End::Gone) => return Some(Self::Gone),
            Some(End::Lost) => return None,
            None => {
                let (newest, on_server) = (saves.newest(id)?, saves.on_server(id)?);
                let is_final = |field: fn(&Texts) -> &String| {
                    let text = field(on_server);
                    let is_final = text == field(newest)
                        && saves.in_flight(id).all(|sent| field(sent) == text);
                    is_final.then(|| text.clone())
                };
                (is_final(|texts| &texts.0), is_final(|texts| &texts.1))
            }
        };
        (name.is_some() || role.is_some()).then_some(Self::Fields { name, role })
    }
}

/// The toast for typed text whose plate was deleted elsewhere: from the row
/// that leaves the list, and from a save the server answers with 404.
pub const DELETED_UNSAVED: &str = "Menovku medzičasom niekto zmazal. Zmena sa neuložila.";

/// The toast for a failed save whose text no field holds any more: its row
/// left the list (an editor output switch).
const LOST_UNSAVED: &str = "Zmena menovky sa neuložila. Napíš ju znova.";

const OVERTAKEN: &str = "Menovku medzičasom zmenil niekto iný. Tvoj text ostal v poli; uloží sa \
                         po stlačení Zobraziť alebo keď v poli niečo zmeníš.";

/// What the page says of a save that did not go through; `None` when there is
/// nothing to say. `error` is why; `not_shown` = a Zobraziť that waited for the
/// save did not put the plate on air.
pub fn toast(step: &Step<Texts>, error: Option<&ApiError>, not_shown: bool) -> Option<String> {
    let not_shown = if not_shown {
        "Menovka sa nezobrazila. "
    } else {
        ""
    };
    match (&step.end, error) {
        (Some(End::Gone), _) => return Some(format!("{not_shown}{DELETED_UNSAVED}")),
        (Some(End::Lost), Some(error)) => return Some(format!("{LOST_UNSAVED} ({})", error.why())),
        _ if step.is_overtaken => return Some(OVERTAKEN.to_string()),
        _ => {}
    }
    let error = error?;
    if step.waits_after_failure {
        let login = if is_login_error(error) {
            " Prihlásenie mohlo vypršať, prihlás sa znova v novej karte."
        } else {
            ""
        };
        let soon = if step.wake_in.is_some() {
            "sám o chvíľu, "
        } else {
            ""
        };
        return Some(format!(
            "{not_shown}Uloženie zlyhalo: {}.{login} Text ostal v poli ako neuložený; \
             uloží sa znova {soon}po obnovení siete alebo návrate na stránku, po stlačení \
             Zobraziť alebo keď pole opustíš.",
            error.why()
        ));
    }
    // Another failure is no news yet: a save of the plate is on its way, and
    // its answer decides.
    let is_refused = SaveOutcome::of_error(error) == SaveOutcome::Refused;
    is_refused.then(|| error.told("Uloženie zlyhalo"))
}

/// An expired login (Cloudflare Access answers 401 / 403).
fn is_login_error(error: &ApiError) -> bool {
    matches!(
        error,
        ApiError::Status(401 | 403, _) | ApiError::Refused(401 | 403, _)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLATE: i64 = 1;

    fn texts(name: &str, role: &str) -> Texts {
        (name.to_string(), role.to_string())
    }

    /// The saves with `(name, role)` on its way over ("Starý", "starý"), and its
    /// token.
    fn sent(name: &str, role: &str) -> (Saves<i64, Texts>, u64) {
        let mut saves = Saves::default();
        let old = Some(texts("Starý", "starý"));
        let (_, step) = saves.commit(PLATE, texts(name, role), old);
        let token = step.send.expect("a save starts").token;
        (saves, token)
    }

    /// The step after the save `(name, role)` was answered with `outcome`.
    fn answered(outcome: SaveOutcome) -> Step<Texts> {
        let (mut saves, token) = sent("Anna", "pastorka");
        let step = saves.finish(PLATE, token, outcome, true);
        step.expect("the save is known")
    }

    fn status(code: u16) -> ApiError {
        ApiError::Status(code, "x".to_string())
    }

    #[test]
    fn a_field_is_final_while_the_other_one_still_goes() {
        let (mut saves, token) = sent("Anna", "pastorka");
        saves.commit(PLATE, texts("Hana", "pastorka"), None);
        let step = saves
            .finish(PLATE, token, SaveOutcome::Saved, true)
            .unwrap();
        let role = Some("pastorka".to_string());
        let settle = Settle::of(&saves, PLATE, step.end.as_ref());
        assert_eq!(settle, Some(Settle::Fields { name: None, role }));
    }

    #[test]
    fn nothing_is_final_while_nobody_knows_what_the_server_has() {
        let (mut saves, token) = sent("Anna", "pastorka");
        let step = saves
            .finish(PLATE, token, SaveOutcome::Failed, true)
            .unwrap();
        assert_eq!(Settle::of(&saves, PLATE, step.end.as_ref()), None);
    }

    #[test]
    fn a_stored_and_a_refused_text_leave_no_draft() {
        for outcome in [SaveOutcome::Saved, SaveOutcome::Refused] {
            let end = answered(outcome).end;
            let settle = Settle::of(&Saves::default(), PLATE, end.as_ref());
            let (name, role) = (Some("Anna".to_string()), Some("pastorka".to_string()));
            assert_eq!(settle, Some(Settle::Fields { name, role }), "{outcome:?}");
        }
        let gone = Settle::of(&Saves::default(), PLATE, Some(&End::Gone));
        assert_eq!(gone, Some(Settle::Gone));
    }

    #[test]
    fn a_failed_save_says_the_text_stayed_and_when_it_goes_again() {
        let mut step = answered(SaveOutcome::Failed);
        let timed = toast(&step, Some(&status(503)), false).unwrap();
        assert!(
            timed.starts_with("Uloženie zlyhalo: server odpovedal chybou 503. Text"),
            "{timed}"
        );
        assert!(timed.contains("uloží sa znova sám o chvíľu"), "{timed}");
        assert!(!timed.contains("Prihlásenie"), "{timed}");
        // From the 4th failure in a row no timer runs, so none is promised.
        step.wake_in = None;
        let untimed = toast(&step, Some(&status(503)), false).unwrap();
        assert!(!untimed.contains("sám"), "{untimed}");
        for when in ["siete", "návrate na stránku", "Zobraziť", "pole opustíš"] {
            assert!(timed.contains(when), "{when}: {timed}");
            assert!(untimed.contains(when), "{when}: {untimed}");
        }
        let not_shown = toast(&step, Some(&status(503)), true).unwrap();
        assert!(
            not_shown.starts_with("Menovka sa nezobrazila. Uloženie zlyhalo"),
            "{not_shown}"
        );
    }

    #[test]
    fn an_expired_login_says_to_log_in_again_without_losing_the_text() {
        let said = toast(&answered(SaveOutcome::Failed), Some(&status(401)), false).unwrap();
        assert!(said.contains("Prihlásenie mohlo vypršať"), "{said}");
        assert!(said.contains("Text ostal v poli"), "{said}");
    }

    #[test]
    fn a_text_no_field_holds_says_to_type_it_again() {
        let step = Step {
            end: Some(End::Lost),
            ..Step::default()
        };
        let said = toast(&step, Some(&status(503)), true).unwrap();
        assert!(said.starts_with(LOST_UNSAVED), "{said}");
    }

    #[test]
    fn a_deleted_plate_and_one_somebody_else_wrote_say_so() {
        let gone = answered(SaveOutcome::Gone);
        let said = toast(&gone, Some(&status(404)), true).unwrap();
        assert_eq!(said, format!("Menovka sa nezobrazila. {DELETED_UNSAVED}"));
        // A look finds it gone with no error.
        assert_eq!(toast(&gone, None, false).unwrap(), DELETED_UNSAVED);
        let overtaken = Step {
            is_overtaken: true,
            ..Step::default()
        };
        assert_eq!(toast(&overtaken, None, false).unwrap(), OVERTAKEN);
    }

    #[test]
    fn a_failure_is_no_news_while_another_save_is_on_its_way() {
        let (mut saves, older) = sent("Anna", "pastorka");
        saves.commit(PLATE, texts("Hana", "pastorka"), None);
        saves.leave(true);
        let step = saves
            .finish(PLATE, older, SaveOutcome::Failed, true)
            .unwrap();
        assert_eq!(toast(&step, Some(&status(503)), false), None);
        let refused = toast(&step, Some(&status(422)), false).unwrap();
        assert_eq!(refused, "Uloženie zlyhalo: server odpovedal chybou 422");
    }
}
