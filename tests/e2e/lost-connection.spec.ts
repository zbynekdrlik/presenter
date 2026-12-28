/**
 * A page whose connection was gone for a moment shows the same as one that was
 * connected all the time (#1142, step 7).
 *
 * Every page is opened twice. One copy goes deaf, everything the service has
 * changes meanwhile, and the connection breaks. As soon as the page has a new
 * one, the two copies must look the same: their texts, their states, and what
 * the pages say about themselves on `<body>`.
 */
import { test, expect, type APIRequestContext, type Browser, type Page } from "@playwright/test";
import { goDeaf, reconnect, routeLive, type LiveLine } from "./live-line";
import { attachConsoleErrorCollector, useTestServer } from "./support";

test.describe.configure({ timeout: 180_000 });

const app = useTestServer();

type Song = { id: string; slides: string[] };
type Church = { song: Song; plate: number; lyrics: number; verse: number };

/** One word each, because a TV breaks its lines where it needs to. */
const LYRICS = ["Jednotka", "Dvojka", "Trojka"];
const LIBRARY = "Vypadnuté spojenie";
const GROUPS = ["Verse 1", "Chorus", "Bridge"];
const VERSE = "Medzitýmverš";

let church: Church;

async function send(request: APIRequestContext, method: string, path: string, data?: unknown): Promise<any> {
  const response = await request.fetch(new URL(path, app.baseURL).toString(), { method, data });
  const answer = await response.text();
  expect(response.ok(), `${method} ${path}: ${response.status()} ${answer}`).toBe(true);
  return answer ? JSON.parse(answer) : undefined;
}

const style = (sizePct: number) => ({
  fontFamily: "Arial", sizePct, color: "#ffffff", weight: 700, align: "center", lineHeight: 1.2,
});

test.beforeAll(async ({ playwright }) => {
  const request = await playwright.request.newContext();
  const library = await send(request, "POST", "/libraries", { name: LIBRARY });
  const { presentation } = await send(request, "POST", `/libraries/${library.id}/presentations`, {
    name: "Skúšobná pieseň",
    slides: LYRICS.map((main, index) => ({ main, group: GROUPS[index] })),
  });
  const output = "/stream/api/outputs/stream";
  const plate = await send(request, "POST", `${output}/nameplates`, { primaryText: "Ján Hosť", secondaryText: "hosť" });
  const lyrics = await send(request, "POST", `${output}/scenes`, { name: "Text piesne", kind: "base" });
  await send(request, "POST", `/stream/api/scenes/${lyrics.id}/elements`, {
    kind: "lyrics", show_main: true, show_translation: false, main_style: style(8), translation_style: style(5),
    frame: { xPct: 5, yPct: 10, wPct: 90, hPct: 30 },
  });
  const verse = await send(request, "POST", `${output}/scenes`, { name: "Verš a menovka", kind: "overlay" });
  await send(request, "POST", `/stream/api/scenes/${verse.id}/elements`, {
    kind: "verse", show_secondary: false, text_style: style(7), secondary_style: style(5), reference_style: style(3),
    frame: { xPct: 5, yPct: 45, wPct: 90, hPct: 20 },
  });
  await send(request, "POST", `/stream/api/scenes/${verse.id}/elements`, {
    kind: "lower_third", primary_style: style(5), secondary_style: style(3), bar_color: "#0f172a", bar_opacity: 0.85,
    accent_color: "#38bdf8", accent_width_pct: 2.5, padding_pct: 3, animation: "wipe", in_ms: 100, out_ms: 100,
    auto_hide_s: 0, frame: { xPct: 5, yPct: 75, wPct: 50, hPct: 15 },
  });
  await send(request, "PUT", `${output}/active-scene`, { sceneId: lyrics.id });
  church = {
    song: { id: presentation.id, slides: presentation.slides.map((slide: { id: string }) => slide.id) },
    plate: plate.id,
    lyrics: lyrics.id,
    verse: verse.id,
  };
  await request.dispose();
});

const countdownTo = (hours: number) => ({
  command: "set_countdown_target",
  target: new Date(Date.now() + hours * 3_600_000).toISOString(),
});

/** Nothing but a song is on. */
async function onlyASong(request: APIRequestContext): Promise<void> {
  await send(request, "POST", "/stage/layout", { code: "worship-snv" });
  await send(request, "PUT", "/stage/text-mode", { mode: "both" });
  await send(request, "POST", "/stage/state", { presentationId: church.song.id, currentSlideId: church.song.slides[0] });
  await send(request, "PATCH", "/stage/broadcast-live", { enabled: false });
  await send(request, "POST", "/bible/clear");
  await send(request, "POST", "/timers/command", { command: "reset_preach" });
  await send(request, "POST", "/timers/command", countdownTo(1));
  await send(request, "PUT", "/stream/api/outputs/stream/nameplates/active", {});
  await send(request, "PUT", `/stream/api/outputs/stream/overlays/${church.verse}`, { active: false });
}

/** Everything a page can show is different from `onlyASong`. */
async function everythingElse(request: APIRequestContext): Promise<void> {
  await send(request, "POST", "/stage/state", { presentationId: church.song.id, currentSlideId: church.song.slides[1] });
  await send(request, "PATCH", "/stage/broadcast-live", { enabled: true });
  await send(request, "POST", "/bible/trigger-slide", { mainText: VERSE, mainReference: "Židom 11:1 (SEB)" });
  await send(request, "POST", "/timers/command", { command: "start_preach" });
  await send(request, "POST", "/timers/command", { command: "pause_preach" });
  await send(request, "POST", "/timers/command", countdownTo(3));
  await send(request, "PUT", "/stream/api/outputs/stream/nameplates/active", { source: "person", id: church.plate });
  await send(request, "PUT", `/stream/api/outputs/stream/overlays/${church.verse}`, { active: true });
}

