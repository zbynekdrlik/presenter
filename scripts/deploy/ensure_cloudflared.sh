#!/usr/bin/env bash
set -euo pipefail
# Make a host's Cloudflare tunnel run with the configured token (#1009).
#   * A running tunnel whose token is right and in its place is LEFT ALONE. Every deploy used to
#     reinstall it; on 2026-11-29 the stop hung for 90 s and cut the public hostname.
#   * The shared tunnel's token is in ONE place, cloudflared's own file ($TOKEN_FILE, root,
#     0600), and cloudflared reads it there (--token-file, since 2025.4.0). Every user of the
#     host can read a unit, a drop-in and a command line, so one found there is moved.
#   * A change that fails for any reason is UNDONE: the files go back, the tunnel is left
#     as it was (running, or being restarted by systemd, is started again), and the deploy
#     still fails.
#   * A tunnel systemd is restarting (`activating`, after a lost connection) with the
#     configured token in its place is not changed: the script waits for it, or starts it, and leaves
#     it retrying.
#   * One run at a time: a root-only lock, taken before any state is read and held until
#     the end, the way back included.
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
#     drop-ins: SNV has one that replaces ExecStart to add `--protocol http2`, so the unit
#     file alone says nothing.
# A file with the right token does not prove that the process read it: the file must not
# have changed since the process started (`read_by_the_process`). The tunnel is left alone
# only when it is active and both use the configured token.
#
# The unit is this script's own (`service_unit`). `cloudflared service install` is not used:
# it needs the token as an argument, and before 2026.7.2 it writes it into the unit.
#
# Drop-ins (service mode) are never deleted. In one that repeats the installed or the
# configured token, the token is replaced by its file and everything else is kept. One with
# any other token was set by hand, and nobody here knows which of the two is right: the
# script stops BEFORE it changes anything and names the file. The same for a token in a form
# it cannot replace, and for an EnvironmentFile, whose token only the running process shows.
#
# The units are `Type=notify`, and cloudflared reports "ready" only once it is connected. So a
# well-formed but revoked token makes the start fail, and the change is undone.
#
# A token is never printed and is no command's argument: what touches it are bash builtins.
# The copies for the way back are root-only in /run (memory) and are always removed.
#
# The commands' own output goes to a root-only log on the host ($LOG_FILE), never to the
# deploy's connection: when that is lost, a command writing to it would die of SIGPIPE
# (cloudflared is written in Go, which does not keep an inherited "ignore SIGPIPE"). Only
# this script's own lines go to the deploy as well, and losing them stops nothing.

# Overridable only by scripts/deploy/test_ensure_cloudflared.py, never in a deploy.
SYSTEMD_DIR="${SYSTEMD_DIR:-/etc/systemd/system}"
PROC_DIR="${PROC_DIR:-/proc}"
TOKEN_FILE="${TOKEN_FILE:-/etc/cloudflared/token}" # cloudflared's own, see `tokenPath`
BACKUP_PARENT="${BACKUP_PARENT:-/run}"
SETTLE_SECONDS="${SETTLE_SECONDS:-3}"
LOCK_FILE="${LOCK_FILE:-/run/ensure-cloudflared.lock}"
# A stop has hung for 90 s (2026-11-29); a run waits for the one before it that long and more.
LOCK_WAIT_SECONDS="${LOCK_WAIT_SECONDS:-180}"
LOG_FILE="${LOG_FILE:-/var/log/ensure-cloudflared.log}"
# The log keeps the newest lines only (cut at the start of every run).
LOG_KEEP_LINES="${LOG_KEEP_LINES:-2000}"
# The units restart after 5 s and give a start 15 s.
ACTIVATING_WAIT_SECONDS="${ACTIVATING_WAIT_SECONDS:-25}"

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
# Until main() opens the log, fd 3 and 4 are the deploy's output itself.
exec 3>&1 4>&2
LOCK_FD=""
say() {
  echo "$1" >&3 || true
  echo "$1" || true
}

complain() {
  echo "::error::$1" >&4 || true
  echo "::error::$1" || true
}

