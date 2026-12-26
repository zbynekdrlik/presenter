/**
 * #1129 — plants, metals, animals … of a chapter are tappable (owner, 25.12.2026: "libanonský
 * céder, tak by mohlo vygenerovať nejaké info o tom strome a nejaké fotky"): the first tap makes
 * the article with photos and a video, a second open shows the stored one without a new call.
 * The AI, YouTube oEmbed and Wikimedia Commons are one node fake.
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
import { serveMapAndMedia } from "./study-map-routes";
import { expectChapter, finish, openStudy, verse } from "./study-support";

test.describe.configure({ timeout: 180_000 });

const URL_1KI_7 = "/ui/study?t=slk-seb&p=1KI.7";
const KEY_1KI_7 = "slk-seb:1KI.7";
const ENVS = {
  PRESENTER_STUDY_PLACES_AI: () => "on",
  PRESENTER_AI_API_URL: (base: string) => `${base}/v1`,
  PRESENTER_STUDY_PLACES_OEMBED_URL: (base: string) => `${base}/oembed`,
  PRESENTER_STUDY_PLACES_COMMONS_URL: (base: string) => `${base}/commons`,
};

let serverHandle: ServerHandle | undefined;
let baseURL = "";
let fake: http.Server | undefined;
let articles = 0;
const searches: string[] = [];

function said(content: unknown): unknown {
  return {
    choices: [
      { message: { role: "assistant", content: JSON.stringify(content) }, finish_reason: "stop" },
    ],
  };
}

const ARTICLE = {
  sections: [
    { heading: "Čo je to za rastlinu", text: "Ihličnatý strom, vysoký do 40 metrov." },
    { heading: "V Biblii", text: "Šalamún z neho staval (1 Kr 6:9)." },
  ],
  videoUrls: ["https://www.youtube.com/watch?v=yURJfvnInAU"],
  photoSearches: ["Cedrus libani", "cedar wood coffin"],
};

/** One pixel: the server reads the previews for the AI, the browser shows them. */
const PIXEL = Buffer.from(
  "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==",
  "base64",
);

function photo(base: string, name: string): unknown {
  const upload = "https://upload.wikimedia.org/wikipedia/commons";
  return {
    index: 1,
    imageinfo: [
      {
        mime: "image/jpeg",
        width: 800,
        url: `${upload}/${name}.jpg`,
        thumburl: `${base}/thumb/500px-${name}.png`,
        descriptionurl: `https://commons.wikimedia.org/wiki/File:${name}`,
        extmetadata: { LicenseShortName: { value: "CC0" }, ImageDescription: { value: `Picture of ${name}` } },
      },
    ],
  };
}

function answerAi(raw: string): unknown {
  if (raw.includes("bible_thing_article")) {
    articles += 1;
    return said(ARTICLE);
  }
  // Three candidates: the tree, the plaque it leaves out, the coffin.
  if (raw.includes("bible_thing_photos")) return said({ photos: [3, 1] });
  // The server's health check reads the list of models here too.
  if (!raw.includes("bible_place_captions")) return { data: [] };
  const asked = JSON.parse(JSON.parse(raw).messages[1].content) as { n: number }[];
  return said({ texts: asked.map(({ n }) => ({ n, slovak: `Slovenský popis ${n}` })) });
}

test.beforeAll(async ({}, testInfo) => {
  fake = http.createServer((req, res) => {
    let raw = "";
    req.on("data", (chunk) => (raw += chunk));
    req.on("end", () => {
      const url = new URL(req.url ?? "/", "http://fake");
      if (url.pathname.startsWith("/thumb/")) {
        res.writeHead(200, { "content-type": "image/png" });
        res.end(PIXEL);
        return;
      }
      let body: unknown;
      if (url.pathname === "/oembed") {
        body = { title: "Cedars of Lebanon", author_name: "Kanál", thumbnail_url: "https://i.ytimg.com/vi/x/0.jpg" };
      } else if (url.pathname === "/commons") {
        // The tree has a category of that name, the coffin only a search finds.
        const asked = url.searchParams.get("gcmtitle") ?? url.searchParams.get("gsrsearch") ?? "";
        searches.push(asked);
        const none = asked === "Category:cedar wood coffin";
        const names = asked.includes("Cedrus") ? ["tree", "plaque"] : ["coffin"];
        const own = `http://${req.headers.host}`;
        body = none ? {} : { query: { pages: names.map((name) => photo(own, name)) } };
      } else {
        body = answerAi(raw);
      }
      res.writeHead(200, { "content-type": "application/json" });
      res.end(JSON.stringify(body));
    });
  });
  await new Promise<void>((resolve) => fake?.listen(0, "127.0.0.1", () => resolve()));
  const base = `http://127.0.0.1:${(fake.address() as AddressInfo).port}`;
  const cfg = deriveTestConfig(testInfo);
  baseURL = cfg.baseURL;
  await refreshDevData(cfg.dbUrl);
  const saved = Object.keys(ENVS).map((name) => [name, process.env[name]] as const);
  for (const [name, value] of Object.entries(ENVS)) process.env[name] = value(base);
  try {
    serverHandle = await startTestServer(cfg.port, cfg.dbUrl, cfg.oscPort);
  } finally {
    for (const [name, value] of saved) {
      if (value === undefined) delete process.env[name];
      else process.env[name] = value;
    }
  }
});

