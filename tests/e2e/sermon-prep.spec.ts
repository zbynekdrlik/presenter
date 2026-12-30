/**
 * #851 E1 + E2 — the preacher's path with no middleman: a verse in the reader
 * goes to a sermon, its text is edited (#1150), is saved, and the stored slides
 * carry the truthful reference. Nothing reaches a wall (T11).
 */
import { test, expect, type Page } from "@playwright/test";
import {
  answer,
  assertNoHorizontalOverflow,
  PHONE_390,
  useTestServer,
} from "./support";
import { field, finish, gateRoute, openStudy, openVerseSheet } from "./study-support";
import {
  CUT_OFF,
  dropDeliberate,
  HEB_11_1,
  HEB_11_1_LINE,
  role,
  saved,
  sermonsOf,
  startEditing,
  stopEditing,
  text,
  typeAtOnce,
} from "./sermon-support";

test.describe.configure({ timeout: 180_000 });

const app = useTestServer();
const sermons = sermonsOf(app);

/** By id: the list runs by service date, so older tests' sermons come first. */
const openRow = (page: Page, id: string) =>
  page.locator(`[data-role="sermon-row"][data-sermon-id="${id}"] [data-role="sermon-open"]`).tap();
/** #936: the add sheet's row of the sermon `id`. */
const addRow = (page: Page, id: string) =>
  page.locator(`[data-role="add-to-sermon-row"][data-sermon-id="${id}"]`);
const sermonPage = (id: string) => `/ui/study?view=sermon&id=${id}`;

/** The preacher used this sermon last. */
const usedLast = (id: string) => async (page: Page) => {
  await page.addInitScript((sermon) => {
    localStorage.setItem("presenter:study.activeSermon", JSON.stringify(sermon));
  }, id);
};

/** The first place's "⋯" and the bin in it. */
async function deleteFirst(page: Page) {
  const first = role(page, "sermon-item").first();
  await first.locator('[data-role="sermon-item-menu"]').tap();
  await first.locator('[data-role="sermon-item-delete"]').tap();
}

const SHORT = `${HEB_11_1_LINE}\nje zárukou`;
/** One slide of it is longer than the server takes. */
const TOO_LONG = `${SHORT}\n\n—\n${"slovo ".repeat(800)}`;
const WRITES = /\/bible\/sermons\/[^/]+\/text$/;

test("a verse goes from the reader to a new sermon and is cut into a truthful slide", async ({ browser }) => {
  const opened = await openStudy(browser, app.baseURL, PHONE_390);
  const { page } = opened;
  await openVerseSheet(page, 1);
  await role(page, "verse-add-to-sermon").tap();

  await expect(role(page, "add-to-sermon")).toBeVisible();
  await role(page, "add-to-new-sermon").tap();
  await expect(role(page, "study-notice")).toContainText("Pridané do kázne");

  await role(page, "study-sermons").tap();
  await expect(role(page, "sermon-list")).toHaveAttribute("data-state", "ready");
  const row = role(page, "sermon-row").first();
  await expect(row).toHaveAttribute("data-active", "true");
  await expect(row).toContainText("1 miesto · 1 slajd");
  await row.locator('[data-role="sermon-open"]').tap();

  await expect(role(page, "sermon-editor")).toHaveAttribute("data-state", "ready");
  const item = role(page, "sermon-item");
  await expect(item).toHaveAttribute("data-label", "Hebrejom 11:1 (SEB)");

  await startEditing(page);
  await expect(text(page)).toHaveValue(`${HEB_11_1_LINE}\n${HEB_11_1}`);
  await text(page).fill(`${HEB_11_1_LINE}\n#Viera# je zárukou toho, v čo dúfame,`);
  await saved(page);
  await assertNoHorizontalOverflow(page);
  await stopEditing(page);
  await expect(item).toHaveAttribute("data-label", "Hebrejom 11:1a (SEB)");

  // The server's own slide: the text the wall would get.
  const id = new URL(page.url()).searchParams.get("id") as string;
  const stored = await sermons.read(id);
  expect(stored.slides).toHaveLength(1);
  expect(stored.slides[0].mainReference).toBe("Hebrejom 11:1a (SEB)");
  expect(stored.slides[0].mainText).toContain("VIERA je zárukou toho, v čo dúfame");

  // A reload shows what was saved.
  await page.reload();
  await expect(item).toHaveAttribute("data-label", "Hebrejom 11:1a (SEB)");
  await expect(role(page, "sermon-item-text")).toHaveText("VIERA je zárukou toho, v čo dúfame,");
  await finish(opened);
});

