#!/usr/bin/env python3
"""quality-check.sh must never read its stdin.

An `rg` without a path searches stdin when stdin is a pipe or socket, and waits
forever on one that never closes (an agent's shell, 30.11.2026).

Run: python3 -m unittest discover -s scripts/ci -p 'test_quality_check_stdin.py' -v
"""

from __future__ import annotations

import os
import shutil
import signal
import subprocess
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
REPO_ROOT = os.path.abspath(os.path.join(HERE, "..", ".."))
LIMIT_SECONDS = 90


class QualityCheckStdin(unittest.TestCase):
    def test_a_stdin_that_never_closes_does_not_hang_it(self) -> None:
        self.assertIsNotNone(shutil.which("rg"), "ripgrep is needed: the bug is in its stdin")
        env = {k: v for k, v in os.environ.items() if k != "PRESENTER_ALLOW_LOCAL_CARGO"}
        process = subprocess.Popen(
            ["bash", "scripts/dev/quality-check.sh", "--against", "HEAD"],
            cwd=REPO_ROOT,
            env=env,
            stdin=subprocess.PIPE,  # stays open until the process has ended
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
            start_new_session=True,
        )
        try:
            process.wait(timeout=LIMIT_SECONDS)
        except subprocess.TimeoutExpired:
            self.fail(f"still running after {LIMIT_SECONDS} s: it waits for its stdin")
        finally:
            if process.poll() is None:
                os.killpg(process.pid, signal.SIGKILL)
                process.wait()
            process.stdin.close()


if __name__ == "__main__":
    unittest.main()
