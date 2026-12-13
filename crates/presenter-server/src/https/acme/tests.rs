//! One attempt against the fake CA, Cloudflare and public DNS.

use super::super::test_support::fake_ca::FakeCa;
use super::super::test_support::fake_cloudflare::{FakeCloudflare, TOKEN};
use super::super::test_support::fake_dns::FakeDns;
use super::super::test_support::{now, DAY, NAME};
use super::*;
use crate::https::dns01::Cloudflare;

const CHALLENGE: &str = "_acme-challenge.app.example.org";
const DELEGATED: &str = "app.acme.example.net";
const CONTACT: &str = "admin@example.org";

struct World {
    dns: FakeDns,
    api: FakeCloudflare,
    ca: FakeCa,
    client: AcmeClient,
    dir: tempfile::TempDir,
}

/// Everything, with a token that sees only `zones`.
async fn world(zones: &[&str]) -> World {
    world_limited(zones, Duration::from_secs(20)).await
}

async fn world_limited(zones: &[&str], order_limit: Duration) -> World {
    let dns = FakeDns::default();
    let api = FakeCloudflare::new(&dns, zones);
    let (ca, directory) = FakeCa::start(&dns).await;
    let dir = tempfile::tempdir().expect("dir");
    let config = HttpsConfig {
        name: NAME.into(),
        port: 0,
        bind: None,
        proxy: crate::https::proxy::ProxyProtocol::Off,
        dir: dir.path().join("ca"),
        token: Some(Secret::new(TOKEN)),
        contact: Some(Secret::new(CONTACT)),
        directory,
    };
    let http = http_client(&config.directory).expect("client");
    let (follow, check) = dns.start().await;
    let cloudflare = Cloudflare::at(
        http.clone(),
        &api.start().await,
        Secret::new(TOKEN),
        &config.name,
    );
    let doh = Doh::at(http.clone(), &follow, &check);
    let waits = Propagation {
        first: Duration::ZERO,
        every: Duration::from_millis(10),
        looks: 3,
    };
    let client =
        AcmeClient::new(&config, http, Box::new(cloudflare), doh).with_waits(waits, order_limit);
    World {
        dns,
        api,
        ca,
        client,
        dir,
    }
}

impl World {
    async fn failure(&self) -> Failure {
        self.client.obtain(None).await.expect_err("refused")
    }

    fn posts(&self) -> Vec<String> {
        let posts = |call: &String| call.starts_with("POST");
        self.api.calls().into_iter().filter(posts).collect()
    }

    fn asked_ca(&self) -> Vec<String> {
        self.ca.with(|ca| ca.requests.clone())
    }
}

#[tokio::test]
async fn a_direct_challenge_gets_a_certificate_and_leaves_no_record() {
    let world = world(&["example.org"]).await;
    let certificate = world.client.obtain(None).await.expect("certificate");
    assert_eq!(certificate.info.root, "presenter test CA");
    let left = certificate.info.not_after - now();
    assert!((89 * DAY..=90 * DAY).contains(&left), "{left}");
    assert_eq!(certificate.pem().matches("BEGIN CERTIFICATE").count(), 2);
    let posts = world.posts();
    assert_eq!(posts, ["POST /zones/zone-id-of-example.org/dns_records"]);
    assert!(world.dns.txt_at(CHALLENGE).is_empty());
    let contact = world.ca.with(|ca| ca.new_accounts[0]["contact"].clone());
    assert_eq!(contact, serde_json::json!([format!("mailto:{CONTACT}")]));
}

#[tokio::test]
async fn a_delegated_challenge_only_touches_the_target_and_its_zone() {
    // The token does not see the public name's own zone at all.
    let world = world(&["acme.example.net"]).await;
    world.dns.cname(CHALLENGE, DELEGATED);
    // A leftover of an interrupted attempt, and a record that is not ours.
    let zone = world.client.dns.find_zone(DELEGATED).await;
    let zone = zone.expect("ok").expect("zone");
    let publish = world.client.dns.publish(&zone, DELEGATED, "old");
    publish.await.expect("leftover");
    world.api.add_foreign(DELEGATED, "foreign", None);
    let certificate = world.client.obtain(None).await;
    assert!(certificate.is_ok(), "{certificate:?}");
    assert_eq!(world.dns.txt_at(DELEGATED), ["foreign"]);
    assert!(world.dns.txt_at(CHALLENGE).is_empty());
    for call in world.api.calls() {
        assert!(!call.contains("example.org"), "{call}");
    }
    assert_eq!(world.dns.asked_check(), 1, "seen at the target");
}

