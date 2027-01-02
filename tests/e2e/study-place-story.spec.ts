/**
 * #1089 — the place sheet with the site's AI for places ON: the FIRST tap on a
 * place starts its article (one call with web search) and the chapter's era
 * scene, the sheet shows them being gathered and then filled; a second open
 * shows the stored ones at once with no new call; a video plays inside the
 * app; "Aktualizovať" remakes both while the stored ones stay shown.
 * The AI, YouTube oEmbed and Wikidata are one node fake; map tiles, photos and
 * the embed are answered inside the test. Nothing here reaches a wall (T11).
 */
import http from "node:http";
import type { AddressInfo } from "node:net";
import { test, expect, type Page } from "@playwright/test";
import {
  deriveTestConfig,
  PHONE_390,
  refreshDevData,
  startTestServer,
  stopServer,
  type ServerHandle,
} from "./support";
import { serveMapAndMedia, WEBGL_LAUNCH } from "./study-map-routes";
import { expectChapter, finish, openStudy, verse } from "./study-support";

test.describe.configure({ timeout: 180_000 });
test.use(WEBGL_LAUNCH);

const SEB_2SA_8 = "/ui/study?t=slk-seb&p=2SA.8";
const METEG = "a0a52ec";
const DAMASK = "a69c1d4";
const VIDEO = "yURJfvnInAU";

let serverHandle: ServerHandle | undefined;
let baseURL = "";
let fake: http.Server | undefined;
/** Answers given per kind, and what the next article says. */
const calls = { article: 0, scene: 0 };
/** #1117: the texts of each paid call for the captions and titles. */
const translated: string[][] = [];
let edition = 1;
let delayMs = 400;
/** The next article call for this English place name fails (500). */
let failOnce: string | null = null;

function article(): unknown {
  const content = {
    sections: [
      { heading: edition === 1 ? "O mieste" : "O mieste (nové)", text: "Mesto, ktoré Dávid vzal Filištíncom." },
      { heading: "V Biblii", text: "Spomína sa pri Dávidových víťazstvách (2 Sam 8:1, 3). Z púšte pri Meteg (1 Sam 17:4–6) prišli Filištínci.\n\nDruhý odsek o meste (2 Sam 5:17)." },
    ],
    // A page's own way of writing a date (SNV 18.12.2026: "March 1, 2026" next to "2025-10-29").
    news: [{ date: "March 1, 2026", text: "Nový výskum lokality.", sourceUrl: "https://news.example/meteg" }],
    videoUrls: [`https://www.youtube.com/watch?v=${VIDEO}`],
  };
  return {
    choices: [
      {
        message: {
          role: "assistant",
          content: JSON.stringify(content),
          annotations: [
            { type: "url_citation", url_citation: { url: "https://news.example/meteg", title: "Výskum" } },
          ],
        },
        finish_reason: "stop",
      },
    ],
    usage: { prompt_tokens: 10, completion_tokens: 20, total_tokens: 30 },
  };
}

let questionsAsked = 0;

function answer(): unknown {
  const content = {
    heading: "Správa mesta",
    text: "Mesto spravovali Filištínci.\n\nDávid im ho vzal (2 Sam 8:1).",
  };
  return {
    choices: [
      {
        message: {
          role: "assistant",
          content: JSON.stringify(content),
          annotations: [
            { type: "url_citation", url_citation: { url: "https://answers.example/meteg", title: "Kto vládol" } },
          ],
        },
        finish_reason: "stop",
      },
    ],
    usage: { prompt_tokens: 10, completion_tokens: 20, total_tokens: 30 },
  };
}

/** The compass of a map seen from straight above. */
const NORTH_UP = /rotateX\(0deg\) rotateZ\(-?0deg\)/;

/** The map has fitted its scene by then, if it does when full screen turns: 60 ms and a flight of 600 ms. */
const FITTED_BY = 1000;

