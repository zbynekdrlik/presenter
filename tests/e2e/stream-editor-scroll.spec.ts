import { test, expect, type Page } from "@playwright/test";
import {
  attachConsoleErrorCollector,
  useTestServer,
} from "./support";
import {
  addScene,
  openElement,
  openScene,
  pressAddElement,
} from "./stream-editor-support";

// #738: at a normal desktop size the lower values of an element could not be
// reached. Owner: "teraz neviem ani skrolnut dole a upravit parametre". The
// values have their own scroller now, and „Uložiť“ stands below it, always in
// sight. The test turns a REAL wheel over the values: Playwright's own scrolling
// would move also a box that cuts what sticks out, which a wheel cannot.

type ElementDef = { id: number; props: Record<string, any> & { kind: string } };
type SceneDef = { id: number; name: string; kind: string; elements: ElementDef[] };
type OutputDef = { scenes: SceneDef[] };

test.describe.configure({ timeout: 180_000 });

const app = useTestServer();

async function openEditor(page: Page) {
  await page.goto(`${app.baseURL}/ui/stream`);
  await page.waitForSelector('body[data-wasm-ready="true"]', { timeout: 30_000 });
  await page.waitForSelector('[data-role="stream-editor"]', { timeout: 30_000 });
}

async function getDef(page: Page): Promise<OutputDef> {
  const res = await page.request.get(
    new URL("/stream/api/outputs/stream/def", app.baseURL).toString(),
    { timeout: 30_000 },
  );
  expect(res.ok()).toBeTruthy();
  return (await res.json()) as OutputDef;
}

async function getScene(page: Page, sceneId: string): Promise<SceneDef> {
  const scene = (await getDef(page)).scenes.find((s) => String(s.id) === sceneId);
  expect(scene, `scene ${sceneId} present`).toBeTruthy();
  return scene as SceneDef;
}

async function addVerseElement(page: Page, sceneId: string): Promise<string> {
  const before = (await getScene(page, sceneId)).elements.map((e) => e.id);
  await pressAddElement(page, "verse");
  let newId = "";
  await expect
    .poll(async () => {
      const added = (await getScene(page, sceneId)).elements.find((e) => !before.includes(e.id));
      if (added) {
        newId = String(added.id);
        return true;
      }
      return false;
    })
    .toBe(true);
  return newId;
}

test("the wheel reaches the last value of an element, and „Uložiť“ stays in sight (#738)", async ({
  page,
}) => {
  const errors: string[] = [];
  attachConsoleErrorCollector(page, errors);

  await page.setViewportSize({ width: 1280, height: 720 });
  await openEditor(page);

  const scene = await addScene(page, "SE_ScrollBug", "base");
  await openScene(page, scene);
  // A verse has the most values: three texts, the place, the change of content.
  const verse = await addVerseElement(page, scene);
  await openElement(page, verse);

  const isInSight = (selector: string) =>
    page.locator(selector).evaluate((el) => {
      const box = el.getBoundingClientRect();
      const seen = document.elementFromPoint(box.left + box.width / 2, box.top + box.height / 2);
      return box.height > 0 && seen !== null && (el === seen || el.contains(seen));
    });
  const saveKey = '[data-role="stream-prop-save"]';
  const lastValue = '[data-role="stream-transition-ms"]';
  // The values must not fit, or this test proves nothing.
  expect(await isInSight(lastValue), "the last value lies below the edge").toBe(false);
  expect(await isInSight(saveKey), "„Uložiť“ is in sight before any scrolling").toBe(true);

  const values = (await page.locator('[data-role="stream-element-panel"]').boundingBox())!;
  await page.mouse.move(values.x + values.width / 2, values.y + values.height / 2);
  await page.mouse.wheel(0, 6000);
  await expect.poll(() => isInSight(lastValue), { message: "the wheel brings the last value" }).toBe(true);
  expect(await isInSight(saveKey), "„Uložiť“ is still in sight").toBe(true);
  expect(await page.evaluate(() => window.scrollY), "the page itself does not move").toBe(0);

  // The last value is changed and stored.
  await page.locator(lastValue).fill("1234");
  await page.locator(saveKey).click();
  await expect
    .poll(async () => {
      const el = (await getScene(page, scene)).elements.find((e) => String(e.id) === verse);
      return el?.props?.content_transition?.duration_ms;
    })
    .toBe(1234);

  expect(errors, "browser console must be clean").toEqual([]);
});
