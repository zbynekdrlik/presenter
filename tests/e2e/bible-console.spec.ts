/**
 * #850 B2a — the verse console (spec §7, §10). The owner's 2026-10-12 input
 * `zid 11 1` resolves to Hebrejom 11:1 in the browser, its slides load while
 * typing, and the passage reaches the wall. One server for the file; every
 * test starts from main = slk-seb and an empty wall.
 */
import {
  test,
  expect,
  type Browser,
  type BrowserContext,
  type BrowserContextOptions,
  type Page,
  type Request,
} from "@playwright/test";
import { goDeaf, reconnect, routeLive } from "./live-line";
import {
  assertMinFontSize,
  assertMinTapTarget,
  assertNoHorizontalOverflow,
  attachConsoleErrorCollector,
  PHONE_360,
  PHONE_390,
  PHONE_LANDSCAPE,
  useTestServer,
} from "./support";

test.describe.configure({ timeout: 180_000 });

const app = useTestServer();

test.beforeEach(async ({ request }) => {
  const prefs = await request.put(new URL("/bible/preferences", app.baseURL).toString(), {
    data: { mainTranslation: "slk-seb", characterLimit: 320 },
  });
  expect(prefs.ok()).toBeTruthy();
  const clear = await request.post(new URL("/bible/clear", app.baseURL).toString(), { data: {} });
  expect(clear.ok()).toBeTruthy();
});

type Opened = { context: BrowserContext; page: Page; errors: string[] };

async function openConsole(browser: Browser, profile: BrowserContextOptions): Promise<Opened> {
  const context = await browser.newContext({ ...profile, baseURL: app.baseURL });
  const page = await context.newPage();
  const errors: string[] = [];
  attachConsoleErrorCollector(page, errors);
  await page.goto("/ui/operator/bible");
  await page.waitForSelector('body[data-wasm-ready="true"]', { timeout: 30_000 });
  await expect(page.locator('[data-role="bible-console"]')).toHaveAttribute(
    "data-books-translation",
    "slk-seb",
  );
  await expect(page.locator('[data-role="console-field"]')).toBeVisible();
  return { context, page, errors };
}

const consoleRoot = (page: Page) => page.locator('[data-role="bible-console"]');

/** Type into the console and wait until its slides are loaded for exactly this input. */
async function lookUp(page: Page, text: string, reference: string): Promise<void> {
  await page.locator('[data-role="console-field"]').fill(text);
  await expect(consoleRoot(page)).toHaveAttribute("data-preview-ready", "true");
  await expect(consoleRoot(page)).toHaveAttribute("data-preview-reference", reference);
}

/** The slide that goes to the wall next. */
const readyCard = (page: Page) => page.locator('[data-role="slide-card"][data-ready="true"]');
const showButton = (page: Page) => page.locator('[data-role="console-show"]');
/** What is on the wall: on a phone the strip in the bar, on a computer under the lists. */
const onAir = (page: Page) => page.locator('[data-role="console-on-air"]');
const clearKey = (page: Page) => page.locator('[data-role="clear-slide"]');

const expectNoVerseOnWall = (page: Page) =>
  expect(onAir(page)).toHaveAttribute("data-active", "false");

function collectPosts(page: Page, path: string): unknown[] {
  const bodies: unknown[] = [];
  page.on("request", (req: Request) => {
    if (req.method() === "POST" && new URL(req.url()).pathname === path) {
      bodies.push(req.postDataJSON());
    }
  });
  return bodies;
}

test("phone: 'zid 11 1' → one tap on Zobraziť puts Hebrejom 11:1 on the wall and the stage (S6)", async ({
  browser,
  request,
}) => {
  const { context, page, errors } = await openConsole(browser, PHONE_390);
  try {
    const shows = collectPosts(page, "/bible/trigger-slide");
    await lookUp(page, "zid 11 1", "Hebrejom 11:1 (SEB)");
    const row = page.locator('[data-role="console-row"]');
    await expect(row).toHaveCount(1);
    await expect(row).toHaveAttribute("data-kind", "passage");
    await expect(row).toHaveAttribute("data-book-code", "HEB");
    await expect(row).toHaveAttribute("data-chapter", "11");
    await expect(row).toHaveAttribute("data-verse-start", "1");
    await expect(row).toHaveAttribute("data-verse-end", "1");
    await expect(row).toContainText("Hebrejom 11:1");
    await expect(row).toContainText("SEB");
    const preview = page.locator('[data-role="console-preview"]');
    await expect(preview).toHaveAttribute("data-ready", "true");
    await expect(preview).toHaveAttribute("data-reference", "Hebrejom 11:1 (SEB)");
    // On a phone the ready slide stands under the choice, with no chapter beside.
    const cards = page.locator('[data-role="slide-card"]');
    await expect(cards).toHaveCount(1);
    await expect(preview.locator('[data-role="slide-card"] .slide-main')).toContainText("Viera");
    await expectNoVerseOnWall(page);

    await page.locator('[data-role="console-show"]').tap(); // the one tap (1 field + 1 tap)
    await expect.poll(() => shows.length).toBe(1);
    expect(shows[0]).toMatchObject({ mainReference: "Hebrejom 11:1 (SEB)", bookCode: "HEB" });
    await expect(onAir(page)).toHaveAttribute("data-active", "true");
    await expect(page.locator('[data-role="console-on-air-reference"]')).toHaveText("Hebrejom 11:1");
    await expect(page.locator('[data-role="console-on-air-codes"]')).toContainText("SEB");
    const active = await (await request.get(new URL("/bible/active-slide", app.baseURL).toString())).json();
    expect(active.mainReference).toBe("Hebrejom 11:1 (SEB)");

    // Every output reads the same slide: the stage on its Bible layout shows it.
    await request.post(new URL("/stage/layout", app.baseURL).toString(), { data: { code: "bible" } });
    const stage = await context.newPage();
    try {
      await stage.goto("/stage");
      await stage.waitForSelector('body[data-wasm-ready="true"]', { timeout: 30_000 });
      await expect(stage.locator(".stage__bible-reference")).toHaveText("Hebrejom 11:1 (SEB)");
      await expect(stage.locator(".stage__bible-text")).toContainText("Viera");
    } finally {
      await request.post(new URL("/stage/layout", app.baseURL).toString(), {
        data: { code: "worship-snv" },
      });
      await stage.close();
    }
    expect(shows).toHaveLength(1);
    expect(errors).toEqual([]);
  } finally {
    await context.close();
  }
});

test("switching the main translation re-resolves at once: Hebrejom in SEB, Židom in ROH", async ({
  browser,
}) => {
  const { context, page, errors } = await openConsole(browser, PHONE_390);
  try {
    await lookUp(page, "zid 11 1", "Hebrejom 11:1 (SEB)");
    // #850 B2a-4: on a phone the translation bar replaced the selects.
    await page
      .locator('[data-role="console-translation"][data-kind="main"][data-translation="slk-roh"]')
      .tap();
    await expect(page.locator('[data-role="bible-console"]')).toHaveAttribute(
      "data-books-translation",
      "slk-roh",
    );
    await expect(page.locator('[data-role="console-row"]')).toContainText("Židom 11:1");
    await expect(page.locator('[data-role="console-row"]')).toContainText("ROH");
    await expect(consoleRoot(page)).toHaveAttribute("data-preview-reference", "Židom 11:1 (ROH)");
    await expect(consoleRoot(page)).toHaveAttribute("data-preview-ready", "true");
    expect(errors).toEqual([]);
  } finally {
    await context.close();
  }
});

test("a reference that does not exist, numbers without a book and a book alone each say what to do", async ({
  browser,
}) => {
  const { context, page, errors } = await openConsole(browser, PHONE_360);
  try {
    const field = page.locator('[data-role="console-field"]');
    const hint = page.locator('[data-role="console-hint"]');
    await field.fill("zid 14");
    await expect(hint).toHaveText("Kniha má len 13 kapitol");
    await expect(page.locator('[data-role="console-row"]')).toHaveCount(0);
    await expect(consoleRoot(page)).toHaveAttribute("data-preview-state", "empty");

    await field.fill("11:1");
    await expect(hint).toHaveText("Napíš aj knihu");
    await expect(page.locator('[data-role="console-row"]')).toHaveCount(0);

    await field.fill("jan");
    const bookOnly = page.locator('[data-role="console-row"][data-kind="book_only"]');
    await expect(bookOnly).toContainText("Ján");
    await bookOnly.tap();
    await expect(field).toHaveValue("Ján ");
    await expect(field).toBeFocused();
    expect(errors).toEqual([]);
  } finally {
    await context.close();
  }
});

test("a verse list is one row per verse and a tap on a row loads that verse", async ({ browser }) => {
  const { context, page, errors } = await openConsole(browser, PHONE_390);
  try {
    await lookUp(page, "mt 5:3.5.7", "Matúš 5:3 (SEB)");
    const rows = page.locator('[data-role="console-row"]');
    await expect(rows).toHaveCount(3);
    await expect(rows.nth(0)).toHaveAttribute("data-default", "true");
    await rows.nth(1).tap();
    await expect(rows.nth(1)).toHaveAttribute("aria-pressed", "true");
    await expect(consoleRoot(page)).toHaveAttribute("data-preview-reference", "Matúš 5:5 (SEB)");
    await expect(consoleRoot(page)).toHaveAttribute("data-preview-ready", "true");
    expect(errors).toEqual([]);
  } finally {
    await context.close();
  }
});

