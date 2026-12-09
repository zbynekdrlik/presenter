/**
 * #1051 — no Soniox key on the box: "▶ Počúvať" is in the verse sheet, but
 * says why it cannot read (no dead button), and the 🎧 header button is not
 * there at all. The NLT is never read aloud.
 * Nothing here reaches a wall (T11).
 */
import { test, expect, type BrowserContextOptions } from "@playwright/test";
import {
  deriveTestConfig,
  PHONE_390,
  refreshDevData,
  startTestServer,
  stopServer,
  type ServerHandle,
} from "./support";
import { finish, openStudy, openVerseSheet } from "./study-support";

test.describe.configure({ timeout: 180_000 });

const DESKTOP: BrowserContextOptions = { viewport: { width: 1280, height: 900 } };
let serverHandle: ServerHandle | undefined;
let baseURL = "";

test.beforeAll(async ({}, testInfo) => {
  const cfg = deriveTestConfig(testInfo);
  baseURL = cfg.baseURL;
  await refreshDevData(cfg.dbUrl);
  serverHandle = await startTestServer(cfg.port, cfg.dbUrl, cfg.oscPort);
});

test.afterAll(async () => {
  await stopServer(serverHandle);
  serverHandle = undefined;
});

for (const [name, profile] of [
  ["phone", PHONE_390],
  ["desktop", DESKTOP],
] as const) {
  test(`${name}: without a key Počúvať says it is not set up`, async ({ browser }) => {
    const opened = await openStudy(browser, baseURL, profile, "/ui/study?t=eng-kjv&p=PSA.117", "eng-kjv:PSA.117");
    const { page } = opened;
    await openVerseSheet(page, 1);
    const listen = page.locator('[data-role="verse-listen"]');
    await expect(listen).toHaveText("▶ Počúvať");
    await expect(listen).toBeDisabled();
    await expect(page.locator('[data-role="verse-listen-why"]')).toHaveText("Čítanie nahlas nie je nastavené");
    // The other actions still work as before.
    await expect(page.locator('[data-role="verse-copy"]')).toBeEnabled();
    await expect(page.locator('[data-role="study-player"]')).toHaveCount(0);
    // The settings answered (the hint above): no header button that cannot read.
    await expect(page.locator('[data-role="study-listen-header"]')).toHaveCount(0);
    await finish(opened);
  });
}
