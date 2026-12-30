/**
 * Biblia, what must not happen in front of a congregation (#1142): a verse
 * nobody chose goes to the wall because the cards moved under the finger, a
 * double click sends two verses, an old list of verses decides what comes next,
 * a server that does not answer locks the keys, a corrected text is lost, or a
 * small phone hides what the key is about to send.
 */
import {
  test,
  expect,
  type Browser,
  type BrowserContextOptions,
  type Page,
  type Request,
} from "@playwright/test";
import { role, sermonsOf } from "./sermon-support";
import { attachConsoleErrorCollector, PHONE_360, useTestServer } from "./support";

test.describe.configure({ timeout: 180_000 });

const app = useTestServer();
const sermons = sermonsOf(app);

const DESKTOP = { viewport: { width: 1366, height: 768 } };

/** Neither of them answers anything. */
async function tell(path: string, method: string, body: unknown) {
  const answer = await fetch(`${app.baseURL}${path}`, {
    method,
    headers: { "content-type": "application/json" },
    body: JSON.stringify(body),
  });
  expect(answer.ok, `${method} ${path}: ${answer.status}`).toBe(true);
}

test.beforeEach(async () => {
  await tell("/bible/preferences", "PUT", { mainTranslation: "slk-seb", characterLimit: 320 });
  await tell("/bible/clear", "POST", {});
});

type Shown = { mainText: string; mainReference: string };

async function openBible(browser: Browser, profile: BrowserContextOptions) {
  const context = await browser.newContext({ ...profile, baseURL: app.baseURL });
  const page = await context.newPage();
  const errors: string[] = [];
  attachConsoleErrorCollector(page, errors);
  const shows: Shown[] = [];
  page.on("request", (request: Request) => {
    if (new URL(request.url()).pathname === "/bible/trigger-slide") shows.push(request.postDataJSON() as Shown);
  });
  await page.goto("/ui/operator/bible");
  await page.waitForSelector('body[data-wasm-ready="true"]', { state: "attached", timeout: 30_000 });
  await expect(role(page, "bible-console")).toHaveAttribute("data-books-translation", "slk-seb");
  return { context, page, errors, shows };
}

const slides = (page: Page) => page.locator('[data-view-panel="bible"] [data-role="slides"]');
const cards = (page: Page) => slides(page).locator('[data-role="slide-card"]');
const ready = (page: Page) => page.locator('[data-role="slide-card"][data-ready="true"]');
const showKey = (page: Page) => role(page, "console-show");
/** The card of one verse of the chapter. */
const verse = (page: Page, name: string) =>
  cards(page).filter({ has: page.locator('[data-role="slide-caption"]', { hasText: new RegExp(`^${name}$`) }) });
const references = (shows: Shown[]) => shows.map((shown) => shown.mainReference.replace(" (SEB)", ""));

/** Types a reference and waits for it and, on a computer, for its chapter. */
async function lookUp(page: Page, text: string, reference: string) {
  await role(page, "console-field").fill(text);
  await expect(role(page, "bible-console")).toHaveAttribute("data-preview-ready", "true");
  await expect(role(page, "bible-console")).toHaveAttribute("data-preview-reference", `${reference} (SEB)`);
}

/** No card comes or goes any more. */
const settled = (page: Page) => expect(slides(page)).not.toHaveAttribute("aria-busy", "true");

const mode = (page: Page, name: "live" | "edit") =>
  page.locator(`[data-role="mode-toggle"][data-mode="${name}"]`).click();

/** Holds back the whole chapter, not the passage asked for, until it is let go. */
async function holdTheChapter(page: Page): Promise<() => void> {
  let release: () => void = () => undefined;
  const held = new Promise<void>((resolve) => (release = resolve));
  await page.route("**/bible/resolve", async (route) => {
    if ((route.request().postDataJSON() as { verseByVerse?: boolean }).verseByVerse) await held;
    await route.continue();
  });
  return () => release();
}

