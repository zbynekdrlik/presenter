# Cloudflare Tunnel Setup

One-off bootstrap for issue #218. Run once per instance (dev, prod, PP).

The deploy workflows already contain an "Install & configure cloudflared" step that is a no-op until the operator registers the secrets and variables below. Once they exist, the next deploy activates the tunnel automatically.

## Prerequisites

- Cloudflare account with the `newlevel.media` zone.
- Any machine with `cloudflared` installed to run the setup commands below. (The tunnel will run on the target machines — this is just for creation.)

## Create the tunnel

Install cloudflared locally if you haven't:

```bash
wget -q https://github.com/cloudflare/cloudflared/releases/latest/download/cloudflared-linux-amd64.deb -O /tmp/cf.deb
sudo dpkg -i /tmp/cf.deb
```

Authenticate once (opens a browser):

```bash
cloudflared tunnel login
```

Create three tunnels + CNAMEs, one per instance:

```bash
cloudflared tunnel create presenter-dev
cloudflared tunnel route dns presenter-dev DEV_NAME

cloudflared tunnel create presenter-prod
cloudflared tunnel route dns presenter-prod SNV_NAME

cloudflared tunnel create presenter-pp
cloudflared tunnel route dns presenter-pp PP_NAME
```

Each `cloudflared tunnel create` prints a Tunnel ID (UUID) and writes `~/.cloudflared/<tunnel-id>.json`. Keep both — you'll paste them into GitHub below.

## Register GitHub secrets and variables

For each environment in the repository (Settings → Environments → Dev / Prod / PP):

**Secrets (encrypted):**

| Name | Value |
|------|-------|
| `CLOUDFLARED_CREDS_DEV` / `_PROD` / `_PP` | Full contents of `~/.cloudflared/<tunnel-id>.json` |

**Variables (plaintext):**

| Name | Value |
|------|-------|
| `CLOUDFLARED_TUNNEL_ID_DEV` / `_PROD` / `_PP` | The Tunnel ID UUID printed by `cloudflared tunnel create` |
| `CLOUDFLARED_HOSTNAME_DEV` / `_PROD` / `_PP` | each site's public name (`DEV_NAME` / `SNV_NAME` / `PP_NAME`). These variables are the only source: never take a name from an old document |
| `CLOUDFLARED_BACKEND_PORT_DEV` / `_PROD` / `_PP` | `8080` for dev, `80` for prod and PP |

## Public IP detection (automatic)

The server auto-detects its public IP at startup by querying `api.ipify.org` / `ifconfig.me` / `icanhazip.com` (tries all three for reliability). This is used to classify tunnel requests as LAN vs WAN: if `CF-Connecting-IP` matches the detected IP, the client is on the same network as the server.

**No manual configuration needed.** Works with dynamic IPs. If all three services are unreachable (no internet at startup), the server falls back to a private-range heuristic.

Optional override: set `PRESENTER_LOCAL_PUBLIC_IP` in the service env to force a specific IP instead of auto-detecting. This is only useful if auto-detection fails or you want to pin it for testing.

## Deploy + verify

