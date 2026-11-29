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
cloudflared tunnel route dns presenter-dev presenter-dev.newlevel.media

cloudflared tunnel create presenter-prod
cloudflared tunnel route dns presenter-prod presenter.newlevel.media

cloudflared tunnel create presenter-pp
cloudflared tunnel route dns presenter-pp presenter-pp.newlevel.media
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
| `CLOUDFLARED_HOSTNAME_DEV` / `_PROD` / `_PP` | `presenter-dev.newlevel.media` / `presenter.newlevel.media` / `presenter-pp.newlevel.media` |
| `CLOUDFLARED_BACKEND_PORT_DEV` / `_PROD` / `_PP` | `8080` for dev, `80` for prod and PP |

## Public IP detection (automatic)

The server auto-detects its public IP at startup by querying `api.ipify.org` / `ifconfig.me` / `icanhazip.com` (tries all three for reliability). This is used to classify tunnel requests as LAN vs WAN: if `CF-Connecting-IP` matches the detected IP, the client is on the same network as the server.

**No manual configuration needed.** Works with dynamic IPs. If all three services are unreachable (no internet at startup), the server falls back to a private-range heuristic.

Optional override: set `PRESENTER_LOCAL_PUBLIC_IP` in the service env to force a specific IP instead of auto-detecting. This is only useful if auto-detection fails or you want to pin it for testing.

## Deploy + verify

1. Trigger a deploy (push to dev / merge to main / create a GitHub Release for PP).
2. The "Install & configure cloudflared" step activates the tunnel.
3. From an external network (phone on cellular, not LAN), open `https://presenter-dev.newlevel.media` — page loads, "Add to home screen" installs the PWA as standalone.
4. On the church LAN WiFi, reload the tablet — indicator should flip to `LAN`.

## Local HTTPS on the church network (#1011)

Without this, a device that opens the public name goes out to Cloudflare and back
through the tunnel even when it is on the same network as the server. With it, the
server also answers that name over HTTPS on port 443, and the church router
answers the name with the server's LAN address. Outside the church nothing
changes: public DNS, the tunnel and the Access login.

Read **Rollback** before the router entry is added. While that entry exists,
devices at church use ONLY the server's own HTTPS, so it must keep working.

The settings are described in `configuration.md` ("Local HTTPS"). In the commands,
`NAME` is the public name, `LAN_IP` the server's LAN address and `RESOLVER` the
router's. Pass the real values when you run them; never commit them.

### Activation (SNV first; PP only after SNV is proven)

1. **Check the host.** Nothing may use port 443 yet (`sudo ss -ltnp 'sport = :443'`
   prints no process), and a firewall on the host must allow 443 from the LAN.
2. **Choose how the challenge record is delegated** (airuleset provides the token):
   - *Delegated (safer):* public DNS gets `_acme-challenge.NAME` as a CNAME to a
     name in a separate, otherwise empty zone. The token can edit only that zone.
     Two sites should get two different targets.
   - *Direct:* there is no CNAME; the token can edit the zone of NAME.

   Either way the token needs Zone Read and DNS Edit on that one zone. It is stored
   as the GitHub secret `PRESENTER_ACME_DNS_TOKEN`.
3. **Trial with the staging CA.** Set the variables `SNV_TLS_NAME` = NAME and
   `SNV_ACME_DIRECTORY` = `https://acme-staging-v02.api.letsencrypt.org/directory`,
   then deploy. Within a few minutes `curl -s http://LAN_IP/healthz` must show
   `"https": {"state": "serving", …}` with a `root` that is NOT `ISRG Root X1`.
   `renewal.lastError` says what is wrong otherwise. Browsers do not trust this
   certificate; it only proves the token, the DNS part and port 443.
4. **The real certificate.** Delete the variable `SNV_ACME_DIRECTORY` and deploy
   again. `/healthz` must show `"state": "serving"` and `"root": "ISRG Root X1"`.
5. **Prove it before any router change**, from another machine on the church LAN:

   ```bash
   curl -sS --resolve NAME:443:LAN_IP https://NAME/healthz        # valid certificate, "serving"
   curl -sS -o /dev/null -w '%{http_code}\n' --resolve NAME:443:LAN_IP https://NAME/ui/tablet   # 200
   curl -sS -o /dev/null -w '%{http_code}\n' http://LAN_IP/ui/tablet                            # 200, as before
   ```

   Never add `-k`: the certificate check is the point. Also open the app from
   outside the church and check that the Access login and the tunnel still work.
