/**
 * A picture of every page (#1142): what a restyling or a moved component
 * changes on a page nobody thought of shows here.
 *
 * The server holds one small invented church and the KJV, never the songs or
 * the licensed Bibles: the pictures are committed to a public repository. The
 * clock of the page stands still; the version is hidden.
 *
 * The pictures are drawn on the CI runner; another machine has other fonts, so
 * a run elsewhere differs. A wanted change: push, take the `-actual.png` files
 * from the `playwright-traces-shard-…` artifact of the failed run, look at
 * each one and commit it to `page-pictures.spec.ts-snapshots/`.
 */

import { mkdirSync } from "fs";
import path from "path";
import { expect, test, type Browser, type BrowserContextOptions, type Page } from "@playwright/test";
import {
  attachConsoleErrorCollector,
  deriveTestConfig,
  PHONE_390,
  REPO_ROOT,
  runShell,
  startTestServer,
  stopServer,
  type ServerHandle,
} from "./support";

test.describe.configure({ timeout: 180_000 });

const DESKTOP: BrowserContextOptions = { viewport: { width: 1280, height: 800 } };
const TABLET: BrowserContextOptions = { viewport: { width: 1024, height: 768 }, hasTouch: true };
const TV: BrowserContextOptions = { viewport: { width: 1920, height: 1080 } };

/** A Sunday, 10:30 in Bratislava. */
const NOW = new Date("2027-01-10T09:30:00Z");

/** What differs between two runs of the same code. */
const HIDDEN = `
  [class*="version"], [data-role*="version"] { visibility: hidden !important; }
  [class*="latency"], [class*="stage__connection"] { visibility: hidden !important; }
  /* the address with the test server's port */
  [data-role="stream-output-url"] { visibility: hidden !important; }
  /* the time the countdown ends at: its server counts from the real clock */
  #countdown-target { visibility: hidden !important; }
`;

const STREAM_TEXT = {
  fontFamily: "Inter", sizePct: 8, color: "#ffffff", weight: 700, align: "center", lineHeight: 1.2,
};

let server: ServerHandle | undefined;
let baseURL = "";

test.beforeAll(async ({}, testInfo) => {
  const config = deriveTestConfig(testInfo);
  baseURL = config.baseURL;
  const noSongs = path.join(REPO_ROOT, "var", "tmp", "no-songs");
  mkdirSync(noSongs, { recursive: true });
  const licensed = ["SEB", "ROHACEK", "SEVP", "MILOST"].map((name) => `-u PRESENTER_BIBLE_${name}`);
  await runShell(`env ${licensed.join(" ")} ./scripts/dev/refresh-dev-data.sh "${noSongs}"`, {
    PRESENTER_DB_URL: config.dbUrl,
    PRESENTER_BIBLE_KJV: path.join(REPO_ROOT, "data", "bibles", "kjv.usfm.zip"),
  });
  server = await startTestServer(config.port, config.dbUrl, config.oscPort);
  await seedChurch();
});

test.afterAll(async () => {
  await stopServer(server);
  server = undefined;
});

