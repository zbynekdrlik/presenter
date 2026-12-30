/**
 * What somebody wrote is never lost on its way to the server (#1142, step 7):
 * not when the network drops out, not when the server is away, and not when
 * the page is closed over it. The same rules hold for every text the pages
 * save by themselves: a song's slide, a slide prepared on Biblia, a saved place,
 * a sermon, a nameplate (more about those in `operator-nameplates.spec.ts`).
 */
import { test, expect, type APIRequestContext, type Browser, type Page } from "@playwright/test";
import { holdWrites } from "./held-writes";
import { goDeaf, routeLive, type LiveLine } from "./live-line";
import { CUT_OFF, dropDeliberate, HEB_11_1_LINE, role, saved, sermonsOf, startEditing, text } from "./sermon-support";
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
    await page.locator(`[data-role="library-row"][data-library-id="${library}"] [data-role="library-row-open"]`).click();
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
  await page.goto(new URL("/healthz", app.baseURL).toString());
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

test("the note of a text that failed goes once it is stored, also when it went before its own retry", async ({ browser }) => {
  const song = await newSong("Poznámka ostala visieť");
  const operator = await openSong(browser, song);
  const { page } = operator;
  let isDown = true;
  await page.route(SLIDE_SAVE, (route) =>
    isDown && route.request().method() === "PATCH" ? route.abort() : route.continue(),
  );
  await field(page, song).fill("Prvý pokus");
  await field(page, song).blur();
  await expect(note(page, song)).toHaveAttribute("data-status", "failed");
  isDown = false;
  await page.evaluate(() => window.dispatchEvent(new Event("online")));
  await expect.poll(() => stored(song)).toBe("Prvý pokus");
  // Past "Uložené ✓" (2 s) and the retry the failure was given (2 s).
  await page.waitForTimeout(5_000);
  await expect(note(page, song)).toHaveCount(0);
  await close(operator, ...CUT_OFF);
});

test("what is typed while another song is loading is stored", async ({ browser }) => {
  const [song, other] = [await newSong("Písaná pieseň"), await newSong("Pomaly načítaná")];
  const operator = await openSong(browser, song);
  const { page } = operator;
  await openFromTheLibrary(page, song);
  let release = () => {};
  const released = new Promise<void>((resolve) => (release = resolve));
  await page.route(`**/presentations/${other.id}`, async (route) => {
    await released;
    await route.continue();
  });
  const asked = page.waitForRequest(`**/presentations/${other.id}`);
  await page.locator(`[data-role="presentation-item"][data-presentation-id="${other.id}"]`).click();
  await asked;
  await field(page, song).fill("Dopísané počas načítania");
  release();
  await expect(field(page, other)).toBeVisible();
  await expect.poll(() => stored(song)).toBe("Dopísané počas načítania");
  expect(await stored(other)).toBe("Jednotka");
  await close(operator);
});

test("a text that goes out again by itself does not write over what somebody else wrote meanwhile", async ({ browser }) => {
  const song = await newSong("Dvaja autori");
  const operator = await openSong(browser, song);
  const { page } = operator;
  let isDown = true;
  let sent = 0;
  await page.route(SLIDE_SAVE, (route) => {
    if (route.request().method() !== "PATCH") return route.continue();
    sent += 1;
    return isDown ? route.abort() : route.continue();
  });
  await field(page, song).fill("Moje");
  await field(page, song).blur();
  await expect(note(page, song)).toHaveAttribute("data-status", "failed");
  await sermons.json(`/presentations/${song.id}/slides/${song.slides[0]}`, "PATCH", {
    main: "Od niekoho iného",
    translation: "",
    stage: "",
  });
  isDown = false;
  // The window comes back to the front: the field gets its focus again, and the
  // next click takes it. Nobody typed.
  const leaveAsItWas = async () => {
    await field(page, song).focus();
    await field(page, song).blur();
  };
  await leaveAsItWas();
  await page.evaluate(() => window.dispatchEvent(new Event("online")));
  await page.waitForTimeout(4_000);
  await leaveAsItWas();
  await page.waitForTimeout(1_000);
  expect(await stored(song)).toBe("Od niekoho iného");
  await expect(field(page, song)).toHaveValue("Moje");
  await expect(note(page, song)).toHaveAttribute("data-status", "failed");
  // Whoever writes here decides: what he types is stored.
  const before = sent;
  await field(page, song).press("End");
  await field(page, song).pressSequentially(" slová");
  await field(page, song).blur();
  await expect.poll(() => stored(song)).toBe("Moje slová");
  expect(sent).toBe(before + 1);
  await expect(note(page, song)).toHaveCount(0, { timeout: 10_000 });
  await close(operator, ...CUT_OFF);
});

