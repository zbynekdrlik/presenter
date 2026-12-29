/**
 * The stream editor when an answer comes late, and when somebody else edits the
 * same thing (#1142): what is written here is neither lost nor put over another's
 * work, and no answer takes the place of a question that is open.
 */
import { test, expect, type Page, type Route } from "@playwright/test";
import { answer, attachEditorConsoleCollector, useTestServer } from "./support";
import {
  answerQuestion,
  DISCARD,
  expectOutput,
  giveName,
  openElement,
  openMenu,
  openScene,
  pickInMenu,
  role,
  sceneRow,
} from "./stream-editor-support";

test.describe.configure({ timeout: 180_000 });

const app = useTestServer();
const errors: string[] = [];
/** The browser itself writes a refused request to the console; nothing else may. */
const REFUSED = /Failed to load resource: the server responded with a status of 500/;

test.beforeEach(({ page }) => {
  errors.length = 0;
  attachEditorConsoleCollector(page, errors);
});
test.afterEach(() => expect(errors.filter((one) => !REFUSED.test(one)), "console clean").toEqual([]));

const api = (path: string) => `${app.baseURL}/stream/api${path}`;

async function make(page: Page, path: string, data: unknown): Promise<number> {
  const made = await page.request.post(api(path), { data });
  expect(made.ok(), `${path}: ${made.status()}`).toBeTruthy();
  return ((await made.json()) as { id: number }).id;
}

const colour = (color: string, xPct: number) => ({
  kind: "color",
  color,
  opacity: 1,
  frame: { xPct, yPct: 20, wPct: 30, hPct: 30 },
});

/** An output of this test alone, with a base scene and two elements beside each
 * other in it. */
async function seed(page: Page, slug: string) {
  await make(page, "/outputs", { slug, name: slug });
  const scene = await make(page, `/outputs/${slug}/scenes`, { name: `Scéna ${slug}`, kind: "base" });
  const first = await make(page, `/scenes/${scene}/elements`, colour("#112233", 5));
  const second = await make(page, `/scenes/${scene}/elements`, colour("#445566", 60));
  await page.goto(`${app.baseURL}/ui/stream?output=${slug}&tab=scenes`);
  await page.waitForSelector('body[data-wasm-ready="true"]', { state: "attached" });
  return { scene, first, second };
}

const stored = async (page: Page, slug: string, element: number) => {
  const def = await (await page.request.get(api(`/outputs/${slug}/def`))).json();
  const elements = def.scenes.flatMap((scene: { elements: { id: number }[] }) => scene.elements);
  return elements.find((one: { id: number }) => one.id === element).props;
};

const x = (page: Page) => role(page, "stream-frame-x");
const colourField = (page: Page) => role(page, "stream-prop-form").locator('input[type="color"]');
const isDirty = (page: Page, dirty: boolean) =>
  expect(role(page, "stream-prop-save")).toHaveAttribute("data-dirty", String(dirty));

/** Holds the requests of `method` to `path` until it is told to let them go. */
async function hold(page: Page, path: RegExp, method: string) {
  let letGo = () => {};
  const gone = new Promise<void>((resolve) => (letGo = resolve));
  let arrived = () => {};
  const came = new Promise<void>((resolve) => (arrived = resolve));
  await page.route(path, async (route: Route) => {
    if (route.request().method() !== method) return route.fallback();
    arrived();
    await gone;
    return route.continue();
  });
  return { came, letGo };
}

