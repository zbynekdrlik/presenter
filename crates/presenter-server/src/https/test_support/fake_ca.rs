//! An ACME server (RFC 8555), ported from fohmixer's `acme/double.rs`. It
//! checks what a CA checks: each request's signature, nonce and URL, the TXT
//! record in public DNS (its CNAMEs followed), and the CSR, which it really
//! signs. It also has renewal information (RFC 9773) and can refuse, rate-limit
//! or hang.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use serde_json::{json, Value};

use super::fake_dns::FakeDns;
use super::{now, TestCa, DAY};

const PROBLEM: &str = "urn:ietf:params:acme:error:";

#[derive(Clone)]
pub(in crate::https) struct FakeCa(Arc<Mutex<Ca>>);

pub(in crate::https) struct Ca {
    base: String,
    dns: FakeDns,
    pub(in crate::https) test_ca: TestCa,
    /// The certificates' lifetime in days.
    pub(in crate::https) days: i64,
    /// The next orders are refused: (status, problem type, `Retry-After`).
    pub(in crate::https) refuse_orders: Option<(u16, &'static str, Option<&'static str>)>,
    /// The check of a record fails although the record is right.
    pub(in crate::https) refuse_checks: bool,
    /// A new order never gets an answer.
    pub(in crate::https) hang_orders: bool,
    /// The suggested renewal window (RFC 3339); `None` = 404.
    pub(in crate::https) window: Option<(String, String)>,
    /// Whether the directory names the renewal information at all.
    pub(in crate::https) has_ari: bool,
    /// The directory's whole answer, as it is sent.
    pub(in crate::https) directory_body: Option<String>,
    /// Another newNonce URL in the directory.
    pub(in crate::https) new_nonce: Option<String>,
    /// `Retry-After` on every answer.
    pub(in crate::https) retry_after: Option<&'static str>,
    /// The renewal information never gets an answer.
    pub(in crate::https) hang_ari: bool,
    /// Every request, without the base URL.
    pub(in crate::https) requests: Vec<String>,
    pub(in crate::https) new_accounts: Vec<Value>,
    /// The payload of every order.
    pub(in crate::https) orders: Vec<Value>,
    /// Account URL → its public key and the key's thumbprint.
    accounts: BTreeMap<String, (Vec<u8>, String)>,
    deactivated: BTreeSet<String>,
    nonces: BTreeSet<String>,
    next: u64,
    by_id: BTreeMap<u64, OrderState>,
}

/// An order and its one authorization, under the same id.
struct OrderState {
    name: String,
    account: String,
    replaces: Option<Value>,
    /// `pending`, `valid` or `invalid`.
    authorization: &'static str,
    certificate: Option<String>,
}

impl FakeCa {
    /// Start it: itself and its directory URL.
    pub(in crate::https) async fn start(dns: &FakeDns) -> (Self, String) {
        let ca = Self(Arc::new(Mutex::new(Ca {
            base: String::new(),
            dns: dns.clone(),
            test_ca: TestCa::new(),
            days: 90,
            refuse_orders: None,
            refuse_checks: false,
            hang_orders: false,
            window: None,
            has_ari: true,
            new_nonce: None,
            directory_body: None,
            retry_after: None,
            hang_ari: false,
            deactivated: BTreeSet::new(),
            requests: Vec::new(),
            new_accounts: Vec::new(),
            orders: Vec::new(),
            accounts: BTreeMap::new(),
            nonces: BTreeSet::new(),
            next: 0,
            by_id: BTreeMap::new(),
        })));
        let app = Router::new()
            .route("/directory", get(directory))
            .route("/new-nonce", get(new_nonce))
            .route("/ari/{id}", get(renewal_info))
            .route("/{*path}", post(signed))
            .with_state(ca.clone());
        let base = format!("http://{}", super::serve(app).await);
        ca.with(|ca| ca.base.clone_from(&base));
        (ca, format!("{base}/directory"))
    }

