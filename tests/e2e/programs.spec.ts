/**
 * Every page has a program of its own (#1142): a stage TV, a guest's phone or
 * the preacher's iPad downloads what its page needs and nothing of the others.
 * `crates/presenter-ui/programs.json` lists the programs, `router/wasm_ui.rs`
 * says which address has which.
 */
import { test, expect } from "@playwright/test";
import { attachConsoleErrorCollector, useTestServer } from "./support";

test.describe.configure({ timeout: 180_000 });

const app = useTestServer();

/** The address, its program, and what only this page shows. */
const PAGES: [string, string, string][] = [
  ["/stage", "display", "body.stage"],
  ["/stream/stream", "display", "body.stream"],
  ["/ui/camera", "display", 'body[data-layout-code="camera-crew"]'],
  ["/ui/tablet", "tablet", "body.tablet"],
  ["/ui/operator", "operator", '[data-role="library-list"]'],
  ["/ui/operator/bible", "operator", '[data-role="console-field"]'],
  ["/ui/study", "study", ".study"],
  ["/ui/settings", "settings", ".settings-layout"],
  ["/ui/stream", "editor", '[data-role="stream-editor-page"]'],
  ["/ui/interpreter", "listen", "body.interpreter"],
  ["/ui/sepkar", "listen", "body.sepkar"],
  ["/ui/guest-qr", "listen", ".guest-qr"],
];

/** Kept for a year like the other files, a page would go stale after a deploy;
 * and the guests' port serves these files too. */
test("a page is served at its address and not as a file", async ({ request }) => {
  for (const program of new Set(PAGES.map(([, program]) => program))) {
    const answer = await request.get(`${app.baseURL}/ui-pkg/${program}.html`);
    expect(answer.status(), program).toBe(404);
  }
});

for (const [address, program, shows] of PAGES) {
  test(`${address} is the program ${program}`, async ({ page }) => {
    const errors: string[] = [];
    attachConsoleErrorCollector(page, errors);
    const files: string[] = [];
    page.on("request", (request) => {
      // The operator's page has a stage display in a frame, a page of its own.
      if (request.frame() !== page.mainFrame()) return;
      const name = /^\/ui-pkg\/(.+)-[0-9a-f]{8,16}(?:_bg)?\.(wasm|js|css)$/.exec(
        new URL(request.url()).pathname,
      );
      if (name) files.push(`${name[1]}.${name[2]}`);
    });
    await page.goto(`${app.baseURL}${address}`);
    await expect(page.locator(shows).first()).toBeAttached({ timeout: 30_000 });
    await expect(page.locator('[data-role="not-found"]')).toHaveCount(0);
    expect(files.sort()).toEqual(["app.css", `${program}.js`, `${program}.wasm`].sort());
    expect(errors).toEqual([]);
  });
}
