/**
 * #828 — Bible slide cards show a small character count for the main text
 * and the translation text, warning-coloured (`data-over="true"`) when the
 * count is over the Bible character limit.
 *
 * Like an operator: SEB main + KJV secondary, load 1 Ján 1:1-3. With a high
 * limit every badge equals the characters of its text and is not "over".
 *
 * #1026: the limit is a HARD maximum. A verse longer than the limit on its
 * own is split into parts (`1a. `, `1b. `, …, main and translation into the
 * same number), so with a 50-character limit no card is over it, and Ester
 * 8:9 (the longest verse) at the owner's 300 gives parts of at most 300.
 */

import { test, expect, type Locator, type Page } from "@playwright/test";
import {
  deriveTestConfig,
  refreshDevData,
  selectPassage,
  startTestServer,
  stopServer,
  type ServerHandle,
} from "./support";

test.describe.configure({ timeout: 180_000 });

let server: ServerHandle | undefined;
let baseURL = "";

test.beforeAll(async ({}, testInfo) => {
  const cfg = deriveTestConfig(testInfo);
  baseURL = cfg.baseURL;
  await refreshDevData(cfg.dbUrl);
  server = await startTestServer(cfg.port, cfg.dbUrl, cfg.oscPort);
});

test.afterAll(async () => {
  await stopServer(server);
  server = undefined;
});

async function setCharacterLimit(limit: number): Promise<void> {
  const response = await fetch(new URL("/bible/preferences", baseURL), {
    method: "PUT",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ characterLimit: limit }),
  });
  expect(response.ok).toBe(true);
}

function collectConsoleMessages(page: Page): string[] {
  const messages: string[] = [];
  page.on("console", (msg) => {
    if (msg.type() !== "error" && msg.type() !== "warning") return;
    if (msg.text().includes("crbug.com/981419")) return;
    messages.push(`[${msg.type()}] ${msg.text()}`);
  });
  page.on("pageerror", (err) => {
    messages.push(`[pageerror] ${err.message}`);
  });
  return messages;
}

/** Open the Bible page, pick SEB + KJV and look `query` up in the console. */
async function loadPassage(page: Page, query: string): Promise<void> {
  await page.goto(new URL("/ui/operator/bible", baseURL).toString(), {
    waitUntil: "domcontentloaded",
  });
  await page.waitForSelector('body[data-wasm-ready="true"]', {
    timeout: 30_000,
  });
  const button = (kind: string, code: string) =>
    page.locator(
      `[data-role="console-translation"][data-kind="${kind}"][data-translation="${code}"]`,
    );
  await button("main", "slk-seb").click();
  await expect(page.locator('[data-role="bible-console"]')).toHaveAttribute(
    "data-books-translation",
    "slk-seb",
  );
  await button("secondary", "eng-kjv").click();
  await expect(button("secondary", "eng-kjv")).toHaveAttribute("aria-pressed", "true");
  await selectPassage(page, query);
}

async function loadFirstJohn(page: Page): Promise<void> {
  await loadPassage(page, "1jn 1:1-3");
}

/**
 * Every card's main and translation text is within `limit` characters, its
 * badges say so, and the texts carry the `<verse><letter>. ` part labels.
 * Returns the part labels of the main texts, in card order.
 */
async function expectCardsWithin(page: Page, limit: number): Promise<string[]> {
  const cards = page.locator('[data-view-panel="bible"] [data-role="slide-card"]');
  const count = await cards.count();
  const labels: string[] = [];
  for (let index = 0; index < count; index += 1) {
    const card = cards.nth(index);
    for (const field of ["main", "translation"] as const) {
      const text = card.locator(`.operator__slide-text--${field}`);
      // A translation part can be empty (fewer words than parts): no text, no badge.
      if (field === "translation" && (await text.count()) === 0) continue;
      expect(await charCount(text)).toBeLessThanOrEqual(limit);
      await expect(
        card.locator(`[data-role="slide-char-count"][data-field="${field}"]`),
      ).toHaveAttribute("data-over", "false");
    }
    const main = (await card.locator(".operator__slide-text--main").textContent()) ?? "";
    labels.push(main.split(". ")[0]);
  }
  return labels;
}

/** Characters (Unicode scalar values, like Rust `chars().count()`). */
async function charCount(text: Locator): Promise<number> {
  const value = (await text.textContent()) ?? "";
  return [...value].length;
}

test("each slide card shows the character count of its main and translation text", async ({
  page,
}) => {
  const consoleMessages = collectConsoleMessages(page);
  await setCharacterLimit(2000);
  await loadFirstJohn(page);

  const card = page.locator('[data-role="slide-card"]').first();
  await expect(
    card.locator(".operator__slide-reference--secondary"),
  ).toHaveText(/1:1-3 \(KJV\)$/);
  const mainBadge = card.locator(
    '[data-role="slide-char-count"][data-field="main"]',
  );
  const translationBadge = card.locator(
    '[data-role="slide-char-count"][data-field="translation"]',
  );
  const mainChars = await charCount(card.locator(".operator__slide-text--main"));
  const translationChars = await charCount(
    card.locator(".operator__slide-text--translation"),
  );
  expect(mainChars).toBeGreaterThan(0);
  expect(translationChars).toBeGreaterThan(0);
  await expect(mainBadge).toHaveText(String(mainChars));
  await expect(translationBadge).toHaveText(String(translationChars));
  await expect(mainBadge).toHaveAttribute("data-over", "false");
  await expect(translationBadge).toHaveAttribute("data-over", "false");

  expect(consoleMessages).toEqual([]);
});

