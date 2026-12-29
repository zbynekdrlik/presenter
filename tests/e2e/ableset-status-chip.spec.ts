/**
 * #1095: the operator is told when nobody confirms AbleSet's song.
 *
 * A slide note carries no song, so while AbleSet does not answer, the notes run
 * under the last known one (19.12.2026: a whole song under the previous song's
 * number, and nobody at the desk could see why). The real chain: a fake AbleSet
 * over HTTP, the real server, the real header.
 */

import { test, expect, type Page } from "@playwright/test";
import {
  PHONE_360,
  attachConsoleErrorCollector,
  assertNoHorizontalOverflow,
  deriveTestConfig,
  headerMenu,
  refreshDevData,
  sendAbletonNote,
  startMockAbleSet,
  startTestServer,
  stopServer,
  type MockAbleSetHandle,
  type ServerHandle,
} from "./support";

const SONG = "125 Alpha Song";
/** Longer than Presenter waits for an answer: AbleSet is silent. */
const SILENT_MS = 30_000;
/** A slide in the middle of a song; only that it comes counts here. */
const sendSlide = () => sendAbletonNote(oscPort, 2);
/** 5 s without a confirmation, one request that is given up after 2 s, one
 *  pause and one poll of the page; the rest is for a slow runner. */
const WARNS_WITHIN = 20_000;

let server: ServerHandle | undefined;
let ableSet: MockAbleSetHandle | undefined;
let baseURL = "";
let oscPort = 0;

test.describe.configure({ timeout: 180_000 });

async function putSettings(integration: string, settings: unknown) {
  const res = await fetch(new URL(`/integrations/${integration}/settings`, baseURL), {
    method: "PUT",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(settings),
  });
  expect(res.ok, `${integration} settings: ${res.status}`).toBeTruthy();
}

const configure = (enabled: boolean) =>
  putSettings("ableset", {
    enabled,
    host: "127.0.0.1",
    httpPort: ableSet!.port,
    oscPort,
    libraryName: "_E2E #1095",
    songPrefixLength: 3,
  });

async function status() {
  const res = await fetch(new URL("/integrations/ableset/status", baseURL));
  expect(res.ok).toBeTruthy();
  return res.json();
}

test.beforeAll(async ({}, testInfo) => {
  const cfg = deriveTestConfig(testInfo);
  baseURL = cfg.baseURL;
  oscPort = cfg.oscPort;
  await refreshDevData(cfg.dbUrl);
  server = await startTestServer(cfg.port, cfg.dbUrl, cfg.oscPort);
  ableSet = await startMockAbleSet();
  ableSet.setSetlist([{ id: "a", name: SONG }], "a");
  await putSettings("osc", {
    enabled: true,
    listenPort: oscPort,
    addressPattern: "/note",
    velocityMode: "one_based",
  });
});

test.beforeEach(async () => {
  ableSet!.setLatency(0);
  await configure(true);
  await expect.poll(async () => (await status()).lastSong?.prefix).toBe("125");
});

test.afterAll(async () => {
  await stopServer(server);
  await ableSet?.close();
});

const chip = (page: Page) => page.locator('[data-role="ableset-status-chip"]');

async function openOperator(page: Page): Promise<string[]> {
  const messages: string[] = [];
  attachConsoleErrorCollector(page, messages);
  // Every chip that ever appears is counted, also one that is gone again.
  await page.addInitScript(() => {
    (window as any).__chips = 0;
    new MutationObserver((records) => {
      for (const record of records) {
        for (const node of record.addedNodes) {
          if (!(node instanceof HTMLElement)) continue;
          const selector = '[data-role="ableset-status-chip"]';
          if (node.matches(selector) || node.querySelector(selector)) {
            (window as any).__chips += 1;
          }
        }
      }
    }).observe(document, { childList: true, subtree: true });
  });
  await page.goto(new URL("/ui/operator", baseURL).toString());
  await page.waitForSelector('body[data-wasm-ready="true"]', { timeout: 30_000 });
  return messages;
}

/** The page asked the server for AbleSet's status `count` more times. */
async function statusPolls(page: Page, count: number) {
  for (let i = 0; i < count; i += 1) {
    const response = await page.waitForResponse("**/integrations/ableset/status");
    await response.finished();
  }
}

/** The header stays one row inside the window and the warning is not cut off. */
async function headerRow(page: Page, width: number) {
  const header = (await page.locator('[data-role="bar"]').boundingBox())!;
  const settings = (await page.locator('[data-role="bar"] [data-role="view-toggle"][data-view="settings"]').boundingBox())!;
  const box = (await chip(page).boundingBox())!;
  const whole = await chip(page)
    .locator("span")
    .last()
    .evaluate((el) => el.scrollWidth <= el.clientWidth);
  expect(header.height, `${width} px`).toBeLessThanOrEqual(56);
  expect(settings.x + settings.width, `${width} px`).toBeLessThanOrEqual(width);
  expect(whole, `cut off at ${width} px`).toBe(true);
  return { header, box };
}

const chipsEverShown = (page: Page) => page.evaluate(() => (window as any).__chips as number);