# The commands that can leave a process behind (a package script, a helper) get neither
# the deploy's output nor the lock: a process that outlived the run would hold them. They
# run only after main() has taken the lock.
systemctl() { command systemctl "$@" 3>&- 4>&- {LOCK_FD}>&-; }
dpkg() { command dpkg "$@" 3>&- 4>&- {LOCK_FD}>&-; }
wget() { command wget "$@" 3>&- 4>&- {LOCK_FD}>&-; }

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
  json=${json//'\/'/'/'} # JSON may escape "/" (the secret is base64)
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
    "$(first_match "$1" "-token[=[:space:]]+$quote([A-Za-z0-9+/_-]+=*)")" \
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
# known twice: as the clock showed it then (systemd), and counted back from now with the
# kernel's start time of the process (/proc/<pid>/stat field 22, in clock ticks since boot,
# like /proc/uptime: both go on while the host sleeps; systemd's Monotonic stamps do not).
# The two differ when the clock was set in between, and a change after the start then
# carries a time after at least one of them. So the file must be older than BOTH.
# The limit: a clock set BACK after the start, by more than the time between the change
# and the start, makes a healthy tunnel look stale. It is restarted once, and then fine.
read_by_the_process() {
  local unit="$1" pid shown recorded stat fields tick start uptime now changed counted
  pid=$(systemctl show -p MainPID --value "$unit")
  if ! [[ "$pid" =~ ^[1-9][0-9]*$ ]]; then
    say "$unit: its process ended while it was checked"
    return 1
  fi
  shown=$(systemctl show -p ExecMainStartTimestamp --value --timestamp=us+utc "$unit")
  if [[ "$shown" != *UTC ]]; then
    fail "cannot tell when $unit was started (systemd 247 or newer is needed): nothing was changed"
  fi
  recorded=$(date -d "$shown" +%s%6N)
  # Gone by now: then it did not read anything.
  { stat=$(<"$PROC_DIR/$pid/stat"); } 2>/dev/null || return 1
  # The command name is in brackets and may hold spaces and brackets itself.
  read -r -a fields <<<"${stat##*) }"
  start=${fields[19]:-} # field 22; the fields after the name start at 3
  tick=$(getconf CLK_TCK)
  [[ "$start" =~ ^[0-9]+$ && "$tick" =~ ^[1-9][0-9]*$ ]] || return 1
  read -r uptime _ <"$PROC_DIR/uptime"
  now=$(date +%s%6N)
  counted=$((now - (10#${uptime%.*} * 1000000 + 10#${uptime#*.} * 10000) + start * 1000000 / tick))
  # Both are cut down to whole ticks (/proc/uptime to 10 ms): two of them earlier.
  counted=$((counted - 2 * 1000000 / tick))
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

state_of() {
  systemctl is-active "$1" 2>/dev/null || true
}

# Unit $1 will start with the configured token, and systemd is restarting it (it lost its
# connection): it is not changed. Wait for it, or start it, and leave it retrying.
# $2 is the check that it runs as it should (the same as before the wait). Returns 1 when it
# is not restarting, or runs otherwise after all.
wait_for_the_restart() {
  local unit="$1" runs_as_it_should="$2" deadline
  # The restart may have ended since the last look.
  case "$(state_of "$unit")" in
    active) ;;
    activating) say "$unit: systemd is restarting it, waiting for it (at most ${ACTIVATING_WAIT_SECONDS} s)" ;;
    *) return 1 ;;
  esac
  deadline=$((SECONDS + ACTIVATING_WAIT_SECONDS))
  while [ "$(state_of "$unit")" = activating ] && ((SECONDS < deadline)); do
    sleep 0.2
  done
  [ "$(state_of "$unit")" = active ] || systemctl start "$unit" || true
  if [ "$(state_of "$unit")" = active ]; then
    "$runs_as_it_should" "$unit" || return 1
    leave_alone "$unit"
    return 0
  fi
  fail "$unit starts with the configured token but cannot connect. Nothing was changed, and systemd keeps trying to start it: check the host's connection, then 'systemctl status $unit' on it."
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
  local unit="$1" apply="$2" files state wanted="" enabled="" n status=0 back=0
  shift 2
  files=("$@")

  # From here to the end nothing may stop it half way, not even a lost connection. The
  # commands it starts inherit this.
  trap '' HUP INT TERM

  BACKUP_DIR=$(mktemp -d "$BACKUP_PARENT/ensure-cloudflared.XXXXXX")
  for n in "${!files[@]}"; do
    [ ! -e "${files[n]}" ] || cp -a -- "${files[n]}" "$BACKUP_DIR/$n"
  done
  # Running, or being restarted by systemd: both are started again on the way back. So is
  # an enabled one that failed, and it is left retrying if that start fails.
  state=$(state_of "$unit")
  systemctl is-enabled --quiet "$unit" && enabled=yes
  case "$state" in
    active | activating | reloading) wanted=yes ;;
    failed) wanted="$enabled" ;;
  esac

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
  [ "$back" -eq 0 ] || complain "$unit: not every file could be put back: ${files[*]}"
  if [ -z "$wanted" ]; then
    fail "$unit could not be started with the configured token. The change was undone; the tunnel was not running before either."
  fi
  if systemctl restart "$unit" && systemctl is-active --quiet "$unit"; then
    fail "$unit could not be started with the configured token (is it revoked?). The change was undone and the old tunnel is running again."
  fi
  if [ "$(state_of "$unit")" = activating ]; then
    fail "$unit could not be started with the configured token. The change was undone, but the old tunnel is NOT running yet: systemd keeps trying to start it. Check the host's connection, then 'systemctl status $unit' on it."
  fi
  fail "$unit could not be started with the configured token. The change was undone, but the old tunnel is NOT running: the public hostname is down. Check the host's connection, then 'systemctl status $unit' on it."
}