    pub(in crate::https) fn base(&self) -> String {
        self.with(|ca| ca.base.clone())
    }

    pub(in crate::https) fn with<T>(&self, change: impl FnOnce(&mut Ca) -> T) -> T {
        change(&mut self.0.lock().expect("ca"))
    }

    /// The accounts of today answer as Let's Encrypt's deactivated ones do.
    pub(in crate::https) fn deactivate_accounts(&self) {
        self.with(|ca| ca.deactivated = ca.accounts.keys().cloned().collect());
    }

    pub(in crate::https) fn forget_accounts(&self) {
        self.with(|ca| ca.accounts.clear());
    }
}

impl Ca {
    fn id(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    fn nonce(&mut self) -> HeaderValue {
        let nonce = format!("nonce-{}", self.id());
        self.nonces.insert(nonce.clone());
        HeaderValue::from_str(&nonce).expect("nonce")
    }

    fn order_json(&self, id: u64) -> Value {
        let (order, base) = (&self.by_id[&id], &self.base);
        let status = match (&order.certificate, order.authorization) {
            (Some(_), _) => "valid",
            (None, "valid") => "ready",
            (None, other) => other,
        };
        let mut body = json!({
            "status": status,
            "identifiers": [{ "type": "dns", "value": order.name }],
            "authorizations": [format!("{base}/authz/{id}")],
            "finalize": format!("{base}/finalize/{id}"),
        });
        if order.certificate.is_some() {
            body["certificate"] = json!(format!("{base}/cert/{id}"));
        }
        if let Some(replaces) = &order.replaces {
            body["replaces"] = replaces.clone();
        }
        body
    }

    fn challenge_json(&self, id: u64) -> Value {
        let status = self.by_id[&id].authorization;
        let mut body = json!({
            "type": "dns-01",
            "url": format!("{}/challenge/{id}", self.base),
            "token": format!("token-{id}"),
            "status": status,
        });
        if status == "invalid" {
            body["error"] = json!({
                "type": format!("{PROBLEM}unauthorized"),
                "detail": "Incorrect TXT record",
            });
        }
        body
    }

    /// The TXT record must hold the digest of "<token>.<key thumbprint>".
    fn check_record(&mut self, id: u64) {
        let order = &self.by_id[&id];
        let thumbprint = &self.accounts[&order.account].1;
        let expected = digest(format!("token-{id}.{thumbprint}").as_bytes());
        let seen = self
            .dns
            .resolve_txt(&format!("_acme-challenge.{}", order.name));
        let status = if seen.contains(&expected) && !self.refuse_checks {
            "valid"
        } else {
            "invalid"
        };
        if let Some(order) = self.by_id.get_mut(&id) {
            order.authorization = status;
        }
    }

    fn finalize(&mut self, id: u64, payload: &Value) -> Result<(), String> {
        let csr = decode(payload["csr"].as_str().unwrap_or(""))?;
        let from = now() - 3600;
        let order = self.by_id.get_mut(&id).ok_or("no such order")?;
        if order.authorization != "valid" {
            return Err("the order is not ready".into());
        }
        let to = from + self.days * DAY;
        order.certificate = Some(self.test_ca.sign_csr(&csr, &order.name, from, to)?);
        Ok(())
    }

    /// The account and the payload of a signed request, or why it is refused.
    /// `jwk` = the key of a new account, with its thumbprint.
    fn check(&mut self, url: &str, body: &[u8]) -> Result<Signed, (u16, &'static str, String)> {
        let malformed = |why: String| (400, "malformed", why);
        let jws: Value = serde_json::from_slice(body).map_err(|e| malformed(e.to_string()))?;
        let part = |name: &str| jws[name].as_str().unwrap_or("").to_string();
        let (protected64, payload64) = (part("protected"), part("payload"));
        let protected: Value = serde_json::from_slice(&decode(&protected64).map_err(malformed)?)
            .map_err(|e| malformed(e.to_string()))?;
        if protected["alg"] != "ES256" || protected["url"] != url {
            return Err(malformed(format!("wrong alg or url: {protected}")));
        }
        if !self
            .nonces
            .remove(protected["nonce"].as_str().unwrap_or(""))
        {
            return Err((400, "badNonce", "unknown or used nonce".into()));
        }
        if let Some(kid) = protected["kid"].as_str() {
            if self.deactivated.contains(kid) {
                let why = "Account is not valid, has status \"deactivated\"";
                return Err((403, "unauthorized", why.into()));
            }
        }
        let (account, key, jwk) = match protected["kid"].as_str() {
            Some(kid) => match self.accounts.get(kid) {
                Some((key, _)) => (kid.to_string(), key.clone(), None),
                None => return Err((400, "accountDoesNotExist", "no such account".into())),
            },
            None => {
                let coordinate = |name: &str| protected["jwk"][name].as_str().unwrap_or("");
                let (x, y) = (coordinate("x"), coordinate("y"));
                let mut key = vec![4u8];
                key.extend(decode(x).map_err(malformed)?);
                key.extend(decode(y).map_err(malformed)?);
                let canonical = format!(r#"{{"crv":"P-256","kty":"EC","x":"{x}","y":"{y}"}}"#);
                let thumbprint = digest(canonical.as_bytes());
                let id = self.id();
                let account = format!("{}/account/{id}", self.base);
                (account, key.clone(), Some((key, thumbprint)))
            }
        };
        let signature = decode(&part("signature")).map_err(malformed)?;
        ring::signature::UnparsedPublicKey::new(&ring::signature::ECDSA_P256_SHA256_FIXED, key)
            .verify(format!("{protected64}.{payload64}").as_bytes(), &signature)
            .map_err(|_| malformed("bad signature".into()))?;
        let payload = if payload64.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&decode(&payload64).map_err(malformed)?)
                .map_err(|e| malformed(e.to_string()))?
        };
        Ok(Signed {
            account,
            payload,
            jwk,
        })
    }

