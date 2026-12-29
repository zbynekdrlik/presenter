/**
 * #941 — a prepared sermon on a phone. The owner opened a sermon from the
 * operator's Pripravené tab: nothing changed on screen (the slides sat ~1500 px
 * below the list), and once he scrolled to them the page stuck — every touch
 * scroll that started on a slide card moved nothing, up or down, until a reload.
 * Cause: the slide grid was a scroller inside the phone's one scrolling column:
 * with nothing to scroll it never handed the gesture on. Now (#1142) an open
 * presentation lies over the whole lists and its slides are the only scroller.
 */
import { test, expect, type Browser, type CDPSession, type Page } from "@playwright/test";
import {
  attachConsoleErrorCollector,
  PHONE_390,
  useTestServer,
} from "./support";

test.describe.configure({ timeout: 180_000 });

const app = useTestServer();

const role = (page: Page, name: string) => page.locator(`[data-role="${name}"]`);

const json = async <T>(path: string, method = "GET", body?: unknown): Promise<T> => {
  const response = await fetch(`${app.baseURL}${path}`, {
    method,
    headers: body === undefined ? {} : { "content-type": "application/json" },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  expect(response.ok, `${method} ${path}: ${response.status}`).toBeTruthy();
  return (await response.json()) as T;
};

/**
 * SNV's shape: a sermon holding 1Sa 4:1-11 (SEB) = 14 slides, under a list of other presentations.
 * The limit is a hard maximum (#1026, owner 2.12.2026: a verse that does not fit is split), so
 * verses 3, 4 and 10 (over 150 characters) are two slides each: 11 verses + 3 parts.
 */
async function snvLikeData(): Promise<string> {
  // SNV's limit: one slide per verse, a verse over it in parts (#1026).
  const prefs = await fetch(`${app.baseURL}/bible/preferences`, {
    method: "PUT",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ mainTranslation: "slk-seb", characterLimit: 150 }),
  });
  expect(prefs.ok).toBeTruthy();
  for (const name of ["1Sa 4 & Efe 1, 3", "Zd stvrtok", "zbierka", "Zaklady 2", "Zd 25.10", "zaklady 1"]) {
    await json("/bible/presentations", "POST", { name });
  }
  const { id } = await json<{ id: string }>("/bible/sermons", "POST", {
    title: "Kázeň na telefóne",
    serviceDate: "2031-03-09",
    defaultTranslation: "slk-seb",
  });
  const { revision } = await json<{ revision: number }>(`/bible/sermons/${id}`);
  await json(`/bible/sermons/${id}/passages`, "POST", {
    expectedRevision: revision,
    translation: "slk-seb",
    bookCode: "1SA",
    chapter: 4,
    verseStart: 1,
    verseEnd: 11,
  });
  const detail = await json<{ slides: { mainText: string }[] }>(`/bible/sermons/${id}`);
  expect(detail.slides.map((slide) => slide.mainText.split(" ")[0])).toEqual([
    "1.", "2.", "3a.", "3b.", "4a.", "4b.", "5.", "6.", "7.", "8.", "9.", "10a.", "10b.", "11.",
  ]);
  return id;
}

async function openPhoneOperator(browser: Browser) {
  const context = await browser.newContext({ ...PHONE_390, baseURL: app.baseURL });
  const page = await context.newPage();
  const errors: string[] = [];
  attachConsoleErrorCollector(page, errors);
  await page.goto("/ui/operator/bible");
  await page.waitForSelector('body[data-wasm-ready="true"]', { state: "attached", timeout: 30_000 });
  await expect(page.locator("body")).toHaveAttribute("data-shell", "phone");
  return { context, page, errors };
}

/** A real finger drag (touch events through the browser's input pipeline). */
async function drag(cdp: CDPSession, x: number, fromY: number, toY: number) {
  await cdp.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x, y: fromY }] });
  const steps = 20;
  for (let step = 1; step <= steps; step += 1) {
    const y = fromY + ((toY - fromY) * step) / steps;
    await cdp.send("Input.dispatchTouchEvent", { type: "touchMove", touchPoints: [{ x, y }] });
  }
  await cdp.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
}

const slides = (page: Page) => role(page, "slides-column").locator('[data-role="slides"]');

const slidesScroll = (page: Page) => slides(page).evaluate((area) => Math.round(area.scrollTop));

