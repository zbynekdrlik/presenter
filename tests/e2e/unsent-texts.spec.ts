/**
 * What somebody wrote is never lost on its way to the server (#1142, step 7):
 * not when the network drops out, not when the server is away, and not when
 * the page is closed over it. The same rules hold for every text the pages
 * save by themselves: a song's slide, a saved place, a sermon. The nameplates,
 * whose rules these are, have their own tests (`operator-nameplates.spec.ts`).
 */
import { test, expect, type APIRequestContext, type Browser, type Page } from "@playwright/test";
import { goDeaf, routeLive, type LiveLine } from "./live-line";
import { CUT_OFF, dropDeliberate, role, saved, sermonsOf, startEditing, text } from "./sermon-support";
import { finish, openStudy } from "./study-support";
import { attachConsoleErrorCollector, PHONE_390, useTestServer } from "./support";

test.describe.configure({ timeout: 180_000 });

const app = useTestServer();
const sermons = sermonsOf(app);

type Song = { id: string; slides: string[] };

const SLIDE_SAVE = /\/presentations\/[^/]+\/slides\/[^/]+$/;
const PLACE_SAVE = /\/bible\/study\/bookmarks\/text$/;
const SERMON_SAVE = /\/bible\/sermons\/[^/]+\/text$/;

let library = "";

test.beforeAll(async () => {
  library = (await sermons.json<{ id: string }>("/libraries", "POST", { name: "Neodoslané texty" })).id;
});

async function newSong(name: string): Promise<Song> {
  const { presentation } = await sermons.json<{ presentation: { id: string; slides: { id: string }[] } }>(
    `/libraries/${library}/presentations`,
    "POST",
    { name, slides: [{ main: "Jednotka" }, { main: "Dvojka" }] },
  );
  return { id: presentation.id, slides: presentation.slides.map((slide) => slide.id) };
}

/** The first line of the song's slide, as the server has it. */
async function stored(song: Song, slide = 0): Promise<string> {
  const { presentation } = await sermons.json<{ presentation: { slides: { content: { main: { value: string } } }[] } }>(
    `/presentations/${song.id}`,
  );
  return presentation.slides[slide].content.main.value;
}

type Operator = { page: Page; errors: string[] };

/** As the operator goes from one song to another. */
async function openFromTheLibrary(page: Page, song: Song): Promise<void> {
  const entry = page.locator(`[data-role="presentation-item"][data-presentation-id="${song.id}"]`);
  if ((await entry.count()) === 0) {
    await page.locator('[data-role="library-more"]').click();
    await page.locator(`[data-role="library-row"][data-library-id="${library}"] .operator__list-button`).click();
  }
  await entry.click();
  await expect(field(page, song)).toBeVisible();
}

/** The operator's page on `song`, in the edit mode. */
async function openSong(browser: Browser, song: Song): Promise<Operator> {
  const page = await browser.newPage();
  const errors: string[] = [];
  attachConsoleErrorCollector(page, errors);
  await page.addInitScript((id) => {
    if (sessionStorage.getItem("presenter:currentPresentationId")) return;
    sessionStorage.setItem("presenter:currentPresentationId", JSON.stringify(id));
  }, song.id);
  await page.goto(new URL("/ui/operator", app.baseURL).toString());
  await expect(field(page, song)).toHaveCount(0);
  await expect(page.locator(`[data-slide-id="${song.slides[0]}"]`)).toBeVisible({ timeout: 30_000 });
  await page.locator('[data-role="mode-toggle"][data-mode="edit"]').click();
  await expect(field(page, song)).toBeVisible();
  return { page, errors };
}

const field = (page: Page, song: Song, slide = 0) =>
  page.locator(`[data-slide-id="${song.slides[slide]}"] textarea[data-field="main"]`);
const note = (page: Page, song: Song) =>
  page.locator(`[data-slide-id="${song.slides[0]}"] [data-role="slide-save-indicator"]`);

async function close({ page, errors }: Operator, ...deliberate: string[]): Promise<void> {
  dropDeliberate({ errors }, ...deliberate);
  const kept = errors.filter((line) => !deliberate.some((part) => line.includes(part)));
  await page.close();
  expect(kept).toEqual([]);
}

test("a slide's text that did not reach the server goes out again by itself", async ({ browser }) => {
  const song = await newSong("Výpadok siete");
  const operator = await openSong(browser, song);
  const { page } = operator;
  let refused = 0;
  await page.route(SLIDE_SAVE, (route) => {
    if (route.request().method() !== "PATCH" || refused === 2) return route.continue();
    refused += 1;
    return route.abort();
  });
  await field(page, song).fill("Prepísané");
  await field(page, song).blur();
  await expect(note(page, song)).toHaveAttribute("data-status", "failed");
  // Nobody touches the page.
  await expect.poll(() => stored(song), { timeout: 20_000 }).toBe("Prepísané");
  expect(refused).toBe(2);
  await expect(note(page, song)).toHaveCount(0, { timeout: 10_000 });
  await expect(field(page, song)).toHaveValue("Prepísané");
  await close(operator, ...CUT_OFF);
});