test("a text still being typed is stored when the edit mode is switched off", async ({ browser }) => {
  const song = await newSong("Naživo");
  const operator = await openSong(browser, song);
  const { page } = operator;
  await field(page, song).fill("Rozpísané v poli");
  // A tap on a button leaves the caret in the field on an iPad.
  await page.evaluate(() =>
    document.querySelector<HTMLElement>('[data-role="mode-toggle"][data-mode="live"]')!.click(),
  );
  await expect(field(page, song)).toHaveCount(0);
  await expect.poll(() => stored(song)).toBe("Rozpísané v poli");
  await close(operator);
});

test("a slide that is moved keeps the note of its unsaved text", async ({ browser }) => {
  const song = await newSong("Presunutý slajd");
  const operator = await openSong(browser, song);
  const { page } = operator;
  await page.route(SLIDE_SAVE, (route) => (route.request().method() === "PATCH" ? route.abort() : route.continue()));
  await field(page, song).fill("Neuložené slová");
  await field(page, song).blur();
  await expect(note(page, song)).toHaveAttribute("data-status", "failed");
  const [first, second] = song.slides;
  await page.evaluate(
    ([from, to]) => {
      // Every word the note says from now on.
      const said: string[] = ((window as unknown as { said: string[] }).said = []);
      new MutationObserver(() => {
        const note = document.querySelector(`[data-slide-id="${from}"] [data-role="slide-save-indicator"]`);
        const word = note?.getAttribute("data-status") ?? "none";
        if (said[said.length - 1] !== word) said.push(word);
      }).observe(document.body, { subtree: true, childList: true, attributes: true, attributeFilter: ["data-status"] });
      const handle = document.querySelector(`[data-slide-id="${from}"] [data-role="slide-drag-handle"]`)!;
      const target = document.querySelector(`[data-slide-id="${to}"]`)!;
      const drag = { bubbles: true, cancelable: true, dataTransfer: new DataTransfer() };
      handle.dispatchEvent(new DragEvent("dragstart", drag));
      target.dispatchEvent(new DragEvent("dragover", drag));
      target.dispatchEvent(new DragEvent("drop", drag));
      handle.dispatchEvent(new DragEvent("dragend", drag));
    },
    [first, second],
  );
  const order = () => page.locator("[data-slide-id]").evaluateAll((all) => all.map((one) => one.getAttribute("data-slide-id")));
  await expect.poll(order).toEqual([second, first]);
  // Longer than "Uložené ✓" of the move stays.
  await page.waitForTimeout(3_000);
  await expect(note(page, song)).toHaveAttribute("data-status", "failed");
  const said = await page.evaluate(() => (window as unknown as { said: string[] }).said);
  expect(said).not.toContain("saved");
  await expect(field(page, song)).toHaveValue("Neuložené slová");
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
  dropDeliberate(opened, "403");
  await finish(opened);
});