test("a selected range goes into a new sermon as one place, and the next add asks again (#936)", async ({ browser }) => {
  const older = await sermons.create("Stará kázeň", [3], "2026-01-04");
  // The prod case: a remembered old sermon must not take the passage.
  const opened = await openStudy(browser, app.baseURL, PHONE_390, undefined, undefined, usedLast(older));
  const { page } = opened;
  await openVerseSheet(page, 1);
  const range = role(page, "verse-range");
  await expect(range).toBeVisible();
  await expect(role(page, "verse-range-count")).toHaveText("1 verš");
  await expect(role(page, "verse-range-shrink")).toBeDisabled();
  for (let step = 0; step < 10; step += 1) {
    await role(page, "verse-range-grow").tap();
  }
  await expect(role(page, "verse-range-count")).toHaveText("11 veršov");
  await expect(page).toHaveURL(/v=1-11(&|$)/);
  await expect(role(page, "verse-actions")).toContainText("Hebrejom 11:1-11 (SEB)");
  await expect(role(page, "verse-add-to-sermon")).toHaveText("Pridať do kázne (11 veršov)");
  await role(page, "verse-range-shrink").tap();
  await expect(role(page, "verse-range-count")).toHaveText("10 veršov");
  await role(page, "verse-range-grow").tap();

  await role(page, "verse-add-to-sermon").tap();
  const sheet = role(page, "add-to-sermon");
  await expect(sheet).toBeVisible();
  await expect(role(page, "add-to-sermon-passage")).toHaveText("Hebrejom 11:1-11 (SEB)");
  // "Nová kázeň" comes first, then the newest service date.
  await expect(sheet.locator(".study-list > *").first()).toHaveAttribute("data-role", "add-to-new-sermon");
  await expect(addRow(page, older)).toContainText("naposledy");
  expect((await sermons.read(older)).places).toHaveLength(1);
  await assertNoHorizontalOverflow(page);
  const created = page.waitForResponse(
    (response) => response.request().method() === "POST" && new URL(response.url()).pathname === "/bible/sermons",
  );
  await role(page, "add-to-new-sermon").tap();
  const id = ((await (await created).json()) as { id: string }).id;
  await expect(role(page, "study-notice")).toContainText("Pridané do kázne");
  await expect(sheet).toHaveCount(0);
  const fresh = await sermons.read(id);
  expect(fresh.places.map((place) => place.label)).toEqual(["Hebrejom 11:1-11 (SEB)"]);
  // #937: nobody picked a second language, so no slide carries one.
  expect(fresh.secondaryTranslation).toBeNull();
  expect(fresh.slides.length).toBeGreaterThan(0);
  expect(fresh.slides.every((slide) => slide.secondaryText === "")).toBe(true);
  expect((await sermons.read(older)).places).toHaveLength(1);

  // The next add asks again; the new sermon is now the one marked.
  await openVerseSheet(page, 12);
  await role(page, "verse-add-to-sermon").tap();
  await expect(sheet).toBeVisible();
  await expect(addRow(page, id)).toContainText("naposledy");
  await addRow(page, id).tap();
  await expect(role(page, "study-notice")).toContainText("Pridané do kázne");
  // The first add's notice may still stand there: the sermon itself tells.
  await expect.poll(async () => (await sermons.read(id)).places.length).toBe(2);
  expect((await sermons.read(older)).places).toHaveLength(1);
  await finish(opened);
});

test("a sermon deleted while the sheet is open: the tap says so and its row goes (#936)", async ({ browser }) => {
  const gone = await sermons.create("Zmazaná medzitým");
  const opened = await openStudy(browser, app.baseURL, PHONE_390);
  const { page } = opened;
  await openVerseSheet(page, 2);
  await role(page, "verse-add-to-sermon").tap();
  await expect(addRow(page, gone)).toBeVisible();
  await sermons.remove(gone);

  await addRow(page, gone).tap();
  await expect(role(page, "study-notice")).toContainText("Kázeň už neexistuje");
  await expect(addRow(page, gone)).toHaveCount(0);
  await expect(role(page, "add-to-sermon")).toBeVisible();
  // The deliberate 404 of the deleted sermon's own read.
  dropDeliberate(opened, "404");
  await finish(opened);
});