# The end of every change: does it run as $2 wants, which is what the next deploy will ask?
# `systemctl` waited until the tunnel was connected.
check_the_change() {
  sleep "$SETTLE_SECONDS"
  "$2" "$1" || {
    complain "$1 does not run with the configured token after the change: check its drop-ins on the host ('systemctl cat' shows the token)"
    return 1
  }
}

# ── The shared cloudflared.service ───────────────────────────────────────────

SERVICE_UNIT_FILE=""
SERVICE_UNIT=""
# The drop-ins that hold the token, and their text without it.
DROP_INS=()
DROP_IN_TEXTS=()

install_cloudflared() {
  local deb
  deb=$(mktemp --suffix=.deb)
  TEMP_FILES+=("$deb")
  wget -q https://github.com/cloudflare/cloudflared/releases/latest/download/cloudflared-linux-amd64.deb -O "$deb"
  dpkg -i "$deb"
}

# The unit, with cloudflared at $1: the values of cloudflared's own installer, and a short
# stop, because the public hostname is down until the new process has started.
service_unit() {
  cat <<EOF
[Unit]
Description=cloudflared
After=network-online.target
Wants=network-online.target

[Service]
TimeoutStartSec=15
TimeoutStopSec=10
Type=notify
ExecStart=$1 --no-autoupdate tunnel run --token-file $TOKEN_FILE
Restart=on-failure
RestartSec=5s

[Install]
WantedBy=multi-user.target
EOF
}