test("a slow answer for an older input never replaces the newer one", async ({ browser }) => {
  const { context, page, errors } = await openConsole(browser, PHONE_390);
  try {
    let releaseFirst: () => void = () => {};
    const firstHeld = new Promise<void>((resolve) => {
      releaseFirst = resolve;
    });
    let held = 0;
    await page.route("**/bible/resolve", async (route) => {
      const body = route.request().postDataJSON() as { bookCode?: string };
      if (body.bookCode === "HEB" && held === 0) {
        held += 1;
        await firstHeld;
      }
      await route.continue();
    });
    const field = page.locator('[data-role="console-field"]');
    await field.fill("zid 11 1");
    await expect.poll(() => held).toBe(1);
    await field.fill("rim 8 28");
    await expect(consoleRoot(page)).toHaveAttribute("data-preview-reference", "Rimanom 8:28 (SEB)");
    const late = page.waitForResponse(
      (res) => new URL(res.url()).pathname === "/bible/resolve" &&
        (res.request().postDataJSON() as { bookCode?: string }).bookCode === "HEB",
    );
    releaseFirst();
    await (await late).finished();
    await expect(consoleRoot(page)).toHaveAttribute("data-preview-reference", "Rimanom 8:28 (SEB)");
    await expect(consoleRoot(page)).toHaveAttribute("data-preview-ready", "true");
    expect(errors).toEqual([]);
  } finally {
    await context.close();
  }
});

test("a failed load says so inline and Enter tries again", async ({ browser }) => {
  const { context, page, errors } = await openConsole(browser, PHONE_390);
  try {
    // A malformed 200, never a mocked 5xx: Chrome logs every non-2xx (ui skill #598).
    await page.route("**/bible/resolve", (route) =>
      route.fulfill({ status: 200, contentType: "application/json", body: "not-json" }),
    );
    const field = page.locator('[data-role="console-field"]');
    await field.fill("zid 11 1");
    await expect(consoleRoot(page)).toHaveAttribute("data-preview-state", "error");
    await expect(page.locator('[data-role="console-preview-error"]')).toContainText(
      "Náhľad sa nenačítal",
    );
    await expect(page.locator('[data-role="toast"]')).toContainText("Náhľad sa nenačítal");
    await page.unroute("**/bible/resolve");
    await field.press("Enter");
    await expect(consoleRoot(page)).toHaveAttribute("data-preview-ready", "true");
    await expect(consoleRoot(page)).toHaveAttribute("data-preview-reference", "Hebrejom 11:1 (SEB)");
    expect(errors).toEqual([]);
  } finally {
    await context.close();
  }
});

test("phone fit: the field is 16 px with autocorrect off, controls are 44 px, nothing scrolls sideways", async ({
  browser,
}) => {
  const { context, page, errors } = await openConsole(browser, PHONE_360);
  try {
    const field = page.locator('[data-role="console-field"]');
    await expect(field).toHaveAttribute("enterkeyhint", "go");
    await expect(field).toHaveAttribute("autocorrect", "off");
    await expect(field).toHaveAttribute("autocapitalize", "off");
    await expect(field).toHaveAttribute("spellcheck", "false");
    await lookUp(page, "zid 11 1", "Hebrejom 11:1 (SEB)");
    await assertMinFontSize(field, 16);
    await assertMinTapTarget(page.locator('[data-role="console-row"]'), 44);
    await assertMinTapTarget(page.locator('[data-role="console-clear-field"]'), 44);
    await assertNoHorizontalOverflow(page);
    // Enter ("Go") closes the keyboard: the field loses focus.
    await field.focus();
    await field.press("Enter");
    await expect(field).not.toBeFocused();
    expect(errors).toEqual([]);
  } finally {
    await context.close();
  }
});

for (const viewport of [
  { width: 1280, height: 720 },
  { width: 1920, height: 1080 },
]) {
  test(`desktop ${viewport.width}×${viewport.height}: what is written and chosen stands at the left, its chapter at the right, and it goes to the wall`, async ({
    browser,
  }) => {
    const { context, page, errors } = await openConsole(browser, { viewport });
    try {
      await expect(page.locator("body")).toHaveAttribute("data-shell", "desktop");
      // #850 B2c: no old inputs, no selects.
      for (const role of [
        "book-filter",
        "book-list",
        "chapter-input",
        "verse-start",
        "verse-end",
        "load-button",
        "main-translation",
        "secondary-translation",
      ]) {
        await expect(page.locator(`[data-role="${role}"]`), role).toHaveCount(0);
      }
      // The desktop header keeps its SONG search on Biblia (mockup v3, #875);
      // verses are searched only in the console.
      await expect(page.locator('[data-role="global-search-query"]')).toHaveCount(1);
      // The field has the focus on arrival (spec section 7.1 item 2).
      const field = page.locator('[data-role="console-field"]');
      await expect(field).toBeFocused();

      // The approved picture (#1142): the tabs, the field, the four choices,
      // the two rows of translations and ‹ Zobraziť › under each other.
      const box = async (selector: string) => {
        const found = await page.locator(selector).first().boundingBox();
        if (!found) throw new Error(`${selector} has no box`);
        return found;
      };
      const tabs = await box('[data-role="bible-tab"][data-tab="live"]');
      const fieldBox = await box('[data-role="console-field"]');
      const pick = await box('[data-role="console-pick-book"]');
      const mainRow = await box('[data-role="console-translation"][data-kind="main"]');
      const secondRow = await box('[data-role="console-translation"][data-kind="secondary"]');
      const show = await box('[data-role="console-show"]');
      const prev = await box('[data-role="console-prev"]');
      const next = await box('[data-role="console-next"]');
      expect(Math.round(tabs.height)).toBe(30);
      expect(Math.round(mainRow.height)).toBe(30);
      expect(Math.round(secondRow.height)).toBe(30);
      expect(fieldBox.height).toBeGreaterThanOrEqual(42);
      expect(show.height).toBeGreaterThanOrEqual(42);
      expect(prev.width).toBeGreaterThanOrEqual(44);
      expect(next.width).toBeGreaterThanOrEqual(44);
      expect(show.width).toBeGreaterThan(prev.width + next.width);
      expect(tabs.y).toBeLessThan(fieldBox.y);
      expect(fieldBox.y).toBeLessThan(pick.y);
      expect(pick.y).toBeLessThan(mainRow.y);
      expect(mainRow.y).toBeLessThan(secondRow.y);
      expect(secondRow.y).toBeLessThan(show.y);
      expect(prev.x).toBeLessThan(show.x);
      expect(show.x).toBeLessThan(next.x);
      await expect(field).toHaveCSS("font-size", "17px");
      await expect(page.locator('[data-role="console-translations"] [data-row] > b')).toHaveText([
        "Preklad",
        "Pod ním",
      ]);
      // "Žiadny" leads the second row; the chosen translation is filled.
      await expect(
        page.locator('[data-role="console-translation"][data-kind="secondary"]').first(),
      ).toHaveText("Žiadny");
      await expect(
        page.locator('[data-role="console-translation"][data-kind="main"][data-translation="slk-seb"]'),
      ).toHaveCSS("background-color", "rgb(26, 49, 79)");

      // Nothing is ready: nothing to add to a prepared presentation.
      const slides = page.locator('[data-view-panel="bible"] [data-role="slides"]');
      await expect(slides).toHaveText("Napíš odkaz alebo vyber knihu a kapitolu.");
      await expect(page.locator('[data-role="put-verses"]')).toBeHidden();

      // Look the verse up and send it: its card is there, the wall gets it.
      const shows = collectPosts(page, "/bible/trigger-slide");
      await lookUp(page, "zid 11 1", "Hebrejom 11:1 (SEB)");
      await expect(page.locator('[data-role="put-verses"]')).toBeEnabled();
      await expect(readyCard(page)).toContainText("Hebrejom 11:1");
      await showButton(page).click();
      await expect.poll(() => shows.length).toBe(1);
      expect(shows[0]).toMatchObject({ mainReference: "Hebrejom 11:1 (SEB)", source: "console" });
      await expect(onAir(page)).toContainText("Hebrejom 11:1");
      await expect
        .poll(async () => {
          const res = await page.request.get(new URL("/bible/active-slide", app.baseURL).toString());
          const body = (await res.json()) as { mainReference?: string } | null;
          return body?.mainReference ?? null;
        })
        .toBe("Hebrejom 11:1 (SEB)");
      expect(errors).toEqual([]);
    } finally {
      await context.close();
    }
  });
}

test("desktop: on Biblia ←/→ step the preview and never the song; Space and / reach the field; Piesne keeps its arrows (#850 B2d)", async ({
  browser,
}) => {
  const { context, page, errors } = await openConsole(browser, { viewport: { width: 1280, height: 720 } });
  try {
    const stagePosts = collectPosts(page, "/stage/state");
    const shows = collectPosts(page, "/bible/trigger-slide");
    const blur = () => page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());

    // A song slide on the wall first, from Piesne.
    await page.locator('[data-role="bar"] [data-role="view-toggle"][data-view="worship"]').click();
    const worship = page.locator('[data-view-panel="worship"]');
    await worship.locator('[data-role="library-item"]').first().click();
    await worship.locator('[data-role="presentation-item"]').first().click();
    const songSlides = worship.locator("[data-slide-id]");
    await expect(songSlides.nth(1)).toBeVisible();
    await songSlides.first().click();
    await expect(songSlides.first()).toHaveClass(/is-active/);
    await expect.poll(() => stagePosts.length).toBe(1);

    // Biblia: a verse in the preview, focus out of the field.
    await page.locator('[data-role="bar"] [data-role="view-toggle"][data-view="bible"]').click();
    const field = page.locator('[data-role="console-field"]');
    await expect(field).toBeFocused();
    await lookUp(page, "zid 11 1", "Hebrejom 11:1 (SEB)");
    await blur();
    await page.keyboard.press("ArrowRight");
    await expect(consoleRoot(page)).toHaveAttribute("data-preview-reference", "Hebrejom 11:2 (SEB)");
    await expect(consoleRoot(page)).toHaveAttribute("data-preview-ready", "true");
    await page.keyboard.press("ArrowLeft");
    await expect(consoleRoot(page)).toHaveAttribute("data-preview-reference", "Hebrejom 11:1 (SEB)");
    await expect(consoleRoot(page)).toHaveAttribute("data-preview-ready", "true");
    // Nothing went to the wall: no song slide, no verse.
    expect(stagePosts.length).toBe(1);
    expect(shows.length).toBe(0);
    await expect(songSlides.first()).toHaveClass(/is-active/);

    // Space and / bring the focus back to the field and type nothing.
    await blur();
    await page.keyboard.press("Space");
    await expect(field).toBeFocused();
    await expect(field).toHaveValue("zid 11 1");
    await blur();
    await page.keyboard.press("/");
    await expect(field).toBeFocused();
    await expect(field).toHaveValue("zid 11 1");

    // Piesne: the arrows still move the song.
    await page.locator('[data-role="bar"] [data-role="view-toggle"][data-view="worship"]').click();
    await blur();
    await page.keyboard.press("ArrowRight");
    await expect(songSlides.nth(1)).toHaveClass(/is-active/);
    await expect.poll(() => stagePosts.length).toBe(2);
    expect(shows.length).toBe(0);
    expect(errors).toEqual([]);
  } finally {
    await context.close();
  }
});

