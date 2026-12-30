/**
 * What a page shows of something it could not read (#1142): it says so in its place and reads it
 * again when asked to. It never says that there is nothing, and it never stores a value it did not
 * read over the one the server holds.
 */
import { test, expect, type Page } from "@playwright/test";
import { attachConsoleErrorCollector, openView, useTestServer } from "./support";

const app = useTestServer();

/** Chrome's own line about a request that was cut here. */
const CUT = /net::ERR_FAILED/;

let errors: string[] = [];

test.beforeEach(({ page }) => {
  errors = [];
  attachConsoleErrorCollector(page, errors);
});

test.afterEach(() => {
  expect(errors.filter((error) => !CUT.test(error))).toEqual([]);
});

const role = (page: Page, name: string) => page.locator(`[data-role="${name}"]`);

/** `path` answers with something that is no answer: a real failure would be an error of the console. */
async function garble(page: Page, path: string): Promise<() => Promise<void>> {
  const asked = (url: URL) => url.pathname === path;
  await page.route(asked, (route) =>
    route.request().method() === "GET"
      ? route.fulfill({ contentType: "application/json", body: "not-json" })
      : route.fallback(),
  );
  return () => page.unroute(asked);
}

async function open(page: Page, path: string) {
  await page.goto(new URL(path, app.baseURL).toString());
  await page.waitForSelector('body[data-wasm-ready="true"]', { timeout: 30_000 });
}

test("a list of songs that could not be read says so, and is read again with its key", async ({ page }) => {
  const heal = await garble(page, "/libraries/summary");
  await open(page, "/ui/operator");
  const unread = role(page, "library-list-unread");
  await expect(unread).toContainText("Nepodarilo sa načítať");
  await expect(role(page, "library-list")).not.toContainText("Žiadne knižnice");
  await expect(role(page, "library-item")).toHaveCount(0);
  await heal();
  await unread.locator('[data-role="read-again"]').click();
  await expect(role(page, "library-item").first()).toBeVisible();
  await expect(unread).toHaveCount(0);
});

test("a form of the settings is closed until its values were read", async ({ page }) => {
  const heal = await garble(page, "/integrations/ableset/settings");
  await garble(page, "/ai/spend");
  const stored: string[] = [];
  page.on("request", (request) => {
    if (request.method() === "PUT") stored.push(request.url());
  });
  await open(page, "/ui/settings");
  const unread = role(page, "ableset-unread");
  await expect(unread).toContainText("Nepodarilo sa načítať");
  await expect(role(page, "ableset-enabled")).toBeDisabled();
  await expect(role(page, "ableset-submit")).toBeDisabled();
  await expect(role(page, "ai-spend-unread")).toContainText("Nepodarilo sa načítať");
  // The other forms do not wait for it.
  await expect(role(page, "feature-companion-toggle")).toBeEnabled();
  await heal();
  await unread.locator('[data-role="read-again"]').click();
  await expect(role(page, "ableset-enabled")).toBeEnabled();
  await expect(unread).toHaveCount(0);
  expect(stored).toEqual([]);
});

test("the Bible page stores no choice and no limit that it did not read", async ({ page }) => {
  const heal = await garble(page, "/bible/console-start");
  const stored: string[] = [];
  page.on("request", (request) => {
    if (request.method() === "PUT") stored.push(new URL(request.url()).pathname);
  });
  await open(page, "/ui/operator/bible");
  const unread = role(page, "bible-unread");
  await expect(unread).toContainText("Preklady sa nenačítali");
  await page.locator('[data-role="bible-tab"][data-tab="settings"]').click();
  await expect(role(page, "char-limit")).toHaveValue("");
  await expect(role(page, "char-limit")).toBeDisabled();
  await expect(role(page, "save-preferences")).toBeDisabled();
  await heal();
  const kept = await (await page.request.get(`${app.baseURL}/bible/preferences`)).json();
  await unread.locator('[data-role="read-again"]').click();
  await expect(unread).toHaveCount(0);
  await expect(role(page, "char-limit")).toHaveValue(String(kept.characterLimit));
  await expect(role(page, "save-preferences")).toBeEnabled();
  expect(stored.filter((path) => path !== "/bible/preferences")).toEqual([]);
  const after = await (await page.request.get(`${app.baseURL}/bible/preferences`)).json();
  expect(after.characterLimit).toBe(kept.characterLimit);
});

test("a conversation that the server did not clear stays on the page", async ({ page }) => {
  await page.route("**/ai/chat", (route) => {
    const step = { type: "response", response: "Odpoveď", actions: [] };
    const body = `event: response\ndata: ${JSON.stringify(step)}\n\n`;
    return route.fulfill({ contentType: "text/event-stream", body });
  });
  await open(page, "/ui/operator");
  await openView(page, "ai");
  await role(page, "ai-input").fill("otázka");
  await role(page, "ai-send").click();
  const messages = role(page, "ai-message");
  await expect(messages).toHaveCount(2);

  await page.route("**/ai/clear", (route) => route.abort());
  await role(page, "ai-clear").click();
  await expect(role(page, "ai-error")).toHaveText("Rozhovor sa nevymazal: server neodpovedá");
  await expect(messages).toHaveCount(2);

  await page.unroute("**/ai/clear");
  await role(page, "ai-clear").click();
  await expect(messages).toHaveCount(0);
  await expect(role(page, "ai-error")).toHaveCount(0);
});
