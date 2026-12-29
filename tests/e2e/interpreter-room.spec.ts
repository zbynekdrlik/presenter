/**
 * #1142: the interpreter's page has room for what he needs on every screen, and
 * a tap that was meant for something else opens nothing. The guest's words, the
 * places and the tips come here from invented lines, so that every state is there
 * at once; the chapters come from the server.
 */
import { test, expect, type Browser, type Locator, type Page } from "@playwright/test";
import { attachConsoleErrorCollector, slowDoubleTap, useTestServer } from "./support";

test.describe.configure({ timeout: 120_000 });

const app = useTestServer();

const role = (at: Page | Locator, name: string) => at.locator(`[data-role="${name}"]`);
const ago = (seconds: number) => new Date(Date.now() - seconds * 1_000).toISOString();

const SENTENCES = [
  ["Turn with me to Luke chapter 24 and let us read verse 38 together tonight.", "Otvorte si so mnou Lukáša, 24. kapitolu."],
  ["He said to them, why are you troubled, and why do doubts rise in your minds?", "Povedal im: Prečo ste zmätení?"],
  ["Paul writes the same thing to the church in Rome, in Romans 8 verse 28.", "Pavol píše to isté cirkvi v Ríme."],
  ["There were 12 baskets left over, and James, John and Peter carried them for 40 days.", "Zostalo 12 košov."],
];

const place = (id: number, book: [string, number, string], chapter: number, verses: [number, number], seconds: number, more = {}) => ({
  id,
  bookCode: book[0],
  bookNumber: book[1],
  book: book[2],
  chapter,
  verseStart: verses[0],
  verseEnd: verses[1],
  label: `${book[2]} ${chapter}:${verses[0]}${verses[1] > verses[0] ? `-${verses[1]}` : ""}`,
  translationCode: "eng-kjv",
  translation: null as string | null,
  heard: `… ${book[2]} chapter ${chapter} and let us read it together`,
  said: [`${book[2]} chapter ${chapter}`],
  micId: "guest",
  heardAt: ago(seconds),
  numberingMayDiffer: false,
  open: false,
  ...more,
});

type Place = ReturnType<typeof place>;

const PLACES = () => [
  place(5, ["ROM", 45, "Rimanom"], 8, [28, 30], 70, { translation: "NIV" }),
  place(4, ["LUK", 42, "Lukáš"], 24, [38, 38], 90),
  place(3, ["JHN", 43, "Ján"], 3, [16, 16], 200, { translation: "KJV", numberingMayDiffer: true }),
  place(2, ["MRK", 41, "Marek"], 10, [45, 45], 400),
];

const TIPS = [
  { id: 2, serviceDate: "2026-12-29", sourceTerm: "lampstand", targetTerm: "svietnik", note: null, senderName: "Šepkár", createdAt: ago(30), dismissedAt: null },
  { id: 1, serviceDate: "2026-12-29", sourceTerm: null, targetTerm: null, note: "Hosť cituje podľa NLT", senderName: "Šepkár", createdAt: ago(90), dismissedAt: null },
];

interface Opened {
  page: Page;
  name: (places: Place[]) => void;
  finish: () => Promise<void>;
}

