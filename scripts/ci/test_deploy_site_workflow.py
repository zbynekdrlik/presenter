"""The reusable site deploy (#918): SNV keeps every step it ran, PRBA skips the device steps.

Run: python3 -m unittest discover -s scripts/ci -p 'test_deploy_site_workflow.py' -v
"""

from __future__ import annotations

import json
import os
import re
import subprocess
import tempfile
import unittest
from pathlib import Path

import yaml

ROOT = Path(__file__).resolve().parents[2]
SITE = ROOT / ".github/workflows/deploy-site.yml"
DEPLOY = ROOT / ".github/workflows/deploy.yml"
RELEASE = ROOT / ".github/workflows/release.yml"

# The SNV deploy job's steps before #918 (deploy.yml at d0381c73), in order, plus
# "Ensure the service user" (#929), "Enforce EEE off on wired NICs (rig PC)" (#988)
# "Configure listening transcription" (#852 C3-8), "Configure local HTTPS" and
# "Verify local HTTPS (skipped if its variable is unset)" (#1011).
SNV_STEPS = [
    "Check out the private Bible modules (#859)",
    "Download build artifacts",
    "Place binaries",
    "Setup SSH for deployment",
    "Ensure the service user",
    "Create deploy directory",
    "Ensure ADB is installed",
    "Ensure NDI SDK and avahi-daemon are installed",
    "Ensure GStreamer + VA-API are installed",
    "Stage binaries on prod (pull from GitHub, service keeps running)",
    "Backup database",
    "Validate database schema",
    "Deploy Bible files",
    "Sync ProPresenter libraries from git",
    "Import ProPresenter (first deploy or schema reset)",
    "Deploy systemd service",
    "Configure TURN credentials",
    "Configure AI backend",
    "Enforce EEE off on wired NICs (rig PC)",
    "Configure listening transcription",
    "Configure local HTTPS",
    "Swap staged binaries and restart service",
    "Verify deployment",
    "Post-deploy smoke test",
    "Verify AI status",
    "NDI fan-out self-heal (#768)",
    "Show deployment info",
    "Install & configure cloudflared (skipped if vars unset)",
    "Import Bible translations",
    "Deploy Companion module",
    "Verify effective RUST_LOG (#850 O1)",
    "Verify local HTTPS (skipped if its variable is unset)",
]

HARDWARE_STEPS = [
    "Ensure ADB is installed",
    "Ensure NDI SDK and avahi-daemon are installed",
    "Ensure GStreamer + VA-API are installed",
    "Configure TURN credentials",
    "Enforce EEE off on wired NICs (rig PC)",
    "Configure local HTTPS",
    "NDI fan-out self-heal (#768)",
    "Deploy Companion module",
]
LIBRARY_STEPS = [
    "Sync ProPresenter libraries from git",
    "Import ProPresenter (first deploy or schema reset)",
]


def load(path: Path) -> dict:
    return yaml.safe_load(path.read_text(encoding="utf-8"))


def site_steps() -> list[dict]:
    return load(SITE)["jobs"]["deploy"]["steps"]


def runs_for(step: dict, inputs: dict[str, object]) -> bool:
    """Evaluate the few `if:` shapes deploy-site.yml uses for one site's inputs."""
    cond = str(step.get("if", "")).strip()
    if not cond:
        return True
    cond = cond.removeprefix("${{").removesuffix("}}").strip()
    if cond == "inputs.hardware":
        return bool(inputs["hardware"])
    if cond == "inputs.library_sync":
        return bool(inputs["library_sync"])
    if cond == "!inputs.library_sync":
        return not inputs["library_sync"]
    # `inputs.site == 'A' && vars… || inputs.site == 'B' && vars…` (the vars part is set per
    # repo, assumed set).
    alternatives = [part.strip() for part in cond.split("||")]
    if all(part.startswith("inputs.site == '") for part in alternatives):
        return any(inputs["site"] == part.split("'")[1] for part in alternatives)
    raise AssertionError(f"unknown if: {cond}")


def call_inputs(job: str, workflow: Path = DEPLOY) -> dict[str, object]:
    return load(workflow)["jobs"][job]["with"]


def pp_inputs() -> dict[str, object]:
    return call_inputs("deploy-pp", RELEASE)


