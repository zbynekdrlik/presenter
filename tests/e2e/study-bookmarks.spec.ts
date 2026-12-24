/**
 * Bookmarks on `/ui/study` (#915, #951, #996), since #1110 collections of
 * verses (owner, 2026-12-23): newest on top, a row = the verses' text with the
 * place small over it, three lines and an arrow, "Rozbaliť všetky"; "Upraviť"
 * makes the folder one page of plain text (an empty line parts the verses,
 * `#text#` is capitals), with "Pôvodný", a bin with Späť and "+ verš N"; a
 * marked range is saved as one passage; the add button lies at the bottom. On a
 * 390 px phone (touch) and on a desktop (mouse). Nothing here reaches a wall
 * (T11).
 */
import { test, expect, type BrowserContextOptions, type Locator, type Page } from "@playwright/test";
import {
  assertMinTapTarget,
  assertNoHorizontalOverflow,
  deriveTestConfig,
  PHONE_390,
  refreshDevData,
  startTestServer,
  stopServer,
  type ServerHandle,
} from "./support";
import {
  chapter as chapterView,
  expectChapter,
  finish,
  gateRoute,
  landed,
  openStudy,
  scrollToVerse,
  verse,
  type OpenedStudy,
} from "./study-support";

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

/** A desktop wide enough to dock the sheet as the side pane, tall enough for every row. */
const DESKTOP: BrowserContextOptions = { viewport: { width: 1280, height: 900 } };

const PROFILES: [string, BrowserContextOptions, boolean][] = [
  ["phone 390", PHONE_390, true],
  ["desktop", DESKTOP, false],
];

type Stored = {
  id: number;
  name: string;
  verse: number;
  verseEnd: number;
  chapter: number;
  bookCode: string;
  text: string | null;
  edited: string | null;
};

const notice = (page: Page): Locator => page.locator('[data-role="study-notice"]');
const sheet = (page: Page): Locator => page.locator('[data-role="bookmarks"]');
const rows = (page: Page): Locator => sheet(page).locator('[data-role="bookmark-row"]');
const row = (page: Page, id: number): Locator => sheet(page).locator(`[data-bookmark-id="${id}"]`);

async function press(target: Locator, touch: boolean): Promise<void> {
  if (touch) await target.tap();
  else await target.click();
}

async function stored(page: Page): Promise<Stored[]> {
  return page.evaluate(async () => (await fetch("/bible/study/bookmarks")).json());
}

/** Every test starts from an empty list (the spec's server lives through the file). */
async function emptyList(page: Page): Promise<void> {
  const ids = (await stored(page)).map((item) => item.id);
  if (ids.length === 0) return;
  const status = await page.evaluate(
    async (ids) =>
      (
        await fetch("/bible/study/bookmarks/delete", {
          method: "POST",
          headers: { "content-type": "application/json" },
          body: JSON.stringify({ ids }),
        })
      ).status,
    ids,
  );
  expect(status).toBe(200);
}

/** Hebrews 11:<verse> or a [first, last] passage through the API, oldest first: answers the ids in that order. */
async function seed(page: Page, verses: (number | [number, number])[]): Promise<number[]> {
  const ids: number[] = [];
  for (const place of verses) {
    const [at, end] = Array.isArray(place) ? place : [place, place];
    const made = await page.evaluate(async ({ at, end }) => {
      const response = await fetch("/bible/study/bookmarks", {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ name: `Hebrejom 11:${at}`, translation: "slk-seb", bookCode: "HEB", chapter: 11, verse: at, verseEnd: end }),
      });
      return response.json();
    }, { at, end });
    ids.push(made.id);
  }
  return ids;
}

async function openList(page: Page, touch: boolean): Promise<void> {
  await press(page.locator('[data-role="study-bookmarks"]'), touch);
  await expect(page).toHaveURL(/s=zalozky/);
  // The settle marker: this visit's list answered (a list of an earlier visit never counts).
  await expect(sheet(page)).toHaveAttribute("data-state", "ready");
}

/** The ids as the sheet shows them, top first. */
async function shownIds(page: Page): Promise<number[]> {
  const ids = await rows(page).evaluateAll((list) => list.map((el) => Number(el.getAttribute("data-bookmark-id"))));
  return ids;
}

