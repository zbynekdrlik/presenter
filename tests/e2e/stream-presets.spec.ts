import { test, expect, type APIRequestContext, type Page } from "@playwright/test";
import {
  attachEditorConsoleCollector,
  deriveTestConfig,
  refreshDevData,
  startTestServer,
  stopServer,
  type ServerHandle,
} from "./support";

// #1022 composition presets through the real editor (`/ui/stream`): a new
// preset LINKS every scene of the one it is made from (an improvement in the
// owner shows in the linked preset), „Upraviť samostatne“ forks one scene into
// an own copy (editing it leaves the owner alone), and „Prepnúť všetky
// výstupy“ changes the scene on EVERY output's OBS page. Creating a preset
// puts nothing on air.

let serverHandle: ServerHandle | undefined;
let baseURL: string;

type Preset = { id: number; name: string; isActive: boolean };
type Scene = {
  id: number;
  name: string;
  kind: string;
  sharedFrom?: { id: number; name: string };
  forkedFromSceneId?: number;
};
type Def = { activeSceneId: number | null; presetId?: number; scenes: Scene[] };

const PRE = "e2e1022-pre";
const POST = "e2e1022-post";

test.describe.configure({ timeout: 180_000 });

test.beforeAll(async ({}, testInfo) => {
  const config = deriveTestConfig(testInfo);
  baseURL = config.baseURL;
  await refreshDevData(config.dbUrl);
  serverHandle = await startTestServer(config.port, config.dbUrl, config.oscPort);
});

test.afterAll(async ({ request }) => {
  // Leave the default preset on air for any spec that shares this DB.
  if (serverHandle) {
    const presets = await listPresets(request);
    const first = presets.find((p) => p.name === "Predvolený");
    if (first) await request.post(`${baseURL}/stream/api/presets/${first.id}/switch`);
  }
  await stopServer(serverHandle);
  serverHandle = undefined;
});

async function listPresets(request: APIRequestContext): Promise<Preset[]> {
  const res = await request.get(`${baseURL}/stream/api/presets`);
  expect(res.ok()).toBeTruthy();
  return (await res.json()) as Preset[];
}

async function def(request: APIRequestContext, slug: string, preset?: number): Promise<Def> {
  const query = preset === undefined ? "" : `?preset=${preset}`;
  const res = await request.get(`${baseURL}/stream/api/outputs/${slug}/def${query}`);
  expect(res.ok()).toBeTruthy();
  return (await res.json()) as Def;
}

async function post(request: APIRequestContext, path: string, data: unknown) {
  const res = await request.post(`${baseURL}${path}`, { data });
  expect(res.ok(), `${path} → ${res.status()}`).toBeTruthy();
  return res.json();
}

/** An output with one base scene (one colour element) on air. */
async function seedOutput(request: APIRequestContext, slug: string, scene: string) {
  await post(request, "/stream/api/outputs", { slug, name: slug });
  const created = (await post(request, `/stream/api/outputs/${slug}/scenes`, {
    name: scene,
    kind: "base",
  })) as Scene;
  await post(request, `/stream/api/scenes/${created.id}/elements`, {
    kind: "color",
    color: "#336699",
    opacity: 1,
    frame: { xPct: 0, yPct: 0, wPct: 100, hPct: 100 },
  });
  const put = await request.put(`${baseURL}/stream/api/outputs/${slug}/active-scene`, {
    data: { sceneId: created.id },
  });
  expect(put.ok()).toBeTruthy();
  return created.id;
}

async function openEditor(page: Page, slug: string) {
  await page.goto(`${baseURL}/ui/stream?output=${slug}&tab=scenes`);
  await page.waitForSelector('body[data-wasm-ready="true"]', { timeout: 30_000 });
  await page.waitForSelector('[data-role="stream-preset-bar"]', { timeout: 30_000 });
}

async function openOutput(page: Page, slug: string) {
  await page.goto(`${baseURL}/stream/${slug}`);
  await page.waitForSelector('body[data-wasm-ready="true"]', { timeout: 30_000 });
  await page.waitForSelector('[data-role="stream-canvas"]', { timeout: 10_000 });
}

function card(page: Page, id: number) {
  return page.locator(`[data-role="stream-editor"] [data-role="stream-scene"][data-scene-id="${id}"]`);
}

function selectedPresetText(page: Page) {
  return page.locator('[data-role="stream-preset-select"] option:checked');
}

async function renameScene(page: Page, id: number, name: string) {
  await card(page, id).locator('[data-role="stream-scene-rename"]').click();
  await card(page, id).locator('[data-role="stream-scene-name-input"]').fill(name);
  await card(page, id).locator('[data-role="stream-scene-rename-save"]').click();
  await expect(card(page, id).locator('[data-role="stream-scene-name"]')).toHaveText(name);
}

