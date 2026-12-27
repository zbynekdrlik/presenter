/**
 * #851 E3 — the sermon's order, its stored slides, its ✕, another device's
 * write reaching an open editor, and the last words going out with a closing tab.
 * Nothing reaches a wall (T11).
 */
import { test, expect, type Browser, type Page } from "@playwright/test";
import {
  assertNoHorizontalOverflow,
  PHONE_390,
  touchDrag,
  useTestServer,
} from "./support";
import { finish, openStudy } from "./study-support";
import {
  dropDeliberate,
  HEB_11_1_LINE,
  role,
  saved,
  sermonsOf,
  startEditing,
  text,
  typeAtOnce,
} from "./sermon-support";

test.describe.configure({ timeout: 180_000 });

const app = useTestServer();
const sermons = sermonsOf(app);

const SHORT = `${HEB_11_1_LINE}\nje zárukou`;
const WRITES = /\/bible\/sermons\/[^/]+\/text$/;

const openSermon = (browser: Browser, id: string, sheet = "") =>
  openStudy(browser, app.baseURL, PHONE_390, `/ui/study?view=sermon&id=${id}${sheet}`, null);

async function openReorder(browser: Browser, id: string) {
  const opened = await openSermon(browser, id);
  const { page } = opened;
  await expect(role(page, "sermon-editor")).toHaveAttribute("data-state", "ready");
  await role(page, "sermon-reorder-open").click();
  await expect(role(page, "sermon-reorder")).toBeVisible();
  return opened;
}

const step = (page: Page, row: number, where: "up" | "down") =>
  role(page, "sermon-order-row").nth(row).locator(`[data-role="sermon-order-${where}"]`);

async function drag(page: Page, from: number, y: (rows: { top: number; bottom: number }[]) => number) {
  const rows = role(page, "sermon-order-row");
  const boxes = [];
  for (let i = 0; i < (await rows.count()); i += 1) {
    const box = (await rows.nth(i).boundingBox())!;
    boxes.push({ top: box.y, bottom: box.y + box.height });
  }
  const handle = (await role(page, "sermon-drag-handle").nth(from).boundingBox())!;
  await page.mouse.move(handle.x + handle.width / 2, handle.y + handle.height / 2);
  await page.mouse.down();
  await page.mouse.move(handle.x + handle.width / 2, y(boxes), { steps: 6 });
  await page.mouse.up();
}

/** The writes from here on: an order is the only one these tests can cause. */
const writesOf = (page: Page) => {
  const writes: string[] = [];
  page.on("request", (request) => {
    if (request.method() !== "GET") writes.push(new URL(request.url()).pathname);
  });
  return writes.filter.bind(writes, (path) => path.startsWith("/bible/sermons"));
};

/** A write that must NOT happen has no settle marker: only the wait can show it. */
const nothingFollows = (page: Page) => page.waitForTimeout(1_200);

const closeSheet = (page: Page) =>
  role(page, "sermon-reorder").locator('[data-role="study-sheet-close"]').click();

const seeded = (title: string) => sermons.create(title, [1, 2, 3, 4]);

test("an empty sermon has no handles and leaving sends nothing", async ({ browser }) => {
  const opened = await openReorder(browser, await sermons.create("Prázdna"));
  const { page } = opened;
  await expect(role(page, "sermon-order-empty")).toHaveText("Kázeň je zatiaľ prázdna");
  await expect(role(page, "sermon-drag-handle")).toHaveCount(0);
  const writes = writesOf(page);
  await closeSheet(page);
  await expect(role(page, "sermon-reorder")).toHaveCount(0);
  await nothingFollows(page);
  expect(writes()).toEqual([]);
  await finish(opened);
});

test("a drag above the first row goes first", async ({ browser }) => {
  const id = await seeded("Nad prvú");
  const opened = await openReorder(browser, id);
  await drag(opened.page, 2, (rows) => rows[0].top + 2);
  await closeSheet(opened.page);
  await expect.poll(() => sermons.order(id)).toEqual([3, 1, 2, 4]);
  await expect(role(opened.page, "sermon-item").first()).toHaveAttribute("data-label", "Hebrejom 11:3 (SEB)");
  await finish(opened);
});