function scene(): unknown {
  const content = {
    era: { title: "Dávidovo kráľovstvo", years: "okolo 1000 pred Kr.", summary: "Dávid porazil susedov." },
    areas: [
      {
        name: "Izrael",
        kind: "kingdom",
        ruler: "Dávid",
        colour: "rust",
        ring: [[34.6, 31.0], [35.6, 31.0], [35.6, 33.2], [34.9, 33.2]],
      },
    ],
    routes: [{ name: "Dávidove výpravy", who: "Dávid", stops: [
      { placeId: METEG, name: "", lon: 0, lat: 0 },
      { placeId: DAMASK, name: "", lon: 0, lat: 0 },
      { placeId: METEG, name: "", lon: 0, lat: 0 },
    ] }],
    points: [{ name: "Veľké more", lon: 34.5, lat: 32.5, note: "" }],
    focus: [],
  };
  return {
    choices: [{ message: { role: "assistant", content: JSON.stringify(content) }, finish_reason: "stop" }],
    usage: { prompt_tokens: 10, completion_tokens: 20, total_tokens: 30 },
  };
}

/** What the fake AI says of the texts it was sent, number by number. */
const SLOVAK: Record<string, string> = {
  "panorama of Tell es Safi": "Panoráma Tell es-Safi",
  "ruins at Tell es Safi": "Ruiny v Tell es-Safi",
  "Meteg-Amma from a drone": "Meteg-Amma z dronu",
};

function captions(raw: string): unknown {
  const asked = JSON.parse(JSON.parse(raw).messages[1].content) as { n: number; text: string }[];
  translated.push(asked.map(({ text }) => text));
  const texts = asked.filter(({ text }) => SLOVAK[text]).map(({ n, text }) => ({ n, slovak: SLOVAK[text] }));
  return {
    choices: [{ message: { role: "assistant", content: JSON.stringify({ texts }) }, finish_reason: "stop" }],
    usage: { prompt_tokens: 10, completion_tokens: 20, total_tokens: 30 },
  };
}

function json(res: http.ServerResponse, body: unknown): void {
  res.writeHead(200, { "content-type": "application/json" });
  res.end(JSON.stringify(body));
}

test.beforeAll(async ({}, testInfo) => {
  fake = http.createServer((req, res) => {
    let raw = "";
    req.on("data", (chunk) => (raw += chunk));
    req.on("end", () => {
      if (req.method === "GET" && req.url?.startsWith("/oembed")) {
        return json(res, { title: "Meteg-Amma from a drone", author_name: "Kanál", thumbnail_url: "https://i.ytimg.com/vi/x/0.jpg" });
      }
      if (req.method === "GET" && req.url?.startsWith("/wikidata")) {
        return json(res, { entities: {} });
      }
      if (req.method !== "POST" || !req.url?.endsWith("/chat/completions")) {
        res.writeHead(404);
        res.end();
        return;
      }
      if (raw.includes("bible_place_answer")) {
        questionsAsked += 1;
        setTimeout(() => json(res, answer()), 1500);
        return;
      }
      if (raw.includes("bible_place_captions")) {
        return json(res, captions(raw));
      }
      const kind = raw.includes("bible_era_scene") ? "scene" : "article";
      calls[kind] += 1;
      if (kind === "article" && failOnce && raw.includes(failOnce)) {
        failOnce = null;
        res.writeHead(500, { "content-type": "application/json" });
        res.end(JSON.stringify({ error: { message: "upstream down" } }));
        return;
      }
      setTimeout(() => json(res, kind === "scene" ? scene() : article()), delayMs);
    });
  });
  await new Promise<void>((resolve) => fake?.listen(0, "127.0.0.1", () => resolve()));
  const port = (fake.address() as AddressInfo).port;
  const cfg = deriveTestConfig(testInfo);
  baseURL = cfg.baseURL;
  await refreshDevData(cfg.dbUrl);
  const names = [
    "PRESENTER_STUDY_PLACES_AI",
    "PRESENTER_AI_API_URL",
    "PRESENTER_STUDY_PLACES_OEMBED_URL",
    "PRESENTER_STUDY_PLACES_WIKIDATA_URL",
  ] as const;
  const saved = Object.fromEntries(names.map((name) => [name, process.env[name]]));
  process.env.PRESENTER_STUDY_PLACES_AI = "on";
  process.env.PRESENTER_AI_API_URL = `http://127.0.0.1:${port}/v1`;
  process.env.PRESENTER_STUDY_PLACES_OEMBED_URL = `http://127.0.0.1:${port}/oembed`;
  process.env.PRESENTER_STUDY_PLACES_WIKIDATA_URL = `http://127.0.0.1:${port}/wikidata`;
  try {
    serverHandle = await startTestServer(cfg.port, cfg.dbUrl, cfg.oscPort);
  } finally {
    for (const name of names) {
      if (saved[name] === undefined) delete process.env[name];
      else process.env[name] = saved[name];
    }
  }
});

