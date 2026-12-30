/**
 * #842: create and rename stream outputs from the editor, and show the
 * selected output's OBS URL.
 *
 * Owner (2026-10-11): "vies dororbit dalsi stream vystup kde si spravim
 * dizajn". The operator types only a NAME; the slug (the `/stream/{slug}`
 * address of the OBS source and the Companion `output` option) is derived from
 * it, shown before saving, and never changes on a rename.
 *
 *  - Create: the derived address is previewed, the new output is selected
 *    (the bar, `?output=`, OBS URL) and the server has it with that name. The
 *    same name again is refused inline before any request.
 *  - Rename: the form starts from the current name, the bar shows the new
 *    name, and the slug and OBS URL stay.
 *  - Phone width: the open form causes no horizontal scroll.
 *
 * #855: delete an output from the bar. The page's question names the output,
 * its OBS address and what goes with it; „Nie" / Escape keep it; „Zmazať" removes it
 * from the bar and the server and moves the editor to the first remaining
 * output. The seeded `stream` output (Companion's default) has its button
 * disabled with the reason in the tooltip. A delete the server answers with a
 * real 404 (another operator was first) is a Slovak error toast plus a list
 * re-sync.
 *
 * Clean console is asserted last in every test.
 */
import { test, expect, type Page, type Response } from "@playwright/test";
import {
  answer,
  attachEditorConsoleCollector,
  useTestServer,
} from "./support";
import {
  answerQuestion,
  expectOutput,
  openMenu,
  openScene,
  pickInMenu,
  pickOutput,
  pressAddElement,
  role,
} from "./stream-editor-support";

type OutputSummary = { slug: string; name: string };

test.describe.configure({ timeout: 180_000 });

const app = useTestServer();

const outputRow = (page: Page, slug: string) =>
  page.locator(`[data-role="stream-output-option"][data-slug="${slug}"]`);
const urlField = (page: Page) => page.locator('[data-role="stream-output-url"]');
const outputForm = (page: Page) => page.locator('[data-role="stream-output-form"]');
const outputDialog = (page: Page) => page.locator('[data-role="stream-output-dialog"]');
const nameField = (page: Page) => page.locator('[data-role="stream-output-name"]');
const slugPreview = (page: Page) => page.locator('[data-role="stream-output-slug"]');
const saveButton = (page: Page) => page.locator('[data-role="stream-output-save"]');
const formError = (page: Page) => page.locator('[data-role="stream-output-error"]');
const deleteButton = (page: Page) => page.locator('[data-role="stream-output-delete"]');
const toast = (page: Page) => page.locator('[data-role="toast"]');
const sceneCard = (page: Page, id: number) =>
  page.locator(`[data-role="stream-scene"][data-scene-id="${id}"]`);

async function listOutputs(page: Page): Promise<OutputSummary[]> {
  const res = await page.request.get(`${app.baseURL}/stream/api/outputs`);
  expect(res.ok()).toBeTruthy();
  return (await res.json()) as OutputSummary[];
}

async function createOutput(page: Page, slug: string, name: string): Promise<void> {
  const res = await page.request.post(`${app.baseURL}/stream/api/outputs`, { data: { slug, name } });
  expect(res.ok(), `create output ${slug} -> ${res.status()}`).toBeTruthy();
}

/** HTTP status of an output's def: 200 while it exists, 404 once deleted. */
async function defStatus(page: Page, slug: string): Promise<number> {
  return (await page.request.get(`${app.baseURL}/stream/api/outputs/${slug}/def`)).status();
}

/** The slugs the bar's menu lists, in the order the operator sees them. */
async function barSlugs(page: Page): Promise<string[]> {
  return role(page, "stream-output-option").evaluateAll((rows) =>
    rows.map((row) => row.getAttribute("data-slug") ?? ""),
  );
}