test("a preset links scenes, a fork is independent, a switch changes every output", async ({
  page,
  context,
  request,
}) => {
  const errors: string[] = [];
  attachEditorConsoleCollector(page, errors);
  const preScene = await seedOutput(request, PRE, "Úvod pre");
  const postScene = await seedOutput(request, POST, "Záver post");
  const before = await listPresets(request);
  const owner = before.find((p) => p.isActive);
  expect(owner?.name).toBe("Predvolený");

  // The OBS pages show the owner's scenes.
  const prePage = await context.newPage();
  const postPage = await context.newPage();
  attachEditorConsoleCollector(prePage, errors);
  attachEditorConsoleCollector(postPage, errors);
  await openOutput(prePage, PRE);
  await openOutput(postPage, POST);
  await expect(prePage.locator(`[data-role="stream-scene"][data-scene-id="${preScene}"]`)).toHaveCount(1);
  await expect(postPage.locator(`[data-role="stream-scene"][data-scene-id="${postScene}"]`)).toHaveCount(1);

  // --- New preset from the live one: every scene linked, nothing on air. ---
  await openEditor(page, PRE);
  await expect(selectedPresetText(page)).toHaveText("Predvolený (naživo)");
  await expect(page.locator('[data-role="stream-preset-state"]')).toHaveAttribute("data-live", "true");
  await page.locator('[data-role="stream-preset-new"]').click();
  await page.locator('[data-role="stream-preset-name"]').fill("Koncert");
  await page.locator('[data-role="stream-preset-name-save"]').click();
  await expect(selectedPresetText(page)).toHaveText("Koncert");
  await expect(page.locator('[data-role="stream-preset-state"]')).toHaveAttribute("data-live", "false");
  const koncert = (await listPresets(request)).find((p) => p.name === "Koncert");
  expect(koncert?.isActive).toBe(false);
  expect((await listPresets(request)).find((p) => p.isActive)?.id).toBe(owner!.id);
  expect((await def(request, PRE)).activeSceneId).toBe(preScene);

  // The copy shows the same scene, linked and read-only, and it cannot go on air.
  const linked = card(page, preScene);
  await expect(linked.locator('[data-role="stream-scene-shared"]')).toHaveText("zdieľaná z Predvolený");
  await expect(linked.locator('[data-role="stream-scene-rename"]')).toHaveCount(0);
  await expect(linked.locator('[data-role="stream-scene-edit"]')).toHaveCount(0);
  await expect(linked.locator('[data-role="stream-activate"]')).toBeDisabled();
  expect((await def(request, PRE, koncert!.id)).scenes.map((s) => s.id)).toEqual([preScene]);

  // --- Improve the scene in its owner: the linked preset shows it. ---
  await page.locator('[data-role="stream-preset-select"]').selectOption(String(owner!.id));
  await expect(card(page, preScene).locator('[data-role="stream-scene-shared"]')).toHaveCount(0);
  await renameScene(page, preScene, "Úvod pre v2");
  await page.locator('[data-role="stream-preset-select"]').selectOption(String(koncert!.id));
  await expect(card(page, preScene).locator('[data-role="stream-scene-name"]')).toHaveText("Úvod pre v2");
  await expect(card(page, preScene).locator('[data-role="stream-scene-shared"]')).toHaveCount(1);

  // --- „Upraviť samostatne“: an own copy; editing it leaves the owner alone. ---
  await card(page, preScene).locator('[data-role="stream-scene-fork"]').click();
  await expect
    .poll(async () => (await def(request, PRE, koncert!.id)).scenes[0]?.forkedFromSceneId)
    .toBe(preScene);
  const preCopy = (await def(request, PRE, koncert!.id)).scenes[0].id;
  await expect(card(page, preCopy).locator('[data-role="stream-scene-reshare"]')).toHaveCount(1);
  await expect(card(page, preCopy).locator('[data-role="stream-scene-shared"]')).toHaveCount(0);
  await renameScene(page, preCopy, "Úvod koncert");
  expect((await def(request, PRE)).scenes.map((s) => s.name)).toEqual(["Úvod pre v2"]);
  expect((await def(request, PRE, koncert!.id)).scenes.map((s) => s.name)).toEqual(["Úvod koncert"]);
  // Nothing on air changed.
  await expect(prePage.locator(`[data-role="stream-scene"][data-scene-id="${preScene}"]`)).toHaveCount(1);

  // The post output too gets an own copy in the concert preset.
  await page.locator('[data-role="stream-output-select"]').selectOption(POST);
  await expect(card(page, postScene).locator('[data-role="stream-scene-shared"]')).toHaveCount(1);
  await card(page, postScene).locator('[data-role="stream-scene-fork"]').click();
  await expect
    .poll(async () => (await def(request, POST, koncert!.id)).scenes[0]?.forkedFromSceneId)
    .toBe(postScene);
  const postCopy = (await def(request, POST, koncert!.id)).scenes[0].id;
  await expect(card(page, postCopy)).toHaveCount(1);

  // --- Switch: EVERY output's OBS page shows the concert preset's scene. ---
  let asked = "";
  page.once("dialog", (dialog) => {
    asked = dialog.message();
    void dialog.accept();
  });
  await page.locator('[data-role="stream-preset-switch"]').click();
  await expect.poll(() => asked).toContain("Koncert");
  await expect(page.locator('[data-role="stream-preset-state"]')).toHaveAttribute("data-live", "true");
  await expect(selectedPresetText(page)).toHaveText("Koncert (naživo)");
  expect((await listPresets(request)).find((p) => p.isActive)?.id).toBe(koncert!.id);
  await expect(prePage.locator(`[data-role="stream-scene"][data-scene-id="${preCopy}"]`)).toHaveCount(1, {
    timeout: 15_000,
  });
  await expect(prePage.locator(`[data-role="stream-scene"][data-scene-id="${preScene}"]`)).toHaveCount(0);
  await expect(postPage.locator(`[data-role="stream-scene"][data-scene-id="${postCopy}"]`)).toHaveCount(1, {
    timeout: 15_000,
  });
  await expect(postPage.locator(`[data-role="stream-scene"][data-scene-id="${postScene}"]`)).toHaveCount(0);
  // The live preset's scenes can go on air from the editor again.
  await expect(card(page, postCopy).locator('[data-role="stream-activate"]')).toBeEnabled();
  // The active preset cannot be deleted.
  await expect(page.locator('[data-role="stream-preset-delete"]')).toBeDisabled();

  expect(errors).toEqual([]);
});