#[tokio::test]
async fn a_target_the_token_cannot_see_is_named_before_the_ca_is_asked() {
    let world = world(&["example.org"]).await;
    world.dns.cname(CHALLENGE, DELEGATED);
    let failure = world.failure().await;
    assert_eq!(
        failure,
        Failure::before_ca(format!(
            "the DNS token sees no zone that holds {DELEGATED} (it needs Zone Read \
             and DNS Edit on that zone); {CHALLENGE} is a CNAME to it"
        ))
    );
    assert!(world.asked_ca().is_empty());
    assert!(world.posts().is_empty());
}

#[tokio::test]
async fn a_missing_delegation_says_there_is_no_cname() {
    let world = world(&["acme.example.net"]).await;
    let failure = world.failure().await;
    assert!(!failure.counted_by_ca);
    assert!(
        failure.reason.ends_with(&format!(
            "{CHALLENGE} is not a CNAME, so the record would go there"
        )),
        "{failure:?}"
    );
    assert!(world.asked_ca().is_empty());
}

#[tokio::test]
async fn a_loop_an_empty_target_and_dns_errors_never_reach_cloudflare_or_the_ca() {
    let world = world(&["example.org"]).await;
    world.dns.cname(CHALLENGE, "a.example.net");
    world.dns.cname("a.example.net", CHALLENGE);
    assert!(world.failure().await.reason.contains("form a loop"));
    world.dns.cname(CHALLENGE, ".");
    assert!(world.failure().await.reason.contains("no usable target"));
    world.dns.fail_with(Some(2));
    let failure = world.failure().await;
    assert!(failure.reason.contains("DNS error code 2"), "{failure:?}");
    assert!(!failure.counted_by_ca);
    assert!(world.asked_ca().is_empty());
    assert!(world.api.calls().is_empty());
}

#[tokio::test]
async fn a_record_public_dns_never_shows_is_removed_and_the_ca_never_checks() {
    let world = world(&["example.org"]).await;
    world.dns.hide_txt(true);
    let failure = world.failure().await;
    assert_eq!(
        failure,
        Failure::before_ca(format!(
            "public DNS does not show the TXT record at {CHALLENGE}"
        ))
    );
    assert!(!world.asked_ca().contains(&"POST challenge".to_string()));
    assert!(world.dns.txt_at(CHALLENGE).is_empty(), "removed");
}

#[tokio::test]
async fn a_lost_reply_still_gets_its_record_removed() {
    let world = world(&["example.org"]).await;
    world.api.lose_post_replies();
    let failure = world.failure().await;
    assert!(failure.reason.ends_with("the reply got lost (code 1001)"));
    assert!(!failure.counted_by_ca);
    assert_eq!(world.posts().len(), 1);
    assert!(world.dns.txt_at(CHALLENGE).is_empty());
}

#[tokio::test]
async fn a_refused_check_gives_the_cas_reason_and_counts() {
    let world = world(&["example.org"]).await;
    world.ca.with(|ca| ca.refuse_checks = true);
    let failure = world.failure().await;
    assert!(failure.counted_by_ca);
    assert!(
        failure.reason.contains("Incorrect TXT record"),
        "{failure:?}"
    );
    assert!(world.dns.txt_at(CHALLENGE).is_empty(), "removed");
}

#[tokio::test]
async fn a_rate_limit_keeps_its_retry_after() {
    let world = world(&["example.org"]).await;
    let limit = |wait| Some((429, "rateLimited", wait));
    world.ca.with(|ca| ca.refuse_orders = limit(Some("7200")));
    let failure = world.failure().await;
    assert_eq!(
        (failure.counted_by_ca, failure.retry_after),
        (true, Some(7200))
    );
    assert!(failure.reason.contains("rateLimited"), "{failure:?}");
    // The next attempt does not inherit it.
    world.ca.with(|ca| ca.refuse_orders = limit(None));
    assert_eq!(world.failure().await.retry_after, None);
    assert!(world.posts().is_empty(), "no record for a refused order");
}