test("the second language is the preacher's visible choice, none by default (#937)", async ({ browser }) => {
  const id = await sermons.create("Druhý preklad", [1]);
  const opened = await openStudy(browser, app.baseURL, PHONE_390, sermonPage(id), null);
  const { page } = opened;
  await expect(role(page, "sermon-editor")).toHaveAttribute("data-state", "ready");
  const choice = role(page, "sermon-secondary");
  await expect(choice).toHaveValue("");
  await expect(choice.locator("option:checked")).toHaveText("žiadny");
  expect((await sermons.read(id)).slides[0].secondaryText).toBe("");
  const secondaryLine = page.locator('[data-role="sermon-slide"] .sermon-slide__text--secondary');

  // A write that fails (a malformed answer) puts the choice back.
  await page.route(`**/bible/sermons/${id}`, async (route) => {
    if (route.request().method() === "PATCH") {
      await route.fulfill({ status: 200, contentType: "application/json", body: "not-json" });
    } else {
      await route.fallback();
    }
  });
  await choice.selectOption("eng-kjv");
  await expect(choice).toHaveValue("");
  expect((await sermons.read(id)).secondaryTranslation).toBeNull();
  await page.unroute(`**/bible/sermons/${id}`);

  await choice.selectOption("eng-kjv");
  await saved(page);
  await expect.poll(async () => (await sermons.read(id)).secondaryTranslation).toBe("eng-kjv");
  const bilingual = await sermons.read(id);
  expect(bilingual.slides[0].secondaryText).toContain("faith");
  expect(bilingual.slides[0].secondaryReference).toContain("(KJV)");
  // What the preacher sees in Slajdy: the second line under the verse.
  await role(page, "sermon-preview-open").tap();
  await expect(secondaryLine.first()).toContainText("faith");
  await page.goBack();
  await expect(role(page, "sermon-preview-open")).toBeVisible();

  await page.reload();
  await expect(choice).toHaveValue("eng-kjv");
  await choice.selectOption("");
  await saved(page);
  await expect.poll(async () => (await sermons.read(id)).secondaryTranslation).toBeNull();
  expect((await sermons.read(id)).slides[0].secondaryText).toBe("");
  await role(page, "sermon-preview-open").tap();
  await expect(role(page, "sermon-slide").first()).toBeVisible();
  await expect(secondaryLine).toHaveCount(0);
  await finish(opened);
});

test("the last sermon is only marked in the sheet, never chosen, and Späť takes the verse back", async ({ browser }) => {
  const id = await sermons.create("Aktívna", [3]);
  const opened = await openStudy(browser, app.baseURL, PHONE_390, undefined, undefined, usedLast(id));
  const { page } = opened;
  await openVerseSheet(page, 2);
  await role(page, "verse-add-to-sermon").tap();
  // #936 (owner 2026-11-12): "Musí mi vždy dať na výber" — nothing is added
  // before the preacher picks.
  await expect(role(page, "add-to-sermon")).toBeVisible();
  await expect(addRow(page, id)).toContainText("naposledy");
  expect(await sermons.order(id)).toEqual([3]);
  await addRow(page, id).tap();
  await expect(role(page, "study-notice")).toContainText("Pridané do kázne „Aktívna“");
  expect(await sermons.order(id)).toEqual([3, 2]);

  await role(page, "study-notice-undo").tap();
  await expect(role(page, "study-notice")).toContainText("Vrátené späť");
  expect(await sermons.order(id)).toEqual([3]);
  await finish(opened);
});

test("a search hit adds to the sermon picked in the sheet, words from the editor lead there", async ({ browser }) => {
  const id = await sermons.create("Hľadanie");
  const opened = await openStudy(browser, app.baseURL, PHONE_390, sermonPage(id), null);
  const { page } = opened;
  await expect(role(page, "sermon-empty")).toBeVisible();

  await role(page, "sermon-add-field").fill("heb 11 2-3");
  await role(page, "sermon-add-field").press("Enter");
  await expect(role(page, "sermon-item")).toHaveAttribute("data-label", "Hebrejom 11:2-3 (SEB)");

  await role(page, "sermon-add-field").fill("viera zárukou");
  await role(page, "sermon-add-field").press("Enter");
  await expect(role(page, "search-results")).toHaveAttribute("data-state", "ready");
  await role(page, "search-hit-add").first().tap();
  await expect(addRow(page, id)).toContainText("naposledy");
  await addRow(page, id).tap();
  await expect(role(page, "study-notice")).toContainText("Pridané do kázne „Hľadanie“");
  expect((await sermons.read(id)).places).toHaveLength(2);
  await expect(field(page)).toBeVisible();
  await finish(opened);
});

