/**
 * The texts of a TV are as large as their boxes allow. They are measured when
 * they change, and again when something else changes what fits: the window has
 * another size (the system's bars hide), or the font arrives after the text
 * (#1142, step 7).
 */
import { test, expect, type Page } from "@playwright/test";
import { attachConsoleErrorCollector, useTestServer } from "./support";

const app = useTestServer();

const TEXT = "Dlhý riadok skúšobnej piesne\nktorý sa sotva zmestí na šírku";
const FULL = { width: 1920, height: 1080 };

test.beforeAll(async ({ playwright }) => {
  const request = await playwright.request.newContext({ baseURL: app.baseURL });
  const library = await (await request.post("/libraries", { data: { name: "Veľkosť textu" } })).json();
  const { presentation } = await (
    await request.post(`/libraries/${library.id}/presentations`, {
      data: { name: "Skúšobná pieseň", slides: [{ main: TEXT }] },
    })
  ).json();
  const slide = presentation.slides[0].id;
  expect((await request.post("/stage/layout", { data: { code: "worship-snv" } })).ok()).toBe(true);
  const on = await request.post("/stage/state", { data: { presentationId: presentation.id, currentSlideId: slide } });
  expect(on.ok()).toBe(true);
  await request.dispose();
});

const text = (page: Page) => page.locator(".stage__current-slide .stage__slide-text");
const fontSize = (page: Page) => text(page).evaluate((box) => parseFloat(getComputedStyle(box).fontSize));
const isCut = (page: Page) =>
  text(page).evaluate((box) => box.scrollWidth > box.clientWidth || box.scrollHeight > box.clientHeight);

async function openTv(page: Page): Promise<void> {
  await page.goto(new URL("/stage", app.baseURL).toString());
  await expect(text(page)).toContainText("Dlhý riadok", { timeout: 30_000 });
}

test("a TV's text fits its box again when the window has another size", async ({ page }) => {
  const errors: string[] = [];
  attachConsoleErrorCollector(page, errors);
  await page.setViewportSize(FULL);
  await openTv(page);
  await expect.poll(() => isCut(page)).toBe(false);
  const large = await fontSize(page);
  await page.setViewportSize({ width: 960, height: 540 });
  await expect.poll(() => isCut(page), { timeout: 5_000 }).toBe(false);
  expect(await fontSize(page)).toBeLessThan(large);
  await page.setViewportSize(FULL);
  await expect.poll(() => fontSize(page), { timeout: 5_000 }).toBeCloseTo(large, 0);
  expect(errors).toEqual([]);
});

test("a TV's text fits its box when the font comes after it", async ({ page, browser }) => {
  const errors: string[] = [];
  attachConsoleErrorCollector(page, errors);
  // The size it has when the font was there from the start.
  const other = await browser.newPage({ viewport: FULL });
  await openTv(other);
  await other.evaluate(() => document.fonts.ready.then(() => undefined));
  await openTv(other);
  await expect.poll(() => isCut(other)).toBe(false);
  const right = await fontSize(other);
  await other.close();

  let arrives = () => {};
  const late = new Promise<void>((resolve) => (arrives = resolve));
  await page.route(/\.woff2/, async (route) => {
    await late;
    await route.continue();
  });
  await page.setViewportSize(FULL);
  await openTv(page);
  expect(await page.evaluate(() => document.fonts.status)).toBe("loading");
  arrives();
  await page.evaluate(() => document.fonts.ready.then(() => undefined));
  await expect.poll(() => fontSize(page), { timeout: 5_000 }).toBeCloseTo(right, 0);
  expect(await isCut(page)).toBe(false);
  expect(errors).toEqual([]);
});
