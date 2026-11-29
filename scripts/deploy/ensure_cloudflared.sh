#!/usr/bin/env bash
set -euo pipefail
# The workflows' tunnel commands, moved here unchanged (#1009): every deploy reinstalls.
main() {
  if [ "$1" = prba ]; then
    install -d -m 755 "$2"
    (umask 077 && printf 'TUNNEL_TOKEN=%s\n' "$CLOUDFLARED_TOKEN" > "$2/cloudflared.env")
    sed "s#^ExecStart=.*#ExecStart=$(command -v cloudflared) tunnel --no-autoupdate run#" "$3" \
      > "${SYSTEMD_DIR:-/etc/systemd/system}/cloudflared-prba.service"
    systemctl daemon-reload
    systemctl enable cloudflared-prba
    systemctl restart cloudflared-prba
    return
  fi
  cloudflared service uninstall 2>/dev/null || true
  cloudflared service install "$CLOUDFLARED_TOKEN"
  systemctl enable --now cloudflared
}
main "$@" </dev/null