test("desktop: the grid never keeps an older verse a card tap could send", async ({ browser }) => {
  const { context, page, errors } = await openConsole(browser, { viewport: { width: 1280, height: 800 } });
  try {
    const cards = page.locator('[data-role="slide-card"]');
    await lookUp(page, "zid 11 1", "Hebrejom 11:1 (SEB)");
    await expect(cards.first()).toContainText("Hebrejom 11:1");

    // A reference that does not exist: nothing of Hebrews stays on offer.
    const field = page.locator('[data-role="console-field"]');
    await field.fill("zid 14");
    await expect(cards).toHaveCount(0);

    // While the next passage loads, the grid is empty.
    let release: () => void = () => {};
    const held = new Promise<void>((resolve) => {
      release = resolve;
    });
    await page.route("**/bible/resolve", async (route) => {
      await held;
      await route.continue();
    });
    await field.fill("rim 8 28");
    await expect(consoleRoot(page)).toHaveAttribute("data-preview-state", "loading");
    await expect(cards).toHaveCount(0);
    release();
    await expect(readyCard(page)).toContainText("Rimanom 8:28");
    // Its chapter follows, and nothing of Hebrews with it.
    await expect(cards.first()).toContainText("Rimanom 8:1");
    await expect(cards.filter({ hasText: "Hebrejom" })).toHaveCount(0);
    expect(errors).toEqual([]);
  } finally {
    await context.close();
  }
});

test("a long passage shows part by part, and the key says which verses go next", async ({ browser }) => {
  const { context, page, errors } = await openConsole(browser, PHONE_390);
  try {
    const shows = collectPosts(page, "/bible/trigger-slide");
    await page.locator('[data-role="console-field"]').fill("jan 3 16-21");
    const preview = page.locator('[data-role="console-preview"]');
    await expect(preview).toHaveAttribute("data-ready", "true");
    const count = Number(await preview.getAttribute("data-slide-count"));
    expect(count).toBeGreaterThan(1);
    const verses = () => readyCard(page).locator('[data-role="slide-caption"]').textContent();
    const position = readyCard(page).locator('[data-role="slide-position"]');
    await expect(position).toHaveText(`1 z ${count}`);
    const firstVerses = await verses();
    expect(firstVerses).toMatch(/^Ján 3:16/);
    await expect(showButton(page)).toHaveText(`Zobraziť ${firstVerses}`);
    await showButton(page).tap();
    // #850 B2b: after a show the primary button offers the next part.
    await expect(preview).toHaveAttribute("data-slide-index", "2");
    await expect(position).toHaveText(`2 z ${count}`);
    const nextVerses = await verses();
    expect(nextVerses).not.toBe(firstVerses);
    await expect(showButton(page)).toHaveText(`Zobraziť ${nextVerses}`);
    await showButton(page).tap();
    await expect.poll(() => shows.length).toBe(2);
    // Every part carries the passage's reference; the text is what moves on.
    const [first, second] = shows as Array<{ mainReference: string; mainText: string }>;
    expect(first.mainText).not.toBe(second.mainText);
    expect(first.mainReference).toMatch(/^Ján 3:16/);
    expect(errors).toEqual([]);
  } finally {
    await context.close();
  }
});

test("the key beside what is on the wall clears it", async ({ browser, request }) => {
  const { context, page, errors } = await openConsole(browser, PHONE_390);
  try {
    const clears = collectPosts(page, "/bible/clear");
    await lookUp(page, "zid 11 1", "Hebrejom 11:1 (SEB)");
    await showButton(page).tap();
    await expect(onAir(page)).toHaveAttribute("data-active", "true");
    await assertMinTapTarget(clearKey(page), 44);
    await clearKey(page).tap();
    await expect.poll(() => clears.length).toBe(1);
    await expectNoVerseOnWall(page);
    const active = await (await request.get(new URL("/bible/active-slide", app.baseURL).toString())).json();
    expect(active).toBeNull();
    expect(errors).toEqual([]);
  } finally {
    await context.close();
  }
});

test("a verse over a song: Len verš takes the verse away, the song stays on the stage", async ({
  browser,
  request,
}) => {
  const { context, page, errors } = await openConsole(browser, { viewport: { width: 1280, height: 800 } });
  try {
    const verseOnly = page.locator('[data-role="console-clear-live"]');
    await lookUp(page, "zid 11 1", "Hebrejom 11:1 (SEB)");
    await showButton(page).click();
    await expect(onAir(page)).toHaveAttribute("data-active", "true");
    await expect(verseOnly).toHaveCount(0);

    await page.locator('[data-role="bar"] [data-role="view-toggle"][data-view="worship"]').click();
    const worship = page.locator('[data-view-panel="worship"]');
    await worship.locator('[data-role="library-item"]').first().click();
    await worship.locator('[data-role="presentation-item"]').first().click();
    await worship.locator("[data-slide-id]").first().click();
    await page.locator('[data-role="bar"] [data-role="view-toggle"][data-view="bible"]').click();

    const cleared = collectPosts(page, "/stage/clear");
    await verseOnly.click();
    await expectNoVerseOnWall(page);
    await expect(page.locator('[data-role="tally"]')).toHaveAttribute("data-live", "true");
    expect(cleared).toHaveLength(0);
    const stage = await (await request.get(new URL("/stage/snapshot", app.baseURL).toString())).json();
    expect(stage.current).toBeTruthy();
    expect((await request.post(new URL("/stage/clear", app.baseURL).toString(), { data: {} })).ok()).toBeTruthy();
    expect(errors).toEqual([]);
  } finally {
    await context.close();
  }
});

test("a phone: the two keys beside what is on are equally high, with room between them", async ({
  browser,
  request,
}) => {
  const post = async (path: string, data: unknown) => {
    const url = new URL(path, app.baseURL).toString();
    expect((await request.post(url, { data })).ok()).toBeTruthy();
  };
  const libraries = await (await request.get(new URL("/libraries", app.baseURL).toString())).json();
  type Song = { id: string; slides: { id: string }[] };
  const songs: Song[] = libraries.flatMap((library: { presentations: Song[] }) => library.presentations);
  const song = songs.find((one) => one.slides.length > 0)!;
  await post("/stage/state", { presentationId: song.id, currentSlideId: song.slides[0].id });

  for (const profile of [PHONE_390, PHONE_360]) {
    const { context, page, errors } = await openConsole(browser, profile);
    try {
      await lookUp(page, "zid 11 1", "Hebrejom 11:1 (SEB)");
      await showButton(page).tap();
      const verseOnly = page.locator('[data-role="console-clear-live"]');
      await expect(verseOnly).toBeVisible();
      const one = (await verseOnly.boundingBox())!;
      const all = (await clearKey(page).boundingBox())!;
      expect([one.y, one.height]).toEqual([all.y, all.height]);
      expect(all.x - (one.x + one.width)).toBeGreaterThanOrEqual(8);
      expect(errors).toEqual([]);
    } finally {
      await context.close();
    }
  }
  await post("/stage/clear", {});
});

test("a second tap while the show is on its way sends nothing more", async ({ browser }) => {
  const { context, page, errors } = await openConsole(browser, PHONE_390);
  try {
    const shows = collectPosts(page, "/bible/trigger-slide");
    let release: () => void = () => {};
    const held = new Promise<void>((resolve) => {
      release = resolve;
    });
    await page.route("**/bible/trigger-slide", async (route) => {
      await held;
      await route.continue();
    });
    await lookUp(page, "zid 11 1", "Hebrejom 11:1 (SEB)");
    await showButton(page).tap();
    // Busy, not `disabled`: a disabled button would lose the keyboard focus.
    await expect(showButton(page)).toHaveAttribute("aria-disabled", "true");
    await expect(showButton(page)).toHaveText("Zobrazujem…");
    await showButton(page).tap({ force: true });
    const answered = page.waitForResponse((res) => new URL(res.url()).pathname === "/bible/trigger-slide");
    release();
    await (await answered).finished();
    await expect(page.locator('[data-role="console-on-air-reference"]')).toHaveText("Hebrejom 11:1");
    expect(shows).toHaveLength(1);
    expect(errors).toEqual([]);
  } finally {
    await context.close();
  }
});

test("alternatives and fixes: 'jan 3 16' offers 1 Ján, 'zid 14' offers Hebrejom 13", async ({ browser }) => {
  const { context, page, errors } = await openConsole(browser, PHONE_390);
  try {
    await lookUp(page, "jan 3 16", "Ján 3:16 (SEB)");
    const chip = page.locator('[data-role="console-alt-chip"][data-kind="alternative"]');
    await expect(chip).toHaveText("1 Ján");
    await assertMinTapTarget(chip, 44);
    await chip.tap();
    await expect(page.locator('[data-role="console-preview"]')).toHaveAttribute(
      "data-reference",
      "1 Ján 3:16 (SEB)",
    );
    await expect(chip).toHaveAttribute("aria-pressed", "true");
    // The chosen one is filled, as everything chosen is.
    await expect(chip).toHaveCSS("background-color", "rgb(26, 49, 79)");

    const field = page.locator('[data-role="console-field"]');
    await field.fill("zid 14");
    await expect(page.locator('[data-role="console-hint"]')).toHaveText("Kniha má len 13 kapitol");
    await page.locator('[data-role="console-alt-chip"][data-kind="fix"]').tap();
    await expect(field).toHaveValue("Hebrejom 13");
    await expect(page.locator('[data-role="console-preview"]')).toHaveAttribute("data-ready", "true");
    await expect(page.locator('[data-role="console-preview"]')).toHaveAttribute(
      "data-reference",
      /^Hebrejom 13:/,
    );
    expect(errors).toEqual([]);
  } finally {
    await context.close();
  }
});

