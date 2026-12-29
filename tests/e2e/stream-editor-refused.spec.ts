/**
 * The stream editor when the server refuses (#1142): it does not claim a change the output did not
 * get.
 */
import { test, expect } from "@playwright/test";
import { attachEditorConsoleCollector, useTestServer } from "./support";

test.describe.configure({ timeout: 180_000 });

const app = useTestServer();

/** The browser itself writes a refused request to the console; nothing else may. */
const REFUSED = /Failed to load resource: the server responded with a status of 500/;

test("a layer of name plates that did not go on is not said to be ready", async ({ page }) => {
  const consoleMessages: string[] = [];
  attachEditorConsoleCollector(page, consoleMessages);
  const api = `${app.baseURL}/stream/api/outputs`;
  const made = await page.request.post(api, { data: { slug: "bez-vrstvy", name: "Bez vrstvy" } });
  expect(made.ok()).toBe(true);
  await page.goto(`${app.baseURL}/ui/stream?output=bez-vrstvy&tab=nameplates`);
  await page.waitForSelector('body[data-wasm-ready="true"]', { timeout: 30_000 });

  await page.route("**/overlays/*", (route) =>
    route.fulfill({ status: 500, json: { message: "disk je plný" } }),
  );
  await page.locator('[data-role="stream-nameplate-create-layer"]').click();
  const toast = page.locator('[data-role="toast"]');
  await expect(toast).toContainText("disk je plný");
  await expect(toast).toHaveAttribute("data-variant", "error");
  const scenes = (await (await page.request.get(`${api}/bez-vrstvy/def`)).json()).scenes;
  expect(scenes.map((scene: { name: string; isActive: boolean }) => [scene.name, scene.isActive])).toEqual([
    ["Menovky", false],
  ]);

  expect(consoleMessages.filter((message) => !REFUSED.test(message))).toEqual([]);
});