    fn answer(&mut self, kind: &str, id: u64, signed: Signed) -> Response {
        let Signed {
            account,
            payload,
            jwk,
        } = signed;
        match kind {
            "new-account" => {
                let Some(key) = jwk else {
                    return problem(400, "malformed", "a new account needs a key");
                };
                assert_eq!(payload["termsOfServiceAgreed"], json!(true));
                self.new_accounts.push(payload);
                self.accounts.insert(account.clone(), key);
                created(account, json!({ "status": "valid" }))
            }
            "new-order" => {
                self.orders.push(payload.clone());
                if let Some((status, kind, retry_after)) = self.refuse_orders {
                    let mut refused = problem(status, kind, "the order is refused");
                    if let Some(wait) = retry_after {
                        let wait = HeaderValue::from_static(wait);
                        refused.headers_mut().insert("retry-after", wait);
                    }
                    return refused;
                }
                let id = self.id();
                let order = OrderState {
                    name: payload["identifiers"][0]["value"]
                        .as_str()
                        .unwrap_or("")
                        .into(),
                    account,
                    replaces: payload.get("replaces").cloned(),
                    authorization: "pending",
                    certificate: None,
                };
                self.by_id.insert(id, order);
                created(format!("{}/order/{id}", self.base), self.order_json(id))
            }
            _ if !self.by_id.contains_key(&id) => problem(404, "malformed", "nothing here"),
            "authz" => Json(json!({
                "identifier": { "type": "dns", "value": self.by_id[&id].name },
                "status": self.by_id[&id].authorization,
                "challenges": [self.challenge_json(id)],
            }))
            .into_response(),
            "challenge" => {
                self.check_record(id);
                // The check is not finished when a real CA answers this.
                let mut body = self.challenge_json(id);
                body["status"] = json!("processing");
                if let Some(body) = body.as_object_mut() {
                    body.remove("error");
                }
                Json(body).into_response()
            }
            "order" => Json(self.order_json(id)).into_response(),
            "finalize" => match self.finalize(id, &payload) {
                Ok(()) => Json(self.order_json(id)).into_response(),
                Err(why) => problem(400, "badCSR", &why),
            },
            "cert" => self.by_id[&id]
                .certificate
                .clone()
                .unwrap_or_default()
                .into_response(),
            other => problem(404, "malformed", other),
        }
    }
}