1. Trigger a deploy (push to dev / merge to main / create a GitHub Release for PP).
2. The "Install & configure cloudflared" step activates the tunnel. Later deploys leave it running as long as its token is the same (#1009, `scripts/deploy/ensure_cloudflared.sh`). When you change a token, change the repository secret: the next deploy installs it and puts it into a drop-in that carries the old one. A drop-in with a token of its own stops the step. If the new token does not work (truncated, revoked), the step fails and the old tunnel keeps running or is started again (one systemd was still restarting is left retrying). Two deploys never change a tunnel at once (a lock on the host), and what `cloudflared` and `systemctl` print is in `/var/log/ensure-cloudflared.log` on the host (root only), not in the deploy log.
3. From an external network (phone on cellular, not LAN), open `https://DEV_NAME` — page loads, "Add to home screen" installs the PWA as standalone.
4. On the church LAN WiFi, reload the tablet — indicator should flip to `LAN`.

## Local HTTPS on the church network (#1011)

Without this, a device that opens the public name goes out to Cloudflare and back
through the tunnel even when it is on the same network as the server. With it, the
server also answers that name over HTTPS on port 443, and the church router
answers the name with the server's LAN address. Outside the church nothing
changes: public DNS, the tunnel and the Access login.

Read **Rollback** before the router entry is added. While that entry exists,
devices at church use ONLY the server's own HTTPS, so it must keep working.

**While the router entry exists, never:**

- switch to the staging CA (no device trusts its certificates),
- change the name or the port,
- delete the `*_TLS_NAME` variable, `tls.env` or the `tls` folder,
- deploy a version older than #1011 (it does not listen on 443),
- change the server's LAN address without changing the entry.

Each of these cuts off every device that uses the name at church. Do steps 1 to 4
of the rollback first.

The settings are described in `configuration.md` ("Local HTTPS"). In the commands,
`NAME` is the public name (the site's `CLOUDFLARED_HOSTNAME_*` variable), `LAN_IP` the server's LAN address and `RESOLVER` the
router's. Pass the real values when you run them; never commit them.

### The DNS token

Production uses the **direct** challenge: the server writes the TXT record
`_acme-challenge.NAME` in the zone of NAME. The token has Zone Read and DNS Edit on
that one zone, so it could change every record there. The code only adds that TXT
record and only removes records with that exact name, the type TXT and this site's
own marker (the comment); it never updates a record. Tests pin this. The marker
holds the name and the host, so SNV and PP (or two hosts given the same name by
mistake) never remove each other's records.

The server also supports a delegated challenge (`_acme-challenge.NAME` is a public
CNAME into another zone that the token can edit). It needs a separate zone, which
we do not have. It has no setting: the server follows the public CNAME if there is
one. Never create a CNAME at that name by accident.

The GitHub secret is `PRESENTER_ACME_DNS_TOKEN`. While no `*_TLS_NAME` variable is
set, a deploy sends the token to no host. **airuleset owns the token.**

- **Rotate:** airuleset makes a new token with the same permissions, checks it at
  Cloudflare and replaces the secret. Deploy SNV. PP gets it with its next
  release, or by hand (see PP below). Revoke the old token only when every site
  that uses it has the new one. `renewal.hasToken` on `/healthz` only says that
  there is a token; it is first used for the next certificate.
- **It may have leaked:** airuleset revokes it at once and looks through the zone's
  audit log for changes. The sites go on serving their certificates. Only the next
  renewal fails (`renewal.lastError`), so there is time until the certificate's
  end. Then do the steps of "Rotate".
- **Take it off the hosts:** delete the secret and deploy (`tls.env` is written
  without it), or delete its line in `/etc/presenter/tls.env` and restart the
  service. Local HTTPS goes on, without renewals.

### Activation (SNV first; PP only after SNV is proven)

1. **Check the host.** Nothing may use port 443 yet (`sudo ss -ltnp 'sport = :443'`
   prints no process), and a firewall on the host must allow 443 from the LAN.
2. **Check for HSTS** on the public name and on its parent domain, from outside the
   church:

   ```bash
   curl -sI https://NAME/ | grep -i strict-transport-security
   curl -sI https://PARENT_DOMAIN/ | grep -i strict-transport-security   # look for includeSubDomains
   ```

   Both should print nothing. (A `302` to the Access login is fine; its headers
   count.) With HSTS a browser allows no exception for a bad certificate, and it
   remembers that after the header is gone. If there is one, stop and ask the
   zone's owner. Look in the HSTS settings of the zone as well.
3. **Trial with the staging CA.** Set the variables `SNV_TLS_NAME` = NAME and
   `SNV_ACME_DIRECTORY` = `https://acme-staging-v02.api.letsencrypt.org/directory`,
   then deploy. Within a few minutes `curl -s http://LAN_IP/healthz` must show
   `"https": {"state": "serving", "ok": true, …}` with a `root` that is NOT
   `ISRG Root X1`. Otherwise `problem` says what is wrong. Browsers do not trust
   this certificate; it only proves the token, the DNS part and port 443.
4. **The real certificate.** Delete the variable `SNV_ACME_DIRECTORY` and deploy
   again. `/healthz` must show `"state": "serving"`, `"ok": true` and
   `"root": "ISRG Root X1"`. Stop at `chainNotTrusted`: the old iPad would not be
   able to open the app.
5. **Prove it before any router change**, from another machine on the church LAN:

   ```bash
   curl -sS --resolve NAME:443:LAN_IP https://NAME/healthz        # valid certificate, "serving"
   curl -sS -o /dev/null -w '%{http_code}\n' --resolve NAME:443:LAN_IP https://NAME/ui/tablet   # 200
   curl -sS -o /dev/null -w '%{http_code}\n' http://LAN_IP/ui/tablet                            # 200, as before
   ```

   Never add `-k`: the certificate check is the point. Run these from **another
   machine**: only then is the host's firewall part of the test. Also open the app
   from outside the church and check that the Access login and the tunnel still work.
6. **Router entry.** Ask airuleset, which confirms it with the owner and passes it to
   the router's owner (presenter never changes a router, owner 1.12.2026). The request is
   a **CNAME from NAME to a local-only name** that has one A record with LAN_IP,
   **both with a TTL of 60 seconds** (a rollback has to wait that long). Never an A
   record for NAME itself: AAAA and HTTPS (type 65) questions would still go out,
   and iOS follows Cloudflare's answer, so the Home Screen app would stay on the
   tunnel (fohmixer#26). Do this between events.
7. **Check the LAN's answers**, from a machine on that LAN:

   ```bash
   python3 scripts/ops/check_lan_dns.py --name NAME --resolver RESOLVER --expect LAN_IP
   dig @RESOLVER NAME        # the TTLs of the CNAME and of its target: 60 or less
   ```
8. **Switch on the deploy's check:** set the variable `SNV_TLS_CHECK_ADDRESS` =
   LAN_IP. From now on the job `verify-https` runs after every SNV deploy, on the
   runner (another machine on the SNV LAN): the real name at that address, with the
   certificate checked. It fails when `https.states` lists anything a tablet cannot
   use, wherever it is in the list. It never undoes the deploy and never stops
   PRBA's. For PP (`PP_TLS_CHECK_ADDRESS`, job `verify-https-pp`) the address must be
   one of PP's that the runner reaches (its tailscale address): then the check does
   not cover PP's firewall, so step 5 stays the only test of it there.
9. **Check the real devices**, above all the iPad with iOS 12.5. Only the device
   can prove that it accepts this chain, that its Home Screen app uses the LAN
   address, and that it keeps its remembered login (`presenter_device`).
   - Open the tablet from the Home Screen and switch a verse.
   - In the server's journal its requests must have the device's LAN address as
     `client_ip`, not an internet address. The tablet's indicator says `LAN`.
   - A failed connection is in the journal as `an HTTPS connection was not
     accepted`, with the address and the reason.
   - With the church's internet line unplugged the tablet still switches verses,
     also after the app is closed and opened again. (Port 80 is the fallback for
     this test: `http://LAN_IP/ui/tablet`.)
   - On mobile data the same name still asks for the Access login.
10. Only then may `check_lan_dns.py` become part of the SNV deploy, and only then
    does PP follow.

### PP

PP is deployed only by a published release, so a changed variable or secret does
nothing there until the next one.

- **Activation:** set `PP_TLS_NAME` before a release that the owner wants anyway
  (never make a release just for this). Then do steps 1, 2 and 4 to 9 with PP's
  own name, address, router and variables. SNV has already done the staging trial.
- **A change between releases** (a new token, for example) is made by hand. Edit
  the line in place, so that the token is never in a command or the shell history:

  ```bash
  sudoedit /etc/presenter/tls.env        # keep the last line, "# end of tls.env"
  sudo stat -c '%a %U' /etc/presenter/tls.env        # 600 root
  sudo systemctl restart presenter       # a few seconds without the app
  curl -s http://localhost/healthz
  ```

  A new token comes from airuleset, never through a chat. Make the same change in
  the variable or the secret, or the next release undoes it.
- **Rollback:** the same steps, with step 5 "without a deploy".

### What to watch

`https` on `/healthz`: `ok` is `true`. When it is `false`, `problem` names
everything that is wrong, and `state` the worst of it:

| State | Meaning | What to do |
| --- | --- | --- |
| `taskFailed` | One of the two tasks stopped in the last 24 h; it starts again by itself. | Read the journal; it is a bug. |
| `misconfigured` | A setting cannot be used; local HTTPS is off. | Correct the setting. |
| `noCertificate` | There is none yet, or the file cannot be used. | `problem`, `storeError`. |
| `notListening` | Port 443 is taken or cannot be opened; tried again every minute. | Find the other program. |
| `certificateNotValid` | It has expired, or the server's clock is wrong. | The clock; else the rollback, now. |
| `certificateExpiring` | It was due and has not been renewed. | `problem` says why. Repair it, or do the rollback before it ends. |
| `chainNotTrusted` | The served chain does not lead to ISRG Root X1. | iOS 12.5 cannot open the app: the rollback. |
| `renewalHeld` | A new certificate is held back; the old one is still served. | See below. |

`certificateExpiring` starts an eighteenth of the lifetime after the renewal was
due. With 90 days that is normally 25 days before the end, and never less than 10.
The server logs one ERROR a day for it, and one for an untrusted or held chain.

**A file problem** (`storeError`) also makes `ok` false, but not the state.

**Who is told:** nobody, on purpose (owner ruling 1.12.2026, airuleset#1414). Our
web UIs run unattended, the same way as fohmixer: the server renews its own
certificate, and its state is on `/healthz` and in the journal. There is no
external probe, alarm, ticket or message. Anyone who looks at the server sees
`https` on `/healthz`.

**Release builds and crashes:** a panic in the certificate task or the HTTPS
listener task ends only that task (#1011): the journal has an ERROR from
`presenter::panic` and one from `presenter::https` (`a task of the local HTTPS
stopped (port 80 is not affected)`), `/healthz` shows `https.state` `taskFailed`
for a day, and the task starts again after 1 min, doubling up to 1 h. A panic
anywhere else (also in a single HTTPS connection) still ends the whole server,
port 80 too, and systemd starts it again. What is known to make the ACME library
panic is refused before it gets there. A wait is stored before every question to
the CA, so a crash cannot repeat at once. After a crash in the middle of an order,
the journal has `the process ended during the last certificate attempt`, and
`renewal.lastError` says `the attempt was interrupted`. A restart at that moment
looks the same.

**A held certificate** (`renewalHeld`): Let's Encrypt sent a chain that iOS 12.5
would not trust (no way to ISRG Root X1). The server goes on serving the old
certificate, keeps the new one in `held.pem` and asks the CA again once a week.

- If no good chain comes, the held one is served **one hour before the old one
  ends**: an expired certificate would fail on every device, the new one fails
  only on old ones. `/healthz` then says `chainNotTrusted`. It is served from
  memory only: `certificate.pem` keeps the trusted one, and if the clock was wrong
  (ahead), the trusted one is served again as soon as the clock is right. A clock
  BEHIND never swaps: the trusted one stays served. Both are also ordered again
  every week.
- So the old iPad has until then. Replace it or do the rollback before that hour.
- When no device needs X1 any more, the held one can be used at once: stop the
  service, rename `held.pem` to `certificate.pem` and start it. The state is then
  `chainNotTrusted` until the code no longer asks for X1.
- With no valid trusted certificate to keep (the first one, or a broken file), a
  new one is served at once, also with `chainNotTrusted`.
- The staging CA and a test CA on the same machine are not checked. Their files
  are in folders of their own and are never used for production.

**Trying again sooner:** the waits between attempts are deliberate (Let's Encrypt's
limits) and survive a restart. Once the cause is fixed, stop the service, delete
`attempts.json` in the folder of the CA and the name
(`/opt/presenter/tls/acme-v02.api.letsencrypt.org/NAME/`) and start it. Do this once
per fix: five failed checks in an hour, or five certificates in a week, block the
name for that long.

**The ACME account:** one that cannot be used any more (a broken file or key,
unknown to the CA, deactivated) is put aside as `account.json.refused`, and the
next attempt makes a new one, at most once in 24 h. If `renewal.lastError` says
that another one was put aside in the last 24 h, find the cause first (the disk?
somebody else's change?). Then stop the service, rename `account.json` and start
it; Let's Encrypt allows 10 new accounts per address in 3 hours. A **revoked**
account is never replaced: that was the CA's decision, so ask Let's Encrypt.

**Restoring the files from a backup** (`sudo cp` alone leaves the wrong owner and
mode; the server would still use a readable file, but it would show the problem):

```bash
OWNER=$(systemctl show -p User --value presenter)
CA=/opt/presenter/tls/acme-v02.api.letsencrypt.org
sudo systemctl stop presenter
sudo install -d -o "$OWNER" -g "$OWNER" -m 0700 /opt/presenter/tls "$CA" "$CA/NAME"
sudo install -o "$OWNER" -g "$OWNER" -m 0600 BACKUP/certificate.pem BACKUP/account.json "$CA/NAME/"
sudo systemctl start presenter
curl -s http://localhost/healthz        # "storeError": null
```

Do not restore `attempts.json` or `renewal-info.json`: old waits are worse than
none. If the current ones are still there, leave them.

### Rollback

The order matters: **the router entry goes first, and 443 keeps running until no
device uses it.** While the entry exists, or while a device still remembers its
answer, the public name leads church devices to port 443.

1. **At once, for the service in progress:** open `http://LAN_IP/ui/tablet`. Port 80
   does not depend on the certificate, the router entry or the internet. (It is
   another address, so the Home Screen icon does not open it.)
2. **Ask the router's owner to remove the CNAME for NAME** and to flush the router's
   DNS cache.
3. **Wait until the longest TTL of step 7 of the activation has passed** (60 seconds
   when it was set as described), and leave local HTTPS on. Then check on the
   church LAN: `nslookup NAME RESOLVER` gives Cloudflare addresses again, and
   `check_lan_dns.py` now FAILS, which is correct here.
4. **Check the devices, every one of them:** close the app, switch Wi-Fi off and on
   (this clears the device's DNS cache), open it again and switch a verse. In the
   journal its requests now come through the tunnel, and no device's LAN address
   appears for NAME any more. The internet line is needed again, as before #1011.
   Delete the variable `SNV_TLS_CHECK_ADDRESS` (PP: `PP_TLS_CHECK_ADDRESS`).
5. **Only now switch local HTTPS off**, if it has to go: delete the variable
   `SNV_TLS_NAME` and deploy. Without a deploy (always on PP), delete the variable
   too, or the next deploy switches it on again, and on the host:

   ```bash
   sudo rm /etc/presenter/tls.env
   sudo systemctl daemon-reload
   sudo systemctl restart presenter      # a few seconds without the app
   curl -s http://localhost/healthz      # no "https" key any more
   ```
6. The files in `/opt/presenter/tls/` may stay; a later activation uses the
   certificate while it is valid. If `certificate.pem` (it holds the key) may have
   leaked, also remove the folder; the next activation gets a new key. For the
   token see "The DNS token".

Before going back to a version older than #1011, do steps 1 to 5.

## Troubleshooting

**Tunnel not connecting**

On the deploy target:

```bash
sudo systemctl status cloudflared
sudo journalctl -u cloudflared -n 50
sudo cloudflared tunnel info <tunnel-name>
```

**Wrong LAN/WAN label**

Check `PRESENTER_LOCAL_PUBLIC_IP`:

```bash
systemctl show presenter-dev | grep Environment
```

The value must match what Cloudflare sees. Verify by checking `curl -s ifconfig.me` from the same machine.

**Cert error in browser**

The tunnel terminates HTTPS at Cloudflare's edge. If the browser shows a cert error, the request is not actually reaching Cloudflare — verify DNS. `dig DEV_NAME` should return a Cloudflare IP. At a church with local HTTPS (#1011, above) the name leads to the server instead: look at `https` on the server's `/healthz`.

## Notes

- Tunnel credentials live at `/etc/cloudflared/<tunnel-id>.json` on each target, chmod 600, owned by root.
- The tunnel runs as the `cloudflared.service` systemd unit and starts automatically on boot.
- Each tunnel is tied to a single machine (one-to-one). The cross-machine tunnel-sharing setup is more complex and out of scope here.
- Traffic is TLS end-to-end (Cloudflare ↔ cloudflared daemon ↔ localhost). The tunnel needs no certificate from us; local HTTPS (#1011, above) has its own.
