/**
 * #1048 — Bible places on `/ui/study`: a place name in a verse is marked, a tap
 * opens its sheet (map, how sure the location is, the source line, the photo's
 * author) at its own URL, Back closes it. The owner's example: 2 Sam 8:1,
 * Meteg-Amma; and Gen 14:15, Chóbu and Damasku (#1056). Map tiles and the
 * Wikimedia photo are external: they are served a
 * blank PNG here, so the test needs no internet and the console stays clean.
 * Nothing here reaches a wall (T11).
 */
import { test, expect, type BrowserContextOptions, type Page } from "@playwright/test";
import {
  deriveTestConfig,
  PHONE_390,
  refreshDevData,
  startTestServer,
  stopServer,
  type ServerHandle,
} from "./support";
import { expectChapter, finish, openStudy, verse } from "./study-support";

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

const DESKTOP: BrowserContextOptions = { viewport: { width: 1280, height: 900 } };
const SEB_2SA_8 = "/ui/study?t=slk-seb&p=2SA.8";
const KJV_2SA_8 = "/ui/study?t=eng-kjv&p=2SA.8";
const METEG = "a0a52ec";
const BLANK_PNG = Buffer.from(
  "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNkYAAAAAYAAjCB0C8AAAAASUVORK5CYII=",
  "base64",
);

/** The map's tiles and the photo: counted, answered with a blank PNG. */
async function serveExternalImages(page: Page, asked: string[]): Promise<void> {
  await page.route(/^https:\/\/(server\.arcgisonline\.com|commons\.wikimedia\.org)\//, (route) => {
    asked.push(route.request().url());
    return route.fulfill({ status: 200, contentType: "image/png", body: BLANK_PNG });
  });
}

/**
 * `assertNoHorizontalOverflow` counts every element past the edge, and Leaflet's
 * tiles always reach past their map (its container clips them): check the page,
 * the sheet and the map's own box instead.
 */
async function expectSheetFits(page: Page): Promise<void> {
  const report = await page.evaluate(() => {
    const width = window.innerWidth;
    const right = (selector: string) =>
      document.querySelector(selector)?.getBoundingClientRect().right ?? Number.NaN;
    const clipped = getComputedStyle(
      document.querySelector('[data-role="place-map"] .leaflet-container') as Element,
    ).overflow;
    return {
      page: Math.max(document.documentElement.scrollWidth, document.body.scrollWidth) - width,
      sheet: right('[data-role="place-sheet"]') - width,
      map: right('[data-role="place-map"]') - width,
      clipped,
    };
  });
  expect(report.page, "page wider than the viewport").toBeLessThanOrEqual(0);
  expect(report.sheet, "sheet past the right edge").toBeLessThanOrEqual(1);
  expect(report.map, "map past the right edge").toBeLessThanOrEqual(1);
  expect(report.clipped, "Leaflet clips its tiles").toBe("hidden");
}

const mark = (page: Page) =>
  verse(page, 1).locator(`[data-role="bible-place"][data-place="${METEG}"]`);
const sheet = (page: Page) => page.locator('[data-role="place-sheet"]');

async function expectPlaceSheet(page: Page, asked: string[]): Promise<void> {
  await expect(sheet(page)).toHaveAttribute("data-state", "ready");
  await expect(sheet(page).locator(".study-sheet__title")).toHaveText("Meteg-Amma");
  await expect(sheet(page).locator('[data-role="place-kind"]')).toHaveText(
    "mesto · spomína sa raz",
  );
  const map = sheet(page).locator('[data-role="place-map"]');
  await expect(map).toHaveAttribute("data-map-state", "ready");
  await expect(map.locator(".leaflet-control-attribution")).toContainText("Esri");
  await expect(map.locator(".leaflet-tooltip").first()).toContainText("Meteg-Amma?");
  // #1056: a labelled map (seas, coasts, rivers, modern names), not a bare relief.
  expect(asked.some((url) => url.includes("World_Topo_Map/MapServer/tile/"))).toBe(true);
  expect(asked.some((url) => url.includes("World_Shaded_Relief"))).toBe(false);
  await expect(sheet(page).locator('[data-role="place-confidence"]')).toHaveAttribute(
    "data-sure",
    "false",
  );
  await expect(sheet(page).locator('[data-role="place-confidence"]')).toContainText(
    "poloha neistá",
  );
  await expect(sheet(page).locator('[data-role="place-facts"] li').first()).toHaveText(
    "Iné meno pre: Gát",
  );
  await expect(sheet(page).locator('[data-role="place-photo-credit"]')).toHaveText(
    "Foto: Ori~, Wikimedia Commons",
  );
  await expect(sheet(page).locator('[data-role="place-source"]')).toHaveText(
    "Zdroj polohy: OpenBible.info (CC BY 4.0)",
  );
  await expect(sheet(page).locator('[data-role="place-verse"]')).toHaveCount(1);
  await expect(mark(page)).toHaveAttribute("data-active", "true");
}

