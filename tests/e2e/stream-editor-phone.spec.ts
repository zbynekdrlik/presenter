/**
 * The stream editor on a phone (#1142): the lists take the screen, an open scene
 * lies over them, a sheet and a dialog over both, and the phone's own Back takes
 * away what lies on top.
 */
import { test, expect, type Browser, type Page } from "@playwright/test";
import {
  assertNoHorizontalOverflow,
  attachEditorConsoleCollector,
  PHONE_360,
  PHONE_390,
  PHONE_LANDSCAPE,
  useTestServer,
} from "./support";
import {
  answerQuestion,
  DISCARD,
  elementRow,
  openElement,
  openMenu,
  openScene,
  pickInMenu,
  role,
  sceneRow,
} from "./stream-editor-support";

test.describe.configure({ timeout: 90_000 });

const app = useTestServer();
const SCENE = "Telefón scéna";
let scene = 0;
let element = 0;

test.beforeAll(async ({ request }) => {
  const make = async (path: string, data: unknown) => {
    const made = await request.post(`${app.baseURL}/stream/api/${path}`, { data });
    expect(made.ok(), `${path}: ${made.status()}`).toBeTruthy();
    return (await made.json()).id as number;
  };
  scene = await make("outputs/stream/scenes", { name: SCENE, kind: "base" });
  element = await make(`scenes/${scene}/elements`, {
    kind: "color",
    frame: { x_pct: 10, y_pct: 10, w_pct: 30, h_pct: 30 },
    color: "#204060",
    opacity: 1,
  });
});

type Phone = typeof PHONE_390;

async function openEditor(browser: Browser, phone: Phone) {
  const context = await browser.newContext(phone);
  const page = await context.newPage();
  const errors: string[] = [];
  attachEditorConsoleCollector(page, errors);
  await page.goto(`${app.baseURL}/ui/stream`);
  await page.waitForSelector('body[data-wasm-ready="true"]', { state: "attached" });
  await expect(page.locator("body")).toHaveAttribute("data-shell", "phone");
  await expect(sceneRow(page, scene)).toBeVisible();
  return {
    page,
    finish: async () => {
      expect(errors, "console clean").toEqual([]);
      await context.close();
    },
  };
}

const isOver = async (page: Page, over: boolean) => {
  const editor = role(page, "stream-editor-page");
  if (over) await expect(editor).toHaveAttribute("data-open", "scene");
  else await expect(editor).not.toHaveAttribute("data-open", "scene");
};

test("Back takes away the dialog, the sheet and the scene, one after another", async ({ browser }) => {
  const { page, finish } = await openEditor(browser, PHONE_390);
  await isOver(page, false);
  await openScene(page, scene);
  await isOver(page, true);
  await expect(sceneRow(page, scene)).toBeHidden();

  const sheet = await openMenu(page, "scene");
  await page.goBack();
  await expect(sheet).toBeHidden();
  await isOver(page, true);

  // A row of the sheet that asks for a name leaves the name over the scene.
  await pickInMenu(page, "scene", "stream-scene-rename");
  await expect(role(page, "name-wanted")).toHaveAttribute("data-open", "true");
  await page.goBack();
  await expect(role(page, "name-wanted")).toHaveAttribute("data-open", "false");
  await isOver(page, true);

  await page.goBack();
  await isOver(page, false);
  await expect(sceneRow(page, scene)).toBeVisible();
  await expect(sceneRow(page, scene).locator('[data-role="stream-scene-name"]')).toHaveText(SCENE);
  expect(new URL(page.url()).pathname).toBe("/ui/stream");
  await finish();
});

test("Back from a scene with unsaved values asks first", async ({ browser }) => {
  const { page, finish } = await openEditor(browser, PHONE_390);
  await openScene(page, scene);
  await openElement(page, element);
  await role(page, "stream-frame-x").fill("25");
  await expect(role(page, "stream-prop-save")).toHaveAttribute("data-dirty", "true");

  await page.goBack();
  await answerQuestion(page, DISCARD, false);
  await isOver(page, true);
  await expect(role(page, "stream-frame-x")).toHaveValue("25");

  // Back over the question takes the question away, not the scene.
  await page.goBack();
  await expect(role(page, "question")).toHaveAttribute("data-open", "true");
  await page.goBack();
  await expect(role(page, "question")).toHaveAttribute("data-open", "false");
  await isOver(page, true);

  await page.goBack();
  await answerQuestion(page, DISCARD, true);
  await isOver(page, false);
  await openScene(page, scene);
  await expect(role(page, "stream-frame-x")).toHaveValue("10");
  await finish();
});

test("the small picture of the stream opens as a large one and Back closes it", async ({ browser }) => {
  const { page, finish } = await openEditor(browser, PHONE_390);
  await role(page, "stream-preview-live-toggle").click();
  await isOver(page, true);
  await expect(role(page, "stream-preview-frame")).toBeVisible();
  await expect(role(page, "stream-preview-frame")).not.toHaveAttribute("src", /scene=/);
  await page.goBack();
  await isOver(page, false);
  await finish();
});

for (const [name, phone] of [
  ["360 px", PHONE_360],
  ["320 px", { ...PHONE_360, viewport: { width: 320, height: 568 } }],
  ["on its side", PHONE_LANDSCAPE],
] as const) {
  test(`${name}: everything is reached and nothing runs over the edge`, async ({ browser }) => {
    const { page, finish } = await openEditor(browser, phone);
    await assertNoHorizontalOverflow(page);
    await openMenu(page, "output");
    await assertNoHorizontalOverflow(page);
    await page.keyboard.press("Escape");
    await openScene(page, scene);
    await expect(elementRow(page, element)).toHaveAttribute("data-selected", "true");
    await assertNoHorizontalOverflow(page);
    // The keys that store stay in sight while the values scroll under them.
    const save = role(page, "stream-prop-save");
    const form = role(page, "stream-prop-form");
    await role(page, "stream-frame-h").scrollIntoViewIfNeeded();
    await expect(form).toBeVisible();
    await expect(save).toBeInViewport({ ratio: 1 });
    for (const tab of ["nameplates", "fonts"]) {
      await page.locator(`[data-role="stream-editor-tab"][data-tab="${tab}"]`).click();
      await expect(page.locator(`[data-role="stream-tab-panel"][data-tab="${tab}"]`)).toBeVisible();
      await assertNoHorizontalOverflow(page);
    }
    await finish();
  });
}
