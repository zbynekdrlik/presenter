"""What the server and the pages say to each other stands in `presenter-api` (#1142).

A struct that is sent or read and stands beside a handler or in the pages' `api/`
has a twin on the other side that nothing compares with it. The areas move one by
one: WAITING lists the files that still have such structs and only gets shorter.

Run: python3 -m unittest discover -s scripts/ci -p 'test_wire_types.py' -v
"""

from __future__ import annotations

import re
import unittest
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parents[2]
ROUTER = "crates/presenter-server/src/router"
PAGES = "crates/presenter-ui/src/api"
WIRE = re.compile(r"derive\([^)]*\b(?:Serialize|Deserialize)\b")

# Not a request of a page: the address of a sound file the player loads itself.
STAYS = {f"{ROUTER}/bible/study_audio.rs"}

WAITING = {
    *(
        f"{ROUTER}/{name}.rs"
        for name in """
        ai ai_spend api_stage bible/broadcast bible/browse bible/lookup bible/presentations
        bible/resolve bible/sermons bible/translations features integrations/ableset
        integrations/android_stage integrations/audit integrations/ndi integrations/ndi_whep
        integrations/osc integrations/resolume integrations/resolume_push_audit
        integrations/video_source interpreter_tips libraries listen listen_guest network_mode
        playlists presentations rig_status rig_status/links rig_status/walls search
        slide_stage_layout stage stream stream_nameplates stream_playback stream_presets ui_usage
        """.split()
    ),
    *(
        f"{PAGES}/{name}.rs"
        for name in """
        ai bible guest libraries listen mod ndi network playlists presentations sermons
        settings stage sync
        """.split()
    ),
}


def files_with_wire_types() -> set[str]:
    found = set()
    for folder in (ROUTER, PAGES):
        for path in (REPO_ROOT / folder).rglob("*.rs"):
            is_test = "tests" in path.stem
            if not is_test and WIRE.search(path.read_text(encoding="utf-8")):
                found.add(path.relative_to(REPO_ROOT).as_posix())
    return found


class WireTypes(unittest.TestCase):
    def test_no_new_wire_type_outside_the_contract(self) -> None:
        new = files_with_wire_types() - WAITING - STAYS
        self.assertEqual(new, set(), "put these types into crates/presenter-api")

    def test_a_moved_file_leaves_the_list(self) -> None:
        moved = (WAITING | STAYS) - files_with_wire_types()
        self.assertEqual(moved, set(), "take these files off the list")


if __name__ == "__main__":
    unittest.main()