test("phone: tap Meteg-Ammu in 2 Sam 8:1 → its sheet with the map, Back closes it", async ({
  browser,
}) => {
  const asked: string[] = [];
  const opened = await openStudy(browser, baseURL, PHONE_390, SEB_2SA_8, "slk-seb:2SA.8", async (page) => {
    await serveExternalImages(page, asked);
  });
  const { page } = opened;
  await expect(mark(page)).toHaveText("Meteg-Ammu");
  await expect(mark(page)).toHaveCSS("text-decoration-style", "dotted");

  await mark(page).tap();
  await expect(page).toHaveURL(new RegExp(`s=miesto-${METEG}`));
  // Leaflet is loaded only now, as its own file, never inside the wasm.
  await expect(page.locator('script[data-role="leaflet-js"]')).toHaveAttribute(
    "src",
    "/ui/study/map/leaflet.js",
  );
  await expectPlaceSheet(page, asked);
  await expectSheetFits(page);

  await page.goBack();
  await expect(sheet(page)).toHaveCount(0);
  await expect(page).not.toHaveURL(/s=miesto/);
  await expect(mark(page)).not.toHaveAttribute("data-active", "true");
  await expectChapter(page, "slk-seb:2SA.8");
  await finish(opened);
});

test("desktop: the sheet is a panel beside the text, its link reopens it, a verse chip reads it", async ({
  browser,
}) => {
  const asked: string[] = [];
  const opened = await openStudy(
    browser,
    baseURL,
    DESKTOP,
    `${SEB_2SA_8}&s=miesto-${METEG}`,
    "slk-seb:2SA.8",
    async (page) => {
      await serveExternalImages(page, asked);
    },
  );
  const { page } = opened;
  await expectPlaceSheet(page, asked);
  const box = await sheet(page).boundingBox();
  expect(box?.x ?? 0).toBeGreaterThan(DESKTOP.viewport!.width / 2);

  // A verse naming the place opens it in the reader, the verse highlighted.
  await sheet(page).locator('[data-role="place-verse"]').first().click();
  await expect(sheet(page)).toHaveCount(0);
  await expectChapter(page, "slk-seb:2SA.8");
  await expect(verse(page, 1)).toHaveAttribute("data-selected", "true");

  // The KJV marks its own spelling of the same place.
  await page.goto(KJV_2SA_8);
  await expectChapter(page, "eng-kjv:2SA.8");
  await expect(mark(page)).toHaveText("Metheg-ammah");
  await mark(page).click();
  await expect(sheet(page)).toHaveAttribute("data-state", "ready");
  await expect(sheet(page).locator(".study-sheet__title")).toHaveText("Meteg-Amma");
  await sheet(page).locator('[data-role="study-sheet-close"]').click();
  await expect(sheet(page)).toHaveCount(0);
  await finish(opened);
});

// #1052: the dataset numbers like the KJV; the SEB numbers like the Hebrew. A
// chip opens the verse as the translation being read numbers it.
test("a verse chip opens the SEB's own number: a psalm's title, Joel 4", async ({ browser }) => {
  const asked: string[] = [];
  const opened = await openStudy(
    browser,
    baseURL,
    DESKTOP,
    "/ui/study?t=slk-seb&p=PSA.60&s=miesto-a3c7b44",
    "slk-seb:PSA.60",
    async (page) => {
      await serveExternalImages(page, asked);
    },
  );
  const { page } = opened;
  // Aram-naharaim: KJV Ps 60:1 is the title (the SEB's 60:1-2) + its first verse.
  await expect(sheet(page)).toHaveAttribute("data-state", "ready");
  const chip = sheet(page).locator('[data-role="place-verse"]');
  await expect(chip).toHaveCount(1);
  await expect(chip).toHaveText(/ 60:1-3$/);
  await chip.click();
  await expect(sheet(page)).toHaveCount(0);
  await expectChapter(page, "slk-seb:PSA.60");
  for (const number of [1, 2, 3]) {
    await expect(verse(page, number)).toHaveAttribute("data-selected", "true");
  }
  await expect(verse(page, 4)).not.toHaveAttribute("data-selected", "true");

  // Šeby: its last verse, KJV Joel 3:8, is SEB Joel 4:8.
  await page.goto("/ui/study?t=slk-seb&p=JOL.4&s=miesto-a81ab85");
  await expect(sheet(page)).toHaveAttribute("data-state", "ready");
  await sheet(page).locator('[data-role="place-verses-more"]').click();
  const last = sheet(page).locator('[data-role="place-verse"]').last();
  await expect(last).toHaveText(/ 4:8$/);
  await last.click();
  await expectChapter(page, "slk-seb:JOL.4");
  await expect(verse(page, 8)).toHaveAttribute("data-selected", "true");
  await finish(opened);
});

