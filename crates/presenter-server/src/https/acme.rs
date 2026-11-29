//! One attempt to get a certificate (#1011): ACME (RFC 8555) with a DNS-01
//! challenge. WHEN to attempt is `keeper`'s.
//!
//! The order of the steps keeps the CA out of our own problems: the CNAMEs are
//! followed, the zone is found and an interrupted attempt's record is removed
//! before the CA hears anything, and the CA checks the record only once public
//! DNS shows it. Our records are removed afterwards whatever happened.

use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use axum::http::header::RETRY_AFTER;
use axum::http::{HeaderValue, Request, Response};
use bytes::Bytes;
use instant_acme::{
    Account, AccountBuilder, AuthorizationStatus, BodyWrapper, BytesResponse,
    CertificateIdentifier, ChallengeType, HttpClient, Identifier, NewAccount, NewOrder, Order,
    OrderStatus, RetryPolicy, SuggestedWindow,
};
use serde_json::Value;
use tokio::time::timeout;

use super::cert::Certificate;
use super::config::{is_loopback_http, is_request_url, HttpsConfig, Secret};
use super::dns01::{Dns01, Zone};
use super::doh::{http_error, Doh, Propagation};
use super::store::{Store, StoredAccount};
use super::LOG_TARGET;

/// The longest one HTTP request to the CA, Cloudflare or a resolver may take.
const REQUEST_LIMIT: Duration = Duration::from_secs(30);
/// How long the CA's check, then its certificate, are each waited for.
const CA_WAIT: Duration = Duration::from_secs(120);
/// The whole order, far beyond a slow one that works.
const ORDER_LIMIT: Duration = Duration::from_secs(15 * 60);
/// The removal of our records after the order.
const CLEANUP_LIMIT: Duration = Duration::from_secs(120);

/// The longest `Retry-After` passed on: instant-acme adds it to the clock,
/// and a huge one overflows (a panic).
const LONGEST_RETRY_AFTER: u64 = 7 * 24 * 60 * 60;

const ACCOUNT_GONE: &str = "urn:ietf:params:acme:error:accountDoesNotExist";
const UNAUTHORIZED: &str = "urn:ietf:params:acme:error:unauthorized";

/// The HTTP client of everything here.
pub(super) fn http_client(directory: &str) -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .timeout(REQUEST_LIMIT)
        .connect_timeout(Duration::from_secs(10))
        .redirect(reqwest::redirect::Policy::none())
        // A test CA on this machine is the only plain http there is.
        .https_only(!is_loopback_http(directory))
        .build()
        .map_err(|err| format!("no HTTP client: {}", http_error(err)))
}

/// Why an attempt failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Failure {
    pub(super) reason: String,
    /// The CA refused or checked something, so its limits count this attempt.
    pub(super) counted_by_ca: bool,
    /// Seconds the CA asked us to wait (`Retry-After`).
    pub(super) retry_after: Option<u64>,
}

impl Failure {
    /// The CA has not counted anything: DNS, the network, our own disk.
    fn before_ca(reason: String) -> Self {
        Self {
            reason,
            counted_by_ca: false,
            retry_after: None,
        }
    }

    fn at_ca(reason: String) -> Self {
        Self {
            reason,
            counted_by_ca: true,
            retry_after: None,
        }
    }

    /// An ACME error; one that is the CA's answer is always counted.
    fn acme(step: &str, err: &instant_acme::Error, counted: bool) -> Self {
        Self {
            reason: format!("{step}: {err}"),
            counted_by_ca: counted || matches!(err, instant_acme::Error::Api(_)),
            retry_after: None,
        }
    }
}

/// Everything one attempt needs.
#[derive(Clone)]
pub(super) struct AcmeClient {
    name: String,
    directory: String,
    contact: Option<Secret>,
    /// Hidden in every log line.
    secrets: Vec<Secret>,
    http: reqwest::Client,
    dns: Arc<dyn Dns01>,
    doh: Doh,
    store: Store,
    propagation: Propagation,
    order_limit: Duration,
    /// Seconds of the CA's last `Retry-After` on an error answer (0 = none).
    retry_after: Arc<AtomicU64>,
}