test("a text whose save fails stays on screen and the next try stores it", async ({ browser }) => {
  const id = await sermons.create("Výpadok", [1]);
  const opened = await openStudy(browser, app.baseURL, PHONE_390, sermonPage(id), null);
  const { page } = opened;
  await expect(role(page, "sermon-item")).toBeVisible();
  await startEditing(page);

  await page.route(WRITES, (route) => route.abort());
  await text(page).fill(SHORT);
  await expect(role(page, "sermon-save")).toHaveAttribute("data-save-state", "error");
  await expect(text(page)).toHaveValue(SHORT);
  expect((await sermons.read(id)).revision).toBe(1);

  await page.unroute(WRITES);
  await role(page, "sermon-save-retry").tap();
  await saved(page);
  await expect(role(page, "sermon-problem")).toHaveCount(0);
  expect((await sermons.read(id)).text).toBe(SHORT);
  // Only the aborted request's own console line: a panic here must still fail.
  dropDeliberate(opened, ...CUT_OFF);
  await finish(opened);
});

test("a text is stored even when the preacher leaves the sermon at once", async ({ browser }) => {
  const id = await sermons.create("Odchod", [1]);
  const opened = await openStudy(browser, app.baseURL, PHONE_390, sermonPage(id), null);
  const { page } = opened;
  await expect(role(page, "sermon-item")).toBeVisible();

  await startEditing(page);
  // Inside the pause the save waits for; the answer lands on a closed editor.
  await typeAtOnce(page, SHORT, '[data-role="study-sermons"]');
  await expect(role(page, "sermon-list")).toHaveAttribute("data-state", "ready");
  await expect.poll(async () => (await sermons.read(id)).text).toBe(SHORT);
  await finish(opened);
});

/** The editor waited for the next frame to keep the place on screen, and the
 * whole page stopped when the sermon was closed by then. */
test("the page goes on when the preacher leaves right after Upraviť", async ({ browser }) => {
  const id = await sermons.create("Rýchly odchod", [1]);
  const opened = await openStudy(browser, app.baseURL, PHONE_390, sermonPage(id), null);
  const { page } = opened;
  await expect(role(page, "sermon-item")).toBeVisible();

  // Both in one task: no frame comes between them.
  await page.evaluate(() => {
    for (const button of ["sermon-edit", "study-sermons"]) {
      document.querySelector<HTMLElement>(`[data-role="${button}"]`)!.click();
    }
  });
  await expect(role(page, "sermon-list")).toHaveAttribute("data-state", "ready");
  await openRow(page, id);
  await expect(role(page, "sermon-item")).toBeVisible();
  await finish(opened);
});

test("a save that failed goes out by itself when the preacher comes back", async ({ browser }) => {
  const id = await sermons.create("Návrat", [1]);
  const opened = await openStudy(browser, app.baseURL, PHONE_390, sermonPage(id), null);
  const { page } = opened;
  await expect(role(page, "sermon-item")).toBeVisible();
  await startEditing(page);

  await page.route(WRITES, (route) => route.abort());
  await text(page).fill(SHORT);
  await expect(role(page, "sermon-save")).toHaveAttribute("data-save-state", "error");
  await role(page, "study-sermons").tap();
  await expect(role(page, "sermon-list")).toHaveAttribute("data-state", "ready");
  await page.unroute(WRITES);

  await openRow(page, id);
  await expect(role(page, "sermon-item-text")).toHaveText("je zárukou");
  await saved(page);
  expect((await sermons.read(id)).text).toBe(SHORT);
  dropDeliberate(opened, ...CUT_OFF);
  await finish(opened);
});

test("a text whose answer got lost on the way is stored, and the page says so by itself", async ({ browser }) => {
  const id = await sermons.create("Stratená odpoveď", [1]);
  const opened = await openStudy(browser, app.baseURL, PHONE_390, sermonPage(id), null);
  const { page } = opened;
  await expect(role(page, "sermon-item")).toBeVisible();
  await startEditing(page);

  // The server has the text a moment before the answer is thrown away, so the
  // route stays: taken off in that moment it would let the answer through.
  let areLost = true;
  await page.route(WRITES, async (route) => {
    if (!areLost) return route.continue();
    await route.fetch();
    await route.abort();
  });
  await text(page).fill(SHORT);
  await expect.poll(async () => (await sermons.read(id)).text).toBe(SHORT);
  areLost = false;
  // The other device's verse makes the page read the sermon again at the latest.
  await sermons.addVerses(id, 2);
  await expect(text(page)).toHaveValue(new RegExp("Hebrejom 11:2"));
  await saved(page);
  await expect(role(page, "sermon-problem")).toHaveCount(0);
  // What waits for a stored text is not refused any more.
  await stopEditing(page);
  await role(page, "sermon-add-field").fill("heb 11 3");
  await role(page, "sermon-add-field").press("Enter");
  await expect.poll(async () => sermons.order(id)).toEqual([1, 2, 3]);
  dropDeliberate(opened, ...CUT_OFF);
  await finish(opened);
});

