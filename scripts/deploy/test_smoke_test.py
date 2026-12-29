"""Tests for smoke_test.sh: what a site must serve after a deploy."""

from __future__ import annotations

import http.server
import subprocess
import threading
import unittest
from pathlib import Path

SCRIPT = Path(__file__).resolve().parent / "smoke_test.sh"
FONT = '<style>@font-face{src:url("/ui-pkg/fonts/inter-latin.woff2")}</style>'
HOME = f'<html>{FONT}<a data-role="home-ui-operator" href="/ui/operator">Presenter</a></html>'
GUESTS = '<html><script type="module" src="/ui-pkg/listen-0a1b.js"></script></html>'
SITE = {"/": HOME, "/stage": "", "/stage/snapshot": "{}", "/ui/operator": ""}


class Smoke(unittest.TestCase):
    def serve(self, pages: dict[str, str]) -> str:
        """A server with these pages; its port."""

        class Handler(http.server.BaseHTTPRequestHandler):
            def do_GET(self) -> None:
                page = pages.get(self.path)
                self.send_response(404 if page is None else 200)
                self.end_headers()
                self.wfile.write((page or "").encode())

            def log_message(self, *_: object) -> None:
                pass

        server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        threading.Thread(target=server.serve_forever, daemon=True).start()
        self.addCleanup(server.server_close)
        self.addCleanup(server.shutdown)
        return str(server.server_port)

    def told(self, site: dict[str, str], guests: dict[str, str] | None = None) -> str:
        """What a failed check says; nothing when all is right."""
        ports = [self.serve(site)] + ([self.serve(guests)] if guests is not None else [])
        done = subprocess.run(["bash", str(SCRIPT), *ports], capture_output=True, text=True, check=False)
        self.assertEqual(done.returncode != 0, "::error::" in done.stdout, done.stdout + done.stderr)
        return done.stdout if done.returncode else ""

    def test_a_site_passes_also_when_its_home_page_uses_our_font(self) -> None:
        self.assertEqual(self.told(SITE), "")
        self.assertEqual(self.told(SITE, {"/": GUESTS}), "")

    def test_a_missing_page_is_named(self) -> None:
        for path in ["/stage", "/stage/snapshot", "/ui/operator"]:
            site = {at: page for at, page in SITE.items() if at != path}
            self.assertIn(f"{path} returned HTTP 404", self.told(site))

    def test_the_guests_page_never_stands_in_place_of_the_home_page(self) -> None:
        self.assertIn("not the home page", self.told({**SITE, "/": GUESTS}, {"/": GUESTS}))
        self.assertIn("not the home page", self.told({**SITE, "/": GUESTS}))

    def test_the_guests_get_only_their_page(self) -> None:
        told = self.told(SITE, {"/": GUESTS, "/ui/operator": ""})
        self.assertIn("/ui/operator returned HTTP 200", told)
        self.assertIn("returned HTTP 404", self.told(SITE, {}))
        self.assertIn("the home page", self.told(SITE, {"/": HOME}))


if __name__ == "__main__":
    unittest.main()