impl AcmeClient {
    pub(super) fn new(
        config: &HttpsConfig,
        http: reqwest::Client,
        dns: Box<dyn Dns01>,
        doh: Doh,
    ) -> Self {
        Self {
            name: config.name.clone(),
            directory: config.directory.clone(),
            contact: config.contact.clone(),
            secrets: config.secrets(),
            http,
            dns: Arc::from(dns),
            doh,
            store: Store::new(&config.dir),
            propagation: Propagation::default(),
            order_limit: ORDER_LIMIT,
            retry_after: Arc::default(),
        }
    }

    /// Short waits (tests).
    #[cfg(test)]
    pub(super) fn with_waits(mut self, propagation: Propagation, order_limit: Duration) -> Self {
        self.propagation = propagation;
        self.order_limit = order_limit;
        self
    }

    /// Get a certificate; `replaces` = the one it renews. Nothing is stored.
    pub(super) async fn obtain(
        &self,
        replaces: Option<CertificateIdentifier<'static>>,
    ) -> Result<Certificate, Failure> {
        self.retry_after.store(0, Ordering::Relaxed);
        let challenge = format!("_acme-challenge.{}", self.name);
        let record = self
            .doh
            .follow(&challenge)
            .await
            .map_err(Failure::before_ca)?;
        let zone = self.find_zone(&challenge, &record).await?;
        tracing::info!(target: LOG_TARGET, %record, zone = %zone.name, "getting a certificate");
        // What an interrupted attempt left behind.
        self.dns
            .remove_own(&zone, &record)
            .await
            .map_err(Failure::before_ca)?;
        let order = timeout(self.order_limit, self.order(&zone, &record, replaces)).await;
        // A reply that got lost may still have created a record, and a cut-off
        // order has no list of its own: so remove by looking.
        let removed = timeout(CLEANUP_LIMIT, self.dns.remove_own(&zone, &record)).await;
        if let Err(error) = removed.unwrap_or_else(|_| Err("it took too long".to_string())) {
            let error = redact(&error, &self.secrets);
            tracing::warn!(target: LOG_TARGET, %record, %error, "our challenge record stays until the next attempt");
        }
        let cut_off = || Err(Failure::at_ca("the order did not end in time".to_string()));
        order.unwrap_or_else(|_| cut_off()).map_err(|mut failure| {
            failure.retry_after = match self.retry_after.load(Ordering::Relaxed) {
                0 => None,
                seconds => Some(seconds),
            };
            failure
        })
    }

    async fn find_zone(&self, challenge: &str, record: &str) -> Result<Zone, Failure> {
        let zone = self.dns.find_zone(record).await;
        zone.map_err(Failure::before_ca)?.ok_or_else(|| {
            let why = if challenge == record {
                format!("{challenge} is not a CNAME, so the record would go there")
            } else {
                format!("{challenge} is a CNAME to it")
            };
            Failure::before_ca(format!(
                "the DNS token sees no zone that holds {record} \
                 (it needs Zone Read and DNS Edit on that zone); {why}"
            ))
        })
    }

    async fn order(
        &self,
        zone: &Zone,
        record: &str,
        replaces: Option<CertificateIdentifier<'static>>,
    ) -> Result<Certificate, Failure> {
        let account = self.account().await?;
        let mut order = self.new_order(&account, replaces).await?;
        self.authorize(&mut order, zone, record).await?;
        let wait = RetryPolicy::new().timeout(CA_WAIT);
        let key = order
            .finalize()
            .await
            .map_err(|err| Failure::acme("finishing the order", &err, true))?;
        // The CA's DEFAULT chain, never an alternate: it ends at the oldest
        // root, the only one an iOS 12 device trusts.
        let chain = order
            .poll_certificate(&wait)
            .await
            .map_err(|err| Failure::acme("waiting for the certificate", &err, true))?;
        Certificate::parse(format!("{key}{chain}"), &self.name)
            .map_err(|reason| Failure::at_ca(format!("the CA's certificate: {reason}")))
    }

