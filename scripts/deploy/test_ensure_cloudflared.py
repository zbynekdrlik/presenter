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
import base64, json, os, shlex, sys, time
from datetime import datetime, timezone
from pathlib import Path
root = Path(os.environ["HOST_MODEL"])
units, proc, run = root / "systemd", root / "proc", root / "run"
token_file = Path(os.environ["TOKEN_FILE"])
name, args = Path(sys.argv[0]).name, sys.argv[1:]
shown = ["<TOKEN>" if len(a) > 60 else a for a in args]
with (root / "calls.log").open("a") as log:
    log.write(" ".join([name, *shown]) + "\n")

def flag(which):
    return (root / which).exists()

def merged(unit):
    """The unit's properties after its drop-ins, and its EnvironmentFile lines."""
    found = {"ExecStart": "", "Type": "simple", "env": [], "file_env": []}
    path = units / unit
    if not path.exists():
        return found
    for conf in [path, *sorted((units / f"{unit}.d").glob("*.conf"))]:
        for line in conf.read_text().splitlines():
            key, _, value = line.partition("=")
            if key in ("ExecStart", "Type"):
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
    found = merged(unit)
    if not found["ExecStart"]:
        sys.exit(1)
    argv, env = shlex.split(found["ExecStart"]), found["env"] + found["file_env"]
    token = token_at_start(argv, env)
    if found["Type"] == "notify" and not connects(token):
        sys.exit(1)  # systemd gives up after TimeoutStartSec
    time.sleep(0.15)  # enabling and reloading take longer than this
    pid = str(4000 + len(list(proc.iterdir())))
    (proc / pid).mkdir()
    (proc / pid / "cmdline").write_text("".join(f"{a}\0" for a in argv))
    (proc / pid / "environ").write_text("".join(f"{e}\0" for e in env))
    (proc / pid / "loaded").write_text(token)
    skew = float((root / "skew").read_text()) if flag("skew") else 0.0
    (proc / pid / "times").write_text(json.dumps(
        [time.time() + skew, time.clock_gettime(time.CLOCK_BOOTTIME)]))
    (run / unit).write_text(pid)

def stop(unit):
    (run / unit).unlink(missing_ok=True)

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
        sys.exit(0 if (run / unit).exists() else 3)
    elif verb == "is-enabled":
        sys.exit(0 if (root / f"enabled-{unit}").exists() else 1)
    elif verb in ("enable", "disable"):
        link = root / f"enabled-{unit}"
        link.touch() if verb == "enable" else link.unlink(missing_ok=True)
        if "--now" in args and verb == "enable" and not (run / unit).exists():
            start(unit)
    elif verb in ("start", "restart") and unit.endswith(".timer"):
        (run / unit).write_text("0")
    elif verb == "start":
        if not (run / unit).exists():
            start(unit)
    elif verb == "restart":
        stop(unit)
        start(unit)
    elif verb == "stop":
        stop(unit)
elif args[:2] == ["service", "uninstall"]:
    stop(unit)
    installed = (units / unit).exists()
    for part in (unit, "cloudflared-update.service", "cloudflared-update.timer"):
        (units / part).unlink(missing_ok=True)
        stop(part)
    token_file.unlink(missing_ok=True)
    (root / f"enabled-{unit}").unlink(missing_ok=True)
    sys.exit(0 if installed else 1)
elif args[:2] == ["service", "install"]:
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
        f"[Service]\nType=notify\nExecStart=/usr/bin/cloudflared --no-autoupdate tunnel {tail}\n")
    (units / "cloudflared-update.timer").write_text("[Timer]\nOnCalendar=daily\n")
    if flag("install-fails"):
        token_file.unlink(missing_ok=True)
        sys.exit("error generating service template")
    (root / f"enabled-{unit}").touch()
    (run / "cloudflared-update.timer").write_text("0")
    start(unit)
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
        for name in ("systemd", "proc", "run", "bin", "etc", "backups", "tmp"):
            (self.root / name).mkdir()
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
        for secret in TOKENS:
            self.assertNotIn(secret, self.output, "a token reached the log")
        self.assert_no_copies()
        return result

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
        return {
            str(path): (path.read_text(), path.stat().st_mode & 0o777)
            for path in paths
            if path.is_file()
        }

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

    def test_the_change_goes_on_when_the_deploys_connection_is_lost(self) -> None:
        """Nobody reads the output any more: it must not stop the change half way."""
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
            f"[Service]\nType=notify\nEnvironmentFile={self.env_file}\nExecStart=/usr/bin/x\n"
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