6. **Router entry.** Ask the router's owner (presenter never changes a router) for
   a **CNAME from NAME to a local-only name** that has one A record with LAN_IP.
   Never an A record for NAME itself: AAAA and HTTPS (type 65) questions would
   still go out, and iOS follows Cloudflare's answer, so the Home Screen app would
   stay on the tunnel (fohmixer#26). Do this between events.
7. **Check the LAN's answers**, from a machine on that LAN:

   ```bash
   python3 scripts/ops/check_lan_dns.py --name NAME --resolver RESOLVER --expect LAN_IP
   ```
8. **Check the real devices**, above all the iPad with iOS 12.5. Only the device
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
9. Only then may `check_lan_dns.py` become part of the SNV deploy, and only then
   does PP follow (`PP_TLS_NAME`, its own router entry).

### What to watch

`https` on `/healthz`: `state` is `serving`, `renewal.failures` is 0 and
`certificate.daysLeft` goes up again after a renewal. With a 90-day certificate and
no suggestion from the CA, the renewal is due at 30 days left. Failing renewals
with fewer than 20 days left need a person, and a certificate close to its end
means the rollback below, BEFORE it expires.

The waits between attempts are deliberate (Let's Encrypt's limits) and survive a
restart. After the cause is fixed, an earlier attempt can be forced: stop the
service, delete `attempts.json` in the CA's folder under `/opt/presenter/tls/`, and
start it. Do this once per fix: five failed checks in an hour, or five certificates
in a week, block the name for that long.

### Rollback

The order matters: **the router entry goes first.** While it exists, the public name
leads church devices to port 443, and switching that off cuts them off.

1. **At once, for the service in progress:** open `http://LAN_IP/ui/tablet`. Port 80
   does not depend on the certificate, the router entry or the internet. (It is
   another address, so the Home Screen icon does not open it.)
2. **Ask the router's owner to remove the CNAME for NAME** and to flush the router's
   DNS cache.
3. **Check it** on the church LAN: `nslookup NAME RESOLVER` gives Cloudflare
   addresses again, and `check_lan_dns.py` now FAILS, which is correct here.
4. **Reconnect the devices:** close the app, switch Wi-Fi off and on (this clears the
   device's DNS cache) and open it again. Switch a verse. In the journal the request
   now comes through the tunnel. The internet line is needed again, as before #1011.
5. **Only now switch local HTTPS off**, if it has to go: delete the variable
   `SNV_TLS_NAME` and deploy. Without a deploy, on the host:

   ```bash
   sudo rm /etc/presenter/tls.env
   sudo systemctl daemon-reload
   sudo systemctl restart presenter      # a few seconds without the app
   curl -s http://localhost/healthz      # no "https" key any more
   ```

   Delete the variable too, or the next deploy switches it on again.
6. The files in `/opt/presenter/tls/` may stay; a later activation uses the
   certificate while it is valid. If the token may have leaked, revoke it at
   Cloudflare. If the key file may have leaked, also remove the folder; the next
   activation gets a new key.

An older release that does not know local HTTPS ignores `tls.env` and does not
listen on 443. So before going back to a version older than #1011, do steps 1 to 4.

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

The tunnel terminates HTTPS at Cloudflare's edge. If the browser shows a cert error, the request is not actually reaching Cloudflare — verify DNS. `dig presenter-dev.newlevel.media` should return a Cloudflare IP. At a church with local HTTPS (#1011, above) the name leads to the server instead: look at `https` on the server's `/healthz`.

## Notes

- Tunnel credentials live at `/etc/cloudflared/<tunnel-id>.json` on each target, chmod 600, owned by root.
- The tunnel runs as the `cloudflared.service` systemd unit and starts automatically on boot.
- Each tunnel is tied to a single machine (one-to-one). The cross-machine tunnel-sharing setup is more complex and out of scope here.
- Traffic is TLS end-to-end (Cloudflare ↔ cloudflared daemon ↔ localhost). The tunnel needs no certificate from us; local HTTPS (#1011, above) has its own.
