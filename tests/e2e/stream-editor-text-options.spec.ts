/**
 * Stream editor TEXT OPTIONS, end to end through the real editor UI and the
 * real OBS output page.
 *
 *  - #831 "VEĽKÉ PÍSMENÁ": ticking it on the nameplate (lower third) NAME line
 *    saves `uppercase: true` on that TextStyle only, and the output renders the
 *    line with `text-transform: uppercase` while the stored text keeps its case.
 *  - #834 "Prelínať cez prázdno": the content-transition control offers cut /
 *    crossfade / fade through empty, keeps the duration between the two fades,
 *    and saves the picked mode.
 *
 * Every test asserts a clean browser console last.
 */
import { test, expect, type Page } from "@playwright/test";
import {
  attachConsoleErrorCollector,
  attachEditorConsoleCollector,
  useTestServer,
} from "./support";
import {
  type ElementKind,
  addScene,
  openScene,
  pressAddElement,
} from "./stream-editor-support";

const SLUG = "stream"; // the migration-seeded default output.

type ElementDef = { id: number; props: Record<string, any> & { kind: string } };
type SceneDef = { id: number; name: string; kind: string; elements: ElementDef[] };
type OutputDef = { scenes: SceneDef[] };

const sel = {
  editor: '[data-role="stream-editor"]',
  scene: '[data-role="stream-scene"]',
  save: '[data-role="stream-prop-save"]',
  propForm: '[data-role="stream-prop-form"]',
};

test.describe.configure({ timeout: 180_000 });

const app = useTestServer();

async function openEditor(page: Page) {
  await page.goto(`${app.baseURL}/ui/stream`);
  await page.waitForSelector('body[data-wasm-ready="true"]', { timeout: 30_000 });
  await page.waitForSelector(sel.editor, { timeout: 30_000 });
}

async function getDef(page: Page): Promise<OutputDef> {
  const res = await page.request.get(`${app.baseURL}/stream/api/outputs/${SLUG}/def`, {
    timeout: 30_000,
  });
  expect(res.ok()).toBeTruthy();
  return (await res.json()) as OutputDef;
}

async function getElement(page: Page, sceneId: string, id: string): Promise<ElementDef> {
  const scene = (await getDef(page)).scenes.find((s) => String(s.id) === sceneId);
  const el = scene?.elements.find((e) => String(e.id) === id);
  expect(el, `element ${id} present in scene ${sceneId}`).toBeTruthy();
  return el as ElementDef;
}

/** Add an element of `kind` through the panel; returns its id once the page
 *  selected it AND seeded its draft (the canvas outline reads the draft). */
async function addElement(page: Page, sceneId: string, kind: ElementKind): Promise<string> {
  const before = ((await getDef(page)).scenes.find((s) => String(s.id) === sceneId)?.elements ?? []).map(
    (e) => e.id,
  );
  await pressAddElement(page, kind);
  let newId = "";
  await expect
    .poll(async () => {
      const scene = (await getDef(page)).scenes.find((s) => String(s.id) === sceneId);
      const added = scene?.elements.find((e) => !before.includes(e.id));
      if (added) newId = String(added.id);
      return newId !== "";
    })
    .toBe(true);
  await expect(
    page.locator(`[data-role="stream-overlay-element"][data-element-id="${newId}"]`),
  ).toHaveAttribute("data-selected", "true", { timeout: 15_000 });
  await page.waitForSelector(sel.propForm, { timeout: 10_000 });
  return newId;
}

/** Save the selected element and wait until the page's own def agrees. */
async function save(page: Page) {
  await page.locator(sel.save).click();
  await expect(page.locator(sel.save)).toHaveAttribute("data-dirty", "false", { timeout: 15_000 });
}

