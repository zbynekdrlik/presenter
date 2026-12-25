/**
 * #1048 / #1089 — Bible places on `/ui/study`: a place name in a verse is
 * marked, a tap opens its sheet (v2: the era map, the photos in an in-app
 * viewer, the AI article, videos, the verses) at its own URL, Back closes it.
 * The owner's example: 2 Sam 8:1, Meteg-Amma; and Gen 14:15, Chóbu and Damasku
 * (#1056). This file runs with the site's AI for places OFF (the default test
 * server): the sheet shows the map base, the place table's photos and the
 * verses, and says the AI part is off; `study-place-story.spec.ts` runs it ON.
 * Map tiles, glyphs, terrain and photos are answered inside the test
 * (`study-map-routes.ts`). Nothing here reaches a wall (T11).
 */
import { test, expect, type BrowserContextOptions, type Page } from "@playwright/test";
import {
  deriveTestConfig,
  PHONE_390,
  refreshDevData,
  startTestServer,
  stopServer,
  touchDrag,
  type ServerHandle,
} from "./support";
import { serveMapAndMedia, WEBGL_LAUNCH } from "./study-map-routes";
import { expectChapter, finish, openStudy, verse } from "./study-support";

test.describe.configure({ timeout: 180_000 });
test.use(WEBGL_LAUNCH);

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

/** The page, the sheet and the map's own box stay inside the viewport. */
async function expectSheetFits(page: Page): Promise<void> {
  const report = await page.evaluate(() => {
    const width = window.innerWidth;
    const right = (selector: string) =>
      document.querySelector(selector)?.getBoundingClientRect().right ?? Number.NaN;
    const map = document.querySelector('[data-role="place-map"]') as Element;
    return {
      page: Math.max(document.documentElement.scrollWidth, document.body.scrollWidth) - width,
      sheet: right('[data-role="place-sheet"]') - width,
      map: right('[data-role="place-map"]') - width,
      clipped: getComputedStyle(map).overflow,
      height: map.getBoundingClientRect().height,
    };
  });
  expect(report.page, "page wider than the viewport").toBeLessThanOrEqual(0);
  expect(report.sheet, "sheet past the right edge").toBeLessThanOrEqual(1);
  expect(report.map, "map past the right edge").toBeLessThanOrEqual(1);
  expect(report.clipped, "the map clips its canvas").toBe("hidden");
  expect(report.height, "a map tall enough to read").toBeGreaterThanOrEqual(300);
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
  await expect(map.locator('[data-role="place-map-canvas"]')).toHaveAttribute("data-map-state", "ready");
  // AI off on this server: the base map and the pin, no scene to draw.
  await expect(map).toHaveAttribute("data-scene-state", "off");
  await expect(map.locator('[data-role="place-map-making"]')).toHaveCount(0);
  // The era style: OpenFreeMap's land and water, never the old Esri map.
  expect(asked.some((url) => url.startsWith("https://tiles.openfreemap.org/"))).toBe(true);
  expect(asked.some((url) => url.includes("arcgisonline"))).toBe(false);
  await expect(sheet(page).locator('[data-role="place-photo"]')).toHaveCount(4);
  await expect(sheet(page).locator('[data-role="place-article"]')).toHaveAttribute(
    "data-article-state",
    "off",
  );
  await expect(sheet(page).locator('[data-role="place-article-off"]')).toContainText(
    "AI tu nie je zapnutá",
  );
  await expect(sheet(page).locator('[data-role="place-update"]')).toBeDisabled();
  await expect(sheet(page).locator('[data-role="place-source"]')).toContainText(
    "Poloha: OpenBible.info (CC BY 4.0)",
  );
  await expect(sheet(page).locator('[data-role="place-verse"]')).toHaveCount(1);
  await expect(mark(page)).toHaveAttribute("data-active", "true");
}

