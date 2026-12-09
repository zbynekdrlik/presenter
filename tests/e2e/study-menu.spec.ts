/**
 * #1058 — the study header holds only what the pastor presses often, the rest
 * is in a standard ☰ menu (owner 09.12.2026, approved mockup
 * docs/mockups/study-header-v1.html). The header is exactly: the place ▾,
 * Biblia | Kázne, Záložky, ☰. The menu: Čítanie (text size, translations,
 * read-aloud), Kde si bol (Back, Forward, the two nearest places, the whole
 * list), O aplikácii (the version). On a phone (390) and a desktop (1280).
 */
import { test, expect, type BrowserContextOptions, type Locator, type Page } from "@playwright/test";
import {
  assertMinTapTarget,
  assertNoHorizontalOverflow,
  deriveTestConfig,
  PHONE_390,
  refreshDevData,
  startTestServer,
  stopServer,
  type ServerHandle,
} from "./support";
import { expectChapter, field, finish, openStudy } from "./study-support";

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

const role = (page: Page, name: string): Locator => page.locator(`[data-role="${name}"]`);
const menu = (page: Page): Locator => role(page, "study-menu-sheet");

const PROFILES: Array<[string, BrowserContextOptions, boolean]> = [
  ["phone 390", PHONE_390, true],
  ["desktop 1280", DESKTOP, false],
];

