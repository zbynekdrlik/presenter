---
paths:
  - "crates/presenter-server/src/https/**"
  - "crates/presenter-server/src/main.rs"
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
- **No proxy sits in front of 443.** The guard removes `cf-*`, `x-forwarded-*`, `forwarded`, `x-real-ip`,
  `x-client-ip`, `true-client-ip` and `cdn-loop`, and marks the request `DirectHttps`. With that mark
  `access_identity` never counts the request as the tunnel's, not even from loopback. A new proxy header
  the app starts to read must be in that list. Port 80 keeps its #793 rule; never run the guard there.
- **A write or a WebSocket upgrade with another site's `Origin` is a 403.** No `Origin` (curl) is fine.
- **HTTP/1.1 only (ALPN).** The WebSocket routes are `get` upgrades, which HTTP/2 does not have.
- **The listener binds only once there is a certificate** (a client is refused at once instead of waiting).
  A taken port is retried every minute. The power-of-two gate applies to its log and to failed handshakes
  (WARN `an HTTPS connection was not accepted`, with the peer and the reason: the first place to look
  when the old iPad cannot connect).

## The certificate

- **Take the CA's DEFAULT chain, never an alternate.** iOS 12.5 trusts ISRG Root X1 (iOS 10+), not X2
  (iOS 16+). Let's Encrypt's default ECDSA chain ends at X1; its shorter alternates do not.
  `/healthz` `https.certificate.root` shows the issuer of the last certificate sent: it must say
  `ISRG Root X1` in production.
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
- **Files** (`<tls dir>/<CA host>/`, 0700): `certificate.pem` (key AND chain in one file, so the pair
  always matches), `account.json`, `attempts.json`, all 0600 and replaced whole. Every CA directory has
  its own folder, so a staging certificate is never served as the production one.

## The challenge record (DNS-01)

- **Direct and delegated use the same code, without a setting.** `Doh::follow` finds where
  `_acme-challenge.<name>` ends. Zone search, record, visibility check and cleanup all use that end. At
  most 8 CNAMEs; a loop, an empty target or a failed lookup is an error, never "direct". An end without
  any record is normal (the TXT record is created there).
- **Never the machine's own resolver:** the church router answers the public name locally. It is
  DNS-over-HTTPS, so a router that redirects port 53 cannot change the answer.
- **Two resolvers on purpose.** Cloudflare's follows the CNAMEs; Google's looks for the TXT record, for
  the first time 30 s after the write. Asking the checking resolver earlier can make it remember "no
  such name" and hide the record. Never use one for both, never shorten the 30 s.
- **Only our own records are removed:** same name, type TXT, and our comment, which names the site (two
  sites may share one challenge zone). All three are checked in our code, not only in the API filter. The
  removal runs after EVERY order (failed and cut off too) and before the next one.
- `Dns01` is the provider trait (`Cloudflare` is the only one). Token: Zone Read + DNS Edit on the one
  zone. Errors name the zone and the record, never an id or the token; `redact` also removes the token
  and the contact from whatever the CA or Cloudflare says, before it is logged, stored or shown.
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
  Without it the file is removed, whatever the secret is. `test_deploy_site_workflow.py` runs the real
  script with a fake `ssh`.

## Tests

- Everything external is a fake on loopback (`https/test_support/`): `fake_ca` (RFC 8555 + ARI; it checks
  signatures, nonces and the TXT record as a CA would, and really signs the CSR), `fake_cloudflare`,
  `fake_dns`. Never point a test at a real service, and never give an E2E server a DNS token
  (`support.ts` forces an empty one and a dead directory).
- The keeper's tests call `step(now)` with their own time; no test sleeps for a wait. What is served is
  proven with a TLS handshake (`TlsClient` trusts only the test CA), never by a flag alone.
- `local-https.spec.ts` keeps the certificate checks on: its own CA goes into an NSS database in a fake
  `HOME` (`certutil` from `libnss3-tools`), and `--host-resolver-rules` maps the name inside the browser.
  The second test proves that a browser without the CA refuses the page. Never use `ignoreHTTPSErrors`.