#[test]
fn a_retry_after_is_seconds_or_a_date() {
    assert_eq!(retry_after_secs(" 120 ", 0), Some(120));
    let date = "Fri, 15 Jan 2027 08:10:00 GMT";
    assert_eq!(retry_after_secs(date, 1_800_000_000), Some(600));
    assert_eq!(retry_after_secs(date, 1_900_000_000), None, "in the past");
    assert_eq!(retry_after_secs("soon", 0), None);
}

#[tokio::test]
async fn an_order_that_never_ends_is_cut_off_and_cleaned_up() {
    let world = world_limited(&["example.org"], Duration::from_millis(500)).await;
    world.ca.with(|ca| ca.hang_orders = true);
    world.api.add_foreign(CHALLENGE, "foreign", None);
    let failure = world.failure().await;
    assert_eq!(
        failure,
        Failure::at_ca("the order did not end in time".into())
    );
    let lists = |call: &&String| call.contains("dns_records?");
    assert_eq!(world.api.calls().iter().filter(lists).count(), 2);
    assert_eq!(world.dns.txt_at(CHALLENGE), ["foreign"]);
}

#[tokio::test]
async fn one_account_is_kept_and_a_forgotten_one_is_replaced() {
    let world = world(&["example.org"]).await;
    world.client.obtain(None).await.expect("first");
    world.client.obtain(None).await.expect("second");
    let accounts = || world.ca.with(|ca| ca.new_accounts.len());
    assert_eq!(accounts(), 1);
    world.ca.forget_accounts();
    let failure = world.failure().await;
    assert!(
        failure.reason.contains("accountDoesNotExist"),
        "{failure:?}"
    );
    let account = world.client.store.account(&world.client.directory);
    assert!(matches!(account, Ok(StoredAccount::Missing)));
    world.client.obtain(None).await.expect("a new account");
    assert_eq!(accounts(), 2);
}

#[tokio::test]
async fn an_unreachable_ca_is_not_counted_and_costs_no_record() {
    let mut world = world(&["example.org"]).await;
    world.client.directory = "http://127.0.0.1:9/directory?x=1".into();
    let failure = world.failure().await;
    assert!(!failure.counted_by_ca);
    assert!(
        failure.reason.starts_with("making the ACME account: "),
        "{failure:?}"
    );
    assert!(world.posts().is_empty());
}

#[tokio::test]
async fn a_renewal_names_the_old_certificate_and_asks_for_its_window() {
    let world = world(&["example.org"]).await;
    let first = world.client.obtain(None).await.expect("first");
    let id = first.ari_id().expect("an authority key id");
    let window = world.client.renewal_window(&id).await;
    assert!(window.is_err(), "a certificate the CA does not know");
    let (start, end) = ("2027-01-15T08:00:00Z", "2027-01-17T08:00:00Z");
    world
        .ca
        .with(|ca| ca.window = Some((start.into(), end.into())));
    let window = world.client.renewal_window(&id).await.expect("asked");
    let window = window.map(|w| (w.start.unix_timestamp(), w.end.unix_timestamp()));
    assert_eq!(window, Some((1_800_000_000, 1_800_172_800)));
    world
        .client
        .obtain(Some(id.clone()))
        .await
        .expect("renewal");
    let replaces = world.ca.with(|ca| ca.orders[1]["replaces"].clone());
    assert_eq!(replaces, serde_json::json!(id.to_string()));
    world.ca.with(|ca| ca.has_ari = false);
    let window = world.client.renewal_window(&id).await.expect("no ARI");
    assert!(window.is_none());
}

#[test]
fn what_is_shown_has_no_secret_no_line_break_and_an_end() {
    let secrets = [Secret::new(TOKEN), Secret::new(CONTACT)];
    let text = format!("bad {TOKEN}\nfor {CONTACT}: {}", "x".repeat(1000));
    let shown = redact(&text, &secrets);
    assert!(
        shown.starts_with("bad <hidden> for <hidden>: xxx"),
        "{shown}"
    );
    assert_eq!(shown.chars().count(), 400);
}