async function openEditor(page: Page, output?: string): Promise<void> {
  const query = output ? `?output=${output}` : "";
  await page.goto(`${app.baseURL}/ui/stream${query}`);
  await page.waitForSelector('body[data-wasm-ready="true"]', { timeout: 30_000 });
  await expect(role(page, "stream-output-option")).not.toHaveCount(0, { timeout: 15_000 });
  if (output) {
    await expectOutput(page, output);
  }
}

/**
 * `openEditor` on `slug`, and wait until everything it reads of the output was
 * answered: the editor's own reads, and those of its two pictures of the output
 * (the scene's and the one of what is on air). A test that changes the output
 * behind the editor's back must not race them: a late one would 404 with a URL
 * of its own, or a "Načítanie zlyhalo" toast would replace the toast under test.
 */
async function openEditorSettled(page: Page, slug: string): Promise<void> {
  const of = `${app.baseURL}/stream/api/outputs/${slug}/`;
  const answered: string[] = [];
  const hear = (res: Response) => {
    if (res.url().startsWith(of) && res.request().method() === "GET") {
      answered.push(res.url().slice(of.length));
    }
  };
  page.on("response", hear);
  await openEditor(page, slug);
  const times = (what: string) => answered.filter((tail) => tail === what).length;
  await expect
    .poll(() => times("def") >= 3 && times("nameplates") >= 1 && times("nameplates/sample") >= 2)
    .toBe(true);
  page.off("response", hear);
}

test("#842 a new output is created from its name, selected, and its OBS URL shown", async ({
  page,
}) => {
  const errors: string[] = [];
  attachEditorConsoleCollector(page, errors);
  const n = Date.now() % 100_000;
  const name = `Výstup E2E ${n}`;
  const slug = `vystup-e2e-${n}`;

  await openEditor(page);
  const edited = page.locator('[data-role="stream-output-option"][aria-current="true"]');
  const current = await edited.getAttribute("data-slug");
  await expect(urlField(page)).toHaveValue(`${app.baseURL}/stream/${current}`);
  const before = (await listOutputs(page)).length;

  await pickInMenu(page, "output", "stream-output-new");
  await expect(outputForm(page)).toHaveAttribute("data-mode", "create");
  await nameField(page).fill(name);
  await expect(slugPreview(page)).toHaveText(`Adresa: /stream/${slug}`);
  await saveButton(page).click();

  await expect(outputDialog(page)).toBeHidden();
  await expectOutput(page, slug);
  await expect(outputRow(page, slug)).toHaveText(name);
  await expect(urlField(page)).toHaveValue(`${app.baseURL}/stream/${slug}`);
  await expect.poll(() => new URL(page.url()).searchParams.get("output")).toBe(slug);
  const outputs = await listOutputs(page);
  expect(outputs).toHaveLength(before + 1);
  expect(outputs.find((o) => o.slug === slug)?.name).toBe(name);

  // The same name again: refused inline, nothing is created.
  await pickInMenu(page, "output", "stream-output-new");
  await nameField(page).fill(name);
  await saveButton(page).click();
  await expect(formError(page)).toHaveText(`Výstup s adresou /stream/${slug} už existuje.`);
  expect(await listOutputs(page)).toHaveLength(before + 1);
  await page.locator('[data-role="stream-output-cancel"]').click();
  await expect(outputDialog(page)).toBeHidden();

  expect(errors, `editor console: ${errors.join(" | ")}`).toEqual([]);
});

