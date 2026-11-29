"""Tests for ensure_cloudflared.sh (#1009): a deploy leaves a running tunnel alone,
and one that has to change it either succeeds or puts the old tunnel back.

`systemctl` and `cloudflared` are the only boundaries replaced, by one small host model
(STUB below). It follows systemd and cloudflared's own source (2026.7.2,
`linux_service.go` / `common_service.go`): drop-ins are merged; a process keeps what it
STARTED with, a token file included; a `Type=notify` start fails when the tunnel cannot
connect (a revoked token); `service install` refuses a token it cannot parse and writes
either format (`--token` before 2026.7.2, /etc/cloudflared/token + `--token-file` since);
`service uninstall` removes the unit AND the token file. No test needs root or touches
the host's services, and every token here is made up.

Run: python3 -m unittest discover -s scripts/deploy -p 'test_ensure_cloudflared.py' -v
"""

from __future__ import annotations

import base64
import json
import os
import subprocess
import tempfile
import time
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent
SCRIPT = HERE / "ensure_cloudflared.sh"


def make_token(name: str) -> str:
    """A token as Cloudflare makes it: base64 of {"a": account, "t": tunnel, "s": secret}."""
    secret = base64.b64encode(name.encode().ljust(32, b".")).decode()
    parts = {"a": "0" * 32, "t": "6ff42ae2-765d-4adf-8112-31c55c1551ef", "s": secret}
    return base64.b64encode(json.dumps(parts, separators=(",", ":")).encode()).decode()


OLD, NEW, NEXT, OTHER, REVOKED = (
    make_token(name) for name in ("old", "new", "next", "other", "revoked")
)
TOKENS = (OLD, NEW, NEXT, OTHER, REVOKED)