test.afterAll(async () => {
  await stopServer(serverHandle);
  serverHandle = undefined;
  await new Promise<void>((resolve) => (fake ? fake.close(() => resolve()) : resolve()));
});

const sheet = (page: Page) => page.locator('[data-role="place-sheet"]');
const role = (page: Page, name: string) => sheet(page).locator(`[data-role="${name}"]`);
const mark = (page: Page) => verse(page, 1).locator(`[data-role="bible-place"][data-place="${METEG}"]`);

test("phone: the first tap gathers the article and the era map, a second open shows them at once", async ({
  browser,
}) => {
  const asked: string[] = [];
  const opened = await openStudy(browser, baseURL, PHONE_390, SEB_2SA_8, "slk-seb:2SA.8", async (page) => {
    await serveMapAndMedia(page, asked);
  });
  const { page } = opened;
  await mark(page).tap();
  await expect(sheet(page)).toHaveAttribute("data-state", "ready");
  // Gathered first, then filled.
  await expect(role(page, "place-article-loading")).toBeVisible();
  await expect(role(page, "place-article")).toHaveAttribute("data-article-state", "ready");
  const article = role(page, "place-article");
  // The sheet's label already says "O mieste": the model's own first heading is not repeated under it.
  await expect(article.locator("h4")).toHaveText(["V Biblii", "Novinky"]);
  await expect(article.getByText("O mieste", { exact: true })).toHaveCount(1);
  await expect(role(page, "place-article-ai-note")).toContainText("Pripravila AI z webových zdrojov");
  await expect(role(page, "place-article-source")).toHaveAttribute("href", "https://news.example/meteg");
  await expect(role(page, "place-news")).toContainText("Nový výskum lokality.");
  await expect(role(page, "place-news").locator("time")).toHaveText(["1. 3. 2026"]);
  // The era map draws the chapter's scene.
  const map = role(page, "place-map");
  await expect(map).toHaveAttribute("data-scene-state", "ready");
  await expect(map.locator('[data-role="place-map-canvas"]')).toHaveAttribute("data-scene-drawn", "true");
  // The map fills its box: MapLibre's own css, loaded after ours, once made it 0 px high (SNV
  // 18.12.2026: an empty parchment box, the pin clipped away).
  const mapBox = await map.boundingBox();
  const canvasBox = await map.locator('[data-role="place-map-canvas"]').boundingBox();
  expect(canvasBox?.height ?? 0, "the map canvas fills its box").toBeGreaterThan((mapBox?.height ?? 0) * 0.9);
  const tapped = await map.evaluate((box) => {
    const r = box.getBoundingClientRect();
    const hit = document.elementFromPoint(r.left + r.width * 0.25, r.top + r.height * 0.6);
    return hit?.closest('[data-role="place-map-canvas"]') !== null;
  });
  expect(tapped, "a finger on the map lands on the map").toBe(true);
  // #1100: the chapter's own years, never the model's ("okolo 1000 pred Kr.").
  await expect(role(page, "place-era")).toHaveText("Dávidovo kráľovstvo · okolo 1003 – 993 pred Kr.");
  await expect(role(page, "place-era-summary")).toHaveText("Dávid porazil susedov.");
  await role(page, "place-map-legend").tap();
  await expect(role(page, "place-map-legend-panel")).toContainText("Izrael · Dávid");
  await expect(role(page, "place-map-legend-panel")).toContainText("Dávidove výpravy · 486 km");
  // #1217: how far the route goes.
  await expect(role(page, "place-route-name")).toHaveText("Dávidove výpravy · spolu 486 km");
  // #1221: from where to where, and each visit with its number, on the pin of the tapped place too.
  await expect(role(page, "place-route-stops")).toHaveText("1 Meteg-Amma – 243 km → 2 Damask – 243 km → 3 Meteg-Amma");
  await expect(map.locator(".study-era-pin")).toHaveText("1·3");
  // The map has flown to the scene: 31.0 – 33.51 north on the 214 px between the title and the keys.
  // 100 km are then 76.7 px wide.
  const scale = map.locator(".maplibregl-ctrl-scale");
  await expect(scale).toHaveText(/^100\skm$/);
  await expect
    .poll(async () => Math.abs(((await scale.boundingBox())?.width ?? 0) - 76.7), { message: "how long 100 km are" })
    .toBeLessThan(2);
  // From straight above: on a tilted map the same bar would be wrong to the north.
  const needle = map.locator(".maplibregl-ctrl-compass .maplibregl-ctrl-icon");
  await expect(needle).toHaveAttribute("style", NORTH_UP);
  const uncovered = await scale.evaluate((bar) => {
    const r = bar.getBoundingClientRect();
    return document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2) === bar;
  });
  expect(uncovered, "nothing lies over the scale bar").toBe(true);
  // In full screen the route gets the whole of it, and goes back with it.
  const whole = role(page, "place-map-full");
  await whole.tap();
  await expect(scale).toHaveText(/^50\skm$/);
  await whole.tap();
  await expect(scale).toHaveText(/^100\skm$/);
  // A map that the reader has moved stays as it is.
  await whole.tap();
  await expect(scale).toHaveText(/^50\skm$/);
  await page.mouse.move(200, 500);
  await page.mouse.down();
  await page.mouse.move(230, 560, { steps: 5 });
  await page.mouse.up();
  await whole.tap();
  await expect(map).not.toHaveClass(/study-era-map--full/);
  await page.waitForTimeout(FITTED_BY);
  await expect(scale).toHaveText(/^50\skm$/);
  await expect(role(page, "place-stored")).toContainText("Uložené ");
  expect(calls).toEqual({ article: 1, scene: 1 });

  // A second open: the stored story at once, no new paid call.
  await page.goBack();
  await expect(sheet(page)).toHaveCount(0);
  await mark(page).tap();
  await expect(role(page, "place-article")).toHaveAttribute("data-article-state", "ready");
  await expect(role(page, "place-map")).toHaveAttribute("data-scene-state", "ready");
  expect(calls).toEqual({ article: 1, scene: 1 });

  // Nor is a map that the reader has turned by the compass put back.
  await expect(scale).toHaveText(/^100\skm$/);
  await expect(needle).toHaveAttribute("style", NORTH_UP);
  const at = (await needle.boundingBox())!;
  // By its edge: a drag from the very middle has no angle and turns nothing.
  await page.mouse.move(at.x + at.width / 2, at.y + 4);
  await page.mouse.down();
  await page.mouse.move(at.x + at.width / 2 - 60, at.y + 4, { steps: 5 });
  await page.mouse.up();
  await expect(needle).not.toHaveAttribute("style", NORTH_UP);
  const turned = (await needle.getAttribute("style"))!;
  await whole.tap();
  await expect(map).toHaveClass(/study-era-map--full/);
  await page.waitForTimeout(FITTED_BY);
  await expect(needle).toHaveAttribute("style", turned);
  await whole.tap();
  await expectChapter(page, "slk-seb:2SA.8");
  await finish(opened);
});