test("a text the server already holds is stored, also when its second try fails", async ({ browser }) => {
  const id = await sermons.create("Druhý pokus", [1]);
  const opened = await openStudy(browser, app.baseURL, PHONE_390, sermonPage(id), null);
  const { page } = opened;
  await expect(role(page, "sermon-item")).toBeVisible();
  await startEditing(page);

  // The first answer gets lost and the sermon is read again; before that read
  // is answered the field is left, so the same text goes out once more.
  let writes = 0;
  let failSecond = () => {};
  const second = new Promise<void>((done) => (failSecond = done));
  await page.route(WRITES, async (route) => {
    writes += 1;
    await (writes === 1 ? route.fetch() : second);
    await route.abort();
  });
  const read = new RegExp(`/bible/sermons/${id}$`);
  const answerRead = await gateRoute(page, read);
  const asked = page.waitForRequest(read);
  await text(page).fill(SHORT);
  await asked;
  await expect(role(page, "sermon-save")).toHaveAttribute("data-save-state", "error");
  await text(page).blur();
  await expect.poll(() => writes).toBe(2);
  const answered = page.waitForResponse(read);
  answerRead();
  await answered;
  failSecond();
  await saved(page);
  await expect(role(page, "sermon-problem")).toHaveCount(0);
  dropDeliberate(opened, ...CUT_OFF);
  await finish(opened);
});

test("a read that never answers does not hold the text back", async ({ browser }) => {
  const id = await sermons.create("Stojaca odpoveď", [1]);
  const opened = await openStudy(browser, app.baseURL, PHONE_390, sermonPage(id), null);
  const { page } = opened;
  await expect(role(page, "sermon-item")).toBeVisible();
  await startEditing(page);

  // Another device was first, and the read of its text stands still.
  await page.route(WRITES, (route) =>
    route.fulfill({ status: 409, json: { message: "sermon changed on another device" } }),
  );
  const read = new RegExp(`/bible/sermons/${id}$`);
  await page.route(read, () => undefined);
  const asked = page.waitForRequest(read);
  await text(page).fill(SHORT);
  await asked;
  await expect(role(page, "sermon-save")).toHaveAttribute("data-save-state", "error", { timeout: 25_000 });
  await page.unroute(WRITES);
  await page.unroute(read);
  await role(page, "sermon-save-retry").tap();
  await saved(page);
  expect((await sermons.read(id)).text).toBe(SHORT);
  dropDeliberate(opened, "409", ...CUT_OFF);
  await finish(opened);
});

test("a text the server refuses is not sent again until the preacher changes it", async ({ browser }) => {
  const id = await sermons.create("Pridlhý slajd", [1]);
  const opened = await openStudy(browser, app.baseURL, PHONE_390, sermonPage(id), null);
  const { page } = opened;
  await expect(role(page, "sermon-item")).toBeVisible();
  await startEditing(page);
  let sent = 0;
  page.on("request", (request) => {
    if (WRITES.test(request.url())) sent += 1;
  });

  await text(page).fill(TOO_LONG);
  await expect(role(page, "sermon-save")).toHaveAttribute("data-save-state", "error");
  await expect(role(page, "sermon-problem")).toContainText("4000 znakov");
  await sermons.addVerses(id, 2);
  await expect(text(page)).toHaveValue(new RegExp("Hebrejom 11:2"));
  // Longer than the pause before a save.
  await page.waitForTimeout(1_100);
  expect(sent).toBe(1);
  await expect(role(page, "sermon-problem")).toContainText("4000 znakov");

  await text(page).fill(SHORT);
  await saved(page);
  expect((await sermons.read(id)).text).toBe(SHORT);
  dropDeliberate(opened, "422");
  await finish(opened);
});

test("a text shortened while the server is refusing the long one is stored", async ({ browser }) => {
  const id = await sermons.create("Skrátený včas", [1]);
  const opened = await openStudy(browser, app.baseURL, PHONE_390, sermonPage(id), null);
  const { page } = opened;
  await expect(role(page, "sermon-item")).toBeVisible();
  await startEditing(page);

  const release = await gateRoute(page, WRITES);
  const long = page.waitForRequest(WRITES);
  await text(page).fill(TOO_LONG);
  await long;
  await text(page).fill(SHORT);
  // Past the save's pause, so its timer finds the long text on its way.
  await page.waitForTimeout(1_100);
  release();
  await saved(page);
  expect((await sermons.read(id)).text).toBe(SHORT);
  await expect(role(page, "sermon-problem")).toHaveCount(0);
  dropDeliberate(opened, "422");
  await finish(opened);
});

