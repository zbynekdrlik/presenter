/**
 * Biblia's right side on a computer (#1142): the name of what is ready with its
 * translations, slides in a row and "Do pripravenej"; the verses of the chapter
 * as pieces; its slides, black as on the wall, growing with their text. The
 * ready one has a ring and says "Pripravený", the one on the wall is red and
 * says "Na stene", and a tap on a slide puts it there. A phone's prepared slide
 * names itself.
 */

import { test, expect, type Page } from "@playwright/test";
import {
  attachConsoleErrorCollector,
  PHONE_390,
  selectPassage,
  useTestServer,
} from "./support";

test.describe.configure({ timeout: 180_000 });

const app = useTestServer();

const VIEWPORTS = [
  { width: 1280, height: 720 },
  { width: 1920, height: 1080 },
];

/** `--live`, `--accent` and `--muted` of the theme. */
const RED = "rgb(227, 29, 45)";
const ACCENT = "rgb(100, 166, 254)";
const MUTED = "rgb(135, 145, 164)";
const BLACK = "rgb(0, 0, 0)";

type Look = {
  left: number;
  top: number;
  right: number;
  bottom: number;
  width: number;
  height: number;
  fontSize: string;
  fontWeight: string;
  color: string;
  background: string;
  boxShadow: string;
  borderRadius: string;
};

/** Box + the computed style the approved picture gives, of the first match. */
async function look(page: Page, selector: string): Promise<Look> {
  const result = await page.evaluate((sel) => {
    const el = document.querySelector<HTMLElement>(sel);
    if (!el) return null;
    const r = el.getBoundingClientRect();
    const s = getComputedStyle(el);
    return {
      left: r.left,
      top: r.top,
      right: r.right,
      bottom: r.bottom,
      width: r.width,
      height: r.height,
      fontSize: s.fontSize,
      fontWeight: s.fontWeight,
      color: s.color,
      background: s.backgroundColor,
      boxShadow: s.boxShadow,
      borderRadius: s.borderTopLeftRadius,
    };
  }, selector);
  if (!result) throw new Error(`${selector}: not in the page`);
  return result;
}

function near(actual: number, expected: number, what: string, tolerance = 1) {
  expect(Math.abs(actual - expected), `${what}: ${actual} ≈ ${expected}`).toBeLessThanOrEqual(tolerance);
}