# Drop-in text $1 with the token $2 replaced by its file, in the forms cloudflared reads.
with_the_file() {
  local text="$1"
  text=${text//"--token $2"/"--token-file $TOKEN_FILE"}
  text=${text//"--token=$2"/"--token-file=$TOKEN_FILE"}
  text=${text//"TUNNEL_TOKEN=$2"/"TUNNEL_TOKEN_FILE=$TOKEN_FILE"}
  printf '%s' "$text"
}

apply_service() {
  local n
  mkdir -p -m 755 -- "$(dirname -- "$TOKEN_FILE")"
  rm -f -- "$TOKEN_FILE" # a new file is root's and 0600, whatever the old one was
  write_file "$TOKEN_FILE" "$CLOUDFLARED_TOKEN" 600
  write_file "$SERVICE_UNIT_FILE" "$SERVICE_UNIT" 644
  for n in "${!DROP_INS[@]}"; do
    write_file "${DROP_INS[n]}" "${DROP_IN_TEXTS[n]}" 644
    say "${DROP_INS[n]}: the token is read from its file now, the rest is unchanged"
  done
  systemctl daemon-reload
  systemctl enable cloudflared
  systemctl restart cloudflared
  check_the_change cloudflared service_runs_as_it_should
}

# Is the token on disk only in a file of root's?
files_are_right() {
  [ ${#DROP_INS[@]} -eq 0 ] && [ -f "$SERVICE_UNIT_FILE" ] &&
    [ "$(<"$SERVICE_UNIT_FILE")" = "$SERVICE_UNIT" ] &&
    [ -O "$TOKEN_FILE" ] && [ "$(stat -c %a "$TOKEN_FILE")" = 600 ]
}

service_runs_as_it_should() {
  uses_the_token "$1" && [[ "$(running_source "$1")" == file:* ]]
}

ensure_service() {
  local unit=cloudflared conf text moved source token installed="" confs=()
  command -v cloudflared >/dev/null 2>&1 || install_cloudflared
  systemctl daemon-reload # `show` below must read what is on disk; it restarts nothing

  # Every drop-in is judged before anything changes.
  SERVICE_UNIT_FILE="$SYSTEMD_DIR/$unit.service"
  SERVICE_UNIT=$(service_unit "$(readlink -f "$(command -v cloudflared)")")
  if [ -f "$SERVICE_UNIT_FILE" ]; then
    text=$(<"$SERVICE_UNIT_FILE")
    installed=$(token_of "$(token_source "$text" "$text")")
  fi
  if [ -n "$(systemctl show -p EnvironmentFiles --value "$unit")" ]; then
    fail "$unit reads an EnvironmentFile, and this script cannot tell whether a tunnel token is in it. The tunnel was not touched and nothing was changed: take the file out of its drop-in, then run the deploy again."
  fi
  read -r -a confs <<<"$(systemctl show -p DropInPaths --value "$unit")"
  for conf in "${confs[@]}"; do
    text=$(<"$conf")
    moved=$text
    for token in "$CLOUDFLARED_TOKEN" $installed; do
      moved=$(with_the_file "$moved" "$token")
    done
    for token in "$CLOUDFLARED_TOKEN" $installed; do
      if [[ "$moved" == *"$token"* ]]; then
        fail "$conf holds the tunnel token in a form this script does not know. The tunnel was not touched and nothing was changed: write it there as '--token-file $TOKEN_FILE', then run the deploy again."
      fi
    done
    # What is left is not from here: another token, or a token file of its own.
    source=$(token_source "$moved" "$moved")
    if [ -n "$source" ] && [ "$source" != "file:$TOKEN_FILE" ] &&
      { [[ "$source" == token:* ]] || [ "$(token_of "$source")" != "$CLOUDFLARED_TOKEN" ]; }; then
      fail "$conf sets a tunnel token that is neither the configured one nor the installed one, or its own token file. The tunnel was not touched and nothing was changed: put the right token there or in the repository secret, then run the deploy again."
    fi
    if [ "$moved" != "$text" ]; then
      DROP_INS+=("$conf")
      DROP_IN_TEXTS+=("$moved")
    fi
  done

  if files_are_right; then
    if service_runs_as_it_should "$unit"; then
      leave_alone "$unit"
      return
    fi
    if [ "$(token_of "$(next_source "$unit")")" = "$CLOUDFLARED_TOKEN" ] &&
      wait_for_the_restart "$unit" service_runs_as_it_should; then
      return
    fi
  fi
  say "$unit: the token or its place changed, or the tunnel is missing / not running, restarting it"
  change "$unit" apply_service "$SERVICE_UNIT_FILE" "$TOKEN_FILE" "${confs[@]}"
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
  check_the_change cloudflared-prba uses_the_token
}

# The process must also have started after the unit was written: an earlier change may have
# stopped before its restart.
prba_runs_as_it_should() {
  uses_the_token "$1" && read_by_the_process "$1" "$PRBA_UNIT_FILE"
}

ensure_prba() {
  local unit=cloudflared-prba etc_dir="$1" source="$2" bin
  bin=$(command -v cloudflared) || fail "cloudflared is not installed on this host, nothing was changed"
  PRBA_ENV_FILE="$etc_dir/cloudflared.env"
  PRBA_UNIT_FILE="$SYSTEMD_DIR/$unit.service"
  PRBA_UNIT=$(sed "s#^ExecStart=.*#ExecStart=$bin tunnel --no-autoupdate run#" "$source")
  install -d -m 755 "$etc_dir"

  # Both files must be what they should be (`prba_runs_as_it_should`).
  if [ -f "$PRBA_ENV_FILE" ] && [ -f "$PRBA_UNIT_FILE" ] &&
    [ "$(<"$PRBA_ENV_FILE")" = "TUNNEL_TOKEN=$CLOUDFLARED_TOKEN" ] &&
    [ "$(<"$PRBA_UNIT_FILE")" = "$PRBA_UNIT" ]; then
    chmod 600 "$PRBA_ENV_FILE"
    if prba_runs_as_it_should "$unit"; then
      leave_alone "$unit"
      return
    fi
    # A restart by systemd reads both files again.
    wait_for_the_restart "$unit" prba_runs_as_it_should && return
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
  exec {LOCK_FD}>>"$LOCK_FILE"
  flock -w "$LOCK_WAIT_SECONDS" "$LOCK_FD" ||
    fail "another deploy is changing the tunnel on this host (it holds $LOCK_FILE) for more than $LOCK_WAIT_SECONDS s: nothing was changed. Run the deploy again once it has ended."
  # The commands' output from here on (see the top), in a log cut to its newest lines.
  if [ -f "$LOG_FILE" ] && (($(wc -l <"$LOG_FILE") > LOG_KEEP_LINES)); then
    tail -n "$LOG_KEEP_LINES" -- "$LOG_FILE" >"$LOG_FILE.new" && mv -f -- "$LOG_FILE.new" "$LOG_FILE"
  fi
  exec >>"$LOG_FILE" 2>&1
  say "── $(date -u +%FT%TZ) ensure_cloudflared.sh ${1:-}"
  case "${1:-}" in
    service) ensure_service ;;
    prba) ensure_prba "${2:?etc dir}" "${3:?unit file}" ;;
    *) fail "usage: ensure_cloudflared.sh service | prba <etc_dir> <unit file>" ;;
  esac
}

# bash reads this script from stdin: no command in it may read the rest of it.
main "$@" </dev/null
