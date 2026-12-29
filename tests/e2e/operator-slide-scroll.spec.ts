/**
 * E2E tests for issue #271 — operator slide-list scroll UX.
 *
 * Three concerns:
 * 1. Lookahead: clicking a slide ensures the next row is visible below.
 * 2. Linear wheel: each wheel notch scrolls a deterministic step regardless
 *    of deltaY magnitude (neutralises macOS acceleration).
 * 3. Load-at-start: opening a new presentation scrolls the slide list to top.
 */

import { test, expect } from "@playwright/test";
import {
  deriveTestConfig,
  refreshDevData,
  startTestServer,
  stopServer,
  type ServerHandle,
} from "./support";

let serverHandle: ServerHandle | undefined;
let baseURL: string;
let dbUrl: string;

/** Presentation with 15 slides for scroll tests. */
let presId15: string;
/** Second presentation with 12 slides for load-at-start test. */
let presId12: string;

test.describe.configure({ timeout: 180_000 });

test.beforeAll(async ({}, testInfo) => {
  const config = deriveTestConfig(testInfo);
  baseURL = config.baseURL;
  dbUrl = config.dbUrl;
  await refreshDevData(dbUrl);
  serverHandle = await startTestServer(config.port, dbUrl, config.oscPort);

  // Create a test library with two presentations so all tests share seed data.
  const libResp = await fetch(new URL("/libraries", baseURL).toString(), {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ name: "_E2E Slide Scroll" }),
  });
  const lib = await libResp.json();

  // 15-slide presentation (enough for 5 rows in a 3-column grid)
  const slides15 = Array.from({ length: 15 }, (_, i) => ({
    main: `Verse ${i + 1}\nLine two of verse ${i + 1}\nLine three`,
  }));
  const pres15Resp = await fetch(
    new URL(`/libraries/${lib.id}/presentations`, baseURL).toString(),
    {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ name: "Scroll Test Song A", slides: slides15 }),
    },
  );
  const pres15Data = await pres15Resp.json();
  presId15 = pres15Data.presentation.id;

  // 12-slide presentation for load-at-start test
  const slides12 = Array.from({ length: 12 }, (_, i) => ({
    main: `Chorus ${i + 1}\nLine two of chorus ${i + 1}\nLine three`,
  }));
  const pres12Resp = await fetch(
    new URL(`/libraries/${lib.id}/presentations`, baseURL).toString(),
    {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ name: "Scroll Test Song B", slides: slides12 }),
    },
  );
  const pres12Data = await pres12Resp.json();
  presId12 = pres12Data.presentation.id;
});

test.afterAll(async () => {
  await stopServer(serverHandle);
  serverHandle = undefined;
});

/**
 * Navigate to the operator page and open the given presentation by seeding
 * sessionStorage before WASM boots. Waits for slide cards to appear.
 *
 * Note: the Rust session module (gloo-storage 0.3) prefixes all keys with
 * "presenter:" and serialises values as JSON strings, so the raw sessionStorage
 * value is the JSON-encoded string (e.g. `"\"uuid\""` not `"uuid"`).
 */
async function openPresentation(
  page: import("@playwright/test").Page,
  presId: string,
): Promise<void> {
  await page.goto(new URL("/ui/operator", baseURL).toString());
  // Seed sessionStorage with gloo-storage-compatible format so WASM reads the
  // presentation id on init: prefix = "presenter:", value = JSON.stringify(id).
  await page.evaluate((id) => {
    sessionStorage.setItem("presenter:currentPresentationId", JSON.stringify(id));
    // Ensure worship view is active (default, but set explicitly for clarity).
    sessionStorage.setItem("presenter:view", JSON.stringify("worship"));
  }, presId);
  await page.reload();
  await page.waitForSelector('body[data-wasm-ready="true"]', {
    timeout: 30_000,
  });
  // Wait for slide cards rendered by the WASM after it fetches the presentation.
  await page.waitForSelector('[data-role="slides"] [data-slide-id]', {
    state: "visible",
    timeout: 30_000,
  });
}

