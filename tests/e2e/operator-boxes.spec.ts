/**
 * What lies over the operator's page: a dialog, and a question over it (#1142).
 * They come and go with a press, and that press must not do anything else: not
 * delete, not send a slide to the wall, not move the page under them.
 */
import { test, expect, type Browser, type BrowserContextOptions, type Locator, type Page } from "@playwright/test";
import {
  answer,
  attachConsoleErrorCollector,
  headerMenu,
  PHONE_390,
  selectPassage,
  useTestServer,
} from "./support";

test.describe.configure({ timeout: 120_000 });

const app = useTestServer();
const PLAYLIST = "_E2E Zoznam";
const SEPARATOR = "_E2E Oddeľovač";
const LIBRARY = "_E2E Knižnica";
const SONG = "_E2E Pieseň";
let playlist = "";
let song = "";

const role = (page: Page, name: string) => page.locator(`[data-role="${name}"]`);
const isOpen = (box: Locator, open: boolean) => expect(box).toHaveAttribute("data-open", String(open));

async function send(method: string, path: string, body?: unknown) {
  const response = await fetch(`${app.baseURL}${path}`, {
    method,
    headers: { "content-type": "application/json" },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  const text = await response.text();
  expect(response.ok, `${method} ${path}: ${response.status} ${text.slice(0, 200)}`).toBe(true);
  return text ? JSON.parse(text) : null;
}

test.beforeAll(async () => {
  const library = await send("POST", "/libraries", { name: LIBRARY });
  await send("POST", `/libraries/${library.id}/favorite`, { favorite: true });
  const slides = Array.from({ length: 12 }, (_, i) => ({ main: `Sloha ${i + 1}\nDruhý riadok` }));
  const made = await send("POST", `/libraries/${library.id}/presentations`, { name: SONG, slides });
  song = made.presentation.id;
  playlist = (await send("POST", "/playlists", { name: PLAYLIST, showInDashboard: true })).id;
  await send("PUT", `/playlists/${playlist}/entries`, {
    entries: [
      { type: "separator", name: SEPARATOR },
      { type: "presentation", presentationId: song },
      { type: "separator", name: "_E2E Na odobratie" },
    ],
  });
});

interface Opened {
  page: Page;
  /** Every request that changes something, in the order it was sent. */
  sent: string[];
  finish: () => Promise<void>;
}

async function openPage(browser: Browser, path: string, options: BrowserContextOptions = {}): Promise<Opened> {
  const context = await browser.newContext(options);
  const page = await context.newPage();
  const messages: string[] = [];
  attachConsoleErrorCollector(page, messages);
  const sent: string[] = [];
  page.on("request", (request) => {
    const { pathname } = new URL(request.url());
    if (request.method() !== "GET" && !pathname.startsWith("/ui/")) {
      sent.push(`${request.method()} ${pathname}`);
    }
  });
  await page.goto(`${app.baseURL}${path}`);
  await page.waitForSelector('body[data-wasm-ready="true"]', { state: "attached" });
  return {
    page,
    sent,
    finish: async () => {
      expect(messages).toEqual([]);
      await context.close();
    },
  };
}

const setMode = (page: Page, mode: "live" | "edit") =>
  page.locator(`[data-role="mode-toggle"][data-mode="${mode}"]:visible`).first().click();

const slideCards = (page: Page) => page.locator('[data-role="slides"] [data-slide-id]');

async function openSong(page: Page): Promise<void> {
  await page.locator('[data-role="library-item"]', { hasText: LIBRARY }).click();
  await page.locator('[data-role="presentation-item"]', { hasText: SONG }).first().click();
  await expect(slideCards(page)).toHaveCount(12);
}

const pencil = (page: Page) =>
  page
    .locator("li", { has: page.locator('[data-role="playlist-item"]', { hasText: PLAYLIST }) })
    .locator('[data-action="playlist-edit"]');

const middle = async (of: Locator) => {
  const box = await of.boundingBox();
  expect(box, "it is on the screen").not.toBeNull();
  return { x: box!.x + box!.width / 2, y: box!.y + box!.height / 2 };
};

/** As a hand does it: the second press comes where the first one was. */
async function pressTwice(page: Page, on: Locator, tap = false): Promise<void> {
  // Whoever has just opened something looks at it first.
  await expect(role(page, "tap-shield")).toBeHidden();
  const { x, y } = await middle(on);
  const press = () => (tap ? page.touchscreen.tap(x, y) : page.mouse.click(x, y));
  await press();
  await page.waitForTimeout(130);
  await press();
}

test("a question is answered also when the list under it was drawn anew meanwhile", async ({ browser }) => {
  const { id: gone } = await send("POST", "/bible/presentations", { name: "_E2E Preč" });
  await send("POST", `/bible/presentations/${gone}/archive`);
  const { page, sent, finish } = await openPage(browser, "/ui/operator/bible");
  await page.locator('[data-role="bible-tab"][data-tab="prepared"]:visible').click();
  await role(page, "presentations-archive-toggle").click();
  const archived = page.locator(`[data-role="archived-presentation"][data-presentation-id="${gone}"]`);
  await archived.locator('[data-role="archived-delete"]').click();
  await isOpen(role(page, "question"), true);

  // Somebody else makes a presentation: every list of them comes anew.
  const { id: other } = await send("POST", "/bible/presentations", { name: "_E2E Od kolegu" });
  await expect(page.locator(`[data-presentation-id="${other}"]`).first()).toBeVisible();
  await answer(page, true);
  await expect.poll(() => sent).toContain(`DELETE /bible/presentations/${gone}`);
  await expect(archived).toHaveCount(0);
  await expect(role(page, "toast")).toHaveAttribute("data-variant", "success");
  await finish();
});

test("a name is kept also when the list under it was drawn anew meanwhile", async ({ browser }) => {
  const { page, finish } = await openPage(browser, "/ui/operator");
  await setMode(page, "edit");
  await page.locator('[data-role="playlist-item"]', { hasText: PLAYLIST }).click();
  const rows = page.locator('[data-role="presentation-item"][data-type="separator"]');
  await expect(rows).toHaveCount(2);

  // The server answers about the entry that was removed only when the name is written.
  let answers = () => {};
  const written = new Promise<void>((resolve) => (answers = resolve));
  await page.route(`**/playlists/${playlist}/entries`, async (route) => {
    await written;
    await route.continue();
  });
  await page.locator('[data-action="entry-remove"]').last().click();
  await page.locator('[data-action="separator-rename"]').first().click();
  await role(page, "name-field").fill("_E2E Nový názov");
  answers();
  await expect(rows).toHaveCount(1);
  await role(page, "name-yes").click();
  await expect(rows.first()).toContainText("_E2E Nový názov");
  await finish();
});

test("the second tap of a double tap is no answer", async ({ browser }) => {
  const { page, sent, finish } = await openPage(browser, "/ui/operator", PHONE_390);
  await setMode(page, "edit");
  await openSong(page);
  const question = role(page, "question");
  const bin = slideCards(page).nth(3).locator('[data-action="delete"]');
  await bin.tap();
  await isOpen(question, true);
  const yes = await middle(role(page, "question-yes"));
  await role(page, "question-no").tap();
  await isOpen(question, false);

  // The list is scrolled so that the answer comes right under the finger.
  const at = await middle(bin);
  await page.locator('[data-role="slides"]').evaluate((slides, by) => {
    let box: Element | null = slides;
    while (box && box.scrollHeight <= box.clientHeight + 5) box = box.parentElement;
    box?.scrollBy(0, by);
  }, at.y - yes.y);
  // A list scrolls by whole points of the screen, so "right" is within a point or two.
  await expect
    .poll(async () => Math.abs((await middle(bin)).y - yes.y))
    .toBeLessThanOrEqual(2);
  await pressTwice(page, bin, true);
  await isOpen(question, true);
  await expect(slideCards(page)).toHaveCount(12);
  expect(sent.filter((one) => one.startsWith("DELETE"))).toEqual([]);
  await answer(page, false);
  await finish();
});

test("a double click on a key of a dialog or of a question sends nothing to the wall", async ({ browser }) => {
  const { page, sent, finish } = await openPage(browser, "/ui/operator");
  await setMode(page, "live");
  await openSong(page);
  const dialog = role(page, "playlist-edit-modal");
  const question = role(page, "question");
  for (const key of ["playlist-edit-cancel", "dialog-close", "playlist-edit-save"]) {
    await pencil(page).click();
    await isOpen(dialog, true);
    await pressTwice(page, dialog.locator(`[data-role="${key}"]`));
    await isOpen(dialog, false);
  }
  await pencil(page).click();
  const shown = role(page, "playlist-edit-dashboard");
  await expect(shown).toBeChecked();
  await role(page, "playlist-edit-delete").click();
  await isOpen(question, true);
  await pressTwice(page, role(page, "question-no"));
  await isOpen(question, false);
  await isOpen(dialog, true);
  await expect(shown).toBeChecked();
  expect(sent.filter((one) => one.includes("/stage/"))).toEqual([]);
  await finish();
});

test("the phone's own Back closes the question, then the song, and leaves the section last", async ({ browser }) => {
  const { page, sent, finish } = await openPage(browser, "/ui/operator/timers", PHONE_390);
  const body = page.locator("body");
  const question = role(page, "question");
  await page.locator('[data-role="phone-tab"][data-view="worship"]').tap();
  await setMode(page, "edit");
  await openSong(page);
  await expect(body).toHaveAttribute("data-song", "open");
  const bin = slideCards(page).first().locator('[data-action="delete"]');
  await bin.tap();
  await isOpen(question, true);
  await page.goBack();
  await isOpen(question, false);
  await expect(body).toHaveAttribute("data-song", "open");
  expect(sent.filter((one) => one.startsWith("DELETE"))).toEqual([]);

  // Closed with its own key, it leaves no step that Back would only take away.
  await bin.tap();
  await answer(page, false);
  await expect.poll(() => page.evaluate(() => Boolean(history.state?.boxes))).toBe(false);
  await page.goBack();
  await expect(body).toHaveAttribute("data-song", "list");
  await expect(body).toHaveAttribute("data-view", "worship");

  // The same with a dialog and a question over it.
  await pencil(page).tap();
  await role(page, "playlist-edit-delete").tap();
  await isOpen(question, true);
  await page.goBack();
  await isOpen(question, false);
  await isOpen(role(page, "playlist-edit-modal"), true);
  await page.goBack();
  await isOpen(role(page, "playlist-edit-modal"), false);
  await expect(body).toHaveAttribute("data-view", "worship");
  await page.goBack();
  await expect(body).toHaveAttribute("data-view", "timers");
  await finish();
});

const UPRIGHT = PHONE_390.viewport;
const ON_ITS_SIDE = { width: 844, height: 390 };

/** The browser has gone where the page sent it: no entry of a closed box is left. */
const boxesInHistory = (page: Page) =>
  expect.poll(() => page.evaluate(() => Number(history.state?.boxes ?? 0)));

async function openPrepared(page: Page, id: string): Promise<void> {
  await page.locator('[data-role="bible-tab"][data-tab="prepared"]').tap();
  await page.locator(`[data-role="presentation-card"][data-presentation-id="${id}"]`).tap();
  await expect(role(page, "slide-card")).toHaveCount(3);
}

async function preparedPresentation(name: string): Promise<string> {
  const { id } = await send("POST", "/bible/presentations", { name });
  await send("POST", `/bible/presentations/${id}/append`, {
    slides: [1, 2, 3].map((n) => ({
      bibleMain: `${n}. Slovo na stene`,
      bibleTranslation: "",
      bibleMainReference: `Test ${n} (SEB)`,
    })),
  });
  return id;
}

test("a question closed on a phone that lies on its side leaves open what is beside the lists", async ({ browser }) => {
  const { page, finish } = await openPage(browser, "/ui/operator", { ...PHONE_390, viewport: ON_ITS_SIDE });
  const body = page.locator("body");
  const question = role(page, "question");
  await setMode(page, "edit");
  await openSong(page);
  const bin = slideCards(page).first().locator('[data-action="delete"]');
  await bin.tap();
  await answer(page, false);
  await boxesInHistory(page).toBe(0);
  await bin.tap();
  await isOpen(question, true);
  await page.goBack();
  await isOpen(question, false);
  await page.setViewportSize(UPRIGHT);
  await expect(body).toHaveAttribute("data-song", "open");
  await expect(slideCards(page).first()).toBeInViewport();
  await page.goBack();
  await expect(body).toHaveAttribute("data-song", "list");
  await expect(body).toHaveAttribute("data-view", "worship");

  // A prepared presentation of Biblia is the same.
  const prepared = await preparedPresentation("_E2E Na boku");
  await page.setViewportSize(ON_ITS_SIDE);
  await page.locator('[data-role="phone-tab"][data-view="bible"]').tap();
  await openPrepared(page, prepared);
  await role(page, "slide-delete").first().tap();
  await answer(page, false);
  await boxesInHistory(page).toBe(0);
  await page.setViewportSize(UPRIGHT);
  await expect(body).toHaveAttribute("data-prepared", "open");
  await expect(role(page, "slide-card").first()).toBeInViewport();
  await finish();
});

test("on an iPad turned upright with a dialog open, Back closes the dialog and not the section", async ({ browser }) => {
  const { page, finish } = await openPage(browser, "/ui/operator/timers", {
    ...PHONE_390,
    viewport: { width: 1024, height: 768 },
  });
  const body = page.locator("body");
  const dialog = role(page, "playlist-edit-modal");
  await expect(body).toHaveAttribute("data-shell", "desktop");
  await page.locator('[data-role="view-toggle"][data-view="worship"]:visible').first().tap();
  await setMode(page, "edit");
  await pencil(page).tap();
  await isOpen(dialog, true);
  await page.setViewportSize({ width: 768, height: 1024 });
  await expect(body).toHaveAttribute("data-shell", "phone");
  await boxesInHistory(page).toBe(1);
  await page.goBack();
  await isOpen(dialog, false);
  await expect(body).toHaveAttribute("data-view", "worship");
  await page.goBack();
  await expect(body).toHaveAttribute("data-view", "timers");
  await finish();
});

test("a song deleted in its own dialog on a phone on its side does not come back as an empty page", async ({ browser }) => {
  const library = (await send("GET", "/libraries")).find((one: { name: string }) => one.name === LIBRARY);
  const name = "_E2E Na zmazanie";
  const made = await send("POST", `/libraries/${library.id}/presentations`, { name, slides: [{ main: "Sloha" }] });
  const { page, sent, finish } = await openPage(browser, "/ui/operator", PHONE_390);
  const body = page.locator("body");
  await setMode(page, "edit");
  await page.locator('[data-role="library-item"]', { hasText: LIBRARY }).tap();
  const row = page.locator('[data-role="presentation-item"]', { hasText: name });
  await row.tap();
  await expect(body).toHaveAttribute("data-song", "open");
  await expect(slideCards(page)).toHaveCount(1);
  await page.setViewportSize(ON_ITS_SIDE);
  await page.locator(`[data-action="presentation-rename"][data-presentation-id="${made.presentation.id}"]`).tap();
  await isOpen(role(page, "presentation-edit-modal"), true);
  await role(page, "presentation-edit-delete").tap();
  await answer(page, true);
  await expect.poll(() => sent.some((one) => one.startsWith("DELETE /presentations/"))).toBe(true);
  await expect(row).toHaveCount(0);
  await page.setViewportSize(UPRIGHT);
  await expect(body).toHaveAttribute("data-shell", "phone");
  await expect(body).toHaveAttribute("data-song", "list");
  await expect(page.locator('[data-role="library-item"]', { hasText: LIBRARY })).toBeInViewport();
  await finish();
});

test("loaded again with a question over a prepared presentation, the page has no dead Back", async ({ browser }) => {
  const id = await preparedPresentation("_E2E Načítaná znova");
  const { page, finish } = await openPage(browser, "/ui/operator/timers", PHONE_390);
  const body = page.locator("body");
  await page.locator('[data-role="phone-tab"][data-view="bible"]').tap();
  await openPrepared(page, id);
  await expect(body).toHaveAttribute("data-prepared", "open");
  await setMode(page, "edit");
  await role(page, "slide-delete").first().tap();
  await isOpen(role(page, "question"), true);
  await boxesInHistory(page).toBe(1);
  await page.reload();
  await page.waitForSelector('body[data-wasm-ready="true"]', { state: "attached" });
  await expect(body).toHaveAttribute("data-prepared", "list");
  await boxesInHistory(page).toBe(0);
  await page.goBack();
  await expect(body).toHaveAttribute("data-view", "timers");
  await finish();
});

test("on a computer the browser's Back takes the dialog and the question away with their section", async ({ browser }) => {
  const { page, finish } = await openPage(browser, "/ui/operator/timers", { viewport: { width: 1366, height: 768 } });
  const body = page.locator("body");
  const toSongs = page.locator('[data-role="view-toggle"][data-view="worship"]:visible').first();
  await toSongs.click();
  await setMode(page, "edit");
  await pencil(page).click();
  const dialog = role(page, "playlist-edit-modal");
  await isOpen(dialog, true);
  await page.goBack();
  await expect(body).toHaveAttribute("data-view", "timers");
  await isOpen(dialog, false);

  await toSongs.click();
  await openSong(page);
  await slideCards(page).first().hover();
  await slideCards(page).first().locator('[data-action="delete"]').click();
  await isOpen(role(page, "question"), true);
  await page.goBack();
  await expect(body).toHaveAttribute("data-view", "timers");
  await isOpen(role(page, "question"), false);
  await finish();
});

test("on a phone a jump back to the lists shows the lists, not the song that was over them", async ({ browser }) => {
  const { page, finish } = await openPage(browser, "/ui/operator/timers", PHONE_390);
  const body = page.locator("body");
  const tab = (view: string) => page.locator(`[data-role="phone-tab"][data-view="${view}"]`);
  await tab("worship").tap();
  await openSong(page);
  await expect(body).toHaveAttribute("data-song", "open");
  await tab("ai").tap();
  await expect(body).toHaveAttribute("data-view", "ai");
  // As when an older entry is picked in the browser's own list.
  await page.evaluate(() => history.go(-2));
  await expect(body).toHaveAttribute("data-view", "worship");
  await expect(body).toHaveAttribute("data-song", "list");
  await page.goBack();
  await expect(body).toHaveAttribute("data-view", "timers");
  await finish();
});

test("on a phone a second section can be tapped at once after the first", async ({ browser }) => {
  const { page, finish } = await openPage(browser, "/ui/operator", PHONE_390);
  const body = page.locator("body");
  await openSong(page);
  await expect(body).toHaveAttribute("data-song", "open");
  await expect(role(page, "tap-shield")).toBeHidden();
  const tab = (view: string) => middle(page.locator(`[data-role="phone-tab"][data-view="${view}"]`));
  const [ai, timers] = [await tab("ai"), await tab("timers")];
  await page.touchscreen.tap(ai.x, ai.y);
  await expect(body).toHaveAttribute("data-view", "ai");
  await page.touchscreen.tap(timers.x, timers.y);
  await expect(body).toHaveAttribute("data-view", "timers");
  await finish();
});

test("a song made in a dialog lies over the lists, and Back returns to them", async ({ browser }) => {
  const { page, finish } = await openPage(browser, "/ui/operator", PHONE_390);
  const body = page.locator("body");
  await setMode(page, "edit");
  await page.locator('[data-role="library-item"]', { hasText: LIBRARY }).tap();
  await page.locator('[data-view-panel="worship"] [data-role="presentation-create"]').tap();
  await isOpen(role(page, "presentation-create-modal"), true);
  await role(page, "presentation-create-name").fill("_E2E Z dialógu");
  await role(page, "presentation-create-blank").tap();
  await expect(body).toHaveAttribute("data-song", "open");
  await page.goBack();
  await expect(body).toHaveAttribute("data-song", "list");
  await isOpen(role(page, "presentation-create-modal"), false);
  await finish();
});

test("on an iPad held upright a message stands above the keys and the tabs", async ({ browser }) => {
  const { page, finish } = await openPage(browser, "/ui/operator", {
    ...PHONE_390,
    viewport: { width: 768, height: 1024 },
  });
  await expect(page.locator("body")).toHaveAttribute("data-shell", "phone");
  await setMode(page, "edit");
  await pencil(page).tap();
  await role(page, "playlist-edit-save").tap();
  const toast = role(page, "toast");
  await expect(toast).toHaveAttribute("data-visible", "true");
  const message = await toast.boundingBox();
  const tabs = await page.locator(".phone-tabs").boundingBox();
  expect(message!.y + message!.height).toBeLessThanOrEqual(tabs!.y);
  await finish();
});

test("after a dialog the page's own keys work again", async ({ browser }) => {
  const { page, finish } = await openPage(browser, "/ui/operator/bible");
  await selectPassage(page, "jan 3 16");
  const field = page.locator('[data-bible-panel="live"] [data-role="console-field"]');
  const put = page.locator('[data-role="put-verses"]:visible').first();
  const dialog = role(page, "put-verses-dialog");
  for (const key of ["/", " "]) {
    await put.click();
    await isOpen(dialog, true);
    await page.keyboard.press("Escape");
    await isOpen(dialog, false);
    await page.waitForTimeout(100);
    await page.keyboard.press(key);
    await isOpen(dialog, false);
    await expect(field).toBeFocused();
  }

  // The same after a menu of the bar, on a section that takes no letters itself.
  await page.locator('[data-role="bar"] [data-view="timers"]').click();
  await expect(page.locator("body")).toHaveAttribute("data-view", "timers");
  const { toggle, panel } = headerMenu(page, "screens");
  await toggle.click();
  const [tab] = await Promise.all([
    page.context().waitForEvent("page"),
    panel.locator('[data-target="Tablet"]').click(),
  ]);
  await tab.close();
  await page.bringToFront();
  await page.waitForTimeout(100);
  await page.keyboard.press(" ");
  await expect(panel).toBeHidden();
  await expect(role(page, "global-search-query")).toBeFocused();

  // Opened from the keyboard, it gives the focus back to its key.
  await openPutFromKeyboard(page, put, dialog);
  await finish();
});

async function openPutFromKeyboard(page: Page, put: Locator, dialog: Locator): Promise<void> {
  await page.locator('[data-role="view-toggle"][data-view="bible"]:visible').first().click();
  await put.focus();
  await page.keyboard.press("Enter");
  await isOpen(dialog, true);
  await page.keyboard.press("Escape");
  await isOpen(dialog, false);
  await page.waitForTimeout(100);
  await expect(put).toBeFocused();
}

test("Enter that is held opens a dialog and does nothing more", async ({ browser }) => {
  const { page, sent, finish } = await openPage(browser, "/ui/operator");
  await setMode(page, "edit");
  const dialog = role(page, "playlist-edit-modal");
  await pencil(page).focus();
  for (let n = 0; n < 10; n += 1) {
    await page.keyboard.down("Enter");
    await page.waitForTimeout(40);
  }
  await page.keyboard.up("Enter");
  await isOpen(dialog, true);
  expect(sent).toEqual([]);

  // Pressed once more, it saves as before.
  await expect(role(page, "playlist-edit-name")).toBeFocused();
  await page.keyboard.press("Enter");
  await isOpen(dialog, false);
  expect(sent).toEqual([`PATCH /playlists/${playlist}`]);
  await finish();
});
