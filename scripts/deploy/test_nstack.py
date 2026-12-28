"""Tests for nstack.sh (#1142): a computer gets exactly the pinned NDI library, or keeps the one it has.

`gh` and `ssh` are the only boundaries replaced: `gh` hands out a file, `ssh` runs the command here, in a
folder of the test in place of /usr/lib. No test needs root, the network or the private repository.

Run: python3 -m unittest discover -s scripts/deploy -p 'test_nstack.py' -v
"""

from __future__ import annotations

import ctypes
import hashlib
import json
import os
import re
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent


def a_real_library() -> bytes:
    ctypes.CDLL("libm.so.6")
    maps = Path("/proc/self/maps").read_text().splitlines()
    return Path(next(line.split()[-1] for line in maps if "/libm.so" in line)).read_bytes()


# A library this computer can load, and two files it cannot.
PINNED = a_real_library()
OLD, FOREIGN = b"the library of before\n" * 5000, b"a build for another system\n" * 5000

GH = r"""#!/usr/bin/env bash
echo "gh $*" >> "$MODEL/calls"
[ -f "$MODEL/release" ] || { echo "HTTP 403: Resource not accessible by integration" >&2; exit 1; }
while [ $# -gt 0 ]; do [ "$1" = --dir ] && cp "$MODEL/release" "$2/libnstack.so"; shift; done
"""
# The far end of the connection: the folder of the test stands for /usr/lib. With `cut` the line breaks
# in the middle of the file.
SSH = r"""#!/usr/bin/env bash
host=$1; shift
echo "ssh $host" >> "$MODEL/calls"
[ -f "$MODEL/away" ] && exit 255
if [ -f "$MODEL/cut" ] && [ ! -t 0 ]; then head -c 1000 | bash -c "${*//\/usr\/lib/$MODEL/usr-lib}"; else bash -c "${*//\/usr\/lib/$MODEL/usr-lib}"; fi
"""
SUDO = '#!/usr/bin/env bash\nexec "$@"\n'


class NstackTest(unittest.TestCase):
    def setUp(self) -> None:
        self.model = Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, self.model)
        programs = self.model / "bin"
        programs.mkdir()
        for name, text in (("gh", GH), ("ssh", SSH), ("sudo", SUDO)):
            (programs / name).write_text(text)
            (programs / name).chmod(0o755)
        shutil.copy(HERE / "nstack.sh", self.model)
        self.pin(PINNED)
        self.on_host = self.model / "usr-lib/nstack/libndi.so.6"
        self.env = {**os.environ, "MODEL": str(self.model), "PATH": f"{programs}:{os.environ['PATH']}"}

    def run_script(self, *args: str) -> subprocess.CompletedProcess[str]:
        return subprocess.run(
            ["bash", str(self.model / "nstack.sh"), *args],
            env=self.env, capture_output=True, text=True, timeout=30, stdin=subprocess.DEVNULL,
        )

    def calls(self) -> str:
        log = self.model / "calls"
        return log.read_text() if log.exists() else ""

    def pin(self, content: bytes) -> None:
        pin = {"version": "1.2.3", "sha256": hashlib.sha256(content).hexdigest()}
        (self.model / "nstack_pin.json").write_text(json.dumps(pin))
        (self.model / "release").write_bytes(content)

    def host_has(self, content: bytes) -> None:
        self.on_host.parent.mkdir(parents=True)
        self.on_host.write_bytes(content)

    def test_fetch_brings_the_pinned_release_under_the_name_ndi_programs_look_for(self) -> None:
        done = self.run_script("fetch", str(self.model / "here"))
        self.assertEqual(done.returncode, 0, done.stderr)
        self.assertEqual((self.model / "here/libndi.so.6").read_bytes(), PINNED)
        self.assertIn("gh release download v1.2.3 --repo zbynekdrlik/nstack --pattern libnstack.so", self.calls())

    def test_a_file_with_another_sum_is_never_put_down(self) -> None:
        (self.model / "release").write_bytes(OLD)
        done = self.run_script("fetch", str(self.model / "here"))
        self.assertNotEqual(done.returncode, 0)
        self.assertFalse((self.model / "here/libndi.so.6").exists())

    def test_install_on_a_computer_without_it(self) -> None:
        done = self.run_script("install", "hall")
        self.assertEqual(done.returncode, 0, done.stderr)
        self.assertEqual(self.on_host.read_bytes(), PINNED)
        self.assertEqual(self.on_host.stat().st_mode & 0o777, 0o755)
        self.assertEqual([p.name for p in self.on_host.parent.iterdir()], ["libndi.so.6"])

    def test_a_computer_that_has_it_needs_no_release(self) -> None:
        self.host_has(PINNED)
        (self.model / "release").unlink()
        done = self.run_script("install", "hall")
        self.assertEqual(done.returncode, 0, done.stderr)
        self.assertNotIn("gh ", self.calls())

    def test_a_running_server_keeps_the_file_it_has_open(self) -> None:
        self.host_has(OLD)
        with self.on_host.open("rb") as running:
            done = self.run_script("install", "hall")
            self.assertEqual(done.returncode, 0, done.stderr)
            self.assertEqual(running.read(), OLD)
        self.assertEqual(self.on_host.read_bytes(), PINNED)

    def test_a_file_cut_on_the_way_leaves_the_old_one(self) -> None:
        self.host_has(OLD)
        (self.model / "cut").touch()
        done = self.run_script("install", "hall")
        self.assertNotEqual(done.returncode, 0)
        self.assertEqual(self.on_host.read_bytes(), OLD)

    def test_a_library_the_computer_cannot_load_leaves_the_old_one(self) -> None:
        self.host_has(OLD)
        self.pin(FOREIGN)
        done = self.run_script("install", "hall")
        self.assertNotEqual(done.returncode, 0)
        self.assertIn("invalid ELF header", done.stderr)
        self.assertEqual(self.on_host.read_bytes(), OLD)
        self.assertEqual([p.name for p in self.on_host.parent.iterdir()], ["libndi.so.6"])

    def test_a_computer_that_does_not_answer_is_told(self) -> None:
        (self.model / "away").touch()
        done = self.run_script("install", "hall")
        self.assertNotEqual(done.returncode, 0)
        self.assertNotIn("gh ", self.calls())

    def test_the_pin_of_the_repository_names_a_version_and_a_sum(self) -> None:
        pin = json.loads((HERE / "nstack_pin.json").read_text())
        self.assertRegex(pin["version"], re.compile(r"^\d+\.\d+\.\d+$"))
        self.assertRegex(pin["sha256"], re.compile(r"^[0-9a-f]{64}$"))

    def test_the_pin_does_not_go_back_to_a_library_that_shows_a_foreign_source(self) -> None:
        """An older one stays with whoever took the port of a dead source (nstack#59, #1126)."""
        pin = json.loads((HERE / "nstack_pin.json").read_text())
        self.assertGreaterEqual([int(part) for part in pin["version"].split(".")], [0, 7, 1])


if __name__ == "__main__":
    unittest.main()