test("two devices: a show or a clear from elsewhere reaches this phone's on-air strip", async ({
  browser,
  request,
}) => {
  const { context, page, errors } = await openConsole(browser, PHONE_390);
  try {
    await request.post(new URL("/bible/trigger-slide", app.baseURL).toString(), {
      data: { mainText: "Lebo Boh tak miloval svet", mainReference: "Ján 3:16 (SEB)" },
    });
    await expect(page.locator('[data-role="console-on-air-reference"]')).toHaveText("Ján 3:16");
    await request.post(new URL("/bible/clear", app.baseURL).toString(), { data: {} });
    await expectNoVerseOnWall(page);
    expect(errors).toEqual([]);
  } finally {
    await context.close();
  }
});

test("a phone whose socket died without a word has the verse a moment later", async ({
  browser,
  request,
}) => {
  const context = await browser.newContext({ ...PHONE_390, baseURL: app.baseURL });
  const page = await context.newPage();
  const errors: string[] = [];
  attachConsoleErrorCollector(page, errors);
  try {
    const line = await routeLive(page, "operator");
    await page.goto("/ui/operator/bible");
    await page.waitForSelector('body[data-wasm-ready="true"]', { timeout: 30_000 });
    await expectNoVerseOnWall(page);

    await goDeaf(line); // the suspended socket hears nothing
    await request.post(new URL("/bible/trigger-slide", app.baseURL).toString(), {
      data: { mainText: "Viera je podstatou", mainReference: "Hebrejom 11:1 (SEB)" },
    });
    await expectNoVerseOnWall(page);
    // Nobody touches the phone: a socket that says nothing is replaced.
    await expect(page.locator('[data-role="console-on-air-reference"]')).toHaveText("Hebrejom 11:1", {
      timeout: 15_000,
    });
    expect(errors).toEqual([]);
  } finally {
    await context.close();
  }
});

test("a failed show says so inline and in a toast; nothing changes on the strip", async ({ browser }) => {
  const { context, page, errors } = await openConsole(browser, PHONE_390);
  try {
    await page.route("**/bible/trigger-slide", (route) =>
      route.fulfill({ status: 200, contentType: "application/json", body: "not-json" }),
    );
    await lookUp(page, "zid 11 1", "Hebrejom 11:1 (SEB)");
    await showButton(page).tap();
    await expect(page.locator('[data-role="console-show-error"]')).toContainText("Verš sa nezobrazil");
    await expect(page.locator('[data-role="toast"]')).toHaveAttribute("data-visible", "true");
    await expectNoVerseOnWall(page);
    await expect(showButton(page)).toBeEnabled();
    expect(errors).toEqual([]);
  } finally {
    await context.close();
  }
});

/** The parts of a phone's Verše that lie over the part before them. */
const lyingOver = (page: Page) =>
  page.locator('[data-view-panel="bible"]').evaluate((panel) => {
    const roles = ["bible-tab-nav", "console-preview", "bible-found", "console-pick", "console-translations", "chapter"];
    const parts = roles.map((role) => {
      // What stands in a part counts, not the box it was given.
      const inside = [...panel.querySelectorAll(`[data-role="${role}"], [data-role="${role}"] *`)];
      const boxes = inside.map((one) => one.getBoundingClientRect()).filter((box) => box.height > 0 && box.width > 0);
      return { role, top: Math.min(...boxes.map((box) => box.top)), bottom: Math.max(...boxes.map((box) => box.bottom)) };
    });
    parts.sort((a, b) => a.top - b.top);
    return parts.filter(({ top }, at) => !Number.isFinite(top) || (at > 0 && top < parts[at - 1].bottom - 1));
  });

test("while typing, a tap on the ready verse shows it (the iPhone keyboard may hide the bar)", async ({
  browser,
}) => {
  const { context, page, errors } = await openConsole(browser, PHONE_390);
  try {
    const shows = collectPosts(page, "/bible/trigger-slide");
    const field = page.locator('[data-role="console-field"]');
    await field.tap();
    await field.pressSequentially("zid 11 1");
    await expect(page.locator('[data-role="console-preview"]')).toHaveAttribute("data-ready", "true");
    const ready = page.locator('[data-role="console-preview"] [data-role="slide-card"]');
    await expect(ready).toBeInViewport({ ratio: 1 });
    await assertMinTapTarget(ready, 44);
    expect(await lyingOver(page)).toEqual([]);
    await ready.tap();
    await expect.poll(() => shows.length).toBe(1);
    expect(shows[0]).toMatchObject({ mainReference: "Hebrejom 11:1 (SEB)" });
    await expect(field).toBeFocused(); // the keyboard stays for the next reference
    expect(errors).toEqual([]);
  } finally {
    await context.close();
  }
});

test("desktop: type → Enter → Enter shows the verse", async ({ browser }) => {
  const { context, page, errors } = await openConsole(browser, { viewport: { width: 1280, height: 800 } });
  try {
    const shows = collectPosts(page, "/bible/trigger-slide");
    const field = page.locator('[data-role="console-field"]');
    await field.click();
    await field.pressSequentially("zid 11 1");
    await field.press("Enter");
    await expect(showButton(page)).toBeFocused();
    await page.keyboard.press("Enter");
    await expect.poll(() => shows.length).toBe(1);
    expect(shows[0]).toMatchObject({ mainReference: "Hebrejom 11:1 (SEB)" });
    expect(errors).toEqual([]);
  } finally {
    await context.close();
  }
});

test("desktop: Enter on an empty field leaves the typing after it alone", async ({ browser }) => {
  const { context, page, errors } = await openConsole(browser, { viewport: { width: 1280, height: 800 } });
  try {
    const field = page.locator('[data-role="console-field"]');
    await field.click();
    await field.press("Enter");
    // Slow enough for "zid 1" to load on the way: Hebrejom 1 must not take the focus.
    await field.pressSequentially("zid 11:1", { delay: 250 });
    await expect(field).toBeFocused();
    await expect(field).toHaveValue("zid 11:1");
    await expect(consoleRoot(page)).toHaveAttribute("data-preview-reference", "Hebrejom 11:1 (SEB)");
    expect(errors).toEqual([]);
  } finally {
    await context.close();
  }
});

test("desktop: Space on a focused button presses that button, the window keys leave it alone (#850 B2d review)", async ({
  browser,
}) => {
  const { context, page, errors } = await openConsole(browser, { viewport: { width: 1280, height: 720 } });
  try {
    const clears = collectPosts(page, "/bible/clear");
    const field = page.locator('[data-role="console-field"]');
    await lookUp(page, "zid 11 1", "Hebrejom 11:1 (SEB)");
    await showButton(page).click();
    await expect(onAir(page)).toHaveAttribute("data-active", "true");

    // Clearing with the keyboard: the wall clears, the focus does not jump.
    await clearKey(page).focus();
    await page.keyboard.press("Space");
    await expect.poll(() => clears.length).toBe(1);
    await expectNoVerseOnWall(page);
    await expect(field).not.toBeFocused();

    // A translation button: Space picks it and keeps the focus; "/" does nothing.
    const roh = page.locator(
      '[data-role="console-translation"][data-kind="main"][data-translation="slk-roh"]',
    );
    await roh.focus();
    await page.keyboard.press("Space");
    await expect(roh).toHaveAttribute("aria-pressed", "true");
    await expect(roh).toBeFocused();
    // The show emptied the field (Ďalší waits for one tap); "/" types nothing.
    const before = await field.inputValue();
    await page.keyboard.press("/");
    await expect(roh).toBeFocused();
    await expect(field).toHaveValue(before);
    expect(errors).toEqual([]);
  } finally {
    await context.close();
  }
});

test("desktop: a translation switch re-resolves the console's verse in the grid", async ({
  browser,
}) => {
  const { context, page, errors } = await openConsole(browser, { viewport: { width: 1280, height: 800 } });
  try {
    await lookUp(page, "zid 11 1", "Hebrejom 11:1 (SEB)");
    await page
      .locator('[data-role="console-translation"][data-kind="main"][data-translation="slk-roh"]')
      .click();
    await expect(page.locator('[data-role="bible-console"]')).toHaveAttribute(
      "data-books-translation",
      "slk-roh",
    );
    await expect(consoleRoot(page)).toHaveAttribute("data-preview-reference", "Židom 11:1 (ROH)");
    await expect(page.locator('[data-role="console-field"]')).toHaveValue("zid 11 1");
    await expect(readyCard(page)).toContainText("Židom 11:1");
    expect(errors).toEqual([]);
  } finally {
    await context.close();
  }
});

test("a tapped alternative ends with its input: the same text typed again is the first row", async ({
  browser,
}) => {
  const { context, page, errors } = await openConsole(browser, PHONE_390);
  try {
    await lookUp(page, "jan 3 16", "Ján 3:16 (SEB)");
    await page.locator('[data-role="console-alt-chip"][data-kind="alternative"]').tap();
    await expect(consoleRoot(page)).toHaveAttribute("data-preview-reference", "1 Ján 3:16 (SEB)");
    await lookUp(page, "zid 11 1", "Hebrejom 11:1 (SEB)");
    await lookUp(page, "jan 3 16", "Ján 3:16 (SEB)");
    expect(errors).toEqual([]);
  } finally {
    await context.close();
  }
});

