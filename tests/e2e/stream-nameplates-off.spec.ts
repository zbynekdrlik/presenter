/**
 * What is on the stream can always be taken off it, also a name plate that is in
 * no list any more, and a name that the server refused is not lost (#1142).
 */
import { test, expect, type Page } from "@playwright/test";
import { answer, attachEditorConsoleCollector, useTestServer } from "./support";
import { pickOutput, role } from "./stream-editor-support";

test.describe.configure({ timeout: 180_000 });

const app = useTestServer();
const errors: string[] = [];
const REFUSED = /Failed to load resource: the server responded with a status of 500/;

test.beforeEach(({ page }) => {
  errors.length = 0;
  attachEditorConsoleCollector(page, errors);
});
test.afterEach(() => expect(errors.filter((one) => !REFUSED.test(one)), "console clean").toEqual([]));

const plates = () => `${app.baseURL}/stream/api/outputs/stream/nameplates`;

async function open(page: Page, path: string): Promise<void> {
  await page.goto(app.baseURL + path);
  await page.waitForSelector('body[data-wasm-ready="true"]', { state: "attached" });
}

async function plate(page: Page, name: string): Promise<number> {
  const made = await page.request.post(plates(), {
    data: { primaryText: name, secondaryText: "hosť" },
  });
  expect(made.ok()).toBeTruthy();
  return ((await made.json()) as { id: number }).id;
}

const onStream = async (page: Page) => (await page.request.get(`${plates()}/active`)).json();
const row = (page: Page, id: number) =>
  page.locator(`[data-role="stream-nameplate"][data-nameplate-id="${id}"]`);

for (const [where, path] of [
  ["the editor", "/ui/stream?output=stream&tab=nameplates"],
  ["the operator's page", "/ui/operator/menovky"],
] as const) {
  test(`${where}: a deleted plate that is on the stream can be taken off it`, async ({ page }) => {
    const id = await plate(page, "Zmazaná Osoba");
    await open(page, path);
    const loose = role(page, "stream-nameplate-loose");
    await row(page, id).locator('[data-role="stream-nameplate-show"]').click();
    const off = row(page, id).locator('[data-role="stream-nameplate-hide"]');
    await expect(off).toHaveText("Naživo");
    // While it is in the list its row alone says it.
    await expect(loose).toHaveCount(0);

    await row(page, id).locator('[data-role="stream-nameplate-delete"]').click();
    await expect(role(page, "question")).toContainText("Zmazať menovku „Zmazaná Osoba“?");
    await expect(role(page, "question")).toContainText("Je na streame a zostane tam, kým ju nezložíš.");
    await answer(page, true);
    await expect(row(page, id)).toHaveCount(0);
    expect((await onStream(page)).primary).toBe("Zmazaná Osoba");
    await expect(loose).toContainText("Zmazaná Osoba");
    await expect(loose).toContainText("hosť");

    await loose.locator('[data-role="stream-nameplate-hide"]').click();
    await expect(loose).toHaveCount(0);
    await expect.poll(() => onStream(page)).toBeNull();
  });
}

test("a name that the server refused stays to be sent again", async ({ page }) => {
  await open(page, "/ui/stream?output=stream&tab=nameplates");
  const name = role(page, "stream-nameplate-new-name");
  const work = role(page, "stream-nameplate-new-role");
  await page.route(plates(), (route) =>
    route.request().method() === "POST"
      ? route.fulfill({ status: 500, json: { message: "disk je plný" } })
      : route.fallback(),
  );
  await name.fill("Odmietnutá Osoba");
  await work.fill("pastor");
  await role(page, "stream-nameplate-add-submit").click();
  await expect(role(page, "toast")).toContainText("disk je plný");
  await expect(name).toHaveValue("Odmietnutá Osoba");
  await expect(work).toHaveValue("pastor");

  await page.unrouteAll({ behavior: "wait" });
  await role(page, "stream-nameplate-add-submit").click();
  await expect(role(page, "toast")).toContainText("Menovka pridaná.");
  await expect(name).toHaveValue("");
  await expect(work).toHaveValue("");
});

test("a second press while the scene of the plates is being made makes nothing", async ({ page }) => {
  const made = await page.request.post(`${app.baseURL}/stream/api/outputs`, {
    data: { slug: "raz-staci", name: "Raz stačí" },
  });
  expect(made.ok()).toBeTruthy();
  await open(page, "/ui/stream?output=raz-staci&tab=nameplates");
  let sent = 0;
  await page.route("**/outputs/raz-staci/scenes", async (route) => {
    sent += 1;
    await page.waitForTimeout(600);
    return route.continue();
  });
  const key = role(page, "stream-nameplate-create-layer");
  await key.click();
  await expect(key).toBeDisabled();
  await expect(role(page, "toast")).toContainText("Scéna s menovkou je vytvorená a naživo.");
  await expect(key).toHaveCount(0);
  expect(sent).toBe(1);
});

test("a scene of the plates that gets no plate is taken back, so the next press can make it", async ({ page }) => {
  const made = await page.request.post(`${app.baseURL}/stream/api/outputs`, {
    data: { slug: "na-druhy-raz", name: "Na druhý raz" },
  });
  expect(made.ok()).toBeTruthy();
  await open(page, "/ui/stream?output=na-druhy-raz&tab=nameplates");
  await page.route(/\/scenes\/\d+\/elements$/, (route) =>
    route.fulfill({ status: 500, json: { message: "disk je plný" } }),
  );
  const key = role(page, "stream-nameplate-create-layer");
  await key.click();
  await expect(role(page, "toast")).toContainText("disk je plný");
  await page.unrouteAll({ behavior: "wait" });
  await expect(key).toBeEnabled();
  await key.click();
  await expect(role(page, "toast")).toContainText("Scéna s menovkou je vytvorená a naživo.");
  await expect(key).toHaveCount(0);
});

test("a refused name does not come back in the form of another output", async ({ page }) => {
  const made = await page.request.post(`${app.baseURL}/stream/api/outputs`, {
    data: { slug: "iny-vystup", name: "Iný výstup" },
  });
  expect(made.ok()).toBeTruthy();
  await open(page, "/ui/stream?output=stream&tab=nameplates");
  let letGo = () => {};
  const held = new Promise<void>((resolve) => (letGo = resolve));
  await page.route(plates(), async (route) => {
    if (route.request().method() !== "POST") return route.fallback();
    await held;
    return route.fulfill({ status: 500, json: { message: "disk je plný" } });
  });
  await role(page, "stream-nameplate-new-name").fill("Patrí inam");
  await role(page, "stream-nameplate-add-submit").click();
  await pickOutput(page, "iny-vystup");
  letGo();
  await expect(role(page, "toast")).toContainText("disk je plný");
  await expect(role(page, "stream-nameplate-new-name")).toHaveValue("");
});