test("a shortened text goes out at once when the page is left", async ({ browser }) => {
  const id = await sermons.create("Skrátený a preč", [1]);
  const opened = await openStudy(browser, app.baseURL, PHONE_390, sermonPage(id), null);
  const { page } = opened;
  await expect(role(page, "sermon-item")).toBeVisible();
  await startEditing(page);
  await text(page).fill(TOO_LONG);
  await expect(role(page, "sermon-save")).toHaveAttribute("data-save-state", "error");

  // The page's own clock: the save's pause is longer than this wait.
  const sent = await page.evaluate(async (written) => {
    const asked = window.fetch;
    let writes = 0;
    window.fetch = (input, init) => {
      const method = init?.method ?? (input instanceof Request ? input.method : "GET");
      if (method === "PUT") writes += 1;
      return asked(input, init);
    };
    const field = document.querySelector('[data-role="sermon-text-edit"]') as HTMLTextAreaElement;
    field.value = written;
    field.dispatchEvent(new Event("input", { bubbles: true }));
    window.dispatchEvent(new Event("pagehide"));
    await new Promise((done) => setTimeout(done, 100));
    window.fetch = asked;
    return writes;
  }, SHORT);
  expect(sent).toBe(1);
  await saved(page);
  expect((await sermons.read(id)).text).toBe(SHORT);
  dropDeliberate(opened, "422");
  await finish(opened);
});

test("a server with an older sermon than the page is not asked without end", async ({ browser }) => {
  const id = await sermons.create("Obnovená záloha", [1]);
  await sermons.write(id, `${HEB_11_1_LINE}\nViera je`);
  const opened = await openStudy(browser, app.baseURL, PHONE_390, sermonPage(id), null);
  const { page } = opened;
  await expect(role(page, "sermon-item")).toBeVisible();
  await startEditing(page);

  // As after a restored backup: every write conflicts with an older revision.
  const older = { ...(await sermons.read(id)), revision: 0 };
  let sent = 0;
  await page.route(WRITES, async (route) => {
    sent += 1;
    await route.fulfill({ status: 409, json: { message: "sermon changed on another device" } });
  });
  await page.route(new RegExp(`/bible/sermons/${id}$`), (route) => route.fulfill({ json: older }));
  await text(page).fill(SHORT);
  await expect(role(page, "sermon-save")).toHaveAttribute("data-save-state", "error");
  await page.waitForTimeout(1_100);
  expect(sent).toBe(1);
  await expect(text(page)).toHaveValue(SHORT);
  dropDeliberate(opened, "409");
  await finish(opened);
});

test("a text typed while a verse is being added is saved after it", async ({ browser }) => {
  const id = await sermons.create("Pomaly", [1]);
  const opened = await openStudy(browser, app.baseURL, PHONE_390, sermonPage(id), null);
  const { page } = opened;
  await expect(role(page, "sermon-item")).toHaveCount(1);

  const release = await gateRoute(page, /\/bible\/sermons\/[^/]+\/passages$/);
  await role(page, "sermon-add-field").fill("heb 11 2");
  await role(page, "sermon-add-field").press("Enter");
  await startEditing(page);
  await text(page).fill(SHORT);
  // Past the save's pause, so its timer finds the add holding the queue.
  await page.waitForTimeout(1_100);
  await expect(role(page, "sermon-save")).toHaveAttribute("data-save-state", "saving");
  release();
  await expect(text(page)).toHaveValue(new RegExp(`^${SHORT.replace(/[()]/g, "\\$&")}\n\nHebrejom 11:2 \\(SEB\\)\n`));
  await saved(page);
  const stored = await sermons.read(id);
  expect(stored.places.map((place) => [place.verseStart, place.bibleText])).toEqual([[1, false], [2, true]]);
  expect(stored.text).toBe(await text(page).inputValue());
  await finish(opened);
});

test("an old answer never takes back a saved text", async ({ browser }) => {
  const id = await sermons.create("Stará odpoveď", [1]);
  const opened = await openStudy(browser, app.baseURL, PHONE_390, sermonPage(id), null);
  const { page } = opened;
  await expect(role(page, "sermon-item")).toBeVisible();

  // The reload of the return trip reads before the typing and answers after it.
  let release = () => {};
  const held = new Promise<void>((resolve) => (release = resolve));
  let stalled = 0;
  let landed = false;
  await page.route(new RegExp(`/bible/sermons/${id}$`), async (route) => {
    const answer = await route.fetch();
    stalled += 1;
    await held;
    await route.fulfill({ response: answer });
    landed = true;
  });
  await role(page, "study-sermons").tap();
  await openRow(page, id);
  await expect.poll(() => stalled).toBeGreaterThanOrEqual(1);
  await startEditing(page);
  await text(page).fill(`${HEB_11_1_LINE}\nje`);
  await saved(page);
  release();
  await expect.poll(() => landed).toBe(true);
  await expect(text(page)).toHaveValue(`${HEB_11_1_LINE}\nje`);
  await text(page).press("Control+End");
  await text(page).pressSequentially(" zárukou");
  await saved(page);
  await expect.poll(async () => (await sermons.read(id)).text).toBe(SHORT);
  await finish(opened);
});

