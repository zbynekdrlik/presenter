/**
 * The look of Piesne (#1142, `docs/mockups/look-songs-v1.html`): areas differ
 * by their tone and have no frames, a row of a list is plain text and only the
 * chosen one is filled, a slide is black as on the wall, and red says one thing
 * only: it is on the wall. Colours are compared with the theme's variables, so
 * both themes are held to the same picture.
 */
import { test, expect, type Page } from "@playwright/test";
import { attachConsoleErrorCollector, openView, useTestServer } from "./support";

test.describe.configure({ timeout: 180_000 });

const app = useTestServer();
const worship = '[data-view-panel="worship"]';
const slides = (page: Page) => page.locator('[data-role="slides"] article[data-slide-id]');
const live = (page: Page) => page.locator('[data-role="slides"] article.is-active');

/** What the browser makes of a colour of the theme. */
function tone(page: Page, variable: string): Promise<string> {
  return page.evaluate((variable) => {
    const probe = document.body.appendChild(document.createElement("i"));
    probe.style.color = `var(${variable})`;
    const color = getComputedStyle(probe).color;
    probe.remove();
    return color;
  }, variable);
}

const styleOf = (page: Page, selector: string, property: string) =>
  page
    .locator(selector)
    .first()
    .evaluate((el, property) => getComputedStyle(el).getPropertyValue(property), property);

/** The parts of the page that are drawn with the red of the wall. */
function redParts(page: Page): Promise<string[]> {
  return page.evaluate((red) => {
    const parts = document.querySelectorAll<HTMLElement>('[data-role="bar"], [data-role="bar"] *, .operator__main *');
    const found = [...parts].filter((el) => {
      if (el.getClientRects().length === 0) return false;
      return [null, "::before", "::after"].some((piece) => {
        const s = getComputedStyle(el, piece);
        if (piece && (s.content === "none" || s.content === "normal")) return false;
        const drawn = [s.backgroundColor, s.boxShadow];
        if (parseFloat(s.borderTopWidth) > 0) drawn.push(s.borderTopColor);
        return drawn.some((color) => color.includes(red));
      });
    });
    return found.map((el) => el.dataset.role ?? el.classList[0]!);
  }, "rgb(227, 29, 45)");
}

async function openSong(page: Page) {
  await page.goto(`${app.baseURL}/ui/operator`);
  await page.waitForSelector('body[data-wasm-ready="true"]', { state: "attached" });
  await expect(page.locator("body")).toHaveAttribute("data-shell", "desktop");
  await openView(page, "worship");
  await page.locator('[data-role="library-item"]').first().click();
  await page.locator('[data-role="presentation-item"]').first().click();
  await expect(slides(page).nth(1)).toBeVisible();
}

test.afterEach(async ({ request }) => {
  await request.post(new URL("/stage/clear", app.baseURL).toString());
});

for (const [size, viewport, column] of [
  ["1920×1080", { width: 1920, height: 1080 }, 304],
  ["1366×768", { width: 1366, height: 768 }, 304],
  ["1024×768", { width: 1024, height: 768 }, 264],
] as const) {
  test(`Piesne at ${size}: a column of lists without frames, dense rows, black slides`, async ({ page }) => {
    const errors: string[] = [];
    attachConsoleErrorCollector(page, errors);
    await page.setViewportSize(viewport);
    await openSong(page);

    const lists = (await page.locator(`${worship} [data-role="catalog"]`).boundingBox())!;
    expect(lists.x).toBe(0);
    expect(lists.width).toBe(column);
    const song = (await page.locator('[data-role="song"]').boundingBox())!;
    expect(song.x).toBe(column);
    expect(song.x + song.width).toBe(viewport.width);
    for (const area of [`${worship} [data-role="catalog"]`, '[data-role="song"]', '[data-role="stage-status"]']) {
      expect(await styleOf(page, area, "border-top-width"), area).toBe("0px");
      expect(await styleOf(page, area, "border-right-width"), area).toBe("0px");
    }
    expect(await styleOf(page, `${worship} [data-role="catalog"]`, "background-color")).toBe(await tone(page, "--bar"));
    expect(await styleOf(page, '[data-role="stage-status"]', "background-color")).toBe(await tone(page, "--panel"));

    // Plain rows of 34 px one under the other; only the open song is filled.
    const rows = page.locator('[data-role="presentation-item"]');
    const [first, second] = [(await rows.nth(0).boundingBox())!, (await rows.nth(1).boundingBox())!];
    expect(first.height).toBe(34);
    expect(second.y - first.y).toBeLessThanOrEqual(36);
    await expect(rows.nth(0)).toHaveCSS("background-color", await tone(page, "--chosen"));
    await expect(rows.nth(1)).toHaveCSS("background-color", "rgba(0, 0, 0, 0)");

    // The slide is black, and as wide and high as the wall or higher.
    const slide = (await slides(page).first().boundingBox())!;
    expect(slide.height).toBeGreaterThanOrEqual((slide.width * 9) / 16 - 1);
    await expect(slides(page).first()).toHaveCSS("background-color", "rgb(0, 0, 0)");

    // The song's name leads the page.
    const title = page.locator('[data-role="slides-song-bubble"]');
    await expect(title).toHaveCSS("font-size", "24px");
    await expect(title).toHaveText((await rows.nth(0).locator("span").first().innerText()).trim());
    expect(errors).toEqual([]);
  });
}