test("a verse longer than the character limit is split into parts within it", async ({
  page,
}) => {
  const consoleMessages = collectConsoleMessages(page);
  // Every verse of 1 John 1:1-3 is longer than 50 characters on its own:
  // each is split (#1026), and no card is over the limit any more.
  await setCharacterLimit(50);
  await loadFirstJohn(page);

  const cards = page.locator('[data-view-panel="bible"] [data-role="slide-card"]');
  await expect.poll(async () => cards.count()).toBeGreaterThan(3);
  const labels = await expectCardsWithin(page, 50);
  expect(labels.slice(0, 2)).toEqual(["1a", "1b"]);
  for (const label of labels) {
    expect(label).toMatch(/^[1-3][a-z]+$/);
  }

  expect(consoleMessages).toEqual([]);
});

test("the longest verse at the owner's limit of 300 gives parts of at most 300", async ({
  page,
}) => {
  const consoleMessages = collectConsoleMessages(page);
  await setCharacterLimit(300);
  await loadPassage(page, "est 8:9");

  const cards = page.locator('[data-view-panel="bible"] [data-role="slide-card"]');
  await expect.poll(async () => cards.count()).toBeGreaterThan(1);
  const labels = await expectCardsWithin(page, 300);
  expect(labels[0]).toBe("9a");
  expect(labels.every((label) => /^9[a-z]$/.test(label))).toBe(true);

  expect(consoleMessages).toEqual([]);
});

/** Send the console's previewed slide to the wall; return the wall's references. */
async function showPreview(page: Page): Promise<{ main: string; secondary: string }> {
  const before = await page.request.get(new URL("/bible/active-slide", baseURL).toString());
  const previous = before.ok() ? JSON.stringify(await before.json()) : "";
  await page.locator('[data-role="console-show"]').click();
  let active: { mainReference?: string; secondaryReference?: string } = {};
  await expect
    .poll(async () => {
      const res = await page.request.get(new URL("/bible/active-slide", baseURL).toString());
      if (!res.ok()) return "";
      const body = await res.json();
      active = body ?? {};
      return JSON.stringify(body);
    })
    .not.toBe(previous);
  return { main: active.mainReference ?? "", secondary: active.secondaryReference ?? "" };
}

// #1028: a whole chapter typed without a verse ("1jn 1") previews and shows
// a slide whose reference names the verses ON it, never the whole chapter
// (the SNV bug: "Nehemiáš 4:1-23" for verse 14); an explicit passage keeps
// its start-end on every slide. Read on /stage too.
test("a whole chapter shows each verse with its own reference, on the wall and on /stage", async ({
  page,
  context,
}) => {
  const consoleMessages = collectConsoleMessages(page);
  // The chapter must take several slides: at 2000 the whole of 1 Ján 1 (KJV
  // 1211 characters) is ONE slide, whose own verses ARE 1:1-10. At 400 the
  // first slide holds 1:1-2 (KJV 165 + 161), no verse is split.
  await setCharacterLimit(400);
  await loadPassage(page, "1jn 1");

  const root = page.locator('[data-role="bible-console"]');
  const reference = await root.getAttribute("data-preview-reference");
  expect(reference).toMatch(/ 1:1(-\d+)? \(SEB\)$/);
  expect(reference).not.toMatch(/ 1:1-10 \(SEB\)$/);

  const shown = await showPreview(page);
  expect(shown.main).toBe(reference);
  expect(shown.secondary).toMatch(/ 1:1(-\d+)? \(KJV\)$/);
  expect(shown.secondary).not.toMatch(/1:1-10/);

  await page.request.post(new URL("/stage/layout", baseURL).toString(), {
    data: { code: "bible" },
  });
  const stage = await context.newPage();
  try {
    await stage.goto(new URL("/stage", baseURL).toString());
    await stage.waitForSelector('body[data-wasm-ready="true"]', { timeout: 30_000 });
    await expect(stage.locator(".stage__bible-reference")).toHaveText(shown.main);
  } finally {
    await page.request.post(new URL("/stage/layout", baseURL).toString(), {
      data: { code: "worship-snv" },
    });
    await stage.close();
  }

  expect(consoleMessages).toEqual([]);
});

test("an explicit passage keeps its start-end reference", async ({ page }) => {
  const consoleMessages = collectConsoleMessages(page);
  await setCharacterLimit(2000);
  await loadPassage(page, "1jn 1:1-3");

  const shown = await showPreview(page);
  expect(shown.main).toMatch(/ 1:1-3 \(SEB\)$/);
  expect(shown.secondary).toMatch(/ 1:1-3 \(KJV\)$/);

  expect(consoleMessages).toEqual([]);
});
