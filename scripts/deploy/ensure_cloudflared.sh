#!/usr/bin/env bash
set -euo pipefail
# Make a host's Cloudflare tunnel run with the configured token (#1009).
#   * A running tunnel whose token did not change is LEFT ALONE. Every deploy used to
#     reinstall it; on 2026-11-29 the stop hung for 90 s and cut the public hostname.
#   * A change that fails for any reason is UNDONE: the files go back, the old tunnel is
#     started again, and the deploy still fails.
#
# Runs as root ON the host. The token arrives as the first line of bash's stdin, followed by
# this script (deploy-site.yml, pipeline.yml), so it is in no ssh argument:
#
#   { printf 'CLOUDFLARED_TOKEN=%q\n' "$TUNNEL_TOKEN"; cat scripts/deploy/ensure_cloudflared.sh; } |
#     ssh deploy-target "sudo bash -s -- service"
#   ... "sudo bash -s -- prba <etc_dir> <unit file>"     (PRBA's own unit, never the shared one)
#
# Which token counts (cloudflared's own order, `runCommand`: the token, by argument or
# TUNNEL_TOKEN, beats the token file, by argument or TUNNEL_TOKEN_FILE):
#   * in use now     = the RUNNING process's arguments and environment;
#   * the next start = systemd's merged ExecStart and Environment. Both come after the
#     drop-ins: SNV has one that replaces ExecStart to add `--protocol http2`, with the
#     token on that line, so the unit file alone says nothing.
# Since 2026.7.2 `cloudflared service install` writes the token to a file and starts the
# service with --token-file (before that: --token). A file with the right token does not
# prove that the process read it: the file must not have changed since the process started
# (`read_by_the_process`). The tunnel is left alone only when it is active and both use
# the configured token.
#
# Drop-ins (service mode) are never deleted. On a token change, one that repeats the
# INSTALLED token gets the new one in place and keeps everything else. One with any other
# token was set by hand, and nobody here knows which of the two is right: the script stops
# BEFORE it changes anything and names the file.
#
# The units are `Type=notify`, and cloudflared reports "ready" only once it is connected. So a
# well-formed but revoked token makes the start fail, and the change is undone.
#
# A token is never printed, and only `cloudflared service install` gets it as an argument
# (the only way to install). Everything else is done by bash builtins. The copies for the
# way back are root-only in /run (memory) and are always removed.

# Overridable only by scripts/deploy/test_ensure_cloudflared.py, never in a deploy.
SYSTEMD_DIR="${SYSTEMD_DIR:-/etc/systemd/system}"
PROC_DIR="${PROC_DIR:-/proc}"
TOKEN_FILE="${TOKEN_FILE:-/etc/cloudflared/token}" # cloudflared's own, see `tokenPath`
BACKUP_PARENT="${BACKUP_PARENT:-/run}"
SETTLE_SECONDS="${SETTLE_SECONDS:-3}"

umask 077
BACKUP_DIR=""
TEMP_FILES=()

