"""The reusable site deploy (#918): SNV keeps every step it ran, PRBA skips the device steps.

Run: python3 -m unittest discover -s scripts/ci -p 'test_deploy_site_workflow.py' -v
"""

from __future__ import annotations

import json
import os
import re
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

import yaml

ROOT = Path(__file__).resolve().parents[2]
SITE = ROOT / ".github/workflows/deploy-site.yml"
DEPLOY = ROOT / ".github/workflows/deploy.yml"
RELEASE = ROOT / ".github/workflows/release.yml"
PROVIDERS = ROOT / ".github/workflows/check-listen-providers.yml"

# The SNV deploy job's steps before #918 (deploy.yml at d0381c73), in order, plus
# "Ensure the service user" (#929), "Apply the dstack NIC standard (rig PC)" (#988),
# "Configure listening transcription" (#852 C3-8) and "Configure local HTTPS" (#1011).
SNV_STEPS = [
    "Check out the private Bible modules (#859)",
    "Download build artifacts",
    "Place binaries",
    "Setup SSH for deployment",
    "Ensure the service user",
    "Create deploy directory",
    "Ensure ADB is installed",
    "Ensure avahi-daemon is installed",
    "Install our NDI library (nstack)",
    "Ensure GStreamer + VA-API are installed",
    "Stage binaries on prod (pull from GitHub, service keeps running)",
    "Require the site's database",
    "Backup database",
    "Validate database schema",
    "Deploy Bible files",
    "Deploy systemd service",
    "Configure TURN credentials",
    "Configure AI backend",
    "Apply the dstack NIC standard (rig PC)",
    "Configure listening transcription",
    "Configure local HTTPS",
    "Install yt-dlp for talk summaries (#1080)",
    "Configure Study place stories (#1089)",
    "Swap staged binaries and restart service",
    "Verify deployment",
    "Check that the NDI library started",
    "Post-deploy smoke test",
    "Verify AI status",
    "NDI fan-out self-heal (#768)",
    "Show deployment info",
    "Install & configure cloudflared (skipped if vars unset)",
    "Import Bible translations",
    "Deploy Companion module",
    "Verify effective RUST_LOG (#850 O1)",
]

