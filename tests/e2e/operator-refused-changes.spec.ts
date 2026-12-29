/**
 * What the operator page says and shows when the server refuses a change, and when answers come
 * late (#1142): a refused change is said and nothing looks changed, an older search does not
 * replace a newer one, and what is being typed survives slides that are ordered anew.
 */
import { test, expect, type Page, type Request, type Route } from "@playwright/test";
import { attachConsoleErrorCollector, useTestServer } from "./support";

test.describe.configure({ timeout: 180_000 });

const app = useTestServer();

type Slide = { id: string; content: { main: { value: string } } };
type Song = { id: string; name: string; slides: Slide[] };

/** The browser itself writes a refused request to the console; nothing else may. */
const REFUSED = /Failed to load resource: the server responded with a status of 500/;

let consoleMessages: string[] = [];

test.beforeEach(({ page }) => {
  consoleMessages = [];
  attachConsoleErrorCollector(page, consoleMessages);
});

test.afterEach(() => {
  expect(consoleMessages.filter((message) => !REFUSED.test(message))).toEqual([]);
});

async function send(method: string, path: string, body: unknown): Promise<any> {
  const resp = await fetch(new URL(path, app.baseURL), {
    method,
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(body),
  });
  const text = await resp.text();
  expect(resp.ok, `${method} ${path} → ${resp.status} ${text.slice(0, 200)}`).toBeTruthy();
  return text ? JSON.parse(text) : null;
}

/** A library with a star (it stands in the list) and its songs of three slides. */
async function libraryOf(name: string, songs: string[]): Promise<{ id: string; songs: Song[] }> {
  const { id } = await send("POST", "/libraries", { name });
  await send("POST", `/libraries/${id}/favorite`, { favorite: true });
  const made: Song[] = [];
  for (const song of songs) {
    const slides = ["prvá", "druhá", "tretia"].map((main) => ({ main: `${song} ${main}` }));
    made.push((await send("POST", `/libraries/${id}/presentations`, { name: song, slides })).presentation);
  }
  return { id, songs: made };
}

async function openOperator(page: Page) {
  await page.goto(new URL("/ui/operator", app.baseURL).toString());
  await page.waitForSelector('body[data-wasm-ready="true"]', { timeout: 30_000 });
  await page.locator('[data-role="mode-toggle"][data-mode="edit"]').first().click();
}

const library = (page: Page, id: string) =>
  page.locator(`[data-role="library-item"][data-library-id="${id}"]`);
const toast = (page: Page) => page.locator('[data-role="toast"]');
const cards = (page: Page) => page.locator('[data-role="slides"] [data-slide-id]');

async function openSong(page: Page, libraryId: string, song: Song) {
  await library(page, libraryId).click();
  await page.locator('[data-role="presentation-item"]', { hasText: song.name }).first().click();
  await expect(cards(page)).toHaveCount(3);
}

/** The server says no to `method` at `url`; every other request goes on. */
async function refuse(page: Page, method: string, url: string) {
  await page.route(url, (route) =>
    route.request().method() === method
      ? route.fulfill({ status: 500, json: { message: "disk je plný" } })
      : route.fallback(),
  );
}

async function expectRefusalSaid(page: Page) {
  await expect(toast(page)).toHaveAttribute("data-visible", "true");
  await expect(toast(page)).toHaveAttribute("data-variant", "error");
}

test("a library that could not be deleted is not said to be deleted", async ({ page }) => {
  const { id } = await libraryOf("_E2E Nezmazaná", []);
  await openOperator(page);
  await refuse(page, "DELETE", `**/libraries/${id}`);
  page.once("dialog", (dialog) => dialog.accept());
  await library(page, id).locator("xpath=..").locator('[data-role="library-edit"]').click();
  await page.locator('[data-role="library-edit-delete"]').click();
  await expectRefusalSaid(page);
  await expect(library(page, id)).toBeAttached();
});

test("a song that could not be taken out of a playlist is said to be still there", async ({ page }) => {
  const { songs } = await libraryOf("_E2E Playlistová", ["Ostáva jedna", "Ostáva druhá"]);
  const playlist = await send("POST", "/playlists", { name: "_E2E Nezmenený", showInDashboard: true });
  const entries = songs.map((song) => ({ type: "presentation", presentationId: song.id }));
  await send("PUT", `/playlists/${playlist.id}/entries`, { entries });
  await openOperator(page);
  await page.locator(`[data-role="playlist-item"][data-playlist-id="${playlist.id}"]`).click();
  await expect(page.locator('[data-role="presentation-item"]')).toHaveCount(2);

  await refuse(page, "PUT", `**/playlists/${playlist.id}/entries`);
  await page.locator('[data-action="entry-remove"]').first().click();
  await expectRefusalSaid(page);
  await expect(page.locator('[data-role="presentation-item"]')).toHaveCount(2);
});