test("a split verse: the key that clears the wall is far from Zobraziť", async ({
  browser,
}) => {
  const { context, page, errors } = await openConsole(browser, { ...PHONE_390, viewport: { width: 390, height: 844 } });
  try {
    await page.locator('[data-role="console-field"]').fill("zid 11 1-3");
    await expect(page.locator('[data-role="console-preview"]')).toHaveAttribute("data-ready", "true");
    await page.locator('[data-role="console-field"]').blur();
    const before = await showButton(page).boundingBox();
    await showButton(page).tap();
    await expect(onAir(page)).toHaveAttribute("data-active", "true");
    const clearBox = await clearKey(page).boundingBox();
    // A second tap where Zobraziť was can never clear the wall.
    expect((clearBox?.y ?? 0) + (clearBox?.height ?? 0)).toBeLessThan((before?.y ?? 0) - 48);
    expect(errors).toEqual([]);
  } finally {
    await context.close();
  }
});

test("a visible phone whose socket dropped knows the wall again on reconnect", async ({ browser, request }) => {
  const context = await browser.newContext({ ...PHONE_390, baseURL: app.baseURL });
  const page = await context.newPage();
  const errors: string[] = [];
  attachConsoleErrorCollector(page, errors);
  try {
    const line = await routeLive(page, "operator");
    await page.goto("/ui/operator/bible");
    await page.waitForSelector('body[data-wasm-ready="true"]', { timeout: 30_000 });
    await expectNoVerseOnWall(page);

    const dying = await goDeaf(line);
    await request.post(new URL("/bible/trigger-slide", app.baseURL).toString(), {
      data: { mainText: "Viera je podstatou", mainReference: "Hebrejom 11:1 (SEB)" },
    });
    await reconnect(line, dying);
    await expect(page.locator('[data-role="console-on-air-reference"]')).toHaveText("Hebrejom 11:1", {
      timeout: 20_000,
    });
    expect(errors).toEqual([]);
  } finally {
    await context.close();
  }
});

test("desktop: Space on a focused Zobraziť shows the verse", async ({ browser }) => {
  const { context, page, errors } = await openConsole(browser, { viewport: { width: 1280, height: 800 } });
  try {
    const shows = collectPosts(page, "/bible/trigger-slide");
    const field = page.locator('[data-role="console-field"]');
    await field.click();
    await field.pressSequentially("zid 11 1");
    await field.press("Enter");
    await expect(showButton(page)).toBeFocused();
    await page.keyboard.press("Space");
    await expect.poll(() => shows.length).toBe(1);
    expect(errors).toEqual([]);
  } finally {
    await context.close();
  }
});

test("a failed show's message leaves with the verse it was about", async ({ browser }) => {
  const { context, page, errors } = await openConsole(browser, PHONE_390);
  try {
    await page.route("**/bible/trigger-slide", (route) =>
      route.fulfill({ status: 200, contentType: "application/json", body: "not-json" }),
    );
    await lookUp(page, "zid 11 1", "Hebrejom 11:1 (SEB)");
    await showButton(page).tap();
    await expect(page.locator('[data-role="console-show-error"]')).toBeVisible();
    await page.locator('[data-role="console-clear-field"]').tap();
    await expect(page.locator('[data-role="console-show-error"]')).toHaveCount(0);
    expect(errors).toEqual([]);
  } finally {
    await context.close();
  }
});

test("desktop: the keyboard steps a split passage, the focus stays on Zobraziť", async ({ browser }) => {
  const { context, page, errors } = await openConsole(browser, { viewport: { width: 1280, height: 800 } });
  try {
    const shows = collectPosts(page, "/bible/trigger-slide");
    const field = page.locator('[data-role="console-field"]');
    await field.click();
    await field.pressSequentially("zid 11 1-20");
    await expect(page.locator('[data-role="console-preview"]')).toHaveAttribute("data-ready", "true");
    const count = Number(await page.locator('[data-role="console-preview"]').getAttribute("data-slide-count"));
    expect(count).toBeGreaterThan(3);
    await field.press("Enter");
    await expect(showButton(page)).toBeFocused();
    await page.keyboard.press("Space");
    await expect(showButton(page)).toHaveText(`Zobraziť 2 z ${count}`);
    await expect(showButton(page)).toBeFocused();
    await page.keyboard.press("Space");
    await expect(showButton(page)).toHaveText(`Zobraziť 3 z ${count}`);
    await expect(showButton(page)).toBeFocused();
    await page.keyboard.press("Enter");
    await expect(showButton(page)).toHaveText(`Zobraziť 4 z ${count}`);
    expect(shows).toHaveLength(3);
    expect(errors).toEqual([]);
  } finally {
    await context.close();
  }
});

test("a show that fails after its verse left says so in a toast, not on the empty console", async ({ browser }) => {
  const { context, page, errors } = await openConsole(browser, PHONE_390);
  try {
    let release: () => void = () => {};
    const held = new Promise<void>((resolve) => {
      release = resolve;
    });
    await page.route("**/bible/trigger-slide", async (route) => {
      await held;
      await route.fulfill({ status: 200, contentType: "application/json", body: "not-json" });
    });
    await lookUp(page, "zid 11 1", "Hebrejom 11:1 (SEB)");
    await showButton(page).tap();
    await expect(showButton(page)).toHaveText("Zobrazujem…");
    await page.locator('[data-role="console-clear-field"]').tap();
    await expect(consoleRoot(page)).toHaveAttribute("data-preview-state", "empty");
    release();
    const toast = page.locator('[data-role="toast"]');
    await expect(toast).toHaveAttribute("data-visible", "true");
    // Above the bar, whose buttons it would hide (#875).
    const [toastBox, barBox] = await Promise.all([
      toast.boundingBox(),
      page.locator('[data-role="console-bar"]').boundingBox(),
    ]);
    expect(toastBox!.y + toastBox!.height).toBeLessThanOrEqual(barBox!.y);
    // The same with the field focused: the tab bar goes and the bar drops.
    await page.locator('[data-role="console-field"]').focus();
    const [focusedToast, focusedBar] = await Promise.all([
      toast.boundingBox(),
      page.locator('[data-role="console-bar"]').boundingBox(),
    ]);
    expect(focusedToast!.y + focusedToast!.height).toBeLessThanOrEqual(focusedBar!.y);
    await expect(page.locator('[data-role="console-show-error"]')).toHaveCount(0);
    expect(errors).toEqual([]);
  } finally {
    await context.close();
  }
});

test("phone: the first verse on the wall moves neither the field nor Zobraziť", async ({ browser }) => {
  const { context, page, errors } = await openConsole(browser, PHONE_360);
  try {
    await page.locator('[data-role="console-translation"][data-kind="secondary"][data-translation="eng-kjv"]').tap();
    const field = page.locator('[data-role="console-field"]');
    await field.fill("1 tes 5 16-18");
    await expect(consoleRoot(page)).toHaveAttribute("data-preview-ready", "true");
    await field.blur();
    const fieldBefore = await field.boundingBox();
    const showBefore = await showButton(page).boundingBox();
    await showButton(page).tap();
    await expect(page.locator('[data-role="console-on-air-codes"]')).toContainText("+");
    expect((await field.boundingBox())?.y).toBe(fieldBefore?.y);
    expect((await showButton(page).boundingBox())?.y).toBe(showBefore?.y);
    expect(errors).toEqual([]);
  } finally {
    await context.close();
  }
});

test("a verse sent past the console, by Companion or the AI, is on the strip and can be cleared there", async ({
  browser,
  request,
}) => {
  const { context, page, errors } = await openConsole(browser, PHONE_390);
  try {
    const trigger = new URL("/bible/trigger", app.baseURL).toString();
    const first = { translation: "slk-seb", book: "Hebrejom", chapter: 11, verseStart: 1 };
    expect((await request.post(trigger, { data: first })).ok()).toBeTruthy();
    await expect(page.locator('[data-role="console-on-air-reference"]')).toHaveText("Hebrejom 11:1");

    // The next one replaces it, also over a verse the console itself showed.
    await lookUp(page, "zid 11 1", "Hebrejom 11:1 (SEB)");
    const shown = page.waitForResponse("**/bible/trigger-slide");
    await showButton(page).tap();
    await shown;
    const next = { translation: "slk-seb", book: "Hebrejom", chapter: 11, verseStart: 3 };
    expect((await request.post(trigger, { data: next })).ok()).toBeTruthy();
    await expect(page.locator('[data-role="console-on-air-reference"]')).toHaveText("Hebrejom 11:3");

    await page.reload();
    await page.waitForSelector('body[data-wasm-ready="true"]', { timeout: 30_000 });
    await expect(page.locator('[data-role="console-on-air-reference"]')).toHaveText("Hebrejom 11:3");
    await clearKey(page).tap();
    await expectNoVerseOnWall(page);
    expect(errors).toEqual([]);
  } finally {
    await context.close();
  }
});

test("desktop: a held Enter stops at Zobraziť, a held key never steps a split passage", async ({ browser }) => {
  const { context, page, errors } = await openConsole(browser, { viewport: { width: 1280, height: 800 } });
  try {
    const shows = collectPosts(page, "/bible/trigger-slide");
    const field = page.locator('[data-role="console-field"]');
    await field.click();
    await field.pressSequentially("zid 11 1-20");
    await expect(page.locator('[data-role="console-preview"]')).toHaveAttribute("data-ready", "true");
    await page.keyboard.down("Enter");
    await expect(showButton(page)).toBeFocused();
    await page.keyboard.down("Enter"); // a second down without an up is the auto-repeat
    await page.keyboard.down("Enter");
    await page.keyboard.up("Enter");
    await expect(showButton(page)).toBeFocused();
    expect(shows).toHaveLength(0);

    await page.keyboard.press("Enter");
    await expect.poll(() => shows.length).toBe(1);

    // Only the keys that send are held back: a held Tab walks past the button.
    await field.focus();
    for (let press = 0; press < 8; press += 1) {
      await page.keyboard.down("Tab");
    }
    await page.keyboard.up("Tab");
    await expect(showButton(page)).not.toBeFocused();
    expect(errors).toEqual([]);
  } finally {
    await context.close();
  }
});