test("red is only what is on the wall", async ({ page }) => {
  const errors: string[] = [];
  attachConsoleErrorCollector(page, errors);
  await page.setViewportSize({ width: 1366, height: 768 });
  await openSong(page);
  await page.request.post(new URL("/stage/clear", app.baseURL).toString());
  await expect(page.locator('[data-role="tally"]')).toHaveAttribute("data-live", "false");
  await expect.poll(async () => (await redParts(page)).filter((part) => part !== "mode-toggle")).toEqual([]);

  await slides(page).nth(1).click();
  await expect(live(page)).toHaveCount(1);
  await expect(live(page).locator('[data-role="slide-live-tag"]')).toHaveText("Na stene");
  await expect(live(page).locator('[data-role="slide-live-tag"]')).toBeVisible();
  await expect(page.locator('[data-role="slide-live-tag"]:visible')).toHaveCount(1);
  await expect
    .poll(async () => new Set(await redParts(page)))
    .toEqual(new Set(["mode-toggle", "tally", "presentation-item", "slide-foot", "song-map-slide", "slide"]));
  // Of the many pieces of the map only one.
  await expect(page.locator('[data-role="song-map-slide"].is-live')).toHaveCount(1);
  expect(errors).toEqual([]);
});

test("in Úprava the texts are fields on the slide, and nothing is sent to the wall", async ({ page }) => {
  const errors: string[] = [];
  attachConsoleErrorCollector(page, errors);
  await page.setViewportSize({ width: 1366, height: 768 });
  await openSong(page);
  const card = slides(page).nth(1);
  await expect(card.locator("textarea")).toHaveCount(0);
  await page.locator('[data-role="mode-toggle"][data-mode="edit"]').click();
  await expect(page.locator("body")).toHaveAttribute("data-mode", "edit");
  for (const field of ["main", "translation", "stage", "group"]) {
    await expect(card.locator(`[data-field="${field}"]`)).toBeVisible();
  }
  // The background of the text changes (the owner, #1111), so the mode is seen.
  await expect(card).toHaveCSS("background-color", await tone(page, "--field"));
  const main = card.locator('[data-field="main"]');
  await main.click();
  await expect(main).toBeFocused();
  await expect(live(page)).toHaveCount(0);
  await page.locator('[data-role="mode-toggle"][data-mode="live"]').click();
  await expect(card).toHaveCSS("background-color", "rgb(0, 0, 0)");
  expect(errors).toEqual([]);
});

test("a line too long for the wall is told in Úprava, also on the slide that is on the wall", async ({ page }) => {
  const errors: string[] = [];
  attachConsoleErrorCollector(page, errors);
  await page.setViewportSize({ width: 1366, height: 768 });
  await openSong(page);
  const card = slides(page).nth(1);
  await card.click();
  await expect(card).toHaveClass(/is-active/);
  await page.locator('[data-role="mode-toggle"][data-mode="edit"]').click();
  await card.locator('[data-field="main"]').fill("x".repeat(60));
  const warning = card.locator('[data-role="slide-warning"]');
  await expect(warning).toHaveText("60");
  await expect(warning).toBeInViewport({ ratio: 1 });
  await expect(card.locator('[data-role="slide-live-tag"]')).toBeInViewport({ ratio: 1 });
  expect(errors).toEqual([]);
});

test("the map of the song jumps to a slide and does not send it", async ({ page }) => {
  const errors: string[] = [];
  attachConsoleErrorCollector(page, errors);
  await page.setViewportSize({ width: 1024, height: 768 });
  await openSong(page);
  const pieces = page.locator('[data-role="song-map-slide"]');
  await expect(pieces).toHaveCount(await slides(page).count());
  const last = slides(page).last();
  await page.locator(`${worship} [data-role="slides"]`).evaluate((el) => el.scrollTo(0, 0));
  await expect(last).not.toBeInViewport({ ratio: 1 });
  await pieces.last().click();
  await expect(last).toBeInViewport({ ratio: 0.99 });
  await expect(live(page)).toHaveCount(0);
  expect(errors).toEqual([]);
});

test("the colours are chosen in Nastavenia, change at once and stay", async ({ page }) => {
  const errors: string[] = [];
  attachConsoleErrorCollector(page, errors);
  await page.goto(`${app.baseURL}/ui/operator/settings`);
  await page.waitForSelector('body[data-wasm-ready="true"]', { state: "attached" });
  const html = page.locator("html");
  const choice = (theme: string) => page.locator(`[data-role="pref-theme"][data-theme="${theme}"]`);
  await expect(html).toHaveAttribute("data-ws-theme", "blue");
  await expect(choice("blue")).toHaveAttribute("aria-pressed", "true");
  const blue = await tone(page, "--accent");

  await choice("turquoise").click();
  await expect(html).toHaveAttribute("data-ws-theme", "turquoise");
  await expect(choice("turquoise")).toHaveAttribute("aria-pressed", "true");
  await expect(choice("blue")).toHaveAttribute("aria-pressed", "false");
  const turquoise = await tone(page, "--accent");
  expect(turquoise).not.toBe(blue);

  // Another section and a page loaded again keep it.
  await openView(page, "worship");
  expect(await tone(page, "--accent")).toBe(turquoise);
  await page.reload();
  await page.waitForSelector('body[data-wasm-ready="true"]', { state: "attached" });
  await expect(html).toHaveAttribute("data-ws-theme", "turquoise");
  await expect(page.locator("body")).toHaveCSS("background-color", await tone(page, "--bg"));
  expect(errors).toEqual([]);
});
