//! The process environment. This is the only file of the programs that reads it
//! (`scripts/ci/check_env_reads.py`): every part reads its settings from an
//! [`Env`], so a test makes its own and never changes the one all tests share.

use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::path::PathBuf;
use std::str::FromStr;
use std::time::Duration;

/// The variables as they were when it was made. It has no `Debug`, because it
/// holds the site's keys.
pub struct Env(HashMap<OsString, OsString>);

impl Env {
    /// Made once, when the program starts.
    pub fn of_process() -> Self {
        Self(std::env::vars_os().collect())
    }

    pub fn of(variables: &[(&str, &str)]) -> Self {
        let pairs = variables.iter();
        Self(pairs.map(|(k, v)| (k.into(), v.into())).collect())
    }

    /// The value as it stands, for the few settings where an empty one means
    /// something.
    pub fn raw(&self, name: &str) -> Option<&str> {
        self.0.get(OsStr::new(name))?.to_str()
    }

    /// Trimmed. An empty value is no value.
    pub fn text(&self, name: &str) -> Option<String> {
        let value = self.raw(name)?.trim();
        (!value.is_empty()).then(|| value.to_string())
    }

    pub fn text_or(&self, name: &str, default: &str) -> String {
        self.text(name).unwrap_or_else(|| default.to_string())
    }

    /// Like [`Self::text`], also for a path that is no UTF-8.
    pub fn path(&self, name: &str) -> Option<PathBuf> {
        let value = self.0.get(OsStr::new(name))?;
        match value.to_str() {
            Some(_) => self.text(name).map(PathBuf::from),
            None => Some(PathBuf::from(value)),
        }
    }

    /// A number, a port, an address. A type that refuses zero (`NonZeroU16`)
    /// makes zero unreadable.
    pub fn parsed<T: FromStr>(&self, name: &str) -> Option<T> {
        self.read_with(name, |text| text.parse().ok())
    }

    pub fn millis(&self, name: &str) -> Option<Duration> {
        self.parsed(name).map(Duration::from_millis)
    }

    pub fn flag(&self, name: &str) -> Option<bool> {
        self.read_with(name, parse_bool_flag)
    }

    /// A value that cannot be read counts as not set. The log says so, because
    /// the server then runs with another setting than the one somebody wrote.
    fn read_with<T>(&self, name: &str, read: impl FnOnce(&str) -> Option<T>) -> Option<T> {
        let text = self.text(name)?;
        let value = read(&text);
        if value.is_none() {
            let shown = if is_secret(name) { "(hidden)" } else { &text };
            tracing::warn!("{name} cannot be read and counts as not set: {shown}");
        }
        value
    }
}

/// A paid service's key; its `Debug` never prints it.
#[derive(Clone, PartialEq, Eq)]
pub struct ApiKey(pub String);

impl std::fmt::Debug for ApiKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ApiKey(..)")
    }
}

/// A paid service's key and who calls with it. The service's log keeps a name
/// with each call; without one nobody can say whose the call was.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Account {
    pub key: ApiKey,
    /// The program and its site: `presenter snv`.
    pub holder: String,
}

impl Account {
    /// `presenter snv listening`.
    pub fn call_name(&self, purpose: &str) -> String {
        format!("{} {purpose}", self.holder)
    }
}

/// `PRESENTER_AI_MAX_TOKENS` is a number, `PRESENTER_ACME_DNS_TOKEN` a secret.
fn is_secret(name: &str) -> bool {
    name.split('_')
        .any(|part| matches!(part, "KEY" | "TOKEN" | "SECRET"))
}

