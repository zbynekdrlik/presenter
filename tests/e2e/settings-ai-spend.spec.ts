import { test, expect } from "@playwright/test";
import {
  deriveTestConfig,
  refreshDevData,
  startTestServer,
  stopServer,
  type ServerHandle,
} from "./support";

// #1137 — Settings → „Náklady AI": what the AI cost by month and purpose, SNV
// beside PP. The sums themselves are tested on the server (ai_spend/tests.rs);
// here the answer is given, so both sites and the development can be shown.

test.describe.configure({ timeout: 180_000 });

let server: ServerHandle | undefined;
let baseURL = "";

test.beforeAll(async ({}, testInfo) => {
  const cfg = deriveTestConfig(testInfo);
  baseURL = cfg.baseURL;
  await refreshDevData(cfg.dbUrl);
  server = await startTestServer(cfg.port, cfg.dbUrl, cfg.oscPort);
});

test.afterAll(async () => {
  await stopServer(server);
  server = undefined;
});

const row = (month: string, purpose: string, calls: number, usd: number) => ({
  month,
  purpose,
  calls,
  usd,
});

test("the costs stand by purpose, SNV beside PP, on a phone", async ({
  page,
}) => {
  const consoleMessages: string[] = [];
  page.on("console", (m) => {
    if (m.type() === "error" || m.type() === "warning")
      consoleMessages.push(m.text());
  });
  await page.setViewportSize({ width: 360, height: 740 });
  await page.route("**/ai/spend", (route) =>
    route.fulfill({
      json: {
        here: {
          site: "SNV",
          keyMonthUsd: null,
          rows: [
            row("2026-12", "bible_thing_article", 4, 0.31),
            row("2026-12", "deploy_check", 3, 0.002),
            row("2026-11", "chat", 1, 0.05),
          ],
        },
        other: {
          site: "PP",
          keyMonthUsd: null,
          lacksVoice: true,
          rows: [row("2026-12", "talk_summary", 2, 1.2)],
        },
        development: { site: "DEV", keyMonthUsd: 0.75, lacksVoice: true, rows: [] },
      },
    }),
  );
  await page.goto(new URL("/ui/settings", baseURL).toString());
  const card = page.locator('[data-role="ai-spend-card"]');
  const months = card.locator('[data-role="ai-spend-month"]');
  await expect(months).toHaveCount(2, { timeout: 60_000 });
  await expect(months.first().locator("thead")).toContainText("december 2026");
  const things = card.locator('[data-purpose="Miesta a veci"] td');
  await expect(things.nth(0)).toHaveText("0,31 $4×");
  await expect(things.nth(1)).toHaveText("");
  await expect(
    card.locator('[data-purpose="Spracovanie kázní"] td').nth(1),
  ).toHaveText("1,20 $2×");
  await expect(
    months.first().locator('[data-role="ai-spend-total"] td').first(),
  ).toHaveText("0,31 $7×");
  // What could not be read is said beside the sum in which it is missing.
  await expect(card.locator('[data-role="ai-spend-development"]')).toHaveText(
    "Vývoj a skúšanie tento mesiac: 0,75 $ bez cien prepisu a čítania nahlas, tie sa teraz nedajú načítať.",
  );
  await expect(card.locator('[data-role="ai-spend-lacks"]')).toHaveText([
    "V súčte za PP chýbajú najnovšie ceny prepisu a čítania nahlas, teraz sa nedajú načítať.",
  ]);
  await expect(card.locator('[data-role="ai-spend-missing"]')).toHaveCount(0);
  const wider = await card.evaluate((el) => el.scrollWidth - el.clientWidth);
  expect(wider).toBeLessThanOrEqual(0);
  expect(consoleMessages).toEqual([]);
});

test("a server without a paid call says so", async ({ page }) => {
  const consoleMessages: string[] = [];
  page.on("console", (m) => {
    if (m.type() === "error" || m.type() === "warning")
      consoleMessages.push(m.text());
  });
  await page.goto(new URL("/ui/settings", baseURL).toString());
  await expect(page.locator('[data-role="ai-spend-card"]')).toContainText(
    "Zatiaľ žiadne platené volanie.",
    { timeout: 60_000 },
  );
  expect(consoleMessages).toEqual([]);
});
