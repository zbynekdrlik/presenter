/**
 * #1025 (owner 2.12.2026): "ked nejaky vers spustim tak potrebujem upravit ho
 * stale … kniha kapitola zaciatocny vers a konciaci vers". The verse console
 * always shows four selectors (kniha · kapitola · od verša · do verša), filled
 * from the preview and right after a show from the verse on the wall. A change
 * moves the PREVIEW only; the wall changes on ZOBRAZIŤ. Phone and desktop.
 */
import {
  test,
  expect,
  type Browser,
  type BrowserContextOptions,
  type Page,
  type Request,
} from "@playwright/test";
import {
  assertNoHorizontalOverflow,
  attachConsoleErrorCollector,
  deriveTestConfig,
  PHONE_360,
  PHONE_390,
  refreshDevData,
  selectPassage,
  startTestServer,
  stopServer,
  type ServerHandle,
} from "./support";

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

test.beforeEach(async ({ request }) => {
  // A limit no three verses reach: one slide per passage, so the preview
  // reference names the whole range.
  const prefs = await request.put(new URL("/bible/preferences", baseURL).toString(), {
    data: { mainTranslation: "slk-seb", secondaryTranslation: "eng-kjv", characterLimit: 2000 },
  });
  expect(prefs.ok()).toBeTruthy();
  const clear = await request.post(new URL("/bible/clear", baseURL).toString(), { data: {} });
  expect(clear.ok()).toBeTruthy();
});

async function openConsole(browser: Browser, profile: BrowserContextOptions) {
  const context = await browser.newContext({ ...profile, baseURL });
  const page = await context.newPage();
  const errors: string[] = [];
  attachConsoleErrorCollector(page, errors);
  await page.goto("/ui/operator/bible");
  await page.waitForSelector('body[data-wasm-ready="true"]', { timeout: 30_000 });
  await expect(page.locator('[data-role="bible-console"]')).toHaveAttribute(
    "data-books-translation",
    "slk-seb",
  );
  return { context, page, errors };
}

const pick = (page: Page, which: "book" | "chapter" | "start" | "end") =>
  page.locator(`[data-role="console-pick-${which}"]`);

async function expectPicked(
  page: Page,
  book: string,
  chapter: number,
  start: number,
  end: number,
): Promise<void> {
  await expect(pick(page, "book")).toHaveValue(book);
  await expect(pick(page, "chapter")).toHaveValue(String(chapter));
  await expect(pick(page, "start")).toHaveValue(String(start));
  await expect(pick(page, "end")).toHaveValue(String(end));
}

async function wallReference(page: Page): Promise<string | null> {
  const slide = await (
    await page.request.get(new URL("/bible/active-slide", baseURL).toString())
  ).json();
  return slide?.mainReference ?? null;
}

