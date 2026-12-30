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
  expect(stored).toEqual([]);
  const after = await (await page.request.get(`${app.baseURL}/bible/preferences`)).json();
  expect(after).toEqual(kept);
});

test("the choice of translations is stored when somebody makes it, not when it is read", async ({ page }) => {
  const stored: string[] = [];
  page.on("request", (request) => {
    if (request.method() === "PUT") stored.push(request.postData() ?? "");
  });
  await open(page, "/ui/operator/bible");
  const main = page.locator('[data-role="console-translation"][data-kind="main"]');
  await expect(main.and(page.locator('[aria-pressed="true"]'))).toHaveCount(1);
  await expect(role(page, "bible-console")).toHaveAttribute("data-books-translation", /.+/);
  expect(stored).toEqual([]);
  expect(await page.evaluate(() => localStorage.getItem("presenter:bibleMainTranslation"))).toBeNull();
  const other = main.and(page.locator('[aria-pressed="false"]')).first();
  const code = await other.getAttribute("data-translation");
  await other.click();
  await expect.poll(() => stored.length).toBe(1);
  expect(JSON.parse(stored[0]).mainTranslation).toBe(code);
});

test("a library keeps its star when the stars come after its dialog", async ({ page }) => {
  const url = (path: string) => new URL(path, app.baseURL).toString();
  const made = await page.request.post(url("/libraries"), { data: { name: "Skúška hviezdičky" } });
  const { id } = await made.json();
  await page.request.post(url(`/libraries/${id}/favorite`), { data: { favorite: true } });
  let release = () => {};
  const held = new Promise<void>((done) => (release = done));
  await page.route("**/libraries/favorites", async (route) => {
    await held;
    await route.fallback();
  });
  await open(page, "/ui/operator");
  await page.locator(`[data-role="library-edit"][data-library-id="${id}"]`).click();
  const tick = role(page, "library-edit-favorite");
  await expect(tick).toBeDisabled();
  release();
  await expect(tick).toBeEnabled();
  await expect(tick).toBeChecked();
  await role(page, "library-edit-save").click();
  await expect(role(page, "toast")).toContainText("Knižnica uložená");
  const { ids } = await (await page.request.get(url("/libraries/favorites"))).json();
  expect(ids).toContain(id);
});

test("the prepared presentations that were read are shown, also when the archive was not", async ({ page }) => {
  const url = (path: string) => new URL(path, app.baseURL).toString();
  const add = (name: string) => page.request.post(url("/bible/presentations"), { data: { name } });
  await add("Skúška prvá");
  await page.route(
    (asked) => asked.pathname === "/bible/presentations" && asked.searchParams.get("archived") === "true",
    (route) => route.fulfill({ contentType: "application/json", body: "not-json" }),
  );
  await open(page, "/ui/operator/bible");
  await page.locator('[data-role="bible-tab"][data-tab="prepared"]').click();
  const cards = role(page, "presentation-card");
  await expect(cards.filter({ hasText: "Skúška prvá" })).toHaveCount(1);
  await role(page, "presentations-archive-toggle").click();
  await expect(role(page, "archive-unread")).toContainText("Nepodarilo sa načítať");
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