test("phone: tap Meteg-Ammu in 2 Sam 8:1 → its sheet with the era map, Back closes it", async ({
  browser,
}) => {
  const asked: string[] = [];
  const opened = await openStudy(browser, baseURL, PHONE_390, SEB_2SA_8, "slk-seb:2SA.8", async (page) => {
    await serveMapAndMedia(page, asked);
  });
  const { page } = opened;
  await expect(mark(page)).toHaveText("Meteg-Ammu");
  // Quiet, yet seen: 1 px at 38 % vanished on the owner's phone (#1129).
  await expect(mark(page)).toHaveCSS("text-decoration-line", "underline");
  await expect(mark(page)).toHaveCSS("text-decoration-thickness", "1.5px");
  await expect(mark(page)).toHaveCSS("text-decoration-color", "rgba(148, 163, 184, 0.65)");

  await mark(page).tap();
  await expect(page).toHaveURL(new RegExp(`s=miesto-${METEG}`));
  // MapLibre is loaded only now, as its own file, never inside the wasm.
  await expect(page.locator('script[data-role="maplibre-js"]')).toHaveAttribute(
    "src",
    "/ui/study/map/maplibre-gl.js",
  );
  await expectPlaceSheet(page, asked);
  await expectSheetFits(page);
  // #1100: at once, without the AI: about which year it is; and the whole screen of a phone.
  await expect(sheet(page).locator('[data-role="place-when"]')).toHaveText(
    "Čítaš 2 Samuelova 8 · okolo 1003 – 993 pred Kr.",
  );
  await expect(sheet(page).locator('[data-role="place-mentioned"]')).toHaveText(
    "Miesto sa v Biblii spomína okolo 1003 – 993 pred Kr.",
  );
  const box = await sheet(page).boundingBox();
  const screen = page.viewportSize();
  expect(box?.height ?? 0, "the sheet takes the phone's screen").toBeGreaterThanOrEqual(
    (screen?.height ?? 0) * 0.97,
  );
  await expect(sheet(page).locator('[data-role="study-sheet-close"]')).toBeInViewport();

  await page.goBack();
  await expect(sheet(page)).toHaveCount(0);
  await expect(page).not.toHaveURL(/s=miesto/);
  await expect(mark(page)).not.toHaveAttribute("data-active", "true");
  await expectChapter(page, "slk-seb:2SA.8");
  await finish(opened);
});

// #1089, owner 17.12.2026: "obrázok ktorý keď otvorím tak čistý bordel" — a
// photo opened the Wikimedia page. It opens in the app now and swipes.
test("phone: a photo opens in the app, swipes to the next and shows its author", async ({
  browser,
}) => {
  const asked: string[] = [];
  const opened = await openStudy(
    browser,
    baseURL,
    PHONE_390,
    `${SEB_2SA_8}&s=miesto-${METEG}`,
    "slk-seb:2SA.8",
    async (page) => {
      await serveMapAndMedia(page, asked);
    },
  );
  const { page } = opened;
  await expect(sheet(page)).toHaveAttribute("data-state", "ready");
  const url = page.url();

  // #1098: nothing is written over the pictures of the strip.
  await expect(sheet(page).locator('[data-role="place-photo"]')).toHaveText(["", "", "", ""]);
  await sheet(page).locator('[data-role="place-photo"]').first().tap();
  const viewer = page.locator('[data-role="place-photo-viewer"]');
  await expect(viewer).toBeVisible();
  await expect(viewer.locator('[data-role="place-photo-count"]')).toHaveText("1 / 4");
  await expect(viewer.locator('[data-role="place-photo-credit"]').first()).toContainText("Foto:");
  await expect(viewer.locator('[data-role="place-photo-source"]').first()).toHaveAttribute(
    "href",
    /^https:\/\/commons\.wikimedia\.org\/wiki\/File:/,
  );
  // A REAL one-finger drag (#1098): a scripted scroll ignores `touch-action`
  // and stayed green while a finger could not swipe.
  await touchDrag(page, { x: 330, y: 420 }, { x: 40, y: 420 });
  await expect(viewer.locator('[data-role="place-photo-count"]')).toHaveText("2 / 4");
  await touchDrag(page, { x: 330, y: 420 }, { x: 40, y: 420 });
  await expect(viewer.locator('[data-role="place-photo-count"]')).toHaveText("3 / 4");
  await touchDrag(page, { x: 60, y: 420 }, { x: 350, y: 420 });
  await expect(viewer.locator('[data-role="place-photo-count"]')).toHaveText("2 / 4");
  expect(page.url(), "the photo never leaves the app").toBe(url);

  await viewer.locator('[data-role="place-photo-close"]').tap();
  await expect(viewer).toHaveCount(0);
  await expect(sheet(page)).toHaveAttribute("data-state", "ready");
  await finish(opened);
});