test("a tap that lands as the chapter comes sends no other verse", async ({ browser }) => {
  const { context, page, errors, shows } = await openBible(browser, DESKTOP);
  const release = await holdTheChapter(page);
  await lookUp(page, "jn 3:16", "Ján 3:16");
  await expect(cards(page)).toHaveCount(1);
  // The finger is on its way to the one card there is; the other 35 come first.
  await page.evaluate(() => {
    const grid = document.querySelector('[data-view-panel="bible"] [data-role="slides"]')!;
    const face = grid.querySelector('[data-ready="true"] [data-role="slide-trigger-zone"]')!;
    const box = face.getBoundingClientRect();
    const [x, y] = [box.left + box.width / 2, box.top + box.height / 2];
    new MutationObserver((_, seen) => {
      if (grid.querySelectorAll('[data-role="slide-card"]').length < 10) return;
      seen.disconnect();
      setTimeout(() => {
        const under = document.elementFromPoint(x, y) as HTMLElement;
        const card = under.closest('[data-role="slide-card"]');
        document.body.dataset.hit = card?.querySelector('[data-role="slide-caption"]')?.textContent ?? "nothing";
        under.click();
      }, 60);
    }).observe(grid, { childList: true });
  });
  release();
  await expect(page.locator("body")).toHaveAttribute("data-hit", /.+/);
  await expect(page.locator("body"), "another verse lies there now").not.toHaveAttribute("data-hit", "Ján 3:16");
  await page.waitForTimeout(500);
  expect(references(shows)).toEqual([]);
  await expect(ready(page).locator('[data-role="slide-caption"]')).toHaveText("Ján 3:16");
  // Once they stand, a tap shows the verse it is on.
  await settled(page);
  await verse(page, "Ján 3:14").locator('[data-role="slide-trigger-zone"]').click();
  await expect.poll(() => references(shows)).toEqual(["Ján 3:14"]);
  expect(errors).toEqual([]);
  await context.close();
});

test("a double click sends one verse, the next click the next one", async ({ browser }) => {
  const { id } = await sermons.json<{ id: string }>("/bible/presentations", "POST", { name: "Dvojklik" });
  await sermons.json(`/bible/presentations/${id}/append`, "POST", {
    slides: ["Jedna", "Dva"].map((bibleMain, at) => ({
      bibleMain,
      bibleTranslation: "",
      bibleMainReference: `Test ${at + 1} (SEB)`,
    })),
  });
  const { context, page, errors, shows } = await openBible(browser, DESKTOP);
  await lookUp(page, "jn 3:16", "Ján 3:16");
  await settled(page);
  const key = (await showKey(page).boundingBox())!;
  const [x, y] = [key.x + key.width / 2, key.y + key.height / 2];
  await page.mouse.move(x, y);
  await page.mouse.down();
  await page.mouse.up();
  await page.waitForTimeout(180);
  await page.mouse.down({ clickCount: 2 });
  await page.mouse.up({ clickCount: 2 });
  await page.waitForTimeout(600);
  expect(references(shows)).toEqual(["Ján 3:16"]);
  await showKey(page).click();
  await expect.poll(() => references(shows)).toEqual(["Ján 3:16", "Ján 3:17"]);

  const sent: string[] = [];
  page.on("request", (request) => {
    if (request.url().endsWith("/trigger")) sent.push(request.url());
  });
  await page.locator('[data-role="bible-tab"][data-tab="prepared"]').click();
  await page.locator(`[data-role="presentation-card"][data-presentation-id="${id}"] [data-role="presentation-open"]`).click();
  await expect(cards(page)).toHaveCount(2);
  await cards(page).first().dblclick({ delay: 20 });
  await expect(cards(page).first()).toHaveAttribute("data-on-wall", "true");
  await page.waitForTimeout(400);
  expect(sent).toHaveLength(1);
  expect(errors).toEqual([]);
  await context.close();
});