cleanup() {
  [ -z "$BACKUP_DIR" ] || rm -rf -- "$BACKUP_DIR"
  [ ${#TEMP_FILES[@]} -eq 0 ] || rm -f -- "${TEMP_FILES[@]}"
}
trap cleanup EXIT

# Output must never end the script: when the deploy's connection is lost, nobody reads it.
trap '' PIPE
say() {
  echo "$1" || true
}

complain() {
  echo "::error::$1" >&2 || true
}

fail() {
  complain "$1"
  exit 1
}

# ── Which token ──────────────────────────────────────────────────────────────

# A tunnel token is base64 of {"a": account, "t": tunnel id, "s": base64 secret}
# (cloudflared's ParseToken). A truncated one is still base64, but no JSON any more.
is_token() {
  local json
  [[ "$1" =~ ^[A-Za-z0-9+/]+={0,2}$ ]] && ((${#1} % 4 == 0)) || return 1
  json=$(printf '%s' "$1" | base64 -d 2>/dev/null | tr -d '\0') || return 1
  [[ "$json" =~ ^[[:space:]]*\{[^{}]*\}[[:space:]]*$ ]] || return 1
  [[ "$json" =~ \"a\"[[:space:]]*:[[:space:]]*\"[^\"]+\" ]] || return 1
  [[ "$json" =~ \"t\"[[:space:]]*:[[:space:]]*\"[0-9a-fA-F]{8}(-[0-9a-fA-F]{4}){3}-[0-9a-fA-F]{12}\" ]] || return 1
  [[ "$json" =~ \"s\"[[:space:]]*:[[:space:]]*\"([A-Za-z0-9+/]+={0,2})\" ]] &&
    ((${#BASH_REMATCH[1]} % 4 == 0))
}

# The first match of regex $2 in text $1, comment lines ignored; empty when there is none.
first_match() {
  local line
  while IFS= read -r line; do
    [[ "$line" =~ ^[[:space:]]*[#\;] ]] && continue
    if [[ "$line" =~ $2 ]]; then
      printf '%s' "${BASH_REMATCH[1]}"
      return 0
    fi
  done <<<"$1"
}

# Where cloudflared would take its token from, with the arguments $1 and the environment
# $2 (one text can be both): `token:<token>`, `file:<path>` or nothing.
token_source() {
  local quote="[\"']?" found
  for found in \
    "$(first_match "$1" "--token[=[:space:]]+$quote([A-Za-z0-9+/_-]+=*)")" \
    "$(first_match "$2" "TUNNEL_TOKEN=$quote([A-Za-z0-9+/_-]+=*)")"; do
    if [ -n "$found" ]; then
      printf 'token:%s' "$found"
      return 0
    fi
  done
  for found in \
    "$(first_match "$1" "--token-file[=[:space:]]+$quote([^\"'[:space:];]+)")" \
    "$(first_match "$2" "TUNNEL_TOKEN_FILE=$quote([^\"'[:space:];]+)")"; do
    if [ -n "$found" ]; then
      printf 'file:%s' "$found"
      return 0
    fi
  done
}

# The token a source stands for right now; empty when there is none.
token_of() {
  local content
  case "$1" in
    token:*) printf '%s' "${1#token:}" ;;
    file:*)
      [ -r "${1#file:}" ] || return 0
      content=$(<"${1#file:}")
      first_match "$content" '^[[:space:]]*([A-Za-z0-9+/_-]+=*)[[:space:]]*$'
      ;;
  esac
}

# The token source the unit's main process was started with.
running_source() {
  local pid args=() env=() old_ifs="$IFS"
  pid=$(systemctl show -p MainPID --value "$1")
  [[ "$pid" =~ ^[1-9][0-9]*$ ]] || return 0
  # The process may be gone by now: then nothing is running.
  { mapfile -d '' -t args <"$PROC_DIR/$pid/cmdline"; } 2>/dev/null || return 0
  { mapfile -d '' -t env <"$PROC_DIR/$pid/environ"; } 2>/dev/null || return 0
  IFS=$'\n' # one variable a line
  env=("${env[*]}")
  IFS="$old_ifs"
  token_source "${args[*]}" "${env[0]}"
}

next_source() {
  token_source "$(systemctl show -p ExecStart --value "$1")" \
    "$(systemctl show -p Environment --value "$1")"
}

# Did unit $1's process start after the last change of file $2, so that it read what is
# in it now? A file's ctime moves with every change and cannot be set back. The start is
# known twice: as the clock showed it then, and counted back from now by the monotonic
# clock. They differ when the clock was set in between, and a change after the start then
# carries a time after at least one of them. So the file must be older than BOTH.
read_by_the_process() {
  local shown recorded monotonic now uptime changed counted
  shown=$(systemctl show -p ExecMainStartTimestamp --value --timestamp=us+utc "$1")
  monotonic=$(systemctl show -p ExecMainStartTimestampMonotonic --value "$1")
  if ! [[ "$shown" == *UTC && "$monotonic" =~ ^[1-9][0-9]*$ ]]; then
    fail "cannot tell when $1 was started (systemd 247 or newer is needed): nothing was changed"
  fi
  recorded=$(date -d "$shown" +%s%6N)
  now=$(date +%s%6N)
  read -r uptime _ </proc/uptime
  counted=$((now - (10#${uptime/./}0000 - monotonic)))
  # /proc/uptime counts in 10 ms.
  counted=$((counted - 20000))
  changed=$(stat -c '%.6Z' "$2")
  changed=${changed/./}
  ((changed < recorded && changed < counted))
}

# Is the unit active, and do both its process and its next start use the configured token?
uses_the_token() {
  local running next
  systemctl is-active --quiet "$1" || return 1
  running=$(running_source "$1")
  [ "$(token_of "$running")" = "$CLOUDFLARED_TOKEN" ] || return 1
  if [[ "$running" == file:* ]]; then
    read_by_the_process "$1" "${running#file:}" || return 1
  fi
  # Nothing here: an EnvironmentFile, which only the running process shows.
  next=$(next_source "$1")
  [ -z "$next" ] || [ "$(token_of "$next")" = "$CLOUDFLARED_TOKEN" ]
}

leave_alone() {
  # `enable` without --now changes the boot links only, never the running tunnel.
  systemctl is-enabled --quiet "$1" || systemctl enable "$1"
  say "$1: token unchanged and the tunnel is running, left alone"
}

# ── Changing it, and the way back ────────────────────────────────────────────

# Replace a file's content in one step; its owner and mode are kept (a new file: root, $3).
write_file() {
  local path="$1" content="$2" mode="$3" tmp
  tmp=$(mktemp "$path.XXXXXX") # 0600, and no .conf / .service suffix: systemd ignores it
  TEMP_FILES+=("$tmp")
  if printf '%s\n' "$content" >"$tmp" &&
    if [ -e "$path" ]; then
      chown --reference="$path" "$tmp" && chmod --reference="$path" "$tmp"
    else
      chmod "$mode" "$tmp"
    fi &&
    mv -f "$tmp" "$path"; then
    return 0
  fi
  rm -f "$tmp"
  complain "cannot write $path"
  return 1
}

# change <unit> <function> <file>...: run the function; if it fails, put every file back
# (removing the ones that were not there) and start the old tunnel again.
change() {
  local unit="$1" apply="$2" files active="" enabled="" timer="" n status=0 back=0
  shift 2
  files=("$@")

  # From here to the end nothing may stop it half way, not even a lost connection. The
  # commands it starts inherit this.
  trap '' HUP INT TERM

  BACKUP_DIR=$(mktemp -d "$BACKUP_PARENT/ensure-cloudflared.XXXXXX")
  for n in "${!files[@]}"; do
    [ ! -e "${files[n]}" ] || cp -a -- "${files[n]}" "$BACKUP_DIR/$n"
  done
  systemctl is-active --quiet "$unit" && active=yes
  systemctl is-enabled --quiet "$unit" && enabled=yes
  systemctl is-active --quiet cloudflared-update.timer && timer=yes

  # A subshell, and not in a condition: that would switch `set -e` off inside it.
  set +e
  (
    trap - EXIT
    set -e
    "$apply"
  )
  status=$?
  set -e
  if [ "$status" -eq 0 ]; then
    say "$unit: running with the configured token"
    return
  fi

  say "$unit: the change failed, putting the old state back"
  systemctl stop "$unit" || true
  for n in "${!files[@]}"; do
    if [ -e "$BACKUP_DIR/$n" ]; then
      mkdir -p -- "$(dirname -- "${files[n]}")" && cp -a -- "$BACKUP_DIR/$n" "${files[n]}" || back=1
    else
      rm -f -- "${files[n]}" || back=1
    fi
  done
  systemctl daemon-reload || back=1
  systemctl reset-failed "$unit" 2>/dev/null || true
  if [ -n "$enabled" ]; then
    systemctl enable "$unit" || back=1
  else
    systemctl disable "$unit" 2>/dev/null || true
  fi
  if [ -n "$timer" ]; then
    systemctl start cloudflared-update.timer || say "cloudflared-update.timer was not started"
  fi
  [ "$back" -eq 0 ] || complain "$unit: not every file could be put back: ${files[*]}"
  if [ -z "$active" ]; then
    fail "$unit could not be started with the configured token. The change was undone; the tunnel was not running before either."
  fi
  if systemctl restart "$unit" && systemctl is-active --quiet "$unit"; then
    fail "$unit could not be started with the configured token (is it revoked?). The change was undone and the old tunnel is running again."
  fi
  fail "$unit could not be started with the configured token. The change was undone, but the old tunnel is NOT running: the public hostname is down. Check the host's connection, then 'systemctl status $unit' on it."
}

# The end of every change. `systemctl` waited until the tunnel was connected.
check_the_change() {
  sleep "$SETTLE_SECONDS"
  uses_the_token "$1" || {
    complain "$1 does not run with the configured token after the change: check its drop-ins on the host ('systemctl cat' shows the token)"
    return 1
  }
}

# ── The shared cloudflared.service ───────────────────────────────────────────

INSTALLED_TOKEN=""
STALE_DROP_INS=()

install_cloudflared() {
  local deb
  deb=$(mktemp --suffix=.deb)
  TEMP_FILES+=("$deb")
  wget -q https://github.com/cloudflare/cloudflared/releases/latest/download/cloudflared-linux-amd64.deb -O "$deb"
  dpkg -i "$deb"
}

apply_service() {
  local conf text
  for conf in "${STALE_DROP_INS[@]}"; do
    text=$(<"$conf")
    write_file "$conf" "${text//"$INSTALLED_TOKEN"/$CLOUDFLARED_TOKEN}" 600
    say "$conf: the token was replaced, the rest is unchanged"
  done
  # Removes the units and the token file. Fails when nothing is installed; a failure that
  # matters makes the install below fail.
  cloudflared service uninstall || say "cloudflared: nothing was uninstalled"
  cloudflared service install "$CLOUDFLARED_TOKEN"
  systemctl daemon-reload
  systemctl enable --now cloudflared
  check_the_change cloudflared
}

ensure_service() {
  local unit=cloudflared unit_file conf text source found confs=()
  command -v cloudflared >/dev/null 2>&1 || install_cloudflared
  systemctl daemon-reload # `show` below must read what is on disk; it restarts nothing

  # Every drop-in is judged before anything changes.
  unit_file="$SYSTEMD_DIR/$unit.service"
  if [ -f "$unit_file" ]; then
    text=$(<"$unit_file")
    INSTALLED_TOKEN=$(token_of "$(token_source "$text" "$text")")
  fi
  for conf in "$SYSTEMD_DIR/$unit.service.d"/*.conf; do
    [ -e "$conf" ] || continue
    confs+=("$conf")
    text=$(<"$conf")
    source=$(token_source "$text" "$text")
    # cloudflared's own token file is written by the install.
    if [ -z "$source" ] || [ "$source" = "file:$TOKEN_FILE" ]; then
      continue
    fi
    found=$(token_of "$source")
    [ "$found" = "$CLOUDFLARED_TOKEN" ] && continue
    if [[ "$source" == file:* ]] || [ -z "$INSTALLED_TOKEN" ] || [ "$found" != "$INSTALLED_TOKEN" ]; then
      fail "$conf sets a tunnel token that is neither the configured one nor the installed one, or its own token file. The tunnel was not touched and nothing was changed: put the right token there or in the repository secret, then run the deploy again."
    fi
    STALE_DROP_INS+=("$conf")
  done

  if [ ${#STALE_DROP_INS[@]} -eq 0 ] && uses_the_token "$unit"; then
    leave_alone "$unit"
    return
  fi
  say "$unit: the token changed or the tunnel is missing / not running, installing it"
  change "$unit" apply_service "$unit_file" "$SYSTEMD_DIR/cloudflared-update.service" \
    "$SYSTEMD_DIR/cloudflared-update.timer" "$TOKEN_FILE" "${confs[@]}"
}

# ── PRBA (#918): its own unit on a shared host, its token in an EnvironmentFile ──

PRBA_ENV_FILE=""
PRBA_UNIT_FILE=""
PRBA_UNIT=""

apply_prba() {
  write_file "$PRBA_ENV_FILE" "TUNNEL_TOKEN=$CLOUDFLARED_TOKEN" 600
  chmod 600 "$PRBA_ENV_FILE"
  write_file "$PRBA_UNIT_FILE" "$PRBA_UNIT" 644
  systemctl daemon-reload
  systemctl enable cloudflared-prba
  systemctl restart cloudflared-prba
  check_the_change cloudflared-prba
}

ensure_prba() {
  local unit=cloudflared-prba etc_dir="$1" source="$2" bin
  bin=$(command -v cloudflared) || fail "cloudflared is not installed on this host, nothing was changed"
  PRBA_ENV_FILE="$etc_dir/cloudflared.env"
  PRBA_UNIT_FILE="$SYSTEMD_DIR/$unit.service"
  PRBA_UNIT=$(sed "s#^ExecStart=.*#ExecStart=$bin tunnel --no-autoupdate run#" "$source")
  install -d -m 755 "$etc_dir"

  # Both files must be what they should be, and the process must have started after the
  # unit was written: an earlier change may have stopped before its restart.
  if [ -f "$PRBA_ENV_FILE" ] && [ -f "$PRBA_UNIT_FILE" ] &&
    [ "$(<"$PRBA_ENV_FILE")" = "TUNNEL_TOKEN=$CLOUDFLARED_TOKEN" ] &&
    [ "$(<"$PRBA_UNIT_FILE")" = "$PRBA_UNIT" ] &&
    uses_the_token "$unit" && read_by_the_process "$unit" "$PRBA_UNIT_FILE"; then
    chmod 600 "$PRBA_ENV_FILE"
    leave_alone "$unit"
    return
  fi
  say "$unit: the token or the unit changed, or the tunnel is not running, restarting it"
  change "$unit" apply_prba "$PRBA_ENV_FILE" "$PRBA_UNIT_FILE"
}

main() {
  CLOUDFLARED_TOKEN="${CLOUDFLARED_TOKEN:-}"
  # A secret pasted with a trailing newline is still the same token.
  CLOUDFLARED_TOKEN="${CLOUDFLARED_TOKEN%"${CLOUDFLARED_TOKEN##*[![:space:]]}"}"
  is_token "$CLOUDFLARED_TOKEN" ||
    fail "the tunnel token is empty, truncated or malformed: nothing was changed"
  case "${1:-}" in
    service) ensure_service ;;
    prba) ensure_prba "${2:?etc dir}" "${3:?unit file}" ;;
    *) fail "usage: ensure_cloudflared.sh service | prba <etc_dir> <unit file>" ;;
  esac
}

# bash reads this script from stdin: no command in it may read the rest of it.
main "$@" </dev/null
