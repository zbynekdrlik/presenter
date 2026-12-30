/**
 * Bookmark folders on `/ui/study` (#952, owner 2026-11-20: folders, not tags).
 * The Záložky sheet's head names the folder; the name opens the folder list
 * (#1110) with the counts, "+ Nový priečinok" and, for an own folder on screen,
 * rename and delete (asks, takes its bookmarks). The folder is in the URL
 * (`s=zalozky<id>`). The sheet opens on the folder last used, after 4 hours
 * without the bookmarks on "Kde som skončil". The add button saves into the
 * folder SHOWN. On a 390 px phone (touch) and on a desktop (mouse). Nothing here
 * reaches a wall (T11).
 */
import { test, expect, type BrowserContextOptions, type Locator, type Page } from "@playwright/test";
import {
  answer,
  assertMinTapTarget,
  assertNoHorizontalOverflow,
  PHONE_390,
  useTestServer,
} from "./support";
import { expectChapter, finish, openStudy, openVerseSheet, verse, type OpenedStudy } from "./study-support";

test.describe.configure({ timeout: 180_000 });

const app = useTestServer();

const DESKTOP: BrowserContextOptions = { viewport: { width: 1280, height: 900 } };

const PROFILES: [string, BrowserContextOptions, boolean][] = [
  ["phone 390", PHONE_390, true],
  ["desktop", DESKTOP, false],
];

type Folder = { id: number; name: string; count: number };
type Stored = { id: number; verse: number };

const notice = (page: Page): Locator => page.locator('[data-role="study-notice"]');
const sheet = (page: Page): Locator => page.locator('[data-role="bookmarks"]');
const folderName = (page: Page): Locator => sheet(page).locator('[data-role="bookmarks-folder"]');
const choices = (page: Page): Locator => sheet(page).locator('[data-role="bookmark-folder"]');
const choice = (page: Page, id: number | null): Locator =>
  sheet(page).locator(`[data-role="bookmark-folder"][data-folder="${id ?? ""}"]`);
const rows = (page: Page): Locator => sheet(page).locator('[data-role="bookmark-row"]');

async function press(target: Locator, touch: boolean): Promise<void> {
  if (touch) await target.tap();
  else await target.click();
}

async function api<T>(page: Page, path: string, method = "GET", body?: unknown): Promise<{ status: number; json: T }> {
  return page.evaluate(
    async ({ path, method, body }) => {
      const response = await fetch(path, {
        method,
        headers: body === undefined ? undefined : { "content-type": "application/json" },
        body: body === undefined ? undefined : JSON.stringify(body),
      });
      const text = await response.text();
      return { status: response.status, json: text ? JSON.parse(text) : null };
    },
    { path, method, body },
  );
}

const folders = async (page: Page): Promise<Folder[]> => (await api<{ folders: Folder[] }>(page, "/bible/study/bookmark-folders")).json.folders;

async function verses(page: Page, folder: number | null): Promise<number[]> {
  const path = folder === null ? "/bible/study/bookmarks" : `/bible/study/bookmarks?folder=${folder}`;
  const answer = await api<Stored[]>(page, path);
  expect(answer.status).toBe(200);
  return answer.json.map((item) => item.verse);
}

/** Every test starts with no folder and an empty default folder (the server lives through the file). */
async function clean(page: Page): Promise<void> {
  for (const folder of await folders(page)) {
    expect((await api(page, "/bible/study/bookmark-folders/delete", "POST", { id: folder.id })).status).toBe(200);
  }
  const ids = (await api<Stored[]>(page, "/bible/study/bookmarks")).json.map((item) => item.id);
  if (ids.length > 0) {
    expect((await api(page, "/bible/study/bookmarks/delete", "POST", { ids })).status).toBe(200);
  }
}

async function open(browser: import("@playwright/test").Browser, profile: BrowserContextOptions): Promise<OpenedStudy> {
  const opened = await openStudy(browser, app.baseURL, profile);
  await clean(opened.page);
  return opened;
}