test("after a tap on a verse the next one follows it, not a list written before", async ({ browser }) => {
  const { context, page, errors, shows } = await openBible(browser, DESKTOP);
  await lookUp(page, "zid 11:1.3.6", "Hebrejom 11:1");
  await settled(page);
  for (const next of ["Hebrejom 11:3", "Hebrejom 11:6", "Hebrejom 11:7"]) {
    await showKey(page).click();
    await expect(ready(page).locator('[data-role="slide-caption"]')).toHaveText(next);
  }
  await settled(page);
  await verse(page, "Hebrejom 11:3").locator('[data-role="slide-trigger-zone"]').click();
  await expect.poll(() => references(shows).slice(3)).toEqual(["Hebrejom 11:3"]);
  await expect(ready(page).locator('[data-role="slide-caption"]')).toHaveText("Hebrejom 11:4");
  expect(errors).toEqual([]);
  await context.close();
});

test("a server that does not answer gives the keys back, and says so until another verse is chosen", async ({
  browser,
}) => {
  const { context, page, errors, shows } = await openBible(browser, DESKTOP);
  let isDeaf = true;
  await page.route("**/bible/trigger-slide", (route) => (isDeaf ? undefined : route.continue()));
  await lookUp(page, "jn 3:16", "Ján 3:16");
  await settled(page);
  await showKey(page).click();
  await expect(showKey(page)).toHaveText("Zobrazujem…");
  const error = role(page, "console-show-error");
  await expect(error).toContainText("server neodpovedá", { timeout: 9_000 });
  await expect(showKey(page)).toHaveText("Zobraziť");
  await page.locator('[data-role="chapter-verse"][data-verse="18"]').click();
  await expect(error).toHaveCount(0);
  isDeaf = false;
  await showKey(page).click();
  await expect.poll(() => references(shows)).toEqual(["Ján 3:16", "Ján 3:18"]);
  await expect(verse(page, "Ján 3:18")).toHaveAttribute("data-on-wall", "true");
  expect(errors).toEqual([]);
  await context.close();
});

test("Úprava: whoever writes on in the slide just shown shows that one again", async ({ browser }) => {
  const { context, page, errors, shows } = await openBible(browser, DESKTOP);
  await lookUp(page, "jn 3:16", "Ján 3:16");
  await settled(page);
  await mode(page, "edit");
  const field = ready(page).locator('[data-role="slide-main-edit"]');
  await field.click();
  await field.press("Control+End");
  await page.keyboard.type(" Prvé");
  await showKey(page).click();
  await expect.poll(() => shows.length).toBe(1);
  expect(shows[0].mainText).toMatch(/ Prvé$/);
  await expect(role(page, "bible-console")).toHaveAttribute("data-preview-reference", "Ján 3:17 (SEB)");
  // The caret stayed where it was.
  await page.keyboard.type(" a druhé");
  await expect(role(page, "bible-console")).toHaveAttribute("data-preview-reference", "Ján 3:16 (SEB)");
  await showKey(page).click();
  await expect.poll(() => shows.length).toBe(2);
  expect(shows[1].mainText).toMatch(/ Prvé a druhé$/);
  expect(errors).toEqual([]);
  await context.close();
});

test("Úprava: a corrected text outlives the chapter that comes later, and ends when another chapter is shown", async ({
  browser,
}) => {
  const { context, page, errors, shows } = await openBible(browser, DESKTOP);
  const release = await holdTheChapter(page);
  await lookUp(page, "jn 3:16", "Ján 3:16");
  await mode(page, "edit");
  const field = ready(page).locator('[data-role="slide-main-edit"]');
  const loaded = await field.inputValue();
  await field.click();
  await field.press("Control+End");
  await page.keyboard.type(" Opra");
  release();
  await expect(cards(page).nth(20)).toBeAttached();
  await page.keyboard.type("vené");
  await expect(field).toHaveValue(`${loaded} Opravené`);
  await showKey(page).click();
  await expect.poll(() => shows.map((shown) => shown.mainText)).toEqual([`${loaded} Opravené`]);
  // A look into another chapter keeps it, a verse shown from there ends it.
  await lookUp(page, "zid 11 1", "Hebrejom 11:1");
  await lookUp(page, "jn 3:16", "Ján 3:16");
  await expect(field).toHaveValue(`${loaded} Opravené`);
  await lookUp(page, "zid 11 1", "Hebrejom 11:1");
  await showKey(page).click();
  await expect.poll(() => shows.length).toBe(2);
  await lookUp(page, "jn 3:16", "Ján 3:16");
  await expect(field).toHaveValue(loaded);
  expect(errors).toEqual([]);
  await context.close();
});