STUB = r'''#!/usr/bin/env python3
import base64, json, math, os, shlex, signal, subprocess, sys, time
from datetime import datetime, timezone
from pathlib import Path
root = Path(os.environ["HOST_MODEL"])
units, proc, run = root / "systemd", root / "proc", root / "run"
token_file = Path(os.environ["TOKEN_FILE"])
name, args = Path(sys.argv[0]).name, sys.argv[1:]
shown = ["<TOKEN>" if len(a) > 60 else a for a in args]
with (root / "calls.log").open("a") as log:
    log.write(" ".join([os.environ.get("RUN_TAG", "") + name, *shown]).strip() + "\n")
    # No command the script starts may hold its lock.
    lock = os.environ.get("LOCK_FILE", "")
    for fd in os.listdir("/proc/self/fd"):
        try:
            if lock and os.readlink(f"/proc/self/fd/{fd}") == lock:
                log.write(f"LOCK INHERITED by {name}\n")
        except OSError:
            pass
# A restart systemd has scheduled is due by now (the auto-restart, `Restart=on-failure`).
RESTART_SEC = 0.3

def flag(which):
    return (root / which).exists()

def merged(unit):
    """The unit's properties after its drop-ins, and its EnvironmentFile lines."""
    found = {"ExecStart": "", "Type": "simple", "Restart": "no", "env": [], "file_env": []}
    path = units / unit
    if not path.exists():
        return found
    for conf in [path, *sorted((units / f"{unit}.d").glob("*.conf"))]:
        for line in conf.read_text().splitlines():
            key, _, value = line.partition("=")
            if key in ("ExecStart", "Type", "Restart"):
                found[key] = value
            elif key == "Environment":
                found["env"].append(value.strip('"'))
            elif key == "EnvironmentFile":
                found["file_env"] += Path(value).read_text().split()
    return found

def token_at_start(argv, env):
    """What cloudflared itself would use (`runCommand`)."""
    def value(flag_name, variable):
        for n, arg in enumerate(argv):
            if arg == flag_name:
                return argv[n + 1]
            if arg.startswith(flag_name + "="):
                return arg.partition("=")[2]
        return dict(e.partition("=")[::2] for e in env).get(variable, "")
    token = value("--token", "TUNNEL_TOKEN")
    path = value("--token-file", "TUNNEL_TOKEN_FILE")
    if not token and path:
        token = Path(path).read_text().strip() if Path(path).exists() else ""
    return token

def connects(token):
    revoked = (root / "revoked").read_text().split() if flag("revoked") else []
    return bool(token) and token not in revoked and not flag("no-connection")

def start(unit):
    """A start job: running, or (Type=notify, no connection) failed, and then restarted by
    systemd after RestartSec while `Restart=on-failure` says so."""
    found = merged(unit)
    if not found["ExecStart"]:
        sys.exit(1)
    argv, env = shlex.split(found["ExecStart"]), found["env"] + found["file_env"]
    token = token_at_start(argv, env)
    (run / f"{unit}.failed").unlink(missing_ok=True)
    (run / f"{unit}.restarting").unlink(missing_ok=True)
    if found["Type"] == "notify" and not connects(token):
        # systemd gives up after TimeoutStartSec
        if found["Restart"] == "on-failure":
            (run / f"{unit}.restarting").write_text(str(time.time() + RESTART_SEC))
        else:
            (run / f"{unit}.failed").touch()
        return False
    time.sleep(0.15)  # enabling and reloading take longer than this
    pid = str(4000 + len([p for p in proc.iterdir() if p.is_dir()]))
    (proc / pid).mkdir()
    (proc / pid / "cmdline").write_text("".join(f"{a}\0" for a in argv))
    (proc / pid / "environ").write_text("".join(f"{e}\0" for e in env))
    (proc / pid / "loaded").write_text(token)
    skew = float((root / "skew").read_text()) if flag("skew") else 0.0
    slept = float((root / "slept").read_text()) if flag("slept") else 0.0
    boot = time.clock_gettime(time.CLOCK_BOOTTIME)
    # systemd's Monotonic stamps leave out the time the host slept; the kernel's start
    # time (field 22, in clock ticks since boot) and /proc/uptime include it.
    (proc / pid / "times").write_text(json.dumps([time.time() + skew, boot - slept]))
    ticks = math.floor(boot * os.sysconf("SC_CLK_TCK"))
    rest = ["S", "1"] + ["0"] * 17 + [str(ticks), "0"]
    (proc / pid / "stat").write_text(f"{pid} (cloud flared) (x) " + " ".join(rest) + "\n")
    (run / unit).write_text(pid)
    return True

def stop(unit):
    for part in (unit, f"{unit}.restarting", f"{unit}.failed"):
        (run / part).unlink(missing_ok=True)

def state(unit):
    if (run / unit).exists():
        return "active"
    if (run / f"{unit}.restarting").exists():
        return "activating"
    return "failed" if (run / f"{unit}.failed").exists() else "inactive"

for pending in run.glob("*.restarting"):
    due = pending.read_text()
    if due.startswith("calls:"):
        # Due after this many more calls of systemctl: a restart at any moment.
        left = int(due.removeprefix("calls:")) - (name == "systemctl")
        pending.write_text(f"calls:{left}")
        if left <= 0:
            start(pending.name.removesuffix(".restarting"))
    elif time.time() >= float(due):
        start(pending.name.removesuffix(".restarting"))

def times(unit):
    if not (run / unit).exists():
        return None
    return json.loads((proc / (run / unit).read_text() / "times").read_text())

unit = next((a for a in args if a.startswith("cloudflared")), "cloudflared")
if not unit.endswith(".timer"):
    unit = unit.removesuffix(".service") + ".service"
if name == "systemctl":
    verb = next(a for a in args if not a.startswith("-"))
    if verb == "show":
        if "MainPID" in args and flag("exits-after-one-look"):
            # The process ends between the script's first and second look at it.
            looks = root / "mainpid-looks"
            looks.write_text(str(int(looks.read_text() or 0) + 1) if looks.exists() else "1")
            if int(looks.read_text()) == 2:
                (run / unit).unlink(missing_ok=True)
                (root / "exits-after-one-look").unlink()
        found, when = merged(unit), times(unit)
        merged_exec = ""
        if found["ExecStart"]:
            path = found["ExecStart"].split()[0]
            merged_exec = f"{{ path={path} ; argv[]={found['ExecStart']} ; ignore_errors=no ; pid=0 }}"
        stamp = ""
        if when:
            stamp = datetime.fromtimestamp(when[0], timezone.utc).strftime("%a %Y-%m-%d %H:%M:%S.%f UTC")
        print({
            "MainPID": (run / unit).read_text() if (run / unit).exists() else "0",
            "ExecStart": merged_exec,
            "Environment": " ".join(found["env"]),
            "ExecMainStartTimestamp": stamp,
            "ExecMainStartTimestampMonotonic": str(int(when[1] * 1e6)) if when else "0",
        }[args[args.index("-p") + 1]])
    elif verb == "is-active":
        now = state(unit)
        if "--quiet" not in args:
            print(now)
        sys.exit(0 if now == "active" else 3)
    elif verb == "reset-failed":
        (run / f"{unit}.failed").unlink(missing_ok=True)
    elif verb == "is-enabled":
        sys.exit(0 if (root / f"enabled-{unit}").exists() else 1)
    elif verb in ("enable", "disable"):
        link = root / f"enabled-{unit}"
        link.touch() if verb == "enable" else link.unlink(missing_ok=True)
        if "--now" in args and verb == "enable" and not (run / unit).exists():
            sys.exit(0 if start(unit) else 1)
    elif verb in ("start", "restart") and unit.endswith(".timer"):
        (run / unit).write_text("0")
    elif verb == "start":
        if not (run / unit).exists():
            sys.exit(0 if start(unit) else 1)
    elif verb == "restart":
        (run / unit).unlink(missing_ok=True)
        sys.exit(0 if start(unit) else 1)
    elif verb == "stop":
        if flag("slow-stop"):
            time.sleep(1.5)
        stop(unit)
elif args[:2] == ["service", "uninstall"]:
    if flag("slow-stop"):
        time.sleep(1.5)
    stop(unit)
    installed = (units / unit).exists()
    for part in (unit, "cloudflared-update.service", "cloudflared-update.timer"):
        (units / part).unlink(missing_ok=True)
        stop(part)
    token_file.unlink(missing_ok=True)
    for part in (unit, "cloudflared-update.timer"):
        (root / f"enabled-{part}").unlink(missing_ok=True)
    sys.exit(0 if installed else 1)
elif args[:2] == ["service", "install"]:
    # cloudflared logs as it goes; Go dies of SIGPIPE on a closed stdout or stderr, whatever
    # the parent ignored.
    try:
        print("Installing cloudflared as a service", file=sys.stderr, flush=True)
    except BrokenPipeError:
        signal.signal(signal.SIGPIPE, signal.SIG_DFL)
        os.kill(os.getpid(), signal.SIGPIPE)
    if flag("leaves-a-child"):
        # A helper that outlives the install, with everything it had open.
        subprocess.Popen(["sleep", "3"], close_fds=False, start_new_session=True)
    token = args[2]
    try:
        json.loads(base64.b64decode(token, validate=True))
    except ValueError:
        sys.exit("Provided tunnel token is not valid")
    if (units / unit).exists():
        sys.exit("already installed")
    tail = f"run --token {token}"
    if flag("writes-token-file"):
        token_file.parent.mkdir(exist_ok=True)
        token_file.write_text(token)
        token_file.chmod(0o600)
        tail = f"run --token-file {token_file}"
    (units / unit).write_text(
        f"[Service]\nType=notify\nRestart=on-failure\n"
        f"ExecStart=/usr/bin/cloudflared --no-autoupdate tunnel {tail}\n")
    (units / "cloudflared-update.timer").write_text("[Timer]\nOnCalendar=daily\n")
    if flag("install-fails"):
        token_file.unlink(missing_ok=True)
        sys.exit("error generating service template")
    (root / f"enabled-{unit}").touch()
    (root / "enabled-cloudflared-update.timer").touch()
    (run / "cloudflared-update.timer").write_text("0")
    sys.exit(0 if start(unit) else 1)
'''