test("the newest text of a saved place goes beside its older one that hangs when the page is closed", async ({
  browser,
  request,
}) => {
  const id = await savedPlace(request);
  const line = await holdWrites(app.baseURL, (_, body) => body.text === "Staršie slová.");
  const opened = await openStudy(browser, line.baseURL, PHONE_390);
  const { page } = opened;
  await role(page, "study-bookmarks").tap();
  await expect(role(page, "bookmarks")).toHaveAttribute("data-state", "ready");
  await role(page, "bookmarks-edit").tap();
  const edited = page.locator(`[data-bookmark-id="${id}"] [data-role="bookmark-edit"]`);
  await edited.fill("Staršie slová.");
  await expect.poll(() => line.held).toBe(1);
  await edited.fill("Novšie slová.");
  page.on("dialog", (dialog) => dialog.accept());
  await page.reload();
  await expect.poll(() => placeText(id)).toBe("Novšie slová.");
  expect(line.held).toBe(1);
  await finish(opened);
  await line.close();
});

test("the page says so when a place with an unsaved text was deleted on another device", async ({ browser, request }) => {
  const id = await savedPlace(request);
  const opened = await openStudy(browser, app.baseURL, PHONE_390);
  const { page } = opened;
  let isDown = true;
  await page.route(PLACE_SAVE, (route) => (isDown ? route.abort() : route.continue()));
  await role(page, "study-bookmarks").tap();
  await expect(role(page, "bookmarks")).toHaveAttribute("data-state", "ready");
  await role(page, "bookmarks-edit").tap();
  const edited = page.locator(`[data-bookmark-id="${id}"] [data-role="bookmark-edit"]`);
  await edited.fill("Slová, ktoré už nie sú kam uložiť.");
  await expect(role(page, "study-notice")).toContainText("Úprava sa zatiaľ neuložila");
  await sermons.json("/bible/study/bookmarks/delete", "POST", { ids: [id] });
  isDown = false;
  await expect(role(page, "study-notice")).toContainText("zmazalo iné zariadenie", { timeout: 15_000 });
  await expect(edited).toHaveCount(0);
  dropDeliberate(opened, ...CUT_OFF);
  await finish(opened);
});

test("what another device wrote is read after a change of the sermon that failed", async ({ browser }) => {
  const id = await sermons.create("Zmena počas zmeny", [1]);
  let line: LiveLine | undefined;
  const opened = await openStudy(browser, app.baseURL, PHONE_390, `/ui/study?view=sermon&id=${id}`, null, async (page) => {
    line = await routeLive(page, "study");
  });
  const { page } = opened;
  await expect(role(page, "sermon-item")).toBeVisible();
  let giveUp: (() => Promise<void>) | undefined;
  await page.route(new RegExp(`/bible/sermons/${id}$`), (route) => {
    if (route.request().method() !== "PATCH") return route.continue();
    giveUp = () => route.abort();
  });
  await role(page, "sermon-secondary").selectOption({ index: 1 });
  await expect.poll(() => giveUp !== undefined).toBe(true);
  const heard = line!.frames;
  await sermons.write(id, `${HEB_11_1_LINE}\nNapísané na počítači`);
  await expect.poll(() => line!.frames).toBeGreaterThan(heard);
  await giveUp!();
  await expect(role(page, "sermon-item-text")).toHaveText("Napísané na počítači", { timeout: 10_000 });
  dropDeliberate(opened, ...CUT_OFF);
  await finish(opened);
});