test("a show answered after a newer verse never puts the older one back on the strip", async ({
  browser,
  request,
}) => {
  const { context, page, errors } = await openConsole(browser, PHONE_390);
  try {
    let release: () => void = () => {};
    const held = new Promise<void>((resolve) => {
      release = resolve;
    });
    let reachedServer = false;
    await page.route("**/bible/trigger-slide", async (route) => {
      const response = await route.fetch();
      reachedServer = true;
      await held;
      await route.fulfill({ response });
    });
    await lookUp(page, "zid 11 1", "Hebrejom 11:1 (SEB)");
    await showButton(page).tap();
    await expect.poll(() => reachedServer).toBe(true);
    const next = { translation: "slk-seb", book: "Hebrejom", chapter: 11, verseStart: 3 };
    expect((await request.post(new URL("/bible/trigger", app.baseURL).toString(), { data: next })).ok()).toBeTruthy();
    const reference = page.locator('[data-role="console-on-air-reference"]');
    await expect(reference).toHaveText("Hebrejom 11:3");
    const answered = page.waitForResponse("**/bible/trigger-slide");
    release();
    await answered;
    await expect(showButton(page)).not.toHaveText("Zobrazujem…");
    await expect(reference).toHaveText("Hebrejom 11:3");
    expect(errors).toEqual([]);
  } finally {
    await context.close();
  }
});

test("a clear that overtakes the show's answer leaves the strip empty", async ({ browser, request }) => {
  const { context, page, errors } = await openConsole(browser, PHONE_390);
  try {
    let release: () => void = () => {};
    const held = new Promise<void>((resolve) => {
      release = resolve;
    });
    let reachedServer = false;
    await page.route("**/bible/trigger-slide", async (route) => {
      const response = await route.fetch();
      reachedServer = true;
      await held;
      await route.fulfill({ response });
    });
    await lookUp(page, "zid 11 1", "Hebrejom 11:1 (SEB)");
    await showButton(page).tap();
    await expect.poll(() => reachedServer).toBe(true);
    expect((await request.post(new URL("/bible/clear", app.baseURL).toString(), { data: {} })).ok()).toBeTruthy();
    await expectNoVerseOnWall(page);
    const answered = page.waitForResponse("**/bible/trigger-slide");
    release();
    await answered;
    await expect(showButton(page)).not.toHaveText("Zobrazujem…");
    await expectNoVerseOnWall(page);
    expect(errors).toEqual([]);
  } finally {
    await context.close();
  }
});

test("a show while the socket is dead reaches the strip with the next one", async ({ browser }) => {
  const context = await browser.newContext({ ...PHONE_390, baseURL: app.baseURL });
  const page = await context.newPage();
  const errors: string[] = [];
  attachConsoleErrorCollector(page, errors);
  try {
    const line = await routeLive(page, "operator");
    await page.goto("/ui/operator/bible");
    await page.waitForSelector('body[data-wasm-ready="true"]', { timeout: 30_000 });
    await expectNoVerseOnWall(page);
    await lookUp(page, "zid 11 1", "Hebrejom 11:1 (SEB)");

    await goDeaf(line);
    await showButton(page).tap();
    // The page finds out by itself that its socket is dead.
    await expect(page.locator('[data-role="console-on-air-reference"]')).toHaveText("Hebrejom 11:1", {
      timeout: 15_000,
    });
    expect(errors).toEqual([]);
  } finally {
    await context.close();
  }
});

test("after a show the field clears and one tap shows the next verse (S6)", async ({ browser }) => {
  const { context, page, errors } = await openConsole(browser, PHONE_390);
  try {
    const shows = collectPosts(page, "/bible/trigger-slide");
    const preview = page.locator('[data-role="console-preview"]');
    await lookUp(page, "zid 11 1", "Hebrejom 11:1 (SEB)");
    await showButton(page).tap();
    await expect(page.locator('[data-role="console-field"]')).toHaveValue("");
    await expect(showButton(page)).toHaveText("Zobraziť Hebrejom 11:2");
    await expect(preview).toHaveAttribute("data-reference", "Hebrejom 11:2 (SEB)");
    await expect(preview).toHaveAttribute("data-ready", "true");
    await showButton(page).tap(); // next verse = 1 tap
    await expect.poll(() => shows.length).toBe(2);
    expect(shows[1]).toMatchObject({ mainReference: "Hebrejom 11:2 (SEB)" });
    await expect(showButton(page)).toHaveText("Zobraziť Hebrejom 11:3");
    expect(errors).toEqual([]);
  } finally {
    await context.close();
  }
});

test("◀ / ▶ move only the preview, across a chapter end, never past the book", async ({ browser }) => {
  const { context, page, errors } = await openConsole(browser, PHONE_390);
  try {
    const shows = collectPosts(page, "/bible/trigger-slide");
    const preview = page.locator('[data-role="console-preview"]');
    const prev = page.locator('[data-role="console-prev"]');
    const next = page.locator('[data-role="console-next"]');
    await lookUp(page, "zid 11 1", "Hebrejom 11:1 (SEB)");
    await expect(prev).toHaveAttribute("title", "Predošlý verš: 10:39");
    await expect(next).toHaveAttribute("title", "Ďalší verš: 11:2");
    await assertMinTapTarget(page.locator('[data-role="console-bar"] button'), 44);
    await next.tap();
    await expect(preview).toHaveAttribute("data-reference", "Hebrejom 11:2 (SEB)");
    await prev.tap();
    await expect(preview).toHaveAttribute("data-reference", "Hebrejom 11:1 (SEB)");
    await prev.tap();
    await expect(preview).toHaveAttribute("data-reference", "Hebrejom 10:39 (SEB)");

    await lookUp(page, "zid 13 25", "Hebrejom 13:25 (SEB)");
    await expect(next).toBeDisabled();
    expect(shows).toHaveLength(0);
    expect(errors).toEqual([]);
  } finally {
    await context.close();
  }
});

test("a verse list is walked verse by verse, then the verse after it", async ({ browser }) => {
  const { context, page, errors } = await openConsole(browser, PHONE_390);
  try {
    await lookUp(page, "mt 5:3.5.7", "Matúš 5:3 (SEB)");
    for (const nextLabel of ["Zobraziť Matúš 5:5", "Zobraziť Matúš 5:7", "Zobraziť Matúš 5:8"]) {
      await expect(page.locator('[data-role="console-preview"]')).toHaveAttribute("data-ready", "true");
      await showButton(page).tap();
      await expect(showButton(page)).toHaveText(nextLabel);
    }
    expect(errors).toEqual([]);
  } finally {
    await context.close();
  }
});

test("while typing on a phone the tab bar steps aside for the keyboard", async ({ browser }) => {
  const { context, page, errors } = await openConsole(browser, PHONE_390);
  try {
    const tabs = page.locator('[data-role="phone-tab-bar"]');
    await expect(tabs).toBeVisible();
    await page.locator('[data-role="console-field"]').tap();
    await expect(tabs).toBeHidden();
    await page.locator('[data-role="console-field"]').press("Enter"); // "Go" closes the keyboard
    await expect(tabs).toBeVisible();
    expect(errors).toEqual([]);
  } finally {
    await context.close();
  }
});

test("desktop: Enter, Enter, Space walks verse by verse, the focus stays on the button", async ({ browser }) => {
  const { context, page, errors } = await openConsole(browser, { viewport: { width: 1280, height: 800 } });
  try {
    const shows = collectPosts(page, "/bible/trigger-slide");
    const field = page.locator('[data-role="console-field"]');
    await field.click();
    await field.pressSequentially("zid 11 1");
    await expect(page.locator('[data-role="console-preview"]')).toHaveAttribute("data-ready", "true");
    await field.press("Enter");
    await expect(showButton(page)).toBeFocused();
    await page.keyboard.press("Enter");
    await expect(consoleRoot(page)).toHaveAttribute("data-preview-reference", "Hebrejom 11:2 (SEB)");
    await expect(readyCard(page)).toContainText("Hebrejom 11:2");
    await expect(showButton(page)).toHaveText("Zobraziť");
    await expect(showButton(page)).toBeFocused();
    await page.keyboard.press("Space");
    await expect(readyCard(page)).toContainText("Hebrejom 11:3");
    await expect(showButton(page)).toBeFocused();
    expect(shows).toMatchObject([
      { mainReference: "Hebrejom 11:1 (SEB)" },
      { mainReference: "Hebrejom 11:2 (SEB)" },
    ]);
    expect(errors).toEqual([]);
  } finally {
    await context.close();
  }
});

test("▶ during a slow show moves nothing: the next part is never skipped", async ({ browser }) => {
  const { context, page, errors } = await openConsole(browser, PHONE_390);
  try {
    let release: () => void = () => {};
    const held = new Promise<void>((resolve) => {
      release = resolve;
    });
    await page.route("**/bible/trigger-slide", async (route) => {
      await held;
      await route.continue();
    });
    await page.locator('[data-role="console-field"]').fill("jan 3 16-21");
    const preview = page.locator('[data-role="console-preview"]');
    await expect(preview).toHaveAttribute("data-ready", "true");
    await showButton(page).tap();
    await expect(showButton(page)).toHaveText("Zobrazujem…");
    await page.locator('[data-role="console-next"]').tap({ force: true });
    await expect(preview).toHaveAttribute("data-slide-index", "1");
    const answered = page.waitForResponse((res) => new URL(res.url()).pathname === "/bible/trigger-slide");
    release();
    await (await answered).finished();
    await expect(preview).toHaveAttribute("data-slide-index", "2");
    expect(errors).toEqual([]);
  } finally {
    await context.close();
  }
});

