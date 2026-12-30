#!/usr/bin/env python3
"""Self-tests for check_deploy_workflows.py (#795).

Run: python3 -m unittest discover -s scripts/ci -p 'test_check_deploy_workflows.py'
"""

from __future__ import annotations

import copy
import os
import sys
import unittest

import yaml

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

import check_deploy_workflows as cdw  # noqa: E402

SAFE_SETUP = """
      - name: Setup SSH for deployment
        id: ssh_setup
        run: |
          rm -f ~/.ssh/config
          cat > ~/.ssh/config <<EOF
          Host deploy-target
              HostName ${{ env.DEPLOY_HOST }}
          EOF
          ssh-keyscan -T 5 ${{ env.DEPLOY_HOST }} >> ~/.ssh/known_hosts
"""

STALE_SETUP = """
      - name: Setup SSH for deployment
        id: ssh_setup
        run: |
          ssh-keyscan -T 5 ${{ env.DEPLOY_HOST }} >> ~/.ssh/known_hosts
          cat > ~/.ssh/config <<EOF
          Host deploy-target
              HostName ${{ env.DEPLOY_HOST }}
          EOF
"""


def _normalize(steps: str) -> str:
    return "jobs:\n  deploy:\n    runs-on: self-hosted\n    steps:\n" + steps.strip("\n") + "\n"


def _violations(steps: str) -> list[cdw.Violation]:
    return cdw.check_workflow("wf.yml", yaml.safe_load(_normalize(steps)))