test("a drag below the last row goes last", async ({ browser }) => {
  const id = await seeded("Pod poslednú");
  const opened = await openReorder(browser, id);
  await drag(opened.page, 0, (rows) => rows[3].bottom - 2);
  await closeSheet(opened.page);
  await expect.poll(() => sermons.order(id)).toEqual([2, 3, 4, 1]);
  await finish(opened);
});

test("a drag into the middle lands there, and a finger does the same", async ({ browser }) => {
  const id = await seeded("Do stredu");
  const opened = await openReorder(browser, id);
  const { page } = opened;
  await drag(page, 3, (rows) => rows[1].top + 2);
  await expect(role(page, "sermon-order-row").nth(1).locator(".sermon-order__label")).toContainText("11:4");

  const handle = (await role(page, "sermon-drag-handle").nth(0).boundingBox())!;
  const target = (await role(page, "sermon-order-row").nth(2).boundingBox())!;
  const x = handle.x + handle.width / 2;
  await touchDrag(page, { x, y: handle.y + handle.height / 2 }, { x, y: target.y + target.height - 2 });
  await closeSheet(page);
  await expect.poll(() => sermons.order(id)).toEqual([4, 2, 1, 3]);
  await assertNoHorizontalOverflow(page);
  await finish(opened);
});

test("a drop on its own place sends nothing", async ({ browser }) => {
  const opened = await openReorder(browser, await seeded("Na mieste"));
  const { page } = opened;
  const writes = writesOf(page);
  await drag(page, 1, (rows) => rows[1].top + 4);
  await closeSheet(page);
  await nothingFollows(page);
  expect(writes()).toEqual([]);
  await finish(opened);
});

test("▲ ▼ move a step, and own words and an empty slide move like a place", async ({ browser }) => {
  const id = await sermons.create("Šípky", [1, 2]);
  const [one, two] = (await sermons.read(id)).text.split("\n\n");
  await sermons.write(id, `Úvod\n\n${one}\n\n\n${two}`);
  const opened = await openReorder(browser, id);
  const { page } = opened;
  await expect(page.locator(".sermon-order__label")).toHaveText([
    "Úvod",
    "Hebrejom 11:1 (SEB)",
    "prázdny slajd",
    "Hebrejom 11:2 (SEB)",
  ]);
  await expect(step(page, 0, "up")).toBeDisabled();
  await expect(step(page, 3, "down")).toBeDisabled();

  await step(page, 2, "up").click();
  await step(page, 0, "down").click();
  await page.goBack();
  await expect(role(page, "sermon-reorder")).toHaveCount(0);
  // The own words stand behind the gap now, so they are marked as own.
  const wanted = `\n\n\nÚvod\n\n${one}\n\n${two}`;
  await expect.poll(async () => (await sermons.read(id)).slides.map((slide) => slide.mainText)).toEqual([
    "",
    "Úvod",
    expect.stringContaining("Viera"),
    expect.any(String),
  ]);
  expect((await sermons.read(id)).text.replace(/\n—\n/, "\n").trim()).toBe(wanted.trim());
  await finish(opened);
});

test("an order changed elsewhere reaches the open sheet, and a verse added there stays", async ({ browser }) => {
  const id = await seeded("Dve poradia");
  const opened = await openReorder(browser, id);
  const { page } = opened;
  await expect(role(page, "sermon-editor")).toHaveAttribute("data-live", "true");
  const labels = page.locator(".sermon-order__label");
  const [one, two, three, four] = (await sermons.read(id)).text.split("\n\n");
  await sermons.write(id, [two, one, three, four].join("\n\n"));
  await expect(labels.first()).toHaveText("Hebrejom 11:2 (SEB)");

  // Moved here while the other device adds: both are kept.
  let raced = false;
  await page.route(WRITES, async (route) => {
    if (!raced) {
      raced = true;
      await sermons.addVerses(id, 5);
    }
    await route.continue();
  });
  await step(page, 3, "up").click();
  await expect.poll(() => sermons.order(id)).toEqual([2, 1, 4, 3, 5]);
  await expect(labels).toHaveCount(5);
  await closeSheet(page);
  await saved(page);
  dropDeliberate(opened, "409");
  await finish(opened);
});

