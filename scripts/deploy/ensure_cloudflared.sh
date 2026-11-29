#!/usr/bin/env bash
set -euo pipefail
# Make a host's Cloudflare tunnel run with the configured token (#1009) and LEAVE A RUNNING
# TUNNEL ALONE when the token did not change. Every deploy used to reinstall it; on
# 2026-11-29 the stop hung for 90 s and cut the public hostname during the service.
#
# Runs as root ON the host. The token arrives as the first line of bash's stdin, followed by
# this script (deploy-site.yml, pipeline.yml), so it is in no ssh argument:
#
#   { printf 'CLOUDFLARED_TOKEN=%q\n' "$TUNNEL_TOKEN"; cat scripts/deploy/ensure_cloudflared.sh; } |
#     ssh deploy-target "sudo bash -s -- service"
#   ... "sudo bash -s -- prba <etc_dir> <unit file>"     (PRBA's own unit, never the shared one)
#
# Which token counts:
#   * in use now    = the RUNNING process's own arguments, else its environment;
#   * the next start = systemd's merged ExecStart, else its merged Environment. Both come
#     after the drop-ins: SNV has one that replaces ExecStart to add `--protocol http2`,
#     with the token on that line, so the unit file alone says nothing.
# The tunnel is left alone only when it is active and both are the configured token.
#
# Drop-ins (service mode) are never deleted. On a token change, one that repeats the INSTALLED
# unit's token gets the new token in place and keeps everything else. One with any other token
# was set by hand, and nobody here knows which of the two is right: the script stops BEFORE
# it changes anything and names the file. After a reinstall the running token is checked.
#
# A token is never printed, and only `cloudflared service install` gets it as an argument
# (the only way to install, as before). Everything else is done by bash builtins.

# Overridable only by scripts/deploy/test_ensure_cloudflared.py, never in a deploy.
SYSTEMD_DIR="${SYSTEMD_DIR:-/etc/systemd/system}"
PROC_DIR="${PROC_DIR:-/proc}"
SETTLE_SECONDS="${SETTLE_SECONDS:-3}"

fail() {
  echo "::error::$1" >&2
  exit 1
}