test("#842 renaming an output changes its name only; the slug and OBS URL stay", async ({
  page,
}) => {
  const errors: string[] = [];
  attachEditorConsoleCollector(page, errors);
  const n = Date.now() % 100_000;
  const slug = `ren-842-${n}`;
  const created = await page.request.post(`${app.baseURL}/stream/api/outputs`, {
    data: { slug, name: `Pôvodný ${n}` },
  });
  expect(created.ok(), `create output -> ${created.status()}`).toBeTruthy();

  await openEditor(page, slug);
  await pickInMenu(page, "output", "stream-output-rename");
  await expect(outputForm(page)).toHaveAttribute("data-mode", "rename");
  await expect(nameField(page)).toHaveValue(`Pôvodný ${n}`);
  await expect(slugPreview(page)).toHaveCount(0);
  await nameField(page).fill(`Nový názov ${n}`);
  await saveButton(page).click();

  await expect(outputDialog(page)).toBeHidden();
  await expect(outputRow(page, slug)).toHaveText(
    `Nový názov ${n}`,
    { timeout: 15_000 },
  );
  await expectOutput(page, slug);
  await expect(urlField(page)).toHaveValue(`${app.baseURL}/stream/${slug}`);
  const renamed = (await listOutputs(page)).find((o) => o.slug === slug);
  expect(renamed?.name).toBe(`Nový názov ${n}`);

  expect(errors, `editor console: ${errors.join(" | ")}`).toEqual([]);
});

test("#842 the output bar with its form open fits a phone without horizontal scroll", async ({
  page,
}) => {
  const errors: string[] = [];
  attachEditorConsoleCollector(page, errors);
  await page.setViewportSize({ width: 360, height: 740 });

  await openEditor(page);
  await pickInMenu(page, "output", "stream-output-new");
  await nameField(page).fill("Veľmi dlhý názov nového výstupu pre test");
  await expect(slugPreview(page)).toBeVisible();
  const overflow = await page.evaluate(
    () => document.documentElement.scrollWidth - document.documentElement.clientWidth,
  );
  expect(overflow, "horizontal overflow in px").toBeLessThanOrEqual(0);

  expect(errors, `editor console: ${errors.join(" | ")}`).toEqual([]);
});

test("#842 the rename form is always about the output that the bar says", async ({
  page,
}) => {
  const errors: string[] = [];
  attachEditorConsoleCollector(page, errors);
  const n = Date.now() % 100_000;
  const first = `sw-a-842-${n}`;
  const second = `sw-b-842-${n}`;
  for (const [slug, name] of [
    [first, `Prvý ${n}`],
    [second, `Druhý ${n}`],
  ]) {
    const res = await page.request.post(`${app.baseURL}/stream/api/outputs`, { data: { slug, name } });
    expect(res.ok(), `create ${slug} -> ${res.status()}`).toBeTruthy();
  }

  await openEditor(page, first);
  await pickInMenu(page, "output", "stream-output-rename");
  await expect(nameField(page)).toHaveValue(`Prvý ${n}`);
  // The dialog lies over the bar: another output can be picked only after it.
  await page.keyboard.press("Escape");
  await expect(outputDialog(page)).toBeHidden();
  await pickOutput(page, second);
  await expectOutput(page, second);
  await pickInMenu(page, "output", "stream-output-rename");
  await expect(nameField(page)).toHaveValue(`Druhý ${n}`);
  await page.keyboard.press("Escape");

  const outputs = await listOutputs(page);
  expect(outputs.find((o) => o.slug === first)?.name).toBe(`Prvý ${n}`);
  expect(outputs.find((o) => o.slug === second)?.name).toBe(`Druhý ${n}`);

  expect(errors, `editor console: ${errors.join(" | ")}`).toEqual([]);
});

test("#842 a click on the OBS URL selects all of it, and an empty rename is refused inline", async ({
  page,
}) => {
  const errors: string[] = [];
  attachEditorConsoleCollector(page, errors);
  await openEditor(page);

  await openMenu(page, "output");
  // The second click lands on the already focused field: no focus event, and
  // the click alone would collapse the selection to a caret.
  await urlField(page).click();
  await urlField(page).click();
  const selection = await urlField(page).evaluate((el) => {
    const input = el as HTMLInputElement;
    return { start: input.selectionStart, end: input.selectionEnd, length: input.value.length };
  });
  expect(selection.length).toBeGreaterThan(0);
  expect(selection).toEqual({ start: 0, end: selection.length, length: selection.length });

  await pickInMenu(page, "output", "stream-output-rename");
  await nameField(page).fill("   ");
  await saveButton(page).click();
  await expect(formError(page)).toHaveText("Zadaj názov výstupu.");

  expect(errors, `editor console: ${errors.join(" | ")}`).toEqual([]);
});