// #1100, owner 22.12.2026: "mal by som na nich vedieť kliknúť aby mi otvorilo to miesto na čítanie
// a keď dám späť aby ma dalo naspäť do vysvetlivky k miestu".
test("phone: a verse in the article opens it for reading, Back returns to the sheet where it was", async ({
  browser,
}) => {
  const asked: string[] = [];
  const opened = await openStudy(browser, baseURL, PHONE_390, SEB_2SA_8, "slk-seb:2SA.8", async (page) => {
    await serveMapAndMedia(page, asked);
  });
  const { page } = opened;
  await mark(page).tap();
  const links = role(page, "place-article").locator('[data-role="place-text-ref"]');
  await expect(links).toHaveText(["2 Sam 8:1", "3", "1 Sam 17:4–6", "2 Sam 5:17"]);
  await expect(role(page, "place-map")).toHaveAttribute("data-scene-state", "ready");
  const body = sheet(page).locator(".study-sheet__body");
  const offset = () => body.evaluate((el) => Math.round(el.scrollTop));

  await links.nth(2).evaluate((el) => el.scrollIntoView({ block: "start" }));
  // A whole number of px: a phone's screen has fractions of one.
  await body.evaluate((el) => (el.scrollTop = Math.floor(el.scrollTop) - 40));
  const left = await offset();
  expect(left, "the article is below the map: the sheet is scrolled").toBeGreaterThan(100);
  await links.nth(2).tap();
  await expect(sheet(page)).toHaveCount(0);
  await expectChapter(page, "slk-seb:1SA.17");
  await expect(verse(page, 4)).toBeInViewport();

  await page.goBack();
  await expect(sheet(page)).toHaveAttribute("data-state", "ready");
  await expect(links).toHaveCount(4);
  await expect.poll(offset, { message: "the sheet is where the reader left it" }).toBe(left);
  // Forward to the verse and Back again: still there.
  await page.goForward();
  await expect(sheet(page)).toHaveCount(0);
  await page.goBack();
  await expect(links).toHaveCount(4);
  await expect.poll(offset).toBe(left);

  // Another verse, from the chips under the article: the same way back, and one more Back closes it.
  await role(page, "place-verse").first().tap();
  await expect(sheet(page)).toHaveCount(0);
  await expectChapter(page, "slk-seb:2SA.8");
  await page.goBack();
  await expect(sheet(page)).toHaveAttribute("data-state", "ready");
  await page.goBack();
  await expect(sheet(page)).toHaveCount(0);
  await expectChapter(page, "slk-seb:2SA.8");
  await finish(opened);
});