class CheckDeployWorkflowsTest(unittest.TestCase):
    def test_safe_setup_and_gated_always_step_passes(self) -> None:
        steps = SAFE_SETUP + """
      - name: Start service
        if: always() && steps.ssh_setup.outcome == 'success'
        run: ssh deploy-target "sudo systemctl start presenter"
"""
        self.assertEqual(_violations(steps), [])

    def test_ungated_always_remote_step_is_flagged(self) -> None:
        steps = SAFE_SETUP + """
      - name: Start service
        if: always()
        run: ssh deploy-target "sudo systemctl start presenter"
"""
        found = _violations(steps)
        self.assertEqual(len(found), 1)
        self.assertEqual(found[0].step, "Start service")
        self.assertIn("steps.ssh_setup.outcome == 'success'", found[0].message)

    def test_failure_and_cancelled_conditions_are_flagged_too(self) -> None:
        for condition in ("failure()", "cancelled()", "${{ always() }}", "!cancelled()"):
            with self.subTest(condition=condition):
                steps = SAFE_SETUP + f"""
      - name: Recover
        if: "{condition}"
        run: scp file deploy-target:/tmp/file
"""
                self.assertEqual(len(_violations(steps)), 1)

    def test_gate_on_a_different_step_id_is_flagged(self) -> None:
        steps = SAFE_SETUP + """
      - name: Start service
        if: always() && steps.other.outcome == 'success'
        run: ssh deploy-target "sudo systemctl start presenter"
"""
        self.assertEqual(len(_violations(steps)), 1)

    def test_default_success_condition_needs_no_gate(self) -> None:
        steps = SAFE_SETUP + """
      - name: Deploy
        run: ssh deploy-target "true"
      - name: Optional
        if: env.X == '1'
        run: ssh deploy-target "true"
"""
        self.assertEqual(_violations(steps), [])

    def test_always_step_not_touching_deploy_target_is_ignored(self) -> None:
        steps = SAFE_SETUP + """
      - name: Cleanup local pid
        if: always()
        run: rm -f /tmp/pid
"""
        self.assertEqual(_violations(steps), [])

    def test_config_written_after_keyscan_is_flagged(self) -> None:
        found = _violations(STALE_SETUP)
        self.assertEqual(len(found), 1)
        self.assertIn("AFTER ssh-keyscan", found[0].message)

    def test_comments_mentioning_keyscan_or_alias_do_not_count(self) -> None:
        commented = SAFE_SETUP.replace(
            "          rm -f ~/.ssh/config\n",
            "          # write the alias before ssh-keyscan runs\n          rm -f ~/.ssh/config\n",
        )
        steps = commented + """
      - name: Local cleanup
        if: always()
        run: |
          # never ssh deploy-target here
          rm -f /tmp/pid
"""
        self.assertEqual(_violations(steps), [])

    def test_multiline_ssh_continuation_counts_as_remote_use(self) -> None:
        steps = SAFE_SETUP + """
      - name: Recover
        if: always()
        run: |
          ssh -o ConnectTimeout=5 \\
            deploy-target "sudo systemctl start presenter"
"""
        self.assertEqual(len(_violations(steps)), 1)

    def test_gate_or_ed_with_status_function_is_flagged(self) -> None:
        steps = SAFE_SETUP + """
      - name: Start service
        if: always() || steps.ssh_setup.outcome == 'success'
        run: ssh deploy-target "sudo systemctl start presenter"
"""
        self.assertEqual(len(_violations(steps)), 1)

    def test_double_quoted_success_gate_is_accepted(self) -> None:
        steps = SAFE_SETUP + """
      - name: Start service
        if: ${{ always() && steps.ssh_setup.outcome == "success" }}
        run: ssh deploy-target "sudo systemctl start presenter"
"""
        self.assertEqual(_violations(steps), [])

    def test_setup_without_id_is_flagged(self) -> None:
        found = _violations(SAFE_SETUP.replace("        id: ssh_setup\n", ""))
        self.assertEqual(len(found), 1)
        self.assertIn("must have an `id`", found[0].message)

    def test_appended_alias_is_flagged(self) -> None:
        found = _violations(SAFE_SETUP.replace("cat > ~/.ssh/config", "cat >> ~/.ssh/config"))
        self.assertEqual(len(found), 1)
        self.assertIn("not appended", found[0].message)

    def test_rsync_destination_counts_as_remote_use(self) -> None:
        steps = SAFE_SETUP + """
      - name: Sync
        if: always()
        run: |
          rsync -az -e "ssh -i ~/.ssh/id_deploy" \\
            data/ \\
            deploy-target:/opt/presenter/
"""
        self.assertEqual(len(_violations(steps)), 1)

    def test_staged_deploy_running_the_old_tools_before_the_swap_is_flagged(self) -> None:
        # #851 D1: deploy.yml ran /opt/presenter/ingest_bibles while the new
        # binary still waited in staging.new/ — the old parser skipped every
        # translation as up-to-date.
        steps = SAFE_SETUP + """
      - name: Import ProPresenter
        run: ssh deploy-target "/opt/presenter/import_propresenter --root /opt/presenter/libraries"
      - name: Import Bible translations
        run: |
          ssh deploy-target << 'REMOTE_SCRIPT'
          PRESENTER_DB_URL=sqlite:///opt/presenter/presenter.db /opt/presenter/ingest_bibles
          REMOTE_SCRIPT
      - name: Swap staged binaries
        run: ssh deploy-target "cd /opt/presenter && mv -f staging.new/presenter-server staging.new/ingest_bibles . && sudo systemctl start presenter"
"""
        found = _violations(steps)
        self.assertEqual(
            [(v.step, "PREVIOUS release" in v.message, "/healthz" in v.message) for v in found],
            [
                ("Import ProPresenter", True, False),
                ("Import Bible translations", True, False),
                ("Import Bible translations", False, True),
            ],
        )

    def test_staged_copy_of_import_propresenter_before_the_swap_passes(self) -> None:
        steps = SAFE_SETUP + """
      - name: Import ProPresenter
        run: ssh deploy-target "${{ env.DEPLOY_DIR }}/staging.new/import_propresenter --root x"
      - name: Swap staged binaries
        run: ssh deploy-target "mv -f staging.new/presenter-server ."
"""
        self.assertEqual(_violations(steps), [])

    def test_staged_ingest_before_the_swap_is_flagged_because_it_migrates(self) -> None:
        steps = SAFE_SETUP + """
      - name: Import Bible translations
        run: ssh deploy-target "/opt/presenter/staging.new/ingest_bibles"
      - name: Swap staged binaries
        run: ssh deploy-target "mv -f staging.new/presenter-server ."
"""
        found = _violations(steps)
        self.assertEqual(len(found), 1)
        self.assertIn("/healthz", found[0].message)

    def test_ingest_right_after_the_swap_without_a_health_wait_is_flagged(self) -> None:
        steps = SAFE_SETUP + """
      - name: Swap staged binaries
        run: ssh deploy-target "mv -f staging.new/presenter-server . && sudo systemctl start presenter"
      - name: Import Bible translations
        run: ssh deploy-target "${{ env.DEPLOY_DIR }}/ingest_bibles"
"""
        self.assertEqual(len(_violations(steps)), 1)

    def test_ingest_after_the_health_wait_passes(self) -> None:
        steps = SAFE_SETUP + """
      - name: Place binaries
        run: |
          cp _artifacts/ingest_bibles target/release/
          chmod +x target/release/ingest_bibles
      - name: Swap staged binaries
        run: ssh deploy-target "mv -f staging.new/presenter-server staging.new/ingest_bibles ."
      - name: Verify deployment
        run: |
          ssh deploy-target << 'REMOTE_SCRIPT'
          for attempt in $(seq 1 30); do curl -sf http://localhost:80/healthz && break; sleep 2; done
          REMOTE_SCRIPT
      - name: Import Bible translations
        run: |
          ssh deploy-target << 'REMOTE_SCRIPT'
          export PRESENTER_DB_URL=sqlite:///opt/presenter/presenter.db
          /opt/presenter/ingest_bibles
          REMOTE_SCRIPT
"""
        self.assertEqual(_violations(steps), [])

    def test_wrapped_ingest_runs_are_seen(self) -> None:
        # Review of a5f2e2a8: only the first word was checked, so a wrapped run
        # before the swap passed both invariants.
        for command in (
            "timeout 600 /opt/presenter/staging.new/ingest_bibles",
            "sudo -u newlevel /opt/presenter/staging.new/ingest_bibles",
            "env A=1 /opt/presenter/staging.new/ingest_bibles",
            "if /opt/presenter/staging.new/ingest_bibles; then echo ok; fi",
            "exec /opt/presenter/staging.new/ingest_bibles",
            "time /opt/presenter/staging.new/ingest_bibles",
            "bash -c '/opt/presenter/staging.new/ingest_bibles'",
            "nice -n 10 /opt/presenter/staging.new/ingest_bibles",
        ):
            with self.subTest(command=command):
                steps = SAFE_SETUP + f"""
      - name: Import Bible translations
        run: |
          ssh deploy-target << 'REMOTE_SCRIPT'
          {command}
          REMOTE_SCRIPT
      - name: Swap staged binaries
        run: ssh deploy-target "mv -f staging.new/presenter-server ."
"""
                found = _violations(steps)
                self.assertEqual([v.step for v in found], ["Import Bible translations"])
                self.assertIn("/healthz", found[0].message)

    def test_more_wrapper_and_ssh_forms_are_seen(self) -> None:
        # Review round 2: an ssh to a host other than the alias dropped the
        # whole command; combined sudo flags, su -c and flock were missed.
        for command in (
            "ssh -i ~/.ssh/id_deploy newlevel@192.0.2.10 /opt/presenter/import_propresenter",
            "sudo -iu newlevel /opt/presenter/import_propresenter",
            "su newlevel -c '/opt/presenter/import_propresenter'",
            "flock /tmp/deploy.lock /opt/presenter/import_propresenter",
            "flock -w 30 /tmp/deploy.lock /opt/presenter/import_propresenter",
            "flock /tmp/deploy.lock -c '/opt/presenter/import_propresenter'",
            "sudo -uroot /opt/presenter/import_propresenter",
            "ssh -oStrictHostKeyChecking=no deploy-target /opt/presenter/import_propresenter",
        ):
            with self.subTest(command=command):
                steps = SAFE_SETUP + f"""
      - name: Import ProPresenter
        run: {command}
      - name: Swap staged binaries
        run: ssh deploy-target "mv -f staging.new/presenter-server ."
"""
                found = _violations(steps)
                self.assertEqual([v.step for v in found], ["Import ProPresenter"])
                self.assertIn("PREVIOUS release", found[0].message)

    def test_the_health_wait_needs_healthz_inside_the_loop(self) -> None:
        swap = SAFE_SETUP + """
      - name: Swap staged binaries
        run: ssh deploy-target "mv -f staging.new/presenter-server . && sudo systemctl start presenter"
"""
        ingest = """
      - name: Import Bible translations
        run: ssh deploy-target "/opt/presenter/ingest_bibles"
"""
        not_a_wait = """
      - name: Peek
        run: |
          echo "waiting for the service"
          curl -sf http://localhost:80/healthz
"""
        self.assertEqual([v.step for v in _violations(swap + not_a_wait + ingest)], ["Import Bible translations"])
        for wait in (
            "for attempt in $(seq 1 30); do curl -sf http://localhost:80/healthz && break; sleep 2; done",
            "until curl -sf http://localhost:80/healthz; do sleep 2; done",
            'ssh deploy-target "until curl -sf http://localhost:80/healthz; do sleep 2; done"',
            "ssh -o ConnectTimeout=5 deploy-target 'for i in 1 2 3; do curl -sf http://localhost:80/healthz && break; done'",
        ):
            with self.subTest(wait=wait):
                steps = swap + f"""
      - name: Verify deployment
        run: |
          {wait}
""" + ingest
                self.assertEqual(_violations(steps), [])

    def test_a_tool_path_held_in_a_variable_is_resolved(self) -> None:
        # Review round 4: deploy.yml already runs the staged server as
        # `NEW_BIN=...` + `"$NEW_BIN"`; the same shape for a tool was invisible.
        for assign, run in (
            ("NEW_INGEST=/opt/presenter/staging.new/ingest_bibles", '"$NEW_INGEST"'),
            ("export TOOL=${{ env.DEPLOY_DIR }}/import_propresenter", "${TOOL} --root x"),
        ):
            with self.subTest(assign=assign):
                steps = SAFE_SETUP + f"""
      - name: Import
        run: |
          ssh deploy-target << 'REMOTE_SCRIPT'
          {assign}
          {run}
          REMOTE_SCRIPT
      - name: Swap staged binaries
        run: ssh deploy-target "mv -f staging.new/presenter-server ."
"""
                self.assertEqual([v.step for v in _violations(steps)], ["Import"])

    def test_relative_tool_runs_resolve_against_the_last_cd(self) -> None:
        old = SAFE_SETUP + """
      - name: Import ProPresenter
        run: ssh deploy-target "cd /opt/presenter && ./import_propresenter --root x"
      - name: Swap staged binaries
        run: ssh deploy-target "mv -f staging.new/presenter-server ."
"""
        found = _violations(old)
        self.assertEqual(len(found), 1)
        self.assertIn("PREVIOUS release", found[0].message)
        staged = old.replace("cd /opt/presenter &&", "cd ${{ env.DEPLOY_DIR }}/staging.new &&")
        self.assertEqual(_violations(staged), [])

    def test_a_single_healthz_request_is_not_the_health_wait(self) -> None:
        steps = SAFE_SETUP + """
      - name: Swap staged binaries
        run: ssh deploy-target "mv -f staging.new/presenter-server . && sudo systemctl start presenter"
      - name: Peek
        run: ssh deploy-target "curl -s http://localhost:80/healthz || true"
      - name: Import Bible translations
        run: ssh deploy-target "/opt/presenter/ingest_bibles"
"""
        self.assertEqual([v.step for v in _violations(steps)], ["Import Bible translations"])

    def test_jobs_without_a_staged_swap_are_not_checked_for_tools(self) -> None:
        # pipeline.yml / release.yml stop the service and copy the new binaries
        # first, so /opt/.../ingest_bibles IS the new binary there.
        steps = SAFE_SETUP + """
      - name: Stop service
        run: ssh deploy-target "sudo systemctl stop presenter"
      - name: Import Bible translations
        run: ssh deploy-target "/opt/presenter-dev/ingest_bibles"
"""
        self.assertEqual(_violations(steps), [])

    def test_a_dev_push_workflow_must_not_restart_companion(self) -> None:
        # 2026-10-14: pipeline.yml (every dev push) stopped and restarted
        # Companion on SNV and PP, ~50 min after the push - here a PP event.
        step = """
      - name: Deploy to companion-pp.lan
        run: |
          ssh companion-pp "sudo systemctl stop companion"
          ssh companion-pp "sudo python3 /tmp/repin-presenter-connection.py --expect-connection"
          python3 ops/companion/repin-presenter-connection.test.py
          ssh companion-pp "sudo systemctl start companion"
"""
        for trigger, expected in (("push:\n    branches: [dev]", 1), ("push:\n    branches: [main]", 0), ("release:\n    types: [published]", 0)):
            with self.subTest(trigger=trigger):
                document = yaml.safe_load(f"on:\n  {trigger}\n" + _normalize(step))
                found = cdw.check_workflow("wf.yml", document)
                self.assertEqual(len(found), expected)
                if expected:
                    self.assertIn("every push to dev", found[0].message)

    def test_the_shared_companion_script_counts_as_a_companion_deploy(self) -> None:
        step = """
      - name: Deploy Companion module
        run: bash scripts/deploy/deploy_companion_module.sh deploy-target SNV
"""
        document = yaml.safe_load("on:\n  push:\n    branches: [dev]\n" + _normalize(step))
        self.assertEqual(len(cdw.check_workflow("wf.yml", document)), 1)

    def test_every_trigger_form_a_dev_push_reaches_is_checked(self) -> None:
        step = """
      - name: Restart
        run: ssh deploy-target "sudo systemctl restart companion"
"""
        cases = (
            ("on: push\n", 1),
            ("on: [push, workflow_dispatch]\n", 1),
            ("on:\n  push:\n", 1),
            ("on:\n  push:\n    branches: ['**']\n", 1),
            ("on:\n  push:\n    branches: ['d*']\n", 1),
            ("on:\n  push:\n    branches-ignore: [main]\n", 1),
            ("on:\n  push:\n    branches-ignore: [dev]\n", 0),
            ("on:\n  push:\n    tags: ['v*']\n    branches: [main]\n", 0),
            ("on:\n  push:\n    tags: ['v*']\n", 0),
            ("on:\n  push:\n    tags: ['v*']\n    branches: [dev]\n", 1),
            ("on:\n  workflow_run:\n    workflows: [Pipeline]\n    types: [completed]\n", 1),
            ("on:\n  workflow_run:\n    workflows: [Pipeline]\n    branches: [main]\n", 0),
            ("on:\n  schedule:\n    - cron: '0 0 * * 0'\n", 0),
            ("on:\n  pull_request:\n", 0),
        )
        for trigger, expected in cases:
            with self.subTest(trigger=trigger):
                self.assertEqual(len(cdw.check_workflow("wf.yml", yaml.safe_load(trigger + _normalize(step)))), expected)

    def test_more_companion_touches_are_seen_on_a_dev_push(self) -> None:
        for command in (
            'ssh deploy-target "sudo systemctl --no-block restart companion"',
            "rsync -az ops/companion/presenter/ deploy-target:/opt/companion-module-dev/presenter/",
            'ssh companion-pp.lan "uptime"',
            'ssh companion-snv "sudo systemctl kill companion"',
        ):
            with self.subTest(command=command):
                step = f"""
      - name: Touch
        run: {command}
"""
                document = yaml.safe_load("on:\n  push:\n    branches: [dev]\n" + _normalize(step))
                self.assertEqual(len(cdw.check_workflow("wf.yml", document)), 1)

    def test_running_the_repin_unit_tests_on_dev_is_not_a_deploy(self) -> None:
        step = """
      - name: Run companion deploy-tool tests (python)
        run: python3 ops/companion/repin-presenter-connection.test.py
"""
        document = yaml.safe_load("on:\n  push:\n    branches: [dev]\n" + _normalize(step))
        self.assertEqual(cdw.check_workflow("wf.yml", document), [])

    def test_repository_workflows_are_clean(self) -> None:
        root = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
        workflows = sorted(
            os.path.join(root, ".github", "workflows", name)
            for name in os.listdir(os.path.join(root, ".github", "workflows"))
            if name.endswith(".yml")
        )
        found: list[cdw.Violation] = []
        for path in workflows:
            with open(path, encoding="utf-8") as handle:
                found.extend(cdw.check_workflow(path, yaml.safe_load(handle)))
        self.assertEqual([v.render() for v in found], [])


