/**
 * #1150 — a sermon is changed in Presenter's slide editor too (owner,
 * 2026-12-27: "ked som to aj chcel urobit priamo v presenter editore slidov tak
 * tam je to uplne bloknute"): text, an empty slide between two topics, order,
 * delete. A change made there is in the sermon's text and stays after the next
 * one made in the study page, and the other way round. A plain presentation has
 * the same editor.
 */
import { test, expect, type Browser, type Page } from "@playwright/test";
import {
  assertNoHorizontalOverflow,
  attachConsoleErrorCollector,
  PHONE_390,
  useTestServer,
} from "./support";
import { gateRoute } from "./study-support";
import { role, saved, sermonsOf, startEditing, text } from "./sermon-support";

test.describe.configure({ timeout: 180_000 });

const app = useTestServer();
const sermons = sermonsOf(app);
const { json } = sermons;

const DESKTOP = { viewport: { width: 1280, height: 900 } };
const cards = (page: Page) => role(page, "slide-card");
const card = (page: Page, index: number) => cards(page).nth(index);
const inCard = (page: Page, index: number, name: string) => card(page, index).locator(`[data-role="${name}"]`);
const setMode = (page: Page, mode: "live" | "edit") =>
  page.locator(`[data-role="mode-toggle"][data-mode="${mode}"]`).first().click();
const onWall = async () => JSON.stringify(await json<unknown>("/bible/active-slide"));

async function openPrepared(browser: Browser, id: string, slides: number, profile: object = DESKTOP) {
  const context = await browser.newContext({ ...profile, baseURL: app.baseURL });
  const page = await context.newPage();
  const errors: string[] = [];
  attachConsoleErrorCollector(page, errors);
  await page.goto("/ui/operator/bible");
  await page.waitForSelector('body[data-wasm-ready="true"]', { state: "attached", timeout: 30_000 });
  await page.locator('[data-role="bible-tab"][data-tab="prepared"]').click();
  await page.locator(`[data-role="presentation-card"][data-presentation-id="${id}"]`).click();
  await expect(cards(page)).toHaveCount(slides);
  return { context, page, errors };
}

const texts = async (id: string) => (await sermons.read(id)).slides.map((slide) => slide.mainText.split("\n")[0]);

test("a sermon's slides are written, parted, moved and deleted here, and its text has it all", async ({ browser }) => {
  const id = await sermons.create("V editore", [1, 4], "2031-03-09");
  const [first, second] = (await sermons.read(id)).slides;
  const { context, page, errors } = await openPrepared(browser, id, 2);
  await expect(role(page, "sermon-badge")).toHaveText(/^Kázeň · ne 9\. 3\.$/);
  await expect(role(page, "sermon-edit-link")).toHaveText("Celá kázeň ako text");
  await expect(role(page, "sermon-edit-link")).toHaveAttribute("href", `/ui/study?view=sermon&id=${id}`);

  await setMode(page, "edit");
  // An empty slide after the first topic: a band across the row.
  await inCard(page, 0, "slide-add-empty").click();
  await expect(cards(page)).toHaveCount(3);
  await expect(card(page, 1)).toHaveAttribute("data-empty", "true");
  await expect(card(page, 0)).toHaveAttribute("data-slide-id", first.id);
  await expect(card(page, 2)).toHaveAttribute("data-slide-id", second.id);
  const parted = await sermons.read(id);
  expect(parted.text).toContain("\n\n\nHebrejom 11:4 (SEB)\n");
  expect(parted.slides.map((slide) => slide.mainText === "")).toEqual([false, true, false]);

  // The text of a slide: stored when the field is left, the place stays known.
  // The number is the place's: the wall shows it also where it was deleted.
  await inCard(page, 0, "slide-main-edit").fill("Viera je istota");
  await inCard(page, 0, "slide-main-edit").blur();
  await expect.poll(() => texts(id)).toEqual(["1. Viera je istota", "", second.mainText.split("\n")[0]]);
  expect((await sermons.read(id)).text).toMatch(/^Hebrejom 11:1 \(SEB\)\nViera je istota\n/);

  // Order: the second topic goes first.
  await inCard(page, 2, "slide-drag-handle").dragTo(card(page, 0));
  await expect.poll(async () => (await texts(id))[0]).toBe(second.mainText.split("\n")[0]);
  await expect(card(page, 0)).toHaveAttribute("data-slide-id", second.id);

  // Delete: only a slide with a text asks.
  const empty = cards(page).filter({ has: page.locator('[data-role="slide-main-edit"]') }).and(page.locator('[data-empty="true"]'));
  await empty.locator('[data-role="slide-delete"]').click();
  await expect(cards(page)).toHaveCount(2);
  let asked = 0;
  page.once("dialog", (dialog) => {
    asked += 1;
    void dialog.accept();
  });
  await inCard(page, 1, "slide-delete").click();
  await expect(cards(page)).toHaveCount(1);
  expect(asked).toBe(1);
  await expect.poll(async () => (await sermons.read(id)).text).toMatch(/^Hebrejom 11:4 \(SEB\)\n/);
  expect(await sermons.order(id)).toEqual([4]);
  expect(errors).toEqual([]);
  await context.close();
});