// #1101, owner 22.12.2026: a question to the AI, then "zapracovať do informácií o mieste".
test("phone: a question about the place is answered and put into its information", async ({ browser }) => {
  const asked: string[] = [];
  const opened = await openStudy(browser, baseURL, PHONE_390, SEB_2SA_8, "slk-seb:2SA.8", async (page) => {
    await serveMapAndMedia(page, asked);
  });
  const { page } = opened;
  const before = questionsAsked;
  await mark(page).tap();
  await expect(role(page, "place-article")).toHaveAttribute("data-article-state", "ready");
  const send = role(page, "place-question-ask");
  await expect(send).toBeDisabled();
  await role(page, "place-question-text").fill("Kto tu vládol?");
  // An unsent question survives a verse opened from the article.
  await role(page, "place-article").locator('[data-role="place-text-ref"]').first().tap();
  await expect(sheet(page)).toHaveCount(0);
  await page.goBack();
  await expect(role(page, "place-question-text")).toHaveValue("Kto tu vládol?");
  await send.tap();
  const card = role(page, "place-question");
  await expect(card).toHaveAttribute("data-question-state", "running");
  await expect(role(page, "place-question-text")).toHaveValue("");
  await expect(card).toHaveAttribute("data-question-state", "ready", { timeout: 20_000 });
  await expect(card.locator("h4")).toHaveText("Správa mesta");
  await expect(card.locator('[data-role="place-text-ref"]')).toHaveText("2 Sam 8:1");
  await expect(role(page, "place-question-source")).toHaveAttribute("href", "https://answers.example/meteg");

  await role(page, "place-question-keep").tap();
  await expect(card).toHaveCount(0);
  await expect(role(page, "place-question-moved")).toBeVisible();
  const added = role(page, "place-article").locator('[data-role="place-added"]');
  await expect(added).toContainText("Mesto spravovali Filištínci.");
  await expect(added).toContainText("Doplnila AI na otázku: Kto tu vládol?");

  // Stored: a new visit has it, and nothing was asked again.
  await page.reload();
  await expect(added).toContainText("Mesto spravovali Filištínci.");
  expect(questionsAsked).toBe(before + 1);

  await role(page, "place-added-remove").tap();
  await expect(added).toHaveCount(0);
  await expect(card).toHaveAttribute("data-question-state", "ready");
  await role(page, "place-question-drop").tap();
  await expect(card).toHaveCount(0);
  // The cap's own sentence, and the text stays for tomorrow.
  const cap = "Dnes už bolo použitých 40 AI volaní pre miesta (denný limit) — skús zajtra.";
  await page.route(/\/questions$/, (route) =>
    route.request().method() === "POST"
      ? route.fulfill({ status: 429, json: { message: cap } })
      : route.fallback(),
  );
  await role(page, "place-question-text").fill("Kde to je dnes?");
  await send.tap();
  await expect(role(page, "place-question-refused")).toContainText(cap);
  await expect(role(page, "place-question-text")).toHaveValue("Kde to je dnes?");
  // The browser logs the deliberate 429.
  const deliberate = /status of 429/;
  expect(opened.errors.filter((text) => deliberate.test(text)).length).toBe(1);
  opened.errors.splice(0, opened.errors.length, ...opened.errors.filter((text) => !deliberate.test(text)));
  await finish(opened);
});

