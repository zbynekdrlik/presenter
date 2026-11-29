"""Tests for ensure_cloudflared.sh (#1009): a deploy leaves a running tunnel alone.

`systemctl` and `cloudflared` are the only boundaries replaced, by one small host model
(STUB below): it merges the unit with its drop-ins as systemd does, keeps a running
process's /proc entry (the token it STARTED with), and logs every call. No test needs root
or touches the host's services, and every token here is made up.

Run: python3 -m unittest discover -s scripts/deploy -p 'test_ensure_cloudflared.py' -v
"""

from __future__ import annotations

import os
import subprocess
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).resolve().parent / "ensure_cloudflared.sh"
OLD = "eyJvbGQtdG9rZW4tMTAwOSI6MX0="
NEW = "eyJuZXctdG9rZW4tMTAwOSI6MX0="
OTHER = "eyJvdGhlci10b2tlbi0xMDA5IjoxfQ=="

STUB = r'''#!/usr/bin/env python3
import os, sys
from pathlib import Path
root = Path(os.environ["HOST_MODEL"])
units, proc, run = root / "systemd", root / "proc", root / "run"
name, args = Path(sys.argv[0]).name, sys.argv[1:]
shown = ["<TOKEN>" if a.startswith("eyJ") else a for a in args]
with (root / "calls.log").open("a") as log:
    log.write(" ".join([name, *shown]) + "\n")

def merged(unit):
    """The unit's (ExecStart, Environment, EnvironmentFile lines) after its drop-ins."""
    path = units / unit
    if not path.exists():
        return "", [], []
    exec_start, env, file_env = "", [], []
    for conf in [path, *sorted((units / f"{unit}.d").glob("*.conf"))]:
        for line in conf.read_text().splitlines():
            key, _, value = line.partition("=")
            if key == "ExecStart":
                exec_start = value
            elif key == "Environment":
                env.append(value)
            elif key == "EnvironmentFile":
                file_env += Path(value).read_text().split()
    return exec_start, env, file_env

def start(unit):
    exec_start, env, file_env = merged(unit)
    if not exec_start or (root / "start-fails").exists():
        sys.exit(1)
    pid = str(4000 + len(list(proc.iterdir())))
    (proc / pid).mkdir()
    (proc / pid / "cmdline").write_text("\0".join(exec_start.split()) + "\0")
    (proc / pid / "environ").write_text("".join(f"{e}\0" for e in env + file_env))
    (run / unit).write_text(pid)

def stop(unit):
    (run / unit).unlink(missing_ok=True)

unit = next((a for a in args if a.startswith("cloudflared")), "cloudflared")
unit = unit.removesuffix(".service") + ".service"
if name == "systemctl":
    verb = next(a for a in args if not a.startswith("-"))
    if verb == "show":
        exec_start, env, _ = merged(unit)
        merged_exec = ""
        if exec_start:
            merged_exec = f"{{ path={exec_start.split()[0]} ; argv[]={exec_start} ; ignore_errors=no ; pid=0 }}"
        print({
            "MainPID": (run / unit).read_text() if (run / unit).exists() else "0",
            "ExecStart": merged_exec,
            "Environment": " ".join(env),
        }[args[args.index("-p") + 1]])
    elif verb == "is-active":
        sys.exit(0 if (run / unit).exists() else 3)
    elif verb == "is-enabled":
        sys.exit(0 if (root / "enabled").exists() else 1)
    elif verb == "enable":
        (root / "enabled").touch()
        if "--now" in args and not (run / unit).exists():
            start(unit)
    elif verb == "restart":
        stop(unit)
        start(unit)
elif args[:2] == ["service", "uninstall"]:
    stop(unit)
    if not (units / unit).exists():
        sys.exit(1)
    (units / unit).unlink()
elif args[:2] == ["service", "install"]:
    if (units / unit).exists():
        sys.exit("already installed")
    (units / unit).write_text(
        f"[Service]\nExecStart=/usr/bin/cloudflared --no-autoupdate tunnel run --token {args[2]}\n"
    )
    (root / "enabled").touch()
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
        for name in ("systemd", "proc", "run", "bin", "etc"):
            (self.root / name).mkdir()
        for name in ("systemctl", "cloudflared"):
            stub = self.root / "bin" / name
            stub.write_text(STUB)
            stub.chmod(0o755)
        self.systemd = self.root / "systemd"
        self.drop_in = self.systemd / f"{self.unit}.d" / "http2.conf"

    def install(self, token: str, *, drop_in: str | None = None) -> None:
        (self.systemd / self.unit).write_text(
            f"[Service]\nExecStart=/usr/bin/cloudflared --no-autoupdate tunnel run --token {token}\n"
        )
        if drop_in is not None:
            self.drop_in.parent.mkdir()
            self.drop_in.write_text(drop_in)
            self.drop_in.chmod(0o640)
        self.host("systemctl", "enable", "--now", "cloudflared")
        (self.root / "calls.log").write_text("")

    def env(self) -> dict[str, str]:
        return dict(
            os.environ,
            PATH=f"{self.root / 'bin'}:{os.environ['PATH']}",
            HOST_MODEL=str(self.root),
            SYSTEMD_DIR=str(self.systemd),
            PROC_DIR=str(self.root / "proc"),
            SETTLE_SECONDS="0",
        )

    def host(self, *command: str) -> None:
        subprocess.run(
            [str(self.root / "bin" / command[0]), *command[1:]], env=self.env(), check=True
        )

    def deploy(self, token: str, *args: str) -> subprocess.CompletedProcess[str]:
        """Runs the script as the deploy does: the token line + the script on bash's stdin."""
        result = subprocess.run(
            ["bash", "-s", "--", *(args or ("service",))],
            input=f"CLOUDFLARED_TOKEN={token}\n{SCRIPT.read_text()}",
            capture_output=True, text=True, check=False, env=self.env(),
        )
        for secret in (OLD, NEW, OTHER):
            self.assertNotIn(secret, result.stdout + result.stderr, "a token reached the log")
        return result

    def pid(self) -> str:
        return (self.root / "run" / self.unit).read_text()

    def calls(self) -> list[str]:
        log = self.root / "calls.log"
        return log.read_text().splitlines() if log.exists() else []

    def running(self) -> str:
        cmdline = (self.root / "proc" / self.pid() / "cmdline").read_text()
        return cmdline.replace("\0", " ").strip()

    def assert_untouched(self, pid: str) -> None:
        self.assertEqual(self.pid(), pid, "the tunnel was restarted")
        touched = [c for c in self.calls() if " service " in c or "restart" in c or " stop" in c]
        self.assertEqual(touched, [])


class ServiceTunnelTests(HostModel):
    def test_unchanged_token_leaves_the_running_tunnel_alone(self) -> None:
        self.install(OLD)
        pid = self.pid()
        result = self.deploy(OLD)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("unchanged", result.stdout)
        self.assert_untouched(pid)

    def test_unchanged_token_in_a_drop_in_leaves_both_alone(self) -> None:
        self.install(OLD, drop_in=HTTP2.format(OLD))
        pid = self.pid()
        result = self.deploy(OLD)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assert_untouched(pid)
        self.assertEqual(self.drop_in.read_text(), HTTP2.format(OLD))

    def test_an_active_but_disabled_tunnel_is_enabled_without_a_restart(self) -> None:
        self.install(OLD)
        pid = self.pid()
        (self.root / "enabled").unlink()
        self.assertEqual(self.deploy(OLD).returncode, 0)
        self.assertTrue((self.root / "enabled").exists())
        self.assert_untouched(pid)

    def test_a_changed_token_reinstalls_once_and_runs_the_new_one(self) -> None:
        self.install(OLD)
        result = self.deploy(NEW)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn(f"--token {NEW}", self.running())
        self.assertEqual(self.calls().count("cloudflared service install <TOKEN>"), 1)
        pid = self.pid()
        (self.root / "calls.log").write_text("")
        self.assertEqual(self.deploy(NEW).returncode, 0)
        self.assert_untouched(pid)

    def test_a_changed_token_goes_into_the_drop_in_which_keeps_its_options(self) -> None:
        self.install(OLD, drop_in=HTTP2.format(OLD))
        result = self.deploy(NEW)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.drop_in.read_text(), HTTP2.format(NEW))
        self.assertEqual(self.drop_in.stat().st_mode & 0o777, 0o640)
        leftovers = [p for p in self.drop_in.parent.iterdir() if p != self.drop_in]
        self.assertEqual(leftovers, [], "a copy with a token was left behind")
        self.assertIn(f"--protocol http2 run --token {NEW}", self.running())

    def test_a_drop_in_with_its_own_token_fails_and_touches_nothing(self) -> None:
        """Neither the secret nor what the last deploy installed: nobody knows which is right."""
        self.install(OLD, drop_in=HTTP2.format(OTHER))
        pid = self.pid()
        for token in (OLD, NEW):
            result = self.deploy(token)
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("::error::", result.stdout + result.stderr)
            self.assertIn("http2.conf", result.stdout + result.stderr)
            self.assert_untouched(pid)
            self.assertEqual(self.drop_in.read_text(), HTTP2.format(OTHER))

    def test_a_token_changed_on_disk_but_not_running_is_not_unchanged(self) -> None:
        """The RUNNING process counts: a half-done rotation must be finished."""
        self.install(OLD)
        unit = self.systemd / self.unit
        unit.write_text(unit.read_text().replace(OLD, NEW))
        self.assertEqual(self.deploy(NEW).returncode, 0)
        self.assertIn(NEW, self.running())

    def test_an_outdated_token_waiting_for_the_next_start_is_replaced(self) -> None:
        self.install(NEW)
        unit = self.systemd / self.unit
        unit.write_text(unit.read_text().replace(NEW, OLD))
        self.assertEqual(self.deploy(NEW).returncode, 0)
        self.assertIn(NEW, unit.read_text())

    def test_a_missing_or_stopped_service_is_installed(self) -> None:
        self.assertEqual(self.deploy(NEW).returncode, 0)
        self.assertIn(NEW, self.running())
        (self.root / "run" / self.unit).unlink()
        self.assertEqual(self.deploy(NEW).returncode, 0)
        self.assertIn(NEW, self.running())

    def test_a_tunnel_that_does_not_start_fails_the_step(self) -> None:
        self.install(OLD)
        (self.root / "start-fails").touch()
        result = self.deploy(NEW)
        self.assertNotEqual(result.returncode, 0)

    def test_an_empty_or_broken_token_touches_nothing(self) -> None:
        self.install(OLD)
        pid = self.pid()
        for token in ("", "'not a token; reboot'"):
            result = self.deploy(token)
            self.assertNotEqual(result.returncode, 0)
            self.assert_untouched(pid)

    def test_a_trailing_newline_in_the_secret_is_the_same_token(self) -> None:
        self.install(OLD)
        pid = self.pid()
        result = self.deploy(f"$'{OLD}\\n'")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assert_untouched(pid)

    def test_a_comment_with_another_token_is_not_a_conflict(self) -> None:
        self.install(OLD, drop_in=f"# was --token {OTHER}\n{HTTP2.format(OLD)}")
        pid = self.pid()
        result = self.deploy(OLD)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assert_untouched(pid)


class PrbaTunnelTests(HostModel):
    unit = "cloudflared-prba.service"

    def setUp(self) -> None:
        super().setUp()
        self.etc = self.root / "etc" / "presenter-prba"
        self.source = self.root / "cloudflared-prba.service"
        self.source.write_text(
            f"[Service]\nEnvironmentFile={self.etc}/cloudflared.env\nExecStart=/usr/bin/x\n"
        )

    def deploy_prba(self, token: str) -> subprocess.CompletedProcess[str]:
        return self.deploy(token, "prba", str(self.etc), str(self.source))

    def test_only_a_changed_token_or_unit_restarts_it(self) -> None:
        first = self.deploy_prba(OLD)
        self.assertEqual(first.returncode, 0, first.stderr)
        env_file = self.etc / "cloudflared.env"
        self.assertEqual(env_file.read_text(), f"TUNNEL_TOKEN={OLD}\n")
        self.assertEqual(env_file.stat().st_mode & 0o777, 0o600)
        self.assertIn("tunnel --no-autoupdate run", self.running())
        pid = self.pid()

        (self.root / "calls.log").write_text("")
        self.assertEqual(self.deploy_prba(OLD).returncode, 0)
        self.assert_untouched(pid)

        self.assertEqual(self.deploy_prba(NEW).returncode, 0)
        rotated = self.pid()
        self.assertNotEqual(rotated, pid)
        self.assertEqual(env_file.read_text(), f"TUNNEL_TOKEN={NEW}\n")

        self.source.write_text(self.source.read_text() + "RestartSec=9\n")
        self.assertEqual(self.deploy_prba(NEW).returncode, 0)
        self.assertNotEqual(self.pid(), rotated)

    def test_it_never_installs_the_shared_service(self) -> None:
        result = self.deploy_prba(OLD)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual([c for c in self.calls() if c.startswith("cloudflared ")], [])


if __name__ == "__main__":
    unittest.main()
