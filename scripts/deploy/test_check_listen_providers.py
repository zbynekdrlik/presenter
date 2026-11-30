"""Tests for check_listen_providers.py (#852 C7a): the real script with a fake `ssh`.

Run: python3 -m unittest discover -s scripts/deploy -p 'test_check_listen_providers.py' -v
"""

from __future__ import annotations

import json
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).resolve().parent / "check_listen_providers.py"
OK = {"result": "ok", "model": "m-1", "error": None}


class CheckListenProvidersTest(unittest.TestCase):
    def setUp(self) -> None:
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.dir = Path(self.tmp.name)
        ssh = self.dir / "ssh"
        ssh.write_text(
            "#!/usr/bin/env bash\nset -euo pipefail\n"
            'printf "%s\\n" "$@" > "$FAKE_DIR/args"\n'
            'cat "$FAKE_DIR/stderr" >&2\ncat "$FAKE_DIR/stdout"\nexit "$FAKE_EXIT"\n',
            encoding="utf-8",
        )
        ssh.chmod(0o755)

    def run_script(
        self, stdout: str | bytes, code: int = 0, stderr: str = "", args: tuple[str, ...] = ("/own/config", "provider-check", "8081")
    ) -> subprocess.CompletedProcess[str]:
        data = stdout if isinstance(stdout, bytes) else stdout.encode()
        (self.dir / "stdout").write_bytes(data)
        (self.dir / "stderr").write_text(stderr, encoding="utf-8")
        env = {
            **os.environ,
            "PATH": f"{self.dir}:{os.environ['PATH']}",
            "FAKE_DIR": str(self.dir),
            "FAKE_EXIT": str(code),
        }
        return subprocess.run(
            [sys.executable, str(SCRIPT), *args], env=env, capture_output=True, text=True, check=False
        )

    def report(self, soniox: dict | None = None, gemini: dict | None = None) -> str:
        return json.dumps({"soniox": soniox or OK, "gemini": gemini or OK})

    def test_ok_asks_the_host_itself_and_never_claims_a_balance(self) -> None:
        result = self.run_script(self.report())
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertNotIn("::", result.stdout)
        self.assertEqual(result.stdout.count("does not prove a balance"), 2)
        *ssh_args, command = (self.dir / "args").read_text(encoding="utf-8").splitlines()
        self.assertEqual(ssh_args, ["-F", "/own/config", "provider-check"])
        self.assertIn("-X POST http://localhost:8081/listen/providers/check", command)
        self.assertIn("--fail", command)
        self.assertIn("--max-time 30", command)

    def test_not_configured_is_a_notice(self) -> None:
        none = {"result": "notConfigured", "model": "m-2", "error": "no API key"}
        result = self.run_script(self.report(gemini=none))
        self.assertEqual(result.returncode, 0)
        self.assertIn("::notice::Listening provider gemini (model m-2): no key", result.stdout)
        self.assertNotIn("::error::", result.stdout)

    def test_unreachable_is_a_visible_error_that_does_not_fail(self) -> None:
        down = {"result": "unreachable", "model": "m-2", "error": "no answer within 10 s"}
        result = self.run_script(self.report(soniox=down, gemini=down))
        self.assertEqual(result.returncode, 0)
        self.assertEqual(result.stdout.count("::error::"), 2)
        self.assertIn("no answer within 10 s", result.stdout)

    def test_rejected_fails_and_still_shows_the_other_provider(self) -> None:
        refused = {"result": "rejected", "model": "m-2", "error": '401 unauthenticated "bad"'}
        down = {"result": "unreachable", "model": "m-3", "error": "refused"}
        for report in (self.report(refused, down), self.report(down, refused)):
            result = self.run_script(report)
            self.assertEqual(result.returncode, 1)
            self.assertIn('REJECTED, a person must fix it (the new version runs, nothing is rolled back): 401', result.stdout)
            self.assertIn("unreachable", result.stdout)

    def test_no_answer_fails_and_names_the_reason(self) -> None:
        result = self.run_script("", code=22, stderr="curl: (22) The requested URL returned error: 404\n")
        self.assertEqual(result.returncode, 1)
        self.assertIn("::error::The listening providers could not be checked: no answer (exit 22)", result.stdout)
        self.assertIn("error: 404", result.stdout)

    def test_a_failed_request_fails_even_with_a_good_looking_answer(self) -> None:
        self.assertEqual(self.run_script(self.report(), code=255).returncode, 1)

    def test_unreadable_answers_fail(self) -> None:
        unknown = {"result": "fine", "model": "m", "error": None}
        for answer in (
            "",
            " \n",
            "<html>",
            '{"soniox":',
            "[]",
            "null",
            "{}",
            "[" * 200_000,
            b"\xff\xfe",
            json.dumps({"soniox": OK}),
            json.dumps({"soniox": OK, "gemini": "ok"}),
            json.dumps({"soniox": OK, "gemini": {"result": "ok"}}),
            json.dumps({"soniox": OK, "gemini": {"result": ["ok"], "model": "m", "error": None}}),
            json.dumps({"soniox": OK, "gemini": {"result": "ok", "model": "m", "error": 5}}),
            json.dumps({"soniox": OK, "gemini": unknown}),
            json.dumps({"soniox": OK, "gemini": OK, "third": unknown}),
        ):
            with self.subTest(answer=answer[:60]):
                result = self.run_script(answer)
                self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
                self.assertIn("::error::The listening providers could not be checked", result.stdout)
                self.assertNotIn("Traceback", result.stderr)

    def test_text_from_outside_never_starts_a_workflow_command(self) -> None:
        text = "bad\r\n::error::forged\n100%0A::notice::x ::warning::y"
        refused = {"result": "rejected", "model": "m\n::error::model", "error": text}
        for result in (
            self.run_script(self.report(refused, {**OK, "model": "m\n::error::model"})),
            self.run_script(f"x\n{text}"),
            self.run_script("", code=1, stderr=text),
        ):
            commands = [line for line in result.stdout.splitlines() if line.startswith("::")]
            self.assertEqual(len(commands), 1, result.stdout)
            self.assertNotIn("%0A", result.stdout)

    def test_text_from_outside_never_holds_the_old_command_form(self) -> None:
        """The runner also reads `##[command]` in the middle of a line."""
        text = "bad ##[error]forged ####[warning]x"
        refused = {"result": "rejected", "model": text, "error": text}
        for result in (
            self.run_script(self.report(refused, {**OK, "model": text})),
            self.run_script(text),
            self.run_script("", code=1, stderr=text),
        ):
            self.assertIn("forged", result.stdout)
            self.assertNotIn("##[", result.stdout)

    def test_wrong_arguments_are_refused(self) -> None:
        for args in (
            (),
            ("provider-check", "80"),
            ("", "provider-check", "80"),
            ("/own/config", "provider-check", "80; id"),
            ("/own/config", "-oProxyCommand=id", "80"),
        ):
            with self.subTest(args=args):
                self.assertEqual(self.run_script(self.report(), args=args).returncode, 2)
                self.assertFalse((self.dir / "args").exists())


if __name__ == "__main__":
    unittest.main()
