/**
 * #1142: what a tap on the tablet does and what it says. A verse is sent by one
 * touch, so a touch that was meant for something else must never be one, and a
 * card says what is on the wall also while something fails.
 */
import { test, expect, type Browser, type Locator, type Page } from "@playwright/test";
import { attachConsoleErrorCollector, PHONE_390, useTestServer } from "./support";

test.describe.configure({ timeout: 120_000 });

const app = useTestServer();

const TABLET = { viewport: { width: 1024, height: 768 }, hasTouch: true };
const TRIGGER = "**/bible/presentations/*/slides/*/trigger";

const role = (page: Page | Locator, name: string) => page.locator(`[data-role="${name}"]`);

async function post<T>(path: string, data: unknown): Promise<T> {
  const answer = await fetch(new URL(path, app.baseURL), {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(data),
  });
  expect(answer.ok, `${path} ${answer.status}`).toBe(true);
  const body = await answer.text();
  return (body ? JSON.parse(body) : null) as T;
}

type Slide = { bibleMain: string; bibleTranslation: string; bibleMainReference: string; bibleTranslationReference: string; metadata?: unknown };

/** Verses with their real places, and an empty slide after the first two. */
async function sermon(): Promise<{ id: string; name: string }> {
  const { slides } = await post<{ slides: Slide[] }>("/bible/resolve", {
    mainTranslation: "eng-kjv",
    book: "Psalms",
    bookCode: "PSA",
    chapter: 119,
    verseStart: 1,
    verseEnd: 12,
  });
  const verses = slides.map((slide) => ({ ...slide, metadata: slide.metadata ?? null }));
  expect(verses.length).toBeGreaterThan(2);
  const empty = { bibleMain: "", bibleTranslation: "", bibleMainReference: "", bibleTranslationReference: "", metadata: null };
  const name = `Ťuknutia ${Date.now()}`;
  const { id } = await post<{ id: string }>("/bible/presentations", { name });
  await post(`/bible/presentations/${id}/append`, { slides: [...verses.slice(0, 2), empty, ...verses.slice(2)] });
  return { id, name };
}

interface Opened {
  page: Page;
  id: string;
  name: string;
  errors: string[];
  /** The verses that were sent to the wall. */
  sent: string[];
  finish: () => Promise<void>;
}

async function openTablet(browser: Browser, profile: object, before: (page: Page) => Promise<void> = async () => {}): Promise<Opened> {
  await post("/bible/clear", {});
  const { id, name } = await sermon();
  const context = await browser.newContext({ ...profile, baseURL: app.baseURL });
  const page = await context.newPage();
  const errors: string[] = [];
  attachConsoleErrorCollector(page, errors);
  const sent: string[] = [];
  page.on("request", (request) => {
    const path = new URL(request.url()).pathname;
    if (path.endsWith("/trigger")) sent.push(path);
  });
  await before(page);
  await page.goto("/ui/tablet");
  await page.waitForSelector('body[data-wasm-ready="true"]', { state: "attached", timeout: 30_000 });
  const finish = async () => {
    expect(errors).toEqual([]);
    await context.close();
  };
  return { page, id, name, errors, sent, finish };
}

async function openSermon(page: Page, id: string): Promise<Locator> {
  await page.locator(`[data-role="presentation-button"][data-presentation-id="${id}"]`).tap();
  const cards = role(page, "tablet-slide");
  await expect(cards.first()).toBeVisible();
  return cards;
}

async function centre(of: Locator): Promise<{ x: number; y: number }> {
  const box = (await of.boundingBox())!;
  return { x: box.x + box.width / 2, y: box.y + box.height / 2 };
}

/** Two taps by a finger that is slow: the second one is still down when the
 *  moment without taps is over. */
async function slowDoubleTap(page: Page, at: { x: number; y: number }): Promise<void> {
  const touch = await page.context().newCDPSession(page);
  for (const held of [60, 300]) {
    await touch.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x: at.x, y: at.y }] });
    await page.waitForTimeout(held);
    await touch.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
    await page.waitForTimeout(150);
  }
  await touch.detach();
}

