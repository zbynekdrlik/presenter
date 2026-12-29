/**
 * #832 — Operator: per-browser "slides per row" (1–8), remembered in
 * localStorage, default 3. The control beside the name of a song and of a passage
 * drives the grids of both; an explicit choice beats the default 2 of
 * a phone on its side; cards stay readable at 8 with no horizontal overflow.
 */

import { test, expect, type Browser, type Page } from "@playwright/test";
import { PHONE_LANDSCAPE, selectPassage, useTestServer } from "./support";

test.describe.configure({ timeout: 180_000 });

const app = useTestServer();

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

async function openOperator(page: Page, path = "/ui/operator"): Promise<void> {
  await page.goto(new URL(path, app.baseURL).toString(), {
    waitUntil: "domcontentloaded",
  });
  await page.waitForSelector('body[data-wasm-ready="true"]', {
    timeout: 30_000,
  });
}

/** The control is beside the name of the song that is open. */
async function openSong(page: Page): Promise<void> {
  await page.locator('[data-role="library-item"]').first().click();
  await page.locator('[data-role="presentation-item"]').first().click();
  await expect(page.locator('[data-role="song"] article[data-slide-id]').first()).toBeVisible();
}

/**
 * Column count of every VISIBLE grid of slides: a rendered grid
 * reports its resolved tracks ("120px 120px …"); a hidden one only the
 * specified `repeat(…)` text, so hidden grids are skipped.
 */
async function gridColumns(page: Page): Promise<number[]> {
  return page.evaluate(() =>
    Array.from(document.querySelectorAll('[data-role="slides"]'))
      .filter((grid) => (grid as HTMLElement).offsetParent !== null)
      .map(
        (grid) =>
          getComputedStyle(grid)
            .gridTemplateColumns.split(" ")
            .filter((track) => track.trim().length > 0).length,
      ),
  );
}

async function expectColumns(page: Page, columns: number): Promise<void> {
  await expect
    .poll(async () => {
      const counts = await gridColumns(page);
      return counts.length > 0 && counts.every((count) => count === columns);
    })
    .toBe(true);
}

/** The visible slides-per-row control of the current view. */
function control(page: Page) {
  return page.locator('[data-role="slide-columns-control"]:visible');
}

async function newContextPage(
  browser: Browser,
  viewport?: { width: number; height: number },
): Promise<{ page: Page; close: () => Promise<void> }> {
  const context = await browser.newContext(viewport ? { viewport } : {});
  const page = await context.newPage();
  return { page, close: () => context.close() };
}

test("slides per row: set 5, it survives a reload, a fresh browser keeps the default 3", async ({
  page,
  browser,
}) => {
  const consoleMessages = collectConsoleMessages(page);
  await openOperator(page);
  await openSong(page);

  await expect(control(page).locator('[data-role="slide-columns-value"]')).toHaveText("3");
  await expectColumns(page, 3);

  const increase = control(page).locator('[data-role="slide-columns-increase"]');
  await increase.click();
  await increase.click();
  await expect(control(page).locator('[data-role="slide-columns-value"]')).toHaveText("5");
  await expectColumns(page, 5);

  await page.reload({ waitUntil: "domcontentloaded" });
  await page.waitForSelector('body[data-wasm-ready="true"]', {
    timeout: 30_000,
  });
  await expect(control(page).locator('[data-role="slide-columns-value"]')).toHaveText("5");
  await expectColumns(page, 5);

  // The Bible page's grids follow the same per-browser choice.
  await openOperator(page, "/ui/operator/bible");
  await selectPassage(page, "John 3:16");
  await expect(control(page).locator('[data-role="slide-columns-value"]')).toHaveText("5");
  await expectColumns(page, 5);

  const fresh = await newContextPage(browser);
  try {
    await openOperator(fresh.page);
    await openSong(fresh.page);
    await expect(
      control(fresh.page).locator('[data-role="slide-columns-value"]'),
    ).toHaveText("3");
    await expectColumns(fresh.page, 3);
  } finally {
    await fresh.close();
  }

  expect(consoleMessages).toEqual([]);
});