test("an order that failed to go out waits for its retry, and ✕ says so", async ({ browser }) => {
  const id = await seeded("Výpadok poradia");
  const opened = await openReorder(browser, id);
  const { page } = opened;
  await page.route(WRITES, (route) => route.abort());
  await step(page, 1, "up").click();
  await closeSheet(page);
  await expect(role(page, "sermon-problem")).toBeVisible();

  await role(page, "sermon-done").click();
  await expect(role(page, "study-notice")).toContainText("Najprv sa musí uložiť úprava");
  await expect(role(page, "sermon-editor")).toBeVisible();

  await page.unroute(WRITES);
  await role(page, "sermon-save-retry").click();
  await expect.poll(() => sermons.order(id)).toEqual([2, 1, 3, 4]);
  await expect(role(page, "sermon-problem")).toHaveCount(0);
  dropDeliberate(opened, "ERR_FAILED");
  await finish(opened);
});

test("Poradie opened from its URL lists the sermon", async ({ browser }) => {
  const opened = await openSermon(browser, await seeded("Z odkazu"), "&s=poradie");
  const { page } = opened;
  await expect(role(page, "sermon-order-row")).toHaveCount(4);
  const writes = writesOf(page);
  await closeSheet(page);
  await nothingFollows(page);
  expect(writes()).toEqual([]);
  await finish(opened);
});

test("a sermon deleted elsewhere offers no ✕", async ({ browser }) => {
  const id = await sermons.create("Zmazaná", [1]);
  const opened = await openSermon(browser, id);
  const { page } = opened;
  await expect(role(page, "sermon-done")).toBeVisible();
  await expect(role(page, "sermon-editor")).toHaveAttribute("data-live", "true");
  await sermons.remove(id);
  await expect(role(page, "sermon-missing")).toBeVisible();
  await expect(role(page, "sermon-done")).toHaveCount(0);
  dropDeliberate(opened, "404");
  await finish(opened);
});

test("Slajdy shows the stored slide with its count; a missing secondary line can be asked for again", async ({ browser }) => {
  const id = await sermons.create("Náhľad", [1]);
  const opened = await openSermon(browser, id);
  const { page } = opened;
  const answers = new RegExp(`/bible/sermons/${id}(/text)?$`);
  await page.route(answers, async (route) => {
    const answer = await route.fetch();
    await route.fulfill({ response: answer, json: { ...(await answer.json()), secondaryMissing: true } });
  });
  await page.reload();
  await startEditing(page);
  await text(page).fill(`${HEB_11_1_LINE}\nje zárukou toho, v čo dúfame, a zdôvodnením toho, čo nevidíme,`);
  await expect.poll(async () => (await sermons.read(id)).revision).toBe(2);
  await saved(page);
  await role(page, "sermon-preview-open").tap();
  await expect(role(page, "sermon-preview-unsaved")).toHaveCount(0);

  const stored = await sermons.read(id);
  const slide = role(page, "sermon-slide");
  await expect(slide).toHaveCount(stored.slides.length);
  await expect(role(page, "sermon-slide-label")).toHaveText("Hebrejom 11:1b (SEB)");
  await expect(role(page, "sermon-slide-main")).toHaveText(stored.slides[0].mainText.replace(/\n/g, " "));
  await expect(slide.locator('[data-role="slide-char-count"][data-field="main"]')).toHaveText(
    String([...stored.slides[0].mainText].length),
  );
  await assertNoHorizontalOverflow(page);

  await expect(role(page, "sermon-preview-warning")).toBeVisible();
  await page.unroute(answers);
  await role(page, "sermon-regenerate").tap();
  await expect(role(page, "sermon-preview-warning")).toHaveCount(0);
  expect((await sermons.read(id)).revision).toBe(stored.revision + 1);

  await page.goBack();
  await expect(role(page, "sermon-preview")).toHaveCount(0);

  // A text whose save fails: the sheet says these slides lack it.
  await page.route(WRITES, (route) => route.abort());
  await text(page).fill(`${HEB_11_1_LINE}\nzárukou`);
  await expect(role(page, "sermon-save")).toHaveAttribute("data-save-state", "error");
  await role(page, "sermon-preview-open").tap();
  await expect(role(page, "sermon-preview-unsaved")).toContainText("neuložila");
  await page.unroute(WRITES);
  dropDeliberate(opened, "ERR_FAILED");
  await finish(opened);
});