test("a nameplate's text goes out as soon as the server is back, with nobody touching the page", async ({ browser }) => {
  const plate = await sermons.json<{ id: number }>("/stream/api/outputs/stream/nameplates", "POST", {
    primaryText: "Pôvodné meno",
    secondaryText: "hosť",
  });
  const page = await browser.newPage();
  const errors: string[] = [];
  attachConsoleErrorCollector(page, errors);
  const line = await routeLive(page, "operator");
  let isDown = true;
  let tries = 0;
  await page.route(`**/stream/api/nameplates/${plate.id}`, (route) => {
    if (route.request().method() !== "PATCH" || !isDown) return route.continue();
    tries += 1;
    return route.abort();
  });
  await page.goto(new URL("/ui/operator/menovky", app.baseURL).toString());
  const row = page.locator(`[data-role="stream-nameplate"][data-nameplate-id="${plate.id}"]`);
  const name = row.locator('[data-role="stream-nameplate-name"]');
  await expect(name).toHaveValue("Pôvodné meno", { timeout: 30_000 });
  await name.fill("Nové meno");
  await name.blur();
  await expect(row).toHaveAttribute("data-unsaved", "true");
  // Its own tries (after 2, 5 and 15 s) have ended: it waits for a sign.
  await expect.poll(() => tries, { timeout: 40_000 }).toBe(4);
  const dying = await goDeaf(line);
  isDown = false;
  await dying.close({ code: 4000, reason: "restart" });
  await expect(row).toHaveAttribute("data-unsaved", "false", { timeout: 20_000 });
  const plates = await sermons.json<{ id: number; primaryText: string }[]>("/stream/api/outputs/stream/nameplates");
  expect(plates.find((one) => one.id === plate.id)?.primaryText).toBe("Nové meno");
  await close({ page, errors }, ...CUT_OFF);
});

test("a sermon typed back to its stored text after a refusal is stored, not left unsaved", async ({ browser }) => {
  const id = await sermons.create("Vrátený text", [1]);
  const before = (await sermons.read(id)).text;
  const opened = await openStudy(browser, app.baseURL, PHONE_390, `/ui/study?view=sermon&id=${id}`, null);
  const { page } = opened;
  await page.route(SERMON_SAVE, (route) =>
    route.request().postDataJSON().text === before ? route.continue() : route.fulfill({ status: 413, body: "too large" }),
  );
  await expect(role(page, "sermon-item")).toBeVisible();
  await startEditing(page);
  await text(page).fill("Odmietnuté");
  await expect(role(page, "sermon-save")).toHaveAttribute("data-save-state", "error");
  await text(page).fill(before);
  await saved(page);
  expect((await sermons.read(id)).text).toBe(before);
  dropDeliberate(opened, "413");
  await finish(opened);
});

