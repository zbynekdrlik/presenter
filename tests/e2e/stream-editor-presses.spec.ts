/**
 * The keys that put something on the stream turn into the ones that take it off
 * (#1142). A double tap must leave on what its first tap put there; the keyboard
 * presses only what it means.
 */
import { test, expect, type Locator, type Page } from "@playwright/test";
import { attachEditorConsoleCollector, useTestServer } from "./support";
import { openScene, role, sceneRow } from "./stream-editor-support";

const app = useTestServer();
const errors: string[] = [];
/** What was put on the stream or taken off it, in the order it was sent. */
const sent: string[] = [];
let scene = 0;
let overlay = 0;
let plate = 0;

test.beforeAll(async ({ request }) => {
  const make = async (path: string, data: unknown) => {
    const made = await request.post(`${app.baseURL}/stream/api/outputs/stream/${path}`, { data });
    expect(made.ok(), `${path}: ${made.status()}`).toBeTruthy();
    return (await made.json()).id as number;
  };
  scene = await make("scenes", { name: "Dvojklik základná", kind: "base" });
  overlay = await make("scenes", { name: "Dvojklik prekryvná", kind: "overlay" });
  plate = await make("nameplates", { primaryText: "Dvojklik Menovka", secondaryText: "" });
});

test.beforeEach(async ({ page }) => {
  errors.length = 0;
  sent.length = 0;
  attachEditorConsoleCollector(page, errors);
  page.on("request", (of) => {
    if (of.method() === "PUT") sent.push(`${new URL(of.url()).pathname} ${of.postData()}`);
  });
});

test.afterEach(() => expect(errors, "console clean").toEqual([]));

async function open(page: Page, tab: "scenes" | "nameplates"): Promise<void> {
  await page.goto(`${app.baseURL}/ui/stream?tab=${tab}`);
  await page.waitForSelector('body[data-wasm-ready="true"]', { state: "attached" });
}

/** As a hand does it: the second press comes where the first one was, after the
 * key has turned. */
async function pressTwice(page: Page, key: Locator, turned: Locator): Promise<void> {
  await expect(role(page, "tap-shield")).toBeHidden();
  await key.scrollIntoViewIfNeeded();
  const box = (await key.boundingBox())!;
  const at = [box.x + box.width / 2, box.y + box.height / 2] as const;
  await page.mouse.click(...at);
  await turned.waitFor({ state: "attached" });
  await page.mouse.click(...at);
}

test("a double press on the mark of a scene leaves the scene on", async ({ page }) => {
  await open(page, "scenes");
  for (const [id, mark] of [
    [scene, "stream-activate"],
    [overlay, "stream-overlay-toggle"],
  ] as const) {
    const key = sceneRow(page, id).locator(`[data-role="${mark}"]`);
    const on = sceneRow(page, id).locator(`[data-role="${mark}"][data-state="on"]`);
    sent.length = 0;
    await pressTwice(page, key, on);
    // When the key takes presses again nothing more was sent.
    await expect(key).not.toHaveAttribute("aria-disabled", "true");
    await expect(on).toBeVisible();
    expect(sent.length, sent.join("\n")).toBe(1);
  }
  // The keyboard waits for nothing: off, on and off again.
  const toggle = sceneRow(page, overlay).locator('[data-role="stream-overlay-toggle"]');
  await toggle.focus();
  for (const state of ["off", "on", "off"]) {
    await page.keyboard.press("Space");
    await expect(toggle).toHaveAttribute("data-state", state);
  }
  await role(page, "stream-clear-base").click();
  await expect(sceneRow(page, scene)).toHaveAttribute("data-active", "false");
});

// #1214: „Žiadna“ went on the stream from its name, where the others only open.
test("only the mark of a scene changes the stream, never its name", async ({ page }) => {
  await open(page, "scenes");
  await sceneRow(page, scene).locator('[data-role="stream-activate"]').click();
  await expect(sceneRow(page, scene)).toHaveAttribute("data-active", "true");
  sent.length = 0;
  for (const name of ["Dvojklik základná", "Žiadna (priehľadné)"]) {
    await role(page, "stream-base-section").getByText(name, { exact: true }).click();
  }
  await role(page, "stream-clear-base").click();
  await expect(sceneRow(page, scene)).toHaveAttribute("data-active", "false");
  expect(sent.length, sent.join("\n")).toBe(1);
});

test("a double press on „Zobraziť“ over the picture leaves the scene on", async ({ page }) => {
  await open(page, "scenes");
  await openScene(page, scene);
  const key = role(page, "stream-scene-show");
  await expect(key).toHaveText("Zobraziť");
  await pressTwice(page, key, page.locator('[data-role="stream-scene-show"][aria-pressed="true"]'));
  await expect(key).not.toHaveAttribute("aria-disabled", "true");
  await expect(key).toHaveText("Naživo");
  expect(sent.length, sent.join("\n")).toBe(1);
  // Meant, it is taken off: a base scene by „Žiadna“, as another one would do it.
  await role(page, "stream-clear-base").click();
  await expect(key).toHaveText("Zobraziť");
});

test("a double press on „Zobraziť“ of a plate leaves the plate on", async ({ page }) => {
  await open(page, "nameplates");
  const row = page.locator(`[data-role="stream-nameplate"][data-nameplate-id="${plate}"]`);
  const off = row.locator('[data-role="stream-nameplate-hide"]');
  await pressTwice(page, row.locator('[data-role="stream-nameplate-show"]'), off);
  await expect(off).not.toHaveAttribute("aria-disabled", "true");
  await expect(off).toHaveText("Naživo");
  expect(sent.length, sent.join("\n")).toBe(1);
  await off.click();
  await expect(off).toHaveCount(0);
});