HTTP2 = (
    "[Service]\nExecStart=\n"
    "ExecStart=/usr/bin/cloudflared --no-autoupdate tunnel --protocol http2 run --token {}\n"
)


class HostModel(unittest.TestCase):
    unit = "cloudflared.service"

    def setUp(self) -> None:
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        for name in ("systemd", "proc", "run", "bin", "etc", "backups", "tmp", "log"):
            (self.root / name).mkdir()
        # The host's own clock since boot.
        (self.root / "proc" / "uptime").symlink_to("/proc/uptime")
        for name in ("systemctl", "cloudflared"):
            stub = self.root / "bin" / name
            stub.write_text(STUB)
            stub.chmod(0o755)
        self.systemd = self.root / "systemd"
        self.token_file = self.root / "etc" / "cloudflared" / "token"
        self.drop_in = self.systemd / f"{self.unit}.d" / "http2.conf"
        (self.root / "revoked").write_text(REVOKED)

    def flag(self, name: str, on: bool = True) -> None:
        path = self.root / name
        if on:
            path.touch()
        else:
            path.unlink(missing_ok=True)

    def env(self) -> dict[str, str]:
        return dict(
            os.environ,
            PATH=f"{self.root / 'bin'}:{os.environ['PATH']}",
            HOST_MODEL=str(self.root),
            SYSTEMD_DIR=str(self.systemd),
            PROC_DIR=str(self.root / "proc"),
            TOKEN_FILE=str(self.token_file),
            BACKUP_PARENT=str(self.root / "backups"),
            TMPDIR=str(self.root / "tmp"),
            SETTLE_SECONDS="0",
            LOCK_FILE=str(self.root / "run" / "ensure-cloudflared.lock"),
            LOCK_WAIT_SECONDS="10",
            LOG_FILE=str(self.root / "log" / "ensure-cloudflared.log"),
            ACTIVATING_WAIT_SECONDS="2",
            LOG_KEEP_LINES="100",
        )

    def host(self, *command: str) -> None:
        subprocess.run(
            [str(self.root / "bin" / command[0]), *command[1:]], env=self.env(), check=True
        )

    def clear_calls(self) -> None:
        (self.root / "calls.log").write_text("")

    def install(self, token: str, *, drop_in: str | None = None) -> None:
        """What an earlier deploy left, in the format the host's cloudflared writes."""
        if drop_in is not None:
            self.drop_in.parent.mkdir()
            self.drop_in.write_text(drop_in)
            self.drop_in.chmod(0o640)
        self.host("cloudflared", "service", "install", token)
        self.clear_calls()

    def deploy(self, token: str, *args: str) -> subprocess.CompletedProcess[str]:
        """Runs the script as the deploy does: the token line + the script on bash's stdin."""
        result = subprocess.run(
            ["bash", "-s", "--", *(args or ("service",))],
            input=f"CLOUDFLARED_TOKEN={token}\n{SCRIPT.read_text()}",
            capture_output=True, text=True, check=False, env=self.env(),
        )
        self.output = result.stdout + result.stderr
        self.check_the_run()
        return result

    def check_the_run(self) -> None:
        log = self.root / "log" / "ensure-cloudflared.log"
        for secret in TOKENS:
            self.assertNotIn(secret, self.output, "a token reached the output")
            if log.exists():
                self.assertNotIn(secret, log.read_text(), "a token reached the log")
        self.assertNotIn("LOCK INHERITED", "\n".join(self.calls()))
        self.assert_no_copies()

    def state(self) -> str:
        """What `systemctl is-active` says about the tunnel."""
        result = subprocess.run(
            [str(self.root / "bin" / "systemctl"), "is-active", self.unit],
            env=self.env(), capture_output=True, text=True, check=False,
        )
        return result.stdout.strip()

    def restarting(self, *, after: float = 3600.0, calls: int | None = None) -> None:
        """The tunnel lost its connection: systemd restarts it after RestartSec (or after
        `calls` more systemctl calls)."""
        run = self.root / "run"
        (run / self.unit).unlink()
        due = f"calls:{calls}" if calls is not None else str(time.time() + after)
        (run / f"{self.unit}.restarting").write_text(due)

    def deploy_ok(self, token: str, *args: str) -> None:
        result = self.deploy(token, *args)
        self.assertEqual(result.returncode, 0, self.output)

    def deploy_fails(self, token: str, *args: str) -> None:
        result = self.deploy(token, *args)
        self.assertNotEqual(result.returncode, 0, self.output)
        self.assertIn("::error::", self.output)

    def assert_no_copies(self) -> None:
        """Every file with a token is one the tunnel itself uses."""
        for parent in ("backups", "tmp"):
            self.assertEqual(list((self.root / parent).iterdir()), [], f"left in {parent}")
        for path in [*self.systemd.rglob("*"), *(self.root / "etc").rglob("*")]:
            if path.is_file():
                self.assertIn(path.suffix, (".service", ".timer", ".conf", ".env", ""), path)
                if path.suffix == "":
                    self.assertEqual(path, self.token_file)

    def start_deploy(self, token: str, tag: str) -> subprocess.Popen[str]:
        """A deploy that runs on while the test goes on; its calls carry `tag`."""
        run = subprocess.Popen(
            ["bash", "-s", "--", "service"], stdin=subprocess.PIPE,
            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, text=True,
            env=dict(self.env(), RUN_TAG=tag),
        )
        assert run.stdin is not None
        run.stdin.write(f"CLOUDFLARED_TOKEN={token}\n{SCRIPT.read_text()}")
        run.stdin.close()
        return run

    def pid(self) -> str:
        path = self.root / "run" / self.unit
        return path.read_text() if path.exists() else "not running"

    def calls(self) -> list[str]:
        log = self.root / "calls.log"
        return log.read_text().splitlines() if log.exists() else []

    def running(self) -> str:
        """The running process's arguments."""
        cmdline = (self.root / "proc" / self.pid() / "cmdline").read_text()
        return cmdline.replace("\0", " ").strip()

    def loaded(self) -> str:
        """The token the running process really uses."""
        return (self.root / "proc" / self.pid() / "loaded").read_text()

    def files(self) -> dict[str, tuple[str, int]]:
        """Every file of the tunnel with its content and mode."""
        paths = [*self.systemd.rglob("*"), *(self.root / "etc").rglob("*")]
        found = {
            str(path): (path.read_text(), path.stat().st_mode & 0o777)
            for path in paths
            if path.is_file()
        }
        # Which units are enabled (systemd's links).
        for unit in (self.unit, "cloudflared-update.timer"):
            if (self.root / f"enabled-{unit}").exists():
                found[f"enabled {unit}"] = ("", 0)
        return found

    def assert_untouched(self, pid: str) -> None:
        self.assertEqual(self.pid(), pid, "the tunnel was restarted")
        touched = [
            c for c in self.calls() if " service " in c or "start " in c or " stop" in c
        ]
        self.assertEqual(touched, [])


