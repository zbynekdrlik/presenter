/**
 * #1051 — no Soniox key on the box: "▶ Počúvať" is in the verse sheet, but
 * says why it cannot read (no dead button). The NLT is never read aloud.
 * Nothing here reaches a wall (T11).
 */
import { test, expect, type BrowserContextOptions } from "@playwright/test";
import {
  PHONE_390,
  useTestServer,
} from "./support";
import { finish, openStudy, openVerseSheet } from "./study-support";

test.describe.configure({ timeout: 180_000 });

const DESKTOP: BrowserContextOptions = { viewport: { width: 1280, height: 900 } };

const app = useTestServer();

for (const [name, profile] of [
  ["phone", PHONE_390],
  ["desktop", DESKTOP],
] as const) {
  test(`${name}: without a key Počúvať says it is not set up`, async ({ browser }) => {
    const opened = await openStudy(browser, app.baseURL, profile, "/ui/study?t=eng-kjv&p=PSA.117", "eng-kjv:PSA.117");
    const { page } = opened;
    await openVerseSheet(page, 1);
    const listen = page.locator('[data-role="verse-listen"]');
    await expect(listen).toHaveText("▶ Počúvať");
    await expect(listen).toBeDisabled();
    await expect(page.locator('[data-role="verse-listen-why"]')).toHaveText("Čítanie nahlas nie je nastavené");
    // The other actions still work as before.
    await expect(page.locator('[data-role="verse-copy"]')).toBeEnabled();
    await expect(page.locator('[data-role="study-player"]')).toHaveCount(0);
    await finish(opened);
  });
}
