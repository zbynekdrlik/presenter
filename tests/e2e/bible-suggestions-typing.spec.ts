/**
 * #1024 (owner 2.12.2026): "Návrhy AI" must stay visible while the operator
 * types a verse — that is exactly when he needs the hint. The suggestion list
 * is served by routing `GET /bible/suggestions` (the console reads it on every
 * connect), so no mic and no fake Soniox are needed here; the hearing itself
 * is pinned by `bible-suggestions.spec.ts`. A tap with text in the field still
 * only PREVIEWS; only ZOBRAZIŤ sends. Phone and desktop.
 *
 * #1043: the cards show only while THIS operator's "AI tipy" switch is on
 * (off by default), so each page switches it on first through the real
 * switch; a card heard more than 30 min ago folds under "Staršie návrhy".
 */
import {
  test,
  expect,
  type Browser,
  type BrowserContextOptions,
  type Request,
} from "@playwright/test";
import {
  attachConsoleErrorCollector,
  deriveTestConfig,
  PHONE_390,
  refreshDevData,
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
  const prefs = await request.put(new URL("/bible/preferences", baseURL).toString(), {
    data: { mainTranslation: "slk-seb", characterLimit: 320 },
  });
  expect(prefs.ok()).toBeTruthy();
  const cleared = await request.post(new URL("/bible/clear", baseURL).toString(), { data: {} });
  expect(cleared.ok()).toBeTruthy();
});

/** One card "Ján 3:16" the way the server lists it (`SuggestionDto`). */
function suggestion(minutesAgo = 0): Record<string, unknown> {
  const now = new Date(Date.now() - minutesAgo * 60_000);
  return {
    id: 1,
    bookCode: "JHN",
    bookNumber: 43,
    book: "Ján",
    chapter: 3,
    verseStart: 16,
    verseEnd: 16,
    label: "Ján 3:16",
    text: "Lebo tak Boh miloval svet",
    translationCode: "slk-seb",
    confidence: "medium",
    heard: "Turn with me to John three sixteen.",
    micIds: ["guest"],
    micLabel: "guest",
    language: "en",
    numberingMayDiffer: false,
    alreadyShown: false,
    detectedAt: now.toISOString(),
    expiresAt: new Date(now.getTime() + 3 * 3_600_000).toISOString(),
    speaker: "guest",
  };
}

/** A second card heard 40 min ago: "Rimanom 8:28". */
function olderSuggestion(): Record<string, unknown> {
  return {
    ...suggestion(40),
    id: 2,
    bookCode: "ROM",
    bookNumber: 45,
    book: "Rimanom",
    chapter: 8,
    verseStart: 28,
    verseEnd: 28,
    label: "Rimanom 8:28",
    text: "Vieme, že tým, čo milujú Boha, všetko slúži na dobré",
    speaker: "interpreter",
  };
}

const DESKTOP = { viewport: { width: 1280, height: 800 } };

async function openConsole(browser: Browser, profile: BrowserContextOptions) {
  const context = await browser.newContext({ ...profile, baseURL });
  const page = await context.newPage();
  const errors: string[] = [];
  attachConsoleErrorCollector(page, errors);
  await page.route(
    (url) => url.pathname === "/bible/suggestions",
    (route) => route.fulfill({ json: [suggestion(), olderSuggestion()] }),
  );
  await page.goto("/ui/operator/bible");
  await page.waitForSelector('body[data-wasm-ready="true"]', { timeout: 30_000 });
  await expect(page.locator('[data-role="bible-console"]')).toHaveAttribute(
    "data-books-translation",
    "slk-seb",
  );
  // #1043: this operator's switch starts off — no card until it is on.
  const tips = page.locator('[data-role="console-ai-tips"]');
  await expect(tips).toHaveAttribute("data-state", "off");
  await expect(page.locator('[data-role="console-suggestion"]')).toHaveCount(0);
  await tips.click();
  await expect(tips).toHaveAttribute("data-state", "on");
  return { context, page, errors };
}