# The first tunnel token in a text (a unit, a drop-in, systemd's merged properties or a
# process's arguments), comment lines ignored; empty when there is none.
token_in() {
  local line
  while IFS= read -r line; do
    [[ "$line" =~ ^[[:space:]]*[#\;] ]] && continue
    if [[ "$line" =~ --token[=[:space:]]+[\"\']?([A-Za-z0-9+/_-]+=*) ]] ||
      [[ "$line" =~ TUNNEL_TOKEN=[\"\']?([A-Za-z0-9+/_-]+=*) ]]; then
      printf '%s' "${BASH_REMATCH[1]}"
      return 0
    fi
  done <<<"$1"
}

# The token the unit's main process was started with.
running_token() {
  local pid args=() env=() found entry
  pid=$(systemctl show -p MainPID --value "$1")
  [[ "$pid" =~ ^[1-9][0-9]*$ ]] || return 0
  # The process may be gone by now: then nothing is running.
  mapfile -d '' -t args 2>/dev/null <"$PROC_DIR/$pid/cmdline" || return 0
  found=$(token_in "${args[*]}")
  if [ -z "$found" ]; then
    mapfile -d '' -t env 2>/dev/null <"$PROC_DIR/$pid/environ" || return 0
    for entry in "${env[@]}"; do
      [[ "$entry" == TUNNEL_TOKEN=* ]] && found="${entry#TUNNEL_TOKEN=}"
    done
  fi
  printf '%s' "$found"
}

# The token the unit's next start would use; empty when it is in neither property
# (an EnvironmentFile): then only the running process can tell.
next_token() {
  local found
  found=$(token_in "$(systemctl show -p ExecStart --value "$1")")
  [ -n "$found" ] || found=$(token_in "$(systemctl show -p Environment --value "$1")")
  printf '%s' "$found"
}

# Is the unit active, and do both its process and its next start use the configured token?
uses_the_token() {
  local next
  systemctl is-active --quiet "$1" || return 1
  [ "$(running_token "$1")" = "$CLOUDFLARED_TOKEN" ] || return 1
  next=$(next_token "$1")
  [ -z "$next" ] || [ "$next" = "$CLOUDFLARED_TOKEN" ]
}

leave_alone() {
  # `enable` without --now changes the boot links only, never the running tunnel.
  systemctl is-enabled --quiet "$1" || systemctl enable "$1"
  echo "$1: token unchanged and the tunnel is running, left alone"
}

# Replace a file's content in one step; its owner and mode are kept (a new file: root, $3).
write_file() {
  local path="$1" content="$2" mode="$3" tmp
  tmp=$(mktemp "$path.XXXXXX") # 0600, and no .conf / .service suffix: systemd ignores it
  if ! printf '%s\n' "$content" >"$tmp"; then
    rm -f "$tmp"
    fail "cannot write $path"
  fi
  if [ -e "$path" ]; then
    chown --reference="$path" "$tmp"
    chmod --reference="$path" "$tmp"
  else
    chmod "$mode" "$tmp"
  fi
  mv -f "$tmp" "$path"
}

ensure_service() {
  local unit=cloudflared installed="" conf text found stale=()
  if ! command -v cloudflared >/dev/null 2>&1; then
    wget -q https://github.com/cloudflare/cloudflared/releases/latest/download/cloudflared-linux-amd64.deb -O /tmp/cf.deb
    dpkg -i /tmp/cf.deb
    rm /tmp/cf.deb
  fi
  systemctl daemon-reload # `show` below must read what is on disk; it restarts nothing

  # Every drop-in is judged before anything changes.
  if [ -f "$SYSTEMD_DIR/$unit.service" ]; then
    installed=$(token_in "$(<"$SYSTEMD_DIR/$unit.service")")
  fi
  for conf in "$SYSTEMD_DIR/$unit.service.d"/*.conf; do
    [ -e "$conf" ] || continue
    found=$(token_in "$(<"$conf")")
    if [ -z "$found" ] || [ "$found" = "$CLOUDFLARED_TOKEN" ]; then
      continue
    fi
    if [ -z "$installed" ] || [ "$found" != "$installed" ]; then
      fail "$conf carries a tunnel token that is neither the configured one nor the installed one. The tunnel was not touched: put the right token in the drop-in or in the repository secret, then run the deploy again."
    fi
    stale+=("$conf")
  done

  if [ ${#stale[@]} -eq 0 ] && uses_the_token "$unit"; then
    leave_alone "$unit"
    return
  fi

  echo "$unit: the token changed or the tunnel is missing / not running, installing it"
  for conf in "${stale[@]}"; do
    text=$(<"$conf")
    write_file "$conf" "${text//"$installed"/$CLOUDFLARED_TOKEN}" 600
    echo "$conf: the token was replaced, the rest is unchanged"
  done
  # Fails when nothing is installed; a failure that matters makes the install below fail.
  cloudflared service uninstall || echo "$unit: nothing was uninstalled"
  cloudflared service install "$CLOUDFLARED_TOKEN"
  systemctl daemon-reload
  systemctl enable --now "$unit"
  uses_the_token "$unit" ||
    fail "$unit does not run with the configured token after the install: check its drop-ins (systemctl cat shows the token, so run it only on the host)."
  echo "$unit: running with the configured token"
}

# PRBA (#918): its own unit on a shared host, its token in a root-only EnvironmentFile.
ensure_prba() {
  local unit=cloudflared-prba etc_dir="$1" source="$2" changed="" bin env_file unit_file want_env want_unit
  bin=$(command -v cloudflared) || fail "cloudflared is not installed on this host"
  env_file="$etc_dir/cloudflared.env"
  unit_file="$SYSTEMD_DIR/$unit.service"
  want_env="TUNNEL_TOKEN=$CLOUDFLARED_TOKEN"
  want_unit=$(sed "s#^ExecStart=.*#ExecStart=$bin tunnel --no-autoupdate run#" "$source")

  install -d -m 755 "$etc_dir"
  if [ ! -f "$env_file" ] || [ "$(<"$env_file")" != "$want_env" ]; then
    write_file "$env_file" "$want_env" 600
  fi
  chmod 600 "$env_file"
  if [ ! -f "$unit_file" ] || [ "$(<"$unit_file")" != "$want_unit" ]; then
    write_file "$unit_file" "$want_unit" 644
    changed=yes
  fi
  systemctl daemon-reload

  # A new token shows in the running process, so a half-done change is caught as well.
  if [ -z "$changed" ] && uses_the_token "$unit"; then
    leave_alone "$unit"
    return
  fi
  echo "$unit: the token or the unit changed, or the tunnel is not running, restarting it"
  systemctl enable "$unit"
  systemctl restart "$unit"
  sleep "$SETTLE_SECONDS"
  uses_the_token "$unit" || fail "$unit does not run with the configured token after the restart"
  echo "$unit: running with the configured token"
}

main() {
  CLOUDFLARED_TOKEN="${CLOUDFLARED_TOKEN:-}"
  # A secret pasted with a trailing newline is still the same token.
  CLOUDFLARED_TOKEN="${CLOUDFLARED_TOKEN%"${CLOUDFLARED_TOKEN##*[![:space:]]}"}"
  [[ "$CLOUDFLARED_TOKEN" =~ ^[A-Za-z0-9+/_-]+=*$ ]] ||
    fail "the tunnel token is empty or malformed, nothing was changed"
  case "${1:-}" in
    service) ensure_service ;;
    prba) ensure_prba "${2:?etc dir}" "${3:?unit file}" ;;
    *) fail "usage: ensure_cloudflared.sh service | prba <etc_dir> <unit file>" ;;
  esac
}

# bash reads this script from stdin: no command in it may read the rest of it.
main "$@" </dev/null