class ServiceTests:
    """Both formats `cloudflared service install` has written."""

    writes_token_file: bool

    def setUp(self) -> None:
        super().setUp()
        self.flag("writes-token-file", self.writes_token_file)

    def test_unchanged_token_leaves_the_running_tunnel_alone(self) -> None:
        self.install(OLD)
        pid, files = self.pid(), self.files()
        for _ in range(2):
            self.deploy_ok(OLD)
            self.assertIn("unchanged", self.output)
            self.assert_untouched(pid)
        self.assertEqual(self.files(), files)

    def test_unchanged_token_in_a_drop_in_leaves_both_alone(self) -> None:
        self.install(OLD, drop_in=HTTP2.format(OLD))
        pid, files = self.pid(), self.files()
        self.deploy_ok(OLD)
        self.assert_untouched(pid)
        self.assertEqual(self.files(), files)

    def test_an_active_but_disabled_tunnel_is_enabled_without_a_restart(self) -> None:
        self.install(OLD)
        pid = self.pid()
        enabled = self.root / f"enabled-{self.unit}"
        enabled.unlink()
        self.deploy_ok(OLD)
        self.assertTrue(enabled.exists())
        self.assert_untouched(pid)

    def test_a_changed_token_reinstalls_once_and_runs_the_new_one(self) -> None:
        self.install(OLD)
        self.deploy_ok(NEW)
        self.assertEqual(self.loaded(), NEW)
        self.assertEqual(self.calls().count("cloudflared service install <TOKEN>"), 1)
        pid = self.pid()
        self.clear_calls()
        self.deploy_ok(NEW)
        self.assert_untouched(pid)

    def test_two_token_changes_in_a_row_with_a_drop_in(self) -> None:
        self.install(OLD, drop_in=HTTP2.format(OLD))
        for token in (NEW, NEXT):
            self.deploy_ok(token)
            self.assertEqual(self.drop_in.read_text(), HTTP2.format(token))
            self.assertEqual(self.drop_in.stat().st_mode & 0o777, 0o640)
            self.assertIn("--protocol http2 run --token", self.running())
            self.assertEqual(self.loaded(), token)
            pid = self.pid()
            self.clear_calls()
            self.deploy_ok(token)
            self.assert_untouched(pid)

    def test_a_drop_in_with_its_own_token_fails_and_touches_nothing(self) -> None:
        """Neither the secret nor what the last deploy installed: nobody knows which is right."""
        self.install(OLD, drop_in=HTTP2.format(OTHER))
        pid, files = self.pid(), self.files()
        for token in (OLD, NEW):
            self.deploy_fails(token)
            self.assertIn("http2.conf", self.output)
            self.assert_untouched(pid)
            self.assertEqual(self.files(), files)

    def test_a_drop_in_with_its_own_token_file_is_never_guessed_at(self) -> None:
        custom = self.root / "custom-token"
        custom.write_text(OLD)
        drop_in = f"[Service]\nExecStart=\nExecStart=/usr/bin/cloudflared tunnel run --token-file={custom}\n"
        self.install(OLD, drop_in=drop_in)
        pid = self.pid()
        self.deploy_ok(OLD)
        self.assert_untouched(pid)
        self.deploy_fails(NEW)
        self.assertIn("http2.conf", self.output)
        self.assert_untouched(pid)
        self.assertEqual(custom.read_text(), OLD)

    def test_a_missing_or_stopped_service_is_installed(self) -> None:
        self.deploy_ok(NEW)
        self.assertEqual(self.loaded(), NEW)
        (self.root / "run" / self.unit).unlink()
        self.deploy_ok(NEW)
        self.assertEqual(self.loaded(), NEW)

    def test_a_malformed_token_is_refused_before_anything_changes(self) -> None:
        self.install(OLD, drop_in=HTTP2.format(OLD))
        pid, files = self.pid(), self.files()
        for broken in (
            "",
            "'not a token; reboot'",
            NEW[:-4],  # truncated, still valid base64
            NEW[:40],
            NEW + "AAAA",
            base64.b64encode(b"{}").decode(),
            base64.b64encode(b'{"a":"x","t":"not-a-tunnel","s":"c2VjcmV0"}').decode(),
            base64.b64encode(b'{"a":"x","t":"6ff42ae2-765d-4adf-8112-31c55c1551ef","s":""}').decode(),
            f"$'{NEW}\\n{NEW}'",
        ):
            with self.subTest(broken=broken[:12]):
                self.deploy_fails(broken)
                self.assertIn("nothing was changed", self.output)
                self.assert_untouched(pid)
                self.assertEqual(self.files(), files)
        # The right secret again: nothing to repair.
        self.deploy_ok(OLD)
        self.assert_untouched(pid)

    def test_a_token_whose_json_escapes_the_slash_is_valid(self) -> None:
        """JSON may write `/` as `\\/`; cloudflared (Go's encoding/json) reads both."""
        secret = base64.b64encode(bytes([255] * 32)).decode()
        assert "/" in secret
        parts = f'{{"a":"{"0" * 32}","t":"6ff42ae2-765d-4adf-8112-31c55c1551ef","s":"{secret}"}}'
        token = base64.b64encode(parts.replace("/", "\\/").encode()).decode()
        self.deploy_ok(token)
        self.assertEqual(self.loaded(), token)

    def test_a_trailing_newline_in_the_secret_is_the_same_token(self) -> None:
        self.install(OLD)
        pid = self.pid()
        self.deploy_ok(f"$'{OLD}\\n'")
        self.assert_untouched(pid)

    def test_a_revoked_token_puts_the_old_tunnel_back(self) -> None:
        for drop_in in (None, HTTP2.format(OLD)):
            with self.subTest(drop_in=drop_in is not None):
                self.setUp()
                self.install(OLD, drop_in=drop_in)
                pid, files = self.pid(), self.files()
                self.deploy_fails(REVOKED)
                self.assertIn("old tunnel is running again", self.output)
                self.assertEqual(self.loaded(), OLD)
                self.assertNotEqual(self.pid(), pid)
                self.assertEqual(self.files(), files)
                self.assertTrue((self.root / f"enabled-{self.unit}").exists())
                self.assertTrue((self.root / "run" / "cloudflared-update.timer").exists())

                # The old secret again is an unchanged token …
                pid = self.pid()
                self.clear_calls()
                self.deploy_ok(OLD)
                self.assert_untouched(pid)
                # … and a good new one works.
                self.deploy_ok(NEW)
                self.assertEqual(self.loaded(), NEW)

    def test_a_failed_install_puts_the_old_tunnel_back(self) -> None:
        self.install(OLD, drop_in=HTTP2.format(OLD))
        files = self.files()
        self.flag("install-fails")
        self.deploy_fails(NEW)
        self.assertIn("old tunnel is running again", self.output)
        self.assertEqual(self.loaded(), OLD)
        self.assertEqual(self.files(), files)

    def test_the_message_says_so_when_the_old_tunnel_cannot_come_back(self) -> None:
        self.install(OLD)
        files = self.files()
        self.flag("no-connection")
        self.deploy_fails(NEW)
        self.assertIn("NOT running", self.output)
        self.assertNotIn("running again", self.output)
        self.assertEqual(self.files(), files)

    def test_a_failed_first_install_leaves_nothing_behind(self) -> None:
        self.deploy_fails(REVOKED)
        self.assertIn("was not running before", self.output)
        self.assertEqual(self.files(), {})
        self.assertEqual(self.pid(), "not running")
        self.assertFalse((self.root / f"enabled-{self.unit}").exists())

    def test_a_comment_with_another_token_is_not_a_conflict(self) -> None:
        self.install(OLD, drop_in=f"# was --token {OTHER}\n{HTTP2.format(OLD)}")
        pid = self.pid()
        self.deploy_ok(OLD)
        self.assert_untouched(pid)

    def test_a_tunnel_systemd_is_restarting_is_not_reinstalled(self) -> None:
        """Its connection dropped: systemd starts it again after RestartSec."""
        self.install(OLD)
        self.restarting(after=0.5)
        self.deploy_ok(OLD)
        self.assertEqual(self.state(), "active")
        self.assertEqual(self.loaded(), OLD)
        touched = [c for c in self.calls() if " service " in c or " stop" in c]
        self.assertEqual(touched, [])

    def test_a_restart_that_ends_while_the_script_looks_is_no_reason_to_reinstall(self) -> None:
        """systemd may finish the restart between any two of the script's checks."""
        for calls in range(1, 9):
            with self.subTest(calls=calls):
                self.setUp()
                self.install(OLD)
                self.restarting(calls=calls)
                self.deploy_ok(OLD)
                self.assertEqual((self.state(), self.loaded()), ("active", OLD))
                touched = [c for c in self.calls() if " service " in c or " stop" in c]
                self.assertEqual(touched, [])

    def test_a_tunnel_that_cannot_connect_is_left_retrying(self) -> None:
        self.install(OLD)
        self.flag("no-connection")
        self.restarting()
        files = self.files()
        self.deploy_fails(OLD)
        self.assertIn("keeps trying", self.output)
        self.assertEqual(self.state(), "activating")
        self.assertEqual(self.files(), files)
        touched = [c for c in self.calls() if " service " in c or " stop" in c]
        self.assertEqual(touched, [])

    def test_a_failed_change_leaves_a_restarting_tunnel_restarting(self) -> None:
        self.install(OLD)
        self.flag("no-connection")
        self.restarting()
        files = self.files()
        self.deploy_fails(NEW)
        self.assertEqual(self.files(), files)
        self.assertEqual(self.state(), "activating", self.output)
        self.assertIn("keeps trying", self.output)
        # It connects as soon as it can.
        self.flag("no-connection", on=False)
        time.sleep(0.4)
        self.assertEqual(self.state(), "active")
        self.assertEqual(self.loaded(), OLD)

    def test_a_failed_change_starts_an_enabled_tunnel_that_had_failed(self) -> None:
        self.install(OLD)
        run = self.root / "run"
        (run / self.unit).unlink()
        (run / f"{self.unit}.failed").touch()
        files = self.files()
        self.deploy_fails(REVOKED)
        self.assertIn("old tunnel is running again", self.output)
        self.assertEqual((self.state(), self.loaded()), ("active", OLD))
        self.assertEqual(self.files(), files)

    def test_the_update_timer_is_put_back_as_it_was(self) -> None:
        for enabled, active in ((True, True), (True, False), (False, True), (False, False)):
            with self.subTest(enabled=enabled, active=active):
                self.setUp()
                self.install(OLD)
                if not enabled:
                    (self.root / "enabled-cloudflared-update.timer").unlink()
                if not active:
                    (self.root / "run" / "cloudflared-update.timer").unlink()
                self.deploy_fails(REVOKED)
                timer = (
                    (self.root / "enabled-cloudflared-update.timer").exists(),
                    (self.root / "run" / "cloudflared-update.timer").exists(),
                )
                self.assertEqual(timer, (enabled, active))

    def test_the_log_on_the_host_stays_bounded(self) -> None:
        log = self.root / "log" / "ensure-cloudflared.log"
        log.write_text("".join(f"old line {n}\n" for n in range(5_000)))
        log.chmod(0o600)
        self.install(OLD)
        self.deploy_ok(OLD)
        lines = log.read_text().splitlines()
        self.assertLessEqual(len(lines), 200)
        self.assertIn("old line 4999", lines, "the newest lines are kept")
        self.assertNotIn("old line 0", lines)
        self.assertIn("unchanged", lines[-1])
        self.assertEqual(log.stat().st_mode & 0o777, 0o600)

    def test_the_tunnel_is_left_alone_on_a_host_that_has_slept(self) -> None:
        """systemd's monotonic clock stops while the host sleeps, the kernel's boot time
        does not."""
        self.install(OLD)
        (self.root / "slept").write_text("3600")
        self.host("systemctl", "restart", "cloudflared")
        pid = self.pid()
        for _ in range(2):
            self.clear_calls()
            self.deploy_ok(OLD)
            self.assert_untouched(pid)

    def test_overlapping_deploys_change_the_tunnel_one_after_the_other(self) -> None:
        self.install(OLD, drop_in=HTTP2.format(OLD))
        self.flag("slow-stop")
        first = self.start_deploy(NEW, "a ")
        time.sleep(0.5)
        second = self.start_deploy(NEW, "b ")
        self.assertEqual((first.wait(), second.wait()), (0, 0))
        tags = [c[:2] for c in self.calls() if c[:2] in ("a ", "b ")]
        self.assertEqual(tags, sorted(tags), "the second run started before the first ended")
        self.assertEqual(self.loaded(), NEW)
        self.assertEqual(self.drop_in.read_text(), HTTP2.format(NEW))

    def test_a_deploy_waits_a_bounded_time_for_the_lock(self) -> None:
        self.install(OLD)
        pid, files = self.pid(), self.files()
        self.flag("slow-stop")
        first = self.start_deploy(REVOKED, "a ")
        time.sleep(0.5)
        env = dict(self.env(), LOCK_WAIT_SECONDS="0.5", RUN_TAG="b ")
        result = subprocess.run(
            ["bash", "-s", "--", "service"],
            input=f"CLOUDFLARED_TOKEN={NEW}\n{SCRIPT.read_text()}",
            capture_output=True, text=True, check=False, env=env,
        )
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("another deploy is changing the tunnel", result.stdout + result.stderr)
        self.assertNotEqual(first.wait(), 0)
        self.assertEqual([c for c in self.calls() if c.startswith("b ")], [])
        self.assertEqual((self.loaded(), self.files()), (OLD, files))
        self.assertNotEqual(self.pid(), pid)

    def test_the_lock_ends_with_the_run_whatever_it_started(self) -> None:
        self.install(OLD)
        self.flag("leaves-a-child")
        started = time.monotonic()
        self.deploy_ok(NEW)
        self.assertLess(time.monotonic() - started, 2.5, "a child kept the output open")
        free = subprocess.run(
            ["flock", "-n", self.env()["LOCK_FILE"], "true"], check=False
        )
        self.assertEqual(free.returncode, 0, "a child kept the lock")

    def test_the_change_goes_on_when_the_deploys_connection_is_lost(self) -> None:
        """Nobody reads the output any more: it must not stop the change half way, nor
        any command it runs (cloudflared, written in Go, dies on a closed pipe)."""
        self.install(OLD, drop_in=HTTP2.format(OLD))
        reader, writer = os.pipe()
        os.close(reader)
        try:
            result = subprocess.run(
                ["bash", "-s", "--", "service"],
                input=f"CLOUDFLARED_TOKEN={NEW}\n{SCRIPT.read_text()}".encode(),
                stdout=writer, stderr=writer, check=False, env=self.env(),
            )
        finally:
            os.close(writer)
        self.assertEqual(result.returncode, 0)
        self.assertEqual(self.loaded(), NEW)
        self.assert_no_copies()


