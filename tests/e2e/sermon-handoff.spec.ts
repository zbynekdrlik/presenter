/**
 * #851 H1 — the sermon reaches the service without a middleman: the operator's
 * console lists today's sermon and plays its stored slides in the prepared
 * order, an empty slide between two topics (#1150) is a gap there and on the
 * tablet and takes the verse off the wall, the tablet opens on the sermon.
 */
import { test, expect, type Browser, type Page } from "@playwright/test";
import {
  assertMinTapTarget,
  assertNoHorizontalOverflow,
  attachConsoleErrorCollector,
  PHONE_390,
  useTestServer,
} from "./support";
import { role, sermonsOf, type SermonSlide } from "./sermon-support";

test.describe.configure({ timeout: 180_000 });

const app = useTestServer();

const sermons = sermonsOf(app);
const { json } = sermons;
const sermonOf = sermons.read;

/** A sermon of `serviceDate` (default: the server's today) with these verses. */
const sermon = async (title: string, verses: number[], serviceDate?: string) =>
  sermons.create(title, verses, serviceDate ?? (await json<{ today: string }>("/bible/sermons")).today);

/** The first word of the sermon's first verse deleted from its text. */
async function cutFirstWord(id: string) {
  const [place, verse, ...rest] = (await sermonOf(id)).text.split("\n");
  await sermons.write(id, [place, verse.trim().split(/\s+/).slice(1).join(" "), ...rest].join("\n"));
}

/** Two topics, an empty slide between them. */
async function twoTopics(title: string): Promise<{ id: string; slides: SermonSlide[] }> {
  const id = await sermon(title, [1, 4]);
  const { text } = await sermonOf(id);
  const { slides } = await sermons.write(id, text.replace("\n\n", "\n\n\n"));
  expect(slides.map((slide) => slide.mainText === "")).toEqual([false, true, false]);
  return { id, slides };
}

const removeSermons = async () => {
  for (const { id } of await json<{ id: string }[]>("/bible/sermons/today")) await sermons.remove(id);
};

test.beforeEach(async () => {
  await removeSermons();
  const prefs = await fetch(`${app.baseURL}/bible/preferences`, {
    method: "PUT",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ mainTranslation: "slk-seb", characterLimit: 320 }),
  });
  expect(prefs.ok).toBeTruthy();
});

async function openOperator(browser: Browser, viewport = PHONE_390) {
  const context = await browser.newContext({ ...viewport, baseURL: app.baseURL });
  const page = await context.newPage();
  const errors: string[] = [];
  attachConsoleErrorCollector(page, errors);
  await page.goto("/ui/operator/bible");
  await page.waitForSelector('body[data-wasm-ready="true"]', { state: "attached", timeout: 30_000 });
  await expect(role(page, "bible-console")).toHaveAttribute("data-books-translation", "slk-seb");
  await expect(role(page, "console-field")).toBeVisible();
  return { context, page, errors };
}

/** The text of the slide that goes to the wall next, as the phone shows it. */
const readyText = (page: Page) => role(page, "console-preview").locator(".slide-main");

const onWall = async () => JSON.stringify(await json<unknown>("/bible/active-slide"));

test("a tap previews the stored text, Zobraziť walks the prepared order", async ({ browser }) => {
  const id = await sermon("Viera", [1, 2]);
  await cutFirstWord(id);
  const stored = await sermonOf(id);
  const { context, page, errors } = await openOperator(browser);
  const triggers: string[] = [];
  const resolved: string[] = [];
  page.on("request", (request) => {
    const path = new URL(request.url()).pathname;
    if (path.endsWith("/trigger")) triggers.push(path);
    if (path === "/bible/trigger-slide") triggers.push(path);
    if (path === "/bible/resolve") resolved.push(path);
  });

  await expect(role(page, "console-prepared")).toBeVisible();
  await expect(role(page, "console-prepared-title")).toHaveText("Viera");
  const rows = role(page, "console-prepared-row");
  await expect(rows).toHaveCount(2);
  await expect(rows.first()).toContainText(stored.places[0].label);
  await assertMinTapTarget(rows, 44);
  await assertNoHorizontalOverflow(page);

  await rows.first().click();
  await expect(role(page, "bible-console")).toHaveAttribute("data-preview-ready", "true");
  await expect(readyText(page)).toHaveText(stored.slides[0].mainText);
  await expect(rows.first()).toHaveAttribute("aria-pressed", "true");
  expect(triggers, "a tap never shows").toEqual([]);
  expect(resolved, "the stored slide, never the whole verse").toEqual([]);

  await role(page, "console-show").click();
  await expect(readyText(page)).toHaveText(stored.slides[1].mainText);
  await expect(rows.nth(1)).toHaveAttribute("aria-pressed", "true");
  expect(triggers).toEqual([`/bible/presentations/${id}/slides/${stored.slides[0].id}/trigger`]);
  expect(await onWall()).toContain(stored.slides[0].mainText.slice(0, 30));

  await role(page, "console-show").click();
  await expect(role(page, "console-show")).toHaveText("Koniec kázne");
  expect(triggers).toHaveLength(2);
  expect(await onWall()).toContain(stored.slides[1].mainText.slice(0, 30));

  await role(page, "console-prev").click();
  await expect(readyText(page)).toHaveText(stored.slides[0].mainText);
  expect(errors).toEqual([]);
  await context.close();
});