/** Everything around the slides that scrolls too: a second scroller traps the finger (#941). */
const scrollersAround = (page: Page) =>
  slides(page).evaluate((area) => {
    const found: string[] = [];
    for (let at = area.parentElement; at; at = at.parentElement) {
      if (at.scrollHeight > at.clientHeight + 1 && ["auto", "scroll"].includes(getComputedStyle(at).overflowY)) {
        found.push(at.dataset.role ?? at.className);
      }
    }
    return found;
  });

async function openSermon(browser: Browser, id: string) {
  const opened = await openPhoneOperator(browser);
  await opened.page.locator('[data-role="bible-tab"][data-tab="prepared"]').tap();
  await opened.page.locator(`[data-role="presentation-card"][data-presentation-id="${id}"]`).tap();
  await expect(role(opened.page, "slide-card")).toHaveCount(14);
  return opened;
}

test("opening a sermon on a phone lays it over the lists, and back returns to them", async ({
  browser,
}) => {
  const id = await snvLikeData();
  const { context, page, errors } = await openSermon(browser, id);
  const lists = page.locator('[data-view-panel="bible"] [data-role="catalog"]');
  await expect(page.locator("body")).toHaveAttribute("data-prepared", "open");
  await expect(lists).toBeHidden();
  await expect(role(page, "phone-title")).toHaveText("Kázeň na telefóne");
  await expect(role(page, "sermon-badge")).toBeInViewport();
  await expect(role(page, "slide-card").first()).toBeInViewport();
  await page.goBack();
  await expect(lists).toBeVisible();
  await expect(role(page, "slides-column")).toBeHidden();
  // The same presentation again, and back with the key in the bar.
  await page.locator(`[data-role="presentation-card"][data-presentation-id="${id}"]`).tap();
  await expect(role(page, "slide-card").first()).toBeInViewport();
  await role(page, "song-close").tap();
  await expect(lists).toBeVisible();
  expect(errors).toEqual([]);
  await context.close();
  expect((await fetch(`${app.baseURL}/bible/sermons/${id}`, { method: "DELETE" })).status).toBe(204);
});

test("a double tap on a presentation opens it and sends none of its slides; turned upright, Back returns to the lists", async ({
  browser,
}) => {
  const id = await snvLikeData();
  const { context, page, errors } = await openSermon(browser, id);
  const lists = page.locator('[data-view-panel="bible"] [data-role="catalog"]');
  await role(page, "song-close").tap();
  await expect(lists).toBeVisible();
  const sent: string[] = [];
  page.on("request", (request) => {
    if (request.url().includes("/trigger")) sent.push(request.url());
  });
  // Its slides are here already, so the first tap puts them under the finger.
  const card = page.locator(`[data-role="presentation-card"][data-presentation-id="${id}"]`);
  await card.tap({ trial: true });
  const box = (await card.boundingBox())!;
  const [x, y] = [box.x + box.width / 3, box.y + box.height / 2];
  await page.touchscreen.tap(x, y);
  await page.touchscreen.tap(x, y);
  await expect(page.locator("body")).toHaveAttribute("data-prepared", "open");
  await page.waitForTimeout(600);
  expect(sent).toEqual([]);

  // On its side both have room; turned back, it covers the lists again.
  await role(page, "song-close").tap();
  await page.setViewportSize({ width: 844, height: 390 });
  await card.tap();
  await expect(role(page, "slide-card").first()).toBeInViewport();
  await expect(lists).toBeVisible();
  await page.setViewportSize({ width: 390, height: 844 });
  await expect(lists).toBeHidden();
  // Faster than any finger, Back would come before the page knows it was turned.
  await expect.poll(() => page.evaluate(() => Boolean(history.state?.prepared))).toBe(true);
  await page.goBack();
  await expect(lists).toBeVisible();
  await expect(page.locator("body")).toHaveAttribute("data-view", "bible");
  expect(errors).toEqual([]);
  await context.close();
  expect((await fetch(`${app.baseURL}/bible/sermons/${id}`, { method: "DELETE" })).status).toBe(204);
});

