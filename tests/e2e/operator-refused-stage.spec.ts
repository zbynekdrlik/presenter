/**
 * The stage and the timers from the operator page when the server refuses (#1142): the operator is
 * told, and the page does not claim a change the displays did not get.
 */
import { test, expect, type Page } from "@playwright/test";
import { attachConsoleErrorCollector, useTestServer } from "./support";

test.describe.configure({ timeout: 180_000 });

const app = useTestServer();

/** The browser itself writes a refused request to the console; nothing else may. */
const REFUSED = /Failed to load resource: the server responded with a status of 500/;

let consoleMessages: string[] = [];

test.beforeEach(async ({ page }) => {
  consoleMessages = [];
  attachConsoleErrorCollector(page, consoleMessages);
});

test.afterEach(() => {
  expect(consoleMessages.filter((message) => !REFUSED.test(message))).toEqual([]);
});

async function openOperator(page: Page, view = "") {
  await page.goto(new URL(`/ui/operator${view}`, app.baseURL).toString());
  await page.waitForSelector('body[data-wasm-ready="true"]', { timeout: 30_000 });
}

/** The server says no to `method url`. */
async function refuse(page: Page, url: string, method = "POST") {
  await page.route(url, (route) =>
    route.request().method() === method
      ? route.fulfill({ status: 500, json: { message: "disk je plný" } })
      : route.fallback(),
  );
}

async function expectRefusalSaid(page: Page) {
  const toast = page.locator('[data-role="toast"]');
  await expect(toast).toHaveAttribute("data-visible", "true");
  await expect(toast).toHaveAttribute("data-variant", "error");
  await expect(toast).toContainText("disk je plný");
}

test("a wall that could not be cleared is not said to be cleared", async ({ page }) => {
  await openOperator(page);
  await refuse(page, "**/stage/clear");
  await page.locator('[data-role="clear-slide"]').first().click();
  await expectRefusalSaid(page);
});

test("a slide that could not be shown is said", async ({ page }) => {
  await openOperator(page);
  await page.locator('[data-role="library-item"]').first().click();
  await page.locator('[data-role="presentation-item"]').first().click();
  await refuse(page, "**/stage/state");
  await page.locator('[data-role="slides"] [data-slide-id]').first().click();
  await expectRefusalSaid(page);
});

test("a layout that did not switch is said and the old one stays selected", async ({ page }) => {
  await openOperator(page);
  const select = page.locator('[data-role="stage-layout-select"]').first();
  const shown = await select.inputValue();
  await refuse(page, "**/stage/layout");
  await select.selectOption(shown === "timer" ? "preach" : "timer");
  await expectRefusalSaid(page);
  await expect(select).toHaveValue(shown);
});

test("a timer that did not change is said", async ({ page }) => {
  await openOperator(page, "/timers");
  await refuse(page, "**/timers/command");
  await page.locator('[data-role="preach-start"]').click();
  await expectRefusalSaid(page);
});

test("a switch of Ableton that did not go through is said", async ({ page }) => {
  await openOperator(page);
  await refuse(page, "**/integrations/ableset/settings", "PUT");
  await refuse(page, "**/integrations/ableset/follow");
  for (const role of ["ableset-enable", "ableset-follow"]) {
    const button = page.locator(`[data-role="${role}"]`);
    const shown = (await button.getAttribute("data-state"))!;
    await button.click();
    await expectRefusalSaid(page);
    await expect(button).toHaveAttribute("data-state", shown);
    // The next one is said anew, not left over from this one.
    await expect(page.locator('[data-role="toast"]')).toHaveAttribute("data-visible", "false", { timeout: 15_000 });
  }
});