#[tokio::test]
async fn a_bad_url_from_the_ca_is_an_error_never_a_panic() {
    let world = world(&["example.org"]).await;
    for bad in ["http://bad host/nonce", "", "no url", "https:///nonce"] {
        world.ca.with(|ca| ca.new_nonce = Some(bad.into()));
        let failure = world.failure().await;
        assert!(!failure.counted_by_ca, "{bad:?}: {failure:?}");
        assert!(failure.reason.contains("newNonce"), "{bad:?}: {failure:?}");
    }
    assert!(world.posts().is_empty());
}

#[tokio::test]
async fn a_bad_directory_in_the_stored_account_is_never_used() {
    let world = world(&["example.org"]).await;
    world.client.obtain(None).await.expect("first");
    let path = world.dir.path().join("ca").join("account.json");
    let text = std::fs::read_to_string(&path).expect("account");
    let mut account: serde_json::Value = serde_json::from_str(&text).expect("JSON");
    account["directory"] = "https:///bad directory".into();
    std::fs::write(&path, account.to_string()).expect("write");
    let id = world.client.obtain(None).await;
    let id = id.ok().and_then(|certificate| certificate.ari_id());
    if let Some(id) = id {
        assert!(world.client.renewal_window(&id).await.is_err(), "404");
    }
    // Recovered, now or at the next attempt.
    world.client.obtain(None).await.expect("a good account");
}

#[tokio::test]
async fn a_huge_retry_after_never_overflows_the_clock() {
    let world = world(&["example.org"]).await;
    let first = world.client.obtain(None).await.expect("first");
    let id = first.ari_id().expect("id");
    let window = ("2027-01-15T08:00:00Z", "2027-01-17T08:00:00Z");
    for wait in ["18446744073709551615", "9999999999999999"] {
        world.ca.with(|ca| {
            ca.window = Some((window.0.into(), window.1.into()));
            ca.retry_after = Some(wait);
        });
        let asked = world.client.renewal_window(&id).await.expect("asked");
        assert!(asked.is_some(), "{wait}");
        // The order's own polls read the header too.
        world.client.obtain(None).await.expect("certificate");
    }
}

#[tokio::test]
async fn what_a_failed_cleanup_logs_is_redacted_and_bounded() {
    let world = world(&["example.org"]).await;
    let capture = crate::tracing_capture::Capture::install();
    let text = format!("bad {TOKEN}\n{}", "x".repeat(5000));
    world.api.fail("DELETE", 500, &text);
    world.client.obtain(None).await.expect("certificate");
    let events = capture.events_with_message("our challenge record stays");
    let error = events.first().and_then(|event| event.field("error"));
    let error = error.expect("logged").to_string();
    assert!(error.contains("bad <hidden> xxx"), "{error}");
    assert!(error.len() <= 500, "{} bytes", error.len());
}

