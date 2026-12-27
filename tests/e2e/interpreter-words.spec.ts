import { test, expect, type Browser, type BrowserContextOptions, type Page } from "@playwright/test";
import path from "node:path";
import {
  PHONE_390,
  REPO_ROOT,
  TABLET_1180,
  assertMinTapTarget,
  assertNoHorizontalOverflow,
  attachConsoleErrorCollector,
  deriveTestConfig,
  refreshDevData,
  startTestServer,
  stopServer,
  type ServerHandle,
} from "./support";
import { startFakeSoniox, type FakeSoniox } from "./fake-soniox";
import { TEST_IFACE, speak } from "./test-mics";

// #852 tap-a-word (owner 07.12 + 08.12.2026): the interpreter's column shows
// only the guest's ORIGINAL English; he taps an English word and the right
// column shows the Slovak translation of the SENTENCE it was said in —
// Soniox's one-way translation in the same stream. The scripted fake Soniox
// (tests/e2e/fake-soniox.ts) plays `soniox-translation.jsonl` in a loop, as
// the real one answers (measured 08.12.2026): final originals, then their
// translation as final `translation_status: "translation"` tokens. A
// voiced tone plays into a microphone as the guest.

const KEY = "e2e-test-key-not-real";
const FIXTURE = path.join(REPO_ROOT, "tests", "e2e", "fixtures", "listen", "soniox-translation.jsonl");

let serverHandle: ServerHandle | undefined;
let baseURL: string;
let fake: FakeSoniox;
let speaking = false;

test.describe.configure({ mode: "serial", timeout: 180_000 });

test.beforeAll(async ({}, testInfo) => {
  const config = deriveTestConfig(testInfo);
  baseURL = config.baseURL;
  await refreshDevData(config.dbUrl);
  fake = await startFakeSoniox(FIXTURE);
  process.env.PRESENTER_LISTEN_SONIOX_URL = fake.url;
  process.env.PRESENTER_LISTEN_SONIOX_API_KEY = KEY;
  process.env.PRESENTER_LISTEN_DANTE_IFACE = TEST_IFACE;
  try {
    serverHandle = await startTestServer(config.port, config.dbUrl, config.oscPort);
  } finally {
    delete process.env.PRESENTER_LISTEN_SONIOX_URL;
    delete process.env.PRESENTER_LISTEN_SONIOX_API_KEY;
    delete process.env.PRESENTER_LISTEN_DANTE_IFACE;
  }
});

test.afterAll(async () => {
  await stopServer(serverHandle);
  serverHandle = undefined;
  await fake?.stop();
});

function url(p: string): string {
  return new URL(p, baseURL).toString();
}

async function openPage(
  browser: Browser,
  profile: BrowserContextOptions,
  route: string,
  errors: string[],
): Promise<Page> {
  const context = await browser.newContext({ ...profile, baseURL });
  const page = await context.newPage();
  attachConsoleErrorCollector(page, errors);
  await page.goto(route);
  await page.waitForSelector('body[data-wasm-ready="true"]', { timeout: 30_000 });
  return page;
}

/** The guest speaks (from the first test on): the transcription on, the tone played. */
async function guestSpeaks(page: Page): Promise<void> {
  if (speaking) return;
  const setting = { enabled: true, dailyCapMinutes: 30 };
  expect((await page.request.put(url("/listen/transcription"), { data: setting })).ok()).toBe(true);
  expect((await page.request.put(url("/listen/session"), { data: { mode: "on" } })).ok()).toBe(true);
  await speak(page.request, baseURL);
  speaking = true;
}

function sentenceWord(page: Page, sentence: string, word: string) {
  return page
    .locator('[data-role="transcript-sentence"]', { hasText: sentence })
    .last()
    .locator('[data-role="transcript-word"]', { hasText: new RegExp(`^${word}$`) });
}