test("typing hides the section and leaves the sermon, an emptied field brings it back", async ({ browser }) => {
  await sermon("Písanie", [1]);
  const { context, page, errors } = await openOperator(browser);
  await role(page, "console-prepared-row").click();
  await expect(role(page, "bible-console")).toHaveAttribute("data-preview-ready", "true");
  await role(page, "console-field").fill("zid 11 3");
  await expect(role(page, "console-prepared")).toHaveCount(0);
  await expect(role(page, "bible-console")).toHaveAttribute("data-preview-reference", "Hebrejom 11:3 (SEB)");
  await role(page, "console-field").fill("");
  await expect(role(page, "console-prepared")).toBeVisible();
  await expect(role(page, "console-prepared-row")).toHaveAttribute("aria-pressed", "false");
  expect(errors).toEqual([]);
  await context.close();
});

test("a verse the preacher adds or cuts reaches an open console, a sermon of another day does not", async ({ browser }) => {
  const id = await sermon("Živá", [1]);
  await sermon("Inokedy", [2], "2031-03-02");
  const { context, page, errors } = await openOperator(browser);
  await expect(role(page, "console-prepared-title")).toHaveCount(1);
  await role(page, "console-prepared-row").click();
  await expect(role(page, "bible-console")).toHaveAttribute("data-preview-ready", "true");

  await sermons.addVerses(id, 2);
  await expect(role(page, "console-prepared-row")).toHaveCount(2);
  await cutFirstWord(id);
  const stored = await sermonOf(id);
  await expect(readyText(page)).toHaveText(stored.slides[0].mainText);
  // A computer has the slides of the whole sermon beside it.
  await page.setViewportSize({ width: 1366, height: 768 });
  const cards = role(page, "slide-card").locator(".slide-main");
  await expect(cards).toHaveText(stored.slides.map((slide) => slide.mainText));
  await sermons.addVerses(id, 1);
  await cutFirstWord(id);
  await expect(cards).toHaveText((await sermonOf(id)).slides.map((slide) => slide.mainText));
  expect(errors).toEqual([]);
  await context.close();
});

test("a sermon deleted while it is picked leaves nothing to show", async ({ browser }) => {
  const id = await sermon("Zmazaná", [1]);
  const { context, page, errors } = await openOperator(browser);
  await role(page, "console-prepared-row").click();
  await expect(role(page, "bible-console")).toHaveAttribute("data-preview-ready", "true");
  await sermons.remove(id);
  await expect(role(page, "console-prepared")).toHaveCount(0);
  await expect(role(page, "console-show")).toBeDisabled();
  expect(errors).toEqual([]);
  await context.close();
});

test("a today's-sermons read cut off by a reload leaves no warning in the console", async ({ browser }) => {
  const context = await browser.newContext({ ...PHONE_390, baseURL: app.baseURL });
  const page = await context.newPage();
  const errors: string[] = [];
  attachConsoleErrorCollector(page, errors);
  // What a reload does to a read on its way: the fetch rejects as it is torn down.
  await page.route(/\/bible\/sermons\/today/, (route) => route.abort());
  const line = page.waitForEvent("console", (msg) => msg.text().startsWith("todays sermons"));
  await page.goto("/ui/operator/bible");
  expect((await line).type()).toBe("log");
  expect(errors.filter((text) => text.includes("todays sermons"))).toEqual([]);
  await context.close();
});