for (const [name, profile] of [
  ["phone 390", PHONE_390],
  ["desktop 1280", DESKTOP],
] as const) {
  test(`${name}: Návrhy AI stay while the field has text; a tap previews, only Zobraziť shows`, async ({
    browser,
    request,
  }) => {
    const { context, page, errors } = await openConsole(browser, profile);
    try {
      const section = page.locator('[data-role="console-suggested"]');
      const card = page.locator('[data-role="console-suggestion"]').first();
      await expect(section).toBeVisible();
      await expect(card.locator(".console-row__label")).toHaveText("Ján 3:16");
      const triggers: Request[] = [];
      page.on("request", (req) => {
        if (req.method() === "POST" && new URL(req.url()).pathname.startsWith("/bible/trigger")) {
          triggers.push(req);
        }
      });

      // The operator starts typing another verse: the hint stays.
      const root = page.locator('[data-role="bible-console"]');
      const field = root.locator('[data-role="console-field"]');
      await field.fill("zid 11");
      await expect(root).toHaveAttribute("data-preview-ready", "true");
      await expect(root).toHaveAttribute("data-preview-reference", /^Hebrejom 11:1/);
      await expect(section).toBeVisible();
      await expect(section).toContainText("Návrhy AI");
      await expect(card).toBeVisible();
      await field.fill("zid 11 1");
      await expect(section).toBeVisible();

      // A tap previews the suggestion, the typed text stays, nothing is sent.
      await card.click();
      await expect(root).toHaveAttribute("data-preview-reference", "Ján 3:16 (SEB)");
      await expect(root).toHaveAttribute("data-preview-ready", "true");
      await expect(card).toHaveAttribute("aria-pressed", "true");
      await expect(field).toHaveValue("zid 11 1");
      expect(triggers).toHaveLength(0);

      // Only ZOBRAZIŤ sends it.
      await page.locator('[data-role="console-show"]').click();
      await expect
        .poll(async () => {
          const slide = await (
            await request.get(new URL("/bible/active-slide", baseURL).toString())
          ).json();
          return slide?.mainReference ?? null;
        })
        .toBe("Ján 3:16 (SEB)");
      expect(triggers).toHaveLength(1);
      expect(errors).toEqual([]);
    } finally {
      await context.close();
    }
  });
}

test("desktop: a card heard over 30 min ago folds under Staršie návrhy, the switch stays per browser", async ({
  browser,
  request,
}) => {
  const { context, page, errors } = await openConsole(browser, DESKTOP);
  try {
    const recent = page.locator('[data-role="console-suggested"] > [data-role="console-suggestion"]');
    await expect(recent).toHaveCount(1);
    await expect(recent.locator('[data-role="console-suggestion-source"]')).toHaveText("hosť");
    await expect(recent.locator('[data-role="console-suggestion-text"]')).toHaveText(
      "Lebo tak Boh miloval svet",
    );
    const older = page.locator('[data-role="console-suggested-older"]');
    await expect(older.locator("summary")).toHaveText("Staršie návrhy (1)");
    const folded = older.locator('[data-role="console-suggestion"]');
    await expect(folded).toBeHidden();
    await older.locator("summary").click();
    await expect(folded).toBeVisible();
    await expect(folded.locator(".console-row__label")).toHaveText("Rimanom 8:28");
    await expect(folded.locator('[data-role="console-suggestion-source"]')).toHaveText("tlmočník");
    await expect(folded.locator('[data-role="console-suggestion-when"]')).toHaveText("pred 40 min");

    // Another browser is another operator: its switch is still off.
    const other = await openSecond(browser, errors);
    try {
      await expect(other.locator('[data-role="console-ai-tips"]')).toHaveAttribute("data-state", "off");
      await expect(other.locator('[data-role="console-suggestion"]')).toHaveCount(0);
    } finally {
      await other.context().close();
    }
    const demand = await (await request.get(new URL("/bible/suggestions/tips", baseURL).toString())).json();
    expect(demand.tipsOperators.length).toBeGreaterThanOrEqual(1);
    expect(errors).toEqual([]);
  } finally {
    await context.close();
  }
});

/** A second operator's browser on the same console, switch untouched. */
async function openSecond(browser: Browser, errors: string[]) {
  const context = await browser.newContext({ ...DESKTOP, baseURL });
  const page = await context.newPage();
  attachConsoleErrorCollector(page, errors);
  await page.route(
    (url) => url.pathname === "/bible/suggestions",
    (route) => route.fulfill({ json: [suggestion()] }),
  );
  await page.goto("/ui/operator/bible");
  await page.waitForSelector('body[data-wasm-ready="true"]', { timeout: 30_000 });
  return page;
}