// #1056, owner 09.12.2026: "Damask nie je možné kliknúť" and the relief map
// without seas gave no orientation.
test("phone: Gen 14:15 → Damasku opens Damask on a labelled map that shows the sea", async ({
  browser,
}) => {
  const asked: string[] = [];
  const opened = await openStudy(
    browser,
    baseURL,
    PHONE_390,
    "/ui/study?t=slk-seb&p=GEN.14",
    "slk-seb:GEN.14",
    async (page) => {
      await serveExternalImages(page, asked);
    },
  );
  const { page } = opened;
  const places = verse(page, 15).locator('[data-role="bible-place"]');
  await expect(places).toHaveText(["Chóbu", "Damasku"]);
  const damask = verse(page, 15).locator('[data-role="bible-place"][data-place="a69c1d4"]');
  await damask.tap();
  await expect(page).toHaveURL(/s=miesto-a69c1d4/);
  await expect(sheet(page)).toHaveAttribute("data-state", "ready");
  await expect(sheet(page).locator(".study-sheet__title")).toHaveText("Damask");
  const map = sheet(page).locator('[data-role="place-map"]');
  await expect(map).toHaveAttribute("data-map-state", "ready");
  await expect(map.locator(".leaflet-control-attribution")).toContainText("Esri");
  const tiles = asked.filter((url) => url.includes("World_Topo_Map/MapServer/tile/"));
  expect(tiles.length, "labelled tiles asked").toBeGreaterThan(0);
  // Zoom 7: Damascus with the coast of the Mediterranean (and Galilee) in view.
  expect(tiles.every((url) => /\/tile\/7\//.test(url)), tiles.join(" ")).toBe(true);
  await expectSheetFits(page);
  // The other place of the verse keeps its own sheet, titled in the nominative.
  await page.goBack();
  await expect(sheet(page)).toHaveCount(0);
  await verse(page, 15).locator('[data-role="bible-place"][data-place="a6779cd"]').tap();
  await expect(sheet(page).locator(".study-sheet__title")).toHaveText("Chóba");
  await finish(opened);
});

// #1056 reopened, SNV v0.4.429 at 390 px: the phone map was 160 px tall and
// Leaflet's attribution wrapped to ~6 lines over its lower half — only Beirut
// and Damascus showed, no sea. The map is tall enough to read and the
// attribution stays ONE line ("Powered by Esri" still in view).
test("phone: the place map is tall enough and its attribution is one line", async ({ browser }) => {
  const asked: string[] = [];
  const opened = await openStudy(
    browser,
    baseURL,
    PHONE_390,
    "/ui/study?t=slk-seb&p=GEN.14",
    "slk-seb:GEN.14",
    async (page) => {
      await serveExternalImages(page, asked);
    },
  );
  const { page } = opened;
  await verse(page, 15).locator('[data-role="bible-place"][data-place="a69c1d4"]').tap();
  await expect(sheet(page)).toHaveAttribute("data-state", "ready");
  const map = sheet(page).locator('[data-role="place-map"]');
  await expect(map).toHaveAttribute("data-map-state", "ready");
  const attribution = map.locator(".leaflet-control-attribution");
  await expect(attribution).toContainText("Powered by Esri");
  const mapBox = await map.boundingBox();
  const textBox = await attribution.boundingBox();
  expect(mapBox, "the map has a box").not.toBeNull();
  expect(textBox, "the attribution has a box").not.toBeNull();
  expect(mapBox?.height ?? 0, "map height on a 390 px phone").toBeGreaterThanOrEqual(240);
  const share = (textBox?.height ?? 0) / (mapBox?.height ?? 1);
  expect(share, "attribution share of the map's height").toBeLessThan(0.15);
  // One line: no taller than its own line box.
  const lines = await attribution.evaluate((el) => {
    const style = getComputedStyle(el);
    const line = parseFloat(style.lineHeight) || parseFloat(style.fontSize) * 1.4;
    return el.getBoundingClientRect().height / line;
  });
  expect(lines, "attribution lines").toBeLessThan(1.6);
  // "Powered by Esri" opens the line and is not cut off.
  const esriVisible = await attribution.evaluate((el) => {
    const range = document.createRange();
    const walker = document.createTreeWalker(el, NodeFilter.SHOW_TEXT);
    let node: Node | null;
    while ((node = walker.nextNode())) {
      const at = (node.textContent ?? "").indexOf("Powered by Esri");
      if (at >= 0) {
        range.setStart(node, at);
        range.setEnd(node, at + "Powered by Esri".length);
        const r = range.getBoundingClientRect();
        const box = el.getBoundingClientRect();
        return r.right <= box.right + 0.5 && r.left >= box.left - 0.5;
      }
    }
    return false;
  });
  expect(esriVisible, "Powered by Esri in view").toBe(true);
  await finish(opened);
});
