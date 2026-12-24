/**
 * #1111 — the whole sermon is edited at once, as plain text (owner,
 * 2026-12-24): only the background of the text tells editing from reading, in
 * the sermon and in the bookmarks; an empty line is a slide of its own; a saved
 * place goes to a sermon with the reader's own text. On a 390 px phone (touch)
 * and on a desktop, where the sermon stands beside the text. Nothing reaches a
 * wall (T11).
 */
import { chromium, test, expect, type BrowserContextOptions, type Locator, type Page } from "@playwright/test";
import {
  assertMinTapTarget,
  assertNoHorizontalOverflow,
  deriveTestConfig,
  PHONE_390,
  refreshDevData,
  startTestServer,
  stopServer,
  type ServerHandle,
} from "./support";
import { expectChapter, finish, openStudy } from "./study-support";
import { HEB_11_1, startEditing, stopEditing, texts } from "./sermon-support";

test.describe.configure({ timeout: 180_000 });

const PROFILES: [string, BrowserContextOptions][] = [
  ["phone 390", PHONE_390],
  ["desktop", { viewport: { width: 1280, height: 900 } }],
];
/** The background of every text being edited (`study.css`). */
const EDIT_BACKGROUND = "rgb(65, 88, 127)";

let serverHandle: ServerHandle | undefined;
let baseURL = "";

test.beforeAll(async ({}, testInfo) => {
  const cfg = deriveTestConfig(testInfo);
  baseURL = cfg.baseURL;
  await refreshDevData(cfg.dbUrl);
  serverHandle = await startTestServer(cfg.port, cfg.dbUrl, cfg.oscPort);
});

test.afterAll(async () => {
  await stopServer(serverHandle);
  serverHandle = undefined;
});

const role = (page: Page, name: string) => page.locator(`[data-role="${name}"]`);
const background = (target: Locator) => target.evaluate((el) => getComputedStyle(el).backgroundColor);

type Detail = {
  revision: number;
  items: { id: string; label: string; edited: string | null; verseStart: number; verseEnd: number }[];
  slides: { mainReference: string; mainText: string }[];
};

async function json<T>(path: string, method = "GET", body?: unknown): Promise<T> {
  const response = await fetch(`${baseURL}${path}`, {
    method,
    headers: body ? { "content-type": "application/json" } : undefined,
    body: body ? JSON.stringify(body) : undefined,
  });
  expect(response.ok, `${method} ${path}: ${response.status}`).toBe(true);
  return (await response.json()) as T;
}

const sermonOf = (id: string) => json<Detail>(`/bible/sermons/${id}`);

async function sermon(title: string, places: [number, number][]): Promise<string> {
  const { id } = await json<{ id: string }>("/bible/sermons", "POST", {
    title,
    serviceDate: "2030-08-04",
    defaultTranslation: "slk-seb",
  });
  for (const [verseStart, verseEnd] of places) {
    const { revision } = await sermonOf(id);
    await json(`/bible/sermons/${id}/items`, "POST", {
      expectedRevision: revision,
      translation: "slk-seb",
      bookCode: "HEB",
      chapter: 11,
      verseStart,
      verseEnd,
    });
  }
  return id;
}