const control = (page: Page, role: string): Locator => sheet(page).locator(`[data-role="${role}"]`);
const text = (page: Page, id: number): Locator => row(page, id).locator('[data-role="bookmark-text"]');
const field = (page: Page, id: number): Locator => row(page, id).locator('[data-role="bookmark-edit"]');

/** The reader's own text of one bookmark, as the server holds it. */
async function edited(page: Page, id: number): Promise<string | null | undefined> {
  return (await stored(page)).find((item) => item.id === id)?.edited;
}

/** The SEB text of Hebrews 11:<at>. */
async function verseTexts(page: Page): Promise<(at: number) => string> {
  const chapter = await page.evaluate(async () =>
    (await fetch("/bible/study/chapter?translation=slk-seb&book_code=HEB&chapter=11")).json(),
  );
  return (at) => (chapter.verses.find((item: { verse: number }) => item.verse === at).text as string).trim();
}

async function open(browser: import("@playwright/test").Browser, profile: BrowserContextOptions): Promise<OpenedStudy> {
  const opened = await openStudy(browser, baseURL, profile);
  await emptyList(opened.page);
  return opened;
}

for (const [label, profile, touch] of PROFILES) {
  test(`${label}: a new bookmark goes on top; a compact row shows the place and the verse's text and opens it`, async ({
    browser,
  }) => {
    const opened = await open(browser, profile);
    const { page } = opened;

    // Two bookmarks the way the preacher adds them (#996): a tap on the verse's
    // text, Záložky, then "Pridať Hebrejom 11:N" — verse 2, then verse 5. The
    // sheet stays open and shows the new row on top.
    for (const at of [2, 5]) {
      await press(verse(page, at).locator(".study-verse__text"), touch);
      await expect(verse(page, at)).toHaveAttribute("data-selected", "true");
      await openList(page, touch);
      const add = sheet(page).locator('[data-role="bookmarks-add"]');
      await expect(add).toHaveText(`+ Pridať Hebrejom 11:${at}`);
      if (touch) await assertMinTapTarget(add, 44);
      await press(add, touch);
      await expect(notice(page)).toContainText(`Záložka pridaná: Hebrejom 11:${at}`);
      await expect(sheet(page)).toBeVisible();
      await expect(page).toHaveURL(/s=zalozky/);
      await expect(rows(page).first().locator(".study-bookmark__label")).toHaveText(`Hebrejom 11:${at}`);
      await press(sheet(page).locator('[data-role="study-sheet-close"]'), touch);
      await expect(sheet(page)).toHaveCount(0);
    }
    const [newest, older] = await stored(page);
    expect([newest.verse, older.verse], "the server answers newest first").toEqual([5, 2]);

    const textOf = await verseTexts(page);
    await openList(page, touch);
    await expect.poll(() => shownIds(page)).toEqual([newest.id, older.id]);
    await expect(control(page, "bookmarks-count")).toHaveText("Uložené miesta: 2");
    const top = row(page, newest.id);
    await expect(top.locator(".study-bookmark__label")).toHaveText("Hebrejom 11:5");
    await expect(top.locator(".study-bookmark__tag")).toHaveText("SEB");
    // The verse is the main thing of a row: its whole text, bigger than the place.
    await expect(text(page, newest.id)).toHaveText(textOf(5));
    const sizes = await top.evaluate((el) =>
      [".study-bookmark__text", ".study-bookmark__place"].map((part) =>
        parseFloat(getComputedStyle(el.querySelector(part) as Element).fontSize),
      ),
    );
    expect(sizes[0]).toBeGreaterThan(sizes[1]);
    // Reading deletes nothing.
    await expect(control(page, "bookmark-delete")).toHaveCount(0);
    // The add button stays under the thumb, at the bottom of the sheet.
    const addBox = await control(page, "bookmarks-add").boundingBox();
    const sheetBox = await sheet(page).boundingBox();
    const viewport = page.viewportSize();
    if (!addBox || !sheetBox || !viewport) throw new Error("no box");
    expect(sheetBox.y + sheetBox.height - (addBox.y + addBox.height)).toBeLessThan(40);
    if (touch) {
      // The whole screen of the phone, one line on top of the verses.
      expect(sheetBox.height).toBe(viewport.height);
      const firstRow = await rows(page).first().boundingBox();
      expect(firstRow?.y ?? 999).toBeLessThan(120);
      for (const role of ["bookmarks-folder", "bookmarks-edit", "bookmarks-read", "bookmarks-unfold-all"]) {
        await assertMinTapTarget(control(page, role), 44);
      }
      await assertNoHorizontalOverflow(page);
    }

    // The whole row opens the reader at its verse, highlighted.
    await press(top.locator(".study-bookmark__text"), touch);
    await expectChapter(page, "slk-seb:HEB.11");
    await expect(page).toHaveURL(/p=HEB\.11&v=5$/);
    await expect(verse(page, 5)).toHaveAttribute("data-selected", "true");
    await expect(verse(page, 5)).toBeInViewport();
    await finish(opened);
  });

  test(`${label}: with no verse highlighted Pridať adds the verse at the top of the reader`, async ({ browser }) => {
    const opened = await open(browser, profile);
    const { page } = opened;
    await scrollToVerse(page, 7);
    await expect(page.locator('[data-role="study-verse"][data-selected="true"]')).toHaveCount(0);
    await openList(page, touch);
    const add = sheet(page).locator('[data-role="bookmarks-add"]');
    await expect(add).toHaveText("+ Pridať Hebrejom 11:7");
    await press(add, touch);
    await expect(notice(page)).toContainText("Záložka pridaná: Hebrejom 11:7");
    await expect.poll(async () => (await stored(page)).map((item) => item.verse)).toEqual([7]);
    await expect.poll(() => rows(page).count()).toBe(1);
    await finish(opened);
  });

  test(`${label}: Pridať is off with its reason while the next chapter is on its way`, async ({ browser }) => {
    const opened = await open(browser, profile);
    const { page } = opened;
    const read = /\/bible\/study\/chapter\?/;
    const answer = page.waitForResponse(read);
    const release = await gateRoute(page, read);
    await press(page.locator('[data-role="study-next-chapter"]'), touch);
    await expect(chapterView(page)).toHaveAttribute("data-state", "loading");
    await openList(page, touch);
    // Verse 1 on screen is Hebrews 11; an add now would name Hebrews 12.
    const add = sheet(page).locator('[data-role="bookmarks-add"]');
    await expect(add).toBeDisabled();
    await expect(add).toHaveText("+ Pridať miesto");
    await expect(sheet(page).locator('[data-role="bookmarks-add-why"]')).toHaveText("Kapitola sa ešte načítava…");
    release();
    await landed(answer);
    await expectChapter(page, "slk-seb:HEB.12");
    await expect(add).toBeEnabled();
    await expect(add).toHaveText("+ Pridať Hebrejom 12:1");
    await expect(sheet(page).locator('[data-role="bookmarks-add-why"]')).toHaveCount(0);
    expect(await stored(page)).toEqual([]);
    await finish(opened);
  });

  test(`${label}: marked verses are one passage; a long text folds to three lines, one arrow or all at once`, async ({
    browser,
  }) => {
    const opened = await open(browser, profile);
    const { page } = opened;
    await page.goto("/ui/study?t=slk-seb&p=HEB.11&v=4-6");
    await page.waitForSelector('body[data-wasm-ready="true"]', { state: "attached", timeout: 30_000 });
    await expectChapter(page, "slk-seb:HEB.11");
    await openList(page, touch);
    await expect(control(page, "bookmarks-empty")).toContainText("dole");
    await expect(control(page, "bookmarks-edit")).toHaveCount(0);
    await expect(control(page, "bookmarks-add")).toHaveText("+ Pridať Hebrejom 11:4–6");
    await press(control(page, "bookmarks-add"), touch);
    await expect(rows(page)).toHaveCount(1);
    const [passage] = await stored(page);
    expect([passage.verse, passage.verseEnd]).toEqual([4, 6]);
    await press(control(page, "study-sheet-close"), touch);
    const [second] = await seed(page, [[8, 10]]);
    await openList(page, touch);
    await expect.poll(() => shownIds(page)).toEqual([second, passage.id]);

    const textOf = await verseTexts(page);
    await expect(row(page, passage.id).locator(".study-bookmark__label")).toHaveText("Hebrejom 11:4–6");
    for (const at of [4, 5, 6]) await expect(text(page, passage.id)).toContainText(`${at}${textOf(at)}`);
    const height = async (id: number): Promise<number> => (await text(page, id).boundingBox())?.height ?? 0;
    const line = await text(page, second).evaluate((el) => parseFloat(getComputedStyle(el).lineHeight));
    for (const id of [passage.id, second]) expect(await height(id)).toBeLessThanOrEqual(3 * line + 2);

    const arrow = row(page, passage.id).locator('[data-role="bookmark-unfold"]');
    await expect(arrow).toBeVisible();
    if (touch) await assertMinTapTarget(arrow, 44);
    await press(arrow, touch);
    await expect(arrow).toHaveAttribute("aria-expanded", "true");
    expect(await height(passage.id)).toBeGreaterThan(4 * line);
    expect(await height(second)).toBeLessThanOrEqual(3 * line + 2);

    const all = control(page, "bookmarks-unfold-all");
    await expect(all).toHaveText("Rozbaliť všetky");
    await press(all, touch);
    await expect(all).toHaveText("Zbaliť všetky");
    expect(await height(second)).toBeGreaterThan(4 * line);
    await press(all, touch);
    await expect(all).toHaveText("Rozbaliť všetky");
    expect(await height(passage.id)).toBeLessThanOrEqual(3 * line + 2);

    // The passage opens marked whole.
    await press(row(page, passage.id).locator('[data-role="bookmark-open"]'), touch);
    await expect(page).toHaveURL(/p=HEB\.11&v=4-6$/);
    await expect(page.locator('[data-role="study-verse"][data-selected="true"]')).toHaveCount(3);
    await finish(opened);
  });

  test(`${label}: a folder is edited as running text and saves itself; Pôvodný brings the Bible's text back`, async ({
    browser,
  }) => {
    const opened = await open(browser, profile);
    const { page } = opened;
    const [short, passage] = await seed(page, [1, [2, 3]]);
    const textOf = await verseTexts(page);
    await openList(page, touch);
    await press(control(page, "bookmarks-edit"), touch);
    await expect(control(page, "bookmarks-edit")).toHaveText("Hotovo");
    await expect(control(page, "bookmarks-edit-hint")).toContainText("#slovo#");
    // One text per saved place, not per verse; nothing to add or play meanwhile.
    await expect(control(page, "bookmark-edit")).toHaveCount(2);
    await expect(field(page, passage)).toHaveValue(`2 ${textOf(2)}\n3 ${textOf(3)}`);
    await expect(control(page, "bookmarks-add")).toBeHidden();
    await expect(control(page, "bookmarks-read")).toHaveCount(0);
    await expect(control(page, "bookmark-original")).toHaveCount(0);

    // Shorter, capitals, an empty line between the verses.
    const mine = "2 Predkovia #dostali svedectvo#.\n\n3 Vierou chápeme.";
    await field(page, passage).fill(mine);
    await expect.poll(() => edited(page, passage)).toBe(mine);
    // The field is as tall as its text: nothing is cut, nothing scrolls inside.
    const cut = await field(page, passage).evaluate((el) => el.scrollHeight - el.clientHeight);
    expect(cut).toBeLessThanOrEqual(1);
    // Nor is there room left under it: field and copy break their lines alike.
    const fonts = await row(page, passage).evaluate((el) =>
      [".study-bookmark__field", ".study-bookmark__copy"].map((part) => {
        const style = getComputedStyle(el.querySelector(part) as Element);
        return [style.fontSize, style.lineHeight, style.fontFamily, style.width].join(" ");
      }),
    );
    expect(fonts[0]).toBe(fonts[1]);
    expect(fonts[0]).toContain("18px");
    // The arrows walk from one text to the next and back.
    await field(page, passage).evaluate((el: HTMLTextAreaElement) => {
      el.focus();
      el.setSelectionRange(el.value.length, el.value.length);
    });
    await page.keyboard.press("ArrowDown");
    await expect(field(page, short)).toBeFocused();
    await page.keyboard.press("ArrowUp");
    await expect(field(page, passage)).toBeFocused();
    if (touch) {
      await assertMinTapTarget(row(page, passage).locator('[data-role="bookmark-delete"]'), 44);
      await assertMinTapTarget(row(page, passage).locator('[data-role="bookmark-original"]'), 44);
      await assertNoHorizontalOverflow(page);
    }

    // The last words are stored at once by Hotovo, and read as they were meant.
    await field(page, short).fill("Viera je istota.");
    await press(control(page, "bookmarks-edit"), touch);
    await expect.poll(() => edited(page, short)).toBe("Viera je istota.");
    await expect(text(page, short)).toHaveText("Viera je istota.");
    await expect(text(page, passage)).toContainText("DOSTALI SVEDECTVO");
    await expect(text(page, passage)).not.toContainText("#");
    await expect(text(page, passage).locator(".study-bookmark__gap")).toHaveCount(1);
    await page.reload();
    await page.waitForSelector('body[data-wasm-ready="true"]', { state: "attached", timeout: 30_000 });
    await expect(text(page, short)).toHaveText("Viera je istota.");

    // Pôvodný, and Späť for it; then a field emptied by hand stays empty until it is left.
    await press(control(page, "bookmarks-edit"), touch);
    await press(row(page, short).locator('[data-role="bookmark-original"]'), touch);
    await expect(field(page, short)).toHaveValue(textOf(1));
    await expect.poll(() => edited(page, short)).toBeNull();
    await press(page.locator('[data-role="study-notice-undo"]'), touch);
    await expect(field(page, short)).toHaveValue("Viera je istota.");
    await expect.poll(() => edited(page, short)).toBe("Viera je istota.");
    await field(page, short).fill("");
    await expect(field(page, short)).toHaveValue("");
    await page.keyboard.type("Nové");
    await expect(field(page, short)).toHaveValue("Nové");
    await expect.poll(() => edited(page, short)).toBe("Nové");
    await finish(opened);
  });

  test(`${label}: the bin deletes one place with Späť, and a passage grows by the verse before and after`, async ({
    browser,
  }) => {
    const opened = await open(browser, profile);
    const { page } = opened;
    const [one, two, three] = await seed(page, [1, 2, 39]);
    const textOf = await verseTexts(page);
    await openList(page, touch);
    await press(control(page, "bookmarks-edit"), touch);
    await field(page, two).fill("Moje slová.");
    await press(row(page, two).locator('[data-role="bookmark-delete"]'), touch);
    await expect(notice(page)).toContainText("Zmazané: Hebrejom 11:2");
    await expect.poll(() => shownIds(page)).toEqual([three, one]);
    // Späť: at its place, with the words written a moment ago.
    await press(page.locator('[data-role="study-notice-undo"]'), touch);
    await expect(notice(page)).toContainText("Záložka je späť");
    await expect.poll(async () => (await stored(page)).map((item) => item.verse)).toEqual([39, 2, 1]);
    const [last, back, first] = await stored(page);
    expect(back.edited).toBe("Moje slová.");
    await expect(field(page, back.id)).toHaveValue("Moje slová.");

    // Verse 1 has none before it, the chapter's last none after it.
    await expect(row(page, first.id).locator('[data-role="bookmark-verse-before"]')).toHaveCount(0);
    const after = row(page, last.id).locator('[data-role="bookmark-verse-after"]');
    await expect(after).toHaveText("+ verš 40 za");
    await press(after, touch);
    await expect(after).toHaveCount(0);
    await expect(field(page, last.id)).toHaveValue(`39 ${textOf(39)}\n40 ${textOf(40)}`);
    // An edited text keeps its words, the new verse joins it.
    await press(row(page, back.id).locator('[data-role="bookmark-verse-after"]'), touch);
    await expect(field(page, back.id)).toHaveValue(`2 Moje slová.\n3 ${textOf(3)}`);
    await press(row(page, back.id).locator('[data-role="bookmark-verse-before"]'), touch);
    await expect(field(page, back.id)).toHaveValue(`1 ${textOf(1)}\n2 Moje slová.\n3 ${textOf(3)}`);
    await expect(row(page, back.id).locator(".study-bookmark__label")).toHaveText("Hebrejom 11:1–3");
    const grown = (await stored(page)).find((item) => item.id === back.id);
    expect([grown?.verse, grown?.verseEnd, grown?.name]).toEqual([1, 3, "Hebrejom 11:1–3"]);
    await finish(opened);
  });
}