    async fn new_order(
        &self,
        account: &Account,
        replaces: Option<CertificateIdentifier<'static>>,
    ) -> Result<Order, Failure> {
        let identifiers = [Identifier::Dns(self.name.clone())];
        let mut order = NewOrder::new(&identifiers);
        if let Some(replaces) = replaces {
            order = order.replaces(replaces);
        }
        account
            .new_order(&order)
            .await
            .map_err(|err| self.refused(&err))
    }

    /// A refused order. An account that can never work again is put aside, so
    /// the next attempt makes a new one; any other refusal leaves it alone.
    fn refused(&self, err: &instant_acme::Error) -> Failure {
        let mut failure = Failure::acme("making the order", err, false);
        if account_is_lost(err) {
            if let Err(why) = self.replace_account() {
                failure.reason = format!("{}; {why}", failure.reason);
            }
        }
        failure
    }

    /// Put the account aside; `Err` = it stays, and what a person can do.
    fn replace_account(&self) -> Result<(), String> {
        match self.store.set_account_aside() {
            Ok(true) => {
                tracing::warn!(target: LOG_TARGET, "the ACME account cannot be used and was put aside: a new one is made");
                Ok(())
            }
            Ok(false) => Err(
                "another account was put aside in the last 24 h, so account.json stays \
                 (see the runbook)"
                    .to_string(),
            ),
            Err(err) => Err(format!("account.json could not be put aside: {err}")),
        }
    }

    async fn authorize(&self, order: &mut Order, zone: &Zone, record: &str) -> Result<(), Failure> {
        let mut authorizations = order.authorizations();
        while let Some(authorization) = authorizations.next().await {
            let mut authorization = authorization
                .map_err(|err| Failure::acme("reading the authorization", &err, false))?;
            match authorization.status {
                AuthorizationStatus::Pending => {}
                // The CA still holds an earlier check: no new record is needed.
                AuthorizationStatus::Valid => continue,
                ref other => {
                    return Err(Failure::at_ca(format!("the authorization is {other:?}")));
                }
            }
            let mut challenge = authorization
                .challenge(ChallengeType::Dns01)
                .ok_or_else(|| Failure::at_ca("the CA offers no DNS-01 check".to_string()))?;
            let value = challenge.key_authorization().dns_value();
            self.dns
                .publish(zone, record, &value)
                .await
                .map_err(Failure::before_ca)?;
            self.propagation
                .wait(&self.doh, record, &value)
                .await
                .map_err(Failure::before_ca)?;
            challenge
                .set_ready()
                .await
                .map_err(|err| Failure::acme("starting the CA's check", &err, true))?;
        }
        let status = order
            .poll_ready(&RetryPolicy::new().timeout(CA_WAIT))
            .await
            .map_err(|err| Failure::acme("the CA's check of the TXT record", &err, true))?;
        if status == OrderStatus::Ready {
            return Ok(());
        }
        let why = refusal(order).await;
        Err(Failure::at_ca(format!(
            "the CA did not accept the TXT record: {why}"
        )))
    }

    /// The stored account, else a new one (stored at once).
    async fn account(&self) -> Result<Account, Failure> {
        let disk = |err: std::io::Error| Failure::before_ca(format!("the ACME account: {err}"));
        match self.store.account(&self.directory).map_err(disk)? {
            StoredAccount::Missing => {}
            StoredAccount::Unusable => self.replace_account().map_err(|why| {
                Failure::before_ca(format!("the stored ACME account cannot be used; {why}"))
            })?,
            StoredAccount::Usable(credentials) => {
                return self
                    .builder()
                    .from_credentials(*credentials)
                    .await
                    .map_err(|err| self.unopened(&err));
            }
        }
        let contact = self
            .contact
            .as_ref()
            .map(|contact| format!("mailto:{}", contact.expose()));
        let contact: Vec<&str> = contact.iter().map(String::as_str).collect();
        let account = NewAccount {
            contact: &contact,
            terms_of_service_agreed: true,
            only_return_existing: false,
        };
        let (account, credentials) = self
            .builder()
            .create(&account, self.directory.clone(), None)
            .await
            .map_err(|err| Failure::acme("making the ACME account", &err, false))?;
        self.store.save_account(&credentials).map_err(disk)?;
        tracing::info!(target: LOG_TARGET, directory = %self.directory, "a new ACME account");
        Ok(account)
    }