test("lookahead: clicking a slide makes next-row slide visible", async ({
  page,
}) => {
  const consoleMessages: string[] = [];
  page.on("console", (msg) => {
    if (msg.type() === "error" || msg.type() === "warning") {
      consoleMessages.push(`[${msg.type()}] ${msg.text()}`);
    }
  });

  await openPresentation(page, presId15);

  const cards = await page.locator('[data-role="slides"] [data-slide-id]').all();
  expect(cards.length).toBeGreaterThanOrEqual(12);

  // Click slide at index 3 — first slide of row 2 in a 3-column grid.
  await cards[3].click();
  // Allow the scroll Effect (which runs after click) to settle.
  await page.waitForTimeout(300);

  // The next-row anchor for index 3 is index 6 (index + 3 columns, the default).
  // It must be visible within the container (bottom <= container.bottom).
  const visibility = await page.evaluate(() => {
    const container = document.querySelector('[data-role="slides"]');
    const allCards = document.querySelectorAll(
      '[data-role="slides"] [data-slide-id]',
    );
    if (!container || allCards.length < 7) return null;
    const cRect = container.getBoundingClientRect();
    const anchorRect = (allCards[6] as Element).getBoundingClientRect();
    return {
      visible: anchorRect.bottom <= cRect.bottom + 2,
      anchorBottom: anchorRect.bottom,
      containerBottom: cRect.bottom,
    };
  });

  expect(visibility).not.toBeNull();
  expect(visibility!.visible).toBeTruthy();

  expect(
    consoleMessages.filter(
      (m) => !m.includes("favicon") && !m.includes("crbug.com/981419"),
    ),
  ).toEqual([]);
});

test("wheel: large delta is capped at one row per event", async ({ page }) => {
  // PR #301: the wheel handler is magnitude-respecting — small deltas pass
  // through as-is, large deltas are capped at one row (step). This test
  // verifies the cap by dispatching a deltaY larger than step and asserting
  // the scroll advanced by step, not deltaY. A passive (broken) handler
  // would let the native scroll apply deltaY directly.
  const consoleMessages: string[] = [];
  page.on("console", (msg) => {
    if (msg.type() === "error" || msg.type() === "warning") {
      consoleMessages.push(`[${msg.type()}] ${msg.text()}`);
    }
  });

  await openPresentation(page, presId15);

  // Reset scroll to top so we start from a known position.
  await page.evaluate(() => {
    const c = document.querySelector('[data-role="slides"]') as HTMLElement | null;
    if (c) c.scrollTop = 0;
  });
  await page.waitForTimeout(50);

  // Dispatch a WheelEvent with deltaY=500 (much larger than step ≈ 221.6 px).
  // The handler must cap the scroll advance at step, not at deltaY.
  const result = await page.evaluate(() => {
    const c = document.querySelector('[data-role="slides"]') as HTMLElement | null;
    if (!c) return null;
    const cardEl = c.querySelector(
      "[data-slide-id]",
    ) as HTMLElement | null;
    const cardHeight = cardEl ? cardEl.getBoundingClientRect().height : 0;
    // One row = a card + the grid's REAL row gap (the CSS gap changed with
    // the mockup v3 look; a hard-coded gap made each notch drift).
    const rowGap = parseFloat(getComputedStyle(c).rowGap) || 0;
    const expectedStep = cardHeight > 0 ? cardHeight + rowGap : 120;

    const before = c.scrollTop;
    c.dispatchEvent(
      new WheelEvent("wheel", { deltaY: 500, bubbles: true, cancelable: true }),
    );
    const after = c.scrollTop;
    return { before, after, expectedStep, deltaY: 500 };
  });

  expect(result).not.toBeNull();

  const actualDelta = result!.after - result!.before;

  // If actualDelta equals deltaY (500), the handler was passive and
  // prevent_default had no effect — the browser applied raw native scroll.
  expect(
    actualDelta,
    `BLOCKED: wheel handler appears passive — scrollTop delta=${actualDelta} equals deltaY (500) instead of being capped at step (${result!.expectedStep.toFixed(1)}). Fix: ensure on:wheel uses addEventListener with passive:false.`,
  ).not.toBe(result!.deltaY);

  // The handler must cap the advance at step (±2 px tolerance for rounding).
  expect(actualDelta).toBeGreaterThan(result!.expectedStep - 2);
  expect(actualDelta).toBeLessThan(result!.expectedStep + 2);

  expect(
    consoleMessages.filter(
      (m) => !m.includes("favicon") && !m.includes("crbug.com/981419"),
    ),
  ).toEqual([]);
});

