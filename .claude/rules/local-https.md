---
paths:
  - "crates/presenter-server/src/https/**"
  - ".github/workflows/deploy-site.yml"
  - "crates/presenter-server/src/main.rs"
  - "crates/presenter-server/src/panic_policy.rs"
  - ".cargo/config.toml"
  - "scripts/ops/check_lan_dns.py"
  - "scripts/ops/test_check_lan_dns.py"
  - "tests/e2e/local-https.spec.ts"
---

# Local HTTPS on 443 (#1011)

Owner decision 29.11.2026 (#1011, the same as fohmixer#17): one name everywhere. The church router
answers it with the LAN address and the server serves HTTPS itself; public DNS still leads to the
tunnel. Runbook (activation, checks, ROLLBACK): `docs/cloudflare-tunnel-setup.md`. Settings:
`docs/configuration.md`.

## Invariants

- **Opt-in, and port 80 never depends on it.** No `PRESENTER_TLS_NAME` = nothing runs and `/healthz` has
  no `https` key. `https::spawn` is called after port 80 is bound and only starts tasks; `Https::from_env`
  is `None` in validate mode (no listener, no client, no file). `/healthz` `status` stays `ok` whatever
  `https.state` is. The status travels as a router `Extension`: nothing of this is in `state/`.
- **Never redirect port 80, never send HSTS.** Stage displays, Companion and the tunnel use plain HTTP,
  and a browser that remembered HSTS would make the rollback impossible.
- **Only the main router is served, never the guest one.** The guests' name as the TLS name is refused.
- **443 answers ONE name.** `CertSlot` gives a certificate only for that exact SNI (none, or another name,
  fails the handshake), then `guard` wants exactly one `Host` with it (421). `Listener` adds the guard
  itself, outermost, so the 404 fallback is covered too.
- **Only a TCP pass-through may sit in front of the port** (#1078, owner 13.12.2026, dcontroller#247):
  dcontroller's HAProxy owns 443 in `mode tcp` and routes by SNI; nothing is decrypted, presenter keeps
  its certificate, ACME, guard and one-name rule. Presenter then binds `127.0.0.1:4443`
  (`PRESENTER_TLS_BIND` / `PRESENTER_TLS_PORT`) with `PRESENTER_TLS_PROXY_PROTOCOL=v2`: `proxy::PeerAcceptor`
  reads the PROXY v2 header BEFORE the TLS handshake (exactly its bytes, parsed by `ppp`) and REQUIRES it
  (none, a broken one or none within `HEADER_TIMEOUT` = closed + the gated WARN). Its source becomes the
  connection's `ConnectInfo<SocketAddr>`, so the request log, #793, #1062 and every per-peer handler see
  the LAN client, never "loopback = the tunnel"; a `LOCAL` header (HAProxy's check) keeps the socket
  peer. Without `v2` the acceptor sets the socket peer, as before. `ConnectInfo` comes ONLY from the
  acceptor (the app is served with `into_make_service()`): never add `into_make_service_with_connect_info`
  back here, its peer would be the proxy. The acceptor logs every refused connection with the client
  it knows (a handshake that fails after a good header names the client); the server's own
  `accept_error_handler` logs only a failed `accept()` (no peer). A v2 header on an address the network
  reaches = WARN at start (anyone could name any client). The deploy writes the three keys from the
  site variables `SNV_TLS_PORT/BIND/PROXY_PROTOCOL` (`PP_…`); unset = presenter itself on 443.
- **No HTTP proxy sits in front.** The guard removes `cf-*`, `x-forwarded-*`, `forwarded`, `x-real-ip`,
  `x-client-ip`, `true-client-ip` and `cdn-loop`, and marks the request `DirectHttps`. With that mark
  `access_identity` never counts the request as the tunnel's, not even from loopback. A new proxy header
  the app starts to read must be in that list. Port 80 keeps its #793 rule; never run the guard there.
- **A write or a WebSocket upgrade with another site's `Origin` is a 403.** No `Origin` (curl) is fine.
- **HTTP/1.1 only.** The WebSocket routes are `get` upgrades, which HTTP/2 does not have. ALPN offers
  only HTTP/1.1, but a client may skip ALPN and still send HTTP/2, so `guard` refuses it first (505).
- **A panic stays in the HTTPS task, and only there** (#1011, `panic_policy.rs`). Release builds unwind;
  the hook `panic_policy::install` (in `main`, right after `setup_tracing()`) logs every panic as an ERROR
  (`presenter::panic`) and lets it unwind ONLY inside `contained()` — the runs `supervise.rs` spawns (the
  certificate task, the listener) — where the supervisor logs it redacted, shows `taskFailed` and restarts
  it after 1 min to 1 h. Everywhere else the hook aborts, as `panic = "abort"` did: a task a run spawns
  itself, axum_server's per-connection tasks (TLS handshake, handlers on 443) and the whole rest of the
  server still end the process (systemd restarts it). The hook never logs a contained panic's text (it may
  hold the token). Tested with the real hook in a child process (`panic_policy::child`). Never set the
  release profile back to `abort` while the CA exchange runs in-process. Still, a panic in an uncontained
  part ends port 80, so the guards stay: (1) every URL that reaches instant-acme is checked
  by `config::is_request_url` with its own type, `http::Uri` (it `.expect()`s; `reqwest::Url` silently
  repairs what `http::Uri` refuses): the directory setting, the directory in `account.json` (it must be the
  configured one), and the URLs in the CA's directory answer (`CaHttp`); (2) `Retry-After` is cut to 7
  days (instant-acme adds it to the clock); (3) a wait is stored BEFORE every question to the CA, the ARI
  one included (`renewal-info.json`). When instant-acme is upgraded, look for new `expect` / `unwrap` /
  time arithmetic on what the CA sends.
- **`/healthz` lists every problem** (`Inner::problems`, the worst first; `state` is the first one). A new
  problem goes there, so `https.ok` / `https.problem` (for a monitor) have it too. They never change the
  top-level `status`.
- **The listener binds only once there is a certificate** (a client is refused at once instead of waiting).
  A taken port is retried every minute. The power-of-two gate applies to its log and to failed handshakes
  (WARN `an HTTPS connection was not accepted`, with the peer and the reason: the first place to look
  when the old iPad cannot connect).

## The certificate

- **Take the CA's DEFAULT chain, never an alternate, and check it.** iOS 12.5 trusts ISRG Root X1
  (iOS 10+), not X2 (iOS 16+). Let's Encrypt's default ECDSA chain ends at X1; its shorter alternates do
  not. `trust.rs` verifies the signatures up to the PINNED X1 (a test pins its SHA-256), never a name.
  Only Let's Encrypt's staging host and a loopback CA go without the check. There is no setting for it,
  and their files are in folders of their own. Fixtures: Let's Encrypt's public chains of 29.11.2026.
- **A new chain without X1 is held back** (`held.pem`, `renewalHeld`) while the served one is valid AND
  trusted. The CA is asked again after 7 days (`WHILE_HELD`), with the held one as `replaces`. It takes
  over `TAKE_OVER` (1 h) before the served one ends: expired fails everywhere, untrusted only on old
  devices. That swap (also for a clock ahead; a clock BEFORE the trusted one's start is always wrong, so
  it never swaps) is in MEMORY only
  (`serving_held`): an untrusted chain never overwrites a trusted `certificate.pem`, and the trusted one is
  served again once the clock puts it inside its time. Only with no trusted one stored is the new one
  stored and served at once (`chainNotTrusted`), and ordered again every week. Every successful save of a
  certificate with nothing held removes `held.pem`.
- **A stored wait over `CLOCK_ERROR` (8 days) counts as a wrong clock.** It must stay longer than every
  wait the code stores (`LONGEST_WAIT`, `WHILE_HELD`, the `Retry-After` cap; a test pins it).
- **The directory answer is checked strictly** (`CaHttp`, the GET of the directory URL): a plain JSON
  object with a usable newNonce. serde reads instant-acme's directory from an array too and skips a field
  `serde_json::Value` cannot hold (`1e999`); both reached its `.expect`.
- **Expiry:** `certificateExpiring` from `CertInfo::warn_at` (due + 1/18 of the lifetime; the latest due
  date leaves 1/6, so at least 1/9 is left), with one ERROR a day. Nobody is told, on purpose
  (owner 1.12.2026, airuleset#1414: our web UIs run unattended like fohmixer; there is no probe,
  alarm or ticket). The state lives on `/healthz` and in the journal. Never put it into `.ai`.
- **When it is renewed is never a fixed number of days** (lifetimes are getting shorter). It is a random
  moment of the CA's ARI window (RFC 9773, asked every 6 h), at the latest with a sixth of the lifetime
  left. Without ARI: when a third is left. The order names the old certificate (`replaces`); every second
  retry leaves it out, so a CA that cannot place it cannot block the renewal for good.
- **The waits protect Let's Encrypt's limits** (5 failed checks an hour, 5 certificates for the same name
  in 7 days): 1 / 10 / 100 min, then a day, and never less than `Retry-After`, once the CA counted the
  attempt; 1 / 10 / 60 min when it did not (DNS, Cloudflare, the network). `attempts.json` is written
  BEFORE an attempt as if it had failed, so no restart shortens the wait. When it cannot be written there
  is no attempt. After a success there is no new order for 24 h. Never reset it in code. To retry early by
  hand: stop the service, delete `attempts.json`, start it.
- **A certificate that cannot be stored is still served**, and the save is retried. It is never ordered
  again for that.
- **The account** is replaced only when it can never work again: a broken file or key, another directory,
  unknown to the CA, or deactivated (Let's Encrypt says this only in the text of an `unauthorized`). Any
  other `unauthorized`, and a revoked account, leave it alone. It is put aside as `account.json.refused`,
  at most once in 24 h (the file's time), because the CA limits new accounts.
- **A file whose mode cannot be changed** (another owner, after `sudo cp`) is used when it can be read,
  with one ERROR and `storeError`. One that cannot be read or parsed, or whose key does not match, never is.
- **Files** (`<tls dir>/<CA host>/<name>/`, 0700): `certificate.pem` (key AND chain in one file, so the
  pair always matches), `held.pem`, `account.json` (`.refused`), `attempts.json`, `renewal-info.json`, all
  0600 and replaced whole. Every CA directory and every name have their own folder: a staging certificate
  is never served as the production one, and a new name does not wait for the old one's certificate.
  Never delete `attempts.json` in code.

## The challenge record (DNS-01)

- **Production is direct** (airuleset#1412: there is no separate zone), so the token can change every
  record of the zone. The code only adds `_acme-challenge.<name>` as a TXT record and only removes its
  own; it never updates one. Pinned by `only_our_own_challenge_record_is_ever_made_or_removed`, whose
  fake zone is full of look-alikes: a new kind of call fails it. airuleset owns the token.
- **Direct and delegated use the same code, without a setting.** `Doh::follow` finds where
  `_acme-challenge.<name>` ends. Zone search, record, visibility check and cleanup all use that end. At
  most 8 CNAMEs; a loop, an empty target or a failed lookup is an error, never "direct". An end without
  any record is normal (the TXT record is created there).
- **Never the machine's own resolver:** the church router answers the public name locally. It is
  DNS-over-HTTPS, so a router that redirects port 53 cannot change the answer.
- **Two resolvers on purpose.** Cloudflare's follows the CNAMEs; Google's looks for the TXT record, for
  the first time 30 s after the write. Asking the checking resolver earlier can make it remember "no
  such name" and hide the record. Never use one for both, never shorten the 30 s.
- **Only our own records are removed:** same name, type TXT, and our comment, which holds a hash of the
  site's name (SNV and PP share the zone; Cloudflare Free takes 100 characters, a name may have 253). All
  three are checked in our code, not only in the API filter. The removal runs after EVERY order (failed
  and cut off too) and before the next one.
- `Dns01` is the provider trait (`Cloudflare` is the only one). Token: Zone Read + DNS Edit on the one
  zone. Errors name the zone and the record, never an id or the token; `redact` also removes the token
  and the contact from whatever the CA, Cloudflare or a resolver says, and cuts it to 400 characters,
  before it is logged, stored or shown. EVERY log line with such a text needs it (one did not, and showed
  the token).
- `instant-acme` runs over OUR reqwest client (`CaHttp`): its own client has no time-outs, and it drops
  the `Retry-After` of an error answer. Plain `http://` is allowed only for a loopback CA directory.

## LAN DNS and deploy

- **The router entry is a CNAME to a local-only name, never an A record** (fohmixer#26): with an A record
  AAAA and HTTPS (type 65) go upstream, and iOS follows Cloudflare's hints, so the Home Screen app would
  still go through Cloudflare. The router's owner adds it, never presenter.
  `scripts/ops/check_lan_dns.py --name … --resolver … --expect …` proves it. No deploy runs it until
  the entry exists.
- `tls.env` (0600) is written by the "Configure local HTTPS" step of deploy-site.yml and nowhere else
  (invariant 8 of `check_deploy_workflows.py`, a shape comparison like invariant 7: change the step and
  `TLS_STEP_RUN` together). It depends on the site's repository variable (`SNV_TLS_NAME`, `PP_TLS_NAME`).
  Without it the file is removed, and the token reaches no host (tested with the secret set). The file
  is replaced only when its last line has arrived: `cat` also succeeds on a dropped connection.
- The 443 check is `scripts/deploy/check_local_https.sh`, run by the jobs `verify-https` (deploy.yml) and
  `verify-https-pp` (release.yml) on the runner, opt-in (`SNV_TLS_CHECK_ADDRESS` / `PP_TLS_CHECK_ADDRESS`,
  set once the router entry exists): the real name at that address, never `-k`. It fails on any state in
  `https.states` a tablet cannot use (all but `certificateExpiring`, `renewalHeld`, `taskFailed`), on a
  missing list, and when local HTTPS is off. A job of its own: no other deploy waits for it.
  `test_deploy_site_workflow.py` runs the real scripts with a fake `ssh` / `curl`.
- **The challenge record's marker** is a hash of `<name> on <host name>`: two hosts never remove each
  other's records, even with the same name.

## Tests

- Everything external is a fake on loopback (`https/test_support/`): `fake_ca` (RFC 8555 + ARI; it checks
  signatures, nonces and the TXT record as a CA would, and really signs the CSR), `fake_cloudflare`,
  `fake_dns`. Never point a test at a real service, and never give an E2E server a DNS token
  (`support.ts` forces an empty one and a dead directory).
- **Never pick a free port and open it later** (another test takes it in between). A listener test gets a
  socket that is already bound (`reserved_port`, through `Listener::open`). The E2E starts its server again
  on another port when `/healthz` reports a `listenError`.
- The keeper's tests call `step(now)` with their own time; no test sleeps for a wait. A step returns at
  most `CHECK_EVERY`, so N failed attempts are N `fail_once` calls (step until `renewal.failures` grows),
  never N steps. A failed renewal is no `https.states` entry and never changes `status` (pinned by
  `a_failing_renewal_is_a_gated_warn_on_healthz_and_port_80_stays_ok`, with the #484 WARN gate). What is served is
  proven with a TLS handshake (`TlsClient` trusts only the test CA), never by a flag alone.
- `local-https.spec.ts` keeps the certificate checks on: its own CA goes into an NSS database in a fake
  `HOME` (`certutil` from `libnss3-tools`), and `--host-resolver-rules` maps the name inside the browser.
  The second test proves that a browser without the CA refuses the page. Never use `ignoreHTTPSErrors`.