/// Production's token can change every record of the zone (#1011: the direct
/// challenge), so this pins what the code does with it.
#[tokio::test]
async fn only_our_own_challenge_record_is_ever_made_or_removed() {
    use axum::http::Method;
    use serde_json::json;
    let world = world(&["example.org"]).await;
    // The marker of this site, of another presenter site, and of fohmixer.
    let zone = world.client.dns.find_zone(CHALLENGE).await;
    let zone = zone.expect("ok").expect("zone");
    let leftover = world.client.dns.publish(&zone, CHALLENGE, "leftover");
    leftover.await.expect("as after a crash");
    let ours = world.api.records()[0].clone();
    let marker = ours["comment"].as_str().expect("marker").to_string();
    let other_site = Cloudflare::at(
        reqwest::Client::new(),
        "http://127.0.0.1:9",
        Secret::new(TOKEN),
        "other.example.org",
    );
    let other_marker = other_site.marker().to_string();
    assert_ne!(marker, other_marker);

    let record = |kind: &str, name: &str, comment: serde_json::Value| json!({ "type": kind, "name": name, "content": "\"keep\"", "comment": comment });
    let elsewhere = "_acme-challenge.mixer.example.org";
    for look_alike in [
        // The same name and type, but not ours.
        record("TXT", CHALLENGE, json!(null)),
        record("TXT", CHALLENGE, json!("")),
        record("TXT", CHALLENGE, json!(other_marker)),
        record("TXT", CHALLENGE, json!(format!("{marker} "))),
        record("TXT", CHALLENGE, json!(format!("x{marker}"))),
        record("TXT", CHALLENGE, json!(marker.to_uppercase())),
        record(
            "TXT",
            CHALLENGE,
            json!("fohmixer-hub ACME DNS-01 (removed after the check)"),
        ),
        // Our marker, but another type or name.
        record("CNAME", CHALLENGE, json!(marker)),
        record("TXT", elsewhere, json!(marker)),
        record("TXT", &format!("x.{CHALLENGE}"), json!(marker)),
        record("TXT", &format!("x{CHALLENGE}"), json!(marker)),
        record("TXT", NAME, json!(marker)),
        record("TXT", "example.org", json!(marker)),
        // The rest of the zone.
        record("CNAME", NAME, json!(null)),
        record("A", "example.org", json!(null)),
    ] {
        world.api.add_record(look_alike);
    }
    let kept = |records: Vec<serde_json::Value>| -> Vec<_> {
        records
            .into_iter()
            .filter(|record| record["id"] != ours["id"])
            .collect()
    };
    let before = kept(world.api.records());
    assert_eq!(before.len(), 15);
    world.api.ignore_filters();

    world.client.obtain(None).await.expect("certificate");
    world.ca.with(|ca| ca.refuse_checks = true);
    world.ca.forget_accounts();
    world.failure().await;
    world.failure().await;

    assert_eq!(kept(world.api.records()), before, "not one was touched");
    assert_eq!(world.api.records().len(), 15, "and none of ours is left");
    let records = "/zones/zone-id-of-example.org/dns_records";
    for (method, path) in world.api.requests() {
        let allowed = match method {
            Method::GET => path == "/zones" || path == records,
            Method::POST => path == records,
            Method::DELETE => {
                let id = path.strip_prefix(&format!("{records}/"));
                id.is_some_and(|id| before.iter().all(|kept| kept["id"] != id))
            }
            _ => false,
        };
        assert!(allowed, "{method} {path}");
    }
}

#[tokio::test]
async fn a_directory_answer_of_another_shape_is_an_error_never_a_panic() {
    let world = world(&["example.org"]).await;
    let b = world.ca.base();
    let bad = "http://bad host/nonce";
    for body in [
        // serde reads a struct from an array too.
        format!(r#"["{bad}","{b}/new-account","{b}/new-order",null,null,null,null]"#),
        // A number serde_json::Value cannot hold, in a field nobody reads.
        format!(
            r#"{{"newNonce":"{bad}","newAccount":"{b}/new-account","newOrder":"{b}/new-order","x":1e999}}"#
        ),
    ] {
        world.ca.with(|ca| ca.directory_body = Some(body.clone()));
        let failure = world.failure().await;
        assert!(!failure.counted_by_ca, "{body}: {failure:?}");
        assert!(failure.reason.contains("directory"), "{body}: {failure:?}");
    }
    assert!(world.posts().is_empty());
}

#[tokio::test]
async fn a_broken_account_is_put_aside_with_a_warning_that_never_shows_it() {
    let world = world(&["example.org"]).await;
    let dir = world.dir.path().join("ca");
    std::fs::create_dir_all(&dir).expect("dir");
    let secret = "k".repeat(24);
    let broken = format!(r#"{{"id":"x","key_pkcs8":"{secret}","directory":"broken"}}"#);
    std::fs::write(dir.join("account.json"), broken).expect("write");
    let capture = crate::tracing_capture::Capture::install();
    world.client.obtain(None).await.expect("a new account");
    let warned = capture.events_with_message("was put aside");
    assert_eq!(warned.len(), 1, "{warned:?}");
    assert_eq!(warned[0].level, tracing::Level::WARN);
    assert!(dir.join("account.json.refused").exists());
    let all = format!("{:?}", capture.events(LOG_TARGET));
    assert!(!all.contains(&secret), "{all}");
}