/** What someone sees on the page, without what each connection measures of itself. */
async function seen(page: Page): Promise<string> {
  return page.evaluate(() => {
    const text = document.body.innerText.replace(/\d+ ?ms|—/gi, "").replace(/\s+/g, " ");
    const states = [...document.querySelectorAll<HTMLElement>('[class*="is-"]')].flatMap((one) =>
      [...one.classList].filter((name) => name.startsWith("is-")).map((name) => `${one.dataset.role ?? one.classList[0]} ${name}`),
    );
    const said = Object.entries({ ...document.body.dataset }).map(([name, value]) => `${name}=${value}`);
    return [text, ...states.sort(), ...said.sort()].join("\n");
  });
}

type Place = {
  name: string;
  url: string;
  /** Under which name its socket is known. */
  surface: string;
  /** What the page shows of the changes, so that they have come to the connected copy. */
  shows: [selector: string, text: RegExp][];
  prepare?: (page: Page) => Promise<void>;
  layout?: string;
};

const PLACES: Place[] = [
  {
    name: "the camera page",
    url: "/ui/camera",
    surface: "stage",
    shows: [
      [".stage__camera-crew__current-group .stage__group-pill", /Chorus/],
      [".stage__camera-crew__next-1 .stage__group-pill", /Bridge/],
      [".stage__camera-crew__on-air-indicator.is-on", /./],
    ],
  },
  {
    name: "a TV with a song",
    url: "/stage",
    surface: "stage",
    shows: [[".stage__current-slide", /Dvojka/]],
  },
  {
    name: "a TV that another layout was chosen for",
    url: "/stage",
    surface: "stage",
    layout: "bible",
    shows: [['body[data-layout-code="bible"]', new RegExp(VERSE)]],
  },
  {
    name: "the operator",
    url: "/ui/operator",
    surface: "operator",
    prepare: async (page) => {
      await page.locator('[data-role="library-more"]').click();
      await page.locator('[data-role="library-row"]', { hasText: LIBRARY }).locator(".operator__list-button").click();
      await page.locator('[data-role="presentation-item"]', { hasText: "Skúšobná pieseň" }).click();
      await expect(page.locator('.operator__slide-card.is-active', { hasText: LYRICS[0] })).toBeVisible();
    },
    shows: [['.operator__slide-card.is-active', /Dvojka/]],
  },
  {
    name: "the tablet",
    url: "/ui/tablet",
    surface: "tablet",
    shows: [['[data-role="timer-state"]', /PAUSED/]],
  },
  {
    name: "the stream",
    url: "/stream/stream",
    surface: "stream",
    shows: [
      ['[data-role="stream-element-lyrics"]', /Dvojka/],
      ['[data-role="stream-element-verse"]', new RegExp(VERSE)],
      ["body", /Ján Hosť/],
    ],
  },
];

async function open(browser: Browser, place: Place, errors: string[]): Promise<{ page: Page; line: LiveLine }> {
  const context = await browser.newContext({ viewport: { width: 1280, height: 800 }, baseURL: app.baseURL });
  const page = await context.newPage();
  attachConsoleErrorCollector(page, errors);
  const line = await routeLive(page, place.surface);
  await page.goto(place.url);
  await page.waitForSelector('body[data-wasm-ready="true"]', { timeout: 30_000 });
  await expect.poll(() => line.frames, { timeout: 15_000 }).toBeGreaterThan(0);
  await place.prepare?.(page);
  return { page, line };
}

async function lookTheSame(cut: Page, connected: Page, when: string): Promise<void> {
  await expect(async () => {
    const [one, other] = await Promise.all([seen(cut), seen(connected)]);
    expect(one, when).toBe(other);
  }).toPass({ timeout: 20_000, intervals: [250] });
}

for (const place of PLACES) {
  test(`${place.name} shows what is on after its connection was gone`, async ({ browser, request }) => {
    await onlyASong(request);
    const errors: string[] = [];
    const cut = await open(browser, place, errors);
    const connected = await open(browser, place, errors);
    try {
      await lookTheSame(cut.page, connected.page, "before");

      let dying = await goDeaf(cut.line);
      await everythingElse(request);
      if (place.layout) await send(request, "POST", "/stage/layout", { code: place.layout });
      for (const [selector, text] of place.shows) {
        await expect(connected.page.locator(selector).first()).toContainText(text, { timeout: 15_000 });
        await expect(cut.page.locator(selector).filter({ hasText: text })).toHaveCount(0);
      }
      await reconnect(cut.line, dying);
      await lookTheSame(cut.page, connected.page, "everything else came on meanwhile");

      dying = await goDeaf(cut.line);
      await onlyASong(request);
      for (const [selector, text] of place.shows) {
        await expect(connected.page.locator(selector).filter({ hasText: text })).toHaveCount(0, { timeout: 15_000 });
      }
      await reconnect(cut.line, dying);
      await lookTheSame(cut.page, connected.page, "all of it went off meanwhile");

      expect(errors).toEqual([]);
    } finally {
      await cut.page.context().close();
      await connected.page.context().close();
    }
  });
}
