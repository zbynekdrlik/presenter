/**
 * #829: the stream editor's areas live in tabs — Scény | Menovky | Písma.
 *
 * Before, the nameplates (Menovky) and fonts sat at the very bottom of
 * `/ui/stream`, under every scene column, so during a service they were
 * effectively hidden. Now:
 *  - Menovky opens with one click on the tab bar, without scrolling;
 *  - switching tabs never loses work (the panels stay mounted and are only
 *    hidden): a half-typed nameplate and an unsaved element draft survive,
 *    and no "discard changes?" question appears;
 *  - the active tab is remembered (`?tab=` + localStorage) and merges with the
 *    `?output=` param instead of dropping it;
 *  - at 320 px the tabs wrap and the page never scrolls horizontally, also
 *    with a scene's workspace open;
 *  - „Prehrať" on a plate plays it in a preview visible in the Menovky tab.
 *
 * Clean console is asserted last.
 */
import { test, expect, type Page } from "@playwright/test";
import {
  attachEditorConsoleCollector,
  useTestServer,
} from "./support";
import {
  addScene,
  openScene,
  pickOutput,
  pressAddElement,
  role,
} from "./stream-editor-support";

type ElementDef = { id: number; props?: { kind?: string } };
type SceneDef = { id: number; elements: ElementDef[] };
type OutputDef = { scenes: SceneDef[] };

const TAB_STORAGE_KEY = "stream-editor-tab";
const TABS = ["scenes", "nameplates", "fonts"] as const;
type Tab = (typeof TABS)[number];

const tab = (page: Page, id: Tab) =>
  page.locator(`[data-role="stream-editor-tab"][data-tab="${id}"]`);
const panel = (page: Page, id: Tab) =>
  page.locator(`[data-role="stream-tab-panel"][data-tab="${id}"]`);
const frameX = '[data-role="stream-frame-x"]';
const saveBtn = '[data-role="stream-prop-save"]';

test.describe.configure({ timeout: 180_000 });

const app = useTestServer();

/** Open the editor and wait for its tab bar (whichever tab is active). */
async function openEditor(page: Page, query = "") {
  await page.goto(`${app.baseURL}/ui/stream${query}`);
  await page.waitForSelector('body[data-wasm-ready="true"]', { timeout: 30_000 });
  await expect(page.locator('[data-role="stream-editor-tabs"]')).toBeVisible({ timeout: 30_000 });
}

/** The given tab is the active one: its button + panel are active and shown,
 *  every other panel is hidden. */
async function expectActiveTab(page: Page, active: Tab) {
  for (const id of TABS) {
    const on = id === active ? "true" : "false";
    await expect(tab(page, id)).toHaveAttribute("data-active", on);
    await expect(panel(page, id)).toHaveAttribute("data-active", on);
    if (id === active) {
      await expect(panel(page, id)).toBeVisible();
    } else {
      await expect(panel(page, id)).toBeHidden();
    }
  }
}

async function getDef(page: Page): Promise<OutputDef> {
  const res = await page.request.get(`${app.baseURL}/stream/api/outputs/stream/def`);
  expect(res.ok()).toBeTruthy();
  return (await res.json()) as OutputDef;
}

/** A scene with one freshly-added colour element, selected in the form. */
async function sceneWithSelectedElement(page: Page, name: string): Promise<string> {
  const sceneId = await addScene(page, name, "base");
  await openScene(page, sceneId);
  await pressAddElement(page, "color");
  let elementId = "";
  await expect
    .poll(async () => {
      const scene = (await getDef(page)).scenes.find((s) => String(s.id) === sceneId);
      elementId = scene?.elements[0] ? String(scene.elements[0].id) : "";
      return elementId !== "";
    })
    .toBe(true);
  await expect(
    page.locator(`[data-role="stream-overlay-element"][data-element-id="${elementId}"]`),
  ).toHaveAttribute("data-selected", "true", { timeout: 15_000 });
  return elementId;
}