test("a sermon's slide on Verše is written in Pripravené, and goes alone into another presentation", async ({
  browser,
}) => {
  const { today } = await sermons.json<{ today: string }>("/bible/sermons");
  const id = await sermons.create("Kázeň na dnes", [1, 2, 3], today);
  const { slides: stored } = await sermons.read(id);
  const { context, page, errors } = await openBible(browser, DESKTOP);
  await role(page, "console-prepared-row").nth(1).click();
  await expect(role(page, "bible-console")).toHaveAttribute("data-preview-ready", "true");
  await expect(ready(page).locator(".slide-main")).toHaveText(stored[1].mainText);

  await role(page, "put-verses").click();
  await role(page, "put-verses-name").fill("Len jeden slajd");
  await role(page, "presentation-add").click();
  await expect(role(page, "put-verses-dialog")).toHaveAttribute("data-open", "false");
  const all = await sermons.json<{ id: string; name: string }[]>("/bible/presentations");
  const made = all.find((one) => one.name === "Len jeden slajd")!;
  const { slides: added } = await sermons.json<{ slides: { bibleMain: string }[] }>(`/bible/presentations/${made.id}`);
  expect(added.map((slide) => slide.bibleMain)).toEqual([stored[1].mainText]);

  // What would be written here would go nowhere, so there is nothing to write in.
  await mode(page, "edit");
  await expect(cards(page)).toHaveCount(3);
  await expect(cards(page).locator("textarea, input")).toHaveCount(0);
  await cards(page).first().click();
  await expect(cards(page).first()).toHaveAttribute("data-ready", "true");
  await role(page, "sermon-open-prepared").click();
  await expect(role(page, "bible-worktop-title")).toHaveText("Kázeň na dnes");
  await expect(cards(page).first().locator('[data-role="slide-main-edit"]')).toHaveValue(stored[0].mainText);
  expect(errors).toEqual([]);
  await context.close();
  await sermons.remove(id);
});

test("Pripravené never shows the slides of another presentation, and says that it reads or could not", async ({
  browser,
}) => {
  const { id } = await sermons.json<{ id: string }>("/bible/presentations", "POST", { name: "Prvá" });
  await sermons.json(`/bible/presentations/${id}/append`, "POST", {
    slides: [{ bibleMain: "Slajd prvej", bibleTranslation: "", bibleMainReference: "Test 1 (SEB)" }],
  });
  const { context, page, errors } = await openBible(browser, DESKTOP);
  const tab = (name: string) => page.locator(`[data-role="bible-tab"][data-tab="${name}"]`).click();
  await tab("prepared");
  await page.locator(`[data-role="presentation-card"][data-presentation-id="${id}"] [data-role="presentation-open"]`).click();
  await expect(cards(page)).toHaveCount(1);

  // Another one is opened from Verše, and its slides are long in coming.
  await tab("live");
  await lookUp(page, "zid 11 1", "Hebrejom 11:1");
  let release: () => void = () => undefined;
  let held = new Promise<void>((resolve) => (release = resolve));
  let isDown = false;
  await page.route(/\/bible\/presentations\/[0-9a-f-]+$/, async (route) => {
    if (route.request().url().endsWith(id)) return route.continue();
    await held;
    return isDown ? route.fulfill({ status: 503, body: "" }) : route.continue();
  });
  await role(page, "put-verses").click();
  await role(page, "put-verses-name").fill("Druhá");
  await role(page, "presentation-add").click();
  await expect(role(page, "put-verses-dialog")).toHaveAttribute("data-open", "false");
  await tab("prepared");
  await expect(role(page, "bible-worktop-title")).toHaveText("Druhá");
  await expect(slides(page)).toHaveText("Načítavam…");
  isDown = true;
  release();
  await expect(slides(page)).toContainText("Nepodarilo sa načítať");
  isDown = false;
  held = Promise.resolve();
  await page
    .locator('[data-role="presentation-card"]', { hasText: "Prvá" })
    .locator('[data-role="presentation-open"]')
    .click();
  await expect(cards(page).locator(".slide-main")).toHaveText(["Slajd prvej"]);
  await page
    .locator('[data-role="presentation-card"]', { hasText: "Druhá" })
    .locator('[data-role="presentation-open"]')
    .click();
  await expect(cards(page)).toHaveCount(1);
  await expect(cards(page).locator('[data-role="slide-caption"]')).toHaveText("Hebrejom 11:1");
  expect(errors.filter((line) => !line.includes("503"))).toEqual([]);
  await context.close();
});