test("a phone: one slide under another upright, 2 per row on its side, and there a choice wins", async ({
  browser,
}) => {
  const context = await browser.newContext(PHONE_LANDSCAPE);
  const page = await context.newPage();
  const consoleMessages = collectConsoleMessages(page);
  try {
    await openOperator(page);
    await openSong(page);
    await expect(page.locator("body")).toHaveAttribute("data-shell", "phone");
    await expectColumns(page, 2);
    // The control shows what the grid shows.
    await expect(control(page).locator('[data-role="slide-columns-value"]')).toHaveText("2");
    await control(page).locator('[data-role="slide-columns-increase"]').click();
    await expectColumns(page, 3);

    // Upright the words need the whole width: one under another, nothing to choose.
    await page.setViewportSize({ width: 390, height: 844 });
    await expectColumns(page, 1);
    await expect(control(page)).toHaveCount(0);
    expect(consoleMessages).toEqual([]);
  } finally {
    await context.close();
  }
});

/** The tools of the slides in Úprava that a finger or a mouse cannot press. */
const toolsOutOfReach = (page: Page) =>
  page.locator('[data-role="song"] article[data-slide-id]').first().evaluate((slide) => {
    const head = slide.querySelector("header")!;
    head.scrollIntoView({ block: "center" });
    const tools = [...head.querySelectorAll("button, select, input")];
    const covered = tools.filter((tool) => {
      const { left, top, width, height } = tool.getBoundingClientRect();
      const corners = [0.1, 0.9].map((at) => document.elementFromPoint(left + width * at, top + height / 2));
      return !corners.every((found) => tool.contains(found));
    });
    return { count: tools.length, covered: covered.map((tool) => tool.getAttribute("aria-label")) };
  });

for (const [name, options, columns] of [
  ["1366×768", { viewport: { width: 1366, height: 768 } }, "8"],
  ["1024×768", { viewport: { width: 1024, height: 768 } }, "6"],
  ["a phone on its side", { ...PHONE_LANDSCAPE, viewport: { width: 667, height: 375 } }, "2"],
] as const) {
  test(`${columns} per row at ${name}: every tool of a slide in Úprava can be pressed`, async ({ browser }) => {
    const context = await browser.newContext(options);
    const page = await context.newPage();
    const consoleMessages = collectConsoleMessages(page);
    try {
      await openOperator(page);
      await page.evaluate((columns) => localStorage.setItem("presenter:operatorSlideColumns", JSON.stringify(columns)), columns);
      await page.reload();
      await page.waitForSelector('body[data-wasm-ready="true"]', { timeout: 30_000 });
      await openSong(page);
      await expectColumns(page, Number(columns));
      await page.locator('[data-role="mode-toggle"][data-mode="edit"]:visible').click();
      await expect(page.locator('[data-role="song"] article[data-slide-id] header').first()).toBeVisible();
      expect(await toolsOutOfReach(page)).toEqual({ count: 5, covered: [] });
      expect(consoleMessages).toEqual([]);
    } finally {
      await context.close();
    }
  });
}

test("8 per row: Bible cards stay readable with no horizontal overflow", async ({
  page,
}) => {
  const consoleMessages = collectConsoleMessages(page);
  await openOperator(page, "/ui/operator/bible");

  await page
    .locator('[data-role="console-translation"][data-kind="main"][data-translation="slk-seb"]')
    .click();
  await expect(page.locator('[data-role="bible-console"]')).toHaveAttribute(
    "data-books-translation",
    "slk-seb",
  );
  await selectPassage(page, "1jn 1");

  const decrease = control(page).locator('[data-role="slide-columns-decrease"]');
  const increase = control(page).locator('[data-role="slide-columns-increase"]');
  await decrease.click(); // never below 1: the stepper is bounded
  for (let i = 0; i < 10; i += 1) {
    await increase.click();
  }
  await expect(control(page).locator('[data-role="slide-columns-value"]')).toHaveText("8");
  const cards = page.locator('[data-role="slide-card"]');
  await expectColumns(page, 8);

  const overflow = await page.evaluate(() =>
    Array.from(document.querySelectorAll('[data-role="slides"]'))
      .filter((grid) => (grid as HTMLElement).offsetParent !== null)
      .map((grid) => grid.scrollWidth - grid.clientWidth),
  );
  expect(overflow.length).toBeGreaterThan(0);
  expect(overflow.every((extra) => extra <= 1)).toBe(true);
  // A card's text is still on screen inside its card.
  const box = await cards.first().locator(".slide-main").boundingBox();
  expect(box?.width ?? 0).toBeGreaterThan(40);

  expect(consoleMessages).toEqual([]);
});
