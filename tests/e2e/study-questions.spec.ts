/**
 * #1142: what the study asks before it deletes, and what it asks for a name. The
 * questions are the page's own: a tap that was meant for a bin answers none of
 * them, Back takes one away, and a name the server refused is not lost.
 */
import { test, expect, type Locator, type Page } from "@playwright/test";
import { PHONE_390, slowDoubleTap, useTestServer } from "./support";
import { finish, openStudy } from "./study-support";
import { sermonsOf } from "./sermon-support";

test.describe.configure({ timeout: 120_000 });

const app = useTestServer();

const role = (at: Page | Locator, name: string) => at.locator(`[data-role="${name}"]`);
const TABLET = { viewport: { width: 768, height: 1024 }, hasTouch: true, isMobile: true };
const DESKTOP = { viewport: { width: 1280, height: 860 } };

const post = async <T>(path: string, body: unknown): Promise<T> => {
  const response = await fetch(`${app.baseURL}${path}`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify(body),
  });
  expect(response.ok, `${path}: ${response.status}`).toBe(true);
  return (await response.json()) as T;
};
const get = async <T>(path: string): Promise<T> => (await fetch(`${app.baseURL}${path}`)).json() as Promise<T>;

const makeFolder = (name: string) => post<{ id: number }>("/bible/study/bookmark-folders", { name });
const bookmark = (folder: number | null, verse: number) =>
  post<{ id: number }>("/bible/study/bookmarks", {
    folder, name: `Hebrejom 11:${verse}`, translation: "slk-seb", bookCode: "HEB", chapter: 11, verse, verseEnd: verse,
  });
const kept = (folder: number | null) =>
  get<{ id: number }[]>(`/bible/study/bookmarks${folder === null ? "" : `?folder=${folder}`}`);

const middle = async (of: Locator) => {
  const box = (await of.boundingBox())!;
  return { x: box.x + box.width / 2, y: box.y + box.height / 2 };
};

async function openSermons(page: Page, titles: string[]): Promise<void> {
  for (const title of titles) await expect(page.locator('[data-role="sermon-row"]', { hasText: title })).toBeVisible();
}

test("a slow double tap on the bin of any sermon only asks", async ({ browser }) => {
  const sermons = sermonsOf(app);
  const titles = Array.from({ length: 7 }, (_, i) => `Kázeň číslo ${i + 1}`);
  for (const title of titles) await sermons.create(title);
  const opened = await openStudy(browser, app.baseURL, PHONE_390, "/ui/study?view=sermons&t=slk-seb", null);
  const { page } = opened;
  await openSermons(page, titles);
  const deleted: string[] = [];
  page.on("request", (request) => {
    if (request.method() === "DELETE") deleted.push(request.url());
  });
  const bins = role(page, "sermon-delete");
  for (let i = 0; i < (await bins.count()); i++) {
    await bins.nth(i).scrollIntoViewIfNeeded();
    await slowDoubleTap(page, await middle(bins.nth(i)));
    expect(deleted, `the bin of row ${i + 1}`).toEqual([]);
    await expect(role(page, "question")).toHaveAttribute("data-open", "true");
    await role(page, "question-no").tap();
    await expect(role(page, "question")).toBeHidden();
    await expect(role(page, "tap-shield")).toBeHidden();
  }
  await finish(opened);
});

test("a slow double tap on a folder's bin only asks", async ({ browser }) => {
  const { id } = await makeFolder("Radosť");
  await bookmark(id, 1);
  const opened = await openStudy(browser, app.baseURL, PHONE_390, `/ui/study?t=slk-seb&p=HEB.11&s=zalozky${id}`);
  const { page } = opened;
  const deleted: string[] = [];
  page.on("request", (request) => {
    if (request.method() === "POST" && /folders\/delete/.test(request.url())) deleted.push(request.url());
  });
  // The more folders, the lower the bin: with some of these numbers it lies where
  // the question's own „Zmazať“ comes.
  let met = 0;
  for (let folders = 2; folders <= 9; folders++) {
    await makeFolder(`Priečinok ${folders}`);
    await page.reload();
    await page.waitForSelector('body[data-wasm-ready="true"]', { state: "attached" });
    await expect(role(page, "bookmarks")).toHaveAttribute("data-state", "ready");
    await role(page, "bookmarks-folder").tap();
    await expect(role(page, "bookmark-folder")).toHaveCount(folders + 1);
    await role(page, "bookmark-folder-delete").scrollIntoViewIfNeeded();
    const bin = (await role(page, "bookmark-folder-delete").boundingBox())!;
    const at = { x: 300, y: bin.y + bin.height / 2 };
    await slowDoubleTap(page, at);
    expect(deleted, `with ${folders} folders`).toEqual([]);
    await expect(role(page, "question")).toHaveAttribute("data-open", "true");
    const yes = (await role(page, "question-yes").boundingBox())!;
    if (at.x > yes.x && at.x < yes.x + yes.width && at.y > yes.y && at.y < yes.y + yes.height) met++;
  }
  expect(met, "the bin lay under the key").toBeGreaterThan(0);
  await finish(opened);
});

