/**
 * #1076: the AI chat keeps one conversation per BROWSER.
 *
 * On SNV (13.12.2026) two people prepared Bible presentations with the AI at
 * the same time; the chat was ONE server-wide conversation, so each saw the
 * other's turns and the model updated the wrong presentation. Two separate
 * browser contexts (two people) now each see only their own history, also
 * after a reload.
 *
 * The test server has no AI backend (dead loopback): a sent message ends in the
 * "failed to reach AI API" error, but the user's turn is still stored in that
 * browser's conversation — which is exactly what the history shows.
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

let serverHandle: ServerHandle | undefined;
let baseURL: string;

test.describe.configure({ timeout: 180_000 });

test.beforeAll(async ({}, testInfo) => {
  const config = deriveTestConfig(testInfo);
  baseURL = config.baseURL;
  await refreshDevData(config.dbUrl);
  serverHandle = await startTestServer(config.port, config.dbUrl);
});

test.afterAll(async () => {
  await stopServer(serverHandle);
});

async function openAi(browser: Browser, errors: string[]): Promise<Page> {
  const context = await browser.newContext();
  const page = await context.newPage();
  attachConsoleErrorCollector(page, errors);
  await page.goto(`${baseURL}/ui/operator/ai`);
  await page.waitForSelector('body[data-wasm-ready="true"]', { timeout: 30_000 });
  await expect(page.locator('[data-role="ai-chat"]')).toBeVisible();
  return page;
}

function userMessages(page: Page) {
  return page.locator('[data-role="ai-message"][data-message-role="user"]');
}

/** Type and send `text`, then wait until the turn has ended (error shown). */
async function send(page: Page, text: string) {
  await page.locator('[data-role="ai-input"]').fill(text);
  await page.locator('[data-role="ai-send"]').click();
  await expect(page.locator('[data-role="ai-error"]')).toBeVisible({ timeout: 30_000 });
}

test("two browsers each see only their own AI conversation", async ({ browser }) => {
  const errors: string[] = [];
  const zbynek = await openAi(browser, errors);
  const petronela = await openAi(browser, errors);

  await send(zbynek, "kázeň: Ján 3,16");
  await send(petronela, "zbierka: 2. Kor 9,7");

  // Each page as it is now…
  await expect(userMessages(zbynek)).toHaveText(["kázeň: Ján 3,16"]);
  await expect(userMessages(petronela)).toHaveText(["zbierka: 2. Kor 9,7"]);

  // …and the history each browser gets back from the server after a reload.
  for (const page of [zbynek, petronela]) {
    const restored = page.waitForResponse(
      (r) => new URL(r.url()).pathname === "/ai/conversation",
    );
    await page.reload();
    await page.waitForSelector('body[data-wasm-ready="true"]', { timeout: 30_000 });
    await restored;
  }
  await expect(userMessages(zbynek)).toHaveText(["kázeň: Ján 3,16"]);
  await expect(userMessages(petronela)).toHaveText(["zbierka: 2. Kor 9,7"]);

  // Clear in one browser: the server forgets that conversation only.
  const cleared = zbynek.waitForResponse(
    (r) => new URL(r.url()).pathname === "/ai/clear" && r.status() === 204,
  );
  await zbynek.locator('[data-role="ai-clear"]').click();
  await cleared;
  await expect(userMessages(zbynek)).toHaveCount(0);
  for (const page of [zbynek, petronela]) {
    const restored = page.waitForResponse(
      (r) => new URL(r.url()).pathname === "/ai/conversation",
    );
    await page.reload();
    await restored;
  }
  await expect(userMessages(petronela)).toHaveText(["zbierka: 2. Kor 9,7"]);
  await expect(userMessages(zbynek)).toHaveCount(0);

  await zbynek.context().close();
  await petronela.context().close();
  expect(errors).toEqual([]);
});