for (const [name, profile] of [
  ["phone 360", PHONE_360],
  ["phone 390", PHONE_390],
  ["desktop 1280", { viewport: { width: 1280, height: 800 } }],
] as const) {
  test(`${name}: the selectors follow the verse, a change previews, only Zobraziť shows it`, async ({
    browser,
  }) => {
    const { context, page, errors } = await openConsole(browser, profile);
    try {
      const root = page.locator('[data-role="bible-console"]');
      const triggers: Request[] = [];
      page.on("request", (req) => {
        if (req.method() === "POST" && new URL(req.url()).pathname.startsWith("/bible/trigger")) {
          triggers.push(req);
        }
      });

      // Nothing typed, nothing on the wall: a book can be chosen, nothing else yet.
      await expect(page.locator('[data-role="console-pick"]')).toBeVisible();
      await expect(pick(page, "book")).toBeEnabled();
      await expect(pick(page, "chapter")).toBeDisabled();
      await expect(pick(page, "end")).toBeDisabled();
      await assertNoHorizontalOverflow(page);

      // A typed verse fills them.
      await selectPassage(page, "jan 3 16");
      await expectPicked(page, "JHN", 3, 16, 16);

      // Shown: the preview moves on to 3:17, the selectors keep the wall's verse.
      await page.locator('[data-role="console-show"]').click();
      await expect.poll(() => wallReference(page)).toBe("Ján 3:16 (SEB)");
      await expect(root).toHaveAttribute("data-preview-reference", "Ján 3:17 (SEB)");
      await expectPicked(page, "JHN", 3, 16, 16);
      expect(triggers).toHaveLength(1);

      // A wider end: the PREVIEW shows 16-18, the wall stays on 3:16.
      await pick(page, "end").selectOption("18");
      await expect(root).toHaveAttribute("data-preview-reference", "Ján 3:16-18 (SEB)");
      await expect(root).toHaveAttribute("data-preview-ready", "true");
      await expectPicked(page, "JHN", 3, 16, 18);
      // The end list never offers a verse before the start.
      await expect(pick(page, "end").locator('option[value="15"]')).toHaveCount(0);
      expect(triggers).toHaveLength(1);
      expect(await wallReference(page)).toBe("Ján 3:16 (SEB)");

      // ZOBRAZIŤ sends the wider passage. While its answer is on the way a
      // pick is refused (as ◀ / ▶: the show moves on from the preview when it
      // lands) and the select goes back to the verse it showed. The answer is
      // held here, so the refusal is pinned instead of left to the timing.
      let release: () => void = () => {};
      const held = new Promise<void>((resolve) => {
        release = resolve;
      });
      await page.route("**/bible/trigger-slide", async (route) => {
        await held;
        await route.continue();
      });
      await page.locator('[data-role="console-show"]').click();
      await expect(page.locator('[data-role="console-show"]')).toHaveAttribute(
        "aria-disabled",
        "true",
      );
      await pick(page, "start").selectOption("20");
      await expectPicked(page, "JHN", 3, 16, 18);
      const answered = page.waitForResponse(
        (res) => new URL(res.url()).pathname === "/bible/trigger-slide",
      );
      release();
      await (await answered).finished();
      await page.unroute("**/bible/trigger-slide");
      await expect.poll(() => wallReference(page)).toBe("Ján 3:16-18 (SEB)");
      // The server holds the verse before the page has the answer: the page
      // has it once the preview moved on past the shown passage (#1025).
      await expect(root).toHaveAttribute("data-preview-reference", "Ján 3:19 (SEB)");
      await expect(root).toHaveAttribute("data-preview-ready", "true");
      expect(triggers).toHaveLength(2);
      await expectPicked(page, "JHN", 3, 16, 18);

      // A start past the end moves the end with it.
      await pick(page, "start").selectOption("20");
      await expectPicked(page, "JHN", 3, 20, 20);
      await expect(root).toHaveAttribute("data-preview-reference", "Ján 3:20 (SEB)");

      // Another book starts at 1:1, another chapter at its verse 1.
      await pick(page, "book").selectOption("HEB");
      await expectPicked(page, "HEB", 1, 1, 1);
      await expect(root).toHaveAttribute("data-preview-reference", "Hebrejom 1:1 (SEB)");
      await pick(page, "chapter").selectOption("11");
      await expectPicked(page, "HEB", 11, 1, 1);
      await expect(root).toHaveAttribute("data-preview-reference", "Hebrejom 11:1 (SEB)");
      await expect(root).toHaveAttribute("data-preview-ready", "true");

      // Typing again: the selectors follow the field.
      await root.locator('[data-role="console-field"]').fill("mt 5,3-5");
      await expectPicked(page, "MAT", 5, 3, 5);
      expect(triggers).toHaveLength(2);
      expect(await wallReference(page)).toBe("Ján 3:16-18 (SEB)");
      await assertNoHorizontalOverflow(page);
      expect(errors).toEqual([]);
    } finally {
      await context.close();
    }
  });
}

test("a verse shown from elsewhere fills the selectors of an idle console", async ({
  browser,
  request,
}) => {
  const { context, page, errors } = await openConsole(browser, PHONE_390);
  try {
    // Companion / the AI: the legacy trigger names the book only.
    const shown = await request.post(new URL("/bible/trigger", baseURL).toString(), {
      data: {
        translation: "slk-seb",
        book: "Rimanom",
        chapter: 8,
        verseStart: 28,
        verseEnd: 29,
      },
    });
    expect(shown.ok()).toBeTruthy();
    await expect(page.locator('[data-role="console-on-air-reference"]')).toHaveText(
      "Rimanom 8:28-29",
    );
    await expectPicked(page, "ROM", 8, 28, 29);
    expect(errors).toEqual([]);
  } finally {
    await context.close();
  }
});