/** The sheet settled on `folder`: its name and this visit's list answered. */
async function settled(page: Page, folder: number | null, name = "Kde som skončil"): Promise<void> {
  await expect(page).toHaveURL(folder === null ? /s=zalozky(&|$)/ : new RegExp(`s=zalozky${folder}(&|$)`));
  await expect(folderName(page)).toHaveAttribute("data-loaded", "true");
  await expect(sheet(page)).toHaveAttribute("data-state", "ready");
  await expect(folderName(page).locator("span")).toHaveText(name);
}

/** The folder list under the name. */
async function openMenu(page: Page, touch: boolean): Promise<void> {
  await press(folderName(page), touch);
  await expect(sheet(page).locator('[data-role="bookmark-folders"]')).toBeVisible();
}

async function pick(page: Page, folder: number | null, touch: boolean): Promise<void> {
  await openMenu(page, touch);
  await press(choice(page, folder), touch);
  await expect(sheet(page).locator('[data-role="bookmark-folders"]')).toHaveCount(0);
}

/** The dialog that asks for a folder's name: what it holds, and what is written into it. */
async function nameIt(page: Page, now: string, name: string, touch: boolean): Promise<void> {
  const wanted = page.locator('[data-role="name-wanted"]');
  await expect(wanted).toHaveAttribute("data-open", "true");
  await expect(wanted.locator('[data-role="name-field"]')).toHaveValue(now);
  await wanted.locator('[data-role="name-field"]').fill(name);
  await press(wanted.locator('[data-role="name-yes"]'), touch);
  await expect(wanted).toHaveAttribute("data-open", "false");
}

async function shownVerses(page: Page): Promise<string[]> {
  return rows(page).locator(".saved-place__label").allTextContents();
}