class DeploySiteWorkflowTest(unittest.TestCase):
    def names_for(self, job: str, workflow: Path = DEPLOY) -> list[str]:
        inputs = call_inputs(job, workflow)
        return [s["name"] for s in site_steps() if "name" in s and runs_for(s, inputs)]

    def test_snv_runs_exactly_its_old_steps(self) -> None:
        self.assertEqual(self.names_for("deploy"), SNV_STEPS)

    def test_pp_runs_every_hardware_site_step(self) -> None:
        """#1004: PP is a hardware site — the same steps as SNV, nothing skipped."""
        self.assertEqual(self.names_for("deploy-pp", RELEASE), SNV_STEPS)

    def test_prba_skips_device_and_library_steps(self) -> None:
        names = self.names_for("deploy-prba")
        for step in HARDWARE_STEPS + LIBRARY_STEPS:
            self.assertNotIn(step, names)
        self.assertNotIn("Install & configure cloudflared (skipped if vars unset)", names)

    def test_prba_requires_the_seeded_db_before_any_db_step(self) -> None:
        names = self.names_for("deploy-prba")
        self.assertIn("Require the seeded database", names)
        self.assertLess(names.index("Require the seeded database"), names.index("Backup database"))
        self.assertIn("Configure the PRBA tunnel (skipped if vars unset)", names)

    def test_prba_runs_after_snv(self) -> None:
        needs = load(DEPLOY)["jobs"]["deploy-prba"]["needs"]
        self.assertIn("deploy", needs)

    def test_prba_call_has_no_devices_and_no_song_sync(self) -> None:
        inputs = call_inputs("deploy-prba")
        self.assertIs(inputs["hardware"], False)
        self.assertIs(inputs["library_sync"], False)
        self.assertEqual(inputs["deploy_dir"], "/opt/presenter-prba")

    def test_no_hardcoded_snv_path_or_port_left(self) -> None:
        text = SITE.read_text(encoding="utf-8")
        code = "\n".join(line for line in text.splitlines() if not line.strip().startswith("#"))
        self.assertNotIn("/opt/presenter/", code)
        self.assertNotIn("localhost:80/", code)
        self.assertNotIn("/etc/presenter/", code)

    def test_prba_unit_sets_rust_log_once_and_no_sync_peer(self) -> None:
        unit = (ROOT / "scripts/deploy/presenter-prba.service").read_text(encoding="utf-8")
        self.assertEqual(sum(1 for l in unit.splitlines() if l.startswith("Environment=RUST_LOG=")), 1)
        self.assertNotIn("PRESENTER_SYNC_PEER_URL", unit)
        self.assertIn("Environment=PRESENTER_COMPANION_ENABLED=0", unit)
        self.assertIn("Environment=PRESENTER_PORT=8081", unit)


def step(name: str) -> dict:
    return next(s for s in site_steps() if s.get("name") == name)


def run_of(name: str) -> str:
    return str(step(name)["run"])


def code_lines(text: str) -> str:
    return "\n".join(l for l in text.splitlines() if not l.strip().startswith("#"))


def unit_values_lines(text: str) -> list[str]:
    """The unit's setting lines (no comments)."""
    return [l for l in text.splitlines() if l and not l.startswith("#")]


def unit_values(text: str, key: str) -> list[str]:
    """Every value of `key=` in a unit text, in order (a drop-in's later value wins)."""
    return [l.split("=", 1)[1] for l in text.splitlines() if l.startswith(f"{key}=")]


# A write verb, and the deploy-dir references (direct or via the steps' own path variables).
WRITE_VERBS = re.compile(r"(?:^|[\s;|&(])(mkdir|cp|mv|rm|install|tee|unzip|chmod)\b")
EXPR = re.compile(r"\$\{\{\s*([^}]*?)\s*\}\}")
DIR_REFS = ("${{env.DEPLOY_DIR}}", "$BACKUP_DIR", "${BACKUP_DIR}", "$DB_PATH")


def unprivileged_deploy_dir_writes(script: str) -> list[str]:
    """Lines that write the deploy dir without sudo: a path naming it (directly or through the
    steps' own path variables), or a relative path after `cd` into it. `staging.new` is the
    deploy user's own."""
    bad = []
    cwd = ""
    for line in code_lines(script).splitlines():
        # `${{ env.X }}` as one token, so a path built from it splits as one word.
        text = EXPR.sub(lambda e: "${{" + e.group(1).replace(" ", "") + "}}", line.strip())
        if text.startswith("cd "):
            cwd = text[3:].strip().strip('"')
        m = WRITE_VERBS.search(text)
        if not m or "sudo" in text[: m.start(1)]:
            continue
        args = [t.strip("\"'") for t in text[m.end(1):].split("&&")[0].split()]
        if m.group(1) in ("cp", "mv", "install"):
            args = args[-1:]  # only the destination is written
        named = [t for t in args if any(ref in t for ref in DIR_REFS)]
        # `xargs rm` takes its paths from the listing earlier on the line.
        if m.group(1) == "rm" and "xargs" in text[: m.start(1)]:
            named = [t for t in text.split() if any(ref in t for ref in DIR_REFS)]
        if any("staging.new" not in t for t in named):
            bad.append(text)
            continue
        if cwd == "${{env.DEPLOY_DIR}}" and any(
            not t.startswith(("-", "/", "$")) and "staging.new" not in t for t in args
        ):
            bad.append(text)
    return bad