test("#855 an output is deleted from the bar after a confirmation, and the editor moves to the first remaining one", async ({
  page,
}) => {
  const errors: string[] = [];
  attachEditorConsoleCollector(page, errors);
  const n = Date.now() % 100_000;
  const slug = `del-855-${n}`;
  const name = `Na zmazanie ${n}`;
  await createOutput(page, slug, name);
  const scene = await page.request.post(`${app.baseURL}/stream/api/outputs/${slug}/scenes`, {
    data: { name: `Scéna ${n}`, kind: "base" },
  });
  expect(scene.ok(), `create scene -> ${scene.status()}`).toBeTruthy();
  const sceneId = (await scene.json()).id as number;

  await openEditor(page, slug);
  const question = role(page, "question");
  await expect(sceneCard(page, sceneId)).toBeVisible({ timeout: 15_000 });
  await expect(deleteButton(page)).toBeEnabled();

  // The question names the output, its OBS address and what goes with it, and
  // nothing is deleted before it is answered.
  await pickInMenu(page, "output", "stream-output-delete");
  await expect(question).toHaveAttribute("data-open", "true");
  await expect(question).toContainText(`Zmazať výstup „${name}“?`);
  await expect(question).toContainText(`${app.baseURL}/stream/${slug}`);
  await expect(question).toContainText("scény, prvky a menovky");
  expect(await defStatus(page, slug)).toBe(200);

  // „Nie" keeps the output.
  await answer(page, false);
  expect(await defStatus(page, slug)).toBe(200);
  await expectOutput(page, slug);

  // Escape cancels too.
  await pickInMenu(page, "output", "stream-output-delete");
  await expect(question).toHaveAttribute("data-open", "true");
  await page.keyboard.press("Escape");
  await expect(question).toHaveAttribute("data-open", "false");
  expect(await defStatus(page, slug)).toBe(200);
  await expectOutput(page, slug);

  // „Zmazať": gone from the bar and the server, the editor is on the first
  // remaining output.
  const first = (await barSlugs(page)).find((candidate) => candidate !== slug);
  expect(first, "another output exists").toBeTruthy();
  const firstDef = await page.request.get(`${app.baseURL}/stream/api/outputs/${first}/def`);
  const firstScenes = ((await firstDef.json()) as { scenes: Array<{ id: number }> }).scenes;
  await pickInMenu(page, "output", "stream-output-delete");
  await answer(page, true);

  await expect(outputRow(page, slug)).toHaveCount(0, {
    timeout: 15_000,
  });
  await expectOutput(page, first as string);
  await expect(urlField(page)).toHaveValue(`${app.baseURL}/stream/${first}`);
  await expect.poll(() => new URL(page.url()).searchParams.get("output")).toBe(first);
  await expect(toast(page)).toHaveText(`Výstup ${name} bol zmazaný.`);
  await expect(toast(page)).toHaveAttribute("data-variant", "success");
  await expect(sceneCard(page, sceneId)).toHaveCount(0);
  if (firstScenes.length > 0) {
    await expect(sceneCard(page, firstScenes[0].id)).toBeVisible({ timeout: 15_000 });
  }
  expect(await defStatus(page, slug), "the deleted output's def is gone").toBe(404);
  expect((await listOutputs(page)).some((output) => output.slug === slug)).toBe(false);

  // The deleted output does not come back after a reload.
  await page.reload();
  await page.waitForSelector('body[data-wasm-ready="true"]', { timeout: 30_000 });
  await expect(role(page, "stream-output-option")).not.toHaveCount(0, { timeout: 15_000 });
  await expectOutput(page, first as string);
  await expect(outputRow(page, slug)).toHaveCount(0);

  expect(errors, `editor console: ${errors.join(" | ")}`).toEqual([]);
});