test("#829 Menovky in its own tab: no scrolling, nothing lost on a switch, the tab is remembered", async ({
  page,
}) => {
  const errors: string[] = [];
  attachEditorConsoleCollector(page, errors);
  const isAsked = role(page, "question");

  await openEditor(page);
  await expectActiveTab(page, "scenes");
  await expect(tab(page, "scenes")).toHaveText("Scény");
  await expect(tab(page, "nameplates")).toHaveText("Menovky");
  await expect(tab(page, "fonts")).toHaveText("Písma");

  // An unsaved element edit on the Scény tab.
  await sceneWithSelectedElement(page, "SC_829_Tabs");
  await page.locator(frameX).fill("33");
  await expect(page.locator(saveBtn)).toHaveAttribute("data-dirty", "true");

  // Menovky opens from the top of the page, with nothing to scroll past.
  await page.evaluate(() => window.scrollTo(0, 0));
  await tab(page, "nameplates").click();
  await expectActiveTab(page, "nameplates");
  const nameplates = page.locator('[data-role="stream-nameplates"]');
  const box = await nameplates.boundingBox();
  const viewportHeight = page.viewportSize()?.height ?? 0;
  expect(box, "Menovky panel has a box").toBeTruthy();
  expect(box!.y, "Menovky panel starts inside the first screen").toBeLessThan(viewportHeight);
  expect(await page.evaluate(() => window.scrollY), "no scrolling needed").toBe(0);

  // Create a plate, then leave a second one half-typed.
  await page.locator('[data-role="stream-nameplate-new-name"]').fill("Tab Ján");
  await page.locator('[data-role="stream-nameplate-new-role"]').fill("kazateľ");
  await page.locator('[data-role="stream-nameplate-add-submit"]').click();
  const plateRow = page
    .locator('[data-role="stream-nameplate"]')
    .filter({ has: page.locator('[data-role="stream-nameplate-name"]') });
  await expect
    .poll(async () =>
      plateRow.evaluateAll((rows) =>
        rows.map((r) => (r.querySelector('[data-role="stream-nameplate-name"]') as HTMLInputElement).value),
      ),
    )
    .toContain("Tab Ján");
  await page.locator('[data-role="stream-nameplate-new-name"]').fill("Napoly");

  // Scény ↔ Menovky: the draft and the half-typed plate are both still there.
  await tab(page, "scenes").click();
  await expectActiveTab(page, "scenes");
  await expect(page.locator(frameX)).toHaveValue("33");
  await expect(page.locator(saveBtn)).toHaveAttribute("data-dirty", "true");
  await tab(page, "nameplates").click();
  await expectActiveTab(page, "nameplates");
  await expect(page.locator('[data-role="stream-nameplate-new-name"]')).toHaveValue("Napoly");

  // Písma is its own tab too.
  await tab(page, "fonts").click();
  await expectActiveTab(page, "fonts");
  await expect(page.locator('[data-role="stream-font-panel"]')).toBeVisible();
  expect(new URL(page.url()).searchParams.get("tab")).toBe("fonts");

  // No tab switch ever asked about the unsaved edit.
  await expect(isAsked, "no discard question on a tab switch").toHaveAttribute("data-open", "false");

  // The tab is remembered: a reload (URL) and a fresh open (localStorage).
  await tab(page, "nameplates").click();
  await expectActiveTab(page, "nameplates");
  expect(await page.evaluate((key) => window.localStorage.getItem(key), TAB_STORAGE_KEY)).toBe(
    "nameplates",
  );
  await page.reload();
  await page.waitForSelector('body[data-wasm-ready="true"]', { timeout: 30_000 });
  await expectActiveTab(page, "nameplates");
  expect(new URL(page.url()).searchParams.get("tab")).toBe("nameplates");
  await openEditor(page);
  await expectActiveTab(page, "nameplates");

  // Switching the output keeps ?tab= (and the other way round).
  const outputs = (await (await page.request.get(`${app.baseURL}/stream/api/outputs`)).json()) as Array<{
    slug: string;
  }>;
  const other = outputs.find((o) => o.slug !== "stream")?.slug as string;
  expect(other, "a second output exists").toBeTruthy();
  await pickOutput(page, other);
  await expect.poll(() => new URL(page.url()).searchParams.get("output")).toBe(other);
  expect(new URL(page.url()).searchParams.get("tab")).toBe("nameplates");
  await tab(page, "scenes").click();
  await expect.poll(() => new URL(page.url()).searchParams.get("tab")).toBe("scenes");
  expect(new URL(page.url()).searchParams.get("output")).toBe(other);

  // After the reload nothing was dirty, so still no question was ever asked.
  await expect(isAsked, "no discard question at all").toHaveAttribute("data-open", "false");
  expect(errors, `editor console: ${errors.join(" | ")}`).toEqual([]);
});