/** A place where a verse lies and the open menu does not, and which verse it is. */
async function besideTheMenu(page: Page): Promise<{ x: number; y: number; slide: string }> {
  const place = await page.evaluate(() => {
    for (let y = window.innerHeight - 10; y > 0; y -= 6) {
      const here = document.elementsFromPoint(24, y);
      const slide = here.map((one) => one.closest('[data-role="tablet-slide"]')).find(Boolean);
      const isMenu = here.some((one) => one.closest('[data-role="info-popover"]'));
      if (slide && !isMenu) return { x: 24, y, slide: slide.getAttribute("data-slide-id")! };
    }
    return null;
  });
  expect(place, "a verse beside the menu").not.toBeNull();
  return place!;
}

/** The verse that lies under this place of the page, if any. */
const under = (page: Page, at: { x: number; y: number }) =>
  page.evaluate(({ x, y }) => document.elementsFromPoint(x, y).some((one) => one.closest('[data-role="tablet-slide"]')), at);

const state = (card: Locator) => role(card, "slide-state");

/** "Viac" is open, and the moment in which no tap counts is over. */
async function openMore(page: Page): Promise<Locator> {
  const more = role(page, "info-popover");
  await role(page, "info-button").tap();
  await expect(more).toBeVisible();
  await expect(role(page, "tap-shield")).toBeHidden();
  return more;
}

/** The live line, which the test can cut and speak into. */
interface Line {
  isCut: boolean;
  say: (message: object) => void;
}

async function holdLine(page: Page): Promise<Line> {
  const line: Line = { isCut: false, say: () => {} };
  await page.routeWebSocket(/\/live\/ws/, (ws) => {
    const end = () => void ws.close({ code: 4000, reason: "cut" });
    if (line.isCut) return end();
    const upstream = ws.connectToServer();
    line.say = (message) => ws.send(JSON.stringify(message));
    upstream.onMessage((message) => (line.isCut ? end() : ws.send(message)));
  });
  return line;
}

for (const [shell, profile] of [["tablet", TABLET], ["phone", PHONE_390]] as const) {
  test(`a tap beside the open "Viac" only closes it (${shell})`, async ({ browser }) => {
    const { page, id, sent, finish } = await openTablet(browser, { ...profile, hasTouch: true });
    await openSermon(page, id);
    const more = await openMore(page);
    const at = await besideTheMenu(page);
    // A double tap, as somebody does who is not sure that the first one was felt.
    await page.touchscreen.tap(at.x, at.y);
    await expect(more).toBeHidden();
    await page.touchscreen.tap(at.x, at.y);
    await page.waitForTimeout(700);
    expect(sent).toEqual([]);
    // From then on the verses are taps' again.
    await page.touchscreen.tap(at.x, at.y);
    await expect(state(page.locator(`[data-slide-id="${at.slide}"]`))).toHaveText("na stene");
    await finish();
  });

  test(`a slow double tap beside the open "Viac" sends no verse (${shell})`, async ({ browser }) => {
    const { page, id, sent, finish } = await openTablet(browser, { ...profile, hasTouch: true });
    await openSermon(page, id);
    const more = await openMore(page);
    await slowDoubleTap(page, await besideTheMenu(page));
    await expect(more).toBeHidden();
    await page.waitForTimeout(500);
    expect(sent).toEqual([]);
    await finish();
  });

  test(`the second tap of a double tap on a presentation sends no verse (${shell})`, async ({ browser }) => {
    const { page, id, sent, finish } = await openTablet(browser, { ...profile, hasTouch: true });
    const row = page.locator(`[data-role="presentation-button"][data-presentation-id="${id}"]`);
    // Open it once, so that its slides are there at once the second time.
    const cards = await openSermon(page, id);
    await page.waitForTimeout(500);
    await role(page, "sidebar-toggle").tap();
    await expect(row).toBeVisible();
    await page.waitForTimeout(500);
    const { x, y } = await centre(row);
    await page.touchscreen.tap(x, y);
    await expect(row).toBeHidden();
    await expect(cards.first()).toBeVisible();
    await page.touchscreen.tap(x, y);
    await page.waitForTimeout(700);
    expect(await under(page, { x, y }), "a verse is where the row was").toBe(true);
    expect(sent).toEqual([]);
    await finish();
  });
}

test('a mouse closes "Viac" beside it too, and "Zmazať" works while it is open', async ({ browser }) => {
  const { page, id, sent, finish } = await openTablet(browser, TABLET);
  const cards = await openSermon(page, id);
  await cards.nth(1).tap();
  await expect(state(cards.nth(1))).toHaveText("na stene");
  const more = await openMore(page);
  const at = await besideTheMenu(page);
  await page.mouse.click(at.x, at.y, { delay: 80 });
  await expect(more).toBeHidden();
  await openMore(page);
  await role(page, "clear-bible").tap();
  await expect(state(cards.nth(1))).toHaveText("");
  await expect(more).toBeHidden();
  expect(sent).toHaveLength(1);
  await finish();
});

