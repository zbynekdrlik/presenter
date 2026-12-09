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
  deriveTestConfig,
  refreshDevData,
  startTestServer,
  stopServer,
  type ServerHandle,
} from "./support";
import { expectChapter, favourite, field, finish, openStudy } from "./study-support";

test.describe.configure({ timeout: 180_000 });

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

/** The page's controls that the log cannot name: no `[data-role]` on or above them. */
async function controlsWithoutId(page: Page): Promise<string[]> {
  return page.evaluate(() => {
    const controls =
      'button, a[href], input, select, textarea, summary, [role="button"], [role="tab"], [contenteditable="true"]';
    return [...document.querySelectorAll(controls)]
      .filter((control) => !control.closest("[data-role]"))
      .map((control) => `${control.tagName.toLowerCase()}.${control.className} "${(control.textContent ?? "").trim().slice(0, 30)}"`);
  });
}

const WASM_PAGES = [
  "/ui/operator",
  "/ui/operator/bible",
  "/ui/operator/ai",
  "/ui/tablet",
  "/ui/settings",
  "/ui/stream",
  "/ui/study?t=slk-seb&p=HEB.11",
  "/ui/interpreter",
  "/ui/sepkar",
];

async function newPage(browser: Browser, errors: string[]): Promise<Page> {
  const context = await browser.newContext({ ...DESKTOP, baseURL });
  const page = await context.newPage();
  attachConsoleErrorCollector(page, errors);
  return page;
}

test("every control of every page has a control id for the usage log", async ({ browser }) => {
  const errors: string[] = [];
  const page = await newPage(browser, errors);
  await page.goto("/");
  expect(await controlsWithoutId(page), "/").toEqual([]);
  for (const path of WASM_PAGES) {
    await page.goto(path);
    await page.waitForSelector('body[data-wasm-ready="true"]', { state: "attached", timeout: 30_000 });
    // The lists (library, settings cards, scenes) arrive after the start.
    await page.waitForTimeout(2_000);
    expect(await controlsWithoutId(page), path).toEqual([]);
  }
  // Leave before the operator's pollers log a closed connection.
  await page.goto("about:blank");
  expect(errors).toEqual([]);
  await page.context().close();
});

test("a click, typing and a change show up per control with their kind, days and times", async ({ browser }) => {
  const opened = await openStudy(browser, baseURL, DESKTOP, undefined, undefined, asPerson);
  const { page } = opened;
  const favBefore = (await usageRow(page, "/ui/study", "study-fav"))?.kinds.click ?? 0;
  const fieldBefore = (await usageRow(page, "/ui/study", "study-field"))?.kinds ?? {};

  await favourite(page, "eng-kjv").click();
  await expectChapter(page, "eng-kjv:HEB.11");
  await field(page).click();
  await field(page).pressSequentially("viera");
  await field(page).blur();
  const sent = page.waitForRequest((request) => request.url().endsWith("/ui/usage") && request.method() === "POST");
  await page.evaluate(() => window.dispatchEvent(new Event("pagehide")));
  const batch = (await sent).postData() ?? "";
  expect(batch, "typed text never leaves the browser").not.toContain("viera");

  await expect.poll(async () => (await usageRow(page, "/ui/study", "study-fav"))?.kinds.click ?? 0).toBe(favBefore + 1);
  const fieldRow = await usageRow(page, "/ui/study", "study-field");
  expect(fieldRow, "the field's row").toBeDefined();
  // Five keys are ONE typing run; leaving the field is one change.
  expect(fieldRow!.kinds.input).toBe((fieldBefore.input ?? 0) + 1);
  expect(fieldRow!.kinds.change).toBe((fieldBefore.change ?? 0) + 1);
  expect(fieldRow!.days).toBe(1);
  expect(fieldRow!.firstDay).toBe(fieldRow!.lastDay);
  expect(Date.parse(fieldRow!.lastAt ?? "")).toBeGreaterThan(Date.now() - 10 * 60_000);
  expect(Date.parse(fieldRow!.firstAt ?? "")).toBeLessThanOrEqual(Date.parse(fieldRow!.lastAt ?? ""));
  await finish(opened);
});

test("an automated browser records nothing", async ({ browser }) => {
  const opened = await openStudy(browser, baseURL, DESKTOP);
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
