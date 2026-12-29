/**
 * #1142: the interpreter's page has room for what he needs on every screen, and
 * a tap that was meant for something else opens nothing. The guest's words, the
 * places and the tips come here from invented lines, so that every state is there
 * at once; the chapters come from the server.
 */
import { test, expect, type Browser, type Locator, type Page } from "@playwright/test";
import { attachConsoleErrorCollector, useTestServer } from "./support";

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
    await read(page, 1);
    await role(page, "interpreter-reader-back").tap();
    const row = page.locator('[data-role="interpreter-place"][data-state="reading"]');
    for (const name of ["interpreter-place-label", "interpreter-place-no-translation", "interpreter-place-when", "interpreter-place-heard"]) {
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

test("what he has to know about a place is not cut", async ({ browser }) => {
  const { page, finish } = await open(browser, 1024, 768);
  const text = await read(page, 1);
  await text.evaluate((el) => el.scrollTo(0, 400));
  await role(page, "interpreter-reader-back").tap();
  for (const words of ["číslovanie sa môže líšiť", "čítal si pri verši"]) {
    const note = page.locator('[data-role="interpreter-place-note"]', { hasText: words });
    await expect(note).toBeVisible();
    expect(await note.evaluate((el) => el.scrollWidth - el.clientWidth), words).toBeLessThanOrEqual(0);
  }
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

for (const [width, height, atLeast] of [[390, 844, 5], [375, 553, 2], [320, 568, 2], [844, 390, 2]] as const) {
  test(`he can read on a small screen also while a new place is offered (${width}×${height})`, async ({ browser }) => {
    const { page, name, finish } = await open(browser, width, height);
    const text = await read(page);
    expect(await lines(text)).toBeGreaterThanOrEqual(atLeast);
    name([place(6, ["1TH", 52, "1 Tesaloničanom"], 4, [13, 18], 1), ...PLACES()]);
    const bar = role(page, "interpreter-reader-new");
    await expect(bar).toBeVisible();
    expect(await lines(text), "with the bar").toBeGreaterThanOrEqual(atLeast);
    await expect(text).toBeInViewport({ ratio: 0.99 });
    // The longest name of a book fits too.
    await role(page, "interpreter-reader-new-open").tap();
    await expect(role(page, "interpreter-reader-title")).toContainText("4");
    await expect(text).toHaveAttribute("data-state", "ready");
    expect(await lines(text), "with a long name").toBeGreaterThanOrEqual(atLeast);
    const keys = ["interpreter-reader-prev", "interpreter-reader-next"].map((key) => role(page, key).locator("span"));
    const [left, right] = [(await keys[0].boundingBox())!, (await keys[1].boundingBox())!];
    expect(left.x + left.width, "the chapters at both sides stay apart").toBeLessThanOrEqual(right.x);
    await finish();
  });
}