test("another editor's change shows in an element that nobody changed here", async ({ page, context }) => {
  const { scene, first } = await seed(page, "dvaja");
  await openScene(page, scene);
  await openElement(page, first);
  await expect(colourField(page)).toHaveValue("#112233");

  // The other one works in the same editor on another computer.
  const other = await context.newPage();
  attachEditorConsoleCollector(other, errors);
  await other.goto(`${app.baseURL}/ui/stream?output=dvaja&tab=scenes`);
  await other.waitForSelector('body[data-wasm-ready="true"]', { state: "attached" });
  await openScene(other, scene);
  await openElement(other, first);
  await colourField(other).fill("#aa0000");
  await role(other, "stream-prop-save").click();
  await expect.poll(async () => (await stored(page, "dvaja", first)).color).toBe("#aa0000");

  await expect(colourField(page)).toHaveValue("#aa0000");
  await isDirty(page, false);
  // What is written here now keeps the other one's colour.
  await x(page).fill("12");
  await isDirty(page, true);
  // And while it is not saved, it stays whatever comes from the others.
  await colourField(other).fill("#00aa00");
  await role(other, "stream-prop-save").click();
  await expect.poll(async () => (await stored(page, "dvaja", first)).color).toBe("#00aa00");
  await expect(x(page)).toHaveValue("12");
  await isDirty(page, true);
  await other.close();
});

test("a change of another editor right after our save is not missed", async ({ page }) => {
  const { scene, first } = await seed(page, "hned-po");
  await openScene(page, scene);
  await openElement(page, first);
  // The answer to the save comes only after the change was told and read anew.
  let reads = 0;
  page.on("response", (of) => {
    if (/outputs\/hned-po\/def/.test(of.url())) reads += 1;
  });
  await page.route(/\/elements\/\d+$/, async (route) => {
    if (route.request().method() !== "PATCH") return route.fallback();
    const before = reads;
    const answerOfServer = await route.fetch();
    await expect.poll(() => reads).toBeGreaterThan(before);
    await page.waitForTimeout(300);
    return route.fulfill({ response: answerOfServer });
  });
  await x(page).fill("7");
  await role(page, "stream-prop-save").click();
  await expect(role(page, "toast")).toContainText("Uložené.");
  await isDirty(page, false);
  await page.unrouteAll({ behavior: "wait" });

  const change = await page.request.patch(api(`/elements/${first}`), { data: colour("#00aa00", 9) });
  expect(change.ok()).toBeTruthy();
  await expect(colourField(page)).toHaveValue("#00aa00");
  await expect(x(page)).toHaveValue("9");
  await isDirty(page, false);
});

test("a question asked from the picture is answered from the keyboard", async ({ page }) => {
  const { scene, first, second } = await seed(page, "klavesnica");
  await openScene(page, scene);
  await openElement(page, first);
  await x(page).fill("30");
  await isDirty(page, true);
  const inPicture = (id: number) =>
    page.locator(`[data-role="stream-overlay-element"][data-element-id="${id}"]`);
  const question = role(page, "question");

  // Beside them all, and on another element.
  const canvas = (await role(page, "stream-canvas-overlay").boundingBox())!;
  const press = [
    () => page.mouse.click(canvas.x + canvas.width * 0.5, canvas.y + canvas.height * 0.95),
    () => inPicture(second).click(),
  ];
  for (const ask of press) {
    await expect(role(page, "tap-shield")).toBeHidden();
    await ask();
    await expect(question).toHaveAttribute("data-open", "true");
    await expect(question).toContainText(DISCARD);
    await expect(role(page, "question-yes")).toBeFocused();
    // An arrow is not for the picture under the question.
    await page.keyboard.press("ArrowRight");
    await expect(x(page)).toHaveValue("30");
    await page.keyboard.press("Escape");
    await expect(question).toHaveAttribute("data-open", "false");
    await expect(inPicture(first)).toHaveAttribute("data-selected", "true");
    await expect(x(page)).toHaveValue("30");
  }

  await expect(role(page, "tap-shield")).toBeHidden();
  await inPicture(second).click();
  await expect(role(page, "question-yes")).toBeFocused();
  await expect(role(page, "tap-shield")).toBeHidden();
  await page.keyboard.press("Enter");
  await expect(inPicture(second)).toHaveAttribute("data-selected", "true");
  await expect(x(page)).toHaveValue("60");
});