test("phone: a video plays inside the app", async ({ browser }) => {
  const asked: string[] = [];
  const opened = await openStudy(
    browser,
    baseURL,
    PHONE_390,
    `${SEB_2SA_8}&s=miesto-${METEG}`,
    "slk-seb:2SA.8",
    async (page) => {
      await serveMapAndMedia(page, asked);
    },
  );
  const { page } = opened;
  await expect(role(page, "place-article")).toHaveAttribute("data-article-state", "ready");
  const url = page.url();
  await expect(role(page, "place-video").first().locator("b")).toHaveText("Meteg-Amma z dronu");
  await role(page, "place-video").first().tap();
  const player = page.locator('[data-role="place-video-frame"]');
  await expect(player).toHaveAttribute("src", new RegExp(`^https://www\\.youtube-nocookie\\.com/embed/${VIDEO}\\?`));
  await expect(player).toHaveAttribute("title", "Meteg-Amma z dronu");
  // #1118: the player's own track, translated by YouTube, asked for once.
  const heard = page.frameLocator('[data-role="place-video-frame"]').locator("#heard");
  await expect(heard).toHaveAttribute("data-commands", "1");
  expect(JSON.parse((await heard.textContent()) ?? "null")).toMatchObject({
    event: "command",
    func: "setOption",
    args: ["captions", "track", { languageCode: "en", vss_id: ".en", translationLanguage: { languageCode: "sk" } }],
  });
  // #1130: large captions on a phone, under the picture, and the reader's own size is kept.
  await expect(heard).toHaveAttribute("data-size", "3");
  const box = await player.boundingBox();
  expect(box?.width).toBe(PHONE_390.viewport.width);
  expect(box?.height, "room for the captions under a 16:9 picture").toBeGreaterThan(330);
  await expect(page.locator('[data-role="place-video-text-larger"]')).toBeDisabled();
  await page.locator('[data-role="place-video-text-smaller"]').tap();
  await expect(heard).toHaveAttribute("data-size", "2");
  await page.locator('[data-role="place-video-close"]').tap();
  await role(page, "place-video").first().tap();
  await expect(heard).toHaveAttribute("data-size", "2");
  // On its side the picture takes the whole height, nothing lies over it.
  await page.setViewportSize({ width: 844, height: 390 });
  await expect.poll(async () => (await player.boundingBox())?.height).toBe(390);
  const side = await player.boundingBox();
  const close = await page.locator('[data-role="place-video-close"]').boundingBox();
  expect(close?.x ?? 0).toBeGreaterThanOrEqual((side?.x ?? 0) + (side?.width ?? 0));
  await page.setViewportSize(PHONE_390.viewport);
  // Fullscreen comes from `allowfullscreen` alone (YouTube's own embed shape): with
  // `fullscreen` in `allow` too, Chrome warns "Allow attribute will take precedence
  // over 'allowfullscreen'." on every play.
  await expect(player).toHaveAttribute("allowfullscreen", "");
  expect(await player.getAttribute("allow"), "no fullscreen directive in allow").not.toMatch(/fullscreen/);
  expect(page.url(), "the video never leaves the app").toBe(url);
  await page.locator('[data-role="place-video-close"]').tap();
  await expect(page.locator('[data-role="place-video-player"]')).toHaveCount(0);
  await finish(opened);
});