test("a double tap on a bookmark's bin takes one bookmark", async ({ browser }) => {
  const { id } = await makeFolder("Viera");
  for (const verse of [1, 2, 3, 4]) await bookmark(id, verse);
  const opened = await openStudy(browser, app.baseURL, PHONE_390, `/ui/study?t=slk-seb&p=HEB.11&s=zalozky${id}`);
  const { page } = opened;
  await role(page, "bookmarks-edit").tap();
  const bins = role(page, "bookmark-delete");
  await expect(bins).toHaveCount(4);
  const at = await middle(bins.first());
  await page.touchscreen.tap(at.x, at.y);
  // The row goes when the server has answered: the second tap falls on the next one.
  await page.waitForTimeout(200);
  await page.touchscreen.tap(at.x, at.y);
  await expect(role(page, "toast")).toHaveAttribute("data-visible", "true");
  await page.waitForTimeout(600);
  expect(await kept(id)).toHaveLength(3);
  await expect(bins).toHaveCount(3);
  await finish(opened);
});

test("the keys of a question are as big as a finger on a tablet", async ({ browser }) => {
  await sermonsOf(app).create("Kázeň na tablete");
  const opened = await openStudy(browser, app.baseURL, TABLET, "/ui/study?view=sermons&t=slk-seb", null);
  const { page } = opened;
  await role(page, "sermon-delete").first().tap();
  for (const name of ["question-yes", "question-no", "question-close"]) {
    const box = (await role(page, name).boundingBox())!;
    expect(Math.min(box.width, box.height), name).toBeGreaterThanOrEqual(44);
  }
  await finish(opened);
});

test("Back takes the question away and leaves the list where it was", async ({ browser }) => {
  await sermonsOf(app).create("Kázeň na Späť");
  const opened = await openStudy(browser, app.baseURL, PHONE_390);
  const { page } = opened;
  await role(page, "study-sermons").tap();
  await role(page, "sermon-delete").first().tap();
  await expect(role(page, "question")).toBeVisible();
  await page.goBack();
  await expect(role(page, "question")).toBeHidden();
  await expect(role(page, "sermon-row").first()).toBeVisible();
  await expect(page).toHaveURL(/view=sermons/);
  await page.goBack();
  await expect(page).toHaveURL(/p=HEB\.11/);
  await finish(opened);
});

test("a sermon the server could not delete stays, and it is said", async ({ browser }) => {
  await sermonsOf(app).create("Kázeň, ktorá zostane");
  const opened = await openStudy(browser, app.baseURL, PHONE_390, "/ui/study?view=sermons&t=slk-seb", null);
  const { page } = opened;
  await page.route("**/bible/sermons/*", (route) =>
    route.request().method() === "DELETE" ? route.abort() : route.fallback(),
  );
  const row = page.locator('[data-role="sermon-row"]', { hasText: "Kázeň, ktorá zostane" });
  await role(row, "sermon-delete").tap();
  await role(page, "question-yes").tap();
  await expect(role(page, "toast")).toHaveText("Kázeň sa nepodarilo zmazať: server neodpovedá");
  await expect(row).toBeVisible();
  // Chrome's own line about the request that was cut here.
  expect(opened.errors.filter((text) => !/ERR_FAILED/.test(text))).toEqual([]);
  opened.errors.length = 0;
  await finish(opened);
});

test("a folder's name is as long as the server takes, and a refused one comes back", async ({ browser }) => {
  await makeFolder("Modlitba");
  const opened = await openStudy(browser, app.baseURL, PHONE_390, "/ui/study?t=slk-seb&p=HEB.11&s=zalozky");
  const { page } = opened;
  await role(page, "bookmarks-folder").tap();
  await role(page, "bookmark-folder-new").tap();
  const field = role(page, "name-field");
  await field.fill("");
  await field.pressSequentially("Názov, ktorý má určite viac ako štyridsať písmen");
  expect((await field.inputValue()).length).toBe(40);
  await field.fill("Modlitba");
  await role(page, "name-yes").tap();
  await expect(role(page, "name-wanted")).toContainText("Priečinok s týmto názvom už existuje");
  await expect(role(page, "name-wanted")).toHaveAttribute("data-open", "true");
  await expect(field).toHaveValue("Modlitba");
  await field.fill("Modlitby");
  await role(page, "name-yes").tap();
  await expect(role(page, "bookmarks-folder")).toContainText("Modlitby");
  opened.errors.splice(0, opened.errors.length, ...opened.errors.filter((text) => !/status of 409/.test(text)));
  await finish(opened);
});

test("Escape gives the keyboard back to the key of the folder", async ({ browser }) => {
  const { id } = await makeFolder("Klávesnica");
  const opened = await openStudy(browser, app.baseURL, DESKTOP, `/ui/study?t=slk-seb&p=HEB.11&s=zalozky${id}`);
  const { page } = opened;
  for (const row of ["bookmark-folder-new", "bookmark-folder-rename", "bookmark-folder-delete"]) {
    await role(page, "bookmarks-folder").focus();
    await page.keyboard.press("Enter");
    await role(page, row).focus();
    await page.keyboard.press("Enter");
    const asked = role(page, row === "bookmark-folder-delete" ? "question" : "name-wanted");
    await expect(asked).toHaveAttribute("data-open", "true");
    await page.keyboard.press("Escape");
    await expect(asked).toBeHidden();
    await expect(role(page, "bookmarks-folder"), row).toBeFocused();
  }
  await finish(opened);
});