test("a translation switch keeps the stepped verse and the next verse after a show", async ({ browser }) => {
  const { context, page, errors } = await openConsole(browser, PHONE_390);
  try {
    const shows = collectPosts(page, "/bible/trigger-slide");
    await lookUp(page, "zid 11 1", "Hebrejom 11:1 (SEB)");
    await page.locator('[data-role="console-next"]').tap();
    await expect(consoleRoot(page)).toHaveAttribute("data-preview-reference", "Hebrejom 11:2 (SEB)");
    await page.locator('[data-role="console-translation"][data-kind="main"][data-translation="slk-roh"]').tap();
    await expect(consoleRoot(page)).toHaveAttribute("data-preview-reference", "Židom 11:2 (ROH)");

    await showButton(page).tap();
    await expect(showButton(page)).toHaveText("Zobraziť Židom 11:3");
    await page.locator('[data-role="console-translation"][data-kind="main"][data-translation="slk-seb"]').tap();
    await expect(consoleRoot(page)).toHaveAttribute("data-preview-reference", "Hebrejom 11:3 (SEB)");
    await expect(showButton(page)).toHaveText("Zobraziť Hebrejom 11:3");
    await expect(consoleRoot(page)).toHaveAttribute("data-preview-ready", "true");
    await showButton(page).tap();
    await expect.poll(() => shows.length).toBe(2);
    expect(shows[1]).toMatchObject({ mainReference: "Hebrejom 11:3 (SEB)" });
    expect(errors).toEqual([]);
  } finally {
    await context.close();
  }
});

test("a next verse that did not load: the primary button tries again, one more tap shows it", async ({
  browser,
}) => {
  const { context, page, errors } = await openConsole(browser, PHONE_390);
  try {
    const shows = collectPosts(page, "/bible/trigger-slide");
    await lookUp(page, "zid 11 1", "Hebrejom 11:1 (SEB)");
    await page.route("**/bible/resolve", (route) =>
      route.fulfill({ status: 200, contentType: "application/json", body: "not-json" }),
    );
    await showButton(page).tap();
    await expect(consoleRoot(page)).toHaveAttribute("data-preview-state", "error");
    await expect(showButton(page)).toHaveText("Skúsiť znova");
    await page.unroute("**/bible/resolve");
    await showButton(page).tap();
    await expect(consoleRoot(page)).toHaveAttribute("data-preview-reference", "Hebrejom 11:2 (SEB)");
    expect(shows).toHaveLength(1);
    await expect(showButton(page)).toHaveText("Zobraziť Hebrejom 11:2");
    await showButton(page).tap();
    await expect.poll(() => shows.length).toBe(2);
    expect(errors).toEqual([]);
  } finally {
    await context.close();
  }
});

test("the end of the book says so and sends the last verse only once", async ({ browser }) => {
  const { context, page, errors } = await openConsole(browser, PHONE_390);
  try {
    const shows = collectPosts(page, "/bible/trigger-slide");
    await lookUp(page, "zid 13 25", "Hebrejom 13:25 (SEB)");
    await showButton(page).tap();
    await expect(showButton(page)).toHaveText("Koniec knihy");
    await expect(showButton(page)).toHaveAttribute("aria-disabled", "true");
    await showButton(page).tap({ force: true });
    await page.locator('[data-role="console-prev"]').tap();
    await expect(showButton(page)).toHaveText("Zobraziť Hebrejom 13:24");
    expect(shows).toHaveLength(1);
    expect(errors).toEqual([]);
  } finally {
    await context.close();
  }
});

test("desktop: ▶ before a show keeps the focus on Zobraziť for the next Space", async ({ browser }) => {
  const { context, page, errors } = await openConsole(browser, { viewport: { width: 1280, height: 800 } });
  try {
    const shows = collectPosts(page, "/bible/trigger-slide");
    const field = page.locator('[data-role="console-field"]');
    await field.click();
    await field.pressSequentially("zid 11 1");
    await expect(page.locator('[data-role="console-preview"]')).toHaveAttribute("data-ready", "true");
    await field.press("Enter");
    await expect(showButton(page)).toBeFocused();
    await page.locator('[data-role="console-next"]').click();
    await expect(consoleRoot(page)).toHaveAttribute("data-preview-reference", "Hebrejom 11:2 (SEB)");
    await expect(consoleRoot(page)).toHaveAttribute("data-preview-ready", "true");
    await expect(showButton(page)).toBeFocused();
    await page.keyboard.press("Space");
    await expect.poll(() => shows.length).toBe(1);
    expect(shows[0]).toMatchObject({ mainReference: "Hebrejom 11:2 (SEB)" });
    expect(errors).toEqual([]);
  } finally {
    await context.close();
  }
});

test("a verse typed after the end of a book shows as usual", async ({ browser }) => {
  const { context, page, errors } = await openConsole(browser, PHONE_390);
  try {
    const shows = collectPosts(page, "/bible/trigger-slide");
    await lookUp(page, "zid 13 25", "Hebrejom 13:25 (SEB)");
    await showButton(page).tap();
    await expect(showButton(page)).toHaveText("Koniec knihy");
    await lookUp(page, "zid 11 1", "Hebrejom 11:1 (SEB)");
    await expect(showButton(page)).toHaveText("Zobraziť Hebrejom 11:1");
    await showButton(page).tap();
    await expect.poll(() => shows.length).toBe(2);
    expect(shows[1]).toMatchObject({ mainReference: "Hebrejom 11:1 (SEB)" });
    expect(errors).toEqual([]);
  } finally {
    await context.close();
  }
});

test("the translation bar: one tap switches the main and the line below, and is remembered", async ({
  browser,
  request,
}) => {
  const { context, page, errors } = await openConsole(browser, PHONE_390);
  try {
    const mainChips = page.locator('[data-role="console-translation"][data-kind="main"]');
    // #921: a phone's row holds three preferred chips + ▾ with every translation.
    await expect(mainChips).toHaveText(["SEB", "ROH", "SEVP"]);
    await expect(mainChips.first()).toHaveAttribute("aria-pressed", "true");
    await expect(page.locator('[data-role="console-translation"][data-translation="eng-nlt"][data-kind="main"]')).toHaveCount(0);
    await page.locator('[data-role="console-translation-menu"][data-kind="main"]').tap();
    await page
      .locator('[data-role="translation-option"][data-kind="main"][data-translation="slk-mil"]')
      .tap();
    await expect(mainChips.last()).toHaveText("MIL");
    await expect(mainChips.last()).toHaveAttribute("aria-pressed", "true");
    await assertMinTapTarget(page.locator('[data-role="console-translation"]'), 44);
    await page.locator('[data-role="console-translation"][data-kind="main"][data-translation="slk-seb"]').tap();
    // The chosen one of each row is filled: two fills, not one block of both rows.
    const fills = await page.locator('[data-role="console-translation"][aria-pressed="true"]').evaluateAll((chips) =>
      chips.map((chip) => {
        const { top, bottom } = chip.getBoundingClientRect();
        const style = getComputedStyle(chip);
        const inside = style.backgroundClip === "padding-box";
        const edge = (width: string) => (inside ? Number.parseFloat(width) : 0);
        return { top: top + edge(style.borderTopWidth), bottom: bottom - edge(style.borderBottomWidth) };
      }),
    );
    expect(fills).toHaveLength(2);
    expect(fills[1].top - fills[0].bottom).toBeGreaterThanOrEqual(4);

    await lookUp(page, "zid 11 1", "Hebrejom 11:1 (SEB)");
    await page.locator('[data-role="console-translation"][data-kind="secondary"][data-translation="eng-kjv"]').tap();
    const under = page.locator('[data-role="console-preview"] .slide-translation');
    await expect(under).toContainText("faith");
    await page.locator('[data-role="console-translation"][data-kind="secondary"][data-translation=""]').tap();
    await expect(under).toHaveCount(0);

    await page.locator('[data-role="console-translation"][data-kind="main"][data-translation="slk-sevp"]').tap();
    await expect
      .poll(async () => (await (await request.get(new URL("/bible/preferences", app.baseURL).toString())).json()).mainTranslation)
      .toBe("slk-sevp");
    expect(await page.evaluate(() => localStorage.getItem("presenter:bibleMainTranslation"))).toBe(
      JSON.stringify("slk-sevp"),
    );
    await assertNoHorizontalOverflow(page);
    expect(errors).toEqual([]);
  } finally {
    await context.close();
  }
});

test("a phone keeps the last verse, dim, while the next one loads; a tap on it shows nothing", async ({ browser }) => {
  const { context, page, errors } = await openConsole(browser, PHONE_390);
  try {
    const shows = collectPosts(page, "/bible/trigger-slide");
    await lookUp(page, "zid 11 1", "Hebrejom 11:1 (SEB)");
    const ready = page.locator('[data-role="console-preview"]');
    const card = ready.locator('[data-role="slide-card"]');
    const text = await card.locator(".slide-main").innerText();
    let answer: () => void = () => undefined;
    const held = new Promise<void>((resolve) => {
      answer = resolve;
    });
    await page.route("**/bible/resolve", async (route) => {
      await held;
      await route.continue();
    });
    await page.locator('[data-role="console-field"]').fill("zid 11 3");
    await expect(ready).toHaveAttribute("data-state", "loading");
    await expect(card.locator(".slide-main")).toHaveText(text);
    await expect(card).toHaveAttribute("data-ready", "false");
    await card.tap();
    await page.waitForTimeout(300);
    expect(shows).toEqual([]);
    answer();
    await expect(consoleRoot(page)).toHaveAttribute("data-preview-reference", "Hebrejom 11:3 (SEB)");
    await expect(card).toHaveAttribute("data-ready", "true");
    await expect(card.locator(".slide-main")).not.toHaveText(text);
    await card.tap();
    await expect.poll(() => shows.length).toBe(1);
    expect(errors).toEqual([]);
  } finally {
    await context.close();
  }
});