class ServiceUserTest(unittest.TestCase):
    """#929: each site's service runs as its own system user (dstack two-networks.md §3)."""

    def test_snv_runs_as_presenter_and_deploys_as_newlevel(self) -> None:
        inputs = call_inputs("deploy")
        self.assertEqual(inputs["service_user"], "presenter")
        self.assertEqual(inputs["deploy_user"], "newlevel")

    def test_prba_runs_as_its_own_account(self) -> None:
        inputs = call_inputs("deploy-prba")
        self.assertEqual(inputs["service_user"], inputs["deploy_user"])
        self.assertEqual(inputs["service_user"], "presenter-prba")

    def test_service_user_is_a_required_input(self) -> None:
        inp = load(SITE)[True]["workflow_call"]["inputs"]["service_user"]
        self.assertIs(inp["required"], True)

    def test_snv_effective_unit_runs_as_presenter_with_gpu_and_port_80(self) -> None:
        """The committed unit + the drop-in the deploy writes = what systemd runs on SNV."""
        unit = (ROOT / "scripts/deploy/presenter.service").read_text(encoding="utf-8")
        run = run_of("Swap staged binaries and restart service")
        self.assertIn("printf '[Service]\\nUser=%s\\nGroup=%s\\n' \"$SERVICE_USER\" \"$SERVICE_USER\"", run)
        self.assertIn("service.d/service-user.conf", run)
        self.assertNotIn("service-user.conf", run_of("Deploy systemd service"))
        user = call_inputs("deploy")["service_user"]
        effective = unit + f"\n[Service]\nUser={user}\nGroup={user}\n"
        self.assertEqual(unit_values(effective, "User")[-1], "presenter")
        self.assertEqual(unit_values(effective, "Group")[-1], "presenter")
        self.assertEqual(unit_values(effective, "SupplementaryGroups"), ["render video"])
        self.assertEqual(unit_values(effective, "AmbientCapabilities"), ["CAP_NET_BIND_SERVICE"])
        self.assertEqual(unit_values(effective, "CapabilityBoundingSet"), ["CAP_NET_BIND_SERVICE"])
        # HOME of the service user is the deploy dir (ensure_service_user.sh), which must be
        # the unit's writable path — adb writes its key and server port file there.
        self.assertEqual(unit_values(effective, "ReadWritePaths"), [call_inputs("deploy")["deploy_dir"]])
        self.assertEqual(unit_values(effective, "WorkingDirectory"), [call_inputs("deploy")["deploy_dir"]])

    def test_the_service_user_step_runs_the_script_before_anything_touches_the_dir(self) -> None:
        names = [s["name"] for s in site_steps() if "name" in s]
        self.assertLess(names.index("Setup SSH for deployment"), names.index("Ensure the service user"))
        self.assertLess(names.index("Ensure the service user"), names.index("Create deploy directory"))
        run = run_of("Ensure the service user")
        self.assertIn("< scripts/deploy/ensure_service_user.sh", run)
        self.assertIn("${{ inputs.hardware }}", run)

    def test_no_recursive_chown_while_the_old_service_runs(self) -> None:
        """A `chown -R` before the stop would take the database away from the running service."""
        names = [s["name"] for s in site_steps() if "name" in s]
        swap = names.index("Swap staged binaries and restart service")
        for s in site_steps()[: swap + 1]:
            if s.get("name") == "Swap staged binaries and restart service":
                continue
            self.assertNotIn("chown -R", code_lines(str(s.get("run", ""))), s.get("name"))
        run = code_lines(run_of("Swap staged binaries and restart service"))
        stop = run.index("systemctl stop")
        chown = run.index("sudo chown -R ${{ env.SERVICE_USER }}:${{ env.SERVICE_USER }}")
        dropin = run.index("service.d/service-user.conf")
        reload = run.index("systemctl daemon-reload", dropin)
        start = run.index("systemctl start")
        # The new user takes effect only once the tree is its own: a crash-restart of the old
        # service earlier in the deploy must never start it as `presenter` on newlevel's files.
        self.assertLess(stop, chown)
        self.assertLess(chown, dropin)
        self.assertLess(dropin, reload)
        self.assertLess(reload, start)
        self.assertIn("sudo mv -f staging.new/presenter-server", run)

    def test_deploy_user_never_writes_into_the_deploy_dir_itself(self) -> None:
        """Only staging.new is the deploy user's; every other write goes through sudo."""
        for s in site_steps():
            bad = unprivileged_deploy_dir_writes(str(s.get("run", "")))
            self.assertEqual(bad, [], s.get("name"))

    def test_the_write_check_catches_the_pre_929_backup(self) -> None:
        """Negative control: the backup step as it was before #929 must be flagged."""
        old = """
          cd "${{ env.DEPLOY_DIR }}"
          DB_PATH="${{ env.DEPLOY_DIR }}/presenter.db"
          BACKUP_DIR="${{ env.DEPLOY_DIR }}/backups"
          mkdir -p "$BACKUP_DIR"
            cp "$DB_PATH" "${BACKUP_DIR}/presenter-${TIMESTAMP}.db"
            ls -t "$BACKUP_DIR"/presenter-*.db 2>/dev/null | tail -n +6 | xargs -r rm --
          mv -f staging.new/presenter-server .
        """
        self.assertEqual(len(unprivileged_deploy_dir_writes(old)), 4)

    def test_an_existing_deploy_dir_keeps_its_owner_until_the_swap(self) -> None:
        run = code_lines(run_of("Create deploy directory"))
        self.assertIn("test -d ${{ env.DEPLOY_DIR }} ||", run)
        self.assertNotIn("chown", run)

    def test_staging_dir_belongs_to_the_deploy_user(self) -> None:
        run = run_of("Stage binaries on prod (pull from GitHub, service keeps running)")
        self.assertIn(
            "sudo install -d -o ${{ env.DEPLOY_USER }} -g ${{ env.DEPLOY_USER }} ${{ env.DEPLOY_DIR }}/staging.new",
            run,
        )

    def test_database_writers_run_as_the_service_user(self) -> None:
        for name in ("Import ProPresenter (first deploy or schema reset)", "Import Bible translations"):
            self.assertIn("sudo -u ${{ env.SERVICE_USER }} env", run_of(name), name)

    def test_files_from_the_runner_land_owned_by_the_service_user(self) -> None:
        bibles = run_of("Deploy Bible files")
        self.assertIn("deploy-target:${{ env.DEPLOY_DIR }}/staging.new/bibles/", bibles)
        self.assertIn("sudo install -m 0644 -o ${{ env.SERVICE_USER }} -g ${{ env.SERVICE_USER }}", bibles)
        libs = run_of("Sync ProPresenter libraries from git")
        self.assertIn('--rsync-path="sudo rsync"', libs)
        self.assertIn("--chown=${{ env.SERVICE_USER }}:${{ env.SERVICE_USER }}", libs)

    def test_verify_fails_unless_the_process_runs_as_the_service_user(self) -> None:
        run = run_of("Verify deployment")
        self.assertIn("systemctl show -p User --value", run)
        self.assertIn('"$PID_USER" != "${{ env.SERVICE_USER }}"', run)
        self.assertIn("exit 1", run[run.index("PID_USER"):])