test("Späť of a delete keeps what was typed since", async ({ browser }) => {
  const id = await sermons.create("Späť a ťuknutie", [1, 2]);
  await sermons.write(id, `${SHORT}\n\nHebrejom 11:2 (SEB)\ndruhý`);
  const opened = await openStudy(browser, app.baseURL, PHONE_390, sermonPage(id), null);
  const { page } = opened;
  await expect(role(page, "sermon-item")).toHaveCount(2);

  await deleteFirst(page);
  await expect(role(page, "sermon-item")).toHaveCount(1);
  await startEditing(page);
  await expect(text(page)).toHaveValue("Hebrejom 11:2 (SEB)\ndruhý");
  await text(page).press("Control+End");
  await text(page).pressSequentially(" verš");
  await role(page, "study-notice-undo").tap();
  const whole = `${SHORT}\n\nHebrejom 11:2 (SEB)\ndruhý verš`;
  await expect(text(page)).toHaveValue(whole);
  await saved(page);
  expect((await sermons.read(id)).text).toBe(whole);
  await finish(opened);
});

test("a double tap creates one sermon and adds one verse", async ({ browser }) => {
  const opened = await openStudy(browser, app.baseURL, PHONE_390, "/ui/study?view=sermons", null);
  const { page } = opened;
  const writes: string[] = [];
  page.on("request", (request) => {
    if (request.method() === "POST") writes.push(new URL(request.url()).pathname);
  });
  // A second write would land after the first: only the wait can show it.
  const written = async (ending: RegExp, count: number) => {
    await page.waitForTimeout(1_000);
    expect(writes.filter((path) => ending.test(path))).toHaveLength(count);
  };
  await expect(role(page, "sermon-list")).toHaveAttribute("data-state", "ready");
  await role(page, "sermon-new-open").tap();
  await role(page, "sermon-new-date").fill("2032-05-02");
  await role(page, "sermon-new-title").fill("Dvojité");
  await role(page, "sermon-new-create").dblclick();
  await expect(role(page, "sermon-title")).toHaveText("Dvojité");
  const id = new URL(page.url()).searchParams.get("id") as string;
  await written(/\/bible\/sermons$/, 1);

  // Enter twice in the field: it keeps its text until the verse is in.
  await role(page, "sermon-add-field").fill("heb 11 2");
  await page.evaluate(() => {
    const field = document.querySelector('[data-role="sermon-add-field"]') as HTMLInputElement;
    const form = field.form as HTMLFormElement;
    form.requestSubmit();
    form.requestSubmit();
  });
  await expect(role(page, "sermon-item")).toHaveCount(1);
  await written(/\/passages$/, 1);
  await expect(role(page, "sermon-add-field")).toHaveValue("");

  await page.goto(`${app.baseURL}/ui/study?view=search&q=viera&t=slk-seb`);
  await expect(role(page, "search-results")).toHaveAttribute("data-state", "ready");
  await role(page, "search-hit-add").first().tap();
  await addRow(page, id).dblclick();
  await expect(role(page, "study-notice")).toContainText("Pridané do kázne „Dvojité“");
  await written(/\/passages$/, 2);
  expect((await sermons.read(id)).places).toHaveLength(2);
  await finish(opened);
});

test("an edit survives another device's write, and both are kept", async ({ browser }) => {
  const id = await sermons.create("Dve zariadenia", [1, 2]);
  const opened = await openStudy(browser, app.baseURL, PHONE_390, sermonPage(id), null);
  const { page } = opened;
  await expect(role(page, "sermon-item")).toHaveCount(2);

  // Another device, in the moment before this save: an earlier write would
  // reach the open editor through the socket and no conflict would happen.
  let raced = false;
  await page.route(WRITES, async (route) => {
    if (!raced) {
      raced = true;
      await sermons.addVerses(id, 3);
    }
    await route.continue();
  });
  await startEditing(page);
  await text(page).fill((await text(page).inputValue()).replace(HEB_11_1, "je zárukou"));
  await expect(role(page, "study-notice")).toContainText("Pridali sa zmeny z iného zariadenia");
  await expect(text(page)).toHaveValue(/Hebrejom 11:3 \(SEB\)/);
  await saved(page);
  const stored = await sermons.read(id);
  expect(stored.places.map((place) => place.verseStart)).toEqual([1, 2, 3]);
  expect(stored.text).toContain(SHORT);
  // The deliberate conflict's own console line.
  dropDeliberate(opened, "409");
  await finish(opened);
});