HARDWARE_STEPS = [
    "Ensure ADB is installed",
    "Ensure avahi-daemon is installed",
    "Install our NDI library (nstack)",
    "Ensure GStreamer + VA-API are installed",
    "Configure TURN credentials",
    "Apply the dstack NIC standard (rig PC)",
    "Configure local HTTPS",
    "NDI fan-out self-heal (#768)",
    "Deploy Companion module",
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
    # `inputs.site == 'A' && vars… || inputs.site == 'B' && vars…` (the vars part is set per
    # repo, assumed set).
    alternatives = [part.strip() for part in cond.split("||")]
    if all(part.startswith("inputs.site == '") for part in alternatives):
        return any(inputs["site"] == part.split("'")[1] for part in alternatives)
    raise AssertionError(f"unknown if: {cond}")


def job_if_holds(cond: str, results: dict[str, str], cancelled: bool, variables: dict[str, str] | None = None) -> bool:
    """A job-level `if:` of the shapes the deploy workflows use: `${{ }}` around
    `&&`-joined `!cancelled()` / `needs.<job>.result == '<result>'` /
    `vars.<NAME> == '<value>'` terms. An
    empty condition is GitHub's default `success()` (every needed job
    succeeded); any other shape fails the test so the evaluator grows with it.
    """
    text = cond.strip()
    if text.startswith("${{") and text.endswith("}}"):
        text = text[3:-2].strip()
    if not text:
        return not cancelled and all(result == "success" for result in results.values())
    holds = True
    for term in (part.strip() for part in text.split("&&")):
        if term == "!cancelled()":
            holds = holds and not cancelled
            continue
        switch = re.fullmatch(r"vars\.(\w+) == '(\w+)'", term)
        if switch:
            holds = holds and (variables or {}).get(switch.group(1)) == switch.group(2)
            continue
        match = re.fullmatch(r"needs\.([\w-]+)\.result == '(\w+)'", term)
        if not match:
            raise AssertionError(f"unknown job condition term: {term}")
        holds = holds and results[match.group(1)] == match.group(2)
    return holds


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

    def test_prba_skips_the_device_steps(self) -> None:
        names = self.names_for("deploy-prba")
        for step in HARDWARE_STEPS:
            self.assertNotIn(step, names)
        self.assertNotIn("Install & configure cloudflared (skipped if vars unset)", names)

    def test_no_site_starts_on_an_empty_database(self) -> None:
        """#918 for PRBA, #1146 for all: a lost database stops the deploy, nothing replaces it."""
        for job, workflow in (("deploy", DEPLOY), ("deploy-pp", RELEASE), ("deploy-prba", DEPLOY)):
            names = self.names_for(job, workflow)
            self.assertLess(names.index("Require the site's database"), names.index("Backup database"))
        self.assertIn("Configure the PRBA tunnel (skipped if vars unset)", self.names_for("deploy-prba"))

    def test_no_deploy_and_no_release_carries_songs(self) -> None:
        """#1146: a site's songs are in its database; only a person imports files (import-data.yml)."""
        for name in ("deploy-site.yml", "deploy.yml", "release.yml", "pipeline.yml"):
            text = code_lines((ROOT / ".github/workflows" / name).read_text(encoding="utf-8"))
            for word in ("data/libraries", "-dev/libraries", "DEPLOY_DIR }}/libraries", "songs-private", "--root", "library_sync"):
                self.assertNotIn(word, text, f"{name}: {word}")

    def test_prba_runs_after_snv(self) -> None:
        needs = load(DEPLOY)["jobs"]["deploy-prba"]["needs"]
        self.assertIn("deploy", needs)

    def test_prba_deploys_even_when_the_snv_deploy_failed(self) -> None:
        """#1030: an offline SNV PC must not keep PRBA on the old version.

        PRBA still waits for SNV (one self-hosted runner, SNV first), but its
        own deploy validates PRBA's schema itself, so only a failed BUILD or a
        cancelled run stops it.
        """
        job = load(DEPLOY)["jobs"]["deploy-prba"]
        self.assertEqual(job["needs"], ["build", "deploy"])
        cond = str(job.get("if", ""))

        def runs(build: str, deploy: str, cancelled: bool = False, switch: str = "true") -> bool:
            return job_if_holds(cond, {"build": build, "deploy": deploy}, cancelled, {"PRBA_DEPLOY": switch})

        self.assertTrue(runs("success", "success"))
        self.assertTrue(runs("success", "failure"), "SNV failed: PRBA still deploys")
        self.assertFalse(runs("failure", "skipped"), "no build, nothing to deploy")
        self.assertFalse(runs("success", "failure", cancelled=True), "a cancelled run stops")
        self.assertFalse(runs("success", "success", switch=""), "#1103: switched off")

    def test_prba_call_has_no_devices(self) -> None:
        inputs = call_inputs("deploy-prba")
        self.assertIs(inputs["hardware"], False)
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
        self.assertIn("sudo -u ${{ env.SERVICE_USER }} env", run_of("Import Bible translations"))

    def test_files_from_the_runner_land_owned_by_the_service_user(self) -> None:
        bibles = run_of("Deploy Bible files")
        self.assertIn("deploy-target:${{ env.DEPLOY_DIR }}/staging.new/bibles/", bibles)
        self.assertIn("sudo install -m 0644 -o ${{ env.SERVICE_USER }} -g ${{ env.SERVICE_USER }}", bibles)

    def test_verify_fails_unless_the_process_runs_as_the_service_user(self) -> None:
        run = run_of("Verify deployment")
        self.assertIn("systemctl show -p User --value", run)
        self.assertIn('"$PID_USER" != "${{ env.SERVICE_USER }}"', run)
        self.assertIn("exit 1", run[run.index("PID_USER"):])


class ProviderCheckJobTest(unittest.TestCase):
    """#852 C7a: the provider check is a job of its own per site, outside every deploy."""

    JOBS = (
        ("check-providers", "deploy", DEPLOY, "DEPLOY_SSH_KEY"),
        ("check-providers-prba", "deploy-prba", DEPLOY, "DEPLOY_SSH_KEY"),
        ("check-providers-pp", "deploy-pp", RELEASE, "DEPLOY_SSH_KEY_PP"),
    )

    def test_it_needs_only_its_sites_deploy_and_nothing_needs_it(self) -> None:
        for check, deploy, workflow, _key in self.JOBS:
            jobs = load(workflow)["jobs"]
            self.assertIn(check, jobs)
            self.assertEqual(jobs[check]["needs"], deploy)
            self.assertNotIn("if", jobs[check])
            for name, spec in jobs.items():
                needs = spec.get("needs", [])
                self.assertNotIn(check, [needs] if isinstance(needs, str) else needs, name)
        deploys = load(DEPLOY)["jobs"]
        self.assertEqual(deploys["deploy-prba"]["needs"], ["build", "deploy"])
        self.assertEqual(deploys["verify-https"]["needs"], "deploy")
        self.assertEqual(load(RELEASE)["jobs"]["verify-https-pp"]["needs"], "deploy-pp")

    def test_it_uses_the_deploys_host_user_port_and_key(self) -> None:
        for check, deploy, workflow, key in self.JOBS:
            spec = load(workflow)["jobs"][check]
            self.assertEqual(spec["uses"], "./.github/workflows/check-listen-providers.yml")
            site = call_inputs(deploy, workflow)
            self.assertEqual(spec["with"], {k: site[k] for k in ("deploy_host", "deploy_user", "http_port")})
            self.assertEqual(spec["secrets"], {"deploy_ssh_key": "${{ secrets." + key + " }}"})

    def test_the_site_deploy_has_no_provider_check(self) -> None:
        self.assertNotIn("check_listen_providers", SITE.read_text(encoding="utf-8"))

    def test_the_shared_workflow_declares_what_its_steps_use(self) -> None:
        shared = load(PROVIDERS)
        call = shared[True]["workflow_call"]
        self.assertEqual(
            call["inputs"],
            {name: {"type": "string", "required": True} for name in ("deploy_host", "deploy_user", "http_port")},
        )
        self.assertEqual(call["secrets"], {"deploy_ssh_key": {"required": True}})
        self.assertEqual(set(shared[True]), {"workflow_call"})
        _checkout, setup, check = shared["jobs"]["check"]["steps"]
        self.assertEqual(setup["env"], {
            "DEPLOY_HOST": "${{ inputs.deploy_host }}",
            "DEPLOY_USER": "${{ inputs.deploy_user }}",
            "DEPLOY_SSH_KEY": "${{ secrets.deploy_ssh_key }}",
        })
        self.assertEqual(check["env"], {"HTTP_PORT": "${{ inputs.http_port }}"})

    def test_the_real_steps_use_only_the_jobs_own_ssh_files(self) -> None:
        """Run both steps with a fake `ssh-keyscan` / `ssh`; the real `ssh -G` reads the config."""
        _checkout, setup, check = load(PROVIDERS)["jobs"]["check"]["steps"]
        key = "-----BEGIN DUMMY KEY-----\nnot-a-real-key\n-----END DUMMY KEY-----"
        real_ssh = shutil.which("ssh")
        self.assertIsNotNone(real_ssh, "the OpenSSH client is needed")
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            bin_dir, home, temp, args = root / "bin", root / "home", root / "runner temp", root / "args"
            for made in (bin_dir, home / ".ssh", temp):
                made.mkdir(parents=True)
            shared = {"config": "Host deploy-target\n    HostName 192.0.2.99\n", "id_deploy": "other", "known_hosts": "old"}
            for name, text in shared.items():
                (home / ".ssh" / name).write_text(text, encoding="utf-8")
            answer = json.dumps({name: {"result": "ok", "model": "m", "error": None} for name in ("soniox", "gemini")})
            tools = {
                "ssh-keyscan": '[ -z "${SCAN_FAILS:-}" ] || exit 1\necho "${!#} ssh-ed25519 AAAA"',
                "sleep": ":",
                "ssh": f"printf '%s\\n' \"$@\" > '{args}'\necho '{answer}'",
            }
            for tool, body in tools.items():
                (bin_dir / tool).write_text(f"#!/bin/bash\n{body}\n", encoding="utf-8")
                (bin_dir / tool).chmod(0o755)

            def run(script: str, **values: str) -> subprocess.CompletedProcess[str]:
                env = {
                    "PATH": f"{bin_dir}:{os.environ['PATH']}", "HOME": str(home), "RUNNER_TEMP": str(temp),
                    "DEPLOY_HOST": "192.0.2.7", "DEPLOY_USER": "site-user", "DEPLOY_SSH_KEY": key, "HTTP_PORT": "8081",
                    **values,
                }
                return subprocess.run(
                    ["bash", "-e", "-c", script], cwd=ROOT, env=env, capture_output=True, text=True, check=False
                )

            ssh_dir = temp / "provider-check-ssh"
            # No key scan: the step fails, and the alias already names this site.
            done = run(setup["run"], SCAN_FAILS="1", DEPLOY_HOST="192.0.2.8")
            self.assertEqual(done.returncode, 1, done.stdout)
            self.assertIn("::error::ssh-keyscan failed", done.stdout)
            self.assertIn("HostName 192.0.2.8\n", (ssh_dir / "config").read_text(encoding="utf-8"))
            # The next site replaces every file of the failed one.
            done = run(setup["run"])
            self.assertEqual(done.returncode, 0, done.stdout + done.stderr)
            self.assertNotIn("not-a-real-key", done.stdout + done.stderr)
            self.assertEqual((ssh_dir / "id").read_text(encoding="utf-8"), key + "\n")
            self.assertEqual((ssh_dir / "known_hosts").read_text(encoding="utf-8"), "192.0.2.7 ssh-ed25519 AAAA\n")
            for made in ssh_dir.iterdir():
                self.assertEqual(made.stat().st_mode & 0o077, 0, made)
            config = str(ssh_dir / "config")
            read = subprocess.run(
                [str(real_ssh), "-G", "-F", config, "provider-check"], capture_output=True, text=True, check=True
            ).stdout.splitlines()
            for line in (
                "hostname 192.0.2.7", "user site-user", f"identityfile {ssh_dir}/id", "identitiesonly yes",
                f"userknownhostsfile {ssh_dir}/known_hosts", "stricthostkeychecking true", "batchmode yes",
            ):
                self.assertIn(line, read)
            # `ssh -G` prints this path the same without quotes, but ssh would split it at the space.
            self.assertIn(f'    UserKnownHostsFile "{ssh_dir}/known_hosts"', (ssh_dir / "config").read_text(encoding="utf-8"))
            done = run(check["run"])
            self.assertEqual(done.returncode, 0, done.stdout + done.stderr)
            self.assertEqual(args.read_text(encoding="utf-8").splitlines()[:3], ["-F", config, "provider-check"])
            self.assertIn("http://localhost:8081/listen/providers/check", args.read_text(encoding="utf-8"))
            for bad in (
                {"DEPLOY_SSH_KEY": ""}, {"DEPLOY_HOST": ""}, {"DEPLOY_HOST": "-oProxyCommand=x"},
                {"DEPLOY_HOST": "a\n    ProxyCommand x"}, {"DEPLOY_USER": ""}, {"DEPLOY_USER": "a b"},
            ):
                done = run(setup["run"], **bad)
                self.assertEqual(done.returncode, 1, bad)
                self.assertIn("::error::", done.stdout)
            left = {f.name: f.read_text(encoding="utf-8") for f in (home / ".ssh").iterdir()}
            self.assertEqual(left, shared, "the runner's shared SSH files are never touched")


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
        # GPU-less: the VA-API encoder is a warning there, never a failed release.
        self.assertIs(inputs["vaapi_required"], False)
        self.assertNotIn("vaapi_required", call_inputs("deploy"))

    def test_the_service_runs_in_the_slice_let_onto_the_dante_leg(self) -> None:
        """#1097: outside `dleg.slice` the leg's filter refuses our Dante audio."""
        unit = (ROOT / "scripts/deploy/presenter.service").read_text(encoding="utf-8")
        self.assertEqual(unit_values(unit, "Slice"), ["dleg.slice"])

    def test_local_https_is_off_unless_the_sites_variable_is_set(self) -> None:
        """#1011: SNV and PP each have their own variable; PRBA and dev have none."""
        declared = load(SITE)[True]["workflow_call"]["inputs"]
        for name in ("tls_name", "tls_port", "tls_bind", "tls_proxy_protocol"):
            self.assertIs(declared[name]["required"], False)
            self.assertEqual(declared[name]["default"], "")
            self.assertNotIn(name, call_inputs("deploy-prba"))
        self.assertEqual(call_inputs("deploy")["tls_name"], "${{ vars.SNV_TLS_NAME }}")
        self.assertEqual(pp_inputs()["tls_name"], "${{ vars.PP_TLS_NAME }}")
        # #1078: behind dcontroller's SNI proxy only once the site's variables are set.
        for name in ("port", "bind", "proxy_protocol"):
            self.assertEqual(call_inputs("deploy")[f"tls_{name}"], f"${{{{ vars.SNV_TLS_{name.upper()} }}}}")
            self.assertEqual(pp_inputs()[f"tls_{name}"], f"${{{{ vars.PP_TLS_{name.upper()} }}}}")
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
            done = run({**name, **secret})
            self.assertEqual(done.returncode, 0, done.stderr)
            self.assertNotIn(token, done.stdout + done.stderr)
            self.assertEqual(env_file.stat().st_mode & 0o777, 0o600)
            self.assertEqual(env_file.read_text(encoding="utf-8").splitlines(), [
                "PRESENTER_TLS_NAME=app.example.org",
                f"PRESENTER_ACME_DNS_TOKEN={token}",
                "# end of tls.env",
            ])
            self.assertEqual([f.name for f in etc.iterdir()], ["tls.env"])
            done = run(name)
            self.assertEqual(done.returncode, 0, "a missing token never fails the deploy")
            self.assertIn("::warning::PRESENTER_ACME_DNS_TOKEN is not set", done.stdout)
            self.assertEqual(env_file.read_text(encoding="utf-8"), "PRESENTER_TLS_NAME=app.example.org\n# end of tls.env\n")
            # #1078: behind dcontroller's SNI proxy.
            proxied = {"TLS_PORT": "4443", "TLS_BIND": "127.0.0.1", "TLS_PROXY_PROTOCOL": "v2"}
            done = run({**name, **proxied})
            self.assertEqual(done.returncode, 0, done.stderr)
            self.assertEqual(env_file.read_text(encoding="utf-8").splitlines(), [
                "PRESENTER_TLS_NAME=app.example.org",
                "PRESENTER_TLS_PORT=4443",
                "PRESENTER_TLS_BIND=127.0.0.1",
                "PRESENTER_TLS_PROXY_PROTOCOL=v2",
                "# end of tls.env",
            ])
            self.assertIn("port=4443 bind=127.0.0.1 proxy=v2", done.stdout)
            self.assertEqual(run(name).returncode, 0)
            for bad in ({**name, "TLS_PORT": "4443\nEVIL=1"}, {**name, "TLS_BIND": "127.0.0.1 x"},
                        {**name, "TLS_PROXY_PROTOCOL": "v1"}, {**name, "TLS_PROXY_PROTOCOL": "v2\nEVIL=1"},
                        {"TLS_NAME": "a.org\nEVIL=1"}, {**name, "ACME_DNS_TOKEN": f"{token}\nEVIL=1"}):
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
                "TLS_PORT": "4443",
                "TLS_BIND": "127.0.0.1",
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
        self.assertIn("Environment=NSTACK_KEEP_OFF=10.77.7.0/24", hardware_part)
        self.assertIn("Environment=PRESENTER_LISTEN_DANTE_IFACE=enp2s0.70", hardware_part)

    def test_each_hardware_site_names_its_dante_device_after_itself(self) -> None:
        """#1017, #1019: SNV and PP meet on one Dante network; every name carries its site (owner 30.11)."""
        self.assertEqual(pp_inputs().get("dante_name"), "presenter-listen-pp")
        self.assertEqual(call_inputs("deploy").get("dante_name"), "presenter-listen-snv")
        self.assertNotIn("dante_name", call_inputs("deploy-prba"), "PRBA has no Dante device")
        self.assertEqual(load(SITE)[True]["workflow_call"]["inputs"]["dante_name"]["default"], "")
        self.assertEqual(step("Deploy systemd service")["env"]["DANTE_NAME"], "${{ inputs.dante_name }}")
        # The device's own state file (its name, its subscriptions) is never touched.
        for text in (SITE, DEPLOY, RELEASE):
            self.assertNotIn("dante-listen.toml", text.read_text(encoding="utf-8"))

    def test_the_dante_dropin_holds_the_interface_and_a_valid_name_only(self) -> None:
        run = run_of("Deploy systemd service")
        start = run.index("# #852: the Dante VLAN interface")
        script = run[start:run.index("printf '[Service]\\nEnvironment=PRESENTER_ANDROID_STAGE_URL")]
        script = script.replace("${{ env.SERVICE_NAME }}", "presenter")
        self.assertNotIn("${{", script)
        iface = "[Service]\nEnvironment=PRESENTER_LISTEN_DANTE_IFACE=enp2s0.70\n"
        with tempfile.TemporaryDirectory() as folder:
            fake = Path(folder, "ssh")
            fake.write_text('#!/bin/sh\nprintf %s "$2" > "$OUT.cmd"\ncat > "$OUT"\n', encoding="utf-8")
            fake.chmod(0o755)
            out = Path(folder, "dropin")

            def write(name: str) -> subprocess.CompletedProcess[str]:
                out.unlink(missing_ok=True)
                env = {"PATH": f"{folder}:{os.environ['PATH']}", "OUT": str(out), "DANTE_NAME": name}
                return subprocess.run(["bash", "-c", "set -euo pipefail\n" + script], env=env,
                                      stdin=subprocess.DEVNULL, capture_output=True, text=True, check=False)

            for name, expected in (
                ("", iface),
                ("presenter-listen-pp", iface + "Environment=PRESENTER_LISTEN_DANTE_NAME=presenter-listen-pp\n"),
                ("a" * 31, iface + f"Environment=PRESENTER_LISTEN_DANTE_NAME={'a' * 31}\n"),
            ):
                done = write(name)
                self.assertEqual(done.returncode, 0, (name, done.stderr))
                self.assertEqual(out.read_text(encoding="utf-8"), expected)
                command = Path(f"{out}.cmd").read_text(encoding="utf-8")
                self.assertIn("/etc/systemd/system/presenter.service.d/dante-listen.conf", command)
                self.assertNotIn("presenter-listen-pp", command, "a value never reaches the remote command")
            for name in ("a" * 32, "a b", "a\nExecStart=/bin/x", "a_b", "á", 'a"b', "%n", "$(id)", "-a", "a-"):
                done = write(name)
                self.assertNotEqual(done.returncode, 0, name)
                self.assertIn("::error::dante_name", done.stdout)
                self.assertFalse(out.exists(), "nothing is written")

    def test_every_hardware_site_names_its_stage_and_sync_urls(self) -> None:
        for inputs in (call_inputs("deploy"), pp_inputs()):
            self.assertTrue(str(inputs["stage_url"]).startswith("${{ vars."), inputs["site"])
            self.assertTrue(str(inputs["sync_peer_url"]).startswith("http://100."), inputs["site"])
        # SNV pulls from PP and PP from SNV — never itself.
        self.assertNotEqual(call_inputs("deploy")["sync_peer_url"], pp_inputs()["sync_peer_url"])
        run = run_of("Deploy systemd service")
        self.assertIn("PRESENTER_ANDROID_STAGE_URL=%s\\n' \"$STAGE_URL\"", run)
        self.assertIn("PRESENTER_SYNC_PEER_URL=%s\\n' \"$SYNC_PEER_URL\"", run)

    def test_a_recorded_service_is_transcribed_and_named_programs_read_it(self) -> None:
        for inputs, strih in ((call_inputs("deploy"), "strih-snv.lan"), (pp_inputs(), "strih-pp.lan")):
            self.assertEqual(inputs["recorder_url"], f"http://{strih}:8780")
        service = step("Deploy systemd service")
        self.assertEqual(service["env"]["TRANSCRIPT_READERS"], "${{ vars.TRANSCRIPT_READERS }}")
        lines = str(service["run"]).splitlines()
        first = next(i for i, line in enumerate(lines) if 'case "$RECORDER_URL"' in line)
        block = "\n".join(lines[first:first + 4]).replace("${{ env.SERVICE_NAME }}", "presenter")
        self.assertIn("transcript.conf", block)
        with tempfile.TemporaryDirectory() as folder:
            out = Path(folder) / "dropin"
            script = f'ssh() {{ cat > "{out}"; }}\n{block}'

            def write(url: str, readers: str) -> subprocess.CompletedProcess:
                out.unlink(missing_ok=True)
                env = {**os.environ, "RECORDER_URL": url, "TRANSCRIPT_READERS": readers}
                return subprocess.run(["bash", "-euo", "pipefail", "-c", script], env=env, capture_output=True, text=True)

            readers = f"clips:{'a1' * 32},notes:{'b2' * 32}"
            for url, who in (("http://strih-snv.lan:8780", readers), ("", "")):
                done = write(url, who)
                self.assertEqual(done.returncode, 0, done.stderr)
                self.assertEqual(
                    out.read_text(encoding="utf-8"),
                    f"[Service]\nEnvironment=PRESENTER_RECORDER_URL={url}\nEnvironment=PRESENTER_TRANSCRIPT_READERS={who}\n",
                )
            for url, who in (("http://a b", ""), ("http://a\nExecStart=x", ""), ("", "clips:a\nb"), ("", "%n:ab"), ("", "clips:$(id)")):
                done = write(url, who)
                self.assertNotEqual(done.returncode, 0, (url, who))
                self.assertIn("::error::", done.stdout)
                self.assertFalse(out.exists(), "nothing is written")

    def test_release_has_no_deploy_steps_of_its_own(self) -> None:
        jobs = load(RELEASE)["jobs"]
        # #1011 / #852 C7a: the 443 and provider checks are jobs of their own that deploy nothing.
        self.assertEqual(set(jobs), {"build-release", "deploy-pp", "verify-https-pp", "check-providers-pp"})
        self.assertNotIn("deploy-target", str(jobs["verify-https-pp"]))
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
        self.assertIn('--rsync-path="sudo rsync" --chown=$SU:$SU', self.steps["Copy the songs to the site"])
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
            for states in (["certificateProblem"], ["taskFailed"], ["taskFailed", "certificateProblem"]):
                done = run("app.example.org", "10.0.0.5", health(states[0], states))
                self.assertEqual(done.returncode, 0, states)
                self.assertIn("::warning::local HTTPS works, but needs a person", done.stdout)
            for states in (["noCertificate"], ["certificateNotValid"], ["anything new"],
                           ["taskFailed", "notListening", "certificateProblem"]):
                done = run("app.example.org", "10.0.0.5", health(states[0], states))
                self.assertEqual(done.returncode, 1, states)
            # A server without the list (older than this check) does not pass.
            old = json.dumps({"https": {"state": "certificateProblem"}})
            self.assertEqual(run("app.example.org", "10.0.0.5", old).returncode, 1)
            done = run("app.example.org", "10.0.0.5")
            self.assertEqual(done.returncode, 1, "no valid certificate (curl exits 60)")
            self.assertIn("does not answer with a valid certificate", done.stdout)
            self.assertEqual(len(calls.read_text(encoding="utf-8").splitlines()), 30)


class NicStandardStepTest(unittest.TestCase):
    """#1045: the rig PCs' NICs follow dstack's NIC standard, never a copy of its values."""

    def step(self) -> dict:
        return next(s for s in site_steps() if s.get("name") == "Apply the dstack NIC standard (rig PC)")

    def test_it_runs_only_on_a_hardware_site(self) -> None:
        self.assertEqual(self.step()["if"], "inputs.hardware")

    def test_it_fetches_the_pinned_files_and_fails_on_the_checkers_verdict(self) -> None:
        run = self.step()["run"]
        self.assertIn("nic_standard.py fetch --pin scripts/deploy/nic_standard_pin.json", run)
        self.assertIn('nic_standard.py" apply --checker', run)
        self.assertIn('UNITS="presenter-nic-standard-early.service presenter-nic-standard.service"', run)
        self.assertIn("systemctl enable $UNITS", run)
        self.assertTrue(run.startswith("set -euo pipefail"))

    def test_no_nic_value_is_written_by_the_workflow_itself(self) -> None:
        # Every value comes from the standard through nic_standard.py: the workflow
        # holds no ethtool write of its own (the #988 copy of the EEE rule).
        text = SITE.read_text(encoding="utf-8")
        for write in ("--set-eee", "ethtool -A", "ethtool -G", "ethtool -C", "ethtool -K"):
            self.assertNotIn(write, text)

    def test_the_old_eee_only_unit_is_gone_and_removed_from_the_pc(self) -> None:
        self.assertFalse((ROOT / "ops/systemd/presenter-eee-off.service").exists())
        self.assertIn("systemctl disable --now presenter-eee-off.service", self.step()["run"])
        self.assertIn("rm -f /etc/systemd/system/presenter-eee-off.service", self.step()["run"])


class AccessTagsTests(unittest.TestCase):
    """#1114: the study's own address has an Access app of its own, so a site passes two tags."""

    def refused(self, tags: str) -> bool:
        guard = next(
            line for line in SITE.read_text(encoding="utf-8").splitlines() if 'case "$ACCESS_AUD"' in line
        )
        done = subprocess.run(["bash", "-c", guard], env={**os.environ, "ACCESS_AUD": tags}, capture_output=True)
        return done.returncode != 0

    def test_a_list_of_hex_tags_passes_and_nothing_else(self) -> None:
        for good in ("ab12", "ab12,cd34"):
            self.assertFalse(self.refused(good), good)
        for bad in ("", ",", "ab12,", ",ab12", "ab,,cd", "ab cd", "ab\ncd", "xyz", "ab;cd"):
            self.assertTrue(self.refused(bad), repr(bad))

    def test_each_hall_passes_its_app_and_the_studys_app(self) -> None:
        for path in (DEPLOY, RELEASE):
            line = next(
                line for line in path.read_text(encoding="utf-8").splitlines()
                if line.strip().startswith("access_aud:")
            )
            tags = line.split(":", 1)[1].strip().split(",")
            self.assertEqual([len(tag) for tag in tags], [64, 64], path.name)
            self.assertFalse(self.refused(",".join(tags)), path.name)

    def test_each_hall_serves_the_study_at_its_own_name(self) -> None:
        for path, host in ((DEPLOY, "bibliasnv.newlevel.media"), (RELEASE, "bibliapp.newlevel.media")):
            self.assertEqual(path.read_text(encoding="utf-8").count(f"      study_host: {host}\n"), 1, path.name)
        run = run_of("Deploy systemd service")
        self.assertIn("Environment=PRESENTER_STUDY_HOST=%s", run)
        guard = next(line for line in run.splitlines() if 'case "$STUDY_HOST"' in line)
        for host, code in (("", 0), ("study.example.org", 0), ("a b", 1), ("a\nb", 1), ("https://a", 1)):
            done = subprocess.run(["bash", "-c", guard], env={**os.environ, "STUDY_HOST": host}, capture_output=True)
            self.assertEqual(done.returncode, code, repr(host))


if __name__ == "__main__":
    unittest.main()