class RunnerImagePinTest(unittest.TestCase):
    """#964: `ubuntu-latest` rolled to Ubuntu 26.04 (glibc 2.43); the release
    binary built there could not start on SNV / PP (Ubuntu 24.04, glibc 2.39).
    A GitHub-hosted job names a fixed image, never the moving `-latest` one."""

    def _wf(self, runs_on: str) -> list[cdw.Violation]:
        doc = "jobs:\n  build:\n    runs-on: " + runs_on + "\n    steps:\n      - run: cargo build\n"
        return cdw.check_workflow("wf.yml", yaml.safe_load(doc))

    def test_ubuntu_latest_is_flagged(self) -> None:
        found = self._wf("ubuntu-latest")
        self.assertEqual(len(found), 1)
        self.assertIn("ubuntu-24.04", found[0].render())

    def test_ubuntu_latest_in_a_list_is_flagged(self) -> None:
        self.assertEqual(len(self._wf("[ubuntu-latest]")), 1)

    def test_pinned_image_and_self_hosted_pass(self) -> None:
        self.assertEqual(self._wf("ubuntu-24.04"), [])
        self.assertEqual(self._wf("self-hosted"), [])



LISTEN_STEP = r"""
      - name: Configure listening transcription
        env:
          LISTEN_SONIOX_API_KEY: ${{ secrets.LISTEN_SONIOX_API_KEY_DEV }}
          LISTEN_SONIOX_MODEL: ${{ vars.LISTEN_SONIOX_MODEL }}
          LISTEN_GEMINI_API_KEY: ${{ secrets.LISTEN_GEMINI_API_KEY }}
          LISTEN_GEMINI_MODEL: ${{ vars.LISTEN_GEMINI_MODEL }}
        run: |
          set -euo pipefail
          SECRET_FILE=/etc/presenter/listen.env
          if [ -n "$LISTEN_SONIOX_API_KEY" ] || [ -n "$LISTEN_GEMINI_API_KEY" ]; then
            ssh deploy-target "sudo install -d -m 755 /etc/presenter"
            {
              [ -z "$LISTEN_SONIOX_API_KEY" ] || printf 'PRESENTER_LISTEN_SONIOX_API_KEY=%s\nPRESENTER_LISTEN_SONIOX_MODEL=%s\n' \
                "$LISTEN_SONIOX_API_KEY" "${LISTEN_SONIOX_MODEL:-stt-rt-v6}"
              [ -z "$LISTEN_GEMINI_API_KEY" ] || printf 'PRESENTER_LISTEN_GEMINI_API_KEY=%s\nPRESENTER_LISTEN_GEMINI_MODEL=%s\n' \
                "$LISTEN_GEMINI_API_KEY" "${LISTEN_GEMINI_MODEL:-gemini-4-live-translate}"
            } | ssh deploy-target "sudo sh -c 'umask 077 && cat > $SECRET_FILE'"
            echo "Listening keys written to $SECRET_FILE (0600 root-only): soniox=${LISTEN_SONIOX_API_KEY:+set} model=${LISTEN_SONIOX_MODEL:-stt-rt-v6}, gemini=${LISTEN_GEMINI_API_KEY:+set} model=${LISTEN_GEMINI_MODEL:-gemini-4-live-translate}"
          else
            ssh deploy-target "sudo rm -f $SECRET_FILE 2>/dev/null || true"
            echo "No listening key set — transcription and guest translation have no key; any stale $SECRET_FILE removed"
          fi
          ssh deploy-target "sudo systemctl daemon-reload"
"""