test("a text the server did not take stays on screen and is stored on the next try; Späť that fails keeps Späť", async ({
  browser,
}) => {
  const opened = await open(browser, PHONE_390);
  const { page } = opened;
  const [id] = await seed(page, [1]);
  let down = true;
  await page.route("**/bible/study/bookmarks/text", (route) =>
    down ? route.fulfill({ status: 503, contentType: "application/json", body: "{}" }) : route.continue(),
  );
  await openList(page, true);
  await control(page, "bookmarks-edit").tap();
  await field(page, id).fill("Napísané bez spojenia.");
  await expect(notice(page)).toContainText("Úprava sa zatiaľ neuložila");
  await expect(field(page, id)).toHaveValue("Napísané bez spojenia.");
  // Closed and opened again: the list from the server is older than the page.
  await control(page, "study-sheet-close").tap();
  await expect(sheet(page)).toHaveCount(0);
  await openList(page, true);
  await expect(text(page, id)).toHaveText("Napísané bez spojenia.");
  expect(await edited(page, id)).toBeNull();
  down = false;
  await expect.poll(() => edited(page, id), { timeout: 15_000 }).toBe("Napísané bez spojenia.");

  await page.route("**/bible/study/bookmarks", async (route) => {
    if (route.request().method() !== "POST" || down) return route.continue();
    down = true;
    return route.fulfill({
      status: 503,
      contentType: "application/json",
      body: JSON.stringify({ message: "Server je dočasne nedostupný" }),
    });
  });
  await control(page, "bookmarks-edit").tap();
  await row(page, id).locator('[data-role="bookmark-delete"]').tap();
  await expect(notice(page)).toContainText("Zmazané: Hebrejom 11:1");
  await page.locator('[data-role="study-notice-undo"]').tap();
  await expect(notice(page)).toContainText("Server je dočasne nedostupný");
  expect(await stored(page)).toEqual([]);
  await page.locator('[data-role="study-notice-undo"]').tap();
  await expect(notice(page)).toContainText("Záložka je späť");
  expect((await stored(page)).map((item) => item.edited)).toEqual(["Napísané bez spojenia."]);

  const deliberate = /Failed to load resource: the server responded with a status of 503\b|text not stored, trying again/;
  opened.errors.splice(0, opened.errors.length, ...opened.errors.filter((line) => !deliberate.test(line)));
  await finish(opened);
});