test('the second tap of a double tap on "Načítať znova" sends no verse', async ({ browser }) => {
  const { page, id, sent, finish } = await openTablet(browser, TABLET);
  await openSermon(page, id);
  await openMore(page);
  const { x, y } = await centre(role(page, "tablet-reload"));
  expect(await under(page, { x, y }), "a verse lies under the key").toBe(true);
  // The page stays for a while on a slow network.
  await page.route("**/ui/tablet", async (route) => {
    await new Promise((resolve) => setTimeout(resolve, 1_200));
    await route.continue();
  });
  const loaded = page.waitForEvent("load");
  await page.touchscreen.tap(x, y);
  await page.waitForTimeout(150);
  await page.touchscreen.tap(x, y);
  // Nothing seems to happen, so he taps once more.
  await page.waitForTimeout(600);
  await page.touchscreen.tap(x, y);
  await loaded;
  expect(sent).toEqual([]);
  await finish();
});

test("the message about a tap that failed goes away with a tap on it, and sends nothing", async ({ browser }) => {
  const { page, id, sent } = await openTablet(browser, { ...PHONE_390, hasTouch: true });
  const cards = await openSermon(page, id);
  await page.route(TRIGGER, (route) => route.fulfill({ status: 404, contentType: "application/json", body: '{"message":"x"}' }));
  await cards.nth(0).tap();
  const toast = role(page, "toast");
  await expect(toast).toHaveAttribute("data-variant", "error");
  const at = await centre(toast);
  expect(await under(page, at), "a verse lies under the message").toBe(true);
  await page.touchscreen.tap(at.x, at.y);
  await expect(toast).toHaveAttribute("data-visible", "false");
  await page.waitForTimeout(500);
  expect(sent).toHaveLength(1);
  await page.context().close();
});

test("without the live line only the verse tapped last is on the wall", async ({ browser }) => {
  let line!: Line;
  const { page, id, finish } = await openTablet(browser, TABLET, async (tablet) => {
    line = await holdLine(tablet);
  });
  const cards = await openSermon(page, id);
  await cards.nth(0).tap();
  await expect(state(cards.nth(0))).toHaveText("na stene");
  await expect(role(page, "clear-bible")).toHaveClass(/is-shown/);

  line.isCut = true;
  // The server says something every 1.5 s; the first word of it ends the line.
  await page.waitForTimeout(2_500);
  await cards.nth(1).tap();
  await expect(state(cards.nth(1))).toHaveText("na stene");
  await expect(state(cards.nth(0))).toHaveText("");
  await expect(page.locator(".tablet-slide.is-active")).toHaveCount(1);

  // An empty slide takes the verse away, and there is nothing left to clear.
  await cards.nth(2).tap();
  await expect(state(cards.nth(2))).toHaveText("na stene");
  await expect(page.locator(".tablet-slide.is-active")).toHaveCount(1);
  await expect(role(page, "clear-bible")).not.toHaveClass(/is-shown/);

  // The line comes back and says once more that no verse is on: the empty slide is.
  line.isCut = false;
  const spoken = page.waitForEvent("websocket", { timeout: 20_000 }).catch(() => null);
  await spoken;
  await page.waitForTimeout(12_000);
  await expect(state(cards.nth(2))).toHaveText("na stene");
  await finish();
});

test("an empty slide on the wall stays empty when another presentation is opened", async ({ browser }) => {
  const other = await sermon();
  const { page, id, finish } = await openTablet(browser, TABLET);
  const cards = await openSermon(page, id);
  await cards.nth(2).tap();
  await expect(state(cards.nth(2))).toHaveText("na stene");
  await expect(role(page, "clear-bible")).not.toHaveClass(/is-shown/);
  await role(page, "sidebar-toggle").tap();
  await openSermon(page, other.id);
  await expect(role(page, "context-title")).toContainText(other.name);
  await expect(role(page, "clear-bible")).not.toHaveClass(/is-shown/);
  await finish();
});