test.afterAll(async () => {
  await stopServer(serverHandle);
  await new Promise<void>((resolve) => (fake ? fake.close(() => resolve()) : resolve()));
});

const sheet = (page: Page) => page.locator('[data-role="thing-sheet"]');
const role = (page: Page, name: string) => sheet(page).locator(`[data-role="${name}"]`);
const mark = (page: Page, number: number, id: string) =>
  verse(page, number).locator(`[data-role="bible-thing"][data-thing="${id}"]`).first();

test("phone: a tap on the cedar gathers its article, photos and video, then keeps them", async ({ browser }) => {
  const opened = await openStudy(browser, baseURL, PHONE_390, URL_1KI_7, KEY_1KI_7, async (page) => {
    await serveMapAndMedia(page, []);
  });
  const { page } = opened;
  await expect(mark(page, 14, "bronze")).toBeVisible();
  await mark(page, 2, "cedar").tap();
  await expect(sheet(page)).toHaveAttribute("data-state", "ready");
  await expect(page).toHaveURL(/[?&]s=vec-cedar/);
  await expect(role(page, "thing-kind")).toHaveText(/^rastlina · spomína sa v \d+ veršoch$/);
  await expect(role(page, "place-article")).toHaveAttribute("data-article-state", "ready");
  await expect(role(page, "place-article").locator("h4")).toHaveText(["Čo je to za rastlinu", "V Biblii"]);
  await expect(role(page, "place-photo")).toHaveCount(2);
  // The AI looked at them: its order, without the plaque.
  await expect(role(page, "place-photo").locator("img").first()).toHaveAttribute("src", /coffin/);
  await expect(role(page, "place-photo").locator("img").last()).toHaveAttribute("src", /tree/);
  await expect(role(page, "place-video")).toContainText("Slovenský popis");
  await expect(role(page, "thing-stored")).toContainText("Uložené ");
  // Categories first, then the searches for what is missing (the tree again: shown once).
  expect(searches).toEqual([
    "Category:Cedrus libani",
    "Category:cedar wood coffin",
    "Cedrus libani filetype:bitmap",
    "cedar wood coffin filetype:bitmap",
  ]);

  // A verse of the text opens, Back returns to the sheet, and another Back closes it.
  await role(page, "place-text-ref").tap();
  await expectChapter(page, "slk-seb:1KI.6");
  await page.goBack();
  await expect(role(page, "place-article")).toHaveAttribute("data-article-state", "ready");
  await page.goBack();
  await expect(sheet(page)).toHaveCount(0);
  await expectChapter(page, KEY_1KI_7);

  await mark(page, 2, "cedar").tap();
  await expect(role(page, "place-photo")).toHaveCount(2);
  expect(articles, "the stored article is paid for once").toBe(1);
  await finish(opened);
});

test("desktop: with the numbers on, a word belongs to its number and no thing is marked", async ({ browser }) => {
  const opened = await openStudy(
    browser,
    baseURL,
    { viewport: { width: 1280, height: 800 } },
    "/ui/study?t=eng-kjv&p=1KI.7",
    "eng-kjv:1KI.7",
  );
  const { page } = opened;
  await expect(mark(page, 2, "cedar")).toBeVisible();
  await page.locator('[data-role="study-numbers"]').click();
  await expect(page.locator('[data-role="bible-thing"]')).toHaveCount(0);
  await finish(opened);
});
