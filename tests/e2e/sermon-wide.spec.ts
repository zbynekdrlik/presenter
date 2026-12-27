/**
 * #851 E3b — on a wide screen the preacher reads on the left and builds on the
 * right; a narrow one shows the sermon alone, and a rotation loses neither.
 * Nothing reaches a wall (T11).
 */
import { test, expect, type Page } from "@playwright/test";
import {
  assertNoHorizontalOverflow,
  useTestServer,
} from "./support";
import { expectChapter, field, finish, openStudy, openVerseSheet } from "./study-support";
import { CUT_OFF, dropDeliberate, role, saved, sermonsOf, startEditing, stopEditing, text } from "./sermon-support";

test.describe.configure({ timeout: 180_000 });

const WIDE = { viewport: { width: 1280, height: 800 } };

const app = useTestServer();
const sermons = sermonsOf(app);

async function openBeside(page: Page, id: string) {
  await page.goto(`/ui/study?view=sermon&id=${id}`);
  await expect(role(page, "study-sermon-pane").locator('[data-role="sermon-editor"]')).toHaveAttribute(
    "data-state",
    "ready",
  );
  await expectChapter(page, "slk-seb:HEB.11");
}

test("the sermon sits beside the last place, and a verse goes across", async ({ browser }) => {
  const id = await sermons.create("Vedľa čítačky");
  const opened = await openStudy(browser, app.baseURL, WIDE);
  const { page } = opened;
  await openBeside(page, id);
  expect(new URL(page.url()).searchParams.get("pane")).toBe(id);
  await assertNoHorizontalOverflow(page);

  const reader = await page.locator('[data-role="study-chapter"]').boundingBox();
  const pane = await role(page, "study-sermon-pane").boundingBox();
  expect(reader && pane && reader.x + reader.width <= pane.x).toBeTruthy();

  await openVerseSheet(page, 1);
  await role(page, "verse-add-to-sermon").click();
  // #936: even with the sermon beside the text, the sheet asks.
  await page.locator(`[data-role="add-to-sermon-row"][data-sermon-id="${id}"]`).click();
  await expect(role(page, "study-notice")).toContainText("Pridané do kázne");
  const item = role(page, "study-sermon-pane").locator('[data-role="sermon-item"]');
  await expect(item).toHaveAttribute("data-label", "Hebrejom 11:1 (SEB)");
  await expect(item).toBeVisible();

  await openVerseSheet(page, 2);
  await expect(role(page, "study-sermon-pane")).toBeVisible();
  const sheet = await role(page, "verse-actions").boundingBox();
  const side = await role(page, "study-sermon-pane").boundingBox();
  expect(sheet && side && sheet.x + sheet.width <= side.x + 1).toBeTruthy();
  await finish(opened);
});

test("a move in the text keeps the sermon, Back restores the place and a reload the pane", async ({ browser }) => {
  const id = await sermons.create("Pri listovaní");
  const opened = await openStudy(browser, app.baseURL, WIDE);
  const { page } = opened;
  await openBeside(page, id);
  const title = role(page, "sermon-title");
  await expect(title).toHaveText("Pri listovaní");

  await field(page).fill("heb 12");
  await field(page).press("Enter");
  await expectChapter(page, "slk-seb:HEB.12");
  await expect(title).toHaveText("Pri listovaní");
  expect(new URL(page.url()).searchParams.get("pane")).toBe(id);

  await page.goBack();
  await expectChapter(page, "slk-seb:HEB.11");
  await expect(title).toHaveText("Pri listovaní");

  await page.reload();
  await expectChapter(page, "slk-seb:HEB.11");
  await expect(title).toHaveText("Pri listovaní");
  await finish(opened);
});

test("a narrow screen shows the sermon alone and turning back restores both", async ({ browser }) => {
  const id = await sermons.create("Otočenie");
  const opened = await openStudy(browser, app.baseURL, WIDE);
  const { page } = opened;
  await openBeside(page, id);

  await page.setViewportSize({ width: 800, height: 1100 });
  await expect(role(page, "study-sermon-pane")).toHaveCount(0);
  await expect(role(page, "sermon-editor")).toHaveAttribute("data-state", "ready");
  await expect(page.locator('[data-role="study-chapter"]')).toHaveCount(0);
  expect(new URL(page.url()).searchParams.get("view")).toBe("sermon");

  await page.setViewportSize({ width: 1280, height: 800 });
  await expect(role(page, "study-sermon-pane")).toBeVisible();
  await expectChapter(page, "slk-seb:HEB.11");
  await finish(opened);
});