async function open(browser: Browser, width: number, height: number, { scale = 1, theme = "blue", path = "/ui/interpreter" } = {}): Promise<Opened> {
  const context = await browser.newContext({ viewport: { width, height }, hasTouch: true, baseURL: app.baseURL });
  await context.addInitScript(
    ([theme, scale]) => {
      localStorage.setItem("presenter:theme", JSON.stringify(theme));
      localStorage.setItem("presenter:interpreterTextScale", JSON.stringify(scale));
    },
    [theme, String(scale)],
  );
  const page = await context.newPage();
  const errors: string[] = [];
  attachConsoleErrorCollector(page, errors);
  let live: { send: (text: string) => void } | undefined;
  const name = (items: Place[]) => live?.send(JSON.stringify({ type: "interpreter_places", items }));
  await page.routeWebSocket(/\/live\/ws/, (ws) => {
    live = ws;
    const upstream = ws.connectToServer();
    upstream.onMessage((message) => {
      if (!/"type":"interpreter_/.test(String(message))) ws.send(message);
    });
    ws.send(JSON.stringify({ type: "interpreter_tips", service_date: "2026-12-29", tips: TIPS }));
    name(PLACES());
  });
  await page.routeWebSocket(/\/listen\/ws/, (ws) => {
    const sentences = Array.from({ length: 12 }, (_, i) => ({
      id: i + 1,
      micId: "guest",
      text: SENTENCES[i % SENTENCES.length][0],
      startMs: i * 5_000,
      endMs: i * 5_000 + 4_000,
      closedAt: ago(60 - i),
      language: "en",
      translation: SENTENCES[i % SENTENCES.length][1],
    }));
    const session = {
      micId: "guest", state: "streaming", reason: null, error: null, audioMsToday: 0, connectedMsToday: 0, capMs: 0,
      costUsdToday: 0, connections: 1, reconnects: 0, latencyLastMs: null, latencyP50Ms: null, latencyP90Ms: null, spokenLanguage: "foreign", guest: true,
    };
    ws.send(JSON.stringify({ type: "snapshot", snapshot: { sentences, tails: [], sessions: [session] } }));
  });
  await page.goto(path);
  await page.waitForSelector('body[data-wasm-ready="true"]', { state: "attached", timeout: 30_000 });
  await expect(role(page, "interpreter-place").first()).toBeVisible();
  const finish = async () => {
    expect(errors).toEqual([]);
    await context.close();
  };
  return { page, name, finish };
}

/** Every word of the text stands whole on its line. */
const wordsAreWhole = (of: Locator) =>
  of.evaluate((el) => {
    const texts = document.createTreeWalker(el, NodeFilter.SHOW_TEXT);
    const broken: string[] = [];
    for (let node = texts.nextNode(); node; node = texts.nextNode()) {
      for (const word of node.textContent!.matchAll(/[^\s\u00a0:–-]+/g)) {
        const range = document.createRange();
        range.setStart(node, word.index);
        range.setEnd(node, word.index + word[0].length);
        if (new Set(Array.from(range.getClientRects(), (rect) => Math.round(rect.top))).size > 1) broken.push(word[0]);
      }
    }
    return broken;
  });

const tapWord = (page: Page) => page.locator('[data-role="transcript-sentence"]').last().locator("span").nth(2).tap();

async function read(page: Page, nth = 1): Promise<Locator> {
  await role(page, "interpreter-place-read").nth(nth).tap();
  const text = role(page, "interpreter-reader-text");
  await expect(text).toHaveAttribute("data-state", "ready");
  return text;
}

/** The transcript shows the newest words. */
const isAtItsEnd = (list: Locator) =>
  expect.poll(() => list.evaluate((el) => el.scrollHeight - el.scrollTop - el.clientHeight)).toBeLessThanOrEqual(2);

/** How many lines of the text are wholly seen. */
const lines = (text: Locator) =>
  text.evaluate((el) => {
    const style = getComputedStyle(el);
    return Math.floor((el.clientHeight - parseFloat(style.paddingTop)) / parseFloat(style.lineHeight));
  });

/** The contrast of an element's text against the colour that lies under it. */
const contrast = (of: Locator) =>
  of.evaluate((el) => {
    const canvas = document.createElement("canvas").getContext("2d", { willReadFrequently: true })!;
    const rgba = (color: string) => {
      canvas.clearRect(0, 0, 1, 1);
      canvas.fillStyle = color;
      canvas.fillRect(0, 0, 1, 1);
      return Array.from(canvas.getImageData(0, 0, 1, 1).data);
    };
    const light = (color: string) =>
      rgba(color).slice(0, 3).map((v) => v / 255).map((v) => (v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4))
        .reduce((sum, v, i) => sum + v * [0.2126, 0.7152, 0.0722][i], 0);
    let ground: Element | null = el;
    while (ground && rgba(getComputedStyle(ground).backgroundColor)[3] === 0) ground = ground.parentElement;
    const [a, b] = [light(getComputedStyle(el).color), light(getComputedStyle(ground!).backgroundColor)].sort((x, y) => y - x);
    return (a + 0.05) / (b + 0.05);
  });

for (const theme of ["blue", "turquoise"]) {
  test(`every text of the place he read last can be read (${theme})`, async ({ browser }) => {
    const { page, finish } = await open(browser, 1024, 768, { theme });
    await read(page, 2);
    await role(page, "interpreter-reader-back").tap();
    const row = page.locator('[data-role="interpreter-place"][data-state="reading"]');
    for (const name of ["interpreter-place-label", "interpreter-place-translation", "interpreter-place-when", "interpreter-place-heard", "interpreter-place-note"]) {
      expect(await contrast(role(row, name)), name).toBeGreaterThanOrEqual(4.5);
    }
    await finish();
  });
}

test("the question before all tips are hidden has keys for a finger on a tablet", async ({ browser }) => {
  const { page, finish } = await open(browser, 1024, 768);
  await role(page, "interpreter-tips-dismiss-all").tap();
  await expect(role(page, "question")).toBeVisible();
  for (const name of ["question-yes", "question-no", "question-close"]) {
    const box = (await role(page, name).boundingBox())!;
    expect(Math.min(box.width, box.height), name).toBeGreaterThanOrEqual(44);
  }
  await finish();
});

test("on a TV the heading of the places grows with the text", async ({ browser }) => {
  const sizes: number[] = [];
  for (const scale of [1, 1.5]) {
    const { page, finish } = await open(browser, 1920, 1080, { scale, path: "/ui/interpreter?layout=tv" });
    const heading = role(page, "interpreter-places").locator("h2");
    sizes.push(await heading.evaluate((el) => parseFloat(getComputedStyle(el).fontSize)));
    await finish();
  }
  expect(sizes[1] / sizes[0]).toBeCloseTo(1.5, 2);
});

for (const [width, height, scale] of [[1024, 768, 1], [844, 390, 1], [1366, 1024, 2], [390, 844, 1]] as const) {
  test(`a tapped word moves nothing but the column at the side (${width}×${height}, ${scale})`, async ({ browser }) => {
    const { page, finish } = await open(browser, width, height, { scale });
    await tapWord(page);
    const card = role(page, "interpreter-word");
    await expect(card).toBeVisible();
    await page.waitForTimeout(300);
    const moved = await page.evaluate(() => [document.scrollingElement!.scrollTop, document.body.scrollTop, document.querySelector('[data-role="interpreter"]')!.getBoundingClientRect().top]);
    expect(moved).toEqual([0, 0, 0]);
    await expect(role(page, "interpreter-word-sk")).toBeInViewport();
    // Everything under the card is reached by scrolling the column.
    const side = (await role(page, "interpreter-side").boundingBox())!;
    for (const name of ["interpreter-tips-dismiss-all", "interpreter-numbers"]) {
      const part = role(page, name);
      await part.scrollIntoViewIfNeeded();
      const box = (await part.boundingBox())!;
      expect(box.y, `${name} is in the column`).toBeGreaterThanOrEqual(side.y - 1);
      expect(box.y + box.height, `${name} is not under the line at the bottom`).toBeLessThanOrEqual(side.y + side.height + 1);
    }
    await finish();
  });
}

for (const [width, height] of [[1024, 768], [1180, 820]] as const) {
  test(`the numbers and names stay in sight beside the sentence of a word (${width}×${height})`, async ({ browser }) => {
    const { page, finish } = await open(browser, width, height);
    await tapWord(page);
    await expect(role(page, "interpreter-word-sk")).toBeInViewport();
    const line = (await role(page, "interpreter-status").boundingBox())!;
    const numbers = (await role(page, "interpreter-numbers-items").boundingBox())!;
    expect(numbers.y + numbers.height).toBeLessThanOrEqual(line.y);
    // Nothing of what is scrolled away shows under them.
    const under = await page.evaluate(([x, y]) => document.elementFromPoint(x, y)?.closest("[data-role]")?.getAttribute("data-role"), [numbers.x + 5, line.y - 2]);
    expect(under).toBe("interpreter-numbers");
    await finish();
  });
}

test("on an upright tablet the words keep their room beside everything else, also in large letters", async ({ browser }) => {
  const { page, finish } = await open(browser, 768, 1024, { scale: 2 });
  await tapWord(page);
  await expect(role(page, "interpreter-word")).toBeVisible();
  const list = (await role(page, "transcript-list").boundingBox())!;
  // Two lines of them.
  expect(list.height).toBeGreaterThanOrEqual(2 * 2 * 24 * 1.38);
  await finish();
});

for (const [width, height, scale, whole] of [[1024, 768, 1, 3], [1366, 1024, 1, 4], [1366, 1024, 2, 3], [1180, 820, 1, 3]] as const) {
  test(`the names of the places stand whole, ${whole} of them (${width}×${height}, ${scale})`, async ({ browser }) => {
    const { page, finish } = await open(browser, width, height, { scale });
    const list = (await role(page, "interpreter-places").locator("ol").boundingBox())!;
    const rows = role(page, "interpreter-place");
    let seen = 0;
    for (let i = 0; i < (await rows.count()); i += 1) {
      const box = (await rows.nth(i).boundingBox())!;
      if (box.y + box.height <= list.y + list.height + 1) seen += 1;
      const broken = await role(rows.nth(i), "interpreter-place-label").evaluate((el) => el.getClientRects().length);
      expect(broken, `the name ${i} is on one line`).toBe(1);
    }
    expect(seen).toBeGreaterThanOrEqual(whole);
    await finish();
  });
}

for (const [width, height] of [[1024, 768], [768, 1024]] as const) {
  test(`in large letters three places are whole and no word is broken (${width}×${height})`, async ({ browser }) => {
    const { page, finish } = await open(browser, width, height, { scale: 2 });
    const list = (await role(page, "interpreter-places-list").boundingBox())!;
    for (let i = 0; i < 3; i += 1) {
      const row = role(page, "interpreter-place").nth(i);
      const box = (await row.boundingBox())!;
      expect(box.y + box.height, `place ${i}`).toBeLessThanOrEqual(list.y + list.height + 1);
      expect(await wordsAreWhole(role(row, "interpreter-place-label"))).toEqual([]);
    }
    await finish();
  });
}

for (const [width, height] of [[844, 390], [320, 568]] as const) {
  test(`in large letters no name of a place is broken inside a word (${width}×${height})`, async ({ browser }) => {
    const { page, name, finish } = await open(browser, width, height, { scale: 2 });
    name([place(6, ["1TH", 52, "1 Tesaloničanom"], 4, [13, 18], 1), ...PLACES()]);
    const rows = role(page, "interpreter-place");
    await expect(rows).toHaveCount(5);
    for (const label of await role(page, "interpreter-place-label").all()) expect(await wordsAreWhole(label)).toEqual([]);
    await finish();
  });
}

test("what he has to know about a place is not cut", async ({ browser }) => {
  const { page, finish } = await open(browser, 1024, 768);
  const text = await read(page, 2);
  await text.evaluate((el) => el.scrollTo(0, 400));
  await role(page, "interpreter-reader-back").tap();
  // Both notes belong to the same place and need more than one line.
  const note = role(page, "interpreter-place-note");
  await expect(note).toHaveText(/číslovanie sa môže líšiť · čítal si pri verši \d+/);
  const cut = await note.evaluate((el) => [el.scrollWidth - el.clientWidth, el.scrollHeight - el.clientHeight, el.getClientRects().length]);
  expect(cut).toEqual([0, 0, 1]);
  expect(await note.evaluate((el) => getComputedStyle(el).whiteSpace)).toBe("normal");
  await finish();
});

test("on a phone the newest words stay in sight when the reader opens and closes", async ({ browser }) => {
  const { page, finish } = await open(browser, 390, 844);
  const list = role(page, "transcript-list");
  await isAtItsEnd(list);
  await read(page);
  await isAtItsEnd(list);
  await role(page, "interpreter-reader-back").tap();
  await isAtItsEnd(list);
  await expect(role(page, "transcript-live")).toHaveCount(0);
  await finish();
});

for (const [width, height, turned] of [[1024, 768, [768, 1024]], [1180, 820, [820, 1180]], [390, 844, [844, 390]]] as const) {
  test(`the newest words stay in sight when he turns the screen or takes larger letters (${width}×${height})`, async ({ browser }) => {
    const { page, finish } = await open(browser, width, height);
    const list = role(page, "transcript-list");
    await isAtItsEnd(list);
    await page.setViewportSize({ width: turned[0], height: turned[1] });
    await page.waitForTimeout(300);
    await isAtItsEnd(list);
    await role(page, "interpreter-text-larger").tap();
    await page.waitForTimeout(300);
    await isAtItsEnd(list);
    await expect(role(page, "transcript-live")).toHaveCount(0);
    await finish();
  });
}

for (const [width, height, scale] of [[768, 1024, 1.3], [1024, 768, 1], [390, 844, 1]] as const) {
  test(`the newest words stay in sight whatever he opens and closes (${width}×${height})`, async ({ browser }) => {
    const { page, finish } = await open(browser, width, height, { scale });
    const list = role(page, "transcript-list");
    // Twice: the browser tells its own scrolling only some of the times.
    const steps: [string, () => Promise<void>][] = [
      ["a word", () => tapWord(page)],
      ["its cross", () => role(page, "interpreter-words-clear").tap()],
      ["a place", async () => void (await read(page))],
      ["a word beside the reader", () => tapWord(page)],
      ["its cross beside the reader", () => role(page, "interpreter-words-clear").tap()],
      ["the way back", () => role(page, "interpreter-reader-back").tap()],
    ];
    for (const [what, step] of [...steps, ...steps]) {
      await step();
      await page.waitForTimeout(500);
      expect(await list.evaluate((el) => el.scrollHeight - el.scrollTop - el.clientHeight), what).toBeLessThanOrEqual(2);
      await expect(role(page, "transcript-live"), what).toHaveCount(0);
    }
    await finish();
  });
}

test("a double tap on the cross of a tip hides that one", async ({ browser }) => {
  const { page, finish } = await open(browser, 1024, 768);
  const hidden: string[] = [];
  await page.route("**/interpreter/tips/*/dismiss", (route) => {
    hidden.push(new URL(route.request().url()).pathname.split("/")[3]);
    return route.fulfill({ json: TIPS.find((tip) => String(tip.id) === hidden.at(-1)) });
  });
  const cross = (await role(page, "interpreter-tip-dismiss").first().boundingBox())!;
  await slowDoubleTap(page, { x: cross.x + cross.width / 2, y: cross.y + cross.height / 2 });
  await page.waitForTimeout(500);
  expect(hidden).toEqual(["2"]);
  await expect(role(page, "interpreter-tip")).toHaveCount(1);
  await finish();
});

for (const [width, height] of [[375, 667], [844, 390]] as const) {
  test(`also a slow second tap falls on nothing (${width})`, async ({ browser }) => {
    const { page, finish } = await open(browser, width, height);
    const centre = async (key: Locator) => {
      const box = (await key.boundingBox())!;
      return { x: box.x + box.width / 2, y: box.y + box.height / 2 };
    };
    await slowDoubleTap(page, await centre(role(page, "interpreter-place-read").nth(1)));
    await page.waitForTimeout(500);
    await expect(role(page, "interpreter-reader-text")).toHaveAttribute("data-loaded-for", "eng-kjv:LUK.24");
    await slowDoubleTap(page, await centre(role(page, "interpreter-reader-back")));
    await page.waitForTimeout(500);
    await expect(role(page, "interpreter-reader")).toHaveCount(0);
    await expect(role(page, "interpreter-word")).toHaveCount(0);
    await finish();
  });
}

for (const [width, height] of [[390, 844], [1024, 768]] as const) {
  test(`the second tap of a double tap falls on nothing (${width})`, async ({ browser }) => {
    const { page, finish } = await open(browser, width, height);
    const twice = async (key: Locator) => {
      const box = (await key.boundingBox())!;
      const at = [box.x + box.width / 2, box.y + box.height / 2] as const;
      await page.touchscreen.tap(...at);
      await page.waitForTimeout(130);
      await page.touchscreen.tap(...at);
      await page.waitForTimeout(500);
    };
    await twice(role(page, "interpreter-place-read").nth(1));
    const text = role(page, "interpreter-reader-text");
    await expect(text).toHaveAttribute("data-loaded-for", "eng-kjv:LUK.24");
    await twice(role(page, "interpreter-reader-back"));
    await expect(role(page, "interpreter-reader")).toHaveCount(0);
    await expect(role(page, "interpreter-word")).toHaveCount(0);
    await finish();
  });
}

for (const [width, height, scale, atLeast] of [
  [390, 844, 1, 5], [375, 553, 1, 2], [320, 568, 1, 2], [844, 390, 1, 2],
  [390, 844, 2, 2], [375, 553, 2, 2], [320, 568, 2, 2], [844, 390, 1.3, 2], [844, 390, 2, 1], [768, 1024, 1.3, 4], [768, 1024, 2, 2],
] as const) {
  test(`he can read also while a new place is offered (${width}×${height}, ${scale})`, async ({ browser }) => {
    const { page, name, finish } = await open(browser, width, height, { scale });
    const text = await read(page);
    expect(await lines(text)).toBeGreaterThanOrEqual(atLeast);
    name([place(6, ["1TH", 52, "1 Tesaloničanom"], 4, [13, 18], 1), ...PLACES()]);
    const other = role(page, "interpreter-reader-new-open");
    await expect(other).toBeVisible();
    expect(await lines(text), "with the bar").toBeGreaterThanOrEqual(atLeast);
    await expect(text).toBeInViewport({ ratio: 0.99 });
    expect(await other.evaluate((el) => [el.scrollWidth - el.clientWidth, el.getBoundingClientRect().height]), "its key is whole").toEqual([0, 44]);
    // The longest name of a book fits too.
    await other.tap();
    await expect(role(page, "interpreter-reader-title")).toContainText("4");
    await expect(text).toHaveAttribute("data-state", "ready");
    expect(await lines(text), "with a long name").toBeGreaterThanOrEqual(atLeast);
    const keys = await Promise.all([["prev", "3"], ["next", "5"]].map(async ([which, chapter]) => {
      const key = role(page, `interpreter-reader-${which}`);
      const number = key.locator("span", { hasText: new RegExp(`^${chapter}$`) });
      const [outer, inner] = [(await key.boundingBox())!, (await number.boundingBox())!];
      expect(inner.x >= outer.x && inner.x + inner.width <= outer.x + outer.width, `the chapter ${chapter} is seen`).toBe(true);
      expect(await number.evaluate((el) => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(0);
      return outer;
    }));
    expect(keys[0].x + keys[0].width, "the chapters at both sides stay apart").toBeLessThanOrEqual(keys[1].x);
    await finish();
  });
}