test("a sermon's text goes out as soon as the server is back, with nobody touching the page", async ({ browser }) => {
  const id = await sermons.create("Reštart servera", [1]);
  let line: LiveLine | undefined;
  let isDown = true;
  let tries = 0;
  const opened = await openStudy(browser, app.baseURL, PHONE_390, `/ui/study?view=sermon&id=${id}`, null, async (page) => {
    line = await routeLive(page, "study");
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

type Prepared = { id: string; slides: { id: string; bibleMain: string; bibleMainReference: string }[] };

const PREPARED_SAVE = /\/bible\/presentations\/[^/]+\/slides\/[0-9a-f-]+$/;
const readPrepared = (id: string) => sermons.json<Prepared>(`/bible/presentations/${id}`);

/** A presentation of two slides, prepared on Biblia. */
async function newPrepared(name: string): Promise<Prepared> {
  const { id } = await sermons.json<Prepared>("/bible/presentations", "POST", { name });
  return sermons.json<Prepared>(`/bible/presentations/${id}/append`, "POST", {
    slides: [1, 2].map((verse) => ({
      bibleMain: `Verš ${verse}`,
      bibleTranslation: "",
      bibleMainReference: `Test ${verse} (SEB)`,
    })),
  });
}

const preparedCard = (page: Page, slide: string) =>
  page.locator(`[data-view-panel="bible"] [data-role="slide-card"][data-slide-id="${slide}"]`);
const preparedField = (page: Page, slide: string) =>
  preparedCard(page, slide).locator('[data-role="slide-main-edit"]');
const preparedNote = (page: Page, slide: string) =>
  preparedCard(page, slide).locator('[data-role="slide-save-indicator"]');
const bibleMode = (page: Page, mode: "live" | "edit") =>
  page.locator(`[data-role="mode-toggle"][data-mode="${mode}"]`).click();

/** Biblia with the presentation open, in Úprava. */
async function openPrepared(browser: Browser, id: string): Promise<Operator & { shown: string[] }> {
  const page = await browser.newPage();
  const errors: string[] = [];
  attachConsoleErrorCollector(page, errors);
  const shown: string[] = [];
  page.on("request", (request) => {
    if (request.url().endsWith("/trigger")) shown.push(request.url());
  });
  await page.goto(new URL("/ui/operator/bible", app.baseURL).toString());
  await page.waitForSelector('body[data-wasm-ready="true"]', { state: "attached", timeout: 30_000 });
  await page.locator('[data-role="bible-tab"][data-tab="prepared"]').click();
  await page
    .locator(`[data-role="presentation-card"][data-presentation-id="${id}"] [data-role="presentation-open"]`)
    .click();
  await expect(page.locator('[data-view-panel="bible"] [data-role="slide-card"]').first()).toBeVisible();
  await bibleMode(page, "edit");
  return { page, errors, shown };
}

const onTheWall = async () => {
  const verse = await sermons.json<{ mainText: string } | null>("/bible/active-slide");
  return verse?.mainText ?? null;
};

test("a prepared slide's text that did not reach the server goes out again, and goes to the wall only then", async ({
  browser,
}) => {
  const { id, slides } = await newPrepared("Výpadok na Biblii");
  const operator = await openPrepared(browser, id);
  const { page, shown } = operator;
  let isDown = true;
  await page.route(PREPARED_SAVE, (route) =>
    isDown && route.request().method() === "PATCH" ? route.abort() : route.continue(),
  );
  await preparedField(page, slides[0].id).fill("Verš 1, opravený");
  await preparedField(page, slides[0].id).blur();
  await expect(preparedNote(page, slides[0].id)).toHaveAttribute("data-status", "failed");
  await bibleMode(page, "live");
  const card = preparedCard(page, slides[0].id);
  await expect(card.locator(".slide-main")).toHaveText("Verš 1, opravený");
  // The wall would get the text from before.
  await card.click();
  await expect(page.locator('[data-role="toast"]')).toContainText("ešte neuložil");
  expect(shown).toEqual([]);
  // Another presentation, and back: the text is still there.
  const other = await newPrepared("Iná na Biblii");
  const open = (which: string) =>
    page
      .locator(`[data-role="presentation-card"][data-presentation-id="${which}"] [data-role="presentation-open"]`)
      .click();
  await open(other.id);
  await expect(preparedCard(page, other.slides[0].id)).toBeVisible();
  await open(id);
  await expect(card.locator(".slide-main")).toHaveText("Verš 1, opravený");
  isDown = false;
  await page.evaluate(() => window.dispatchEvent(new Event("online")));
  await expect.poll(async () => (await readPrepared(id)).slides[0].bibleMain).toBe("Verš 1, opravený");
  await card.click();
  await expect.poll(onTheWall).toBe("Verš 1, opravený");
  expect(shown).toHaveLength(1);
  await close(operator, ...CUT_OFF);
});

test("a tap on a prepared slide whose text is on its way shows it once it is stored", async ({ browser }) => {
  const { id, slides } = await newPrepared("Pomalé ukladanie");
  const operator = await openPrepared(browser, id);
  const { page } = operator;
  let release = () => {};
  const released = new Promise<void>((resolve) => (release = resolve));
  await page.route(PREPARED_SAVE, async (route) => {
    if (route.request().method() === "PATCH") await released;
    await route.continue();
  });
  await preparedField(page, slides[1].id).fill("Verš 2, opravený");
  // Straight from the field: the switch takes the focus.
  await bibleMode(page, "live");
  await preparedCard(page, slides[1].id).click();
  await expect(preparedCard(page, slides[1].id)).toHaveClass(/is-loading/);
  release();
  await expect.poll(onTheWall).toBe("Verš 2, opravený");
  await expect(preparedCard(page, slides[1].id)).toHaveAttribute("data-on-wall", "true");
  await close(operator);
});

test("a prepared slide's text is stored when the page is closed over it, also a sermon's", async ({ browser }) => {
  const { id, slides } = await newPrepared("Zavretá Biblia");
  const operator = await openPrepared(browser, id);
  await preparedField(operator.page, slides[0].id).fill("Dopísané v poslednej chvíli");
  await operator.page.goto(new URL("/healthz", app.baseURL).toString());
  await expect
    .poll(async () => (await readPrepared(id)).slides[0], { timeout: 10_000 })
    .toMatchObject({ bibleMain: "Dopísané v poslednej chvíli", bibleMainReference: "Test 1 (SEB)" });
  await close(operator);

  const sermon = await sermons.create("Zavretá kázeň", [1, 2]);
  const { slides: stored } = await sermons.read(sermon);
  const second = await openPrepared(browser, sermon);
  await preparedField(second.page, stored[0].id).fill("1. Dopísaná kázeň");
  await second.page.goto(new URL("/healthz", app.baseURL).toString());
  await expect.poll(async () => (await sermons.read(sermon)).slides[0].mainText).toContain("Dopísaná kázeň");
  await close(second);
});

test("a prepared slide's text the server refuses is not shown as the slide's; it waits in its field", async ({
  browser,
}) => {
  const { id, slides } = await newPrepared("Odmietnutý text");
  const operator = await openPrepared(browser, id);
  const { page } = operator;
  const tooLong = "Dlhý verš. ".repeat(500);
  await preparedField(page, slides[0].id).fill(tooLong);
  await preparedField(page, slides[0].id).blur();
  await expect(preparedNote(page, slides[0].id)).toHaveAttribute("data-status", "failed");
  await bibleMode(page, "live");
  const card = preparedCard(page, slides[0].id);
  await expect(card.locator(".slide-main")).toHaveText("Verš 1");
  await card.click();
  await expect.poll(onTheWall).toBe("Verš 1");
  await expect(card).toHaveAttribute("data-on-wall", "true");
  await bibleMode(page, "edit");
  await expect(preparedField(page, slides[0].id)).toHaveValue(tooLong);
  await preparedField(page, slides[0].id).fill("Kratší verš");
  await preparedField(page, slides[0].id).blur();
  await expect.poll(async () => (await readPrepared(id)).slides[0].bibleMain).toBe("Kratší verš");
  await close(operator, "422", "400");
});

test("a prepared slide somebody else rewrote meanwhile stays theirs", async ({ browser }) => {
  const { id, slides } = await newPrepared("Dvaja na Biblii");
  const operator = await openPrepared(browser, id);
  const { page } = operator;
  let refused = 0;
  await page.route(PREPARED_SAVE, (route) => {
    if (route.request().method() !== "PATCH" || refused > 0) return route.continue();
    refused += 1;
    return route.abort();
  });
  await preparedField(page, slides[0].id).fill("Moje slová");
  await preparedField(page, slides[0].id).blur();
  await expect(preparedNote(page, slides[0].id)).toHaveAttribute("data-status", "failed");
  await sermons.json(`/bible/presentations/${id}/slides/${slides[0].id}`, "PATCH", {
    bibleMain: "Slová kolegu",
    bibleTranslation: "",
    bibleMainReference: "Test 1 (SEB)",
    bibleTranslationReference: "",
  });
  // Its own next try looks first.
  await expect(page.locator('[data-role="toast"]')).toContainText("niekto iný", { timeout: 10_000 });
  await expect(preparedField(page, slides[0].id)).toHaveValue("Moje slová");
  expect((await readPrepared(id)).slides[0].bibleMain).toBe("Slová kolegu");
  await close(operator, ...CUT_OFF);
});