for (const [name, profile, touch] of PROFILES) {
  const press = (locator: Locator) => (touch ? locator.tap() : locator.click());

  async function openMenu(page: Page): Promise<void> {
    await press(role(page, "study-menu"));
    await expect(menu(page)).toBeVisible();
    await expect(page).toHaveURL(/[?&]s=menu/);
    await expect(role(page, "study-menu")).toHaveAttribute("aria-expanded", "true");
  }

  test(`${name}: the header is the place, Biblia | Kázne, Záložky and ☰ — nothing else`, async ({
    browser,
  }) => {
    const opened = await openStudy(browser, baseURL, profile);
    const { page } = opened;
    const roles = await page
      .locator(".study-head [data-role]")
      .evaluateAll((els) => els.map((el) => (el as HTMLElement).dataset.role));
    expect(roles).toEqual([
      "study-place-open",
      "study-place",
      "study-bible",
      "study-sermons",
      "study-bookmarks",
      "study-menu",
    ]);
    await expect(role(page, "study-place")).toHaveText("Hebrejom 11");
    await expect(role(page, "study-place-open")).toContainText("▾");
    await expect(role(page, "study-bible")).toHaveAttribute("aria-pressed", "true");
    await expect(role(page, "study-sermons")).toHaveAttribute("aria-pressed", "false");
    await assertMinTapTarget(role(page, "study-bookmarks"), 44);
    await assertMinTapTarget(role(page, "study-menu"), 44);
    await assertMinTapTarget(role(page, "study-place-open"), 44);
    await assertMinTapTarget(role(page, "study-bible"), 44);
    await assertMinTapTarget(role(page, "study-sermons"), 44);
    // Záložky carries its name only where there is room for it (mockup 4).
    if (touch) {
      await expect(page.locator(".study-icon__label")).toBeHidden();
    } else {
      await expect(page.locator(".study-icon__label")).toBeVisible();
    }
    await assertNoHorizontalOverflow(page);

    // The place is the way to another one: the cursor goes into the field.
    await press(role(page, "study-place-open"));
    await expect(field(page)).toBeFocused();
    await finish(opened);
  });

  test(`${name}: ☰ opens the menu with its three groups and ✕ closes it`, async ({ browser }) => {
    const opened = await openStudy(browser, baseURL, profile);
    const { page } = opened;
    await openMenu(page);
    const sheet = menu(page);
    await expect(sheet.locator(".study-menu__heading")).toHaveText(["Čítanie", "Kde si bol"]);
    await expect(sheet.locator('[data-role="study-text-size"]')).toContainText("Veľkosť písma");
    await expect(sheet.locator('[data-role="study-text-size-value"]')).toHaveText("Stredné");
    await expect(sheet.locator('[data-role="study-menu-translations"]')).toContainText("Preklady");
    await expect(sheet.locator('[data-role="study-menu-translations"]')).toContainText("SEB");
    await expect(sheet.locator('[data-role="study-menu-listen"]')).toContainText("Čítanie nahlas");
    await expect(sheet.locator('[data-role="study-menu-listen-summary"]')).toContainText("1,0×");
    await expect(sheet.locator('[data-role="history-back"]')).toHaveAttribute("aria-disabled", "true");
    await expect(sheet.locator('[data-role="history-forward"]')).toBeDisabled();
    await expect(sheet.locator('[data-role="study-menu-history"]')).toHaveText(/Celá história/);
    await expect(sheet.locator('[data-role="study-menu-about"]')).toContainText("O aplikácii");
    await expect(sheet.locator('[data-role="study-menu-about"] [data-testid="version"]')).toHaveText(
      /^v\d+\.\d+\.\d+/,
    );
    await assertMinTapTarget(sheet.locator('[data-role="study-text-smaller"]'), 44);
    await assertMinTapTarget(sheet.locator('[data-role="study-text-larger"]'), 44);
    await assertMinTapTarget(sheet.locator('[data-role="history-back"]'), 44);
    await assertMinTapTarget(sheet.locator('[data-role="study-menu-history"]'), 44);
    await assertNoHorizontalOverflow(page);
    if (!touch) {
      // Mockup 4: the menu stands beside the text, the text is not covered.
      const panel = await sheet.boundingBox();
      const text = await role(page, "study-scroll").boundingBox();
      expect(panel && text && text.x + text.width <= panel.x + 1).toBeTruthy();
    }

    // ☰ is ✕ while the menu is open; it closes in place.
    await press(role(page, "study-menu"));
    await expect(menu(page)).toHaveCount(0);
    await expect(page).not.toHaveURL(/[?&]s=/);
    await expect(role(page, "study-menu")).toHaveAttribute("aria-expanded", "false");
    // The sheet's own ✕ too.
    await openMenu(page);
    await press(menu(page).locator('[data-role="study-sheet-close"]'));
    await expect(menu(page)).toHaveCount(0);
    await expect(page).not.toHaveURL(/[?&]s=/);
    await finish(opened);
  });

  test(`${name}: the text size steps with A− and A+ and stays on this device`, async ({ browser }) => {
    const opened = await openStudy(browser, baseURL, profile);
    const { page } = opened;
    const text = page.locator(".study-verse__text").first();
    const size = () => text.evaluate((el) => parseFloat(getComputedStyle(el).fontSize));
    const medium = await size();
    await openMenu(page);
    const value = role(page, "study-text-size-value");
    await press(role(page, "study-text-larger"));
    await expect(value).toHaveText("Väčšie");
    await expect.poll(size).toBeGreaterThan(medium);
    await expect(role(page, "study-text-larger")).toBeDisabled();
    await press(role(page, "study-text-smaller"));
    await press(role(page, "study-text-smaller"));
    await expect(value).toHaveText("Menšie");
    await expect.poll(size).toBeLessThan(medium);
    await expect(role(page, "study-text-smaller")).toBeDisabled();
    // The menu stays open while the size changes.
    await expect(menu(page)).toBeVisible();

    await page.goto("/ui/study?t=slk-seb&p=HEB.11");
    await expectChapter(page, "slk-seb:HEB.11");
    await expect.poll(size).toBeLessThan(medium);
    await finish(opened);
  });

  test(`${name}: Späť, Dopredu, the nearest places and Celá história walk the history`, async ({
    browser,
  }) => {
    const opened = await openStudy(browser, baseURL, profile);
    const { page } = opened;
    await press(role(page, "study-next-chapter"));
    await expectChapter(page, "slk-seb:HEB.12");
    await press(role(page, "study-next-chapter"));
    await expectChapter(page, "slk-seb:HEB.13");

    await openMenu(page);
    await expect(menu(page).locator('[data-role="history-entry"] .study-menu__label')).toHaveText([
      "Hebrejom 12 · SEB",
      "Hebrejom 11 · SEB",
    ]);
    await press(menu(page).locator('[data-role="history-back"]'));
    await expectChapter(page, "slk-seb:HEB.12");
    await expect(menu(page)).toHaveCount(0);
    await expect(page).not.toHaveURL(/[?&]s=/);

    // Opening the menu kept the forward list: Dopredu is lit and goes there.
    await openMenu(page);
    await expect(menu(page).locator('[data-role="history-forward"]')).toBeEnabled();
    await press(menu(page).locator('[data-role="history-forward"]'));
    await expectChapter(page, "slk-seb:HEB.13");
    await expect(menu(page)).toHaveCount(0);

    await openMenu(page);
    await press(menu(page).locator('[data-role="history-entry"]').nth(1));
    await expectChapter(page, "slk-seb:HEB.11");
    await expect(menu(page)).toHaveCount(0);
    await expect(page).not.toHaveURL(/[?&]s=/);

    // Celá história = the whole list; one Back returns to the page, never the menu.
    await press(role(page, "study-next-chapter"));
    await expectChapter(page, "slk-seb:HEB.12");
    await openMenu(page);
    await press(role(page, "study-menu-history"));
    const list = role(page, "history-list");
    await expect(list).toBeVisible();
    await expect(menu(page)).toHaveCount(0);
    await expect(list.locator('[data-role="history-entry"]')).toHaveText(["Hebrejom 11 · SEB"]);
    await page.goBack();
    await expect(list).toHaveCount(0);
    await expect(menu(page)).toHaveCount(0);
    await expectChapter(page, "slk-seb:HEB.12");
    await finish(opened);
  });

  test(`${name}: the system Back closes the menu, and no place ever reopens it`, async ({
    browser,
  }) => {
    const opened = await openStudy(browser, baseURL, profile);
    const { page } = opened;
    await press(role(page, "study-next-chapter"));
    await expectChapter(page, "slk-seb:HEB.12");
    // Nothing ahead: the menu is a sheet like any other, the system Back closes it.
    await openMenu(page);
    await page.goBack();
    await expect(menu(page)).toHaveCount(0);
    await expectChapter(page, "slk-seb:HEB.12");
    await expect(page).not.toHaveURL(/[?&]s=/);

    // A place ahead: the menu keeps it (Dopredu lit); the system Back leaves the
    // place and a Forward to it shows the place, never the menu again.
    await press(role(page, "study-next-chapter"));
    await expectChapter(page, "slk-seb:HEB.13");
    await openMenu(page);
    await press(menu(page).locator('[data-role="history-back"]'));
    await expectChapter(page, "slk-seb:HEB.12");
    await openMenu(page);
    await expect(menu(page).locator('[data-role="history-forward"]')).toBeEnabled();
    await page.goBack();
    await expectChapter(page, "slk-seb:HEB.11");
    await expect(menu(page)).toHaveCount(0);
    await page.goForward();
    await expectChapter(page, "slk-seb:HEB.12");
    await expect(menu(page)).toHaveCount(0);
    await expect(page).not.toHaveURL(/[?&]s=/);
    // Back on HEB.12 the list still holds both neighbours.
    await openMenu(page);
    await expect(menu(page).locator('[data-role="history-entry"] .study-menu__label')).toHaveText([
      "Hebrejom 11 · SEB",
    ]);
    await expect(menu(page).locator('[data-role="history-forward"]')).toBeEnabled();
    await finish(opened);
  });

  test(`${name}: a menu from a link closes in place and its place stays a row`, async ({ browser }) => {
    const opened = await openStudy(browser, baseURL, profile, "/ui/study?t=slk-seb&p=HEB.11&s=menu");
    const { page } = opened;
    await expect(menu(page)).toBeVisible();
    await press(role(page, "study-menu"));
    await expect(menu(page)).toHaveCount(0);
    await expect(page).toHaveURL(/\/ui\/study\?t=slk-seb&p=HEB\.11$/);
    await press(role(page, "study-next-chapter"));
    await expectChapter(page, "slk-seb:HEB.12");
    await openMenu(page);
    await expect(menu(page).locator('[data-role="history-back"]')).toHaveAttribute("aria-disabled", "false");
    await expect(menu(page).locator('[data-role="history-entry"] .study-menu__label')).toHaveText([
      "Hebrejom 11 · SEB",
    ]);
    await finish(opened);
  });

  test(`${name}: Preklady and Čítanie nahlas open their sheets, Kázne and Biblia switch`, async ({
    browser,
  }) => {
    const opened = await openStudy(browser, baseURL, profile);
    const { page } = opened;
    await openMenu(page);
    await press(role(page, "study-menu-translations"));
    await expect(role(page, "study-translations-sheet")).toBeVisible();
    await expect(page).toHaveURL(/[?&]s=preklady/);
    await expect(menu(page)).toHaveCount(0);
    await page.goBack();
    await expect(role(page, "study-translations-sheet")).toHaveCount(0);
    await expect(page).not.toHaveURL(/[?&]s=/);

    await openMenu(page);
    await press(role(page, "study-menu-listen"));
    await expect(role(page, "study-listen-sheet")).toBeVisible();
    await expect(page).toHaveURL(/[?&]s=citanie/);
    await page.goBack();
    await expect(role(page, "study-listen-sheet")).toHaveCount(0);

    // Kázne from the open menu: the switch lights where you are.
    await openMenu(page);
    await press(role(page, "study-sermons"));
    await expect(role(page, "sermon-list")).toBeVisible();
    await expect(menu(page)).toHaveCount(0);
    await expect(role(page, "study-sermons")).toHaveAttribute("aria-pressed", "true");
    await expect(role(page, "study-bible")).toHaveAttribute("aria-pressed", "false");
    await expect(role(page, "study-place")).toHaveText("Štúdium");
    await expect(role(page, "study-bookmarks")).toBeVisible();
    await press(role(page, "study-bible"));
    await expectChapter(page, "slk-seb:HEB.11");
    await expect(role(page, "study-bible")).toHaveAttribute("aria-pressed", "true");
    await finish(opened);
  });
}