for (const [label, profile, touch] of PROFILES) {
  test(`${label}: a new folder takes the verse, the sheet stays on it, and "Kde som skončil" keeps its own`, async ({
    browser,
  }) => {
    const opened = await open(browser, profile);
    const { page } = opened;

    // The sheet opens on the default folder; no own folders yet.
    await press(page.locator('[data-role="study-bookmarks"]'), touch);
    await settled(page, null);
    await openMenu(page, touch);
    await expect(choices(page)).toHaveText(["Kde som skončil0"]);
    await expect(sheet(page).locator('[data-role="bookmark-folder-rename"], [data-role="bookmark-folder-delete"]')).toHaveCount(0);

    // "Nový priečinok" asks for a name and shows the new, empty folder.
    await press(sheet(page).locator('[data-role="bookmark-folder-new"]'), touch);
    await nameIt(page, "", "Viera", touch);
    await expect(notice(page)).toContainText("Priečinok „Viera“ je vytvorený");
    const [viera] = await folders(page);
    expect(viera.name).toBe("Viera");
    await settled(page, viera.id, "Viera");
    await expect(sheet(page).locator('[data-role="bookmarks-empty"]')).toContainText("Priečinok je prázdny");
    await openMenu(page, touch);
    await expect(choices(page)).toHaveText(["Kde som skončil0", "Viera0"]);
    await expect(choice(page, viera.id)).toHaveAttribute("aria-pressed", "true");
    if (touch) {
      await assertMinTapTarget(choice(page, viera.id), 44);
      await assertMinTapTarget(sheet(page).locator('[data-role="bookmark-folder-new"]'), 44);
      await assertMinTapTarget(sheet(page).locator('[data-role="bookmark-folder-delete"]'), 44);
      await assertNoHorizontalOverflow(page);
    }
    // A press beside the list closes only the list.
    const list = await sheet(page).locator(".study-folders__list").boundingBox();
    if (!list) throw new Error("no folder list");
    const beside = { x: list.x + list.width / 2, y: list.y + list.height + 60 };
    if (touch) await page.touchscreen.tap(beside.x, beside.y);
    else await page.mouse.click(beside.x, beside.y);
    await expect(sheet(page).locator('[data-role="bookmark-folders"]')).toHaveCount(0);
    await expect(sheet(page)).toBeVisible();
    // Back closes the sheet in one step: a folder switch is no history entry.
    await page.goBack();
    await expect(page).not.toHaveURL(/s=zalozky/);
    await expect(sheet(page)).toHaveCount(0);

    // The verse sheet has no bookmark button any more (#996).
    await openVerseSheet(page, 3);
    await expect(page.locator('[data-role="verse-actions"]')).toBeVisible();
    await expect(page.locator('[data-role="verse-save-bookmark"], [data-role="verse-save-bookmark-folder"]')).toHaveCount(0);
    await page.goBack();
    await expect(page.locator('[data-role="verse-actions"]')).toHaveCount(0);

    // #1110: the sheet opens on the folder last used; Pridať saves into "Viera"; the sheet stays open.
    await press(verse(page, 3).locator(".study-verse__text"), touch);
    await expect(verse(page, 3)).toHaveAttribute("data-selected", "true");
    await press(page.locator('[data-role="study-bookmarks"]'), touch);
    await settled(page, viera.id, "Viera");
    const add = sheet(page).locator('[data-role="bookmarks-add"]');
    await expect(add).toHaveText("Pridať Hebrejom 11:3");
    if (touch) await assertMinTapTarget(add, 44);
    await press(add, touch);
    await expect(notice(page)).toContainText("Záložka pridaná do „Viera“: Hebrejom 11:3");
    await expect(sheet(page)).toBeVisible();
    await expect.poll(() => shownVerses(page)).toEqual(["Hebrejom 11:3"]);
    if (touch) await assertNoHorizontalOverflow(page);
    await page.goBack();
    await expect(sheet(page)).toHaveCount(0);

    // Verse 4 and the default folder, picked in the list: "Kde som skončil".
    await press(verse(page, 4).locator(".study-verse__text"), touch);
    await expect(verse(page, 4)).toHaveAttribute("data-selected", "true");
    await press(page.locator('[data-role="study-bookmarks"]'), touch);
    await settled(page, viera.id, "Viera");
    await pick(page, null, touch);
    await settled(page, null);
    await press(sheet(page).locator('[data-role="bookmarks-add"]'), touch);
    await expect(notice(page)).toContainText("Záložka pridaná: Hebrejom 11:4");
    await expect.poll(() => shownVerses(page)).toEqual(["Hebrejom 11:4"]);
    await page.goBack();
    await expect(sheet(page)).toHaveCount(0);
    expect(await verses(page, null)).toEqual([4]);
    expect(await verses(page, viera.id)).toEqual([3]);

    // The sheet shows each folder's own list, the menu both counts.
    await press(page.locator('[data-role="study-bookmarks"]'), touch);
    await settled(page, null);
    await expect.poll(() => shownVerses(page)).toEqual(["Hebrejom 11:4"]);
    await openMenu(page, touch);
    await expect(choices(page)).toHaveText(["Kde som skončil1", "Viera1"]);
    await press(choice(page, viera.id), touch);
    await settled(page, viera.id, "Viera");
    await expect.poll(() => shownVerses(page)).toEqual(["Hebrejom 11:3"]);
    // A row of the folder opens its verse like any bookmark.
    await press(rows(page).first().locator('[data-role="bookmark-open"]'), touch);
    await expectChapter(page, "slk-seb:HEB.11");
    await expect(page).toHaveURL(/p=HEB\.11&v=3$/);
    await finish(opened);
  });

  test(`${label}: a folder by its URL, renamed, then deleted with its bookmarks after asking`, async ({ browser }) => {
    const opened = await open(browser, profile);
    const { page } = opened;
    const made = await api<Folder>(page, "/bible/study/bookmark-folders", "POST", { name: "Modlitba" });
    expect(made.status).toBe(200);
    const id = made.json.id;
    for (const [verse, folder] of [
      [1, id],
      [2, id],
      [5, null],
    ] as const) {
      const body = { name: `Hebrejom 11:${verse}`, translation: "slk-seb", bookCode: "HEB", chapter: 11, verse, folder };
      expect((await api(page, "/bible/study/bookmarks", "POST", body)).status).toBe(200);
    }

    // A link names the folder: the sheet opens on it, and a reload keeps it.
    await page.goto(`/ui/study?t=slk-seb&p=HEB.11&s=zalozky${id}`);
    await page.waitForSelector('body[data-wasm-ready="true"]', { state: "attached", timeout: 30_000 });
    await settled(page, id, "Modlitba");
    await expect.poll(() => shownVerses(page)).toEqual(["Hebrejom 11:2", "Hebrejom 11:1"]);
    await page.reload();
    await page.waitForSelector('body[data-wasm-ready="true"]', { state: "attached", timeout: 30_000 });
    await settled(page, id, "Modlitba");

    // The bin inside the folder deletes only there; Späť puts it back there.
    const edit = sheet(page).locator('[data-role="bookmarks-edit"]');
    await press(edit, touch);
    await press(rows(page).first().locator('[data-role="bookmark-delete"]'), touch);
    await expect(notice(page)).toContainText("Zmazané: Hebrejom 11:2");
    await expect.poll(() => verses(page, id)).toEqual([1]);
    expect(await verses(page, null)).toEqual([5]);
    await press(page.locator('[data-role="study-notice-undo"]'), touch);
    await expect(notice(page)).toContainText("Záložka je späť");
    await expect.poll(() => verses(page, id)).toEqual([2, 1]);
    expect(await verses(page, null)).toEqual([5]);
    await expect.poll(() => shownVerses(page)).toEqual(["Hebrejom 11:2", "Hebrejom 11:1"]);
    await press(edit, touch);

    // Rename: the field holds the current name.
    await openMenu(page, touch);
    await press(sheet(page).locator('[data-role="bookmark-folder-rename"]'), touch);
    await nameIt(page, "Modlitba", "Modlitba a pôst", touch);
    await expect(notice(page)).toContainText("Priečinok sa volá „Modlitba a pôst“");
    await expect(folderName(page).locator("span")).toHaveText("Modlitba a pôst");
    expect((await folders(page)).map((folder) => folder.name)).toEqual(["Modlitba a pôst"]);

    // Delete asks, naming its bookmarks; "Zrušiť" keeps everything.
    const question = page.locator('[data-role="question"]');
    await openMenu(page, touch);
    await press(sheet(page).locator('[data-role="bookmark-folder-delete"]'), touch);
    await expect(question).toContainText(
      "Zmazať priečinok „Modlitba a pôst“ aj s 2 záložkami? Záložky v ňom zmiznú.",
    );
    await answer(page, false);
    await settled(page, id, "Modlitba a pôst");
    expect(await folders(page)).toHaveLength(1);

    // Asked over the sheet the reader opened, the phone's Back takes the question
    // away and nothing else.
    await page.goto("/ui/study?t=slk-seb&p=HEB.11");
    await page.waitForSelector('body[data-wasm-ready="true"]', { state: "attached", timeout: 30_000 });
    await press(page.locator('[data-role="study-bookmarks"]'), touch);
    await settled(page, id, "Modlitba a pôst");
    await openMenu(page, touch);
    await press(sheet(page).locator('[data-role="bookmark-folder-delete"]'), touch);
    await expect(question).toHaveAttribute("data-open", "true");
    const asked = page.url();
    await page.goBack();
    await expect(question).toHaveAttribute("data-open", "false");
    await expect(page).toHaveURL(asked);
    await settled(page, id, "Modlitba a pôst");
    expect(await folders(page)).toHaveLength(1);

    await openMenu(page, touch);
    await press(sheet(page).locator('[data-role="bookmark-folder-delete"]'), touch);
    await answer(page, true);
    await expect(notice(page)).toContainText("Priečinok „Modlitba a pôst“ je zmazaný");
    await settled(page, null);
    await expect.poll(() => shownVerses(page)).toEqual(["Hebrejom 11:5"]);
    expect(await folders(page)).toEqual([]);
    expect(await verses(page, null)).toEqual([5]);
    await finish(opened);
  });
}