test("an empty slide is known to be empty also while the slides are read again", async ({ browser }) => {
  let line!: Line;
  const { page, id, finish } = await openTablet(browser, TABLET, async (tablet) => {
    line = await holdLine(tablet);
  });
  const cards = await openSermon(page, id);
  // After a cut nothing that was read before is trusted, and the answer takes long.
  let asked = () => {};
  const isAsked = new Promise<void>((resolve) => (asked = resolve));
  await page.route(`**/bible/presentations/${id}`, async (route) => {
    asked();
    await new Promise((resolve) => setTimeout(resolve, 6_000));
    await route.continue().catch(() => {});
  });
  line.isCut = true;
  await page.waitForTimeout(2_500);
  line.isCut = false;
  await isAsked;
  await cards.nth(2).tap();
  await expect(state(cards.nth(2))).toHaveText("na stene");
  await expect(role(page, "clear-bible")).not.toHaveClass(/is-shown/);
  await page.waitForTimeout(6_500);
  await expect(role(page, "clear-bible")).not.toHaveClass(/is-shown/);
  await page.unrouteAll({ behavior: "ignoreErrors" });
  await finish();
});

test("a tap that lost against another device leaves no old verse marked", async ({ browser }) => {
  let line!: Line;
  const { page, id, finish } = await openTablet(browser, TABLET, async (tablet) => {
    line = await holdLine(tablet);
  });
  const cards = await openSermon(page, id);
  await cards.nth(1).tap();
  await expect(state(cards.nth(1))).toHaveText("na stene");
  line.isCut = true;
  await page.waitForTimeout(2_500);
  // The server knows of a newer change by somebody else.
  await page.route(TRIGGER, async (route) => {
    const answer = await route.fetch({ url: `${app.baseURL}/bible/wall`, method: "GET", postData: undefined });
    const { serverId, now } = await answer.json();
    const change = { changedAt: now, otherChangedAt: now };
    await route.fulfill({ json: { applied: false, refusal: "superseded", serverId, now: now + 1, ...change } });
  });
  await cards.nth(0).tap();
  await expect(role(page, "toast")).toContainText("medzitým ju zmenilo iné zariadenie");
  await expect(page.locator(".tablet-slide.is-active")).toHaveCount(0);
  await expect(role(page, "clear-bible")).not.toHaveClass(/is-shown/);
  await page.unroute(TRIGGER);
  await finish();
});

for (const [width, height] of [[1024, 768], [844, 390], [768, 1024], [390, 844], [320, 568]] as const) {
  test(`nothing in the bar lies over the sermon's time without a line (${width})`, async ({ browser }) => {
    let line!: Line;
    const { page, id, finish } = await openTablet(browser, { viewport: { width, height }, hasTouch: true }, async (tablet) => {
      line = await holdLine(tablet);
    });
    await openSermon(page, id);
    const overview = (await (await fetch(new URL("/timers/overview", app.baseURL))).json()) as object;
    line.say({ type: "timers", overview: { ...overview, preachTimer: { state: "running", secondsElapsed: 3_725, limitSeconds: 3_600 } } });
    // Before the server's own next word, which would say the real time.
    line.isCut = true;
    await expect(role(page, "timer-elapsed")).toHaveText("1:02:05");
    await expect(role(page, "network-indicator")).toHaveText("bez spojenia", { timeout: 25_000 });
    await expect(role(page, "timer-state")).toHaveText("naposledy");
    const boxes: Record<string, { x: number; y: number; width: number; height: number }> = {};
    for (const name of ["sidebar-toggle", "timer-clock", "timer-elapsed", "timer-state", "network-indicator", "clear-bible", "info-button"]) {
      boxes[name] = (await role(page, name).boundingBox())!;
      expect(boxes[name].x + boxes[name].width, `${name} is on the screen`).toBeLessThanOrEqual(width);
    }
    const names = Object.keys(boxes);
    const over = names.flatMap((one, i) =>
      names.slice(i + 1).filter((two) => {
        const [a, b] = [boxes[one], boxes[two]];
        const across = Math.min(a.x + a.width, b.x + b.width) - Math.max(a.x, b.x);
        const down = Math.min(a.y + a.height, b.y + b.height) - Math.max(a.y, b.y);
        return across > 1 && down > 1;
      }).map((two) => `${one} + ${two}`),
    );
    expect(over).toEqual([]);
    await finish();
  });
}

