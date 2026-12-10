import fs from "node:fs";
import path from "node:path";
import { test, expect, type Page } from "@playwright/test";
import {
  attachEditorConsoleCollector,
  deriveTestConfig,
  refreshDevData,
  REPO_ROOT,
  startTestServer,
  stopServer,
  type ServerHandle,
} from "./support";

// #1071 (owner 10.12.2026): "isiel som editovat nejaku scenu tak mi ju v
// preview neukazalo, ale menovku tam ukazalo". The editor preview forced the
// edited scene through `scene=` as a BASE only, so an OVERLAY scene that is off
// air rendered nothing while the overlay on air (the nameplate) still showed.
// Also: every uploaded graphic can be downloaded from the editor's image list,
// as the original file under its uploaded name.

let serverHandle: ServerHandle | undefined;
let baseURL: string;

const PNG_FIXTURE = path.join(REPO_ROOT, "tests", "e2e", "fixtures", "stream-asset-1x1.png");
const UPLOAD_NAME = "Účet banky 1071.png";

test.describe.configure({ timeout: 180_000 });

test.beforeAll(async ({}, testInfo) => {
  const config = deriveTestConfig(testInfo);
  baseURL = config.baseURL;
  await refreshDevData(config.dbUrl);
  serverHandle = await startTestServer(config.port, config.dbUrl, config.oscPort);
});

test.afterAll(async () => {
  await stopServer(serverHandle);
  serverHandle = undefined;
});

function api(p: string): string {
  return new URL(p, baseURL).toString();
}

async function uploadAsset(page: Page): Promise<number> {
  const res = await page.request.post(api("/stream/assets"), {
    multipart: {
      file: { name: UPLOAD_NAME, mimeType: "image/png", buffer: fs.readFileSync(PNG_FIXTURE) },
    },
    timeout: 30_000,
  });
  expect(res.ok(), "asset upload").toBeTruthy();
  return ((await res.json()) as { id: number }).id;
}

async function createScene(page: Page, name: string, kind: "base" | "overlay"): Promise<number> {
  const res = await page.request.post(api("/stream/api/outputs/stream/scenes"), {
    data: { name, kind },
    timeout: 30_000,
  });
  expect(res.ok(), `create ${kind} scene`).toBeTruthy();
  return ((await res.json()) as { id: number }).id;
}

async function addElement(page: Page, sceneId: number, props: object): Promise<number> {
  const res = await page.request.post(api(`/stream/api/scenes/${sceneId}/elements`), {
    data: props,
    timeout: 30_000,
  });
  expect(res.ok(), "seed element").toBeTruthy();
  return ((await res.json()) as { id: number }).id;
}

/** The SNV shape: an image-only overlay scene OFF air + another overlay ON air. */
async function seedOverlays(page: Page, assetId: number) {
  const imageOverlay = await createScene(page, "P1071_ucet", "overlay");
  await addElement(page, imageOverlay, {
    kind: "image",
    asset_id: assetId,
    fit: "contain",
    frame: { xPct: 0, yPct: 0, wPct: 100, hPct: 100 },
    opacity: 1.0,
  });
  const liveOverlay = await createScene(page, "P1071_live", "overlay");
  await addElement(page, liveOverlay, {
    kind: "color",
    color: "#112233",
    opacity: 1.0,
    frame: { xPct: 5, yPct: 70, wPct: 40, hPct: 15 },
  });
  const on = await page.request.put(api(`/stream/api/outputs/stream/overlays/${liveOverlay}`), {
    data: { active: true },
    timeout: 30_000,
  });
  expect(on.ok(), "activate the live overlay").toBeTruthy();
  return { imageOverlay, liveOverlay };
}

async function openEditor(page: Page) {
  await page.goto(`${baseURL}/ui/stream?tab=scenes&output=stream`);
  await page.waitForSelector('body[data-wasm-ready="true"]', { timeout: 30_000 });
  await page.waitForSelector('[data-role="stream-editor"]', { timeout: 30_000 });
}