pub fn parse_bool_flag(value: &str) -> Option<bool> {
    match value.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Some(true),
        "0" | "false" | "no" | "off" => Some(false),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::num::NonZeroU16;

    #[test]
    fn a_text_is_trimmed_and_an_empty_one_is_not_set() {
        let env = Env::of(&[("A", "  x y "), ("EMPTY", ""), ("BLANK", "  ")]);
        assert_eq!(env.text("A").as_deref(), Some("x y"));
        assert_eq!(env.text_or("A", "default"), "x y");
        assert_eq!(env.path("A"), Some(PathBuf::from("x y")));
        for name in ["EMPTY", "BLANK", "MISSING"] {
            assert_eq!(env.text(name), None, "{name}");
            assert_eq!(env.text_or(name, "default"), "default", "{name}");
            assert_eq!(env.path(name), None, "{name}");
        }
        assert_eq!((env.raw("A"), env.raw("EMPTY")), (Some("  x y "), Some("")));
        assert_eq!(env.raw("MISSING"), None);
    }

    #[test]
    fn a_call_is_named_after_its_holder_and_its_purpose() {
        let account = Account {
            key: ApiKey("SECRETKEY".into()),
            holder: "presenter snv".into(),
        };
        assert_eq!(account.call_name("listening"), "presenter snv listening");
        let printed = format!("{account:?}");
        assert!(!printed.contains("SECRETKEY"), "{printed}");
    }

    #[test]
    fn a_path_that_is_no_utf8_is_a_path() {
        use std::os::unix::ffi::OsStringExt;
        let name = OsString::from_vec(vec![b'/', 0xFF]);
        let env = Env(HashMap::from([("DIR".into(), name.clone())]));
        assert_eq!(env.path("DIR"), Some(PathBuf::from(name)));
        assert_eq!(env.text("DIR"), None);
    }

    #[test]
    fn a_number_that_cannot_be_read_is_not_set() {
        let env = Env::of(&[("N", " 1500 "), ("ZERO", "0"), ("BAD", "not-a-number")]);
        assert_eq!(env.millis("N"), Some(Duration::from_millis(1500)));
        assert_eq!(env.millis("ZERO"), Some(Duration::ZERO));
        assert_eq!(env.millis("BAD"), None);
        assert_eq!(env.parsed::<NonZeroU16>("N"), NonZeroU16::new(1500));
        assert_eq!(env.parsed::<NonZeroU16>("ZERO"), None);
        assert_eq!(env.parsed::<u16>("MISSING"), None);
    }

    #[test]
    fn an_unreadable_value_is_said_with_its_name_and_a_secret_is_not_shown() {
        let env = Env::of(&[("PORT", "eighty"), ("THE_TOKEN", "s3cret"), ("BLANK", " ")]);
        let capture = crate::capture::Capture::install();
        assert_eq!(env.parsed::<u16>("PORT"), None);
        assert_eq!(env.flag("THE_TOKEN"), None);
        assert_eq!(env.flag("BLANK"), None);
        let said = capture.events_with_message("cannot be read");
        let said: Vec<_> = said.iter().filter_map(|e| e.field("message")).collect();
        assert_eq!(
            said,
            [
                "PORT cannot be read and counts as not set: eighty",
                "THE_TOKEN cannot be read and counts as not set: (hidden)",
            ]
        );
    }

    #[test]
    fn a_key_and_a_token_are_secrets_and_a_number_of_tokens_is_not() {
        for name in ["PRESENTER_AI_API_KEY", "PRESENTER_ACME_DNS_TOKEN"] {
            assert!(is_secret(name), "{name}");
        }
        for name in ["PRESENTER_AI_MAX_TOKENS", "PRESENTER_PORT"] {
            assert!(!is_secret(name), "{name}");
        }
    }

    #[test]
    fn parse_bool_flag_handles_common_truthy_and_falsy_values() {
        assert_eq!(parse_bool_flag("true"), Some(true));
        assert_eq!(parse_bool_flag("1"), Some(true));
        assert_eq!(parse_bool_flag(" yes "), Some(true));
        assert_eq!(parse_bool_flag("false"), Some(false));
        assert_eq!(parse_bool_flag("0"), Some(false));
        assert_eq!(parse_bool_flag("off"), Some(false));
        assert_eq!(parse_bool_flag("maybe"), None);
    }
}