test("a finger on a sermon's slides scrolls the page both ways and the page still answers", async ({
  browser,
}) => {
  const id = await snvLikeData();
  const { context, page, errors } = await openSermon(browser, id);
  expect(await scrollersAround(page)).toEqual([]);
  // It comes over the lists from the side: waits until it stands.
  await role(page, "slide-card").first().tap({ trial: true });
  const card = await role(page, "slide-card").first().boundingBox();
  expect(card).not.toBeNull();
  const x = Math.round((card?.x ?? 0) + (card?.width ?? 0) / 2);
  // The finger starts on a card, not in the gap between two.
  const onCard = (y: number) =>
    page.evaluate(
      ([px, py]) => {
        const onIt = (at: number) => document.elementFromPoint(px, at)?.closest('[data-role="slide-card"]');
        return [py, py - 15].find(onIt) ?? 0;
      },
      [x, y],
    );
  const low = await onCard(650);
  expect(low).toBeGreaterThan(0);

  // No long task blocks the page while the finger works (the owner saw a
  // "frozen" page; on SNV it was the scroll trap, never a busy main thread).
  await page.evaluate(() => {
    const seen: number[] = [];
    (window as unknown as { __longTasks: number[] }).__longTasks = seen;
    new PerformanceObserver((list) => {
      for (const entry of list.getEntries()) seen.push(Math.round(entry.duration));
    }).observe({ type: "longtask" });
  });

  // Down through the slides…
  const cdp = await context.newCDPSession(page);
  const before = await slidesScroll(page);
  for (let round = 0; round < 3; round += 1) await drag(cdp, x, low, 250);
  await expect.poll(() => slidesScroll(page)).toBeGreaterThan(before + 600);

  // …and back up, the finger again on a slide card.
  const high = await onCard(265);
  expect(high).toBeGreaterThan(0);
  const down = await slidesScroll(page);
  for (let round = 0; round < 3; round += 1) await drag(cdp, x, high, 650);
  await expect.poll(() => slidesScroll(page)).toBeLessThan(down - 600);

  // The page still answers a tap.
  await role(page, "song-close").tap();
  await expect(page.locator('[data-view-panel="bible"] [data-role="catalog"]')).toBeVisible();
  const longTasks = await page.evaluate(() => (window as unknown as { __longTasks: number[] }).__longTasks);
  expect(longTasks.filter((ms) => ms > 500), "a task over 500 ms blocked the page").toEqual([]);

  expect(errors).toEqual([]);
  await context.close();
  expect((await fetch(`${app.baseURL}/bible/sermons/${id}`, { method: "DELETE" })).status).toBe(204);
});

/** A plain presentation of eight long slides. */
async function longPresentation(name: string): Promise<string> {
  const { id } = await json<{ id: string }>("/bible/presentations", "POST", { name });
  await json(`/bible/presentations/${id}/append`, "POST", {
    slides: Array.from({ length: 8 }, (_, index) => ({
      bibleMain: `${index + 1}. ${"Slovo na stene ".repeat(14)}`,
      bibleTranslation: "",
      bibleMainReference: `Test ${index + 1} (SEB)`,
    })),
  });
  return id;
}

test("an ordinary prepared presentation: slides on screen, one scroller, a finger scrolls", async ({
  browser,
}) => {
  const id = await longPresentation("Dlhá prezentácia");
  const { context, page, errors } = await openPhoneOperator(browser);
  await page.locator('[data-role="bible-tab"][data-tab="prepared"]').tap();
  await page.locator(`[data-role="presentation-card"][data-presentation-id="${id}"]`).tap();
  await expect(role(page, "slide-card")).toHaveCount(8);
  await expect(role(page, "slide-card").first()).toBeInViewport();
  expect(await scrollersAround(page)).toEqual([]);

  const cdp = await context.newCDPSession(page);
  const card = await role(page, "slide-card").first().boundingBox();
  const x = Math.round((card?.x ?? 0) + (card?.width ?? 0) / 2);
  const before = await slidesScroll(page);
  for (let round = 0; round < 3; round += 1) await drag(cdp, x, 650, 250);
  await expect.poll(() => slidesScroll(page)).toBeGreaterThan(before + 600);
  expect(errors).toEqual([]);
  await context.close();
});

/** Two animation frames: a scroll planned for the next frame has landed. */
const twoFrames = (page: Page) =>
  page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));