    fn unopened(&self, err: &instant_acme::Error) -> Failure {
        let mut failure = Failure::acme("opening the ACME account", err, false);
        // The key in the file is no key.
        if matches!(err, instant_acme::Error::KeyRejected) {
            if let Err(why) = self.replace_account() {
                failure.reason = format!("{}; {why}", failure.reason);
            }
        }
        failure
    }

    /// When the CA suggests to renew `certificate` (RFC 9773). `Ok(None)` = not
    /// known: no account yet, or the CA has no such information.
    pub(super) async fn renewal_window(
        &self,
        certificate: &CertificateIdentifier<'_>,
    ) -> Result<Option<SuggestedWindow>, String> {
        let account = self.store.account(&self.directory);
        let StoredAccount::Usable(credentials) = account.map_err(|err| err.to_string())? else {
            return Ok(None);
        };
        let asked = async {
            let account = self.builder().from_credentials(*credentials).await?;
            account.renewal_info(certificate).await
        };
        match asked.await {
            Ok((info, _)) => Ok(Some(info.suggested_window)),
            Err(instant_acme::Error::Unsupported(_)) => Ok(None),
            Err(err) => Err(err.to_string()),
        }
    }

    /// Files of the account that stay open to other users.
    pub(super) fn open_files(&self) -> Option<String> {
        self.store.open_files()
    }

    fn builder(&self) -> AccountBuilder {
        Account::builder_with_http(Box::new(CaHttp {
            http: self.http.clone(),
            retry_after: Arc::clone(&self.retry_after),
            directory: self.directory.clone(),
        }))
    }
}

/// `text` without the secrets, on one line, at most 400 characters: what the CA
/// or Cloudflare says ends up on `/healthz`.
pub(super) fn redact(text: &str, secrets: &[Secret]) -> String {
    let text = secrets.iter().fold(text.to_string(), |text, secret| {
        text.replace(secret.expose(), "<hidden>")
    });
    text.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(400)
        .collect()
}

/// Whether the account can never be used again: unknown to the CA, or
/// deactivated. Let's Encrypt says the latter only in the text of an
/// `unauthorized` (boulder `wfe2/verify.go`: `Account is not valid, has status
/// "deactivated"`). Any other `unauthorized` is about the request. A REVOKED
/// account is the CA's own decision, so it is left to a person.
fn account_is_lost(err: &instant_acme::Error) -> bool {
    let instant_acme::Error::Api(problem) = err else {
        return false;
    };
    let says_deactivated = || {
        let detail = problem.detail.as_deref().unwrap_or("");
        detail.contains("Account is not valid") && detail.contains("deactivated")
    };
    match problem.r#type.as_deref() {
        Some(ACCOUNT_GONE) => true,
        Some(UNAUTHORIZED) => says_deactivated(),
        _ => false,
    }
}

/// Why the CA's check failed, from its authorizations.
async fn refusal(order: &mut Order) -> String {
    let mut authorizations = order.authorizations();
    while let Some(Ok(mut authorization)) = authorizations.next().await {
        let Ok(state) = authorization.refresh().await else {
            continue;
        };
        if let Some(error) = state.challenges.iter().find_map(|c| c.error.as_ref()) {
            return error.to_string();
        }
    }
    "no reason given".to_string()
}