test("#831 VEĽKÉ PÍSMENÁ on the nameplate name line renders capitals on the output", async ({
  page,
}) => {
  const editorErrors: string[] = [];
  attachEditorConsoleCollector(page, editorErrors);
  await openEditor(page);

  const scene = await addScene(page, "SC_831_Upper", "base");
  await openScene(page, scene);
  const el = await addElement(page, scene, "lower_third");

  // Tick capitals on the NAME line only; the role line stays as typed.
  const primaryUpper = page.locator(
    '[data-role="stream-ts-primary"] [data-role="stream-ts-uppercase"]',
  );
  const secondaryUpper = page.locator(
    '[data-role="stream-ts-secondary"] [data-role="stream-ts-uppercase"]',
  );
  await expect(primaryUpper).not.toBeChecked();
  await primaryUpper.check();
  await expect(secondaryUpper).not.toBeChecked();
  await save(page);

  await expect
    .poll(async () => {
      const props = (await getElement(page, scene, el)).props;
      return [props.primary_style?.uppercase ?? null, props.secondary_style?.uppercase ?? null];
    })
    .toEqual([true, null]);

  // Put a person plate on air in that scene, then read the OBS output page.
  const act = await page.request.put(`${app.baseURL}/stream/api/outputs/${SLUG}/active-scene`, {
    data: { sceneId: Number(scene) },
  });
  expect(act.ok(), `activate -> ${act.status()}`).toBeTruthy();
  const plateResp = await page.request.post(`${app.baseURL}/stream/api/outputs/${SLUG}/nameplates`, {
    data: { primaryText: "Ján Novák", secondaryText: "pastor" },
  });
  expect(plateResp.ok(), `create plate -> ${plateResp.status()}`).toBeTruthy();
  const plateId = (await plateResp.json()).id as number;
  const show = await page.request.put(`${app.baseURL}/stream/api/outputs/${SLUG}/nameplates/active`, {
    data: { source: "person", id: plateId },
  });
  expect(show.ok(), `show plate -> ${show.status()}`).toBeTruthy();

  const outputErrors: string[] = [];
  const output = await page.context().newPage();
  attachConsoleErrorCollector(output, outputErrors);
  await output.goto(`${app.baseURL}/stream/${SLUG}`);
  await output.waitForSelector('body[data-wasm-ready="true"]', { timeout: 30_000 });
  const plate = output.locator(
    `[data-role="stream-element-lower-third"][data-element-id="${el}"] [data-role="stream-lower-third-plate"]`,
  );
  await expect(plate).toHaveCount(1, { timeout: 15_000 });
  const name = plate.locator('[data-role="stream-lower-third-primary"]');
  const role = plate.locator('[data-role="stream-lower-third-secondary"]');

  // Rendered in capitals by CSS; the stored text keeps its own case.
  expect(await name.evaluate((n) => getComputedStyle(n).textTransform)).toBe("uppercase");
  expect(await role.evaluate((n) => getComputedStyle(n).textTransform)).toBe("none");
  await expect(name).toHaveText("Ján Novák");
  // The words are there before they are seen: the plate is measured first.
  await expect.poll(() => name.evaluate((n) => (n as HTMLElement).innerText)).toBe("JÁN NOVÁK");

  const hide = await page.request.put(`${app.baseURL}/stream/api/outputs/${SLUG}/nameplates/active`, {
    data: { source: null },
  });
  expect(hide.ok()).toBeTruthy();
  await output.close();

  expect(outputErrors, `output console: ${outputErrors.join(" | ")}`).toEqual([]);
  expect(editorErrors, `editor console: ${editorErrors.join(" | ")}`).toEqual([]);
});

test("#834 the content transition offers fading through empty and saves it", async ({ page }) => {
  const errors: string[] = [];
  attachEditorConsoleCollector(page, errors);
  await openEditor(page);

  const scene = await addScene(page, "SC_834_FadeThrough", "base");
  await openScene(page, scene);
  const el = await addElement(page, scene, "lyrics");

  const cut = page.locator('[data-role="stream-transition-cut"]');
  const crossfade = page.locator('[data-role="stream-transition-fade"]');
  const through = page.locator('[data-role="stream-transition-fade-through"]');
  const ms = page.locator('[data-role="stream-transition-ms"]');
  const savedTransition = async () =>
    (await getElement(page, scene, el)).props.content_transition as Record<string, unknown>;

  // A new lyrics element crossfades by default; all three choices are offered.
  await expect(cut).toHaveText("Strih");
  await expect(crossfade).toHaveText("Prelínať");
  await expect(through).toHaveText("Cez prázdno");
  await expect(crossfade).toHaveAttribute("aria-pressed", "true");
  await expect(through).toHaveAttribute("aria-pressed", "false");
  await expect(cut).toHaveAttribute("aria-pressed", "false");

  // Fade through empty keeps the crossfade's duration, then saves a new one.
  await through.click();
  await expect(through).toHaveAttribute("aria-pressed", "true");
  await expect(crossfade).toHaveAttribute("aria-pressed", "false");
  await expect(ms).toHaveValue("300");
  await ms.fill("700");
  await save(page);
  await expect.poll(savedTransition).toEqual({ mode: "fade_through", duration_ms: 700 });

  // Back to crossfade: the duration carries over.
  await crossfade.click();
  await expect(through).toHaveAttribute("aria-pressed", "false");
  await expect(ms).toHaveValue("700");
  await save(page);
  await expect.poll(savedTransition).toEqual({ mode: "fade", duration_ms: 700 });

  // Cut: no duration to set.
  await cut.click();
  await expect(ms).toHaveCount(0);
  await save(page);
  await expect.poll(savedTransition).toEqual({ mode: "cut" });

  expect(errors, `editor console: ${errors.join(" | ")}`).toEqual([]);
});