// #1098, owner 22.12.2026: with a mouse the only way to the next photo was to
// close this one and open another.
test("desktop: arrows and keys go through the photos, Esc closes them", async ({ browser }) => {
  const asked: string[] = [];
  const opened = await openStudy(
    browser,
    baseURL,
    DESKTOP,
    `${SEB_2SA_8}&s=miesto-${METEG}`,
    "slk-seb:2SA.8",
    async (page) => {
      await serveMapAndMedia(page, asked);
    },
  );
  const { page } = opened;
  await expect(sheet(page)).toHaveAttribute("data-state", "ready");
  await sheet(page).locator('[data-role="place-photo"]').nth(1).click();
  const viewer = page.locator('[data-role="place-photo-viewer"]');
  const count = viewer.locator('[data-role="place-photo-count"]');
  const prev = viewer.locator('[data-role="place-photo-prev"]');
  const next = viewer.locator('[data-role="place-photo-next"]');
  await expect(count).toHaveText("2 / 4");

  // The clicked thumbnail must not keep the focus: Enter would open it again.
  await page.keyboard.press("ArrowRight");
  await expect(count).toHaveText("3 / 4");
  await page.keyboard.press("Enter");
  await expect(count).toHaveText("3 / 4");
  await page.keyboard.press("ArrowLeft");
  await expect(count, "Enter does not jump back to the clicked photo").toHaveText("2 / 4");

  await next.click();
  await expect(count).toHaveText("3 / 4");
  await prev.click();
  await prev.click();
  await expect(count).toHaveText("1 / 4");
  await expect(prev, "nothing before the first photo").toBeHidden();

  for (const at of ["2 / 4", "3 / 4", "4 / 4"]) {
    await page.keyboard.press("ArrowRight");
    await expect(count).toHaveText(at);
  }
  await expect(next, "nothing after the last photo").toBeHidden();
  await page.keyboard.press("ArrowRight");
  await page.keyboard.press("ArrowLeft");
  await expect(count).toHaveText("3 / 4");

  await page.keyboard.press("Escape");
  await expect(viewer).toHaveCount(0);
  await expect(sheet(page).locator('[data-role="place-photo"]').nth(1)).toBeFocused();
  await expect(sheet(page)).toHaveAttribute("data-state", "ready");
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
      await serveMapAndMedia(page, asked);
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
      await serveMapAndMedia(page, asked);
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

// #1056, owner 09.12.2026: "Damask nie je možné kliknúť".
test("phone: Gen 14:15 → Damasku opens Damask on the era map", async ({ browser }) => {
  const asked: string[] = [];
  const opened = await openStudy(
    browser,
    baseURL,
    PHONE_390,
    "/ui/study?t=slk-seb&p=GEN.14",
    "slk-seb:GEN.14",
    async (page) => {
      await serveMapAndMedia(page, asked);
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
  await expect(map.locator('[data-role="place-map-canvas"]')).toHaveAttribute("data-map-state", "ready");
  // #1129: the satellite picture opens first; the drawing, once chosen, is kept.
  const canvas = map.locator('[data-role="place-map-canvas"]');
  const look = (name: string) => map.locator(`[data-role="place-map-look"][data-look="${name}"]`);
  await expect(canvas).toHaveAttribute("data-look", "satelit");
  await expect(look("satelit")).toHaveAttribute("aria-pressed", "true");
  const satellite = () => asked.filter((url) => url.startsWith("https://tiles.maps.eox.at/")).length;
  await expect.poll(satellite).toBeGreaterThan(0);
  const coloured = () =>
    canvas.locator("canvas").screenshot().then((shot) => shot.toString("base64"));
  const picture = await coloured();
  await look("kresba").tap();
  await expect(canvas).toHaveAttribute("data-look", "kresba");
  await expect.poll(coloured, "the map under the names changes").not.toBe(picture);
  // Full screen and back.
  await map.locator('[data-role="place-map-full"]').tap();
  await expect(map).toHaveClass(/study-era-map--full/);
  await map.locator('[data-role="place-map-full"]').tap();
  await expect(map).not.toHaveClass(/study-era-map--full/);
  await expectSheetFits(page);
  // The other place of the verse keeps its own sheet, titled in the nominative.
  await page.goBack();
  await expect(sheet(page)).toHaveCount(0);
  await verse(page, 15).locator('[data-role="bible-place"][data-place="a6779cd"]').tap();
  await expect(sheet(page).locator(".study-sheet__title")).toHaveText("Chóba");
  await expect(canvas).toHaveAttribute("data-map-state", "ready");
  await expect(canvas).toHaveAttribute("data-look", "kresba");
  await finish(opened);
});