test("#855 the seeded stream output cannot be deleted, and the button follows the selected output", async ({
  page,
}) => {
  const errors: string[] = [];
  attachEditorConsoleCollector(page, errors);
  const n = Date.now() % 100_000;
  const slug = `keep-855-${n}`;
  await createOutput(page, slug, `Ostáva ${n}`);

  await openEditor(page, "stream");
  await expect(deleteButton(page)).toBeDisabled();
  await expect(deleteButton(page)).toHaveAttribute(
    "title",
    "Predvolený výstup pre Companion – nedá sa zmazať",
  );

  await pickOutput(page, slug);
  await expectOutput(page, slug);
  await expect(deleteButton(page)).toBeEnabled();
  await pickOutput(page, "stream");
  await expectOutput(page, "stream");
  await expect(deleteButton(page)).toBeDisabled();

  expect(await defStatus(page, "stream"), "the stream output still exists").toBe(200);
  expect(await defStatus(page, slug), "the other output was not touched").toBe(200);

  expect(errors, `editor console: ${errors.join(" | ")}`).toEqual([]);
});

test("#855 a delete of an output another operator already removed is an error toast and re-syncs the bar", async ({
  page,
}) => {
  // The refused DELETE is a REAL 404 (the output was removed behind the
  // editor's back), and Chrome logs it as a console error by itself. Collect
  // exactly that line apart, scoped by its URL; every other line stays an error.
  const errors: string[] = [];
  const refusals: string[] = [];
  const n = Date.now() % 100_000;
  const slug = `race-855-${n}`;
  const deleteUrl = `${app.baseURL}/stream/api/outputs/${slug}`;
  page.on("console", (msg) => {
    const type = msg.type();
    if (type !== "error" && type !== "warning") return;
    const url = msg.location()?.url ?? "";
    if (msg.text().includes("Failed to load resource") && url === deleteUrl) {
      refusals.push(`${msg.text()} ${url}`);
      return;
    }
    errors.push(`[${type}] ${msg.text()}`);
  });
  page.on("pageerror", (err) => errors.push(`[pageerror] ${err.message}`));
  await createOutput(page, slug, `Súbeh ${n}`);

  await openEditorSettled(page, slug);
  const first = (await barSlugs(page)).find((candidate) => candidate !== slug);
  expect(first, "another output exists").toBeTruthy();
  const removed = await page.request.delete(deleteUrl);
  expect(removed.status(), "the output is removed behind the editor's back").toBe(204);

  await pickInMenu(page, "output", "stream-output-delete");
  await answer(page, true);
  await expect(toast(page)).toHaveText("Výstup už neexistuje.");
  await expect(toast(page)).toHaveAttribute("data-variant", "error");

  // The list re-syncs: the vanished output leaves the bar, the editor moves on.
  await expect(outputRow(page, slug)).toHaveCount(0, {
    timeout: 15_000,
  });
  await expectOutput(page, first as string);

  await expect.poll(() => refusals.length, { message: refusals.join(" | ") }).toBe(1);
  expect(
    refusals.every((line) => /status of 404\b/.test(line)),
    `only a 404 for the DELETE: ${refusals.join(" | ")}`,
  ).toBeTruthy();
  // Re-checked last, so a late second refusal still fails the test.
  expect(refusals, "exactly the one refused DELETE").toHaveLength(1);
  expect(errors, `editor console: ${errors.join(" | ")}`).toEqual([]);
});

test("#855 a long output name and the delete confirmation fit a phone without horizontal scroll", async ({
  page,
}) => {
  const errors: string[] = [];
  attachEditorConsoleCollector(page, errors);
  const n = Date.now() % 100_000;
  const slug = `phone-855-${n}`;
  // ~90 characters WITHOUT a space: it stands in the bar, in its menu and in the
  // question, and none may widen the page.
  await createOutput(page, slug, `${"Dlhý".repeat(22)}${n}`);
  await page.setViewportSize({ width: 360, height: 740 });

  const overflowPx = () =>
    page.evaluate(
      () => document.documentElement.scrollWidth - document.documentElement.clientWidth,
    );

  await openEditor(page, slug);
  expect(await overflowPx(), "overflow with the long name in the bar").toBeLessThanOrEqual(
    0,
  );
  await pickInMenu(page, "output", "stream-output-delete");
  await expect(role(page, "question")).toBeVisible();
  await expect(role(page, "question-yes")).toBeInViewport({ ratio: 1 });
  await expect(role(page, "question-no")).toBeInViewport({ ratio: 1 });
  expect(await overflowPx(), "overflow with the question open").toBeLessThanOrEqual(0);

  expect(errors, `editor console: ${errors.join(" | ")}`).toEqual([]);
});

