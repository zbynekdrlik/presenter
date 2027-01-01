//! Who is asked: the address, the key and the model.

use std::borrow::Cow;
use std::net::IpAddr;

use presenter_kit::{ApiKey, Env};
use reqwest::{Client, ClientBuilder, Method, RequestBuilder};

/// OpenRouter shows what was used under these two.
const OUR_PAGE: &str = "https://github.com/zbynekdrlik/presenter";
const OUR_NAME: &str = "Presenter";

const NO_KEY: &str =
    "AI nie je nakonfigurované: chýba API kľúč (PRESENTER_AI_API_KEY alebo Nastavenia → AI)";

/// What every request goes out with. In the tests of this crate OpenRouter is the
/// test's own server, so they see what the real one would get.
pub(crate) fn http() -> ClientBuilder {
    let http = Client::builder();
    #[cfg(test)]
    let http = http.resolve("openrouter.ai", ([127, 0, 0, 1], 0).into());
    http
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Provider {
    pub address: String,
    pub key: Option<ApiKey>,
    pub model: String,
}

impl Provider {
    /// The model is the owner's choice (12.9.2026). It must be a name the
    /// provider's own list has.
    pub const DEFAULT_ADDRESS: &'static str = "https://openrouter.ai/api/v1";
    pub const DEFAULT_MODEL: &'static str = "google/gemini-3.8-flash";

    /// An empty key is no key.
    pub fn new(address: String, key: Option<String>, model: String) -> Self {
        Self {
            address,
            key: key.filter(|key| !key.is_empty()).map(ApiKey),
            model,
        }
    }

    /// The model as a request names it. What `can_wait` asks OpenRouter for the
    /// cheapest line of the SAME model (#1213): Google sells `flex` at half the
    /// price, and with no room there OpenRouter takes the ordinary line itself.
    pub(crate) fn line(&self, can_wait: bool) -> Cow<'_, str> {
        // A model with a colon names its line already (`:free`).
        if can_wait && self.is_openrouter() && !self.model.contains(':') {
            Cow::Owned(format!("{}:floor", self.model))
        } else {
            Cow::Borrowed(&self.model)
        }
    }

    pub(crate) fn is_openrouter(&self) -> bool {
        host(&self.address).is_some_and(|host| host == "openrouter.ai")
    }

    pub(crate) fn url(&self, path: &str) -> String {
        format!("{}/{path}", self.address.trim_end_matches('/'))
    }

    pub(crate) fn request(&self, client: &Client, method: Method, path: &str) -> RequestBuilder {
        let request = client
            .request(method, self.url(path))
            .header("HTTP-Referer", OUR_PAGE)
            .header("X-Title", OUR_NAME);
        match &self.key {
            Some(key) => request.bearer_auth(&key.0),
            None => request,
        }
    }

    /// Without a key only a server on this computer is asked: a remote one
    /// would refuse, after our question has left.
    pub(crate) fn check_key(&self) -> anyhow::Result<()> {
        anyhow::ensure!(
            self.key.is_some() || is_this_computer(&self.address),
            NO_KEY
        );
        Ok(())
    }
}

impl Default for Provider {
    fn default() -> Self {
        Self::new(
            Self::DEFAULT_ADDRESS.to_string(),
            None,
            Self::DEFAULT_MODEL.to_string(),
        )
    }
}

/// In small letters, an IPv6 address without its brackets.
fn host(address: &str) -> Option<String> {
    let url = reqwest::Url::parse(address).ok()?;
    let host = url.host_str()?.to_ascii_lowercase();
    Some(host.trim_matches(['[', ']']).to_string())
}

fn is_this_computer(address: &str) -> bool {
    host(address).is_some_and(|host| {
        host == "localhost" || host.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
    })
}

/// What the environment says (the deploy writes `/etc/presenter/ai.env`): it
/// wins over what is stored on the settings page.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProviderConfig {
    address: Option<String>,
    key: Option<ApiKey>,
    model: Option<String>,
}