DEVELOPMENT_KEY = "${{ secrets.LISTEN_SONIOX_API_KEY_DEV }}"
SITE_KEY = "${{ secrets[format('LISTEN_SONIOX_API_KEY_{0}', inputs.site)] }}"

START_STEP = """
      - name: Start service
        run: ssh deploy-target "sudo systemctl enable ${{ env.SERVICE_NAME }} && sudo systemctl start ${{ env.SERVICE_NAME }}"
"""

DIFFERS = "differs from the canonical step"


class ListenEnvTest(unittest.TestCase):
    """#852 C3-8: a presenter service deploy has the ONE canonical
    "Configure listening transcription" step before the start (0600 via
    `umask 077` over ssh stdin, removed on an empty secret, the key never
    echoed); the secret appears nowhere else in the job."""

    def _messages(self, steps: str) -> list[str]:
        return [v.message for v in _violations(steps)]

    def _mutated(self, old: str, new: str) -> list[str]:
        steps = LISTEN_STEP.replace(old, new)
        self.assertNotEqual(steps, LISTEN_STEP, "the mutation must change the step")
        return self._messages(SAFE_SETUP + steps + START_STEP)

    def test_the_canonical_step_before_the_start_passes(self) -> None:
        self.assertEqual(_violations(SAFE_SETUP + LISTEN_STEP + START_STEP), [])

    def test_every_etc_dir_form_passes(self) -> None:
        for etc in ("/etc/presenter-prba", "${{ env.ETC_DIR }}"):
            with self.subTest(etc=etc):
                steps = LISTEN_STEP.replace("/etc/presenter", etc)
                self.assertEqual(_violations(SAFE_SETUP + steps + START_STEP), [])

    def test_a_service_deploy_without_the_step_is_flagged(self) -> None:
        found = self._messages(SAFE_SETUP + START_STEP)
        self.assertEqual(len(found), 1)
        self.assertIn("no `Configure listening transcription` step", found[0])

    def test_the_step_after_the_start_is_flagged(self) -> None:
        found = self._messages(SAFE_SETUP + START_STEP + LISTEN_STEP)
        self.assertEqual(len(found), 1)
        self.assertIn("AFTER the service start", found[0])

    def test_every_unsafe_edit_of_the_run_is_flagged(self) -> None:
        edits = {
            "no umask": ("umask 077 && cat >", "cat >"),
            "no rm on an empty secret": ("sudo rm -f $SECRET_FILE", "true"),
            "another file removed": ("sudo rm -f $SECRET_FILE", "sudo rm -f /tmp/other"),
            "key echoed": ("          else\n", '            echo "$LISTEN_SONIOX_API_KEY"\n          else\n'),
            "key teed to the log": ("            } | ssh deploy-target \"sudo sh", "            } | tee /dev/stderr | ssh deploy-target \"sudo sh"),
            "gemini key echoed": ("          fi\n", '            echo "$LISTEN_GEMINI_API_KEY"\n          fi\n'),
            "gemini key without its test": ('[ -z "$LISTEN_GEMINI_API_KEY" ] || printf', 'printf'),
            "key in the remote argv": ("cat > $SECRET_FILE'\"", "cat > $SECRET_FILE' && echo $LISTEN_SONIOX_API_KEY\""),
            "key redirected to stderr": ('"${LISTEN_SONIOX_MODEL:-stt-rt-v6}"\n', '"${LISTEN_SONIOX_MODEL:-stt-rt-v6}" >&2\n'),
            "xtrace": ("set -euo pipefail", "set -euxo pipefail"),
            "tee write without umask": ("umask 077 && cat > $SECRET_FILE", "tee $SECRET_FILE"),
            "a backup name": ("SECRET_FILE=/etc/presenter/listen.env", "SECRET_FILE=/etc/presenter/listen.env.bak"),
            "env dump": ("          fi\n", "          fi\n          printenv\n"),
        }
        for label, (old, new) in edits.items():
            with self.subTest(edit=label):
                found = self._mutated(old, new)
                self.assertEqual(len(found), 1, found)
                self.assertIn(DIFFERS, found[0])

    def test_extra_or_renamed_env_is_flagged(self) -> None:
        for label, (old, new) in {
            "second alias": ("          LISTEN_SONIOX_MODEL:", "          KEY2: ${{ secrets.LISTEN_SONIOX_API_KEY_DEV }}\n          LISTEN_SONIOX_MODEL:"),
            "renamed": ("LISTEN_SONIOX_API_KEY: ${{", "SONIOX_KEY: ${{"),
            "gemini renamed": ("LISTEN_GEMINI_API_KEY: ${{", "GEMINI_KEY: ${{"),
        }.items():
            with self.subTest(edit=label):
                found = self._mutated(old, new)
                self.assertTrue(any("`env` must be exactly" in message for message in found), found)

    def test_each_deploy_takes_the_key_of_its_own_site(self) -> None:
        hall = "${{ secrets.LISTEN_SONIOX_API_KEY_SNV }}"
        common = "${{ secrets.LISTEN_SONIOX_API_KEY }}"
        for workflow, right in (("deploy-site.yml", SITE_KEY), ("pipeline.yml", DEVELOPMENT_KEY)):
            for key in (DEVELOPMENT_KEY, SITE_KEY, hall, common):
                with self.subTest(workflow=workflow, key=key):
                    step = LISTEN_STEP.replace(DEVELOPMENT_KEY, key)
                    document = yaml.safe_load(_normalize(SAFE_SETUP + step + START_STEP))
                    spec = document["jobs"]["deploy"]
                    found = [v.message for v in cdw.check_listen_env(workflow, "deploy", spec, document)]
                    if key == right:
                        self.assertEqual(found, [])
                    else:
                        self.assertEqual(len(found), 1, found)
                        self.assertIn("`env` must be exactly", found[0])

    def test_the_secret_in_another_step_is_flagged(self) -> None:
        other = """
      - name: Leak
        run: ssh deploy-target "echo ${{ secrets.LISTEN_SONIOX_API_KEY }} > /etc/presenter/listen.env"
"""
        found = self._messages(SAFE_SETUP + LISTEN_STEP + other + START_STEP)
        self.assertEqual(len(found), 1)
        self.assertIn("is not the `Configure listening transcription` step", found[0])

    def test_the_secret_in_the_job_env_is_flagged(self) -> None:
        document = yaml.safe_load(_normalize(SAFE_SETUP + LISTEN_STEP + START_STEP))
        document["jobs"]["deploy"]["env"] = {"K": "${{ secrets.LISTEN_SONIOX_API_KEY }}"}
        found = [v.message for v in cdw.check_workflow("wf.yml", document)]
        self.assertEqual(len(found), 1)
        self.assertIn("the job's own keys", found[0])

    def test_a_condition_on_the_step_is_flagged(self) -> None:
        found = self._mutated("      - name: Configure listening transcription\n", "      - name: Configure listening transcription\n        if: vars.X != ''\n")
        self.assertTrue(any("no `if:`" in message for message in found), found)

    def test_every_spelling_of_the_secret_in_another_step_is_flagged(self) -> None:
        for spelling in (
            "${{ secrets.LISTEN_SONIOX_API_KEY }}",
            "${{ secrets.listen_soniox_api_key_snv }}",
            "${{ secrets['LISTEN_SONIOX_API_KEY_PP'] }}",
            "${{ secrets[format('LISTEN_SONIOX_API_KEY_{0}', inputs.site)] }}",
            "${{ secrets.LISTEN_GEMINI_API_KEY }}",
            "${{ secrets['listen_gemini_api_key'] }}",
            "${{ toJSON(secrets) }}",
        ):
            with self.subTest(spelling=spelling):
                other = f"""
      - name: Leak
        run: echo "{spelling}" > /tmp/k
"""
                found = self._messages(SAFE_SETUP + LISTEN_STEP + other + START_STEP)
                self.assertEqual(len(found), 1, found)
                self.assertIn("is not the `Configure listening transcription` step", found[0])

    def test_the_secret_in_workflow_env_or_a_job_container_is_flagged(self) -> None:
        document = yaml.safe_load(_normalize(SAFE_SETUP + LISTEN_STEP + START_STEP))
        document["env"] = {"K": "${{ secrets.LISTEN_SONIOX_API_KEY }}"}
        found = [v.message for v in cdw.check_workflow("wf.yml", document)]
        self.assertEqual(len(found), 1, found)
        self.assertIn("workflow-level keys", found[0])
        document = yaml.safe_load(_normalize(SAFE_SETUP + LISTEN_STEP + START_STEP))
        document["jobs"]["deploy"]["container"] = {"image": "x", "env": {"K": "${{ secrets.LISTEN_SONIOX_API_KEY }}"}}
        found = [v.message for v in cdw.check_workflow("wf.yml", document)]
        self.assertEqual(len(found), 1, found)
        self.assertIn("the job's own keys", found[0])

    def test_a_tracing_shell_around_the_step_is_flagged(self) -> None:
        for where, key, value in (
            ("job", "defaults", {"run": {"shell": "bash -x {0}"}}),
            ("job", "env", {"SHELLOPTS": "xtrace"}),
            ("workflow", "defaults", {"run": {"shell": "bash -x {0}"}}),
            ("workflow", "env", {"BASH_ENV": "/tmp/trace.sh"}),
        ):
            with self.subTest(where=where, key=key):
                document = yaml.safe_load(_normalize(SAFE_SETUP + LISTEN_STEP + START_STEP))
                holder = document["jobs"]["deploy"] if where == "job" else document
                holder[key] = value
                found = [v.message for v in cdw.check_workflow("wf.yml", document)]
                self.assertEqual(len(found), 1, found)
                self.assertIn("traced or replaced shell", found[0])

    def test_a_broken_line_join_is_flagged(self) -> None:
        for label, (old, new) in {
            "space after the backslash": ("MODEL=%s\\n' \\\n                \"$LISTEN_SONIOX", "MODEL=%s\\n' \\ \n                \"$LISTEN_SONIOX"),
            "blank line after the backslash": ("MODEL=%s\\n' \\\n                \"$LISTEN_GEMINI", "MODEL=%s\\n' \\\n\n                \"$LISTEN_GEMINI"),
        }.items():
            with self.subTest(edit=label):
                found = self._mutated(old, new)
                self.assertEqual(len(found), 1, found)
                self.assertIn(DIFFERS, found[0])

    def test_two_etc_dirs_in_one_step_are_flagged(self) -> None:
        found = self._mutated('"sudo install -d -m 755 /etc/presenter"', '"sudo install -d -m 755 /etc/presenter-zz"')
        self.assertEqual(len(found), 1, found)
        self.assertIn("more than one etc dir", found[0])

    def test_continue_on_error_on_the_step_is_flagged(self) -> None:
        found = self._mutated(
            "      - name: Configure listening transcription\n",
            "      - name: Configure listening transcription\n        continue-on-error: true\n",
        )
        self.assertEqual(len(found), 1, found)
        self.assertIn("exactly the keys", found[0])