test("an empty slide between topics is a gap in the console and takes the verse off the wall", async ({ browser }) => {
  const { slides } = await twoTopics("Dve témy");
  const { context, page, errors } = await openOperator(browser);
  await expect(role(page, "console-prepared-row")).toHaveCount(2);
  const gap = role(page, "console-prepared-gap");
  await expect(gap).toHaveText("prázdny slajd");
  await assertMinTapTarget(gap, 44);
  await assertNoHorizontalOverflow(page);

  await role(page, "console-prepared-row").first().click();
  await expect(role(page, "bible-console")).toHaveAttribute("data-preview-ready", "true");
  await role(page, "console-show").click();
  // The next step is the empty slide, and it says so before it is taken.
  await expect(role(page, "console-show")).toHaveText("Zobraziť prázdny slajd");
  await expect(role(page, "console-preview").locator('[data-role="empty-slide"]')).toContainText("verš zo steny zmizne");
  await expect(gap).toHaveAttribute("aria-pressed", "true");
  const first = slides[0].mainText.slice(0, 30);
  await expect.poll(onWall).toContain(first);

  await role(page, "console-show").click();
  await expect.poll(onWall).not.toContain(first);
  const place = slides[2].mainReference.replace(/ \([^)]*\)$/, "");
  await expect(role(page, "console-show")).toHaveText(`Zobraziť ${place}`);
  await role(page, "console-show").click();
  await expect.poll(onWall).toContain(slides[2].mainText.slice(0, 30));
  expect(errors).toEqual([]);
  await context.close();
});

test("the tablet opens on today's sermon and redraws a later cut", async ({ browser }) => {
  await json("/bible/presentations", "POST", { name: "0 prvá podľa mena" });
  const id = await sermon("Dnešná", [1]);
  const context = await browser.newContext({ viewport: { width: 1024, height: 768 }, baseURL: app.baseURL });
  const page = await context.newPage();
  const errors: string[] = [];
  attachConsoleErrorCollector(page, errors);
  await page.goto("/ui/tablet");
  const row = page.locator(`[data-role="presentation-button"][data-presentation-id="${id}"]`);
  await expect(row).toHaveAttribute("data-active", "true");
  await expect(row.locator('[data-role="presentation-sermon"]')).toContainText("Kázeň ·");
  await cutFirstWord(id);
  const stored = await sermonOf(id);
  await expect(page.getByText(stored.slides[0].mainText, { exact: false }).first()).toBeVisible({ timeout: 15_000 });
  expect(errors).toEqual([]);
  await context.close();
});

test("the tablet shows the gap between topics, a tap on it takes the verse off the wall", async ({ browser }) => {
  const { id, slides } = await twoTopics("Dve témy na tablete");
  const context = await browser.newContext({ viewport: { width: 1024, height: 768 }, baseURL: app.baseURL });
  const page = await context.newPage();
  const errors: string[] = [];
  attachConsoleErrorCollector(page, errors);
  await page.goto("/ui/tablet");
  await expect(page.locator(`[data-role="presentation-button"][data-presentation-id="${id}"]`)).toHaveAttribute(
    "data-active",
    "true",
  );
  const cards = role(page, "tablet-slide");
  await expect(cards).toHaveCount(3);
  await expect(cards.nth(1)).toHaveText("prázdny slajd");
  await assertMinTapTarget(cards.nth(1), 44);
  // A band, not a card: the next topic is close.
  expect((await cards.nth(1).boundingBox())!.height).toBeLessThan((await cards.first().boundingBox())!.height);

  const first = slides[0].mainText.slice(0, 30);
  await cards.first().click();
  await expect(cards.first()).toHaveClass(/is-active/);
  await expect.poll(onWall).toContain(first);
  await cards.nth(1).click();
  await expect.poll(onWall).not.toContain(first);
  await expect(cards.first()).not.toHaveClass(/is-active/);
  expect(errors).toEqual([]);
  await context.close();
});

test("a hung sermon read leaves the tablet's list usable", async ({ browser }) => {
  const { id } = await json<{ id: string }>("/bible/presentations", "POST", { name: "Bez kázne" });
  const context = await browser.newContext({ viewport: { width: 1024, height: 768 }, baseURL: app.baseURL });
  const page = await context.newPage();
  const errors: string[] = [];
  attachConsoleErrorCollector(page, errors);
  await page.route("**/bible/sermons/today**", () => undefined);
  await page.goto("/ui/tablet");
  const row = page.locator(`[data-role="presentation-button"][data-presentation-id="${id}"]`);
  await row.click();
  await expect(row).toHaveAttribute("data-active", "true");
  expect(errors).toEqual([]);
  await context.close();
});