for (const [name, profile] of PROFILES) {
  test(`${name}: one text per place, an empty line is a slide of its own`, async ({ browser }) => {
    const id = await sermon("Celá naraz", [[1, 2], [4, 4]]);
    const opened = await openStudy(browser, baseURL, profile, `/ui/study?view=sermon&id=${id}`, null);
    const { page } = opened;
    const editor = role(page, "sermon-editor");
    await expect(editor).toHaveAttribute("data-state", "ready");
    await expect(role(page, "sermon-item-text")).toHaveCount(2);
    await expect(texts(page)).toHaveCount(0);
    const pageBefore = await background(page.locator(".study"));

    await startEditing(page);
    await expect(role(page, "sermon-edit")).toHaveText("Hotovo");
    await expect(texts(page)).toHaveCount(2);
    // Only the background of the text changes, never the page's.
    expect(await background(texts(page).first())).toBe(EDIT_BACKGROUND);
    expect(await background(page.locator(".study"))).toBe(pageBefore);
    await assertNoHorizontalOverflow(page);
    for (const control of ["sermon-edit", "sermon-preview-open", "sermon-done"]) {
      await assertMinTapTarget(role(page, control), 44);
    }

    const first = texts(page).first();
    const [one, two] = (await first.inputValue()).split("\n");
    expect(one).toBe(`1 ${HEB_11_1}`);
    // Two verses share a slide until an empty line parts them.
    expect((await sermonOf(id)).slides[0].mainReference).toBe("Hebrejom 11:1-2 (SEB)");
    await first.fill(`${one}\n\n${two.replace(/\S+$/, "#hrdinov#")}`);
    await expect.poll(async () => (await sermonOf(id)).slides.length).toBe(3);
    const { slides } = await sermonOf(id);
    expect(slides[0].mainReference).toBe("Hebrejom 11:1 (SEB)");
    expect(slides[1].mainReference).toContain("Hebrejom 11:2");
    expect(slides[1].mainText).toContain("HRDINOV");
    expect(slides[1].mainText).not.toContain("#");

    // The arrows lead from one text to the next.
    await first.press("Control+End");
    await first.press("ArrowDown");
    await expect(texts(page).nth(1)).toBeFocused();

    await role(page, "sermon-preview-open").click();
    await expect(role(page, "sermon-slide")).toHaveCount(3);
    await expect(role(page, "sermon-slide-main").nth(1)).toContainText("HRDINOV");
    await role(page, "sermon-preview").locator('[data-role="study-sheet-close"]').click();
    await expect(role(page, "sermon-preview")).toHaveCount(0);

    await stopEditing(page);
    await expect(role(page, "sermon-item-text").first()).toContainText("HRDINOV");
    await finish(opened);
  });

  test(`${name}: one more verse joins the rewritten text, Pôvodný and the bin have Späť`, async ({ browser }) => {
    const id = await sermon("Ďalší verš", [[1, 1]]);
    const opened = await openStudy(browser, baseURL, profile, `/ui/study?view=sermon&id=${id}`, null);
    const { page } = opened;
    await expect(role(page, "sermon-editor")).toHaveAttribute("data-state", "ready");
    await startEditing(page);
    await expect(role(page, "sermon-verse-before")).toHaveCount(0);
    await expect(role(page, "sermon-original")).toHaveCount(0);
    await texts(page).fill("Viera je istota");
    await role(page, "sermon-verse-after").click();
    await expect(texts(page)).toHaveValue(/^1 Viera je istota\n2 \S/);
    await expect(role(page, "sermon-verse-after")).toHaveText("+ verš 3 za");
    const grown = await texts(page).inputValue();
    const [item] = (await sermonOf(id)).items;
    expect([item.verseStart, item.verseEnd, item.edited]).toEqual([1, 2, grown]);

    await role(page, "sermon-original").click();
    await expect(texts(page)).toHaveValue(new RegExp(`^1 ${HEB_11_1}\n2 `));
    await expect.poll(async () => (await sermonOf(id)).items[0].edited).toBeNull();
    await role(page, "study-notice-undo").click();
    await expect(texts(page)).toHaveValue(grown);
    await expect.poll(async () => (await sermonOf(id)).items[0].edited).toBe(grown);

    await role(page, "sermon-item-delete").click();
    await expect(role(page, "sermon-item")).toHaveCount(0);
    await role(page, "study-notice-undo").click();
    await expect(texts(page)).toHaveValue(grown);
    expect((await sermonOf(id)).items[0].edited).toBe(grown);
    await finish(opened);
  });

  test(`${name}: a saved place goes to a sermon with the reader's own text`, async ({ browser }) => {
    const id = await sermon("Zo záložiek", []);
    const opened = await openStudy(browser, baseURL, profile);
    const { page } = opened;
    // The page's own list: a reader is told by the browser's cookie.
    const saved = await page.evaluate(async () => {
      const response = await fetch("/bible/study/bookmarks", {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({
          name: "Hebrejom 11:1–2",
          translation: "slk-seb",
          bookCode: "HEB",
          chapter: 11,
          verse: 1,
          verseEnd: 2,
          edited: "1 Viera je istota\n\n2 #predkovia# to vedeli",
        }),
      });
      return (await response.json()) as { id: number };
    });
    await role(page, "study-bookmarks").click();
    await expect(role(page, "bookmarks")).toHaveAttribute("data-state", "ready");
    const row = page.locator(`[data-bookmark-id="${saved.id}"]`);
    const pageBefore = await background(role(page, "bookmarks"));
    await role(page, "bookmarks-edit").click();
    const field = row.locator('[data-role="bookmark-edit"]');
    expect(await background(field)).toBe(EDIT_BACKGROUND);
    expect(await background(role(page, "bookmarks"))).toBe(pageBefore);
    // What is typed a moment before goes along.
    await field.fill("1 Viera je istota\n\n2 #otcovia# to vedeli");
    await row.locator('[data-role="bookmark-to-sermon"]').click();
    await expect(role(page, "add-to-sermon-passage")).toHaveText("Hebrejom 11:1-2 (SEB)");
    await page.locator(`[data-role="add-to-sermon-row"][data-sermon-id="${id}"]`).click();
    await expect(role(page, "study-notice")).toContainText("Pridané do kázne „Zo záložiek“");

    const stored = await sermonOf(id);
    expect(stored.items.map((item) => item.edited)).toEqual(["1 Viera je istota\n\n2 #otcovia# to vedeli"]);
    expect(stored.slides.map((slide) => slide.mainText.replace(/\s+/g, " "))).toEqual([
      expect.stringContaining("Viera je istota"),
      expect.stringContaining("OTCOVIA to vedeli"),
    ]);
    // Back in the folder, still editing: the next place is one tap away.
    await expect(field).toBeVisible();
    await expect(role(page, "bookmarks-edit")).toHaveAttribute("aria-pressed", "true");
    await finish(opened);
  });
}