TLS_STEP = r"""
      - name: Configure local HTTPS
        if: ${{ inputs.hardware }}
        env:
          TLS_NAME: ${{ inputs.tls_name }}
          TLS_PORT: ${{ inputs.tls_port }}
          TLS_BIND: ${{ inputs.tls_bind }}
          TLS_PROXY_PROTOCOL: ${{ inputs.tls_proxy_protocol }}
          ACME_DNS_TOKEN: ${{ secrets.PRESENTER_ACME_DNS_TOKEN }}
        run: |
          set -euo pipefail
          SECRET_FILE=${{ env.ETC_DIR }}/tls.env
          if [ -n "$TLS_NAME" ]; then
            case "$TLS_NAME" in *[!a-z0-9.-]*) echo "::error::tls_name must be a lowercase host name"; exit 1 ;; esac
            case "$TLS_PORT" in *[!0-9]*) echo "::error::tls_port must be a port number"; exit 1 ;; esac
            case "$TLS_BIND" in *[!0-9A-Fa-f.:]*) echo "::error::tls_bind must be an IP address"; exit 1 ;; esac
            case "$TLS_PROXY_PROTOCOL" in ""|v2) ;; *) echo "::error::tls_proxy_protocol must be v2 or empty"; exit 1 ;; esac
            case "$ACME_DNS_TOKEN" in *[!A-Za-z0-9_-]*) echo "::error::PRESENTER_ACME_DNS_TOKEN holds a character no token has"; exit 1 ;; esac
            ssh deploy-target "sudo install -d -m 755 ${{ env.ETC_DIR }}"
            {
              printf 'PRESENTER_TLS_NAME=%s\n' "$TLS_NAME"
              [ -z "$TLS_PORT" ] || printf 'PRESENTER_TLS_PORT=%s\n' "$TLS_PORT"
              [ -z "$TLS_BIND" ] || printf 'PRESENTER_TLS_BIND=%s\n' "$TLS_BIND"
              [ -z "$TLS_PROXY_PROTOCOL" ] || printf 'PRESENTER_TLS_PROXY_PROTOCOL=%s\n' "$TLS_PROXY_PROTOCOL"
              [ -z "$ACME_DNS_TOKEN" ] || printf 'PRESENTER_ACME_DNS_TOKEN=%s\n' "$ACME_DNS_TOKEN"
              echo "# end of tls.env"
            } | ssh deploy-target "sudo sh -c 'umask 077; new=$SECRET_FILE.new; trap \"rm -f \$new\" EXIT; trap \"exit 1\" HUP INT TERM; rm -f \$new; cat > \$new && test \"\$(tail -n 1 \$new)\" = \"# end of tls.env\" && mv -f \$new $SECRET_FILE'"
            [ -n "$ACME_DNS_TOKEN" ] || echo "::warning::PRESENTER_ACME_DNS_TOKEN is not set: local HTTPS gets and renews no certificate"
            echo "Local HTTPS for $TLS_NAME written to $SECRET_FILE (0600 root-only): token=${ACME_DNS_TOKEN:+set} port=${TLS_PORT:-443} bind=${TLS_BIND:-default} proxy=${TLS_PROXY_PROTOCOL:-none}"
          else
            ssh deploy-target "sudo rm -f $SECRET_FILE"
            echo "No local HTTPS on this site; any stale $SECRET_FILE removed"
          fi
          ssh deploy-target "sudo systemctl daemon-reload"
"""


