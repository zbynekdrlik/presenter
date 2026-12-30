/**
 * #1202: uploads when something goes wrong, when somebody changes their mind, and
 * when two people have the same element open.
 */
import { test, expect, type Page, type Route } from "@playwright/test";
import { attachEditorConsoleCollector, useTestServer } from "./support";
import { role } from "./stream-editor-support";
import {
  BLUE,
  CLIP,
  elementsOf,
  expectNames,
  LARGE,
  PIECE,
  RED,
  save,
  send,
  tiles,
  type Sent,
} from "./stream-uploads-support";

test.describe.configure({ timeout: 120_000 });

const app = useTestServer();
const { makeElement, stored, open } = elementsOf(app);

const PIECES = "**/stream/api/playback/uploads/*/*";
const UPLOAD = "**/stream/api/playback/uploads/*";

const undo = (page: Page) => page.getByRole("button", { name: "Späť", exact: true });
const sending = (page: Page) => role(page, "stream-playback-sending");
const unsaved = (page: Page) => role(page, "stream-unsaved");
const pathOf = (route: Route) => new URL(route.request().url()).pathname;

/** The pieces do not go on until the returned function lets them. */
async function holdPieces(page: Page) {
  const held: Route[] = [];
  let holds = true;
  await page.route(PIECES, (route) => (holds ? void held.push(route) : route.continue()));
  const letGo = async () => {
    holds = false;
    for (const route of held.splice(0)) await route.continue();
  };
  return { held, letGo };
}

test("the emptied list comes back, and „Vrátiť“ ends the way back", async ({ page }) => {
  const errors: string[] = [];
  attachEditorConsoleCollector(page, errors);
  const made = await makeElement(page, "SC_1202 späť");
  await open(page, made);
  await send(page, [RED, BLUE]);
  await expectNames(tiles(page), [BLUE.name, RED.name]);
  await save(page);

  await role(page, "stream-playback-take-all").click();
  await expect(tiles(page)).toHaveCount(0);
  await undo(page).click();
  await expectNames(tiles(page), [BLUE.name, RED.name]);
  await expect(unsaved(page)).toHaveText("Uložené");

  // One after the other, also the last one.
  for (const left of [1, 0]) {
    await tiles(page).nth(0).click();
    await role(page, "stream-playback-take").click();
    await expect(tiles(page)).toHaveCount(left);
  }
  await undo(page).click();
  await expectNames(tiles(page), [RED.name]);

  // What was arranged and never saved comes back too.
  await send(page, [CLIP, BLUE]);
  await expectNames(tiles(page), [RED.name, CLIP.name, BLUE.name]);
  await role(page, "stream-playback-take-all").click();
  await expect(tiles(page)).toHaveCount(0);
  await undo(page).click();
  await expectNames(tiles(page), [RED.name, CLIP.name, BLUE.name]);

  // The stored list is back: „Späť“ would add to it what was in the other one.
  await role(page, "stream-playback-take-all").click();
  await expect(undo(page)).toBeVisible();
  await role(page, "stream-prop-restore").click();
  await expectNames(tiles(page), [BLUE.name, RED.name]);
  await expect(undo(page)).toHaveCount(0);
  expect(errors).toEqual([]);
});

test("„Vrátiť“ ends what is being sent", async ({ page }) => {
  const errors: string[] = [];
  attachEditorConsoleCollector(page, errors);
  const made = await makeElement(page, "SC_1202 vrátiť");
  await open(page, made);
  await send(page, [RED]);
  await expectNames(tiles(page), [RED.name]);
  const { held } = await holdPieces(page);
  await send(page, [BLUE]);
  await expect.poll(() => held.length).toBe(1);
  const stopped = page.waitForRequest((request) => request.method() === "DELETE");
  await role(page, "stream-prop-restore").click();
  await expect(tiles(page)).toHaveCount(0);
  await expect(sending(page)).toHaveCount(0);
  await expect(unsaved(page)).toHaveText("Uložené");
  expect(pathOf(held[0]).startsWith(`${new URL((await stopped).url()).pathname}/`)).toBe(true);
  expect(errors.filter((error) => !error.includes("ERR_ABORTED"))).toEqual([]);
});

test("files that are on their way arrive also while the folder is looked at", async ({ page }) => {
  const errors: string[] = [];
  attachEditorConsoleCollector(page, errors);
  const made = await makeElement(page, "SC_1202 medzitým");
  await open(page, made);
  const { held, letGo } = await holdPieces(page);
  await send(page, [RED, BLUE]);
  await expect.poll(() => held.length).toBe(1);
  await role(page, "stream-playback-drive").click();
  await expect(role(page, "stream-playback-link")).toBeVisible();
  await expect(sending(page)).toHaveText("Nahrávam 1 z 2 (0 %)");
  await letGo();
  await expect(sending(page)).toHaveCount(0);
  await role(page, "stream-playback-uploaded").click();
  await expectNames(tiles(page), [BLUE.name, RED.name]);
  expect(errors).toEqual([]);
});