impl ProviderConfig {
    pub fn read(env: &Env) -> Self {
        Self {
            address: env.text("PRESENTER_AI_API_URL"),
            key: env.text("PRESENTER_AI_API_KEY").map(ApiKey),
            model: env.text("PRESENTER_AI_MODEL"),
        }
    }

    pub fn over(&self, stored: Provider) -> Provider {
        Provider {
            address: self.address.clone().unwrap_or(stored.address),
            key: self.key.clone().or(stored.key),
            model: self.model.clone().unwrap_or(stored.model),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn provider(address: &str, key: Option<&str>) -> Provider {
        Provider::new(address.to_string(), key.map(str::to_string), "m".into())
    }

    /// The row the churches' databases hold: the old bundled proxy.
    fn stored() -> Provider {
        Provider::new(
            "http://127.0.0.1:18787/v1".into(),
            Some("stored-key".into()),
            "claude-opus-4-6".into(),
        )
    }

    fn over(stored: Provider, variables: &[(&str, &str)]) -> Provider {
        ProviderConfig::read(&Env::of(variables)).over(stored)
    }

    #[test]
    fn what_the_environment_sets_wins_and_the_rest_stays() {
        let address = [("PRESENTER_AI_API_URL", Provider::DEFAULT_ADDRESS)];
        assert_eq!(
            over(stored(), &address),
            Provider {
                address: Provider::DEFAULT_ADDRESS.into(),
                ..stored()
            }
        );
        let key_and_model = [
            ("PRESENTER_AI_API_KEY", "sk-or-secret"),
            ("PRESENTER_AI_MODEL", "google/gemini-3.8-flash"),
        ];
        assert_eq!(
            over(stored(), &key_and_model),
            Provider {
                address: stored().address,
                ..provider("", Some("sk-or-secret"))
            }
            .with_model("google/gemini-3.8-flash")
        );
        assert_eq!(over(stored(), &[]), stored());
        let empty = [
            ("PRESENTER_AI_API_URL", ""),
            ("PRESENTER_AI_API_KEY", ""),
            ("PRESENTER_AI_MODEL", ""),
        ];
        assert_eq!(over(stored(), &empty), stored());
        assert_eq!(over(Provider::default(), &empty), Provider::default());
    }

    impl Provider {
        fn with_model(self, model: &str) -> Self {
            Self {
                model: model.to_string(),
                ..self
            }
        }
    }

    #[test]
    fn the_defaults_are_openrouter_and_the_owners_model() {
        let default = Provider::default();
        assert_eq!(default.address, "https://openrouter.ai/api/v1");
        assert_eq!(default.key, None);
        assert_eq!(default.model, "google/gemini-3.8-flash");
    }

    #[test]
    fn without_a_key_only_this_computer_is_asked() {
        for remote in [
            Provider::DEFAULT_ADDRESS,
            "https://api.example.com/v1",
            "not an address",
        ] {
            let refused = provider(remote, None).check_key().unwrap_err();
            assert_eq!(refused.to_string(), NO_KEY, "{remote}");
            assert!(provider(remote, Some("")).check_key().is_err(), "{remote}");
        }
        for here in [
            "http://127.0.0.1:18787/v1",
            "http://localhost:8080/v1",
            "http://LOCALHOST/v1",
            "http://[::1]:8080/v1",
        ] {
            assert!(provider(here, None).check_key().is_ok(), "{here}");
        }
        let keyed = provider(Provider::DEFAULT_ADDRESS, Some("sk-or-test"));
        assert!(keyed.check_key().is_ok());
    }

    #[test]
    fn a_printed_provider_does_not_show_its_key() {
        let printed = format!("{:?}", provider("http://a", Some("sk-or-secret")));
        assert!(!printed.contains("secret"), "{printed}");
    }

    #[test]
    fn the_address_may_end_with_a_slash() {
        for address in ["http://a/v1", "http://a/v1/"] {
            assert_eq!(provider(address, None).url("models"), "http://a/v1/models");
        }
    }
}