class TlsEnvTest(unittest.TestCase):
    """#1011: the DNS token of the local HTTPS certificate reaches only the one
    canonical step of deploy-site.yml, before the service start."""

    BEFORE = SAFE_SETUP + LISTEN_STEP

    def _messages(self, steps: str, workflow: str = ".github/workflows/deploy-site.yml", change=None) -> list[str]:
        if workflow.endswith("deploy-site.yml"):
            steps = steps.replace(DEVELOPMENT_KEY, SITE_KEY)
        document = yaml.safe_load(_normalize(steps))
        if change:
            change(document)
        return [v.message for v in cdw.check_workflow(workflow, document)]

    def test_the_canonical_step_before_the_start_passes(self) -> None:
        self.assertEqual(self._messages(self.BEFORE + TLS_STEP + START_STEP), [])

    def test_it_belongs_before_the_start_of_the_site_deploy_only(self) -> None:
        late = self._messages(self.BEFORE + START_STEP + TLS_STEP)
        self.assertEqual(len(late), 1, late)
        self.assertIn("AFTER the service start", late[0])
        missing = self._messages(self.BEFORE + START_STEP)
        self.assertEqual(len(missing), 1, missing)
        self.assertIn("has no `Configure local HTTPS` step", missing[0])
        self.assertEqual(self._messages(self.BEFORE + START_STEP, "pipeline.yml"), [])
        other = self._messages(self.BEFORE + TLS_STEP + START_STEP, "pipeline.yml")
        self.assertEqual(len(other), 1, other)
        self.assertIn("belongs only in", other[0])

    def test_every_unsafe_edit_of_the_run_is_flagged(self) -> None:
        edits = {
            "no umask": ("umask 077; new", "new"),
            "an old file keeps its mode": ("rm -f \\$new; cat", "cat"),
            "a cut-off file is used": ("test \\\"\\$(tail -n 1 \\$new)\\\" = \\\"# end of tls.env\\\" && mv", "mv"),
            "no last line": ('              echo "# end of tls.env"\n', ""),
            "not replaced at once": ("cat > \\$new &&", "cat > $SECRET_FILE &&"),
            "left behind on failure": ("trap \\\"rm -f \\$new\\\" EXIT; ", ""),
            "not removed when off": ('"sudo rm -f $SECRET_FILE"', '"true"'),
            "token echoed": ("token=${ACME_DNS_TOKEN:+set}", "token=$ACME_DNS_TOKEN"),
            "token teed to the log": ("} | ssh deploy-target", "} | tee /dev/stderr | ssh deploy-target"),
            "token in the remote argv": ("cat > \\$new &&", "echo $ACME_DNS_TOKEN > \\$new &&"),
            "token not checked": ('case "$ACME_DNS_TOKEN" in', 'case "x" in'),
            "name not checked": ('case "$TLS_NAME" in', 'case "x" in'),
            "port not checked": ('case "$TLS_PORT" in', 'case "x" in'),
            "bind not checked": ('case "$TLS_BIND" in', 'case "x" in'),
            "proxy not checked": ('case "$TLS_PROXY_PROTOCOL" in', 'case "x" in'),
            "a missing token fails": ('|| echo "::warning::', '|| exit 1; echo "::warning::'),
            "xtrace": ("set -euo pipefail", "set -euxo pipefail"),
        }
        for label, (old, new) in edits.items():
            with self.subTest(edit=label):
                step = TLS_STEP.replace(old, new, 1)
                self.assertNotEqual(step, TLS_STEP, "the edit must change the step")
                found = self._messages(self.BEFORE + step + START_STEP)
                self.assertEqual(len(found), 1, found)
                self.assertIn("differs from the canonical step", found[0])

    def test_other_keys_or_env_are_flagged(self) -> None:
        for old, new, expected in (
            ("        if: ${{ inputs.hardware }}\n", "", "must have exactly the keys"),
            ("inputs.hardware", "always()", "must have exactly the keys"),
            ("        run: |", "        shell: bash -x {0}\n        run: |", "must have exactly the keys"),
            ("          TLS_NAME:", "          K: ${{ secrets.PRESENTER_ACME_DNS_TOKEN }}\n          TLS_NAME:", "`env` must be exactly"),
            ("${{ inputs.tls_name }}", "${{ vars.SNV_TLS_NAME }}", "`env` must be exactly"),
        ):
            with self.subTest(new=new):
                step = TLS_STEP.replace(old, new, 1)
                self.assertNotEqual(step, TLS_STEP)
                found = self._messages(self.BEFORE + step + START_STEP)
                self.assertTrue(any(expected in message for message in found), found)

    def test_the_token_anywhere_else_is_flagged(self) -> None:
        for spelling in (
            "${{ secrets.PRESENTER_ACME_DNS_TOKEN }}",
            "${{ secrets.presenter_acme_dns_token }}",
            "${{ secrets['PRESENTER_ACME_DNS_TOKEN'] }}",
        ):
            leak = f"""
      - name: Leak
        run: echo "{spelling}" > /tmp/k
"""
            set_job = lambda document: document["jobs"]["deploy"].update(env={"K": spelling})
            set_workflow = lambda document: document.update(env={"K": spelling})
            steps = self.BEFORE + TLS_STEP
            for expected, text, change in (
                ("belongs only in", steps + leak + START_STEP, None),
                ("the job's own keys", steps + START_STEP, set_job),
                ("workflow-level keys", steps + START_STEP, set_workflow),
            ):
                with self.subTest(spelling=spelling, expected=expected):
                    found = self._messages(text, change=change)
                    self.assertEqual(len(found), 1, found)
                    self.assertIn(expected, found[0])

    def test_a_tracing_shell_is_flagged(self) -> None:
        trace = lambda document: document["jobs"]["deploy"].update(env={"SHELLOPTS": "xtrace"})
        found = self._messages(self.BEFORE + TLS_STEP + START_STEP, change=trace)
        self.assertTrue(any("(#1011)" in message and "traced" in message for message in found), found)


# pipeline.yml's step, word for word (the checker allows exactly the real ones).
TUNNEL_STEP = """
      - name: Install & configure cloudflared (skipped if vars unset)
        if: ${{ vars.CLOUDFLARED_TUNNEL_ID_DEV != '' && vars.CLOUDFLARED_HOSTNAME_DEV != '' }}
        env:
          TUNNEL_TOKEN: ${{ secrets.CLOUDFLARED_CREDS_DEV }}
        run: |
          set -euo pipefail
          if [ -z "$TUNNEL_TOKEN" ]; then
            echo "::error::CLOUDFLARED_CREDS_DEV secret is empty. Register the tunnel token in repo settings."
            exit 1
          fi
          {
            printf 'CLOUDFLARED_TOKEN=%q\\n' "$TUNNEL_TOKEN"
            cat scripts/deploy/ensure_cloudflared.sh
          } | ssh deploy-target "sudo bash -s -- service"
"""


