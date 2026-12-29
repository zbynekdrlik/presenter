/**
 * #1150 — the whole sermon is ONE text (owner, 2026-12-27: verses "editovatelne
 * samostatne" and no empty slide between topics was a fail): an empty line is
 * the next slide, two are an empty slide, and the slides stand beside the text
 * on a computer, behind "Slajdy" on a phone. Only the background of the text
 * tells editing from reading (#1111), in the bookmarks too, and a saved place
 * goes to a sermon with the reader's own text. Nothing reaches a wall (T11).
 */
import { chromium, test, expect, type BrowserContextOptions, type Locator, type Page } from "@playwright/test";
import {
  answer,
  assertMinTapTarget,
  assertNoHorizontalOverflow,
  PHONE_390,
  useTestServer,
} from "./support";
import { expectChapter, finish, openStudy } from "./study-support";
import {
  HEB_11_1,
  HEB_11_1_LINE,
  role,
  saved,
  sermonsOf,
  startEditing,
  stopEditing,
  text,
} from "./sermon-support";

test.describe.configure({ timeout: 180_000 });

const PROFILES: [string, BrowserContextOptions][] = [
  ["phone 390", PHONE_390],
  ["desktop", { viewport: { width: 1280, height: 900 } }],
];
/** The background of every text being edited (`study.css`). */
const EDIT_BACKGROUND = "rgb(52, 81, 119)";

const app = useTestServer();
const sermons = sermonsOf(app);

const background = (target: Locator) => target.evaluate((el) => getComputedStyle(el).backgroundColor);
const sermonPage = (id: string) => `/ui/study?view=sermon&id=${id}`;
const mainTexts = async (id: string) => (await sermons.read(id)).slides.map((slide) => slide.mainText);
/** Opens "⋯" of the first place. */
const openMenu = (page: Page) => role(page, "sermon-item-menu").first().click();

/** How far the field's lines are from its copy's: 0 = what is read is written. */
const misfit = (page: Page) =>
  page.evaluate(() => {
    const field = document.querySelector('[data-role="sermon-text-edit"]') as HTMLTextAreaElement;
    const copy = document.querySelector('[data-role="sermon-text-copy"]') as HTMLElement;
    return {
      hidden: field.scrollHeight - field.clientHeight,
      width: field.clientWidth - copy.clientWidth,
      height: field.offsetHeight - copy.offsetHeight,
    };
  });
const FITS = { hidden: 0, width: 0, height: 0 };