async function send(method: string, url: string, body?: unknown): Promise<any> {
  const response = await fetch(new URL(url, baseURL), {
    method,
    headers: { "content-type": "application/json" },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  const answer = await response.text();
  expect(response.ok, `${method} ${url}: ${response.status} ${answer}`).toBe(true);
  return answer ? JSON.parse(answer) : undefined;
}

async function seedChurch(): Promise<void> {
  const library = await send("POST", "/libraries", { name: "Hymns" });
  const songs = [];
  for (const [name, lines] of Object.entries({
    "001 Amazing Grace": ["Amazing grace! how sweet the sound", "That saved a wretch like me", "I once was lost, but now am found"],
    "002 Silent Night": ["Silent night, holy night", "All is calm, all is bright"],
    "003 Joy to the World": ["Joy to the world! the Lord is come"],
  })) {
    const created = await send("POST", `/libraries/${library.id}/presentations`, {
      name,
      slides: lines.map((main, index) => ({
        main,
        translation: `Preklad riadku ${index + 1}`,
        group: index === 0 ? "Verse 1" : "Chorus",
      })),
    });
    songs.push(created.presentation);
  }
  const playlist = await send("POST", "/playlists", { name: "Sunday", showInDashboard: true });
  await send("PUT", `/playlists/${playlist.id}/entries`, {
    entries: songs.map((song) => ({ type: "presentation", presentationId: song.id })),
  });
  await send("POST", "/stage/state", {
    presentationId: songs[0].id,
    currentSlideId: songs[0].slides[0].id,
    playlistId: playlist.id,
    entryIndex: 0,
  });
  await send("PUT", "/bible/preferences", { mainTranslation: "eng-kjv", characterLimit: 320 });
  await send("POST", "/bible/trigger", {
    translation: "eng-kjv", book: "Hebrews", bookCode: "HEB", bookNumber: 58, chapter: 11, verseStart: 1,
  });
  await send("PUT", "/api/stage", {
    currentText: "A line of another program", nextText: "Its next line",
    currentTranslation: "Riadok iného programu", nextTranslation: "Jeho ďalší riadok",
    currentSong: "Their song", nextSong: "Another song", currentGroup: "Verse 1", nextGroup: "Chorus",
  });
  const sermon = await send("POST", "/bible/presentations", { name: "Sermon" });
  await send("POST", `/bible/presentations/${sermon.id}/append`, {
    slides: [1, 2].map((verse) => ({
      bibleMain: `Point ${verse} of the sermon`,
      bibleTranslation: `Bod ${verse} kázne`,
      bibleMainReference: `Hebrews 11:${verse}`,
      bibleTranslationReference: `Židom 11:${verse}`,
    })),
  });
  const output = "/stream/api/outputs/stream";
  await send("POST", `${output}/nameplates`, { primaryText: "Ján Hosť", secondaryText: "guest" });
  const scene = await send("POST", `${output}/scenes`, { name: "Song text", kind: "base" });
  await send("POST", `/stream/api/scenes/${scene.id}/elements`, {
    kind: "lyrics",
    show_main: true,
    show_translation: true,
    main_style: STREAM_TEXT,
    translation_style: { ...STREAM_TEXT, sizePct: 5, color: "#cccccc" },
    frame: { xPct: 5, yPct: 60, wPct: 90, hPct: 35 },
  });
  await send("PUT", `${output}/active-scene`, { sceneId: scene.id });
}

/** The server counts from its own clock, so the target is set anew for each picture that shows it. */
async function startsIn(hours: number): Promise<void> {
  const target = new Date(Date.now() + hours * 3_600_000 + 45_000).toISOString();
  await send("POST", "/timers/command", { command: "set_countdown_target", target });
}

async function open(browser: Browser, profile: BrowserContextOptions, url: string): Promise<Page> {
  const context = await browser.newContext({
    ...profile,
    baseURL,
    locale: "sk-SK",
    timezoneId: "Europe/Bratislava",
    reducedMotion: "reduce",
  });
  const page = await context.newPage();
  await page.clock.setFixedTime(NOW);
  await page.goto(url);
  return page;
}

type Picture = {
  url: string;
  ready: string;
  /** What is opened on the page before the picture. */
  act?: (page: Page) => Promise<void>;
};

/** The pages show whether their live socket is open, so the picture waits for it. */
async function connected(page: Page): Promise<void> {
  await page.waitForFunction(() => {
    const said = (part: string, attribute: string, open: string) =>
      [...document.querySelectorAll(`${part}[${attribute}]`)].every((one) => one.getAttribute(attribute) === open);
    return (
      said('[data-role="ws-dot"]', "data-connected", "true") &&
      said("", "data-ws", "connected") &&
      said("", "data-ws-state", "connected")
    );
  });
}

/** The version is hidden and still takes its place, which is wider for a "2" than
 * for a "1": the pictures are taken with one and the same. */
async function onePictureVersion(page: Page): Promise<void> {
  await page.waitForFunction(() =>
    [...document.querySelectorAll('[data-testid="version"]')].every((label) => label.textContent),
  );
  await page.evaluate(() => {
    for (const label of document.querySelectorAll('[class*="version"], [data-testid="version"]')) {
      const texts = document.createTreeWalker(label, NodeFilter.SHOW_TEXT);
      while (texts.nextNode()) {
        const text = texts.currentNode;
        text.nodeValue = (text.nodeValue ?? "").replace(/\d+\.\d+\.\d+/, "1.3.1");
      }
    }
  });
}

async function picture(browser: Browser, name: string, profile: BrowserContextOptions, { url, ready, act }: Picture): Promise<void> {
  await startsIn(2);
  const page = await open(browser, profile, url);
  const errors: string[] = [];
  attachConsoleErrorCollector(page, errors);
  await page.waitForSelector(ready, { state: "attached", timeout: 30_000 });
  if (act) await act(page);
  await connected(page);
  await page.evaluate(() => document.fonts.ready);
  await onePictureVersion(page);
  await page.addStyleTag({ content: HIDDEN });
  await expect(page).toHaveScreenshot(`${name}.png`, {
    animations: "disabled",
    caret: "hide",
    timeout: 30_000,
  });
  expect(errors, "browser console").toEqual([]);
  await page.context().close();
}

const WASM_READY = 'body[data-wasm-ready="true"]';

async function openSong(page: Page): Promise<void> {
  await page.locator('[data-role="playlist-item"]').first().click();
  await page.locator('[data-role="presentation-item"]').first().click();
  await expect(page.locator("[data-slide-id]").first()).toBeVisible();
}

async function editSong(page: Page): Promise<void> {
  await openSong(page);
  await page.locator('[data-role="mode-toggle"][data-mode="edit"]:visible').click();
  await expect(page.locator('[data-slide-id] [data-field="main"]').first()).toBeVisible();
}

/** The other colours of the operator's pages (Nastavenia → Farby). */
async function openTurquoiseSong(page: Page): Promise<void> {
  await page.evaluate(() => localStorage.setItem("presenter:theme", JSON.stringify("turquoise")));
  await page.reload();
  await page.waitForSelector(WASM_READY, { state: "attached", timeout: 30_000 });
  await openSong(page);
}

async function newSong(page: Page): Promise<void> {
  await page.locator('[data-role="library-item"]').first().click();
  await page.locator('[data-role="presentation-create"]:visible').first().click();
  await expect(page.locator('[data-role="presentation-create-name"]')).toBeVisible();
}

const PAGES: ({ name: string } & Picture)[] = [
  { name: "home", url: "/", ready: "body" },
  { name: "songs", url: "/ui/operator", ready: WASM_READY },
  { name: "song", url: "/ui/operator", ready: WASM_READY, act: openSong },
  { name: "song-edit", url: "/ui/operator", ready: WASM_READY, act: editSong },
  { name: "song-turquoise", url: "/ui/operator", ready: WASM_READY, act: openTurquoiseSong },
  { name: "song-new", url: "/ui/operator", ready: WASM_READY, act: newSong },
  { name: "bible", url: "/ui/operator/bible", ready: WASM_READY },
  { name: "timers", url: "/ui/operator/timers", ready: WASM_READY },
  { name: "ai", url: "/ui/operator/ai", ready: WASM_READY },
  { name: "nameplates", url: "/ui/operator/menovky", ready: WASM_READY },
  { name: "settings", url: "/ui/operator/settings", ready: WASM_READY },
  { name: "study", url: "/ui/study?t=eng-kjv&p=HEB.11", ready: WASM_READY },
  { name: "study-search", url: "/ui/study?view=search&t=eng-kjv&q=faith", ready: WASM_READY },
  { name: "study-sermons", url: "/ui/study?view=sermons", ready: WASM_READY },
  { name: "interpreter", url: "/ui/sepkar", ready: WASM_READY },
  { name: "interpreter-tips", url: "/ui/interpreter", ready: WASM_READY },
  { name: "settings-alone", url: "/ui/settings", ready: WASM_READY },
  { name: "guest-qr", url: "/ui/guest-qr", ready: WASM_READY },
];

for (const { name, ...page } of PAGES) {
  for (const [size, profile] of [["phone", PHONE_390], ["desktop", DESKTOP]] as const) {
    test(`${name}, ${size}`, async ({ browser }) => {
      await picture(browser, `${name}-${size}`, profile, page);
    });
  }
}

test("tablet with a sermon", async ({ browser }) => {
  await picture(browser, "tablet", TABLET, {
    url: "/ui/tablet",
    ready: WASM_READY,
    act: async (page) => {
      await page.locator('[data-role="presentation-button"]').first().click();
      await expect(page.locator('[data-role="slides"]')).toContainText("Point 2");
    },
  });
});

test("stream editor", async ({ browser }) => {
  await picture(browser, "stream-editor", { viewport: { width: 1440, height: 900 } }, { url: "/ui/stream", ready: WASM_READY });
});

test("stream page", async ({ browser }) => {
  await picture(browser, "stream", TV, {
    url: "/stream/stream",
    ready: "body",
    act: async (page) => {
      await expect(page.getByText("Amazing grace! how sweet the sound").first()).toBeVisible();
    },
  });
});

for (const code of ["worship-snv", "worship-pp", "fulltext", "bible", "preach", "timer", "api", "camera-crew"]) {
  test(`stage display ${code}`, async ({ browser }) => {
    const url = code === "camera-crew" ? "/ui/camera" : "/stage";
    if (code !== "camera-crew") await send("POST", "/stage/layout", { code });
    await picture(browser, `stage-${code}`, TV, { url, ready: `${WASM_READY}[data-layout-code="${code}"]` });
  });
}