test("a second tap that fails does not deny the verse that is on the wall", async ({ browser }) => {
  const { page, id, finish } = await openTablet(browser, TABLET);
  const cards = await openSermon(page, id);
  await cards.nth(1).tap();
  await expect(state(cards.nth(1))).toHaveText("na stene");
  // What the server refuses ends the tap at once.
  await page.route(TRIGGER, (route) => route.fulfill({ status: 404, contentType: "application/json", body: '{"message":"x"}' }));
  await cards.nth(1).tap();
  await expect(role(page, "toast")).toHaveAttribute("data-variant", "error");
  await expect(role(page, "toast")).toContainText("Ťuknutie neprešlo");
  await expect(state(cards.nth(1))).toHaveText("na stene");
  await expect(cards.nth(1)).toHaveClass(/is-active/);
  // Another verse that fails is not there.
  await cards.nth(0).tap();
  await expect(state(cards.nth(0))).toHaveText("nie je na stene");
  await expect(role(page, "toast")).toContainText("Nie je na stene");
  await expect(state(cards.nth(1))).toHaveText("na stene");
  await page.context().unrouteAll({ behavior: "ignoreErrors" });
  await page.close();
});

test('"Zmazať" is red with a verse on the wall, also over the colours of the sermon\'s time', async ({ browser }) => {
  const { page, id, finish } = await openTablet(browser, TABLET);
  const cards = await openSermon(page, id);
  const clear = role(page, "clear-bible");
  const ground = () => clear.evaluate((key) => getComputedStyle(key).backgroundColor);
  await post("/timers/command", { command: "reset_preach" });
  await post("/timers/command", { command: "set_preach_limit", seconds: 3_600 });
  await post("/timers/command", { command: "start_preach" });
  await expect(role(page, "timer-bar")).toHaveAttribute("data-zone", "green");
  const quiet = "rgba(0, 0, 0, 0.35)";
  await expect.poll(ground).toBe(quiet);
  await cards.nth(0).tap();
  await expect(state(cards.nth(0))).toHaveText("na stene");
  await expect.poll(ground).toBe("rgb(227, 29, 45)");
  // With a mouse over it as well.
  await clear.hover();
  await expect.poll(ground).toBe("rgb(227, 29, 45)");
  await clear.tap();
  await expect(clear).not.toHaveClass(/is-shown/);
  await page.mouse.move(400, 500);
  await expect.poll(ground).toBe(quiet);
  await post("/timers/command", { command: "reset_preach" });
  await finish();
});

test("a list that could not be read does not say that nothing is prepared", async ({ browser }) => {
  let fails = true;
  const { page, id, errors } = await openTablet(browser, TABLET, async (tablet) => {
    await tablet.route(/\/bible\/presentations(\?|$)/, (route) => (fails ? route.abort() : route.continue()));
    await tablet.route(/\/bible\/presentations\/[0-9a-f-]+$/, (route) => (fails ? route.abort() : route.continue()));
  });
  const list = role(page, "presentation-list");
  await expect(list).toHaveText("Zoznam sa nepodarilo načítať, skúšam to znova.");
  fails = false;
  // The page looks again every 10 s by itself.
  const row = page.locator(`[data-role="presentation-button"][data-presentation-id="${id}"]`);
  await expect(row).toBeVisible({ timeout: 15_000 });
  fails = true;
  await row.tap();
  await expect(role(page, "slides")).toHaveText("Slajdy sa nepodarilo načítať, skúšam to znova.");
  await expect(role(page, "toast")).toHaveText("Načítanie prezentácie zlyhalo: server neodpovedá");
  // Another one that is only on its way did not fail.
  const other = await sermon();
  const next = page.locator(`[data-role="presentation-button"][data-presentation-id="${other.id}"]`);
  await page.route(`**/bible/presentations/${id}`, (route) => route.abort());
  fails = false;
  await role(page, "sidebar-toggle").tap();
  await expect(next).toBeVisible({ timeout: 15_000 });
  let answer = () => {};
  await page.route(`**/bible/presentations/${other.id}`, async (route) => {
    await new Promise<void>((resolve) => (answer = resolve));
    await route.continue();
  });
  await expect(role(page, "slides")).toHaveText("Slajdy sa nepodarilo načítať, skúšam to znova.");
  await next.tap();
  await expect(role(page, "slides")).toHaveText("Načítavam…");
  answer();
  await expect(role(page, "tablet-slide").first()).toBeVisible({ timeout: 15_000 });
  expect(errors.filter((text) => !text.includes("net::ERR_FAILED"))).toEqual([]);
  await page.context().close();
});