test("✕ returns to the list and says where the sermon went", async ({ browser }) => {
  const id = await sermons.create("Hotovo", [1]);
  const opened = await openSermon(browser, id);
  const { page } = opened;
  await startEditing(page);
  await text(page).fill(SHORT);
  await role(page, "sermon-done").tap();
  await expect(role(page, "sermon-list")).toHaveAttribute("data-state", "ready");
  await expect(role(page, "study-notice")).toContainText("Pripravené kazateľom");
  expect((await sermons.read(id)).text, "saved before it said so").toBe(SHORT);
  await finish(opened);
});

test("another device's write appears in an open editor by itself", async ({ browser }) => {
  const id = await sermons.create("Dve obrazovky", [1]);
  const opened = await openSermon(browser, id);
  const { page } = opened;
  await expect(role(page, "sermon-item")).toHaveCount(1);
  await expect(role(page, "sermon-counts")).toHaveText("1 miesto · 1 slajd");
  // The hub never replays: the write comes once the socket has delivered a frame.
  await expect(role(page, "sermon-editor")).toHaveAttribute("data-live", "true");
  await sermons.addVerses(id, 2);
  await expect(role(page, "sermon-item")).toHaveCount(2);
  await finish(opened);
});

test("the last words go out with a closing tab; a long sermon goes as a plain request", async ({ browser }) => {
  const id = await sermons.create("Zatvorená karta", [1]);
  const opened = await openSermon(browser, id);
  const { page } = opened;
  await expect(role(page, "sermon-item")).toBeVisible();
  // A plain fetch dies with the tab: this one must ask to outlive it.
  await page.evaluate(() => {
    const seen = window as unknown as { keepalive: boolean[] };
    seen.keepalive = [];
    const original = window.fetch.bind(window);
    window.fetch = (input, init) => {
      if ((input as Request).method === "PUT") seen.keepalive.push((input as Request).keepalive);
      return original(input, init);
    };
  });
  const keepalive = () => page.evaluate(() => (window as unknown as { keepalive: boolean[] }).keepalive);
  await startEditing(page);
  await text(page).fill(`${HEB_11_1_LINE}\nje`);
  await expect.poll(async () => (await sermons.read(id)).revision).toBe(2);
  await saved(page);
  expect(await keepalive()).toEqual([true]);

  // Browsers refuse a keepalive over 64 KiB: the save would fail for ever.
  const line = "Vlastné slová kazateľa na jeden slajd, dlhé ako veta. ".repeat(4).trim();
  const long = Array.from({ length: 350 }, () => line).join("\n\n");
  expect(new Blob([long]).size).toBeGreaterThan(64 * 1024);
  await text(page).fill(long);
  await expect.poll(async () => (await sermons.read(id)).text).toBe(long);
  await saved(page);
  expect(await keepalive()).toEqual([true, false]);

  await typeAtOnce(page, SHORT);
  await page.close();
  await expect.poll(async () => (await sermons.read(id)).text).toBe(SHORT);
  expect(opened.errors).toEqual([]);
  await opened.context.close();
});