// #1118: most videos have only an automatic track, which the player does not list; and a page
// that is not the player is never listened to.
test("computer: a video that lists no track is asked for the automatic ones, English last", async ({
  browser,
}) => {
  const asked: string[] = [];
  const opened = await openStudy(
    browser,
    baseURL,
    { viewport: { width: 1280, height: 900 } },
    `${SEB_2SA_8}&s=miesto-${METEG}`,
    "slk-seb:2SA.8",
    async (page) => {
      await serveMapAndMedia(page, asked, { track: null, silent: true });
    },
  );
  const { page } = opened;
  await role(page, "place-video").first().click();
  const heard = page.frameLocator('[data-role="place-video-frame"]').locator("#heard");
  await expect(heard).toBeAttached();
  // The player plays but has not told its captions; the same words from the page itself bring nothing.
  await page.evaluate(() => {
    const captions = { track: { languageCode: "en" }, tracklist: [] };
    for (const [event, info] of [["infoDelivery", { playerState: 1 }], ["apiInfoDelivery", { captions }]]) {
      window.postMessage(JSON.stringify({ event, info }), "*");
    }
  });
  await page.waitForTimeout(1_500);
  await expect(heard).toHaveAttribute("data-commands", "0");
  await page.evaluate(() => {
    const frame = document.querySelector<HTMLIFrameElement>('[data-role="place-video-frame"]');
    frame?.contentWindow?.postMessage(JSON.stringify({ event: "tell" }), "*");
  });
  await expect(heard).toHaveAttribute("data-last", "en");
  const [, , track] = JSON.parse((await heard.textContent()) ?? "null").args;
  expect(track).toMatchObject({ kind: "asr", translationLanguage: { languageCode: "sk" } });
  expect(Number(await heard.getAttribute("data-commands")), "one command for each language").toBeGreaterThan(5);
  await page.locator('[data-role="place-video-close"]').click();
  await finish(opened);
});