test("a tap on an item opens the Bible there; another translation asks before the text goes", async ({ browser }) => {
  const id = await sermon("Miesto v Biblii", [[4, 5]]);
  const opened = await openStudy(browser, baseURL, PHONE_390, `/ui/study?view=sermon&id=${id}`, null);
  const { page } = opened;
  await expect(role(page, "sermon-editor")).toHaveAttribute("data-state", "ready");
  await startEditing(page);
  await texts(page).fill("4 moje slová");
  await expect.poll(async () => (await sermonOf(id)).items[0].edited).toBe("4 moje slová");
  const translation = role(page, "sermon-item-translation");
  page.once("dialog", (dialog) => void dialog.dismiss());
  await translation.selectOption("eng-kjv");
  await expect(translation).toHaveValue("slk-seb");
  await expect(texts(page)).toHaveValue("4 moje slová");
  page.once("dialog", (dialog) => void dialog.accept());
  await translation.selectOption("eng-kjv");
  await expect(role(page, "sermon-item")).toHaveAttribute("data-label", "Hebrews 11:4-5 (KJV)");
  await expect(texts(page)).toHaveValue(/^4 By faith/);

  await stopEditing(page);
  await role(page, "sermon-item-open").tap();
  await expectChapter(page, "eng-kjv:HEB.11");
  await expect(page).toHaveURL(/v=4-5(&|$)/);
  await finish(opened);
});

test("the browser's Back with the caret in a text: the words are stored, the page lives", async ({ browser }) => {
  const id = await sermon("Späť s kurzorom", [[4, 4]]);
  const opened = await openStudy(browser, baseURL, PHONE_390);
  const { page } = opened;
  await role(page, "study-sermons").tap();
  await page.locator(`[data-role="sermon-row"][data-sermon-id="${id}"] [data-role="sermon-open"]`).tap();
  await expect(role(page, "sermon-editor")).toHaveAttribute("data-state", "ready");
  await startEditing(page);
  await texts(page).tap();
  await texts(page).fill("slová pred odchodom");
  await page.goBack();
  await expect(role(page, "sermon-editor")).toHaveCount(0);
  await expect.poll(async () => (await sermonOf(id)).items[0].edited).toBe("slová pred odchodom");
  await finish(opened);
});