class PpReleaseTest(unittest.TestCase):
    """#1004: release.yml deploys PP through the same reusable site deploy as SNV."""

    def test_pp_call_is_a_hardware_site_with_its_own_service_user(self) -> None:
        inputs = pp_inputs()
        self.assertEqual(inputs["site"], "PP")
        self.assertEqual(inputs["deploy_host"], "companion-pp.lan")
        self.assertEqual(inputs["service_user"], "presenter")
        self.assertEqual(inputs["deploy_user"], "newlevel")
        self.assertEqual(inputs["deploy_dir"], "/opt/presenter")
        self.assertEqual(inputs["http_port"], "80")
        self.assertIs(inputs["hardware"], True)
        self.assertIs(inputs["library_sync"], True)
        # GPU-less: the VA-API encoder is a warning there, never a failed release.
        self.assertIs(inputs["vaapi_required"], False)
        self.assertNotIn("vaapi_required", call_inputs("deploy"))

    def test_local_https_is_off_unless_the_sites_variable_is_set(self) -> None:
        """#1011: SNV and PP each have their own variable; PRBA and dev have none."""
        declared = load(SITE)[True]["workflow_call"]["inputs"]
        for name in ("tls_name", "acme_directory", "tls_check_address"):
            self.assertIs(declared[name]["required"], False)
            self.assertEqual(declared[name]["default"], "")
        self.assertEqual(call_inputs("deploy")["tls_name"], "${{ vars.SNV_TLS_NAME }}")
        self.assertEqual(pp_inputs()["tls_name"], "${{ vars.PP_TLS_NAME }}")
        self.assertEqual(call_inputs("deploy")["tls_check_address"], "${{ vars.SNV_TLS_CHECK_ADDRESS }}")
        self.assertEqual(pp_inputs()["tls_check_address"], "${{ vars.PP_TLS_CHECK_ADDRESS }}")
        self.assertNotIn("tls_name", call_inputs("deploy-prba"))
        self.assertNotIn("tls_check_address", call_inputs("deploy-prba"))
        units = ROOT / "scripts/deploy"
        unit = (units / "presenter.service").read_text(encoding="utf-8")
        self.assertIn("EnvironmentFile=-/etc/presenter/tls.env", unit_values_lines(unit))
        for other in ("presenter-prba.service", "presenter-dev.service"):
            self.assertNotIn("tls.env", (units / other).read_text(encoding="utf-8"))

    def test_the_local_https_step_really_writes_or_removes_the_file(self) -> None:
        """#1011: run the step with a fake `ssh` that runs the remote command here."""
        script = run_of("Configure local HTTPS")
        token = "t" * 24
        name = {"TLS_NAME": "app.example.org"}
        secret = {"ACME_DNS_TOKEN": token}
        with tempfile.TemporaryDirectory() as folder:
            etc = Path(folder) / "etc"
            env_file = etc / "tls.env"
            bin_dir = Path(folder) / "bin"
            bin_dir.mkdir()
            for tool, body in {"ssh": 'shift; exec bash -c "$*"', "sudo": 'exec "$@"', "systemctl": ":"}.items():
                (bin_dir / tool).write_text(f"#!/bin/bash\n{body}\n", encoding="utf-8")
                (bin_dir / tool).chmod(0o755)

            def run(values: dict[str, str]) -> subprocess.CompletedProcess[str]:
                empty = dict.fromkeys(step("Configure local HTTPS")["env"], "")
                env = {"PATH": f"{bin_dir}:{os.environ['PATH']}", **empty, **values}
                return subprocess.run(
                    ["bash", "-c", script.replace("${{ env.ETC_DIR }}", str(etc))],
                    env=env, capture_output=True, text=True, check=False,
                )

            etc.mkdir()
            env_file.write_text("old", encoding="utf-8")
            env_file.chmod(0o644)
            done = run({**name, **secret, "ACME_CONTACT": "admin@example.org"})
            self.assertEqual(done.returncode, 0, done.stderr)
            self.assertNotIn(token, done.stdout + done.stderr)
            self.assertEqual(env_file.stat().st_mode & 0o777, 0o600)
            self.assertEqual(env_file.read_text(encoding="utf-8").splitlines(), [
                "PRESENTER_TLS_NAME=app.example.org",
                "PRESENTER_ACME_CONTACT=admin@example.org",
                f"PRESENTER_ACME_DNS_TOKEN={token}",
                "# end of tls.env",
            ])
            self.assertEqual([f.name for f in etc.iterdir()], ["tls.env"])
            done = run(name)
            self.assertEqual(done.returncode, 0, "a missing token never fails the deploy")
            self.assertIn("::warning::PRESENTER_ACME_DNS_TOKEN is not set", done.stdout)
            self.assertEqual(env_file.read_text(encoding="utf-8"), "PRESENTER_TLS_NAME=app.example.org\n# end of tls.env\n")
            for bad in ({"TLS_NAME": "a.org\nEVIL=1"}, {**name, "ACME_DNS_TOKEN": f"{token}\nEVIL=1"},
                        {**name, "ACME_CONTACT": "a@b.c d"}, {**name, "ACME_DIRECTORY": "https://x/\nEVIL=1"}):
                done = run(bad)
                self.assertEqual(done.returncode, 1, bad)
                self.assertNotIn(token, done.stdout + done.stderr)
            self.assertEqual(env_file.read_text(encoding="utf-8"), "PRESENTER_TLS_NAME=app.example.org\n# end of tls.env\n")
            self.assertEqual(run(secret).returncode, 0)
            self.assertFalse(env_file.exists(), "no name: off, whatever the secret is")
            self.assertEqual(run({}).returncode, 0, "nothing to remove is fine")

    def test_the_token_reaches_no_host_while_local_https_is_off(self) -> None:
        """#1011, the state today: the secret is set, no *_TLS_NAME variable is."""
        token = "t" * 24
        with tempfile.TemporaryDirectory() as folder:
            etc, bin_dir, sent = Path(folder) / "etc", Path(folder) / "bin", Path(folder) / "sent"
            etc.mkdir()
            bin_dir.mkdir()
            tools = {
                # Everything that goes to the host: the command and its input.
                "ssh": f'echo "$@" >> {sent}; shift; tee -a {sent} | bash -c "$*"',
                "scp": f'echo "scp $*" >> {sent}',
                "sudo": 'exec "$@"',
                "systemctl": ":",
            }
            for tool, body in tools.items():
                (bin_dir / tool).write_text(f"#!/bin/bash\n{body}\n", encoding="utf-8")
                (bin_dir / tool).chmod(0o755)
            optional = {
                "ACME_DIRECTORY": "https://ca.example.org/directory",
                "ACME_CONTACT": "admin@example.org",
            }
            for old_file in (None, f"PRESENTER_ACME_DNS_TOKEN={token}\n"):
                for others in ({}, optional):
                    with self.subTest(old_file=bool(old_file), others=bool(others)):
                        sent.write_text("", encoding="utf-8")
                        if old_file:
                            (etc / "tls.env").write_text(old_file, encoding="utf-8")
                        env = {
                            **dict.fromkeys(step("Configure local HTTPS")["env"], ""),
                            **others,
                            "PATH": f"{bin_dir}:{os.environ['PATH']}",
                            "ACME_DNS_TOKEN": token,
                        }
                        script = run_of("Configure local HTTPS").replace("${{ env.ETC_DIR }}", str(etc))
                        done = subprocess.run(
                            ["bash", "-c", script], env=env, stdin=subprocess.DEVNULL,
                            capture_output=True, text=True, check=False,
                        )
                        self.assertEqual(done.returncode, 0, done.stderr)
                        self.assertNotIn(token, sent.read_text(encoding="utf-8"))
                        self.assertNotIn(token, done.stdout + done.stderr)
                        self.assertIn("rm -f", sent.read_text(encoding="utf-8"))
                        self.assertEqual(list(etc.iterdir()), [], "no file on the host")

    def test_the_local_https_check_is_opt_in_last_and_checks_the_certificate(self) -> None:
        """#1011: run the real step with a fake `ssh` and `curl`."""
        name = "Verify local HTTPS (skipped if its variable is unset)"
        self.assertEqual(site_steps()[-1]["name"], name, "it can skip no other step")
        self.assertNotIn("secrets.", str(step(name)))
        with tempfile.TemporaryDirectory() as folder:
            bin_dir, calls = Path(folder), Path(folder) / "calls"
            tools = {
                "ssh": 'shift 2; bash -c "$*"',
                "curl": f'echo "$@" >> {calls}; [ -n "$ANSWER" ] || exit 60; echo "$ANSWER"',
                "sleep": ":",
            }
            for tool, body in tools.items():
                (bin_dir / tool).write_text(f"#!/bin/bash\n{body}\n", encoding="utf-8")
                (bin_dir / tool).chmod(0o755)

            def run(tls_name: str, address: str, state: str = "") -> subprocess.CompletedProcess[str]:
                calls.write_text("", encoding="utf-8")
                answer = '{"status": "ok", "https": {"state": "%s"}}' % state if state else ""
                env = {"PATH": f"{bin_dir}:{os.environ['PATH']}", "TLS_NAME": tls_name,
                       "TLS_ADDRESS": address, "ANSWER": answer}
                return subprocess.run(["bash", "-c", run_of(name)], env=env, stdin=subprocess.DEVNULL,
                                      capture_output=True, text=True, check=False)

            for tls_name in ("", "app.example.org"):
                done = run(tls_name, "")
                self.assertEqual((done.returncode, calls.read_text(encoding="utf-8")), (0, ""), "off: nothing is asked")
            done = run("", "10.0.0.5")
            self.assertEqual(done.returncode, 1, "HTTPS off while the router entry exists")
            self.assertIn("church devices cannot open the app", done.stdout)
            for tls_name, address in (("app.example.org", "10.0.0.5; reboot"), ("a'b", "10.0.0.5")):
                self.assertEqual(run(tls_name, address).returncode, 1)
                self.assertEqual(calls.read_text(encoding="utf-8"), "")

            done = run("app.example.org", "10.0.0.5", "serving")
            self.assertEqual(done.returncode, 0, done.stdout + done.stderr)
            asked = calls.read_text(encoding="utf-8").splitlines()
            self.assertEqual([line.split()[-1] for line in asked],
                             ["https://app.example.org/healthz", "https://app.example.org/ui/tablet"])
            for line in asked:
                self.assertIn("--resolve app.example.org:443:10.0.0.5", line)
                self.assertIn("--fail", line)
                for unchecked in (" -k", "--insecure", "-sSk"):
                    self.assertNotIn(unchecked, line)
            for state in ("certificateExpiring", "renewalHeld", "taskFailed"):
                done = run("app.example.org", "10.0.0.5", state)
                self.assertEqual(done.returncode, 0, state)
                self.assertIn(f"::warning::local HTTPS works, but needs a person: {state}", done.stdout)
            for state in ("chainNotTrusted", "certificateNotValid", "anything new"):
                self.assertEqual(run("app.example.org", "10.0.0.5", state).returncode, 1, state)
            done = run("app.example.org", "10.0.0.5")
            self.assertEqual(done.returncode, 1, "no valid certificate (curl exits 60)")
            self.assertIn("does not answer with a valid certificate", done.stdout)
            self.assertEqual(len(calls.read_text(encoding="utf-8").splitlines()), 30)

    def test_a_cut_off_tls_env_never_replaces_the_good_one(self) -> None:
        """#1011: the connection drops while the file is sent (`cat` still exits 0)."""
        script = run_of("Configure local HTTPS")
        token = "t" * 24
        good = "PRESENTER_TLS_NAME=old.example.org\n"
        with tempfile.TemporaryDirectory() as folder:
            etc, bin_dir = Path(folder) / "etc", Path(folder) / "bin"
            etc.mkdir()
            bin_dir.mkdir()
            (etc / "tls.env").write_text(good, encoding="utf-8")
            tools = {"sudo": 'exec "$@"', "systemctl": ":"}
            for tool, body in tools.items():
                (bin_dir / tool).write_text(f"#!/bin/bash\n{body}\n", encoding="utf-8")
                (bin_dir / tool).chmod(0o755)
            whole = len(f"PRESENTER_TLS_NAME=app.example.org\nPRESENTER_ACME_DNS_TOKEN={token}\n")
            # Nothing, inside the first line, at the end of a line, and all of the settings.
            for size in (0, 10, whole - 30, whole - 26, whole - 1, whole):
                ssh = f'#!/bin/bash\nshift\nif [[ "$*" == *cat* ]]; then head -c {size} | bash -c "$*"; else bash -c "$*"; fi\n'
                (bin_dir / "ssh").write_text(ssh, encoding="utf-8")
                (bin_dir / "ssh").chmod(0o755)
                env = {
                    **dict.fromkeys(step("Configure local HTTPS")["env"], ""),
                    "PATH": f"{bin_dir}:{os.environ['PATH']}",
                    "TLS_NAME": "app.example.org",
                    "ACME_DNS_TOKEN": token,
                }
                with self.subTest(size=size):
                    done = subprocess.run(
                        ["bash", "-c", script.replace("${{ env.ETC_DIR }}", str(etc))],
                        env=env, capture_output=True, text=True, check=False,
                    )
                    self.assertNotEqual(done.returncode, 0, "the deploy stops")
                    self.assertEqual((etc / "tls.env").read_text(encoding="utf-8"), good)
                    self.assertEqual([f.name for f in etc.iterdir()], ["tls.env"], "nothing left behind")
                    self.assertNotIn(token, done.stdout + done.stderr)

    def test_pp_gets_the_guest_listener(self) -> None:
        inputs = pp_inputs()
        self.assertEqual(inputs["guest_port"], "8099")
        self.assertEqual(inputs["guest_host"], "${{ vars.PP_GUEST_HOST }}")
        smoke = run_of("Post-deploy smoke test")
        self.assertIn('GUEST_PORT="${{ inputs.guest_port }}"', smoke)
        self.assertIn("must be 404", smoke)

    def test_every_hardware_site_gets_the_dante_listening_dropins(self) -> None:
        run = run_of("Deploy systemd service")
        hardware_part = run[run.index('if [ "${{ inputs.hardware }}" != "true" ]'):]
        self.assertIn("Environment=DANTE_SUBNET=10.77.7.0/24", hardware_part)
        self.assertIn("Environment=PRESENTER_LISTEN_DANTE_IFACE=enp2s0.70", hardware_part)

    def test_every_hardware_site_names_its_stage_and_sync_urls(self) -> None:
        for inputs in (call_inputs("deploy"), pp_inputs()):
            self.assertTrue(str(inputs["stage_url"]).startswith("${{ vars."), inputs["site"])
            self.assertTrue(str(inputs["sync_peer_url"]).startswith("http://100."), inputs["site"])
        # SNV pulls from PP and PP from SNV — never itself.
        self.assertNotEqual(call_inputs("deploy")["sync_peer_url"], pp_inputs()["sync_peer_url"])
        run = run_of("Deploy systemd service")
        self.assertIn("PRESENTER_ANDROID_STAGE_URL=%s\\n' \"$STAGE_URL\"", run)
        self.assertIn("PRESENTER_SYNC_PEER_URL=%s\\n' \"$SYNC_PEER_URL\"", run)

    def test_release_has_no_deploy_steps_of_its_own(self) -> None:
        jobs = load(RELEASE)["jobs"]
        self.assertEqual(set(jobs), {"build-release", "deploy-pp"})
        pp = jobs["deploy-pp"]
        self.assertEqual(pp["uses"], "./.github/workflows/deploy-site.yml")
        self.assertEqual(pp["needs"], "build-release")
        self.assertEqual(pp["secrets"], "inherit")
        # The staged pull lists this run's artifacts through the API.
        self.assertEqual(pp["permissions"].get("actions"), "read")
        upload = next(s for s in jobs["build-release"]["steps"] if s.get("name") == "Upload binaries for deploy job")
        self.assertEqual(upload["with"]["name"], "build-artifacts")

    def test_pp_uses_its_own_ssh_key_without_fallback(self) -> None:
        setup = step("Setup SSH for deployment")
        # Each env var carries only its own site's secret, and falls back to EMPTY, never to the
        # other site's secret (`|| ''` is the last operand).
        self.assertEqual(setup["env"]["KEY_PP"], "${{ inputs.site == 'PP' && secrets.DEPLOY_SSH_KEY_PP || '' }}")
        self.assertEqual(setup["env"]["KEY_DEFAULT"], "${{ inputs.site != 'PP' && secrets.DEPLOY_SSH_KEY || '' }}")
        run = code_lines(str(setup["run"]))
        self.assertIn('if [ "$SITE_NAME" = "PP" ]; then KEY="$KEY_PP"; else KEY="$KEY_DEFAULT"; fi', run)
        self.assertIn('if [ -z "$KEY" ]', run)
        self.assertNotIn("secrets.", run)

    def test_cloudflared_token_is_the_sites_own(self) -> None:
        cf = step("Install & configure cloudflared (skipped if vars unset)")
        self.assertEqual(cf["env"]["TOKEN_PROD"], "${{ inputs.site == 'SNV' && secrets.CLOUDFLARED_CREDS_PROD || '' }}")
        self.assertEqual(cf["env"]["TOKEN_PP"], "${{ inputs.site == 'PP' && secrets.CLOUDFLARED_CREDS_PP || '' }}")
        run = str(cf["run"])
        self.assertIn('SNV) TUNNEL_TOKEN="$TOKEN_PROD"', run)
        self.assertIn('PP) TUNNEL_TOKEN="$TOKEN_PP"', run)
        self.assertFalse(runs_for(cf, call_inputs("deploy-prba")))

    def test_vaapi_failure_is_fatal_only_where_required(self) -> None:
        run = run_of("Ensure GStreamer + VA-API are installed")
        missing = run[run.index("if ! gst-inspect-1.0 vah264enc"):]
        self.assertIn('if [ "${{ inputs.vaapi_required }}" = "true" ]', missing)
        self.assertLess(missing.index("exit 1"), missing.index("::warning::"))
        inp = load(SITE)[True]["workflow_call"]["inputs"]["vaapi_required"]
        self.assertIs(inp["default"], True)

    def test_companion_label_is_the_site(self) -> None:
        self.assertEqual(
            run_of("Deploy Companion module"),
            "bash scripts/deploy/deploy_companion_module.sh deploy-target ${{ inputs.site }}",
        )