test("tablet: a tapped word shows its sentence in Slovak, an open sentence's fills in", async ({ browser }) => {
  const errors: string[] = [];
  const tablet = await openPage(browser, TABLET_1180, "/ui/interpreter", errors);
  await guestSpeaks(tablet);
  const column = tablet.locator('[data-role="transcript"]');
  await expect(column.locator('[data-role="transcript-sentence"]', { hasText: "He removed the lampstand." }).first())
    .toBeVisible({ timeout: 60_000 });
  // The column stays English only: no Slovak word anywhere in it.
  await expect(column).not.toContainText("svietnik");
  await expect(column).not.toContainText("Zmija");
  // Soniox was asked for the one-way translation into Slovak.
  expect(fake.configs[0]).toMatchObject({ translation: { type: "one_way", target_language: "sk" } });

  const card = tablet.locator('[data-role="interpreter-words"]');
  await expect(card).toHaveCount(0);
  await sentenceWord(tablet, "He removed the lampstand.", "lampstand").tap();
  await expect(card).toBeVisible();
  const newest = card.locator('[data-role="interpreter-word"]').first();
  await expect(newest.locator(".interpreter-word__en")).toHaveText("lampstand");
  await expect(newest.locator('[data-role="interpreter-word-sk"]')).toHaveText("Odstránil svietnik.");
  await expect(newest).toHaveAttribute("data-state", "done");
  await expect(newest.locator('[data-role="interpreter-word-sentence"]')).toHaveText("He removed the lampstand.");
  await expect(newest.locator('[data-role="interpreter-word-mark"]')).toHaveText("lampstand");

  // A word of the OPEN sentence: the card follows that sentence until it is
  // closed and keeps the whole translation then.
  // The tail re-renders with every update and is open ~1 s of each 1.8 s
  // loop: retry the tap until the card names the word.
  const tail = column.locator('[data-role="transcript-tail"]', { hasText: "viper" });
  const viper = card.locator('[data-role="interpreter-word"]').first();
  await expect(async () => {
    await tail.locator('[data-role="transcript-word"]', { hasText: /^viper$/ }).tap({ timeout: 2_000 });
    await expect(viper.locator(".interpreter-word__en")).toHaveText("viper", { timeout: 500 });
  }).toPass({ timeout: 30_000 });
  await expect(viper.locator('[data-role="interpreter-word-sk"]')).toHaveText("Zmija neublížila Pavlovi.", {
    timeout: 20_000,
  });
  await expect(viper).toHaveAttribute("data-state", "done");
  await expect(viper.locator('[data-role="interpreter-word-sentence"]')).toHaveText(
    "The viper did no harm to Paul.",
  );
  // The older tap stays below the newest one.
  await expect(card.locator('[data-role="interpreter-word"]')).toHaveCount(2);
  await expect(card.locator('[data-role="interpreter-word"]').nth(1).locator(".interpreter-word__en")).toHaveText(
    "lampstand",
  );
  await assertMinTapTarget(card.locator('[data-role="interpreter-words-clear"]'), 44);
  await assertNoHorizontalOverflow(tablet);

  // ✕ empties the card.
  await card.locator('[data-role="interpreter-words-clear"]').tap();
  await expect(card).toHaveCount(0);
  expect(errors).toEqual([]);
});

test("phone: the tapped word's sentence shows below the transcript", async ({ browser }) => {
  const errors: string[] = [];
  const phone = await openPage(browser, PHONE_390, "/ui/interpreter", errors);
  await guestSpeaks(phone);
  const word = sentenceWord(phone, "He removed the lampstand.", "removed");
  await expect(word).toBeVisible({ timeout: 60_000 });
  await word.tap();
  const card = phone.locator('[data-role="interpreter-words"]');
  await expect(card.locator('[data-role="interpreter-word-sk"]').first()).toHaveText("Odstránil svietnik.");
  await expect(card.locator('[data-role="interpreter-word-mark"]').first()).toHaveText("removed");
  await expect(card).toBeInViewport();
  await assertNoHorizontalOverflow(phone);
  expect(errors).toEqual([]);
});