test("the folder last used is kept for four hours, then the sheet opens on Kde som skončil", async ({ browser }) => {
  const opened = await open(browser, PHONE_390);
  const { page } = opened;
  const id = (await api<Folder>(page, "/bible/study/bookmark-folders", "POST", { name: "Uzdravenie" })).json.id;
  const visit = async (hoursAgo: number): Promise<void> => {
    await page.evaluate(
      ({ id, at }) => {
        const key = Object.keys(localStorage).find((name) => name.endsWith("studyBookmarkFolder"));
        if (!key) throw new Error("no kept folder");
        localStorage.setItem(key, JSON.stringify(`${id}|${at}`));
      },
      { id, at: Date.now() - hoursAgo * 3_600_000 },
    );
    await page.locator('[data-role="study-bookmarks"]').tap();
  };
  await page.locator('[data-role="study-bookmarks"]').tap();
  await settled(page, null);
  await sheet(page).locator('[data-role="study-sheet-close"]').tap();
  await expect(sheet(page)).toHaveCount(0);
  await visit(3.9);
  await settled(page, id, "Uzdravenie");
  await sheet(page).locator('[data-role="study-sheet-close"]').tap();
  await expect(sheet(page)).toHaveCount(0);
  await visit(4.1);
  await settled(page, null);
  await sheet(page).locator('[data-role="study-sheet-close"]').tap();
  await expect(sheet(page)).toHaveCount(0);

  // Open for hours and still worked in: the time counts from that last use.
  await visit(1);
  await settled(page, id, "Uzdravenie");
  await page.evaluate(
    ({ id, at }) => {
      const key = Object.keys(localStorage).find((name) => name.endsWith("studyBookmarkFolder")) as string;
      localStorage.setItem(key, JSON.stringify(`${id}|${at}`));
    },
    { id, at: Date.now() - 5 * 3_600_000 },
  );
  await sheet(page).locator('[data-role="bookmarks-add"]').tap();
  await expect(sheet(page).locator('[data-role="bookmark-row"]')).toHaveCount(1);
  await sheet(page).locator('[data-role="study-sheet-close"]').tap();
  await expect(sheet(page)).toHaveCount(0);
  await page.locator('[data-role="study-bookmarks"]').tap();
  await settled(page, id, "Uzdravenie");
  await finish(opened);
});

test("a link to a folder that is gone falls back to the default folder", async ({ browser }) => {
  const opened = await open(browser, PHONE_390);
  const { page } = opened;
  const made = await api<Folder>(page, "/bible/study/bookmark-folders", "POST", { name: "Dočasný" });
  const id = made.json.id;
  expect((await api(page, "/bible/study/bookmark-folders/delete", "POST", { id })).status).toBe(200);
  // Its list is never asked (no 404 in the console): the folders answer first.
  const lists: string[] = [];
  page.on("request", (request) => {
    if (request.url().includes("/bible/study/bookmarks?folder=")) lists.push(request.url());
  });
  await page.goto(`/ui/study?t=slk-seb&p=HEB.11&s=zalozky${id}`);
  await page.waitForSelector('body[data-wasm-ready="true"]', { state: "attached", timeout: 30_000 });
  await settled(page, null);
  await expect(sheet(page).locator('[data-role="bookmarks-error"]')).toHaveCount(0);
  expect(lists).toEqual([]);
  await finish(opened);
});