test("a preset that is deleted late closes nothing of another preset", async ({ page }) => {
  const { scene, first } = await seed(page, "predvolby");
  const presets = (await (await page.request.get(api("/presets"))).json()) as {
    id: number;
    isActive: boolean;
  }[];
  const live = presets.find((one) => one.isActive)!.id;
  const gone = await make(page, "/presets", { name: "Na zmazanie", fromPresetId: live });
  const pick = async (id: number) => {
    const option = `[data-role="stream-preset-option"][data-preset-id="${id}"]`;
    await (await openMenu(page, "preset")).locator(option).click();
    await expect(role(page, "stream-editor")).toHaveAttribute("data-preset-id", String(id));
  };
  // The list says which one is on the stream.
  const list = await openMenu(page, "preset");
  await expect(list.locator(`[data-preset-id="${live}"]`)).toHaveAttribute("data-live", "true");
  await expect(list.locator(`[data-preset-id="${gone}"]`)).toHaveAttribute("data-live", "false");
  await page.keyboard.press("Escape");

  await pick(gone);
  const late = await hold(page, new RegExp(`/presets/${gone}$`), "DELETE");
  await pickInMenu(page, "preset", "stream-preset-delete");
  await answerQuestion(page, "Zmazať predvoľbu „Na zmazanie“", true);
  await late.came;

  await pick(live);
  await openScene(page, scene);
  await openElement(page, first);
  await x(page).fill("33");
  await isDirty(page, true);
  late.letGo();
  await expect(role(page, "toast")).toContainText("Predvoľba zmazaná.");
  await expect(page.locator(`[data-preset-id="${gone}"]`)).toHaveCount(0);
  await expect(sceneRow(page, scene)).toHaveAttribute("data-selected", "true");
  await expect(x(page)).toHaveValue("33");
  await isDirty(page, true);
});

test("an output whose making was taken back moves nothing when it is made", async ({ page }) => {
  await seed(page, "stary-vystup");
  const late = await hold(page, /\/stream\/api\/outputs$/, "POST");
  await pickInMenu(page, "output", "stream-output-new");
  await role(page, "stream-output-name").fill("Neskorý výstup");
  await role(page, "stream-output-save").click();
  await late.came;
  await role(page, "stream-output-cancel").click();

  await pickInMenu(page, "output", "stream-output-rename");
  await role(page, "stream-output-name").fill("Iné meno");
  await expect(role(page, "stream-output-save")).toBeEnabled();
  late.letGo();
  await expect(role(page, "toast")).toContainText("Výstup Neskorý výstup bol vytvorený.");
  await expect(role(page, "stream-output-form")).toBeVisible();
  await expect(role(page, "stream-output-name")).toHaveValue("Iné meno");
  await role(page, "stream-output-save").click();
  await expect(role(page, "toast")).toContainText("Výstup premenovaný na Iné meno.");
  await expectOutput(page, "stary-vystup");
  await expect(
    page.locator('[data-role="stream-output-option"][data-slug="neskory-vystup"]'),
  ).toHaveCount(1);
});

test("a preset that comes while a dialog is open says where it is", async ({ page }) => {
  await seed(page, "cakajuca-predvolba");
  const editor = role(page, "stream-editor");
  const edited = (await editor.getAttribute("data-preset-id"))!;
  const late = await hold(page, /\/stream\/api\/presets$/, "POST");
  await pickInMenu(page, "preset", "stream-preset-new");
  await giveName(page, "Čakajúca");
  await late.came;
  await pickInMenu(page, "output", "stream-output-rename");
  late.letGo();
  await expect(role(page, "toast")).toContainText("Predvoľba vytvorená, otvoríš ju v zozname predvolieb.");
  await expect(role(page, "stream-output-form")).toBeVisible();
  await expect(editor).toHaveAttribute("data-preset-id", edited);
});

test("a scene that comes late does not take the place of an open question", async ({ page }) => {
  const { scene, first, second } = await seed(page, "neskora-scena");
  await openScene(page, scene);
  await openElement(page, first);
  await x(page).fill("44");
  await isDirty(page, true);
  const late = await hold(page, /\/outputs\/neskora-scena\/scenes$/, "POST");
  await page.locator('[data-role="stream-scene-new"][data-kind="base"]').click();
  await giveName(page, "Neskorá scéna");
  await late.came;

  await page
    .locator(`[data-role="stream-element"][data-element-id="${second}"] [data-role="stream-element-delete"]`)
    .click();
  await expect(role(page, "question")).toContainText("Zmazať tento prvok?");
  late.letGo();
  await expect(role(page, "toast")).toContainText("Scéna pridaná.");
  await expect(role(page, "question")).toHaveAttribute("data-open", "true");
  await expect(role(page, "question")).toContainText("Zmazať tento prvok?");
  await answer(page, false);
  await expect(sceneRow(page, scene)).toHaveAttribute("data-selected", "true");
  await expect(x(page)).toHaveValue("44");
  await isDirty(page, true);
});