async function editScene(page: Page, sceneId: number) {
  await page
    .locator(`[data-role="stream-scene"][data-scene-id="${sceneId}"] [data-role="stream-scene-edit"]`)
    .click();
  await page.waitForSelector('[data-role="stream-element-panel"]', { timeout: 15_000 });
}

test("the preview shows an off-air overlay scene being edited", async ({ page }) => {
  const errors: string[] = [];
  attachEditorConsoleCollector(page, errors);
  const assetId = await uploadAsset(page);
  const { imageOverlay, liveOverlay } = await seedOverlays(page, assetId);

  await openEditor(page);
  await editScene(page, imageOverlay);

  const frameEl = page.locator('[data-role="stream-preview-frame"]');
  await expect
    .poll(async () => (await frameEl.getAttribute("src")) ?? "")
    .toContain(`preview=1&scene=${imageOverlay}`);

  const frame = page.frameLocator('[data-role="stream-preview-frame"]');
  // Settle: the overlay on air renders on the old code too (the owner saw
  // his nameplate), so the assertion below fails on the bug, not a timeout.
  await expect(
    frame.locator(`[data-role="stream-scene"][data-scene-id="${liveOverlay}"]`),
  ).toHaveCount(1, { timeout: 20_000 });

  // The edited scene IS in the preview, with its image, on top.
  const edited = frame.locator(`[data-role="stream-scene"][data-scene-id="${imageOverlay}"]`);
  await expect(edited).toHaveCount(1, { timeout: 5_000 });
  await expect(edited.locator(`img[src*="/stream/assets/${assetId}"]`)).toBeVisible();
  const order = await frame
    .locator('[data-role="stream-scene"]')
    .evaluateAll((els) => els.map((e) => e.getAttribute("data-scene-id")));
  expect(order[order.length - 1], "the edited overlay is the top layer").toBe(String(imageOverlay));

  // The real output (no preview) is untouched: the off-air overlay stays off.
  const output = await page.context().newPage();
  attachEditorConsoleCollector(output, errors);
  await output.goto(`${baseURL}/stream/stream`);
  await expect(
    output.locator(`[data-role="stream-scene"][data-scene-id="${liveOverlay}"]`),
  ).toHaveCount(1, { timeout: 20_000 });
  await expect(
    output.locator(`[data-role="stream-scene"][data-scene-id="${imageOverlay}"]`),
  ).toHaveCount(0);
  await output.close();

  expect(errors, "editor + iframe console must be clean").toEqual([]);
});

test("an uploaded graphic downloads as the original file under its name", async ({ page }) => {
  const errors: string[] = [];
  attachEditorConsoleCollector(page, errors);
  const assetId = await uploadAsset(page);
  const sceneId = await createScene(page, "P1071_download", "base");
  const elementId = await addElement(page, sceneId, {
    kind: "image",
    asset_id: assetId,
    fit: "contain",
    frame: { xPct: 10, yPct: 10, wPct: 30, hPct: 30 },
    opacity: 1.0,
  });

  await openEditor(page);
  await editScene(page, sceneId);
  await page
    .locator(`[data-role="stream-element"][data-element-id="${elementId}"] [data-role="stream-element-select"]`)
    .click();
  await page.locator('[data-role="stream-asset-pick"]').click();
  const item = page.locator(`[data-role="stream-asset-item"][data-asset-id="${assetId}"]`);
  await expect(item).toHaveCount(1, { timeout: 15_000 });

  const link = item.locator('[data-role="stream-asset-download"]');
  await expect(link).toHaveAttribute("href", `/stream/assets/${assetId}/download`);
  const [download] = await Promise.all([page.waitForEvent("download"), link.click()]);
  expect(download.suggestedFilename()).toBe(UPLOAD_NAME);
  const saved = await download.path();
  expect(saved, "the download was saved").toBeTruthy();
  expect(fs.readFileSync(saved as string).equals(fs.readFileSync(PNG_FIXTURE))).toBe(true);

  expect(errors, "editor console must be clean").toEqual([]);
});