class TunnelRestartTest(unittest.TestCase):
    """Invariant 8 (#1009): a deploy never restarts a tunnel by itself."""

    def test_the_ensure_script_step_passes(self) -> None:
        self.assertEqual(_violations(TUNNEL_STEP), [])

    def test_an_unconditional_reinstall_or_restart_is_flagged(self) -> None:
        for command in (
            "sudo cloudflared service uninstall 2>/dev/null || true",
            "sudo /usr/bin/cloudflared service install ${TOKEN}",
            "sudo cloudflared \\\n              service uninstall",
            "sudo systemctl restart cloudflared",
            "sudo systemctl --no-block restart cloudflared-prba.service",
            "sudo systemctl stop presenter cloudflared",
            "sudo systemctl disable --now cloudflared",
            "sudo service cloudflared restart",
            "sudo pkill cloudflared",
        ):
            with self.subTest(command=command):
                step = f"""
      - name: Tunnel
        run: |
          ssh deploy-target "set -euo pipefail
              {command}"
"""
                found = [v.message for v in _violations(step)]
                self.assertEqual(len(found), 1, found)
                self.assertIn("ensure_cloudflared.sh", found[0])

    def test_reading_the_tunnel_state_is_allowed(self) -> None:
        step = """
      - name: Tunnel state
        run: ssh deploy-target "systemctl is-active cloudflared && systemctl enable presenter"
"""
        self.assertEqual(_violations(step), [])

    def test_any_edit_of_the_tunnel_step_is_flagged(self) -> None:
        pipe = 'ssh deploy-target "sudo bash -s -- service"'
        for label, (old, new) in {
            "in the ssh argv": (pipe, 'ssh deploy-target "sudo bash -s -- service ${TUNNEL_TOKEN}"'),
            "echoed": ("exit 1", 'exit 1; fi; if true; then echo "$TUNNEL_TOKEN"'),
            "traced": ("set -euo pipefail", "set -euxo pipefail"),
            "kept in a file": ("| ssh deploy-target", "| tee /tmp/t | ssh deploy-target"),
            "without the script": ("ensure_cloudflared.sh", "other.sh"),
            "printenv first": ("          {\n", "          printenv\n          {\n"),
            "printenv by name": ("          {\n", "          printenv TUNNEL_TOKEN | rev\n          {\n"),
            "env first": ("          {\n", "          env\n          {\n"),
            "declare first": ("          {\n", "          declare -p\n          {\n"),
            "/proc first": ("          {\n", "          cat /proc/self/environ\n          {\n"),
            "after the pipe": (pipe, pipe + "\n          set"),
            "a tracing shell": ("        run: |", "        shell: bash -x {0}\n        run: |"),
            "a second secret": ("        run: |", "          MORE: ${{ secrets.OTHER }}\n        run: |"),
            "under another name": ("TUNNEL_TOKEN: $", "T: $"),
            "another site's secret": ("secrets.CLOUDFLARED_CREDS_DEV", "secrets.CLOUDFLARED_CREDS_PROD"),
            "allowed to fail": ("        env:", "        continue-on-error: true\n        env:"),
            "in another folder": ("        env:", "        working-directory: /tmp\n        env:"),
        }.items():
            with self.subTest(label):
                self.assertIn(old, TUNNEL_STEP)
                found = [v.message for v in _violations(TUNNEL_STEP.replace(old, new, 1))]
                self.assertEqual(len(found), 1, found)
                self.assertIn("CLOUDFLARED_CREDS", found[0])

    def test_the_secret_reaches_no_other_step_job_or_workflow_key(self) -> None:
        for spelling in (
            "${{ secrets.CLOUDFLARED_CREDS_PROD }}",
            "${{ secrets['CLOUDFLARED_CREDS_PP'] }}",
            "${{ Secrets.cloudflared_creds_prba }}",
            "${{ toJSON(secrets) }}",
        ):
            holders = {
                "workflow env": lambda d, v: d.update(env={"T": v}),
                "job env": lambda d, v: d["jobs"]["deploy"].update(env={"T": v}),
                "job container": lambda d, v: d["jobs"]["deploy"].update(
                    container={"image": "x", "env": {"T": v}}
                ),
                "another step": lambda d, v: d["jobs"]["deploy"]["steps"].append(
                    {"name": "x", "run": "true", "with": {"token": v}}
                ),
                "a script": lambda d, v: d["jobs"]["deploy"]["steps"].append(
                    {"name": "x", "run": f"echo {v} | wc -c"}
                ),
            }
            for label, put in holders.items():
                with self.subTest(holder=label, spelling=spelling):
                    document = yaml.safe_load(_normalize(TUNNEL_STEP))
                    put(document, spelling)
                    found = [v.message for v in cdw.check_workflow("wf.yml", document)]
                    # `toJSON(secrets)` is invariant 7's: it forbids it everywhere.
                    wanted = "_API_KEY" if "toJSON" in spelling else "CLOUDFLARED_CREDS"
                    self.assertTrue(any(wanted in m for m in found), found)

    def test_a_tracing_shell_around_the_tunnel_step_is_flagged(self) -> None:
        for where, key, value in (
            ("job", "defaults", {"run": {"shell": "bash -x {0}"}}),
            ("job", "env", {"SHELLOPTS": "xtrace"}),
            ("workflow", "defaults", {"run": {"shell": "bash -x {0}"}}),
            ("workflow", "env", {"BASH_ENV": "/tmp/trace.sh"}),
        ):
            with self.subTest(where=where, key=key):
                document = yaml.safe_load(_normalize(TUNNEL_STEP))
                holder = document["jobs"]["deploy"] if where == "job" else document
                holder[key] = value
                found = [v.message for v in cdw.check_workflow("wf.yml", document)]
                self.assertEqual(len(found), 1, found)
                self.assertIn("traced or replaced shell", found[0])

    def test_every_real_tunnel_step_uses_the_script(self) -> None:
        root = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", ".github", "workflows")
        carriers = []
        for name in ("deploy-site.yml", "pipeline.yml"):
            with open(os.path.join(root, name), encoding="utf-8") as handle:
                document = yaml.safe_load(handle)
            for job in document["jobs"].values():
                for step in job.get("steps") or []:
                    if "CLOUDFLARED_CREDS" in str(step.get("env", "")):
                        carriers.append(step["name"])
                        self.assertIn("scripts/deploy/ensure_cloudflared.sh", step["run"])
        self.assertEqual(len(carriers), 3, carriers)


WORKFLOWS = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", ".github", "workflows")


def _real(name: str) -> dict:
    with open(os.path.join(WORKFLOWS, name), encoding="utf-8") as handle:
        return yaml.safe_load(handle)