test("what was changed here stays after the next change in the study page, and back", async ({ browser }) => {
  const id = await sermons.create("Oba editory", [1, 4], "2031-03-09");
  const { context, page, errors } = await openPrepared(browser, id, 2);
  await setMode(page, "edit");
  await inCard(page, 0, "slide-add-empty").click();
  await expect(cards(page)).toHaveCount(3);

  const study = await context.newPage();
  attachConsoleErrorCollector(study, errors);
  await study.goto(`/ui/study?view=sermon&id=${id}`);
  await expect(role(study, "sermon-gap")).toHaveCount(1);
  await startEditing(study);
  await text(study).press("Control+End");
  await study.keyboard.type("\n\n—\nZáver");
  await saved(study);
  // It reaches the open cards by itself, with the empty slide still there.
  await expect(cards(page)).toHaveCount(4);
  await expect(card(page, 1)).toHaveAttribute("data-empty", "true");
  await expect(inCard(page, 3, "slide-main-edit")).toHaveValue("Záver");

  await inCard(page, 3, "slide-main-edit").fill("Záver a výzva");
  await inCard(page, 3, "slide-main-edit").blur();
  await expect(text(study)).toHaveValue(/\n\n—\nZáver a výzva$/);
  expect(errors).toEqual([]);
  await context.close();
});

test("a tap on an empty slide takes the verse off the wall", async ({ browser }) => {
  const id = await sermons.create("Prázdny na stenu", [1, 4], "2031-03-09");
  await sermons.write(id, (await sermons.read(id)).text.replace("\n\n", "\n\n\n"));
  const first = (await sermons.read(id)).slides[0].mainText.slice(0, 30);
  const { context, page, errors } = await openPrepared(browser, id, 3);
  await expect(inCard(page, 1, "empty-slide")).toHaveText("prázdna snímka");
  await card(page, 0).click();
  await expect.poll(onWall).toContain(first);
  await expect(card(page, 0)).toHaveAttribute("data-on-wall", "true");
  await card(page, 1).click();
  await expect.poll(onWall).not.toContain(first);
  await expect(card(page, 0)).toHaveAttribute("data-on-wall", "false");
  expect(errors).toEqual([]);
  await context.close();
});

test("on a phone the empty slide is a low band over the whole row", async ({ browser }) => {
  const id = await sermons.create("Na telefóne", [1, 4], "2031-03-09");
  await sermons.write(id, (await sermons.read(id)).text.replace("\n\n", "\n\n\n"));
  const { context, page, errors } = await openPrepared(browser, id, 3, PHONE_390);
  const verse = (await card(page, 0).boundingBox())!;
  const gap = (await card(page, 1).boundingBox())!;
  expect(gap.height).toBeLessThan(verse.height);
  expect(gap.height).toBeGreaterThanOrEqual(44);
  expect(gap.width).toBeGreaterThanOrEqual(verse.width);
  await assertNoHorizontalOverflow(page);
  await setMode(page, "edit");
  await inCard(page, 1, "slide-delete").tap();
  await expect(cards(page)).toHaveCount(2);
  await assertNoHorizontalOverflow(page);
  expect(errors).toEqual([]);
  await context.close();
});