test("wheel: small delta passes through proportionally (#301)", async ({
  page,
}) => {
  // PR #301: a small deltaY (smaller than step) advances by exactly that
  // delta — proportional to the gesture. Without this, trackpad gestures
  // (which fire 20+ events) blast through the list.
  const consoleMessages: string[] = [];
  page.on("console", (msg) => {
    if (msg.type() === "error" || msg.type() === "warning") {
      consoleMessages.push(`[${msg.type()}] ${msg.text()}`);
    }
  });

  await openPresentation(page, presId15);

  await page.evaluate(() => {
    const c = document.querySelector('[data-role="slides"]') as HTMLElement | null;
    if (c) c.scrollTop = 0;
  });
  await page.waitForTimeout(50);

  const result = await page.evaluate(() => {
    const c = document.querySelector('[data-role="slides"]') as HTMLElement | null;
    if (!c) return null;

    const before = c.scrollTop;
    c.dispatchEvent(
      new WheelEvent("wheel", { deltaY: 50, bubbles: true, cancelable: true }),
    );
    const after = c.scrollTop;
    return { before, after, deltaY: 50 };
  });

  expect(result).not.toBeNull();

  const actualDelta = result!.after - result!.before;

  // For small deltaY (50 px) less than step, the cap is a no-op — the scroll
  // advances by deltaY directly (±2 px tolerance for rounding).
  expect(actualDelta).toBeGreaterThan(48);
  expect(actualDelta).toBeLessThan(52);

  expect(
    consoleMessages.filter(
      (m) => !m.includes("favicon") && !m.includes("crbug.com/981419"),
    ),
  ).toEqual([]);
});

test("load-at-start: opening a new presentation scrolls slide list to top", async ({
  page,
}) => {
  const consoleMessages: string[] = [];
  page.on("console", (msg) => {
    if (msg.type() === "error" || msg.type() === "warning") {
      consoleMessages.push(`[${msg.type()}] ${msg.text()}`);
    }
  });

  // Open the 15-slide presentation and scroll it to the bottom.
  await openPresentation(page, presId15);
  await page.evaluate(() => {
    const c = document.querySelector('[data-role="slides"]') as HTMLElement | null;
    if (c) c.scrollTop = c.scrollHeight;
  });
  await page.waitForTimeout(50);

  const scrolledDown = await page.evaluate(() => {
    const c = document.querySelector('[data-role="slides"]') as HTMLElement | null;
    return c?.scrollTop ?? 0;
  });
  expect(scrolledDown).toBeGreaterThan(0);

  // Now switch to the 12-slide presentation. The WASM's Effect on
  // selected_presentation (issue #271 concern 3) should scroll the list to top.
  await page.evaluate((id) => {
    sessionStorage.setItem("presenter:currentPresentationId", JSON.stringify(id));
  }, presId12);
  await page.reload();
  await page.waitForSelector('body[data-wasm-ready="true"]', {
    timeout: 30_000,
  });
  await page.waitForSelector('[data-role="slides"] [data-slide-id]', {
    state: "visible",
    timeout: 30_000,
  });

  // Give the scroll-to-top Effect (scheduled via Timeout(0)) time to run.
  await page.waitForTimeout(300);

  const scrollAfterSwitch = await page.evaluate(() => {
    const c = document.querySelector('[data-role="slides"]') as HTMLElement | null;
    return c?.scrollTop ?? -1;
  });
  expect(scrollAfterSwitch).toBe(0);

  expect(
    consoleMessages.filter(
      (m) => !m.includes("favicon") && !m.includes("crbug.com/981419"),
    ),
  ).toEqual([]);
});