class ImportDataServiceUserTest(unittest.TestCase):
    """#929/#1004: the manual re-import writes a site's tree as the user its service runs as."""

    def setUp(self) -> None:
        self.steps = {s["name"]: str(s.get("run", "")) for s in load(ROOT / ".github/workflows/import-data.yml")["jobs"]["import"]["steps"] if "name" in s}

    def test_service_user_is_read_from_the_running_unit(self) -> None:
        """Right before and after a site's user migration (PP: newlevel until its #1004 release)."""
        self.assertNotIn("service_user=", self.steps["Set environment variables"])
        su = self.steps["Read the service user"]
        self.assertIn('ssh deploy-target "systemctl show -p User --value ${{ steps.env.outputs.service_name }}"', su)
        self.assertIn("exit 1", su)
        self.assertIn('echo "service_user=$SU" >> "$GITHUB_OUTPUT"', su)
        names = list(self.steps)
        self.assertLess(names.index("Setup SSH"), names.index("Read the service user"))
        self.assertLess(names.index("Read the service user"), names.index("Backup database"))

    def test_db_writers_and_files_go_through_the_service_user(self) -> None:
        self.assertIn("sudo -u $SU env PRESENTER_DB_URL", self.steps["Import ProPresenter libraries"])
        self.assertIn("sudo -u ${{ steps.su.outputs.service_user }} env", self.steps["Import Bible translations"])
        self.assertIn('--rsync-path="sudo rsync" --chown=$SU:$SU', self.steps["Sync ProPresenter libraries from git"])
        backup = self.steps["Backup database"]
        self.assertIn('sudo mkdir -p "$BACKUP_DIR"', backup)
        self.assertIn('sudo cp "$DB_PATH"', backup)

    def test_prod_snapshot_for_dev_runs_as_the_db_owner(self) -> None:
        text = (ROOT / ".github/workflows/pipeline.yml").read_text(encoding="utf-8")
        self.assertIn('sudo -n -u \\"\\$(stat -c %U /opt/presenter/presenter.db)\\" python3', text)