test("a slide's text is stored when the page is closed over it", async ({ browser }) => {
  const song = await newSong("Zavretá stránka");
  const operator = await openSong(browser, song);
  const { page } = operator;
  // The caret stays in the field: nothing but the page's end can send it.
  await field(page, song).fill("Dopísané v poslednej chvíli");
  await page.goto("about:blank");
  await expect.poll(() => stored(song), { timeout: 10_000 }).toBe("Dopísané v poslednej chvíli");
  await close(operator);
});

test("a slide's unsaved text is there when its song is opened again", async ({ browser }) => {
  const [song, other] = [await newSong("Rozpísaná pieseň"), await newSong("Iná pieseň")];
  const operator = await openSong(browser, song);
  const { page } = operator;
  let isDown = true;
  await page.route(SLIDE_SAVE, (route) =>
    isDown && route.request().method() === "PATCH" ? route.abort() : route.continue(),
  );
  await field(page, song).fill("Rozpísané");
  await field(page, song).blur();
  await expect(note(page, song)).toHaveAttribute("data-status", "failed");
  await openFromTheLibrary(page, other);
  await openFromTheLibrary(page, song);
  await expect(field(page, song)).toHaveValue("Rozpísané");
  await expect(note(page, song)).toHaveAttribute("data-status", "failed");
  expect(await stored(song)).toBe("Jednotka");
  isDown = false;
  await page.evaluate(() => window.dispatchEvent(new Event("online")));
  await expect.poll(() => stored(song), { timeout: 10_000 }).toBe("Rozpísané");
  await close(operator, ...CUT_OFF);
});


test("a slide's text the server refuses is not sent again and again", async ({ browser }) => {
  const song = await newSong("Odmietnutý text");
  const operator = await openSong(browser, song);
  const { page } = operator;
  let sent = 0;
  await page.route(SLIDE_SAVE, (route) => {
    if (route.request().method() !== "PATCH") return route.continue();
    sent += 1;
    return route.fulfill({ status: 422, json: { message: "Text je príliš dlhý" } });
  });
  await field(page, song).fill("Neprijateľné");
  await field(page, song).blur();
  await expect(note(page, song)).toHaveAttribute("data-status", "failed");
  // Longer than the pause before the first retry.
  await page.waitForTimeout(3_000);
  expect(sent).toBe(1);
  await expect(field(page, song)).toHaveValue("Neprijateľné");
  await close(operator, "422");
});

async function savedPlace(request: APIRequestContext): Promise<number> {
  const response = await request.post(new URL("/bible/study/bookmarks", app.baseURL).toString(), {
    data: { name: "Hebrejom 11:1", translation: "slk-seb", bookCode: "HEB", chapter: 11, verse: 1, verseEnd: 1 },
  });
  return (await response.json()).id;
}

const placeText = async (id: number) => {
  const places = await sermons.json<{ id: number; edited: string | null }[]>("/bible/study/bookmarks");
  return places.find((place) => place.id === id)?.edited;
};

test("a saved place's text outlives a login that ran out", async ({ browser, request }) => {
  const id = await savedPlace(request);
  const opened = await openStudy(browser, app.baseURL, PHONE_390);
  const { page } = opened;
  let isLoggedOut = true;
  await page.route(PLACE_SAVE, (route) =>
    isLoggedOut ? route.fulfill({ status: 403, contentType: "text/html", body: "login" }) : route.continue(),
  );
  await role(page, "study-bookmarks").tap();
  await expect(role(page, "bookmarks")).toHaveAttribute("data-state", "ready");
  await role(page, "bookmarks-edit").tap();
  const edited = page.locator(`[data-bookmark-id="${id}"] [data-role="bookmark-edit"]`);
  await edited.fill("Moje slová.");
  await expect(role(page, "study-notice")).toContainText("Úprava sa zatiaľ neuložila");
  await expect(edited).toHaveValue("Moje slová.");
  isLoggedOut = false;
  await expect.poll(() => placeText(id), { timeout: 15_000 }).toBe("Moje slová.");
  dropDeliberate(opened, "403", "trying again");
  await finish(opened);
});

test("a sermon's text goes out as soon as the server is back, with nobody touching the page", async ({ browser }) => {
  const id = await sermons.create("Reštart servera", [1]);
  let line: LiveLine | undefined;
  let isDown = true;
  let tries = 0;
  const opened = await openStudy(browser, app.baseURL, PHONE_390, `/ui/study?view=sermon&id=${id}`, null, async (page) => {
    line = await routeLive(page);
    await page.route(SERMON_SAVE, (route) => {
      if (!isDown) return route.continue();
      tries += 1;
      return route.abort();
    });
  });
  const { page } = opened;
  await expect(role(page, "sermon-item")).toBeVisible();
  await startEditing(page);
  await text(page).fill("Napísané počas reštartu");
  await expect(role(page, "sermon-save")).toHaveAttribute("data-save-state", "error");
  // Its own tries (after 2, 5 and 15 s) have ended: it waits for a sign.
  await expect.poll(() => tries, { timeout: 40_000 }).toBe(4);
  const dying = await goDeaf(line!);
  isDown = false;
  await dying.close({ code: 4000, reason: "restart" });
  await saved(page);
  await expect.poll(async () => (await sermons.read(id)).text).toBe("Napísané počas reštartu");
  dropDeliberate(opened, ...CUT_OFF);
  await finish(opened);
});