class ProviderCheckTest(unittest.TestCase):
    """#852 C7a: the provider check is a job of its own per site, and nothing needs it."""

    def flagged(self, name: str, document: dict) -> str:
        return "\n".join(v.render() for v in cdw.check_workflow(f".github/workflows/{name}", document))

    def test_the_real_calls_and_the_shared_workflow_pass(self) -> None:
        for name in ("deploy.yml", "release.yml", cdw.PROVIDER_WORKFLOW):
            self.assertEqual(self.flagged(name, _real(name)), "", name)

    def test_a_check_inside_a_deploy_job_is_flagged(self) -> None:
        document = _real("deploy-site.yml")
        document["jobs"]["deploy"]["steps"].append(
            {"name": "Check", "run": "python3 scripts/deploy/check_listen_providers.py deploy-target 80"}
        )
        self.assertIn(f"outside {cdw.PROVIDER_WORKFLOW}", self.flagged("deploy-site.yml", document))

    def test_every_other_way_to_run_the_check_is_flagged(self) -> None:
        for run in (
            "cd scripts/deploy && python3 -m check_listen_providers config host 80",
            'ssh deploy-target "curl -X POST http://localhost:80/listen/providers/check"',
        ):
            with self.subTest(run=run):
                document = _real("deploy-site.yml")
                document["jobs"]["deploy"]["steps"].append({"name": "Check", "run": run})
                self.assertIn(f"outside {cdw.PROVIDER_WORKFLOW}", self.flagged("deploy-site.yml", document))

    def test_its_unit_tests_may_run_anywhere(self) -> None:
        for run in (
            "python3 -m unittest discover -s scripts/deploy -p 'test_check_listen_providers.py' -v",
            "cd scripts/deploy && python3 -m unittest test_check_listen_providers",
        ):
            self.assertEqual(self.flagged("pipeline.yml", {"jobs": {"quality": {"steps": [{"run": run}]}}}), "")

    def test_every_spelling_of_a_call_is_seen(self) -> None:
        """GitHub also accepts `$/…` and `owner/repo/…@ref`: one spelling, so nothing slips by."""
        for prefix, ref in (("$/", ""), ("zbynekdrlik/presenter/", "@main")):
            for old in ("deploy-site.yml", cdw.PROVIDER_WORKFLOW):
                with self.subTest(prefix=prefix, old=old):
                    document = _real("deploy.yml")
                    for spec in document["jobs"].values():
                        if str(spec.get("uses", "")).endswith(old):
                            spec["uses"] = f"{prefix}.github/workflows/{old}{ref}"
                    self.assertIn("must be written", self.flagged("deploy.yml", document))
                    document["jobs"]["deploy-prba"]["needs"] = ["build", "deploy", "check-providers"]
                    self.assertIn("a failed provider check would skip it", self.flagged("deploy.yml", document))
            document = _real("deploy.yml")
            document["jobs"]["deploy-new"] = {**document["jobs"]["deploy"], "uses": f"{prefix}.github/workflows/deploy-site.yml{ref}"}
            self.assertIn("[deploy-new] job: has 0 provider checks", self.flagged("deploy.yml", document))

    def test_every_wrong_relation_is_flagged(self) -> None:
        def change(job: str, **keys: object):
            return lambda jobs: jobs[job].update(keys)

        other_site = {"deploy_host": "100.104.8.125", "deploy_user": "presenter-prba", "http_port": "8081"}
        cases = {
            "a failed provider check would skip it": [
                change("deploy-prba", needs=["build", "deploy", "check-providers"]),
                change("verify-https", needs="check-providers"),
                change("check-providers-prba", needs=["deploy-prba", "check-providers"]),
            ],
            "must need exactly one job": [
                change("check-providers", needs=["deploy", "deploy-prba"]),
                change("check-providers", needs="build"),
                change("check-providers", needs=[]),
                lambda jobs: jobs["check-providers"].pop("needs"),
            ],
            "must have exactly one": [
                lambda jobs: jobs.pop("check-providers-prba"),
                lambda jobs: jobs.update(again=copy.deepcopy(jobs["check-providers"])),
                change("check-providers-prba", needs="deploy"),
            ],
            "only name, needs, uses, with and secrets": [
                change("check-providers", **{"if": "${{ always() }}"}),
                change("check-providers", **{"continue-on-error": True}),
                change("check-providers", concurrency="deploy"),
            ],
            "with the values of the job": [
                change("check-providers", **{"with": other_site}),
                lambda jobs: jobs["check-providers"]["with"].update(http_port="8080"),
                lambda jobs: jobs["check-providers"]["with"].update(site="SNV"),
                lambda jobs: jobs["deploy"]["with"].update(deploy_host="192.0.2.1"),
            ],
            "the site's own secrets.DEPLOY_SSH_KEY": [
                change("check-providers", secrets="inherit"),
                change("check-providers", secrets={"deploy_ssh_key": "${{ secrets.DEPLOY_SSH_KEY_PP }}"}),
            ],
        }
        for message, edits in cases.items():
            for number, edit in enumerate(edits):
                with self.subTest(message=message, number=number):
                    document = _real("deploy.yml")
                    edit(document["jobs"])
                    self.assertIn(message, self.flagged("deploy.yml", document))

    def test_pp_uses_its_own_key(self) -> None:
        document = _real("release.yml")
        document["jobs"]["check-providers-pp"]["secrets"] = {"deploy_ssh_key": "${{ secrets.DEPLOY_SSH_KEY }}"}
        self.assertIn("the site's own secrets.DEPLOY_SSH_KEY_PP", self.flagged("release.yml", document))

    def test_every_unsafe_edit_of_the_shared_workflow_is_flagged(self) -> None:
        def run(index: int, old: str, new: str):
            def edit(document: dict) -> None:
                step = document["jobs"]["check"]["steps"][index]
                self.assertIn(old, step["run"])
                step["run"] = step["run"].replace(old, new)

            return edit

        def move_the_alias(document: dict) -> None:
            step = document["jobs"]["check"]["steps"][1]
            step["run"] = 'ssh-keyscan "$DEPLOY_HOST"\n' + step["run"]

        def job(**keys: object):
            return lambda document: document["jobs"]["check"].update(keys)

        def step(index: int, **keys: object):
            return lambda document: document["jobs"]["check"]["steps"][index].update(keys)

        def env(index: int, **values: str):
            return lambda document: document["jobs"]["check"]["steps"][index]["env"].update(values)

        def added(line: str):
            return run(1, "umask 077", f"umask 077\n{line}")

        cases = {
            "not exactly the approved ones": [
                move_the_alias,
                added("rm -f ~/.ssh/config"),
                added('cat "$SSH_DIR/config" >> "$HOME/.ssh/config"'),
                added("ssh deploy-target true"),
                added("/usr/bin/ssh other true"),
                added("set -x"),
                added('echo "$DEPLOY_SSH_KEY"'),
                added('SSH_DIR="/tmp/shared"'),
                run(1, "umask 077", ""),
                run(1, "$RUNNER_TEMP/", "/tmp/"),
                run(1, "Host provider-check", "Host *"),
                run(1, "HostName $DEPLOY_HOST", "HostName 192.0.2.1"),
                run(1, "StrictHostKeyChecking yes", "StrictHostKeyChecking no"),
                run(1, 'UserKnownHostsFile "$SSH_DIR/known_hosts"', ""),
                run(1, 'cat > "$SSH_DIR/config"', 'cat >> "$SSH_DIR/config"'),
                run(1, "Cannot verify host.\"\nexit 1", "Cannot verify host.\"\nexit 0"),
                run(2, "provider-check-ssh/config", "other/config"),
                env(1, DEPLOY_HOST="192.0.2.1"),
                env(1, SHELLOPTS="xtrace"),
                env(2, HTTP_PORT="80"),
                step(0, **{"with": {"ref": "main"}}),
                step(1, id="other"),
                step(1, **{"continue-on-error": True}),
                step(2, **{"if": "always()"}),
                step(2, **{"continue-on-error": True}),
                lambda document: document["jobs"]["check"]["steps"].append({"run": "true"}),
                lambda document: document["jobs"]["check"]["steps"].pop(),
            ],
            "must run on self-hosted": [job(**{"runs-on": "ubuntu-24.04"}), job(permissions={"contents": "write"})],
            "the workflow's only job": [job(**{"if": "always()"}), lambda document: document["jobs"].update(more={"steps": []})],
            "only name, on and jobs": [
                lambda document: document.update(env={"SHELLOPTS": "xtrace"}),
                lambda document: document.update(concurrency={"group": "deploy", "cancel-in-progress": True}),
            ],
        }
        for message, edits in cases.items():
            for number, edit in enumerate(edits):
                with self.subTest(message=message, number=number):
                    document = _real(cdw.PROVIDER_WORKFLOW)
                    edit(document)
                    self.assertIn(message, self.flagged(cdw.PROVIDER_WORKFLOW, document))


if __name__ == "__main__":
    unittest.main()
