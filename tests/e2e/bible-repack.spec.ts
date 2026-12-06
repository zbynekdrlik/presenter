/**
 * #1039 — after a save that CHANGED the Bible character limit, the Settings
 * tab offers "Použiť aj na prezentácie (N)"; the button re-packs the saved
 * Bible presentations to the new limit (archived ones and sermons are left
 * alone, the words never change).
 *
 * Like an operator: a presentation holds three one-verse slides of one
 * passage. Saving the same limit offers nothing; raising the limit offers
 * the button, a click joins the three verses into one slide (Pripravené tab
 * shows "1 snímka", the server holds one slide with all three lines).
 */

import { test, expect, type Page } from "@playwright/test";
import {
  deriveTestConfig,
  refreshDevData,
  startTestServer,
  stopServer,
  type ServerHandle,
} from "./support";

test.describe.configure({ timeout: 180_000 });

let server: ServerHandle | undefined;
let baseURL = "";

const REFERENCE = "Ján 3:1-3 (SEB)";
const VERSES = ["1. Prvý verš.", "2. Druhý verš.", "3. Tretí verš."];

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

async function api(
  path: string,
  method: string,
  body?: unknown,
): Promise<Response> {
  const response = await fetch(new URL(path, baseURL), {
    method,
    headers: { "content-type": "application/json" },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  expect(response.ok, `${method} ${path} → ${response.status}`).toBe(true);
  return response;
}

async function setCharacterLimit(limit: number): Promise<void> {
  await api("/bible/preferences", "PUT", { characterLimit: limit });
}

/** A presentation with one slide per verse of one passage; its id. */
async function seedPresentation(name: string): Promise<string> {
  const created = await (
    await api("/bible/presentations", "POST", { name })
  ).json();
  await api(`/bible/presentations/${created.id}/append`, "POST", {
    slides: VERSES.map((main) => ({
      bibleMain: main,
      bibleTranslation: "",
      bibleMainReference: REFERENCE,
    })),
  });
  return created.id as string;
}

async function slideMains(id: string): Promise<string[]> {
  const detail = await (await api(`/bible/presentations/${id}`, "GET")).json();
  return detail.slides.map((slide: { bibleMain: string }) => slide.bibleMain);
}

/** Plain (non-sermon) active presentations: what the button counts. */
async function plainPresentationCount(): Promise<number> {
  const list = await (await api("/bible/presentations", "GET")).json();
  return list.filter((p: { sermonDate?: string }) => !p.sermonDate).length;
}

function collectConsoleMessages(page: Page): string[] {
  const messages: string[] = [];
  page.on("console", (msg) => {
    if (msg.type() !== "error" && msg.type() !== "warning") return;
    if (msg.text().includes("crbug.com/981419")) return;
    messages.push(`[${msg.type()}] ${msg.text()}`);
  });
  page.on("pageerror", (err) => {
    messages.push(`[pageerror] ${err.message}`);
  });
  return messages;
}

async function openSettings(page: Page): Promise<void> {
  await page.goto(new URL("/ui/operator/bible", baseURL).toString(), {
    waitUntil: "domcontentloaded",
  });
  await page.waitForSelector('body[data-wasm-ready="true"]', {
    timeout: 30_000,
  });
  await page.locator('[data-role="bible-tab"][data-tab="settings"]').click();
}

/** Save `limit` and wait until the save task has FINISHED (`data-saves`
 * counts finished saves, after the re-pack offer is decided). */
async function saveLimit(page: Page, limit: number): Promise<void> {
  const group = page.locator('[data-bible-panel="settings"] [data-saves]');
  const before = Number(await group.getAttribute("data-saves"));
  const field = page.locator('[data-role="char-limit"]');
  await field.fill(String(limit));
  await field.dispatchEvent("change");
  await page.locator('[data-role="save-preferences"]').click();
  await expect(group).toHaveAttribute("data-saves", String(before + 1));
  await expect(page.locator('[data-role="toast"]')).toContainText(
    "Nastavenie uložené",
  );
}

test("a changed character limit can be applied to the saved presentations", async ({
  page,
}) => {
  const messages = collectConsoleMessages(page);
  await setCharacterLimit(40);
  const id = await seedPresentation("Re-pack E2E");
  const repack = page.locator('[data-role="repack-presentations"]');

  await openSettings(page);
  await expect(page.locator('[data-role="char-limit"]')).toHaveValue("40");

  // The same limit again: nothing to apply, no button.
  await saveLimit(page, 40);
  await expect(repack).toHaveCount(0);

  // A new limit: the button names how many presentations it covers.
  await saveLimit(page, 200);
  const count = await plainPresentationCount();
  await expect(repack).toHaveText(`Použiť aj na prezentácie (${count})`);
  expect(await slideMains(id)).toEqual(VERSES);

  // A limit typed but not saved: the button still applies the SAVED one.
  const field = page.locator('[data-role="char-limit"]');
  await field.fill("30");
  await field.dispatchEvent("change");
  await repack.click();

  await expect(page.locator('[data-role="toast"]')).toContainText(
    "Prezentácie upravené na limit 200: zmenené",
  );
  await expect(repack).toHaveCount(0);
  expect(await slideMains(id)).toEqual([VERSES.join("\n")]);

  await page.locator('[data-role="bible-tab"][data-tab="prepared"]').click();
  const card = page.locator(
    `[data-role="presentation-card"][data-presentation-id="${id}"]`,
  );
  await expect(card).toContainText("1 snímka");

  await setCharacterLimit(320);
  expect(messages).toEqual([]);
});
