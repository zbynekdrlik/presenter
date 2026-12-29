/**
 * #1142: every text of the study can be read and every key stands by itself, in
 * both themes and on every screen it is used on.
 */
import { test, expect, type Locator, type Page } from "@playwright/test";
import { contrast, overlap } from "./look-support";
import { PHONE_390, useTestServer } from "./support";
import { finish, openStudy } from "./study-support";
import { sermonsOf } from "./sermon-support";

test.describe.configure({ timeout: 120_000 });

const app = useTestServer();

const role = (at: Page | Locator, name: string) => at.locator(`[data-role="${name}"]`);
const READABLE = 4.5;

const makeFolder = async (name: string): Promise<number> => {
  const response = await fetch(`${app.baseURL}/bible/study/bookmark-folders`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ name }),
  });
  expect(response.ok).toBe(true);
  return ((await response.json()) as { id: number }).id;
};

const inTheme = (theme: string) => (page: Page) =>
  page.addInitScript((theme) => localStorage.setItem("presenter:theme", JSON.stringify(theme)), theme);

for (const theme of ["blue", "turquoise"]) {
  test(`what stands on a chosen row can be read (${theme})`, async ({ browser }) => {
    const sermon = await sermonsOf(app).create(`Kázeň ${theme}`, [1]);
    const folder = await makeFolder(`Farba ${theme}`);
    const opened = await openStudy(browser, app.baseURL, PHONE_390, "/ui/study?view=sermons&t=slk-seb", null, async (page) => {
      await inTheme(theme)(page);
      await page.addInitScript((id) => localStorage.setItem("presenter:study.activeSermon", JSON.stringify(id)), sermon);
    });
    const { page } = opened;
    const row = page.locator('[data-role="sermon-row"][data-active="true"]');
    await expect(row).toBeVisible();
    for (const part of [".sermon-row__title", ".sermon-row__detail", ".sermon-row__date"]) {
      expect(await contrast(row.locator(part)), part).toBeGreaterThanOrEqual(READABLE);
    }
    await page.goto(`/ui/study?t=slk-seb&p=HEB.11&s=zalozky${folder}`);
    await role(page, "bookmarks-folder").tap();
    const chosen = page.locator('[data-role="bookmark-folder"][aria-pressed="true"]');
    for (const part of ["span", "i"]) {
      expect(await contrast(chosen.locator(part)), part).toBeGreaterThanOrEqual(READABLE);
    }
    await finish(opened);
  });

  test(`the keys on the map and the sources under it can be read (${theme})`, async ({ browser }) => {
    const opened = await openStudy(browser, app.baseURL, PHONE_390, "/ui/study?t=slk-seb&p=HEB.11", "slk-seb:HEB.11", inTheme(theme));
    const { page } = opened;
    // The rules themselves: no map is drawn on a test machine.
    const found = await page.evaluate(() => {
      const host = document.querySelector(".study")!;
      host.insertAdjacentHTML(
        "beforeend",
        // The switch lies over the map, on a drawn one over its lightest colour.
        '<div data-probe class="study-era-map" style="position:fixed;top:0;left:0;background:#fff">' +
          '<div class="ws-modes study-era-map__look"><button aria-pressed="false" id="probe-look">Kresba</button></div></div>' +
          '<div style="position:fixed;top:0;left:0;background:var(--panel)">' +
          '<p class="study-place__source" id="probe-source">Zdroj</p></div>',
      );
      return document.querySelectorAll("[data-probe]").length;
    });
    expect(found).toBe(1);
    for (const probe of ["#probe-look", "#probe-source"]) {
      expect(await contrast(page.locator(probe)), probe).toBeGreaterThanOrEqual(READABLE);
    }
    await finish(opened);
  });
}