test("a presentation that comes after the operator left Pripravené does not open over the page", async ({
  browser,
}) => {
  const id = await longPresentation("Pomalá prezentácia");
  // A phone: Naživo tapped while the presentation is still loading.
  const { context, page, errors } = await openPhoneOperator(browser);
  let release: () => void = () => undefined;
  const held = new Promise<void>((resolve) => {
    release = resolve;
  });
  await page.route(`**/bible/presentations/${id}`, async (route) => {
    if (route.request().method() === "GET") await held;
    await route.continue();
  });
  await page.locator('[data-role="bible-tab"][data-tab="prepared"]').tap();
  const answered = page.waitForResponse((response) => response.url().endsWith(`/bible/presentations/${id}`));
  await page.locator(`[data-role="presentation-card"][data-presentation-id="${id}"]`).tap();
  await page.locator('[data-role="bible-tab"][data-tab="live"]').tap();
  await expect(page.locator('[data-role="bible-tab"][data-tab="live"]')).toHaveAttribute("data-active", "true");
  release();
  await answered;
  await twoFrames(page);
  await expect(page.locator("body")).toHaveAttribute("data-prepared", "list");
  await expect(role(page, "console-field")).toBeVisible();
  // Nor when the operator comes back: the list is there, not a presentation.
  await page.locator('[data-role="bible-tab"][data-tab="prepared"]').tap();
  await twoFrames(page);
  await expect(page.locator('[data-bible-panel="prepared"]')).toBeVisible();
  await expect(role(page, "slides-column")).toBeHidden();
  expect(errors).toEqual([]);
  await context.close();
});

/** A tap where the open presentation's first slide stands, 60 ms after it came. */
const tapAsItComes = (page: Page) =>
  page.evaluate(() => {
    const body = document.body;
    delete body.dataset.hit;
    const column = document.querySelector('[data-role="slides-column"]')!;
    const look = () => {
      const card = column.querySelector<HTMLElement>('[data-role="slide-card"]');
      if (body.dataset.prepared !== "open" || !card) return;
      seen.disconnect();
      setTimeout(() => {
        const box = column.getBoundingClientRect();
        const under = document.elementFromPoint(box.left + box.width / 2, box.top + box.height / 2);
        body.dataset.hit = under?.closest<HTMLElement>("[data-role]")?.dataset.role ?? "nothing";
        (under as HTMLElement | null)?.click();
      }, 60);
    };
    const seen = new MutationObserver(look);
    seen.observe(body, { attributes: true, childList: true, subtree: true });
  });

/** Taps the presentation in the list, and once more as its slides come. */
async function doubleTap(page: Page, id: string) {
  const sent: string[] = [];
  page.on("request", (request) => {
    if (request.url().endsWith("/trigger")) sent.push(request.url());
  });
  await tapAsItComes(page);
  await page.locator(`[data-role="presentation-card"][data-presentation-id="${id}"]`).tap();
  await expect(page.locator("body")).toHaveAttribute("data-hit", /.+/);
  await page.waitForTimeout(300);
  expect(sent, "the second tap fell on a slide").toEqual([]);
  await expect(page.locator("body")).toHaveAttribute("data-prepared", "open");
}

test("a page loaded again over an open presentation, or one deleted elsewhere: the next one opens as the first did", async ({
  browser,
}) => {
  const [first, second] = [await longPresentation("Pred načítaním"), await longPresentation("Po načítaní")];
  const { context, page, errors } = await openPhoneOperator(browser);
  const lists = page.locator('[data-view-panel="bible"] [data-role="catalog"]');
  const prepared = page.locator('[data-role="bible-tab"][data-tab="prepared"]');
  await prepared.tap();
  await doubleTap(page, first);
  await page.reload();
  await page.waitForSelector('body[data-wasm-ready="true"]', { state: "attached", timeout: 30_000 });
  await expect(page.locator("body")).toHaveAttribute("data-prepared", "list");
  await prepared.tap();
  await doubleTap(page, second);
  await page.goBack();
  await expect(lists).toBeVisible();
  await expect(page.locator("body")).toHaveAttribute("data-prepared", "list");

  // Deleted for good from a computer while the phone has it open.
  await doubleTap(page, second);
  const at = `${app.baseURL}/bible/presentations/${second}`;
  expect((await fetch(`${at}/archive`, { method: "POST" })).ok).toBeTruthy();
  expect((await fetch(at, { method: "DELETE" })).ok).toBeTruthy();
  await expect(lists).toBeVisible();
  await doubleTap(page, first);
  // Biblia tapped once more leads back to the lists, as Piesne does.
  await page.locator('[data-role="phone-tab"][data-view="bible"]').tap();
  await expect(lists).toBeVisible();
  await expect(page.locator("body")).toHaveAttribute("data-view", "bible");
  expect(errors).toEqual([]);
  await context.close();
});