test("✕ leaves the pane for the list", async ({ browser }) => {
  const id = await sermons.create("Dokončenie");
  const opened = await openStudy(browser, app.baseURL, WIDE);
  const { page } = opened;
  await openBeside(page, id);
  await role(page, "sermon-done").click();
  await expect(role(page, "sermon-list")).toHaveAttribute("data-state", "ready");
  await expect(role(page, "study-sermon-pane")).toHaveCount(0);
  await finish(opened);
});

test("written, the sermon has the whole window and its slides follow the text", async ({ browser }) => {
  const id = await sermons.create("Celé okno", [1]);
  const opened = await openStudy(browser, app.baseURL, WIDE);
  const { page } = opened;
  await openBeside(page, id);
  const pane = role(page, "study-sermon-pane");
  const beside = (await pane.boundingBox())!;
  expect(beside.width).toBeLessThan(640);

  await startEditing(page);
  const whole = (await pane.boundingBox())!;
  expect([whole.x, whole.width]).toEqual([0, 1280]);
  // The reader's header is under it: nothing lies over the sermon's own row.
  for (const name of ["sermon-title", "sermon-date", "sermon-save", "sermon-edit", "sermon-done"]) {
    const box = (await role(page, name).boundingBox())!;
    const hit = await page.evaluate(
      ([x, y]) => document.elementFromPoint(x, y)?.closest("[data-role]")?.getAttribute("data-role"),
      [box.x + box.width / 2, box.y + box.height / 2],
    );
    expect(hit).toBe(name);
  }
  const slides = role(page, "sermon-slides");
  await expect(slides.locator('[data-role="sermon-slide"]')).toHaveCount(1);
  await text(page).press("Control+End");
  await page.keyboard.type("\n\n\nDruhá téma");
  await expect(slides.locator('[data-role="sermon-slide"]')).toHaveCount(3);
  await expect(slides.locator('[data-role="sermon-slide"]').nth(1)).toHaveAttribute("data-empty", "true");
  await expect(slides).toContainText("Druhá téma");
  const field = (await text(page).boundingBox())!;
  const list = (await slides.boundingBox())!;
  expect(field.x + field.width).toBeLessThanOrEqual(list.x);
  await assertNoHorizontalOverflow(page);

  await stopEditing(page);
  await expect(slides).toHaveCount(0);
  expect((await pane.boundingBox())!.width).toBe(beside.width);
  await expectChapter(page, "slk-seb:HEB.11");
  await finish(opened);
});

test("an unsaved text survives a rotation, and ✕ names it", async ({ browser }) => {
  const id = await sermons.create("Neuložená", [1]);
  const opened = await openStudy(browser, app.baseURL, WIDE);
  const { page } = opened;
  await openBeside(page, id);
  const writes = /\/bible\/sermons\/[^/]+\/text$/;
  await page.route(writes, (route) => route.abort());
  await startEditing(page);
  await text(page).fill("moje slová");
  await expect(role(page, "sermon-save")).toHaveAttribute("data-save-state", "error");

  await page.setViewportSize({ width: 800, height: 1100 });
  await expect(role(page, "study-sermon-pane")).toHaveCount(0);
  await expect(text(page)).toHaveValue("moje slová");
  await role(page, "sermon-done").click();
  await expect(role(page, "study-notice")).toContainText("Najprv sa musí uložiť úprava");
  await expect(role(page, "sermon-list")).toHaveCount(0);

  await page.unroute(writes);
  await role(page, "sermon-save-retry").click();
  await saved(page);
  expect((await sermons.read(id)).text).toBe("moje slová");
  dropDeliberate(opened, ...CUT_OFF);
  await finish(opened);
});

test("a sermon deleted elsewhere leaves the pane, and the reader stays", async ({ browser }) => {
  const id = await sermons.create("Zmazaná");
  const opened = await openStudy(browser, app.baseURL, WIDE);
  const { page } = opened;
  await openBeside(page, id);
  await expect(role(page, "sermon-editor")).toHaveAttribute("data-live", "true");
  await sermons.remove(id);
  await expect(role(page, "study-sermon-pane")).toHaveCount(0);
  expect(new URL(page.url()).searchParams.get("pane")).toBeNull();
  await expectChapter(page, "slk-seb:HEB.11");
  await expect(role(page, "study-notice")).toContainText("Kázeň už neexistuje");
  dropDeliberate(opened, "404");
  await finish(opened);
});
