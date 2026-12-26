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
  its certificate, guard and one-name rule. Presenter then binds `127.0.0.1:4443`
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
- **A panic stays in the HTTPS part, and only there** (#1011, `panic_policy.rs`). Release builds unwind;
  the hook `panic_policy::install` logs every panic as an ERROR (`presenter::panic`) and lets it unwind
  ONLY inside `contained()` (the listener run that `supervise.rs` spawns and restarts after 1 min to 1 h)
  and on the thread `https`, where `wstack-https` catches its own (#1138; a test starts the real `keep`,
  so a renamed thread fails it). Everywhere else the hook aborts, as `panic = "abort"` did: axum_server's
  per-connection tasks, a task a run spawns, the rest of the server. The hook never logs a contained
  panic's text (it may hold the token). Never set the release profile back to `abort`.
- **`/healthz` lists every problem** (`Inner::problems`, the worst first; `state` is the first one). A new
  problem goes there, so `https.ok` / `https.problem` (for a monitor) have it too. They never change the
  top-level `status`.
- **The listener binds only once there is a certificate** (a client is refused at once instead of waiting).
  A taken port is retried every minute. The power-of-two gate applies to its log and to failed handshakes
  (WARN `an HTTPS connection was not accepted`, with the peer and the reason: the first place to look
  when the old iPad cannot connect).

## The certificate (`wstack-https`, #1138)

- **It is the shared part's work**: ACME, the Cloudflare record, the store, the renewal, the check for
  ISRG Root X1. Presenter pins a release tag and calls `keep` + `config`; it never uses `serve`, which has
  its own listener without the PROXY header, the guard and the one-name rule. A bug or a wish goes to
  zbynekdrlik/wstack (#1), never into a copy here.
- **`Store::for_old_devices` stays on** while an iOS 12.5 iPad is in use: it trusts ISRG Root X1 (iOS 10+),
  not X2 (iOS 16+). Its answer is only a text, so `certificateProblem` covers "no newer one" and "old
  devices do not trust it"; the deploy's check warns on it and does not fail.
- **It asks Let's Encrypt's production only.** A test or an E2E server must never get a DNS token: without
  one nothing is asked. There is no directory setting any more.
- **The certificate of presenter 1.1 is carried over once** (`carry_over`): only when the new folder has
  none. The old folder is never changed, a rollback needs it. The step can go once SNV has renewed.
- **The token** comes from the environment at each start and is written to the store, or removed from it.
- airuleset owns the token (Zone Read + DNS Edit on the one zone, the direct challenge, airuleset#1412).
- Nobody is told about a problem, on purpose (owner 1.12.2026, airuleset#1414): it is on `/healthz` and in
  the journal.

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
  `https.states` a tablet cannot use (all but `certificateProblem`, `taskFailed`), on a
  missing list, and when local HTTPS is off. A job of its own: no other deploy waits for it.
  `test_deploy_site_workflow.py` runs the real scripts with a fake `ssh` / `curl`.

## Tests

- `TestCa` signs the certificates, the test shows them through its own resolver; nothing external is
  reached. Never give a test or an E2E server a DNS token (`support.ts` forces an empty one).
- **Never pick a free port and open it later** (another test takes it in between). A listener test gets a
  socket that is already bound (`reserved_port`, through `Listener::open`). The E2E starts its server again
  on another port when `/healthz` reports a `listenError`.
- What is served is proven with a TLS handshake (`TlsClient` trusts only the test CA), never by a flag alone.
- `local-https.spec.ts` keeps the certificate checks on: its own CA goes into an NSS database in a fake
  `HOME` (`certutil` from `libnss3-tools`), and `--host-resolver-rules` maps the name inside the browser.
  The second test proves that a browser without the CA refuses the page. Never use `ignoreHTTPSErrors`.