for (const [name, profile] of PROFILES) {
  const wide = name === "desktop";

  test(`${name}: the sermon is one text, an empty line cuts and two make an empty slide`, async ({ browser }) => {
    const id = await sermons.create("Celá naraz", [[1, 2], 4]);
    const opened = await openStudy(browser, app.baseURL, profile, sermonPage(id), null);
    const { page } = opened;
    await expect(role(page, "sermon-editor")).toHaveAttribute("data-state", "ready");
    await expect(role(page, "sermon-item-text")).toHaveCount(2);
    await expect(text(page)).toHaveCount(0);
    const pageBefore = await background(page.locator(".study"));

    await startEditing(page);
    await expect(role(page, "sermon-edit")).toHaveText("Hotovo");
    await expect(text(page)).toHaveCount(1);
    // Only the background of the text changes, never the page's.
    expect(await background(page.locator(".sermon-text"))).toBe(EDIT_BACKGROUND);
    expect(await background(page.locator(".study"))).toBe(pageBefore);
    await assertNoHorizontalOverflow(page);
    for (const control of ["sermon-edit", "sermon-done", "sermon-empty-slide"]) {
      await assertMinTapTarget(role(page, control), 44);
    }

    const whole = await text(page).inputValue();
    const [first, second] = whole.split("\n\n");
    const [place, one, two] = first.split("\n");
    expect(place).toBe("Hebrejom 11:1-2 (SEB)");
    expect(one).toBe(`1 ${HEB_11_1}`);
    // Two verses share a slide until an empty line parts them.
    expect((await sermons.read(id)).slides[0].mainReference).toBe("Hebrejom 11:1-2 (SEB)");
    const written = [
      "Tri veci o viere",
      `${place}\n${one}\n\n${two.replace(/\S+$/, "#hrdinov#")}`,
      "",
      second,
    ].join("\n\n").replace("\n\n\n\n", "\n\n\n");
    await text(page).fill(written);
    await saved(page);
    const { slides, text: stored } = await sermons.read(id);
    expect(stored).toBe(written);
    expect(slides.map((slide) => slide.mainReference)).toEqual([
      "",
      "Hebrejom 11:1 (SEB)",
      expect.stringContaining("Hebrejom 11:2"),
      "",
      "Hebrejom 11:4 (SEB)",
    ]);
    expect(slides[0].mainText).toBe("Tri veci o viere");
    expect(slides[2].mainText).toContain("HRDINOV");
    expect(slides[2].mainText).not.toContain("#");
    expect(slides[3].mainText).toBe("");

    // The rows say it while it is written.
    const rows = (kind: string) => page.locator(`.sermon-text__row[data-row="${kind}"]`);
    await expect(rows("place")).toHaveCount(2);
    await expect(rows("cut")).toHaveCount(2);
    await expect(rows("empty")).toHaveCount(1);
    await expect(page.locator(".sermon-text__caps")).toHaveText("#hrdinov#");
    expect(await misfit(page)).toEqual(FITS);

    // Beside the text on a computer, behind "Slajdy" on a phone.
    if (wide) {
      await expect(role(page, "sermon-preview-open")).toBeHidden();
    } else {
      await expect(role(page, "sermon-slides")).toHaveCount(0);
      await role(page, "sermon-preview-open").click();
    }
    await expect(role(page, "sermon-slide")).toHaveCount(5);
    await expect(role(page, "sermon-slide").nth(3)).toHaveAttribute("data-empty", "true");
    await expect(role(page, "sermon-slide-main").nth(2)).toContainText("HRDINOV");
    if (!wide) {
      await role(page, "sermon-preview").locator('[data-role="study-sheet-close"]').click();
      await expect(role(page, "sermon-preview")).toHaveCount(0);
    }

    await stopEditing(page);
    await expect(role(page, "sermon-items").locator(":scope > *")).toHaveCount(4);
    await expect(role(page, "sermon-own")).toHaveText("Tri veci o viere");
    await expect(role(page, "sermon-item-text").first()).toContainText("HRDINOV");
    await expect(role(page, "sermon-items").locator(":scope > *").nth(2)).toHaveAttribute("data-role", "sermon-gap");
    await finish(opened);
  });

  test(`${name}: + Prázdny slajd parts two topics where the caret is`, async ({ browser }) => {
    const id = await sermons.create("Témy", [[1, 2], 4]);
    const opened = await openStudy(browser, app.baseURL, profile, sermonPage(id), null);
    const { page } = opened;
    await startEditing(page);
    const before = await text(page).inputValue();
    // The caret in the middle of the first verse: the place stays whole.
    await text(page).evaluate((field: HTMLTextAreaElement) => {
      field.focus();
      field.setSelectionRange(30, 30);
    });
    await role(page, "sermon-empty-slide").click();
    const parted = before.replace("\n\n", "\n\n\n");
    await expect(text(page)).toHaveValue(parted);
    await expect(text(page)).toBeFocused();
    await saved(page);
    expect(await mainTexts(id)).toEqual([expect.stringContaining("Viera"), "", expect.any(String)]);

    // As if typed: the system's own undo takes it back.
    await page.keyboard.press("Control+z");
    await expect(text(page)).toHaveValue(before);
    await saved(page);
    expect(await mainTexts(id)).toHaveLength(2);
    await finish(opened);
  });

  test(`${name}: one more verse joins the rewritten text, Text z Biblie and the bin have Späť`, async ({ browser }) => {
    const id = await sermons.create("Ďalší verš", [1]);
    const opened = await openStudy(browser, app.baseURL, profile, sermonPage(id), null);
    const { page } = opened;
    await expect(role(page, "sermon-editor")).toHaveAttribute("data-state", "ready");
    await openMenu(page);
    await expect(role(page, "sermon-verse-before")).toHaveCount(0);
    await expect(role(page, "sermon-original")).toHaveCount(0);
    await startEditing(page);
    await text(page).fill(`${HEB_11_1_LINE}\nViera je istota`);
    await saved(page);
    await stopEditing(page);

    await openMenu(page);
    await role(page, "sermon-verse-after").click();
    await expect(role(page, "sermon-item")).toHaveAttribute("data-label", /^Hebrejom 11:1a?-2/);
    await expect(role(page, "sermon-verse-after")).toHaveText("+ verš 3 za");
    const grown = (await sermons.read(id)).text;
    expect(grown).toMatch(/^Hebrejom 11:1-2 \(SEB\)\n1 Viera je istota\n2 \S/);

    await role(page, "sermon-original").click();
    await expect(role(page, "sermon-item-text")).toContainText(HEB_11_1);
    await expect(role(page, "sermon-original")).toHaveCount(0);
    await role(page, "study-notice-undo").click();
    await expect(role(page, "sermon-item-text")).toContainText("Viera je istota");
    await expect.poll(async () => (await sermons.read(id)).text).toBe(grown);

    await role(page, "sermon-item-delete").click();
    await expect(role(page, "sermon-item")).toHaveCount(0);
    await role(page, "study-notice-undo").click();
    await expect(role(page, "sermon-item")).toHaveCount(1);
    await expect.poll(async () => (await sermons.read(id)).text).toBe(grown);
    await finish(opened);
  });

  test(`${name}: a saved place goes to a sermon with the reader's own text`, async ({ browser }) => {
    const id = await sermons.create("Zo záložiek");
    const opened = await openStudy(browser, app.baseURL, profile);
    const { page } = opened;
    // The page's own list: a reader is told by the browser's cookie.
    const place = await page.evaluate(async () => {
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
    const row = page.locator(`[data-bookmark-id="${place.id}"]`);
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

    expect((await sermons.read(id)).text).toBe(
      "Hebrejom 11:1-2 (SEB)\n1 Viera je istota\n\n2 #otcovia# to vedeli",
    );
    expect((await mainTexts(id)).map((main) => main.replace(/\s+/g, " "))).toEqual([
      expect.stringContaining("Viera je istota"),
      expect.stringContaining("OTCOVIA to vedeli"),
    ]);
    // Back in the folder, still editing: the next place is one tap away.
    await expect(field).toBeVisible();
    await expect(role(page, "bookmarks-edit")).toHaveAttribute("aria-pressed", "true");
    await finish(opened);
  });

  test(`${name}: writing begins and ends at the place that was read`, async ({ browser }) => {
    const id = await sermons.create("Dlhá", [[1, 6], [7, 12], [13, 20], [21, 28], [29, 38]]);
    const opened = await openStudy(browser, app.baseURL, profile, sermonPage(id), null);
    const { page } = opened;
    await expect(role(page, "sermon-item")).toHaveCount(5);
    // Under the head, which is higher while somebody writes.
    const READ_AT = 155;
    const top = (selector: string) =>
      page.evaluate((selector) => {
        const place = document.querySelector(selector) as HTMLElement;
        const main = place.closest(".study-scroll") as HTMLElement;
        return place.getBoundingClientRect().top - main.getBoundingClientRect().top;
      }, selector);
    await page.evaluate((at) => {
      const place = document.querySelector('[data-role="sermon-item"][data-place="3"]') as HTMLElement;
      const main = place.closest(".study-scroll") as HTMLElement;
      main.scrollTop += place.getBoundingClientRect().top - main.getBoundingClientRect().top - at;
    }, READ_AT);
    expect(Math.abs((await top('[data-place="3"]')) - READ_AT)).toBeLessThan(2);
    await startEditing(page);
    await expect.poll(async () => Math.abs((await top('.sermon-text [data-place="3"]')) - READ_AT)).toBeLessThan(2);
    await stopEditing(page);
    await expect.poll(async () => Math.abs((await top('[data-role="sermon-item"][data-place="3"]')) - READ_AT)).toBeLessThan(2);

    // From the very top of the sermon the first name is still seen.
    await page.evaluate(() => {
      (document.querySelector(".sermon-editor__head") as HTMLElement).closest(".study-scroll")?.scrollTo(0, 0);
    });
    await startEditing(page);
    const underHead = () =>
      page.evaluate(() => {
        const name = document.querySelector('.sermon-text [data-place="1"]') as HTMLElement;
        const head = document.querySelector(".sermon-editor__head") as HTMLElement;
        return head.getBoundingClientRect().bottom - name.getBoundingClientRect().top;
      });
    await expect.poll(underHead).toBeLessThan(1);
    await finish(opened);
  });
}

test("a tap on a place opens the Bible there; another translation asks before the text goes", async ({ browser }) => {
  const id = await sermons.create("Miesto v Biblii", [[4, 5]]);
  await sermons.write(id, "Hebrejom 11:4-5 (SEB)\n4 moje slová");
  const opened = await openStudy(browser, app.baseURL, PHONE_390, sermonPage(id), null);
  const { page } = opened;
  await expect(role(page, "sermon-editor")).toHaveAttribute("data-state", "ready");
  await openMenu(page);
  const translation = role(page, "sermon-item-translation");
  await translation.selectOption("eng-kjv");
  await expect(role(page, "question")).toContainText("Tvoj upravený text tejto pasáže sa zruší. Zmeniť preklad?");
  await answer(page, false);
  await expect(translation).toHaveValue("slk-seb");
  await expect(role(page, "sermon-item-text")).toContainText("moje slová");
  await translation.selectOption("eng-kjv");
  await answer(page, true);
  await expect(role(page, "sermon-item")).toHaveAttribute("data-label", "Hebrews 11:4-5 (KJV)");
  await expect(role(page, "sermon-item-text")).toContainText("By faith");
  expect((await sermons.read(id)).text).toMatch(/^Hebrews 11:4-5 \(KJV\)\n4 By faith/);

  await role(page, "sermon-item-open").tap();
  await expectChapter(page, "eng-kjv:HEB.11");
  await expect(page).toHaveURL(/v=4-5(&|$)/);
  await finish(opened);
});

test("Späť of another translation puts the text and its translation back together", async ({ browser }) => {
  const id = await sermons.create("Iný preklad", [4]);
  const opened = await openStudy(browser, app.baseURL, PHONE_390, sermonPage(id), null);
  const { page } = opened;
  await expect(role(page, "sermon-editor")).toHaveAttribute("data-state", "ready");
  const before = (await sermons.read(id)).text;
  await openMenu(page);
  await role(page, "sermon-item-translation").selectOption("eng-kjv");
  await expect(role(page, "sermon-item")).toHaveAttribute("data-label", "Hebrews 11:4 (KJV)");
  await role(page, "study-notice-undo").tap();
  await expect(role(page, "sermon-item")).toHaveAttribute("data-label", "Hebrejom 11:4 (SEB)");
  await expect.poll(async () => (await sermons.read(id)).text).toBe(before);
  await finish(opened);
});

test("another device's words come into the text and the caret stays with its own", async ({ browser }) => {
  const id = await sermons.create("Kurzor", [1, 2]);
  const opened = await openStudy(browser, app.baseURL, PHONE_390, sermonPage(id), null);
  const { page } = opened;
  await expect(role(page, "sermon-editor")).toHaveAttribute("data-live", "true");
  await startEditing(page);
  const before = await text(page).inputValue();
  const at = before.indexOf("Hebrejom 11:2");
  await text(page).evaluate((field: HTMLTextAreaElement, at) => {
    field.focus();
    field.setSelectionRange(at, at);
  }, at);
  await sermons.write(id, `Úvod od druhého\n\n${before}`);
  await expect(text(page)).toHaveValue(`Úvod od druhého\n\n${before}`);
  await page.keyboard.type("TU ");
  await expect(text(page)).toHaveValue(/\n\nTU Hebrejom 11:2 \(SEB\)\n/);
  await finish(opened);
});

test("the browser's Back with the caret in the text: the words are stored, the page lives", async ({ browser }) => {
  const id = await sermons.create("Späť s kurzorom", [4]);
  const opened = await openStudy(browser, app.baseURL, PHONE_390);
  const { page } = opened;
  await role(page, "study-sermons").tap();
  await page.locator(`[data-role="sermon-row"][data-sermon-id="${id}"] [data-role="sermon-open"]`).tap();
  await expect(role(page, "sermon-editor")).toHaveAttribute("data-state", "ready");
  await startEditing(page);
  await text(page).tap();
  await text(page).fill("slová pred odchodom");
  await page.goBack();
  await expect(role(page, "sermon-editor")).toHaveCount(0);
  await expect.poll(async () => (await sermons.read(id)).text).toBe("slová pred odchodom");
  await finish(opened);
});

test("the browser's Back with the caret in a saved place: the words are stored, the page lives", async ({ browser }) => {
  const opened = await openStudy(browser, app.baseURL, PHONE_390);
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

test("no text is ever cropped in the edit mode, at any width and with a visible scrollbar", async () => {
  const id = await sermons.create("Celý text", [[1, 3], 4, [5, 7], [8, 10]]);
  // Playwright hides the scrollbars; a computer shows them, and one that comes
  // with the growing text makes the field narrower.
  const visible = await chromium.launch({ ignoreDefaultArgs: ["--hide-scrollbars"] });
  try {
    const opened = await openStudy(
      visible,
      app.baseURL,
      { viewport: { width: 1280, height: 850 } },
      sermonPage(id),
      null,
    );
    const { page } = opened;
    const cropped = (name: string) =>
      role(page, name).evaluateAll((fields) =>
        fields.map((field) => field.scrollHeight - field.clientHeight).filter((hidden) => hidden > 0),
      );
    const widths = [320, 340, 350, 360, 375, 390, 393, 400, 412, 420, 430, 600, 768, 1023, 1024, 1280, 1920];
    const walk = async (name: string, settled: () => Promise<void>) => {
      for (const width of widths) {
        await page.setViewportSize({ width, height: width > 500 ? 850 : 740 });
        await expect(role(page, name).first()).toBeVisible();
        await expect.poll(() => cropped(name), { message: `${name} at ${width} px` }).toEqual([]);
        await settled();
      }
    };
    await expect(role(page, "sermon-editor")).toHaveAttribute("data-state", "ready");
    await startEditing(page);
    await walk("sermon-text-edit", async () => expect(await misfit(page)).toEqual(FITS));
    // Typing makes the field taller at once.
    await text(page).fill(`${await text(page).inputValue()}\n\nešte jeden riadok\n`);
    expect(await misfit(page)).toEqual(FITS);

    await page.evaluate(async () => {
      for (const [verse, verseEnd] of [[1, 3], [4, 6], [7, 9]]) {
        await fetch("/bible/study/bookmarks", {
          method: "POST",
          headers: { "content-type": "application/json" },
          body: JSON.stringify({ name: "Hebrejom", translation: "slk-seb", bookCode: "HEB", chapter: 11, verse, verseEnd }),
        });
      }
    });
    await saved(page);
    await page.goto(`${app.baseURL}/ui/study?t=slk-seb&p=HEB.11&s=zalozky`);
    await expect(role(page, "bookmarks")).toHaveAttribute("data-state", "ready");
    await role(page, "bookmarks-edit").click();
    await walk("bookmark-edit", async () => undefined);
    await finish(opened);
  } finally {
    await visible.close();
  }
});