test("a file that is lost on the server is there again when it is sent once more", async ({ page }) => {
  const errors: string[] = [];
  attachEditorConsoleCollector(page, errors);
  const made = await makeElement(page, "SC_1202 stratená");
  await open(page, made);
  await send(page, [RED]);
  await expectNames(tiles(page), [RED.name]);
  await save(page);
  let isLost = true;
  await page.route("**/stream/api/playback/uploaded?**", async (route) => {
    const answer = await route.fetch();
    const list = await answer.json();
    await route.fulfill({ response: answer, json: isLost ? { ...list, items: [] } : list });
  });
  await open(page, made);
  await expect(tiles(page)).toHaveAttribute("data-state", "gone");
  isLost = false;
  await send(page, [RED]);
  await expect(tiles(page)).toHaveCount(2);
  for (const nr of [0, 1]) await expect(tiles(page).nth(nr)).toHaveAttribute("data-state", "here");
  expect(errors).toEqual([]);
});

test("two people add to one list, and both keep what they added", async ({ page, context }) => {
  const errors: string[] = [];
  const other = await context.newPage();
  for (const one of [page, other]) attachEditorConsoleCollector(one, errors);
  const made = await makeElement(page, "SC_1202 dvaja");
  await open(page, made);
  await send(page, [RED]);
  await expectNames(tiles(page), [RED.name]);
  await save(page);
  await open(other, made);
  await expectNames(tiles(other), [RED.name]);

  await send(page, [BLUE]);
  await expectNames(tiles(page), [RED.name, BLUE.name]);
  await send(other, [CLIP]);
  await expectNames(tiles(other), [RED.name, CLIP.name]);
  await save(other);
  await expectNames(tiles(page), [RED.name, CLIP.name, BLUE.name]);
  await expect(unsaved(page)).toHaveText(/^Neuložené/);
  await save(page);
  await expectNames(tiles(other), [RED.name, CLIP.name, BLUE.name]);
  await expect(unsaved(other)).toHaveText("Uložené");
  expect((await stored(page, made.element)).uploaded).toHaveLength(3);
  expect(errors).toEqual([]);
});

test("the beginning of an upload is lost, or stopped", async ({ page }) => {
  const errors: string[] = [];
  attachEditorConsoleCollector(page, errors);
  const made = await makeElement(page, "SC_1202 začiatok");
  await open(page, made);
  const begun: string[] = [];
  const stopped: string[] = [];
  let holds: Route | undefined;
  await page.route(UPLOAD, async (route) => {
    if (route.request().method() === "DELETE") {
      stopped.push(pathOf(route));
      return route.continue();
    }
    begun.push(pathOf(route));
    if (begun.length === 1) {
      // The server begins it, but the page does not learn of that.
      await route.fetch();
      return route.abort("connectionreset");
    }
    if (begun.length === 3) {
      holds = route;
      return;
    }
    return route.continue();
  });
  await send(page, [RED]);
  await expectNames(tiles(page), [RED.name]);
  expect(begun).toHaveLength(2);
  expect(begun[1]).toBe(begun[0]);
  expect(stopped).toEqual([]);

  await send(page, [BLUE]);
  await expect.poll(() => begun.length).toBe(3);
  await role(page, "stream-playback-stop").click();
  await expect(sending(page)).toHaveCount(0);
  await holds!.continue();
  await expect.poll(() => stopped).toEqual([begun[2]]);
  await expectNames(tiles(page), [RED.name]);
  expect(errors.filter((error) => !error.includes("ERR_CONNECTION_RESET"))).toEqual([]);
});

test("over a slow connection smaller pieces are sent", async ({ page }) => {
  const errors: string[] = [];
  attachEditorConsoleCollector(page, errors);
  await page.clock.install();
  const made = await makeElement(page, "SC_1202 pomaly");
  await open(page, made);
  const arrived: number[] = [];
  let asked = 0;
  await page.route(PIECES, async (route) => {
    asked += 1;
    if (asked === 1) return; // It is still on its way when its time is over.
    const answer = await route.fetch();
    arrived.push((await answer.json()).bytes);
    await route.fulfill({ response: answer });
  });
  await send(page, [LARGE]);
  await expect.poll(() => asked).toBe(1);
  await page.clock.fastForward(121_000);
  await expect.poll(() => arrived[0], { timeout: 20_000 }).toBe(PIECE / 2);
  await expectNames(tiles(page), [LARGE.name]);
  expect(arrived.at(-1)).toBe(LARGE.buffer.length);
  expect(errors.filter((error) => !error.includes("ERR_ABORTED"))).toEqual([]);
});