test("the dialog for a prepared presentation takes the caret, and a click beside keeps the name", async ({
  browser,
}) => {
  const { context, page, errors } = await openBible(browser, DESKTOP);
  await lookUp(page, "zid 11 1", "Hebrejom 11:1");
  await role(page, "put-verses").click();
  const dialog = role(page, "put-verses-dialog");
  await expect(role(page, "put-verses-name")).toBeFocused();
  await page.keyboard.type("Nedeľa");
  // Whoever has typed a name is slower than the second click of a double click.
  await expect(role(page, "tap-shield")).toBeHidden();
  await page.mouse.click(8, 400);
  await expect(dialog).toHaveAttribute("data-open", "true");
  await expect(role(page, "put-verses-name")).toHaveValue("Nedeľa");
  await role(page, "put-verses-name").fill("");
  await page.mouse.click(8, 400);
  await expect(dialog).toHaveAttribute("data-open", "false");
  expect(errors).toEqual([]);
  await context.close();
});

for (const size of [
  { width: 360, height: 740 },
  { width: 667, height: 375 },
]) {
  test(`a phone of ${size.width}×${size.height}: what the key sends is named whole and seen above it`, async ({
    browser,
  }) => {
    const { context, page, errors } = await openBible(browser, { ...PHONE_360, viewport: size });
    await page
      .locator('[data-role="console-translation"][data-kind="secondary"][data-translation="eng-kjv"]')
      .tap();
    /** How far the last letters of the key stand beyond its edge. */
    const over = () =>
      showKey(page).evaluate((key) => {
        const texts = document.createTreeWalker(key, NodeFilter.SHOW_TEXT);
        let last: Node | null = null;
        while (texts.nextNode()) if (texts.currentNode.textContent?.trim()) last = texts.currentNode;
        const letters = document.createRange();
        letters.selectNodeContents(last!);
        const [text, edge] = [letters.getBoundingClientRect(), key.getBoundingClientRect()];
        return Math.round(Math.max(text.right - edge.right, edge.top - text.top, text.bottom - edge.bottom));
      });
    await lookUp(page, "1 tes 5 16-18", "1 Tesaloničanom 5:16-18");
    await expect(showKey(page)).toHaveText("Zobraziť 1 Tesaloničanom 5:16-18");
    expect(await over()).toBeLessThanOrEqual(0);

    await lookUp(page, "jn 3:16", "Ján 3:16");
    await role(page, "console-field").blur();
    await showKey(page).tap();
    await expect(showKey(page)).toHaveText("Zobraziť Ján 3:17");
    await expect(role(page, "console-preview")).toHaveAttribute("data-ready", "true");
    await expect
      .poll(async () => {
        const card = (await ready(page).boundingBox())!;
        const key = (await role(page, "console-bar").boundingBox())!;
        const bar = (await page.locator('[data-role="bar"]').boundingBox())!;
        return { isAboveTheKeys: card.y + card.height <= key.y, isUnderTheBar: card.y >= bar.y + bar.height };
      })
      .toEqual({ isAboveTheKeys: true, isUnderTheBar: true });
    expect(errors).toEqual([]);
    await context.close();
  });
}