test("a slide that could not be deleted is said to be still there", async ({ page }) => {
  const { id, songs } = await libraryOf("_E2E Snímková", ["Tri snímky"]);
  await openOperator(page);
  await openSong(page, id, songs[0]);
  await refuse(page, "DELETE", `**/presentations/${songs[0].id}/slides/*`);
  page.once("dialog", (dialog) => dialog.accept());
  await cards(page).first().locator('[data-action="delete"]').click();
  await expectRefusalSaid(page);
  await expect(cards(page)).toHaveCount(3);
});

test("an answer to an older search does not replace a newer one", async ({ page }) => {
  await libraryOf("_E2E Hľadaná", ["Zvolanie", "Zvolanie radosti"]);
  await openOperator(page);
  let older: Route | undefined;
  await page.route("**/search?*", (route) => {
    if (new URL(route.request().url()).searchParams.get("query") !== "Zvolanie") return route.fallback();
    older = route;
  });
  const field = page.locator('[data-role="global-search-query"]').first();
  const found = page.locator('[data-role="search-result-item"]');
  await field.fill("Zvolanie");
  await expect.poll(() => older !== undefined).toBe(true);
  await field.fill("Zvolanie rad");
  await expect(found).toHaveCount(1);
  await expect(found).toContainText("Zvolanie radosti");

  const answered = page.waitForEvent("requestfinished", (request: Request) => request === older!.request());
  await older!.continue();
  await answered;
  await page.evaluate(() => new Promise((done) => setTimeout(() => requestAnimationFrame(done), 100)));
  await expect(found).toHaveCount(1);
  await expect(found).toContainText("Zvolanie radosti");
});

test("what is being typed stays when the slides are ordered anew", async ({ page }) => {
  const { id, songs } = await libraryOf("_E2E Písaná", ["Rozpísaná"]);
  const [first, second, third] = songs[0].slides.map((slide) => slide.id);
  await openOperator(page);
  await openSong(page, id, songs[0]);

  let ordered: Route | undefined;
  await page.route("**/slides/reorder", (route) => {
    ordered = route;
  });
  await page.evaluate(
    ([dragged, target]) => {
      const handle = document.querySelector(`[data-slide-id="${dragged}"] [data-role="slide-drag-handle"]`)!;
      const card = document.querySelector(`[data-slide-id="${target}"]`)!;
      const event = { bubbles: true, cancelable: true, dataTransfer: new DataTransfer() };
      handle.dispatchEvent(new DragEvent("dragstart", event));
      card.dispatchEvent(new DragEvent("dragover", event));
      card.dispatchEvent(new DragEvent("drop", event));
      handle.dispatchEvent(new DragEvent("dragend", event));
    },
    [first, third],
  );
  await expect.poll(() => ordered !== undefined).toBe(true);

  const field = page.locator(`[data-slide-id="${second}"] [data-field="main"]`);
  await field.fill("práve napísané");
  await ordered!.continue();
  await expect
    .poll(() => cards(page).evaluateAll((all) => all.map((card) => card.getAttribute("data-slide-id"))))
    .toEqual([second, third, first]);
  await expect(field).toHaveValue("práve napísané");
  await expect(field).toBeFocused();
  await expect
    .poll(async () => {
      const read = await (await fetch(new URL(`/presentations/${songs[0].id}`, app.baseURL))).json();
      return read.presentation.slides.map((slide: Slide) => slide.content.main.value);
    })
    .toEqual(["práve napísané", "Rozpísaná tretia", "Rozpísaná prvá"]);
});

test("the last slide keeps its own text when another one goes while the cursor is in it", async ({ page }) => {
  const { id, songs } = await libraryOf("_E2E Mazaná", ["Skracovaná"]);
  const [first, second, third] = songs[0].slides.map((slide) => slide.id);
  await openOperator(page);
  await openSong(page, id, songs[0]);

  let held: Route | undefined;
  await page.route(`**/presentations/${songs[0].id}/slides/${first}`, (route) => {
    if (route.request().method() !== "DELETE") return route.fallback();
    held = route;
  });
  const written: string[] = [];
  page.on("request", (request) => {
    if (request.method() === "PATCH") written.push(request.postData() ?? "");
  });
  page.once("dialog", (dialog) => dialog.accept());
  await cards(page).first().locator('[data-action="delete"]').click();
  await expect.poll(() => held !== undefined).toBe(true);

  // The answer builds the list again under the cursor: the third card goes, the second one shows
  // the third slide.
  const field = page.locator(`[data-slide-id="${third}"] [data-field="main"]`);
  await field.click();
  await held!.continue();
  await expect
    .poll(() => cards(page).evaluateAll((all) => all.map((card) => card.getAttribute("data-slide-id"))))
    .toEqual([second, third]);
  await expect(field).toHaveValue("Skracovaná tretia");
  await expect(field).toBeFocused();
  expect(written, "nobody typed, so nothing is written").toEqual([]);
  const read = await (await fetch(new URL(`/presentations/${songs[0].id}`, app.baseURL))).json();
  expect(read.presentation.slides.map((slide: Slide) => slide.content.main.value)).toEqual([
    "Skracovaná druhá",
    "Skracovaná tretia",
  ]);
});