test("texts typed just before the page goes are stored, also behind a write with no answer yet", async ({ browser }) => {
  const opened = await open(browser, PHONE_390);
  const { page } = opened;
  const [one, two, three] = await seed(page, [1, 2, 3]);
  // The first text hangs on its way; the others wait for it in the queue.
  let hung = 0;
  await page.route("**/bible/study/bookmarks/text", (route) => {
    if (route.request().postDataJSON().id !== one) return route.continue();
    hung += 1;
  });
  await openList(page, true);
  await control(page, "bookmarks-edit").tap();
  await field(page, one).fill("Prvý.");
  await expect.poll(() => hung).toBe(1);
  await field(page, two).fill("Druhý.");
  await field(page, three).fill("Tretí.");
  expect(await edited(page, two)).toBeNull();
  // The browser asks before it drops the text still on its way.
  let asked = 0;
  page.on("dialog", (dialog) => {
    asked += 1;
    return dialog.accept();
  });
  await page.reload();
  expect(asked).toBe(1);
  await expect.poll(async () => [await edited(page, two), await edited(page, three)]).toEqual(["Druhý.", "Tretí."]);
  // The hanging text was cut off by the reload: the page says so while it goes.
  opened.errors.splice(0, opened.errors.length, ...opened.errors.filter((line) => !/text not stored, trying again/.test(line)));
  await finish(opened);
});