test("#855 deleting an output with an unsaved element asks one question that says so: „Nie“ keeps everything, „Zmazať“ deletes", async ({
  page,
}) => {
  const errors: string[] = [];
  attachEditorConsoleCollector(page, errors);
  const n = Date.now() % 100_000;
  const slug = `dirty-855-${n}`;
  const name = `Rozpracovaný ${n}`;
  await createOutput(page, slug, name);
  const scene = await page.request.post(`${app.baseURL}/stream/api/outputs/${slug}/scenes`, {
    data: { name: `Scéna ${n}`, kind: "base" },
  });
  expect(scene.ok(), `create scene -> ${scene.status()}`).toBeTruthy();
  const sceneId = (await scene.json()).id as number;

  await openEditor(page, slug);
  await expect(sceneCard(page, sceneId)).toBeVisible({ timeout: 15_000 });
  const first = (await barSlugs(page)).find((candidate) => candidate !== slug);
  expect(first, "another output exists").toBeTruthy();

  // A new colour element, selected, with an UNSAVED frame edit (the default
  // frame is x=10, w=80, so 15 is inside the allowed range and differs).
  await openScene(page, sceneId);
  await pressAddElement(page, "color");
  await expect(
    page.locator('[data-role="stream-overlay-element"][data-selected="true"]'),
  ).toHaveCount(1, { timeout: 15_000 });
  const frameX = page.locator('[data-role="stream-frame-x"]');
  const saveProps = page.locator('[data-role="stream-prop-save"]');
  await frameX.fill("15");
  await expect(saveProps).toHaveAttribute("data-dirty", "true");

  // „Nie": the output and the edit stay.
  await pickInMenu(page, "output", "stream-output-delete");
  await answerQuestion(page, "Neuložené zmeny otvoreného prvku sa zahodia.", false);
  expect(await defStatus(page, slug)).toBe(200);
  await expectOutput(page, slug);
  await expect(frameX).toHaveValue("15");
  await expect(saveProps).toHaveAttribute("data-dirty", "true");

  // „Zmazať": the output is deleted and the editor moves on, with no second
  // question about the edit. While the server deletes it, no picture of it is
  // opened: it would ask for what is gone.
  const opened: string[] = [];
  page.on("request", (request) => {
    if (request.url().includes(`/stream/${slug}`)) {
      opened.push(request.url());
    }
  });
  await page.route(`**/stream/api/outputs/${slug}`, async (route) => {
    await new Promise((resolve) => setTimeout(resolve, 1_000));
    await route.continue();
  });
  await pickInMenu(page, "output", "stream-output-delete");
  await answerQuestion(page, "Neuložené zmeny otvoreného prvku sa zahodia.", true);
  await expect(outputRow(page, slug)).toHaveCount(0, {
    timeout: 15_000,
  });
  await expectOutput(page, first as string);
  await expect(page.locator('[data-role="stream-element-panel"]')).toHaveCount(0);
  await expect(toast(page)).toHaveText(`Výstup ${name} bol zmazaný.`);
  expect(await defStatus(page, slug), "the output is deleted").toBe(404);
  expect(opened, "no picture of an output that is being deleted").toEqual([]);
  await expect(role(page, "question"), "nothing more is asked").toHaveAttribute("data-open", "false");

  expect(errors, `editor console: ${errors.join(" | ")}`).toEqual([]);
});