test("#829 the tabs wrap at 320 px and the page never scrolls sideways", async ({ page }) => {
  const errors: string[] = [];
  attachEditorConsoleCollector(page, errors);
  await page.setViewportSize({ width: 320, height: 640 });
  await openEditor(page);

  const sidewaysOverflow = () =>
    page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);

  for (const id of TABS) {
    await tab(page, id).click();
    await expectActiveTab(page, id);
    const barOverflow = await page.evaluate(() => {
      const bar = document.querySelector('[data-role="stream-editor-tabs"]') as HTMLElement;
      return bar.scrollWidth - bar.clientWidth;
    });
    expect(await sidewaysOverflow(), `no horizontal page scroll on the ${id} tab`).toBeLessThanOrEqual(0);
    expect(barOverflow, "the tab bar itself does not overflow").toBeLessThanOrEqual(0);
    for (const t of TABS) {
      const b = await tab(page, t).boundingBox();
      expect(b, `tab ${t} has a box`).toBeTruthy();
      expect(b!.x + b!.width, `tab ${t} fits the 320 px width`).toBeLessThanOrEqual(320.5);
    }
  }

  // The Scény tab with a scene open and an element's form showing fits too.
  await tab(page, "scenes").click();
  await sceneWithSelectedElement(page, "SC_829_Narrow");
  await expect(page.locator('[data-role="stream-prop-form"]')).toBeVisible();
  expect(await sidewaysOverflow(), "no horizontal page scroll with the workspace open").toBeLessThanOrEqual(0);

  expect(errors, `editor console: ${errors.join(" | ")}`).toEqual([]);
});

test("#829 Prehrať in the Menovky tab plays the plate in a preview the operator can see", async ({
  page,
}) => {
  const errors: string[] = [];
  attachEditorConsoleCollector(page, errors);
  await openEditor(page);
  await tab(page, "nameplates").click();
  await expectActiveTab(page, "nameplates");

  // The output needs a lower third to play a plate on: create the default
  // nameplate layer when the SERVER def has none (the page's button also shows
  // while its def is still loading, so never decide from the button).
  const hasLowerThird = (await getDef(page)).scenes.some((s) =>
    s.elements.some((e) => e.props?.kind === "lower_third"),
  );
  if (!hasLowerThird) {
    await page.locator('[data-role="stream-nameplate-create-layer"]').click();
  }
  const frame = page.locator('[data-role="stream-nameplate-preview-frame"]');
  await expect(frame).toBeVisible({ timeout: 15_000 });
  const preview = page.frameLocator('[data-role="stream-nameplate-preview-frame"]');
  await expect(preview.locator('body[data-wasm-ready="true"]')).toHaveCount(1, { timeout: 30_000 });
  await expect(preview.locator('[data-role="stream-element-lower-third"]').first()).toBeAttached({
    timeout: 15_000,
  });

  // A plate of our own, then „Prehrať" on its row.
  await page.locator('[data-role="stream-nameplate-new-name"]').fill("Prehrať Test");
  await page.locator('[data-role="stream-nameplate-new-role"]').fill("hosť");
  await page.locator('[data-role="stream-nameplate-add-submit"]').click();
  const row = page.locator('[data-role="stream-nameplate"]').last();
  await expect(row.locator('[data-role="stream-nameplate-name"]')).toHaveValue("Prehrať Test", {
    timeout: 15_000,
  });
  await row.locator('[data-role="stream-nameplate-preview"]').click();

  // #970: the preview may already hold a sample plate that is leaving now, so
  // look for the played one by its text.
  await expect(
    preview.locator('[data-role="stream-lower-third-primary"]', { hasText: "Prehrať Test" }),
  ).toBeVisible({ timeout: 10_000 });
  await expect(preview.locator('[data-role="stream-lower-third-plate"]').first()).toBeVisible();
  await expect(frame).toBeVisible();

  // It was only played in the preview: nothing of it is on the stream.
  const off = row.locator('[data-role="stream-nameplate-hide"]');
  await expect(off).toHaveCount(0);

  // A plate that is taken off the stream leaves the picture too (the picture hears
  // nothing of the stream, so only the editor can do that).
  await row.locator('[data-role="stream-nameplate-show"]').click();
  await expect(off).not.toHaveAttribute("aria-disabled", "true");
  await expect(
    preview.locator('[data-role="stream-lower-third-primary"]', { hasText: "Prehrať Test" }),
  ).toBeVisible();
  await off.click();
  await expect(preview.locator('[data-role="stream-lower-third-plate"]')).toHaveCount(0, {
    timeout: 10_000,
  });
  await row.locator('[data-role="stream-nameplate-preview"]').click();
  await expect(preview.locator('[data-role="stream-lower-third-plate"]').first()).toBeVisible();

  // On a phone the picture is over the list while the plate is played, and the key
  // under it takes both away.
  await page.setViewportSize({ width: 320, height: 640 });
  await expect(frame).toBeInViewport({ ratio: 1 });
  expect(
    await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth),
    "no horizontal page scroll with the Menovky preview at 320 px",
  ).toBeLessThanOrEqual(0);
  await role(page, "stream-nameplate-preview-clear").click();
  await expect(preview.locator('[data-role="stream-lower-third-plate"]')).toHaveCount(0, {
    timeout: 10_000,
  });
  await expect(frame).toBeHidden();
  await page.setViewportSize({ width: 1280, height: 900 });
  await expect(frame).toBeVisible();

  expect(errors, `editor console: ${errors.join(" | ")}`).toEqual([]);
});