class TokenArgumentTests(ServiceTests, HostModel):
    """Before cloudflared 2026.7.2: the token is in the unit's arguments."""

    writes_token_file = False

    def test_the_running_process_and_the_next_start_both_count(self) -> None:
        unit = self.systemd / self.unit
        # Changed on disk but not running: a half-done change must be finished.
        self.install(OLD)
        unit.write_text(unit.read_text().replace(OLD, NEW))
        self.deploy_ok(NEW)
        self.assertEqual(self.loaded(), NEW)
        # Running, but an old token waits for the next start.
        unit.write_text(unit.read_text().replace(NEW, OLD))
        self.deploy_ok(NEW)
        self.assertIn(NEW, unit.read_text())

    def test_a_newer_cloudflared_moves_the_token_into_its_file(self) -> None:
        self.install(OLD, drop_in=HTTP2.format(OLD))
        self.flag("writes-token-file")
        for token in (NEW, NEXT):
            self.deploy_ok(token)
            self.assertEqual(self.token_file.read_text(), token)
            self.assertEqual(self.drop_in.read_text(), HTTP2.format(token))
            self.assertEqual(self.loaded(), token)

    def test_a_revoked_token_puts_the_older_format_back(self) -> None:
        self.install(OLD)
        files = self.files()
        self.flag("writes-token-file")
        self.deploy_fails(REVOKED)
        self.assertEqual(self.files(), files)
        self.assertEqual(self.loaded(), OLD)
        self.assertFalse(self.token_file.exists())