test("files come in the order of their names as a Slovak reads them", async ({ page }) => {
  const errors: string[] = [];
  attachEditorConsoleCollector(page, errors);
  const made = await makeElement(page, "SC_1202 abeceda");
  await open(page, made);
  const order = ["09", "10", "IMG_9 (2)", "img_9", "IMG_10", "IMG_00011", "Prázdny", "Program", "Úvod"];
  // What follows the picture makes each another file.
  const files = order.map((name): Sent => {
    return { ...RED, name: `${name}.png`, buffer: Buffer.concat([RED.buffer, Buffer.from(name)]) };
  });
  await send(page, [...files].reverse());
  await expectNames(tiles(page), files.map((one) => one.name));
  expect(errors).toEqual([]);
});

test("a drag that ends where the page does not hear it is given up", async ({ page }) => {
  const errors: string[] = [];
  attachEditorConsoleCollector(page, errors);
  const made = await makeElement(page, "SC_1202 pustené");
  await open(page, made);
  await send(page, [RED, BLUE, CLIP]);
  const order = [CLIP.name, BLUE.name, RED.name];
  await expectNames(tiles(page), order);
  const box = async (nr: number) => (await tiles(page).nth(nr).boundingBox())!;
  const [from, to] = [await box(0), await box(2)];
  await page.mouse.move(from.x + 20, from.y + 20);
  await page.mouse.down();
  await page.mouse.move(to.x + 20, to.y + 20, { steps: 6 });
  await expectNames(tiles(page), [BLUE.name, RED.name, CLIP.name]);
  // The next thing it hears is a mouse that holds nothing.
  await role(page, "stream-playback-files").dispatchEvent("pointermove", {
    pointerId: 1,
    pointerType: "mouse",
    isPrimary: true,
    buttons: 0,
    bubbles: true,
  });
  await expectNames(tiles(page), order);
  await page.mouse.up();
  await expectNames(tiles(page), order);
  expect(errors).toEqual([]);
});

test("the keyboard shows where it stands apart from what is chosen", async ({ page }) => {
  const errors: string[] = [];
  attachEditorConsoleCollector(page, errors);
  const made = await makeElement(page, "SC_1202 klávesnica");
  await open(page, made);
  await send(page, [RED, BLUE, CLIP]);
  await expectNames(tiles(page), [CLIP.name, BLUE.name, RED.name]);
  const outline = (nr: number) => tiles(page).nth(nr).evaluate((one) => getComputedStyle(one).outlineStyle);
  await tiles(page).nth(2).click();
  await tiles(page).nth(1).focus();
  await page.keyboard.press("Shift+Tab");
  await expect(tiles(page).nth(0)).toBeFocused();
  expect([await outline(0), await outline(2)]).toEqual(["solid", "none"]);

  // It takes away the one it stands on; the chosen one stays chosen.
  await page.keyboard.press("Delete");
  await expectNames(tiles(page), [BLUE.name, RED.name]);
  await expect(tiles(page).nth(0)).toBeFocused();
  await expect(tiles(page).nth(1)).toHaveAttribute("aria-pressed", "true");
  await undo(page).click();
  await expectNames(tiles(page), [CLIP.name, BLUE.name, RED.name]);
  expect(errors).toEqual([]);
});

test("an editor that stays open says that a newer version is out", async ({ page }) => {
  const errors: string[] = [];
  attachEditorConsoleCollector(page, errors);
  let isNewer = false;
  await page.route("**/healthz", async (route) => {
    const response = await route.fetch();
    const health = await response.json();
    await route.fulfill({ response, json: { ...health, version: health.version + (isNewer ? "-newer" : "") } });
  });
  await page.goto(`${app.baseURL}/ui/stream`);
  await page.waitForFunction(() =>
    (window as unknown as { __presenterVersionBaselineKnown?: () => boolean }).__presenterVersionBaselineKnown?.(),
  );
  const strip = role(page, "version-update-banner");
  await expect(strip).toHaveCount(0);
  isNewer = true;
  await expect(strip).toBeVisible({ timeout: 30_000 });
  const [above, bar] = [(await strip.boundingBox())!, (await role(page, "stream-editor-header").boundingBox())!];
  expect(above.y + above.height).toBeLessThanOrEqual(bar.y + 1);
  expect(errors).toEqual([]);
});