// #1117, owner 23.12.2026: "ak pastor peter nevie po anglicky tak nevie o com je dany obrazok".
for (const [size, profile] of [
  ["phone", PHONE_390],
  ["computer", { viewport: { width: 1280, height: 900 } }],
] as const) {
  test(`${size}: the captions of the photos are in Slovak, paid for once`, async ({ browser }) => {
    const asked: string[] = [];
    const opened = await openStudy(
      browser,
      baseURL,
      profile,
      `${SEB_2SA_8}&s=miesto-${METEG}`,
      "slk-seb:2SA.8",
      async (page) => {
        await serveMapAndMedia(page, asked);
      },
    );
    const { page } = opened;
    const photos = role(page, "place-photo");
    await expect(photos.first()).toHaveAttribute("aria-label", "Panoráma Tell es-Safi", { timeout: 30_000 });
    await expect(photos.last()).toHaveAttribute("aria-label", "Ruiny v Tell es-Safi");
    await expect(role(page, "place-texts-note")).toContainText("preložila AI");
    await photos.first().click();
    const viewer = page.locator('[data-role="place-photo-viewer"]');
    await expect(viewer.locator('[data-role="place-photo-caption"]').first()).toHaveText("Panoráma Tell es-Safi");
    await expect(viewer.locator("img").first()).toHaveAttribute("alt", "Panoráma Tell es-Safi");
    await viewer.locator('[data-role="place-photo-close"]').click();
    // One call held all the texts, each once; no other opening paid again.
    const mine = translated.filter((texts) => texts.includes("ruins at Tell es Safi"));
    expect(mine).toEqual([["panorama of Tell es Safi", "ruins at Tell es Safi", "Meteg-Amma from a drone"]]);
    await finish(opened);
  });
}

test("phone: Aktualizovať remakes the article and the map, the stored ones stay shown meanwhile", async ({
  browser,
}) => {
  const asked: string[] = [];
  const opened = await openStudy(
    browser,
    baseURL,
    PHONE_390,
    `${SEB_2SA_8}&s=miesto-${METEG}`,
    "slk-seb:2SA.8",
    async (page) => {
      await serveMapAndMedia(page, asked);
    },
  );
  const { page } = opened;
  await expect(role(page, "place-article")).toHaveAttribute("data-article-state", "ready");
  const before = { ...calls };
  edition = 2;
  delayMs = 2_500;

  await role(page, "place-update").tap();
  await expect(role(page, "place-updating")).toBeVisible();
  await expect(role(page, "place-update")).toBeDisabled();
  await expect(role(page, "place-article").locator("h4").first()).toHaveText("V Biblii");
  await expect(role(page, "place-article").locator("h4").first()).toHaveText("O mieste (nové)", {
    timeout: 30_000,
  });
  await expect(role(page, "place-updating")).toHaveCount(0);
  await expect(role(page, "place-update")).toBeEnabled();
  expect(calls).toEqual({ article: before.article + 1, scene: before.scene + 1 });
  delayMs = 400;
  await finish(opened);
});

test("phone: a failed article is made again with Skúsiť znova", async ({ browser }) => {
  failOnce = "Place: Damascus";
  const asked: string[] = [];
  const opened = await openStudy(
    browser,
    baseURL,
    PHONE_390,
    `${SEB_2SA_8}&s=miesto-${DAMASK}`,
    "slk-seb:2SA.8",
    async (page) => {
      await serveMapAndMedia(page, asked);
    },
  );
  const { page } = opened;
  await expect(sheet(page).locator(".study-sheet__title")).toHaveText("Damask");
  await expect(role(page, "place-article")).toHaveAttribute("data-article-state", "error", { timeout: 30_000 });
  await expect(role(page, "place-article-error")).toContainText("zlyhal");
  await role(page, "place-retry").tap();
  await expect(role(page, "place-article")).toHaveAttribute("data-article-state", "ready", { timeout: 30_000 });
  await expect(role(page, "place-article")).toContainText("Mesto, ktoré Dávid vzal Filištíncom.");
  await finish(opened);
});

