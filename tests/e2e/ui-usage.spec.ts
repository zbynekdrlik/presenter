/**
 * #1061 (fleet rule airuleset#1450) — the GUI's usage log, extended from #913.
 * Every control is recorded by the generic listeners (`state/ui_usage.rs`,
 * the home page's inline script) under its `data-role`, with its action kind;
 * `GET /ui/usage` reads per control the count, the distinct days, the first and
 * last use and the count per kind. An automated browser (`navigator.webdriver`,
 * every Playwright run, the post-deploy checks on the sites) records nothing,
 * so the tests that count play a person with an init script.
 */
import { test, expect, type Browser, type Page } from "@playwright/test";
import {
  attachConsoleErrorCollector,
  PHONE_390,
  useTestServer,
} from "./support";
import { expectChapter, favourite, field, finish, openStudy } from "./study-support";

test.describe.configure({ timeout: 180_000 });

const app = useTestServer();

interface UsageRow {
  page: string;
  shell: string;
  role: string;
  count: number;
  days: number;
  firstDay: string;
  lastDay: string;
  firstAt: string | null;
  lastAt: string | null;
  kinds: Record<string, number>;
}

const DESKTOP = { viewport: { width: 1280, height: 900 } };

/** This browser plays a person: the usage log is installed. */
const asPerson = (page: Page): Promise<void> =>
  page.addInitScript(() => Object.defineProperty(navigator, "webdriver", { get: () => false }));

async function usageRow(page: Page, path: string, role: string): Promise<UsageRow | undefined> {
  const read = (await (await page.request.get("/ui/usage?days=7")).json()) as { rows: UsageRow[] };
  return read.rows.find((row) => row.page === path && row.role === role);
}

const CONTROLS =
  'button, a[href], input, select, textarea, summary, [role="button"], [role="tab"], [contenteditable="true"]';

/**
 * The page's controls without an id of their OWN: a control inside a row or a
 * panel with a `data-role` would be counted as that row, so two buttons of one
 * row could never be told apart.
 */
async function controlsWithoutId(page: Page): Promise<string[]> {
  return page.evaluate((controls) => {
    return [...document.querySelectorAll(controls)]
      .filter((control) => !control.hasAttribute("data-role"))
      .map((control) => {
        const text = (control.getAttribute("aria-label") ?? control.textContent ?? "").trim().slice(0, 30);
        return `${control.tagName.toLowerCase()}.${String(control.className).split(" ")[0]} "${text}"`;
      });
  }, CONTROLS);
}

/** Waits until the page's controls stopped coming (lists load after the start). */
async function controlsSettled(page: Page): Promise<void> {
  let last = -1;
  await expect
    .poll(
      async () => {
        const now = await page.locator(CONTROLS).count();
        const same = now === last && now > 0;
        last = now;
        return same;
      },
      { intervals: [500, 1_000, 1_000], timeout: 20_000 },
    )
    .toBe(true);
}

const WASM_PAGES = [
  "/ui/operator",
  "/ui/operator/bible",
  "/ui/operator/ai",
  "/ui/tablet",
  "/ui/settings",
  "/ui/stream",
  "/ui/study?t=slk-seb&p=HEB.11",
  // #1067: the reading plan's list and a day.
  "/ui/study?view=plan&t=slk-seb",
  "/ui/study?view=plan&t=slk-seb&day=1",
  // #1070: a bookmark folder's reading view.
  "/ui/study?view=folder&t=slk-seb",
  "/ui/interpreter",
  "/ui/sepkar",
];

async function newPage(browser: Browser, errors: string[], profile: object = DESKTOP): Promise<Page> {
  const context = await browser.newContext({ ...profile, baseURL: app.baseURL });
  const page = await context.newPage();
  attachConsoleErrorCollector(page, errors);
  return page;
}

for (const [shell, profile] of [
  ["desktop", DESKTOP],
  ["phone", PHONE_390],
] as const) {
  test(`every control of every page has its own control id for the usage log (${shell})`, async ({ browser }) => {
    const errors: string[] = [];
    const page = await newPage(browser, errors, profile);
    await page.goto("/");
    expect(await controlsWithoutId(page), "/").toEqual([]);
    for (const path of WASM_PAGES) {
      await page.goto(path);
      await page.waitForSelector('body[data-wasm-ready="true"]', { state: "attached", timeout: 30_000 });
      await controlsSettled(page);
      expect(await controlsWithoutId(page), path).toEqual([]);
    }
    // Leave before the operator's pollers log a closed connection.
    await page.goto("about:blank");
    expect(errors).toEqual([]);
    await page.context().close();
  });
}