test("the browser's Back with the caret in a saved place: the words are stored, the page lives", async ({ browser }) => {
  const opened = await openStudy(browser, baseURL, PHONE_390);
  const { page } = opened;
  await role(page, "study-bookmarks").tap();
  await expect(role(page, "bookmarks")).toHaveAttribute("data-state", "ready");
  await role(page, "bookmarks-add").tap();
  await expect(role(page, "bookmark-row")).not.toHaveCount(0);
  await role(page, "bookmarks-edit").tap();
  const field = role(page, "bookmark-edit").first();
  await field.tap();
  await field.fill("slová pred odchodom");
  await page.goBack();
  await expect(role(page, "bookmarks")).toHaveCount(0);
  await role(page, "study-bookmarks").tap();
  await expect(role(page, "bookmarks")).toHaveAttribute("data-state", "ready");
  await expect(role(page, "bookmark-row").first()).toContainText("slová pred odchodom");
  await finish(opened);
});

test("Späť of Pôvodný never puts the old text under another translation", async ({ browser }) => {
  const id = await sermon("Iný preklad", [[4, 4]]);
  const opened = await openStudy(browser, baseURL, PHONE_390, `/ui/study?view=sermon&id=${id}`, null);
  const { page } = opened;
  await expect(role(page, "sermon-editor")).toHaveAttribute("data-state", "ready");
  await startEditing(page);
  await texts(page).fill("moje slová");
  await role(page, "sermon-original").click();
  await expect(role(page, "study-notice-undo")).toBeVisible();
  await role(page, "sermon-item-translation").selectOption("eng-kjv");
  await expect(role(page, "study-notice-undo")).toHaveCount(0, { timeout: 1500 });
  await expect(texts(page)).toHaveValue(/^By faith/);
  await finish(opened);
});

test("no text is ever cropped in the edit mode, at any width and with a visible scrollbar", async () => {
  const id = await sermon("Celý text", [[1, 3], [4, 4], [5, 7], [8, 10]]);
  // Playwright hides the scrollbars; a computer shows them, and one that comes
  // with the growing list makes every field narrower.
  const visible = await chromium.launch({ ignoreDefaultArgs: ["--hide-scrollbars"] });
  try {
    const opened = await openStudy(
      visible,
      baseURL,
      { viewport: { width: 1280, height: 850 } },
      `/ui/study?view=sermon&id=${id}`,
      null,
    );
    const { page } = opened;
    const cropped = (name: string) =>
      role(page, name).evaluateAll((fields) =>
        fields.map((field) => field.scrollHeight - field.clientHeight).filter((hidden) => hidden > 0),
      );
    const widths = [320, 340, 350, 360, 375, 390, 393, 400, 412, 420, 430, 600, 768, 1023, 1024, 1280, 1920];
    const walk = async (name: string) => {
      for (const width of widths) {
        await page.setViewportSize({ width, height: width > 500 ? 850 : 740 });
        await expect(role(page, name).first()).toBeVisible();
        await expect.poll(() => cropped(name), { message: `${name} at ${width} px` }).toEqual([]);
      }
    };
    await expect(role(page, "sermon-editor")).toHaveAttribute("data-state", "ready");
    await startEditing(page);
    await expect(texts(page)).toHaveCount(4);
    await walk("sermon-text-edit");
    // Typing makes the field taller at once.
    const first = texts(page).first();
    await first.fill(`${await first.inputValue()}\n\nešte jeden riadok\n`);
    expect(await cropped("sermon-text-edit")).toEqual([]);

    await page.evaluate(async () => {
      for (const [verse, verseEnd] of [[1, 3], [4, 6], [7, 9]]) {
        await fetch("/bible/study/bookmarks", {
          method: "POST",
          headers: { "content-type": "application/json" },
          body: JSON.stringify({ name: "Hebrejom", translation: "slk-seb", bookCode: "HEB", chapter: 11, verse, verseEnd }),
        });
      }
    });
    await page.goto(`${baseURL}/ui/study?t=slk-seb&p=HEB.11&s=zalozky`);
    await expect(role(page, "bookmarks")).toHaveAttribute("data-state", "ready");
    await role(page, "bookmarks-edit").click();
    await walk("bookmark-edit");
    await finish(opened);
  } finally {
    await visible.close();
  }
});