class TokenFileTests(ServiceTests, HostModel):
    """Since cloudflared 2026.7.2: the token is in a root-only file."""

    writes_token_file = True

    def test_a_matching_file_is_no_proof_that_the_process_loaded_it(self) -> None:
        self.install(OLD)
        self.token_file.write_text(NEW)
        self.assertEqual(self.loaded(), OLD)
        self.deploy_ok(NEW)
        self.assertEqual(self.loaded(), NEW)
        pid = self.pid()
        self.clear_calls()
        self.deploy_ok(NEW)
        self.assert_untouched(pid)

    def test_a_clock_that_was_set_after_the_start_is_no_proof_either(self) -> None:
        """Started with the clock an hour ahead, then set back: the recorded start is later
        than a file changed since."""
        (self.root / "skew").write_text("3600")
        self.install(OLD)
        self.flag("skew", on=False)
        self.token_file.write_text(NEW)
        self.deploy_ok(NEW)
        self.assertEqual(self.loaded(), NEW)

    def test_a_clock_that_was_behind_at_boot_does_not_restart_the_tunnel(self) -> None:
        self.install(OLD)
        os.utime(self.token_file)
        time.sleep(0.2)
        (self.root / "skew").write_text("-0.05")
        self.host("systemctl", "restart", "cloudflared")
        pid = self.pid()
        self.clear_calls()
        self.deploy_ok(OLD)
        self.assert_untouched(pid)

    def test_a_process_that_ends_while_it_is_checked_is_started_again(self) -> None:
        """Not 'systemd 247 or newer is needed': it simply has no process any more."""
        self.install(OLD)
        self.flag("exits-after-one-look")
        self.deploy_ok(OLD)
        self.assertNotIn("247", self.output)
        self.assertIn("ended while it was checked", self.output)
        self.assertEqual(self.loaded(), OLD)

    def test_an_outdated_or_missing_file_for_the_next_start_is_repaired(self) -> None:
        self.install(NEW)
        self.token_file.write_text(OLD)
        self.deploy_ok(NEW)
        self.assertEqual((self.token_file.read_text(), self.loaded()), (NEW, NEW))
        self.token_file.unlink()
        self.deploy_ok(NEW)
        self.assertEqual((self.token_file.read_text(), self.loaded()), (NEW, NEW))
        self.assertEqual(self.token_file.stat().st_mode & 0o777, 0o600)

    def test_the_token_wins_over_the_file_as_in_cloudflared(self) -> None:
        """`--token` (or TUNNEL_TOKEN) beats `--token-file` (or TUNNEL_TOKEN_FILE)."""
        self.install(OLD, drop_in=f'[Service]\nEnvironment="TUNNEL_TOKEN={OTHER}"\n')
        self.assertEqual(self.loaded(), OTHER)
        self.deploy_fails(OLD)
        self.assertIn("http2.conf", self.output)