test("the browser asks before values that nobody saved go with the page", async ({ page }) => {
  const { scene, first } = await seed(page, "odchod");
  await openScene(page, scene);
  await openElement(page, first);
  await x(page).fill("21");
  await isDirty(page, true);
  // From another area, where the values are not seen.
  await page.locator('[data-role="stream-editor-tab"][data-tab="fonts"]').click();
  const asked = page.waitForEvent("dialog");
  const back = role(page, "stream-editor-back").click({ noWaitAfter: true });
  const dialog = await asked;
  expect(dialog.type()).toBe("beforeunload");
  await dialog.dismiss();
  await back;
  await page.locator('[data-role="stream-editor-tab"][data-tab="scenes"]').click();
  await expect(x(page)).toHaveValue("21");

  await role(page, "stream-prop-restore").click();
  await isDirty(page, false);
  page.once("dialog", (one) => {
    errors.push(`asked without a reason: ${one.type()}`);
    void one.accept();
  });
  await role(page, "stream-editor-back").click();
  await page.waitForURL("**/ui/operator**");
});

test("the time of a change says what holds, not what was refused", async ({ page }) => {
  await seed(page, "prechody");
  await openMenu(page, "transition-base");
  const ms = role(page, "stream-base-transition-ms");
  const fades = role(page, "stream-base-transition-toggle");
  const kept = async () =>
    (await (await page.request.get(api("/outputs/prechody/def"))).json()).baseTransitionMs;
  await ms.fill("900");
  await ms.blur();
  await expect.poll(kept).toBe(900);
  // What is no time gives the place back to the one that holds.
  for (const none of ["", "-5"]) {
    await ms.fill(none);
    await ms.blur();
    await expect(ms).toHaveValue("900");
  }
  // Nought is a cut; turned back, the fade is the one that is written there.
  await ms.fill("0");
  await ms.blur();
  await expect.poll(kept).toBe(0);
  await expect(fades).not.toBeChecked();
  await fades.click();
  await expect.poll(kept).toBe(900);
  await expect(ms).toHaveValue("900");

  await page.route(/\/outputs\/prechody$/, (route) =>
    route.request().method() === "PATCH"
      ? route.fulfill({ status: 500, json: { message: "disk je plný" } })
      : route.fallback(),
  );
  await fades.click();
  await expect(role(page, "toast")).toContainText("disk je plný");
  await expect(fades).toBeChecked();
  await ms.fill("100");
  await ms.blur();
  await expect(ms).toHaveValue("900");
});

test("a word about the range is about the element it was said of", async ({ page }) => {
  const { scene, first, second } = await seed(page, "rozsah");
  await openScene(page, scene);
  await openElement(page, first);
  const opacity = role(page, "stream-color-opacity");
  await opacity.fill("150");
  await opacity.blur();
  await expect(role(page, "stream-field-hint")).toHaveText("Rozsah 0–100");
  await openElement(page, second);
  await expect(role(page, "stream-field-hint")).toHaveCount(0);
});

test("a name of nothing but spaces is said to be none", async ({ page }) => {
  await seed(page, "medzery");
  await page.locator('[data-role="stream-scene-new"][data-kind="overlay"]').click();
  await expect(role(page, "name-wanted")).toHaveAttribute("data-open", "true");
  const field = role(page, "name-field");
  await field.fill("   ");
  await role(page, "name-yes").click();
  // The browser says at the field that it has to be filled in.
  await expect(field).toHaveValue("");
  await expect(field).toBeFocused();
  await expect(role(page, "name-wanted")).toHaveAttribute("data-open", "true");
});
