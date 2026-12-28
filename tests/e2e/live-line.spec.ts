/**
 * The page's line to the server (#1142, step 7): how it is opened again, and
 * that what a page read by itself does not stay old behind it. What each page
 * shows after a lost connection is in `lost-connection.spec.ts`.
 */
import { test, expect, type Page, type WebSocketRoute } from "@playwright/test";
import { routeLive } from "./live-line";
import { attachConsoleErrorCollector, openView, useTestServer } from "./support";

test.describe.configure({ timeout: 120_000 });

const app = useTestServer();
const LIVE = /\/live\/ws/;

const ready = (page: Page) =>
  page.waitForSelector('body[data-wasm-ready="true"]', { state: "attached", timeout: 30_000 });

/** A TV with a busy browser, or behind a slow network. */
test("a display whose socket opens slowly says who it is once", async ({ page }) => {
  const errors: string[] = [];
  attachConsoleErrorCollector(page, errors);
  const said: string[] = [];
  await page.routeWebSocket(LIVE, async (ws: WebSocketRoute) => {
    await new Promise((opens) => setTimeout(opens, 1_300));
    const server = ws.connectToServer();
    ws.onMessage((message) => {
      said.push((JSON.parse(message.toString()) as { type: string }).type);
      server.send(message);
    });
  });
  await page.goto(new URL("/stage", app.baseURL).toString());
  await ready(page);
  // It answers the server's pulse, so the first thing it said is through.
  await expect.poll(() => said.filter((type) => type === "stage_heartbeat_ack").length, { timeout: 20_000 }).toBeGreaterThan(1);
  expect(said.filter((type) => type === "stage_presence")).toHaveLength(1);
  expect(errors).toEqual([]);
});

const COMES_BACK: [string, () => void][] = [
  ["the device has a network again", () => window.dispatchEvent(new Event("online"))],
  [
    "the page is seen again after a long time",
    () => {
      const [turn, now] = [new Event("visibilitychange"), Date.now];
      Object.defineProperty(document, "hidden", { configurable: true, get: () => true });
      document.dispatchEvent(turn);
      Date.now = () => now() + 31_000;
      Object.defineProperty(document, "hidden", { configurable: true, get: () => false });
      document.dispatchEvent(turn);
    },
  ],
];

for (const [sign, comesBack] of COMES_BACK) {
  test(`a page that waits for its next try connects at once when ${sign}`, async ({ page }) => {
    const errors: string[] = [];
    attachConsoleErrorCollector(page, errors);
    let [refuses, tries, heard] = [true, 0, 0];
    await page.routeWebSocket(LIVE, (ws: WebSocketRoute) => {
      tries += 1;
      if (refuses) return void ws.close({ code: 4000, reason: "restart" });
      ws.connectToServer().onMessage((told) => {
        heard += 1;
        ws.send(told);
      });
    });
    await page.goto(new URL("/ui/tablet", app.baseURL).toString());
    await ready(page);
    // After 1, 2 and 4 s; the next one would come after 8 s more.
    await expect.poll(() => tries, { timeout: 20_000 }).toBe(4);
    refuses = false;
    await page.evaluate(comesBack);
    await expect.poll(() => tries, { timeout: 2_000 }).toBe(5);
    await expect.poll(() => heard, { timeout: 5_000 }).toBeGreaterThan(0);
    expect(errors).toEqual([]);
  });
}

/** The server tells a slow page only the newest picture, so a layout that was
 *  chosen and taken back in between is never told. */
test("the select shows the layout that is on when the page was told of none in between", async ({ page, request }) => {
  const errors: string[] = [];
  attachConsoleErrorCollector(page, errors);
  const choose = (code: string) => request.post(new URL("/stage/layout", app.baseURL).toString(), { data: { code } });
  expect((await choose("worship-snv")).ok()).toBe(true);
  let jumps = false;
  await page.routeWebSocket(LIVE, (ws: WebSocketRoute) => {
    ws.connectToServer().onMessage((told) => {
      const { type } = JSON.parse(told.toString()) as { type: string };
      if (!jumps || type !== "stage_layout") ws.send(told);
    });
  });
  await page.goto(new URL("/ui/operator", app.baseURL).toString());
  const select = page.locator('[data-role="stage-layout-select"]').first();
  await expect(select).toHaveValue("worship-snv", { timeout: 30_000 });
  jumps = true;
  const taken = page.waitForResponse((response) => response.url().includes("/stage/layout"));
  await select.selectOption("timer");
  expect((await taken).ok()).toBe(true);
  await expect(select).toHaveValue("timer");
  expect((await choose("worship-snv")).ok()).toBe(true);
  await expect(select).toHaveValue("worship-snv", { timeout: 15_000 });
  expect(errors).toEqual([]);
});

test("the hint about the missing layer comes with the next line when it could not be read", async ({ page }) => {
  const line = await routeLive(page, "operator");
  let isDown = true;
  await page.route(/\/stream\/api\/outputs\/stream\/def(\?.*)?$/, (route) => (isDown ? route.abort() : route.continue()));
  await page.goto(new URL("/ui/operator", app.baseURL).toString());
  await ready(page);
  const refused = page.waitForEvent("requestfailed");
  await openView(page, "menovky");
  await refused;
  const hint = page.locator('[data-role="operator-nameplates-no-layer"]');
  await expect(hint).toHaveCount(0);
  isDown = false;
  await line.routes[line.routes.length - 1].close({ code: 4000, reason: "restart" });
  await expect(hint).toBeVisible({ timeout: 15_000 });
});