test("deleting a folder is red, and the chosen folder keeps its ground under the mouse", async ({ browser }) => {
  const folder = await makeFolder("Hrdinovia");
  const opened = await openStudy(browser, app.baseURL, { viewport: { width: 1280, height: 860 } }, `/ui/study?t=slk-seb&p=HEB.11&s=zalozky${folder}`);
  const { page } = opened;
  await role(page, "bookmarks-folder").click();
  const color = (of: Locator) => of.evaluate((el) => getComputedStyle(el).color);
  const red = await role(page, "bookmark-folders").evaluate((el) => {
    const probe = el.appendChild(document.createElement("b"));
    probe.style.color = "var(--red)";
    const color = getComputedStyle(probe).color;
    probe.remove();
    return color;
  });
  expect(await color(role(page, "bookmark-folder-delete"))).toBe(red);
  expect(await color(role(page, "bookmark-folder-rename"))).not.toBe(red);
  const chosen = page.locator('[data-role="bookmark-folder"][aria-pressed="true"]');
  const ground = () => chosen.evaluate((el) => getComputedStyle(el).backgroundColor);
  await page.mouse.move(5, 5);
  const before = await ground();
  await chosen.hover();
  await page.waitForTimeout(300);
  expect(await ground()).toBe(before);
  await finish(opened);
});

test("the smallest phone shows the whole name of the plan and enough of a long book", async ({ browser }) => {
  const small = { ...PHONE_390, viewport: { width: 320, height: 568 } };
  const opened = await openStudy(browser, app.baseURL, small, "/ui/study?view=plan&t=slk-seb", null);
  const { page } = opened;
  const isCut = (of: Locator) =>
    of.evaluate((el) => {
      const range = document.createRange();
      range.selectNodeContents(el);
      let box: Element | null = el;
      while (box && getComputedStyle(box).overflowX === "visible") box = box.parentElement;
      return range.getBoundingClientRect().right > box!.getBoundingClientRect().right + 0.5;
    });
  await expect(role(page, "study-place")).toHaveText("Čítací plán");
  expect(await isCut(role(page, "study-place"))).toBe(false);
  await page.goto("/ui/study?t=slk-seb&p=HEB.11");
  await expect(role(page, "study-place")).toContainText("Hebrejom");
  // The chapter behind it is never cut, so a long name gives way, with an ellipsis.
  expect((await page.locator(".study-head__book").boundingBox())!.width).toBeGreaterThanOrEqual(59);
  await finish(opened);
});

for (const width of [1024, 1280, 1366]) {
  test(`beside a sermon and its slides the field and the translations stand apart at ${width} px`, async ({ browser }) => {
    const sermon = await sermonsOf(app).create(`Kázeň ${width}`, [1, 3]);
    const profile = { viewport: { width, height: 860 } };
    const opened = await openStudy(browser, app.baseURL, profile, `/ui/study?t=slk-seb&p=HEB.11&pane=${sermon}&s=nahlad`);
    const { page } = opened;
    if (!(await role(page, "sermon-preview").isVisible())) await role(page, "sermon-preview-open").click();
    await expect(role(page, "sermon-preview")).toBeVisible();
    const favourites = role(page, "study-fav");
    for (let i = 0; i < (await favourites.count()); i++) {
      expect(await overlap(role(page, "study-field"), favourites.nth(i)), `translation ${i + 1}`).toBe(0);
    }
    await finish(opened);
  });
}

test("the name of a wife in the family tree does not lie over the children under it", async ({ browser }) => {
  const opened = await openStudy(browser, app.baseURL, PHONE_390, "/ui/study?t=slk-seb&p=RUT.4", "slk-seb:RUT.4");
  const { page } = opened;
  await page.locator('[data-role="bible-person"][data-person="david-rut-4-17"]').first().tap();
  const partners = page.locator(".study-tree__partner");
  await expect(partners.first()).toBeVisible();
  const keys = page.locator(".study-tree__children .ws-button, .study-tree__partner");
  for (let i = 0; i < (await partners.count()); i++) {
    const box = (await partners.nth(i).boundingBox())!;
    expect(box.height, "a finger's height").toBeGreaterThanOrEqual(43);
    for (let k = 0; k < (await keys.count()); k++) {
      if (await keys.nth(k).evaluate((el, other) => el === other, await partners.nth(i).elementHandle())) continue;
      expect(await overlap(partners.nth(i), keys.nth(k)), `partner ${i + 1}, key ${k + 1}`).toBe(0);
    }
  }
  await finish(opened);
});