for (const viewport of VIEWPORTS) {
  const size = `${viewport.width}×${viewport.height}`;

  test(`Biblia work area at ${size} has its name, its chapter and its slides`, async ({ page }) => {
    const errors: string[] = [];
    attachConsoleErrorCollector(page, errors);
    await page.setViewportSize(viewport);
    await page.goto(`${app.baseURL}/ui/operator/bible`);
    await page.waitForSelector('body[data-wasm-ready="true"]', { state: "attached" });
    await expect(page.locator("body")).toHaveAttribute("data-shell", "desktop");
    const root = page.locator('[data-bible-panel="live"] [data-role="bible-console"]');
    await expect(root).toHaveAttribute("data-books-translation", /.+/, { timeout: 30_000 });
    await page.locator('[data-role="console-translation"][data-kind="main"][data-translation="slk-seb"]').click();
    await expect(root).toHaveAttribute("data-books-translation", "slk-seb");
    await page.locator('[data-role="console-translation"][data-kind="secondary"][data-translation="eng-kjv"]').click();
    const bible = '[data-view-panel="bible"]';

    const name = page.locator(`${bible} [data-role="bible-worktop-title"]`);
    const codes = page.locator(`${bible} [data-role="bible-worktop-codes"]`);

    // Empty: no name, and the slides say what to do.
    await expect(name).toBeHidden();
    await expect(page.locator(`${bible} [data-role="slides"]`)).toHaveText(
      "Napíš odkaz alebo vyber knihu a kapitolu.",
    );

    await selectPassage(page, "jn 3:16-18");

    // The name's row: the passage large, its translations quiet beside it, the
    // two keys at the right.
    await expect(name).toHaveText("Ján 3:16-18");
    await expect(codes).toHaveText("SEB + KJV");
    const title = await look(page, `${bible} [data-role="bible-worktop-title"]`);
    expect(title.fontSize).toBe("25px");
    expect((await look(page, `${bible} [data-role="bible-worktop-codes"]`)).color).toBe(MUTED);
    const put = await look(page, `${bible} [data-role="put-verses"]`);
    near(put.right, viewport.width - 24, "Do pripravenej at the row's end");
    const stepper = await look(page, `${bible} [data-role="slide-columns-control"]`);
    expect(stepper.right).toBeLessThan(put.left);
    for (const role of ["slide-columns-decrease", "slide-columns-increase"]) {
      near((await look(page, `${bible} [data-role="${role}"]`)).width, 32, `${role} width`);
    }
    // "+ Slajd" fills a prepared presentation: not offered on the Live tab.
    await expect(page.locator(`${bible} [data-role="add-empty-slide"]`)).toHaveCount(0);

    // The chapter: a piece for each of its 36 verses, those asked for are lit.
    const verses = page.locator('[data-role="chapter-verse"]');
    await expect(verses).toHaveCount(36);
    const lit = page.locator('[data-role="chapter-verse"][aria-pressed="true"]');
    await expect(lit.first()).toHaveText("16");

    // Its slides are black as the wall, the text white, nothing spills out.
    const cards = page.locator(`${bible} [data-role="slide-card"]`);
    const ready = page.locator(`${bible} [data-role="slide-card"][data-ready="true"]`);
    await expect(ready).toHaveCount(1);
    await expect(ready).toBeInViewport({ ratio: 0.9 });
    const card = await look(page, `${bible} [data-role="slide-card"][data-ready="true"]`);
    expect(card.background).toBe(BLACK);
    expect(card.borderRadius).toBe("10px");
    expect(card.boxShadow, "the ring of the ready slide").toContain(ACCENT);
    const spilled = await cards.evaluateAll((all) =>
      all.flatMap((el, at) => {
        const box = el.getBoundingClientRect();
        const face = el.querySelector(".slide-face")!.getBoundingClientRect();
        const foot = el.querySelector(".slide-foot")!.getBoundingClientRect();
        const texts = [...el.querySelectorAll("p")].map((p) => p.getBoundingClientRect());
        const fits =
          foot.bottom <= box.bottom + 0.5 &&
          foot.top >= face.bottom - 0.5 &&
          texts.every((text) => text.top >= face.top - 0.5 && text.bottom <= face.bottom + 0.5);
        return fits ? [] : [at + 1];
      }),
    );
    expect(spilled, "slides whose text does not fit").toEqual([]);
    const main = await look(page, `${bible} [data-role="slide-card"][data-ready="true"] .slide-main`);
    expect(main.color).toBe("rgb(255, 255, 255)");
    expect(main.fontWeight).toBe("600");
    // The foot: its verses, the counts of #828, and that it is ready.
    await expect(ready.locator('[data-role="slide-caption"]')).toHaveText(/^Ján 3:16/);
    await expect(ready.locator('[data-role="slide-char-count"][data-field="main"]')).toBeVisible();
    await expect(ready.locator('[data-role="slide-char-count"][data-field="translation"]')).toBeVisible();
    await expect(ready.getByText("Pripravený", { exact: true })).toBeVisible();
    await expect(ready.locator('[data-role="slide-live-tag"]')).toBeHidden();

    // Zobraziť: the slide goes red and says "Na stene".
    const shown = await ready.getAttribute("data-slide-id");
    await page.locator('[data-role="console-show"]').click();
    const live = page.locator(`${bible} [data-role="slide-card"][data-on-wall="true"]`);
    await expect(live).toHaveCount(1);
    await expect(live).toHaveAttribute("data-slide-id", shown ?? "");
    await expect(live.locator('[data-role="slide-live-tag"]')).toBeVisible();
    await expect(live.locator('[data-role="slide-live-tag"]')).toHaveText("Na stene");
    await expect
      .poll(async () => (await look(page, `${bible} [data-on-wall="true"] .slide-foot`)).background)
      .toBe(RED);
    // Any other slide of the chapter: one tap and it is on the wall.
    const other = cards.filter({ hasText: "Ján 3:14" }).first();
    const id = await other.getAttribute("data-slide-id");
    await other.locator('[data-role="slide-trigger-zone"]').click();
    await expect(live).toHaveAttribute("data-slide-id", id ?? "");
    await expect(live).toHaveCount(1);
    await expect(page.locator('[data-role="chapter-verse"][data-verse="14"]')).toHaveCSS(
      "color",
      "rgb(237, 240, 246)",
    );

    expect(errors).toEqual([]);
  });
}

test("the phone's prepared slides name themselves; an empty one is a line that clears the wall", async ({ browser, request }) => {
  const created = await request.post(new URL("/bible/presentations", app.baseURL).toString(), {
    data: { name: "Príprava na telefóne" },
  });
  const id = (await created.json()).id as string;
  const context = await browser.newContext({ ...PHONE_390, baseURL: app.baseURL });
  const page = await context.newPage();
  const errors: string[] = [];
  attachConsoleErrorCollector(page, errors);
  await page.goto("/ui/operator/bible");
  await page.waitForSelector('body[data-wasm-ready="true"]', { state: "attached" });
  await page.locator('[data-role="bible-tab"][data-tab="prepared"]').tap();
  await page.locator(`[data-role="presentation-card"][data-presentation-id="${id}"]`).tap();
  // A phone in Naživo has room for the slides only, as with a song.
  await expect(page.locator('[data-role="add-empty-slide"]')).toBeHidden();
  await page.locator('[data-role="mode-toggle"][data-mode="edit"]').tap();
  await page.locator('[data-role="add-empty-slide"]').tap();
  const card = page.locator('[data-view-panel="bible"] [data-role="slide-card"]').first();
  await expect(card).toHaveAttribute("data-empty", "true");
  await page.locator('[data-role="mode-toggle"][data-mode="live"]').tap();
  await expect(card.locator('[data-role="empty-slide"]')).toHaveText("Prázdny slajd");
  await request.post(new URL(`/bible/presentations/${id}/append`, app.baseURL).toString(), {
    data: { slides: [{ bibleMain: "Viera", bibleTranslation: "", bibleMainReference: "Hebrejom 11:1 (SEB)" }] },
  });
  const verse = page.locator('[data-view-panel="bible"] [data-role="slide-card"]').nth(1);
  await expect(verse.locator('[data-role="slide-caption"]')).toHaveText("Hebrejom 11:1");
  await verse.tap();
  await expect(verse).toHaveAttribute("data-on-wall", "true");
  await card.tap();
  await expect(verse).toHaveAttribute("data-on-wall", "false");
  await request.delete(new URL(`/bible/presentations/${id}`, app.baseURL).toString());
  expect(errors).toEqual([]);
  await context.close();
});