test("Späť on an added verse reaches the open editor", async ({ browser }) => {
  const id = await sermons.create("Späť v editore");
  const opened = await openStudy(browser, app.baseURL, PHONE_390, undefined, undefined, usedLast(id));
  const { page } = opened;
  await openVerseSheet(page, 2);
  await role(page, "verse-add-to-sermon").tap();
  await addRow(page, id).tap();
  await expect(role(page, "study-notice-undo")).toBeVisible();
  await role(page, "study-sermons").tap();
  await openRow(page, id);
  await expect(role(page, "sermon-item")).toHaveCount(1);

  await role(page, "study-notice-undo").tap();
  await expect(role(page, "sermon-item")).toHaveCount(0);
  await expect(role(page, "sermon-empty")).toBeVisible();
  await expect.poll(async () => (await sermons.read(id)).text).toBe("");
  await finish(opened);
});

test("a new sermon gets its date; a deleted one leaves the list and the device", async ({ browser }) => {
  const opened = await openStudy(browser, app.baseURL, PHONE_390, "/ui/study?view=sermons", null);
  const { page } = opened;
  await expect(role(page, "sermon-list")).toHaveAttribute("data-state", "ready");
  await role(page, "sermon-new-open").tap();
  await role(page, "sermon-new-date").fill("2031-03-02");
  await role(page, "sermon-new-title").fill("Veľká noc");
  await role(page, "sermon-new-create").tap();
  await expect(role(page, "sermon-title")).toHaveText("Veľká noc");
  await expect(role(page, "sermon-date")).toHaveText("ne 2. 3.");

  await role(page, "study-sermons").tap();
  const row = page.locator('[data-role="sermon-row"][data-date="2031-03-02"]');
  await expect(row).toHaveAttribute("data-active", "true");
  await row.locator('[data-role="sermon-delete"]').tap();
  await expect(role(page, "question")).toContainText("Zmazať kázeň „Veľká noc“?");
  await answer(page, true);
  await expect(row).toHaveCount(0);
  const active = await page.evaluate(() => localStorage.getItem("presenter:study.activeSermon"));
  expect(active).toBeNull();
  await finish(opened);
});

test("a sermon opened on its own leads back to the verses (owner, 2026-11-06)", async ({ browser }) => {
  // The reader was here before: Biblia must land on that place, not a default.
  const id = await sermons.create("Späť k veršom");
  const opened = await openStudy(browser, app.baseURL, PHONE_390);
  const { page } = opened;
  // A reopened tab: the history starts on the sermon, so ◀ has nowhere to go.
  await page.goto(`${app.baseURL}${sermonPage(id)}`);
  await expect(role(page, "sermon-title")).toHaveText("Späť k veršom");
  await role(page, "study-menu").tap();
  await expect(role(page, "history-back")).toHaveAttribute("aria-disabled", "true");
  await role(page, "study-menu").tap();
  await expect(role(page, "study-menu-sheet")).toHaveCount(0);
  await role(page, "study-bible").tap();
  await expect(role(page, "study-chapter")).toHaveAttribute("data-loaded-for", "slk-seb:HEB.11");
  await expect(field(page)).toBeVisible();
  // #1058: Biblia | Kázne is one switch, lit where you are; the list offers Biblia too.
  await expect(role(page, "study-bible")).toHaveAttribute("aria-pressed", "true");
  await role(page, "study-sermons").tap();
  await expect(role(page, "sermon-list")).toHaveAttribute("data-state", "ready");
  await role(page, "study-bible").tap();
  await expect(role(page, "study-chapter")).toHaveAttribute("data-loaded-for", "slk-seb:HEB.11");
  await assertNoHorizontalOverflow(page);
  await finish(opened);
});

test("Biblia opens a chapter in a browser that never read here", async ({ browser }) => {
  // No last place stored: the start route names no translation of its own.
  const opened = await openStudy(browser, app.baseURL, PHONE_390, "/ui/study?view=sermons", null);
  const { page } = opened;
  await expect(role(page, "sermon-list")).toHaveAttribute("data-state", "ready");
  await role(page, "study-bible").tap();
  const shown = role(page, "study-chapter");
  await expect(shown).toHaveAttribute("data-state", "ready");
  await expect(shown).toHaveAttribute("data-loaded-for", /^[a-z]+-[a-z]+:[0-9A-Z]+\.\d+$/);
  await finish(opened);
});