test("a click and a typing run show up per control with their kind, days and times", async ({ browser }) => {
  const opened = await openStudy(browser, app.baseURL, DESKTOP, undefined, undefined, asPerson);
  const { page } = opened;
  const favBefore = (await usageRow(page, "/ui/study", "study-fav"))?.kinds.click ?? 0;
  const fieldBefore = (await usageRow(page, "/ui/study", "study-field"))?.kinds ?? {};

  await favourite(page, "eng-kjv").click();
  await expectChapter(page, "eng-kjv:HEB.11");
  await field(page).click();
  await field(page).pressSequentially("viera");
  await field(page).blur();
  await field(page).click();
  await field(page).pressSequentially(" a");
  const sent = page.waitForRequest((request) => request.url().endsWith("/ui/usage") && request.method() === "POST");
  await page.evaluate(() => window.dispatchEvent(new Event("pagehide")));
  const batch = (await sent).postData() ?? "";
  expect(batch, "typed text never leaves the browser").not.toContain("viera");

  await expect.poll(async () => (await usageRow(page, "/ui/study", "study-fav"))?.kinds.click ?? 0).toBe(favBefore + 1);
  const fieldRow = await usageRow(page, "/ui/study", "study-field");
  expect(fieldRow, "the field's row").toBeDefined();
  // Five keys are ONE typing run, the second visit another; the field's click
  // and its change are the same gesture and count nothing of their own.
  expect(fieldRow!.kinds.input).toBe((fieldBefore.input ?? 0) + 2);
  expect(fieldRow!.kinds.click ?? 0).toBe(fieldBefore.click ?? 0);
  expect(fieldRow!.kinds.change ?? 0).toBe(fieldBefore.change ?? 0);
  expect(fieldRow!.days).toBe(1);
  expect(fieldRow!.firstDay).toBe(fieldRow!.lastDay);
  expect(Date.parse(fieldRow!.lastAt ?? "")).toBeGreaterThan(Date.now() - 10 * 60_000);
  expect(Date.parse(fieldRow!.firstAt ?? "")).toBeLessThanOrEqual(Date.parse(fieldRow!.lastAt ?? ""));
  await finish(opened);
});

test("a tap on the words of a button is a use of the button", async ({ browser }) => {
  const errors: string[] = [];
  const page = await newPage(browser, errors);
  await asPerson(page);
  await page.goto("/ui/tablet");
  await page.waitForSelector('body[data-wasm-ready="true"]', { state: "attached", timeout: 30_000 });
  const clicks = async (role: string) => (await usageRow(page, "/ui/tablet", role))?.kinds.click ?? 0;
  const [toggles, titles] = [await clicks("sidebar-toggle"), await clicks("context-title")];
  await page.locator('[data-role="context-title"]').click();
  await page.evaluate(() => window.dispatchEvent(new Event("pagehide")));
  await expect.poll(() => clicks("sidebar-toggle")).toBe(toggles + 1);
  expect(await clicks("context-title")).toBe(titles);
  expect(errors).toEqual([]);
  await page.context().close();
});

test("a pick in a select is one change", async ({ browser }) => {
  const errors: string[] = [];
  const page = await newPage(browser, errors);
  await asPerson(page);
  await page.goto("/ui/operator");
  await page.waitForSelector('body[data-wasm-ready="true"]', { state: "attached", timeout: 30_000 });
  const select = page.locator('[data-role="stage-layout-select"]');
  await expect(select.locator('option[value="api-ambient"]')).toHaveCount(1, { timeout: 15_000 });
  const before = (await usageRow(page, "/ui/operator", "stage-layout-select"))?.kinds ?? {};
  const original = await select.inputValue();
  await select.click();
  await select.selectOption("api-ambient");
  await select.selectOption(original);
  await page.evaluate(() => window.dispatchEvent(new Event("pagehide")));
  await expect
    .poll(async () => (await usageRow(page, "/ui/operator", "stage-layout-select"))?.kinds.change ?? 0)
    .toBe((before.change ?? 0) + 2);
  expect((await usageRow(page, "/ui/operator", "stage-layout-select"))?.kinds.click ?? 0).toBe(before.click ?? 0);
  await page.goto("about:blank");
  expect(errors).toEqual([]);
  await page.context().close();
});

test("an automated browser records nothing", async ({ browser }) => {
  const opened = await openStudy(browser, app.baseURL, DESKTOP);
  const { page } = opened;
  const posts: string[] = [];
  page.on("request", (request) => {
    if (request.url().endsWith("/ui/usage") && request.method() === "POST") posts.push(request.url());
  });
  await favourite(page, "eng-kjv").click();
  await expectChapter(page, "eng-kjv:HEB.11");
  await page.evaluate(() => window.dispatchEvent(new Event("pagehide")));
  // A beacon would have left by now: the usage log sends on pagehide at once.
  await page.evaluate(() => new Promise((resolve) => setTimeout(resolve, 1_000)));
  expect(posts).toEqual([]);
  // The home page's script too.
  await page.goto("/");
  await page.locator('a[data-role="home-ui-tablet"]').click();
  await page.waitForSelector('body[data-wasm-ready="true"]', { state: "attached", timeout: 30_000 });
  expect(posts).toEqual([]);
  opened.wallRequests.splice(0);
  await page.goto("about:blank");
  await finish(opened);
});

test("a tile of the home page is counted", async ({ browser }) => {
  const errors: string[] = [];
  const page = await newPage(browser, errors);
  await asPerson(page);
  await page.goto("/");
  const before = (await usageRow(page, "/", "home-ui-tablet"))?.count ?? 0;
  const sent = page.waitForRequest((request) => request.url().endsWith("/ui/usage") && request.method() === "POST");
  await page.locator('a[data-role="home-ui-tablet"]').click();
  expect(JSON.parse((await sent).postData() ?? "[]")).toEqual([
    { page: "/", shell: "desktop", role: "home-ui-tablet", kind: "click", count: 1 },
  ]);
  await page.waitForSelector('body[data-wasm-ready="true"]', { state: "attached", timeout: 30_000 });
  await expect.poll(async () => (await usageRow(page, "/", "home-ui-tablet"))?.count ?? 0).toBe(before + 1);
  expect((await usageRow(page, "/", "home-ui-tablet"))?.kinds).toEqual({ click: before + 1 });
  await page.goto("about:blank");
  expect(errors).toEqual([]);
  await page.context().close();
});