test("#970 the Menovky preview shows the last played plate on open, without Prehrať", async ({
  page,
}) => {
  const errors: string[] = [];
  attachEditorConsoleCollector(page, errors);

  // A plate shown on the real output and hidden again (REST, like Companion).
  const created = await page.request.post(`${app.baseURL}/stream/api/outputs/stream/nameplates`, {
    data: { primaryText: "Posledná Menovka", secondaryText: "kazateľ" },
  });
  expect(created.ok()).toBeTruthy();
  const plateId = ((await created.json()) as { id: number }).id;
  const active = `${app.baseURL}/stream/api/outputs/stream/nameplates/active`;
  expect((await page.request.put(active, { data: { source: "person", id: plateId } })).ok()).toBeTruthy();
  expect((await page.request.put(active, { data: { source: null } })).ok()).toBeTruthy();
  expect(await (await page.request.get(active)).json()).toBeNull();

  // The sample is that plate, and reading it puts nothing on air.
  const sample = await page.request.get(`${app.baseURL}/stream/api/outputs/stream/nameplates/sample`);
  expect(sample.ok()).toBeTruthy();
  expect(((await sample.json()) as { primary: string }).primary).toBe("Posledná Menovka");
  expect(await (await page.request.get(active)).json()).toBeNull();

  await openEditor(page, "?tab=nameplates");
  await expectActiveTab(page, "nameplates");
  const hasLowerThird = (await getDef(page)).scenes.some((s) =>
    s.elements.some((e) => e.props?.kind === "lower_third"),
  );
  if (!hasLowerThird) {
    await page.locator('[data-role="stream-nameplate-create-layer"]').click();
  }
  const preview = page.frameLocator('[data-role="stream-nameplate-preview-frame"]');
  await expect(preview.locator('body[data-wasm-ready="true"]')).toHaveCount(1, { timeout: 30_000 });

  // No Prehrať clicked: the preview already holds the last played plate.
  await expect(
    preview.locator('[data-role="stream-lower-third-primary"]', { hasText: "Posledná Menovka" }),
  ).toBeVisible({ timeout: 15_000 });
  await expect(
    preview.locator('[data-role="stream-lower-third-secondary"]', { hasText: "kazateľ" }),
  ).toBeVisible();
  // The real output still has nothing on air.
  expect(await (await page.request.get(active)).json()).toBeNull();

  expect(errors, `editor console: ${errors.join(" | ")}`).toEqual([]);
});