/// `instant-acme` over our reqwest client, which has time limits. It also keeps
/// the `Retry-After` of an error answer, which `instant-acme` drops, and
/// refuses or limits what `instant-acme` would panic on.
struct CaHttp {
    http: reqwest::Client,
    retry_after: Arc<AtomicU64>,
    /// The directory URL: its answer is checked strictly.
    directory: String,
}

impl HttpClient for CaHttp {
    fn request(
        &self,
        request: Request<BodyWrapper<Bytes>>,
    ) -> Pin<Box<dyn Future<Output = Result<BytesResponse, instant_acme::Error>> + Send>> {
        let (http, retry_after) = (self.http.clone(), Arc::clone(&self.retry_after));
        let directory = self.directory.parse::<axum::http::Uri>().ok();
        Box::pin(async move {
            let other = |err| instant_acme::Error::Other(http_error(err).into());
            let (parts, body) = request.into_parts();
            let is_directory =
                parts.method == axum::http::Method::GET && Some(&parts.uri) == directory.as_ref();
            let body = axum::body::to_bytes(axum::body::Body::new(body), usize::MAX)
                .await
                .map_err(|err| instant_acme::Error::Other(err.into()))?;
            let response = http
                .request(parts.method, parts.uri.to_string())
                .headers(parts.headers)
                .body(body)
                .send()
                .await
                .map_err(other)?;
            let status = response.status();
            let mut headers = response.headers().clone();
            let wait = headers
                .get(RETRY_AFTER)
                .and_then(|value| value.to_str().ok())
                .and_then(|value| retry_after_secs(value, chrono::Utc::now().timestamp()));
            if let Some(wait) = wait {
                let wait = wait.min(LONGEST_RETRY_AFTER);
                headers.insert(RETRY_AFTER, HeaderValue::from(wait));
                if status.is_client_error() || status.is_server_error() {
                    retry_after.store(wait, Ordering::Relaxed);
                }
            }
            let body = response.bytes().await.map_err(other)?;
            let checked = match is_directory {
                true => check_directory(&body),
                false => check_other(&body),
            };
            checked.map_err(|why| instant_acme::Error::Other(why.into()))?;
            let mut answer = Response::new(());
            *answer.status_mut() = status;
            *answer.headers_mut() = headers;
            let (parts, ()) = answer.into_parts();
            Ok(BytesResponse {
                parts,
                body: Box::new(body),
            })
        })
    }
}

/// The directory answer: only a plain JSON object with a newNonce, every URL
/// in it usable. serde reads instant-acme's directory from an array too, and
/// skips a field `serde_json::Value` cannot hold (`1e999`): both would reach its
/// `.expect` on the newNonce URL (a panic, which aborts the server).
fn check_directory(body: &[u8]) -> Result<(), String> {
    let answer: serde_json::Map<String, Value> = serde_json::from_slice(body)
        .map_err(|_| "the CA's directory is not a plain JSON object".to_string())?;
    if !answer.get("newNonce").is_some_and(Value::is_string) {
        return Err("the CA's directory has no newNonce URL".to_string());
    }
    check_urls(&answer)
}

/// Any other answer that looks like a directory is checked the same way.
fn check_other(body: &[u8]) -> Result<(), String> {
    match serde_json::from_slice(body) {
        Ok(Value::Object(answer)) if answer.contains_key("newNonce") => check_urls(&answer),
        _ => Ok(()),
    }
}

fn check_urls(answer: &serde_json::Map<String, Value>) -> Result<(), String> {
    for (key, value) in answer {
        if value.as_str().is_some_and(|url| !is_request_url(url)) {
            return Err(format!("the CA's directory has an unusable {key} URL"));
        }
    }
    Ok(())
}

/// `Retry-After` (seconds or an HTTP date) as seconds from `now`.
fn retry_after_secs(value: &str, now: i64) -> Option<u64> {
    let value = value.trim();
    value.parse().ok().or_else(|| {
        let at = chrono::DateTime::parse_from_rfc2822(value).ok()?;
        u64::try_from(at.timestamp() - now).ok()
    })
}

#[cfg(test)]
mod tests;