test("the old rename and order routes are gone; an empty delete is refused in Slovak", async ({ browser }) => {
  const opened = await open(browser, PHONE_390);
  const { page } = opened;
  const [id] = await seed(page, [1]);
  const answers = await page.evaluate(async (id) => {
    const patch = await fetch(`/bible/study/bookmarks/${id}`, {
      method: "PATCH",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ name: "Nedeľa" }),
    });
    const empty = await fetch("/bible/study/bookmarks/delete", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ ids: [] }),
    });
    const order = await fetch("/bible/study/bookmarks/order", {
      method: "PUT",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ ids: [id] }),
    });
    return { patch: patch.status, order: order.status, empty: { status: empty.status, body: await empty.json() } };
  }, id);
  expect([404, 405]).toContain(answers.patch);
  expect([404, 405]).toContain(answers.order);
  expect(answers.empty).toEqual({ status: 422, body: { message: "Nie je čo zmazať" } });
  const deliberate = /Failed to load resource: the server responded with a status of (404|405|422)\b/;
  expect(opened.errors.filter((text) => deliberate.test(text))).toHaveLength(3);
  opened.errors.splice(0, opened.errors.length, ...opened.errors.filter((text) => !deliberate.test(text)));
  expect((await stored(page)).map((item) => item.name)).toEqual(["Hebrejom 11:1"]);
  await finish(opened);
});