test("lookahead follows this browser's slides-per-row choice (#832): 5 per row", async ({
  page,
}) => {
  const consoleMessages: string[] = [];
  page.on("console", (msg) => {
    if (msg.type() === "error" || msg.type() === "warning") {
      consoleMessages.push(`[${msg.type()}] ${msg.text()}`);
    }
  });

  // 40 slides → 8 rows at 5 per row: rows below the fold to scroll to.
  const headers = { "Content-Type": "application/json" };
  const libResp = await fetch(new URL("/libraries", baseURL).toString(), {
    method: "POST",
    headers,
    body: JSON.stringify({ name: "_E2E Slide Scroll 5 per row" }),
  });
  const lib = await libResp.json();
  const slides40 = Array.from({ length: 40 }, (_, i) => ({
    main: `Line ${i + 1}\nSecond line of ${i + 1}\nThird line`,
  }));
  const presResp = await fetch(
    new URL(`/libraries/${lib.id}/presentations`, baseURL).toString(),
    {
      method: "POST",
      headers,
      body: JSON.stringify({ name: "Scroll Test Song C", slides: slides40 }),
    },
  );
  const presId40 = (await presResp.json()).presentation.id as string;

  // This browser chose 5 per row (session.rs keeps gloo's JSON format).
  await page.goto(new URL("/ui/operator", baseURL).toString());
  await page.evaluate(() =>
    localStorage.setItem("presenter:operatorSlideColumns", JSON.stringify("5")),
  );
  await openPresentation(page, presId40);

  const columns = await page.evaluate(
    () =>
      getComputedStyle(document.querySelector('[data-role="slides"]')!)
        .gridTemplateColumns.split(" ")
        .filter((track) => track.length > 0).length,
  );
  expect(columns).toBe(5);

  // A fully visible row whose NEXT row is still below the fold.
  const target = await page.evaluate(() => {
    const container = document.querySelector('[data-role="slides"]') as HTMLElement;
    container.scrollTop = 0;
    const cards = Array.from(container.querySelectorAll("[data-slide-id]"));
    const box = container.getBoundingClientRect();
    for (let i = 0; i + 5 < cards.length; i += 5) {
      const row = cards[i].getBoundingClientRect();
      const next = cards[i + 5].getBoundingClientRect();
      if (row.top >= box.top && row.bottom <= box.bottom && next.bottom > box.bottom + 2) {
        return i;
      }
    }
    return -1;
  });
  expect(target).toBeGreaterThanOrEqual(0);

  await page.locator('[data-role="slides"] [data-slide-id]').nth(target).click();
  // Allow the scroll Effect (which runs after click) to settle.
  await page.waitForTimeout(300);

  // The next row is index + 5 at 5 per row — it must now be on screen.
  const nextRowVisible = await page.evaluate((index) => {
    const container = document.querySelector('[data-role="slides"]') as HTMLElement;
    const cards = container.querySelectorAll("[data-slide-id]");
    const anchor = (cards[index + 5] as Element).getBoundingClientRect();
    return anchor.bottom <= container.getBoundingClientRect().bottom + 2;
  }, target);
  expect(nextRowVisible).toBe(true);

  expect(
    consoleMessages.filter(
      (m) => !m.includes("favicon") && !m.includes("crbug.com/981419"),
    ),
  ).toEqual([]);
});