test("while a phone's keyboard is open a tap on a translation or on ▾ lands where the finger is", async ({ browser }) => {
  const { context, page, errors } = await openConsole(browser, PHONE_390);
  try {
    const field = page.locator('[data-role="console-field"]');
    const root = consoleRoot(page);
    await lookUp(page, "zid 11 1", "Hebrejom 11:1 (SEB)");
    await field.focus();
    // Low on the screen: where the tabs come back once the field is left.
    const chip = page.locator('[data-role="console-translation"][data-kind="main"][data-translation="slk-roh"]');
    await chip.evaluate((el) => el.scrollIntoView({ block: "end" }));
    await chip.tap();
    await expect(root).toHaveAttribute("data-books-translation", "slk-roh");
    await expect(field).toBeFocused();

    const all = page.locator('[data-role="console-translation-menu"][data-kind="main"]');
    await all.tap();
    const option = page.locator(
      '[data-role="translation-list"][data-kind="main"] [data-role="translation-option"][data-translation="slk-seb"]',
    );
    await expect(option).toBeVisible();
    await expect(field).toBeFocused();
    await option.tap();
    await expect(root).toHaveAttribute("data-books-translation", "slk-seb");
    await expect(field).toBeFocused();
    expect(errors).toEqual([]);
  } finally {
    await context.close();
  }
});

test("typing on a phone on its side leaves the tabs beside the page", async ({ browser }) => {
  const { context, page, errors } = await openConsole(browser, PHONE_LANDSCAPE);
  try {
    await page.locator('[data-role="console-field"]').tap();
    await expect(page.locator('[data-role="console-field"]')).toBeFocused();
    await expect(page.locator('[data-role="phone-tab-bar"]')).toBeVisible();
    expect(errors).toEqual([]);
  } finally {
    await context.close();
  }
});

test("console requests say what was typed and from which device", async ({ browser }) => {
  for (const [profile, device] of [
    [PHONE_390, "touch"],
    [{ viewport: { width: 1280, height: 800 } }, "desktop"],
  ] as const) {
    const { context, page, errors } = await openConsole(browser, profile);
    try {
      const previews = collectPosts(page, "/bible/resolve");
      const shows = collectPosts(page, "/bible/trigger-slide");
      await lookUp(page, "zid 11 1", "Hebrejom 11:1 (SEB)");
      // A computer asks for the chapter around it too; that is nobody's typing.
      const asks = previews as { query?: string; verseByVerse?: boolean }[];
      const typed = asks.filter((ask) => ask.query);
      expect(typed.at(-1)).toMatchObject({ query: "zid 11 1", device, bookCode: "HEB" });
      expect(typed.every((ask) => !ask.verseByVerse)).toBe(true);
      await showButton(page).click();
      await expect.poll(() => shows.length).toBe(1);
      expect(shows[0]).toMatchObject({ source: "console", device });
      expect(errors).toEqual([]);
    } finally {
      await context.close();
    }
  }
});

test("the bar always shows what is selected: a secondary and a main outside the preferred chips", async ({
  browser,
  request,
}) => {
  const preferences = new URL("/bible/preferences", app.baseURL).toString();
  const before = await (await request.get(preferences)).json();
  await request.put(preferences, {
    data: { mainTranslation: "slk-mil", secondaryTranslation: "slk-roh", characterLimit: 320 },
  });
  const context = await browser.newContext({ ...PHONE_390, baseURL: app.baseURL });
  const page = await context.newPage();
  const errors: string[] = [];
  attachConsoleErrorCollector(page, errors);
  try {
    await page.goto("/ui/operator/bible");
    await page.waitForSelector('body[data-wasm-ready="true"]', { timeout: 30_000 });
    await expect(
      page.locator('[data-role="console-translation"][data-kind="main"][data-translation="slk-mil"]'),
    ).toHaveAttribute("aria-pressed", "true");
    await expect(
      page.locator('[data-role="console-translation"][data-kind="secondary"][data-translation="slk-roh"]'),
    ).toHaveAttribute("aria-pressed", "true");
    expect(errors).toEqual([]);
  } finally {
    await context.close();
    await request.put(preferences, {
      data: {
        mainTranslation: before.mainTranslation,
        secondaryTranslation: before.secondaryTranslation ?? "eng-kjv",
        characterLimit: 320,
      },
    });
  }
});

test("words search the text: 'viera je zárukou' offers Hebrejom 11:1 · SEB, and a tap only previews it", async ({
  browser,
}) => {
  const { context, page, errors } = await openConsole(browser, PHONE_390);
  try {
    const shows = collectPosts(page, "/bible/trigger-slide");
    const searches: string[] = [];
    page.on("request", (req) => {
      const url = new URL(req.url());
      if (url.pathname === "/bible/search") searches.push(url.searchParams.get("query") ?? "");
    });
    await page.locator('[data-role="console-field"]').fill("viera je zárukou");
    const hit = page.locator('[data-role="console-text-search"]').first();
    await expect(hit).toHaveAttribute("data-book-code", "HEB");
    await expect(hit).toHaveAttribute("data-chapter", "11");
    await expect(hit).toHaveAttribute("data-verse-start", "1");
    await expect(hit).toContainText("Hebrejom 11:1");
    await expect(hit).toContainText("SEB");
    await hit.tap();
    await expect(page.locator('[data-role="console-preview"]')).toHaveAttribute("data-ready", "true");
    await expect(page.locator('[data-role="console-preview"]')).toHaveAttribute(
      "data-reference",
      "Hebrejom 11:1 (SEB)",
    );
    expect(shows).toHaveLength(0);

    // A reference never searches the text (the search waits 300 ms: wait past it).
    await lookUp(page, "zid 11 1", "Hebrejom 11:1 (SEB)");
    await page.waitForTimeout(400);
    expect(searches.filter((q) => q === "zid 11 1")).toEqual([]);
    await expect(page.locator('[data-role="console-text-search"]')).toHaveCount(0);
    expect(errors).toEqual([]);
  } finally {
    await context.close();
  }
});

// #850 S8: preferences then books was two requests in a row, 760 ms of a cold
// phone load. One answer carries both; a switch, or an answer without books,
// still reads `/bible/books`.
test("a cold console reads preferences and books in one answer, a switch reads its books", async ({
  browser,
}) => {
  const context = await browser.newContext({ ...PHONE_390, baseURL: app.baseURL });
  const page = await context.newPage();
  const errors: string[] = [];
  attachConsoleErrorCollector(page, errors);
  const books: string[] = [];
  const starts: string[] = [];
  page.on("request", (req) => {
    const url = new URL(req.url());
    if (url.pathname === "/bible/books") books.push(url.searchParams.get("translation") ?? "");
    if (url.pathname === "/bible/console-start") starts.push(url.searchParams.get("translation") ?? "");
  });
  const list = page.locator('[data-role="bible-console"]');
  try {
    await page.goto("/ui/operator/bible");
    await expect(list).toHaveAttribute("data-books-translation", "slk-seb");
    expect(starts).toEqual([""]);
    expect(books).toEqual([]);

    // The prepared list is the console's structure: a reference resolves.
    await page.locator('[data-role="console-field"]').fill("zid 11 1");
    await expect(page.locator('[data-role="console-row"]').first()).toContainText("Hebrejom 11:1");

    await page.locator('[data-role="console-translation"][data-kind="main"][data-translation="slk-roh"]').tap();
    await expect(list).toHaveAttribute("data-books-translation", "slk-roh");
    expect(books).toEqual(["slk-roh"]);

    // This browser's own choice (#701) is the one prepared on the next load.
    books.length = 0;
    starts.length = 0;
    await page.reload();
    await expect(list).toHaveAttribute("data-books-translation", "slk-roh");
    expect(starts).toEqual(["slk-roh"]);
    expect(books).toEqual([]);
    expect(errors).toEqual([]);
  } finally {
    await context.close();
  }
});

// #701: this browser's main translation beats the server default, and the one
// answer already carries that translation's books.
test("a browser with its own main translation gets those books in the one answer", async ({ browser }) => {
  const context = await browser.newContext({ ...PHONE_390, baseURL: app.baseURL });
  await context.addInitScript(() => {
    localStorage.setItem("presenter:bibleMainTranslation", JSON.stringify("slk-roh"));
  });
  const page = await context.newPage();
  const errors: string[] = [];
  attachConsoleErrorCollector(page, errors);
  const books: string[] = [];
  const starts: string[] = [];
  page.on("request", (req) => {
    const url = new URL(req.url());
    if (url.pathname === "/bible/books") books.push(url.searchParams.get("translation") ?? "");
    if (url.pathname === "/bible/console-start") starts.push(url.searchParams.get("translation") ?? "");
  });
  try {
    await page.goto("/ui/operator/bible");
    await expect(page.locator('[data-role="bible-console"]')).toHaveAttribute("data-books-translation", "slk-roh");
    expect(starts).toEqual(["slk-roh"]);
    expect(books).toEqual([]);
    expect(errors).toEqual([]);
  } finally {
    await context.close();
  }
});

test("an answer without books falls back to reading them", async ({ browser }) => {
  const context = await browser.newContext({ ...PHONE_390, baseURL: app.baseURL });
  const page = await context.newPage();
  const errors: string[] = [];
  attachConsoleErrorCollector(page, errors);
  const books: string[] = [];
  page.on("request", (req) => {
    const url = new URL(req.url());
    if (url.pathname === "/bible/books") books.push(url.searchParams.get("translation") ?? "");
  });
  await page.route("**/bible/console-start**", (route) =>
    route.fulfill({
      json: {
        preferences: { mainTranslation: "slk-seb", characterLimit: 320 },
        booksTranslation: null,
        books: null,
      },
    }),
  );
  try {
    await page.goto("/ui/operator/bible");
    await expect(page.locator('[data-role="bible-console"]')).toHaveAttribute("data-books-translation", "slk-seb");
    expect(books).toEqual(["slk-seb"]);
    expect(errors).toEqual([]);
  } finally {
    await context.close();
  }
});