struct Signed {
    account: String,
    payload: Value,
    jwk: Option<(Vec<u8>, String)>,
}

fn decode(text: &str) -> Result<Vec<u8>, String> {
    URL_SAFE_NO_PAD.decode(text).map_err(|err| err.to_string())
}

fn digest(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(ring::digest::digest(&ring::digest::SHA256, bytes))
}

fn problem(status: u16, kind: &str, detail: &str) -> Response {
    let body = json!({
        "type": format!("{PROBLEM}{kind}"), "detail": detail, "status": status,
    });
    (StatusCode::from_u16(status).expect("status"), Json(body)).into_response()
}

fn created(location: String, body: Value) -> Response {
    (StatusCode::CREATED, [("location", location)], Json(body)).into_response()
}

async fn directory(State(ca): State<FakeCa>) -> Response {
    ca.with(|ca| {
        ca.requests.push("GET directory".into());
        if let Some(body) = &ca.directory_body {
            let json = [("content-type", "application/json")];
            return (json, body.clone()).into_response();
        }
        let url = |path: &str| format!("{}/{path}", ca.base);
        let mut body = json!({
            "newNonce": url("new-nonce"),
            "newAccount": url("new-account"),
            "newOrder": url("new-order"),
        });
        if ca.has_ari {
            body["renewalInfo"] = json!(url("ari"));
        }
        if let Some(new_nonce) = &ca.new_nonce {
            body["newNonce"] = json!(new_nonce);
        }
        Json(body).into_response()
    })
}

async fn new_nonce(State(ca): State<FakeCa>) -> Response {
    let nonce = ca.with(Ca::nonce);
    ([("replay-nonce", nonce)], "").into_response()
}

async fn renewal_info(State(ca): State<FakeCa>, Path(id): Path<String>) -> Response {
    ca.with(|ca| ca.requests.push("GET ari".into()));
    if ca.with(|ca| ca.hang_ari) {
        std::future::pending::<()>().await;
    }
    ca.with(|ca| {
        assert!(id.contains('.'), "<key id>.<serial>: {id}");
        match &ca.window {
            Some((start, end)) => {
                let body = json!({ "suggestedWindow": { "start": start, "end": end } });
                let wait = ca.retry_after.unwrap_or("21600");
                ([("retry-after", wait)], Json(body)).into_response()
            }
            None => problem(404, "malformed", "no such certificate"),
        }
    })
}

/// Every signed request: `/<kind>` or `/<kind>/<id>`.
async fn signed(State(ca): State<FakeCa>, Path(path): Path<String>, body: Bytes) -> Response {
    let (kind, id) = path.split_once('/').unwrap_or((path.as_str(), "0"));
    if kind == "new-order" && ca.with(|ca| ca.hang_orders) {
        std::future::pending::<()>().await;
    }
    ca.with(|ca| {
        ca.requests.push(format!("POST {kind}"));
        let url = format!("{}/{path}", ca.base);
        let mut response = match ca.check(&url, &body) {
            Ok(signed) => ca.answer(kind, id.parse().unwrap_or(0), signed),
            Err((status, kind, why)) => problem(status, kind, &why),
        };
        let nonce = ca.nonce();
        response.headers_mut().insert("replay-nonce", nonce);
        if let Some(wait) = ca.retry_after {
            let wait = HeaderValue::from_static(wait);
            response.headers_mut().insert("retry-after", wait);
        }
        response
    })
}