CHECK_SCRIPT = ROOT / "scripts/deploy/check_local_https.sh"


class LocalHttpsCheckTest(unittest.TestCase):
    """#1011: the opt-in check of 443 after a deploy."""

    def test_it_runs_in_a_job_of_its_own_that_prba_does_not_wait_for(self) -> None:
        jobs = load(DEPLOY)["jobs"]
        check = jobs["verify-https"]
        self.assertEqual(check["needs"], "deploy")
        self.assertIn("vars.SNV_TLS_CHECK_ADDRESS", check["if"])
        self.assertNotIn("verify-https", jobs["deploy-prba"]["needs"])
        pp = load(RELEASE)["jobs"]["verify-https-pp"]
        self.assertEqual(pp["needs"], "deploy-pp")
        self.assertIn("vars.PP_TLS_CHECK_ADDRESS", pp["if"])
        names = [s.get("name", "") for s in site_steps()]
        self.assertFalse([n for n in names if n.startswith("Verify local HTTPS")])
        for job in (check, pp):
            self.assertNotIn("secrets.", str(job))
            run = "\n".join(str(step.get("run", "")) for step in job["steps"])
            self.assertIn("scripts/deploy/check_local_https.sh", run)

    def test_any_state_a_tablet_cannot_use_fails_wherever_it_is_listed(self) -> None:
        with tempfile.TemporaryDirectory() as folder:
            bin_dir, calls = Path(folder), Path(folder) / "calls"
            tools = {
                "curl": f'echo "$@" >> {calls}; [ -n "$ANSWER" ] || exit 60; echo "$ANSWER"',
                "sleep": ":",
            }
            for tool, body in tools.items():
                (bin_dir / tool).write_text(f"#!/bin/bash\n{body}\n", encoding="utf-8")
                (bin_dir / tool).chmod(0o755)

            def run(tls_name: str, address: str, answer: str = "") -> subprocess.CompletedProcess[str]:
                calls.write_text("", encoding="utf-8")
                env = {"PATH": f"{bin_dir}:{os.environ['PATH']}", "TLS_NAME": tls_name,
                       "TLS_ADDRESS": address, "ANSWER": answer}
                return subprocess.run(["bash", str(CHECK_SCRIPT)], env=env, stdin=subprocess.DEVNULL,
                                      capture_output=True, text=True, check=False)

            def health(state: str, states: list[str]) -> str:
                return json.dumps({"status": "ok", "https": {"state": state, "states": states}})

            self.assertEqual(run("app.example.org", "").returncode, 0, "no address: nothing to check")
            self.assertEqual(calls.read_text(encoding="utf-8"), "")
            done = run("", "10.0.0.5")
            self.assertEqual(done.returncode, 1, "HTTPS off while the router entry exists")
            for tls_name, address in (("app.example.org", "10.0.0.5; reboot"), ("a'b", "10.0.0.5")):
                self.assertEqual(run(tls_name, address).returncode, 1)
                self.assertEqual(calls.read_text(encoding="utf-8"), "")

            done = run("app.example.org", "10.0.0.5", health("serving", []))
            self.assertEqual(done.returncode, 0, done.stdout + done.stderr)
            asked = calls.read_text(encoding="utf-8").splitlines()
            self.assertEqual([line.split()[-1] for line in asked],
                             ["https://app.example.org/healthz", "https://app.example.org/ui/tablet"])
            for line in asked:
                self.assertIn("--resolve app.example.org:443:10.0.0.5", line)
                self.assertIn("--fail", line)
                for unchecked in (" -k", "--insecure", "-sSk"):
                    self.assertNotIn(unchecked, line)
            for states in (["certificateExpiring"], ["renewalHeld"], ["taskFailed"],
                           ["taskFailed", "certificateExpiring", "renewalHeld"]):
                done = run("app.example.org", "10.0.0.5", health(states[0], states))
                self.assertEqual(done.returncode, 0, states)
                self.assertIn("::warning::local HTTPS works, but needs a person", done.stdout)
            for states in (["chainNotTrusted"], ["certificateNotValid"], ["anything new"],
                           ["certificateExpiring", "chainNotTrusted"],
                           ["taskFailed", "renewalHeld", "notListening"]):
                done = run("app.example.org", "10.0.0.5", health(states[0], states))
                self.assertEqual(done.returncode, 1, states)
            # A server without the list (older than this check) does not pass.
            old = json.dumps({"https": {"state": "certificateExpiring"}})
            self.assertEqual(run("app.example.org", "10.0.0.5", old).returncode, 1)
            done = run("app.example.org", "10.0.0.5")
            self.assertEqual(done.returncode, 1, "no valid certificate (curl exits 60)")
            self.assertIn("does not answer with a valid certificate", done.stdout)
            self.assertEqual(len(calls.read_text(encoding="utf-8").splitlines()), 30)


if __name__ == "__main__":
    unittest.main()