test("on a computer the empty slide is a low band between the two topics", async ({ browser }) => {
  const id = await sermons.create("Na počítači", [1, 2, 4], "2031-03-09");
  await sermons.write(id, (await sermons.read(id)).text.replace("\n\nHebrejom 11:4", "\n\n\n\nHebrejom 11:4"));
  const { context, page, errors } = await openPrepared(browser, id, 5);
  const boxes = async () => {
    const found = [];
    for (let at = 0; at < 5; at += 1) found.push((await card(page, at).boundingBox())!);
    return found;
  };
  for (const mode of ["live", "edit"] as const) {
    await setMode(page, mode);
    await expect(role(page, "slide-main-edit")).toHaveCount(mode === "edit" ? 5 : 0);
    const [first, second, gap, another, last] = await boxes();
    expect(second.y).toBe(first.y);
    for (const band of [gap, another]) {
      expect(band.height).toBeGreaterThanOrEqual(44);
      expect(band.height).toBeLessThanOrEqual(60);
      expect(band.width).toBeGreaterThan(2 * first.width);
    }
    // Under each other, none over another.
    expect(gap.y).toBeGreaterThanOrEqual(Math.max(first.y + first.height, second.y + second.height));
    expect(another.y).toBeGreaterThanOrEqual(gap.y + gap.height);
    expect(last.y).toBeGreaterThanOrEqual(another.y + another.height);
  }
  // What is written in the band is seen whole.
  const field = (await inCard(page, 2, "slide-main-edit").boundingBox())!;
  const [, , band] = await boxes();
  expect(field.width).toBeGreaterThan(300);
  expect(field.y).toBeGreaterThanOrEqual(band.y);
  expect(field.y + field.height).toBeLessThanOrEqual(band.y + band.height);
  expect(errors).toEqual([]);
  await context.close();
});

test("a presentation deleted elsewhere closes, and nothing asks for it any more", async ({ browser }) => {
  const id = await sermons.create("Zmazaná inde", [1], "2031-03-09");
  const { context, page, errors } = await openPrepared(browser, id, 1);
  await sermons.remove(id);
  await expect(page.locator(`[data-role="presentation-card"][data-presentation-id="${id}"]`)).toHaveCount(0);
  await expect(cards(page)).toHaveCount(0);
  await expect(role(page, "slides-column")).toContainText("Vyber prezentáciu vľavo.");
  expect(errors).toEqual([]);
  await context.close();
});

test("two changes made in the same moment are both kept", async ({ browser }) => {
  const { id } = await json<{ id: string }>("/bible/presentations", "POST", { name: "Naraz" });
  await json(`/bible/presentations/${id}/append`, "POST", {
    slides: ["Prvá", "Druhá"].map((bibleMain) => ({
      bibleMain,
      bibleTranslation: "",
      bibleMainReference: "",
    })),
  });
  const { context, page, errors } = await openPrepared(browser, id, 2);
  await setMode(page, "edit");
  // The field is left by the tap on "+ Prázdna": the text and the new slide go
  // out together, and the text's answer is the later one.
  const release = await gateRoute(page, /\/bible\/presentations\/[^/]+\/slides\/[^/]+$/);
  await inCard(page, 0, "slide-main-edit").fill("Prvá prepísaná");
  await inCard(page, 0, "slide-add-empty").click();
  await expect(cards(page)).toHaveCount(3);
  release();
  const stored = async () =>
    (await json<{ slides: { bibleMain: string }[] }>(`/bible/presentations/${id}`)).slides.map((slide) => slide.bibleMain);
  await expect.poll(stored).toEqual(["Prvá prepísaná", "", "Druhá"]);
  await expect(cards(page)).toHaveCount(3);
  await expect(inCard(page, 0, "slide-main-edit")).toHaveValue("Prvá prepísaná");
  expect(errors).toEqual([]);
  await context.close();
});