class PrbaTunnelTests(HostModel):
    unit = "cloudflared-prba.service"

    def setUp(self) -> None:
        super().setUp()
        self.etc = self.root / "etc" / "presenter-prba"
        self.env_file = self.etc / "cloudflared.env"
        self.source = self.root / "cloudflared-prba.service"
        self.source.write_text(
            f"[Service]\nType=notify\nRestart=on-failure\nEnvironmentFile={self.env_file}\n"
            "ExecStart=/usr/bin/x\n"
        )

    def args(self) -> tuple[str, str, str]:
        return ("prba", str(self.etc), str(self.source))

    def test_only_a_changed_token_or_unit_restarts_it(self) -> None:
        self.deploy_ok(OLD, *self.args())
        self.assertEqual(self.env_file.read_text(), f"TUNNEL_TOKEN={OLD}\n")
        self.assertEqual(self.env_file.stat().st_mode & 0o777, 0o600)
        self.assertEqual((self.systemd / self.unit).stat().st_mode & 0o777, 0o644)
        self.assertIn("tunnel --no-autoupdate run", self.running())
        pid = self.pid()

        self.clear_calls()
        self.deploy_ok(OLD, *self.args())
        self.assert_untouched(pid)

        self.deploy_ok(NEW, *self.args())
        rotated = self.pid()
        self.assertNotEqual(rotated, pid)
        self.assertEqual(self.env_file.read_text(), f"TUNNEL_TOKEN={NEW}\n")

        self.source.write_text(self.source.read_text() + "RestartSec=9\n")
        self.deploy_ok(NEW, *self.args())
        self.assertNotEqual(self.pid(), rotated)

    def test_a_change_that_stopped_before_the_restart_is_finished(self) -> None:
        self.deploy_ok(OLD, *self.args())
        pid = self.pid()
        # An earlier run wrote the new unit but did not get to the restart.
        self.source.write_text(self.source.read_text() + "RestartSec=9\n")
        unit = self.systemd / self.unit
        unit.write_text(unit.read_text() + "RestartSec=9\n")
        self.deploy_ok(OLD, *self.args())
        self.assertNotEqual(self.pid(), pid)

    def test_a_readable_token_file_is_closed_without_a_restart(self) -> None:
        self.deploy_ok(OLD, *self.args())
        pid = self.pid()
        self.env_file.chmod(0o644)
        self.clear_calls()
        self.deploy_ok(OLD, *self.args())
        self.assertEqual(self.env_file.stat().st_mode & 0o777, 0o600)
        self.assert_untouched(pid)

    def test_a_revoked_token_puts_the_old_tunnel_back(self) -> None:
        self.deploy_ok(OLD, *self.args())
        files = self.files()
        self.source.write_text(self.source.read_text() + "RestartSec=9\n")
        self.deploy_fails(REVOKED, *self.args())
        self.assertIn("old tunnel is running again", self.output)
        self.assertEqual(self.loaded(), OLD)
        self.assertEqual(self.files(), files)

    def test_a_malformed_token_changes_nothing(self) -> None:
        self.deploy_ok(OLD, *self.args())
        pid, files = self.pid(), self.files()
        self.clear_calls()
        self.deploy_fails(NEW[:-4], *self.args())
        self.assertIn("nothing was changed", self.output)
        self.assert_untouched(pid)
        self.assertEqual(self.files(), files)

    def test_a_failed_first_install_leaves_nothing_behind(self) -> None:
        self.deploy_fails(REVOKED, *self.args())
        self.assertIn("was not running before", self.output)
        self.assertEqual(self.files(), {})

    def test_a_tunnel_systemd_is_restarting_is_not_restarted_again(self) -> None:
        self.deploy_ok(OLD, *self.args())
        self.restarting(after=0.5)
        self.clear_calls()
        self.deploy_ok(OLD, *self.args())
        self.assertEqual((self.state(), self.loaded()), ("active", OLD))
        self.assertEqual([c for c in self.calls() if "restart" in c or " stop" in c], [])

    def test_a_restart_that_ends_while_the_script_looks_is_no_reason_to_restart(self) -> None:
        for calls in range(1, 9):
            with self.subTest(calls=calls):
                self.setUp()
                self.deploy_ok(OLD, *self.args())
                self.restarting(calls=calls)
                self.clear_calls()
                self.deploy_ok(OLD, *self.args())
                self.assertEqual((self.state(), self.loaded()), ("active", OLD))
                restarts = [c for c in self.calls() if "restart" in c or " stop" in c]
                self.assertEqual(restarts, [])

    def test_a_failed_change_leaves_a_restarting_tunnel_restarting(self) -> None:
        self.deploy_ok(OLD, *self.args())
        self.flag("no-connection")
        self.restarting()
        self.deploy_fails(NEW, *self.args())
        self.assertEqual(self.state(), "activating", self.output)
        self.assertEqual(self.env_file.read_text(), f"TUNNEL_TOKEN={OLD}\n")

    def test_the_tunnel_is_left_alone_on_a_host_that_has_slept(self) -> None:
        (self.root / "slept").write_text("3600")
        self.deploy_ok(OLD, *self.args())
        pid = self.pid()
        self.clear_calls()
        self.deploy_ok(OLD, *self.args())
        self.assert_untouched(pid)

    def test_overlapping_deploys_change_the_tunnel_one_after_the_other(self) -> None:
        self.deploy_ok(OLD, *self.args())
        self.flag("slow-stop")
        self.clear_calls()
        runs = []
        for tag in ("a ", "b "):
            run = subprocess.Popen(
                ["bash", "-s", "--", *self.args()], stdin=subprocess.PIPE,
                stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, text=True,
                env=dict(self.env(), RUN_TAG=tag),
            )
            assert run.stdin is not None
            run.stdin.write(f"CLOUDFLARED_TOKEN={NEW}\n{SCRIPT.read_text()}")
            run.stdin.close()
            runs.append(run)
            time.sleep(0.5)
        self.assertEqual([run.wait() for run in runs], [0, 0])
        tags = [c[:2] for c in self.calls() if c[:2] in ("a ", "b ")]
        self.assertEqual(tags, sorted(tags))
        self.assertEqual(self.loaded(), NEW)

    def test_it_never_installs_the_shared_service(self) -> None:
        self.deploy_ok(OLD, *self.args())
        self.assertEqual([c for c in self.calls() if c.startswith("cloudflared ")], [])

    def test_the_real_unit_is_only_started_once_it_is_connected(self) -> None:
        """`Type=simple` counts as started without any connection (a revoked token)."""
        unit = (HERE / "cloudflared-prba.service").read_text().splitlines()
        self.assertIn("Type=notify", unit)
        self.assertIn("TimeoutStartSec=15", unit)


if __name__ == "__main__":
    unittest.main()