test("the warning comes when slides run without AbleSet and goes when it answers again", async ({
  page,
}) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  const messages = await openOperator(page);

  // A working AbleSet: no warning, not even for a moment.
  await statusPolls(page, 4);
  expect(await chipsEverShown(page)).toBe(0);
  expect((await status()).confirmationAgeMs).toBeLessThan(5_000);

  ableSet!.setLatency(SILENT_MS);
  await sendSlide();
  await expect(chip(page)).toBeVisible({ timeout: WARNS_WITHIN });
  // The song plays on: a warning lasts 60 s after its last slide.
  await sendSlide();
  await expect(chip(page)).toHaveText("AbleSet: pieseň neoverená");
  await expect(chip(page)).toHaveAttribute("title", new RegExp(SONG));
  expect((await status()).confirmationAgeMs).toBeGreaterThanOrEqual(5_000);

  // In the top row, next to Pripojenia, readable without opening a menu, and
  // nowhere near Stage Output.
  for (const width of [1366, 1440, 1920]) {
    await page.setViewportSize({ width, height: 800 });
    const { header, box } = await headerRow(page, width);
    const connections = (await headerMenu(page, "connections").toggle.boundingBox())!;
    const search = (await page.locator('[data-role="global-search-form"]').boundingBox())!;
    expect(box.x, `${width} px`).toBeGreaterThanOrEqual(connections.x + connections.width);
    expect(box.x + box.width, `${width} px`).toBeLessThanOrEqual(search.x);
    expect(box.y, `${width} px`).toBeGreaterThanOrEqual(header.y);
    expect(box.y + box.height, `${width} px`).toBeLessThanOrEqual(header.y + header.height);
    // The mouse finds its title, which says the song and since when.
    const isUnderMouse = await chip(page).evaluate((warning) => {
      const { x, y, width, height } = warning.getBoundingClientRect();
      return warning.contains(document.elementFromPoint(x + width / 2, y + height / 2));
    });
    expect(isUnderMouse, `${width} px`).toBe(true);
  }
  // No room in a narrower row: it hangs under it, whole.
  for (const width of [1024, 1199, 1280]) {
    await page.setViewportSize({ width, height: 800 });
    const { header, box } = await headerRow(page, width);
    expect(box.y, `${width} px`).toBeGreaterThanOrEqual(header.y + header.height);
    expect(box.x + box.width, `${width} px`).toBeLessThanOrEqual(width);
  }

  ableSet!.setLatency(0);
  await expect(chip(page)).toHaveCount(0, { timeout: WARNS_WITHIN });
  expect(await chipsEverShown(page), "the warning flickered").toBe(1);
  expect(messages).toEqual([]);
});

test("on a phone the warning hangs under the header and moves nothing", async ({ browser }) => {
  const context = await browser.newContext(PHONE_360);
  const page = await context.newPage();
  try {
    const messages = await openOperator(page);
    await statusPolls(page, 1);
    const header = page.locator('[data-role="bar"]');
    const before = (await header.boundingBox())!;

    ableSet!.setLatency(SILENT_MS);
    await sendSlide();
    await expect(chip(page)).toBeVisible({ timeout: WARNS_WITHIN });
    const after = (await header.boundingBox())!;
    expect(after.height).toBe(before.height);
    const box = (await chip(page).boundingBox())!;
    expect(box.y).toBeGreaterThanOrEqual(after.y + after.height);
    await assertNoHorizontalOverflow(page);
    // A tap on it belongs to what lies under it.
    const taken = await page.evaluate(
      ([x, y]) =>
        !!document.elementFromPoint(x, y)?.closest('[data-role="ableset-status-chip"]'),
      [box.x + box.width / 2, box.y + box.height / 2],
    );
    expect(taken, "the warning takes the tap").toBe(false);

    ableSet!.setLatency(0);
    await expect(chip(page)).toHaveCount(0, { timeout: WARNS_WITHIN });
    expect(messages).toEqual([]);
  } finally {
    await context.close();
  }
});

/** Longer than the 5 s after which a slide would bring the warning. */
async function noWarningForEightSeconds(page: Page) {
  const start = Date.now();
  while (Date.now() - start < 8_000) await statusPolls(page, 1);
  expect(await chipsEverShown(page)).toBe(0);
}

// The Ableton PC is off all night: nothing runs under a wrong number.
test("a silent AbleSet is no warning while no slide comes", async ({ page }) => {
  ableSet!.setLatency(SILENT_MS);
  const messages = await openOperator(page);
  await noWarningForEightSeconds(page);
  expect((await status()).confirmationAgeMs).toBeGreaterThanOrEqual(5_000);
  expect(messages).toEqual([]);
});

test("switched off, a silent AbleSet is nobody's worry", async ({ page }) => {
  ableSet!.setLatency(SILENT_MS);
  await configure(false);
  await sendSlide();
  const messages = await openOperator(page);
  await noWarningForEightSeconds(page);
  expect((await status()).confirmationAgeMs).toBeUndefined();
  expect(messages).toEqual([]);
});
