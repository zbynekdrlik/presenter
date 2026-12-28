/**
 * #1070 — a bookmark folder read and listened to like a reading-plan day
 * (owner 10.12.2026: "si robim zalozky o uzdraveni do priecinku health a chcel
 * by som si tie verse citat/pocuvat"). The Záložky sheet's "Čítať a počúvať"
 * opens the folder shown as `view=folder&folder=<id>`: its bookmarked verses
 * in the folder's order, each under its place, and "▶ Počúvať priečinok",
 * which reads them one after another over the #1067 playlist — each verse its
 * own server-cut file (`?from=V&to=V`), led by its place (#1171).
 *
 * The server talks to a FAKE Soniox (`PRESENTER_STUDY_TTS_URL`) answering
 * silent MP3 frames, as in `study-plan.spec.ts`. Nothing here reaches a wall (T11).
 */
import http from "node:http";
import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { AddressInfo } from "node:net";
import { test, expect, type Locator, type Page } from "@playwright/test";
import {
  assertNoHorizontalOverflow,
  deriveTestConfig,
  PHONE_390,
  refreshDevData,
  startTestServer,
  stopServer,
  type ServerHandle,
} from "./support";
import { dropDeliberateNlt503, expectChapter, finish, openStudy } from "./study-support";

test.describe.configure({ timeout: 180_000 });

const FAKE_KEY = "e2e-test-key-not-real";
/** One silent MPEG-2 Layer III frame: 24 kHz mono 32 kbps, 576 samples = 24 ms. */
const FRAME = Buffer.concat([Buffer.from([0xff, 0xf3, 0x44, 0xc0]), Buffer.alloc(92)]);
const FRAMES_PER_VERSE = 30;

let fake: http.Server | undefined;
let serverHandle: ServerHandle | undefined;
let baseURL = "";

test.beforeAll(async ({}, testInfo) => {
  fake = http.createServer((req, res) => {
    req.resume();
    req.on("end", () => {
      if (req.method !== "POST" || req.url !== "/tts") {
        res.writeHead(404);
        res.end();
        return;
      }
      res.writeHead(200, { "content-type": "audio/mpeg" });
      res.end(Buffer.concat(Array(FRAMES_PER_VERSE).fill(FRAME)));
    });
  });
  await new Promise<void>((resolve) => fake?.listen(0, "127.0.0.1", () => resolve()));
  const port = (fake.address() as AddressInfo).port;
  const cfg = deriveTestConfig(testInfo);
  baseURL = cfg.baseURL;
  await refreshDevData(cfg.dbUrl);
  const saved = {
    url: process.env.PRESENTER_STUDY_TTS_URL,
    key: process.env.PRESENTER_LISTEN_SONIOX_API_KEY,
    dir: process.env.PRESENTER_STUDY_TTS_DIR,
  };
  process.env.PRESENTER_STUDY_TTS_DIR = mkdtempSync(join(tmpdir(), "study-folder-audio-"));
  process.env.PRESENTER_STUDY_TTS_URL = `http://127.0.0.1:${port}`;
  process.env.PRESENTER_LISTEN_SONIOX_API_KEY = FAKE_KEY;
  try {
    serverHandle = await startTestServer(cfg.port, cfg.dbUrl, cfg.oscPort);
  } finally {
    if (saved.url === undefined) delete process.env.PRESENTER_STUDY_TTS_URL;
    else process.env.PRESENTER_STUDY_TTS_URL = saved.url;
    if (saved.key === undefined) delete process.env.PRESENTER_LISTEN_SONIOX_API_KEY;
    else process.env.PRESENTER_LISTEN_SONIOX_API_KEY = saved.key;
    if (saved.dir === undefined) delete process.env.PRESENTER_STUDY_TTS_DIR;
    else process.env.PRESENTER_STUDY_TTS_DIR = saved.dir;
  }
});

test.afterAll(async () => {
  await stopServer(serverHandle);
  serverHandle = undefined;
  await new Promise<void>((resolve) => (fake ? fake.close(() => resolve()) : resolve()));
});

const role = (page: Page, name: string): Locator => page.locator(`[data-role="${name}"]`);
const passages = (page: Page): Locator => role(page, "folder-passage");

type Folder = { id: number; name: string; count: number };
type Stored = { id: number; book: string; chapter: number; verse: number };

async function api<T>(page: Page, path: string, method = "GET", body?: unknown): Promise<{ status: number; json: T }> {
  return page.evaluate(
    async ({ path, method, body }) => {
      const response = await fetch(path, {
        method,
        headers: body === undefined ? undefined : { "content-type": "application/json" },
        body: body === undefined ? undefined : JSON.stringify(body),
      });
      const text = await response.text();
      return { status: response.status, json: text ? JSON.parse(text) : null };
    },
    { path, method, body },
  );
}

/** No folder and an empty default folder (the server lives through the file). */
async function clean(page: Page): Promise<void> {
  for (const folder of (await api<{ folders: Folder[] }>(page, "/bible/study/bookmark-folders")).json.folders) {
    expect((await api(page, "/bible/study/bookmark-folders/delete", "POST", { id: folder.id })).status).toBe(200);
  }
  const ids = (await api<Stored[]>(page, "/bible/study/bookmarks")).json.map((item) => item.id);
  if (ids.length > 0) {
    expect((await api(page, "/bible/study/bookmarks/delete", "POST", { ids })).status).toBe(200);
  }
}

/** Bookmarks into a new folder, in this order; each new one goes on TOP, so
 * the folder lists them in reverse. Answers the folder id and the labels in
 * the folder's (top-first) order. */
async function folderWith(
  page: Page,
  name: string,
  places: Array<[string, string, number, number]>,
): Promise<{ id: number; labels: string[] }> {
  const made = await api<Folder>(page, "/bible/study/bookmark-folders", "POST", { name });
  expect(made.status).toBe(200);
  const labels: string[] = [];
  for (const [translation, bookCode, chapter, verse] of places) {
    const created = await api<Stored>(page, "/bible/study/bookmarks", "POST", {
      name: `${bookCode} ${chapter}:${verse}`,
      translation,
      bookCode,
      chapter,
      verse,
      folder: made.json.id,
    });
    expect(created.status).toBe(200);
    labels.unshift(`${created.json.book} ${chapter}:${verse}`);
  }
  return { id: made.json.id, labels };
}

type Watched = { sources: string[]; passages: number[]; verses: string[] };

/** What the reading went through, with no polling gap (a verse lasts 0.72 s
 * here): every recording URL the `<audio>` element was given (the 48 ms
 * unlock clip, a data: URL, left out), every passage marked as read (its
 * index), every verse marked as read (`<passage>:<verse>`), in order. */
async function watch(page: Page): Promise<void> {
  await page.evaluate(() => {
    const seen: Watched = { sources: [], passages: [], verses: [] };
    (window as unknown as { __read: Watched }).__read = seen;
    const push = <T>(list: T[], item: T) => {
      if (list[list.length - 1] !== item) list.push(item);
    };
    new MutationObserver((records) => {
      for (const record of records) {
        const el = record.target as HTMLElement;
        if (record.attributeName === "src" && el.getAttribute("data-role") === "study-audio") {
          const src = el.getAttribute("src") ?? "";
          if (src && !src.startsWith("data:")) push(seen.sources, src);
        }
        if (record.attributeName !== "data-reading" || el.getAttribute("data-reading") !== "now") continue;
        const all = [...document.querySelectorAll('[data-role="folder-passage"]')];
        const role = el.getAttribute("data-role");
        if (role === "folder-passage") push(seen.passages, all.indexOf(el));
        if (role === "folder-verse") {
          const passage = all.findIndex((section) => section.contains(el));
          push(seen.verses, `${passage}:${el.getAttribute("data-verse")}`);
        }
      }
    }).observe(document.body, { subtree: true, attributes: true, attributeFilter: ["src", "data-reading"] });
  });
}

async function watched(page: Page): Promise<Watched> {
  return page.evaluate(() => (window as unknown as { __read: Watched }).__read);
}

/** The folder's reading came to its end: no passage marked, the player paused. */
async function readToTheEnd(page: Page): Promise<void> {
  await expect(page.locator('[data-role="folder-passage"][data-reading="now"]')).toHaveCount(0, { timeout: 90_000 });
  await expect(role(page, "study-player-toggle")).toHaveAttribute("data-playing", "false");
}

async function openFolderFromSheet(page: Page, id: number): Promise<void> {
  await role(page, "study-bookmarks").tap();
  await role(page, "bookmarks-folder").tap();
  await page.locator(`[data-role="bookmark-folder"][data-folder="${id}"]`).tap();
  await expect(page).toHaveURL(new RegExp(`s=zalozky${id}(&|$)`));
  await expect(role(page, "bookmarks")).toHaveAttribute("data-state", "ready");
  await role(page, "bookmarks-read").tap();
  await expect(page).toHaveURL(new RegExp(`view=folder&.*folder=${id}(&|$)`));
  await expect(page).not.toHaveURL(/[?&]s=/);
  await expect(role(page, "folder-passages")).toHaveAttribute("data-state", "ready");
}

test("phone 390: Záložky → Čítať a počúvať shows the folder's verses under their places and reads them in order", async ({
  browser,
}) => {
  const opened = await openStudy(browser, baseURL, PHONE_390);
  const { page } = opened;
  await clean(page);
  const { id, labels } = await folderWith(page, "Zdravie", [
    ["slk-seb", "HEB", 11, 6],
    ["slk-seb", "JHN", 3, 16],
    ["slk-seb", "LUK", 1, 3],
  ]);
  await openFolderFromSheet(page, id);
  await expect(role(page, "folder-title")).toHaveText("Zdravie");
  await expect(role(page, "folder-count")).toHaveText("3 miesta");
  // The folder's order (newest on top), each place its heading, one verse each.
  await expect(role(page, "folder-passage-title")).toHaveText(labels);
  await expect(role(page, "folder-passage-translation")).toHaveText(["SEB", "SEB", "SEB"]);
  const shown = [3, 16, 6];
  for (const [index, number] of shown.entries()) {
    const verses = passages(page).nth(index).locator('[data-role="folder-verse"]');
    await expect(verses).toHaveCount(1);
    await expect(verses).toHaveAttribute("data-verse", String(number));
    await expect(verses).not.toHaveText(String(number));
  }
  await assertNoHorizontalOverflow(page);

  // ▶ Počúvať priečinok: each verse its own server-cut file, in the folder's order.
  await watch(page);
  const listen = role(page, "folder-listen");
  await expect(listen).toBeEnabled();
  await expect(role(page, "folder-listen-why")).toHaveCount(0);
  await expect(role(page, "folder-listen-skipped")).toHaveCount(0);
  await listen.tap();
  await expect(passages(page).nth(0)).toHaveAttribute("data-reading", "now");
  await expect(role(page, "study-player")).toBeVisible();
  // The last verse ends the folder: nothing reads on.
  await readToTheEnd(page);
  const read = await watched(page);
  expect(read.passages).toEqual([0, 1, 2]);
  expect(read.verses).toEqual(["0:3", "1:16", "2:6"]);
  expect(read.sources).toHaveLength(3);
  expect(read.sources[0]).toMatch(/\/bible\/study\/audio\/file\/[0-9a-f]{64}\.mp3\?from=3&to=3&place=[0-9a-f]{64}$/);
  expect(read.sources[1]).toMatch(/\.mp3\?from=16&to=16&place=[0-9a-f]{64}$/);
  expect(read.sources[2]).toMatch(/\.mp3\?from=6&to=6&place=[0-9a-f]{64}$/);
  await expect(page).toHaveURL(new RegExp(`view=folder&.*folder=${id}`));
  await role(page, "study-player-close").tap();

  // Back leaves the view for the reader it was opened from.
  await page.goBack();
  await expectChapter(page, "slk-seb:HEB.11");
  await finish(opened);
});

test("phone 390: a tap on a folder verse reads the folder from it; ‹ Záložky opens the sheet and a delete there shows", async ({
  browser,
}) => {
  const opened = await openStudy(browser, baseURL, PHONE_390);
  const { page } = opened;
  await clean(page);
  const { id, labels } = await folderWith(page, "Viera", [
    ["slk-seb", "HEB", 11, 1],
    ["slk-seb", "HEB", 11, 6],
    ["slk-seb", "JHN", 3, 16],
  ]);
  await openFolderFromSheet(page, id);
  await watch(page);
  // Hebrews 11:6, the second place: the folder reads on from there, never John 3:16 above it.
  await passages(page).nth(1).locator('[data-role="folder-verse"]').tap();
  await expect(passages(page).nth(1)).toHaveAttribute("data-reading", "now");
  await readToTheEnd(page);
  const read = await watched(page);
  expect(read.passages).toEqual([1, 2]);
  expect(read.verses).toEqual(["1:6", "2:1"]);
  expect(read.sources).toHaveLength(2);
  expect(read.sources[0]).toMatch(/\.mp3\?from=6&to=6&place=[0-9a-f]{64}$/);
  expect(read.sources[1]).toMatch(/\.mp3\?from=1&to=1&place=[0-9a-f]{64}$/);
  await role(page, "study-player-close").tap();

  // ‹ Záložky: the sheet on this folder over the view, no "Čítať" offered there.
  await role(page, "folder-bookmarks").tap();
  await expect(page).toHaveURL(new RegExp(`view=folder&.*s=zalozky${id}(&|$)`));
  await expect(role(page, "bookmarks")).toHaveAttribute("data-state", "ready");
  await expect(role(page, "bookmarks-read")).toHaveCount(0);
  // Delete the top bookmark there; closing the sheet shows the folder without it.
  await role(page, "bookmarks-edit").tap();
  await page.locator('[data-role="bookmark-delete"]').first().tap();
  await expect(page.locator('[data-role="bookmark-row"]')).toHaveCount(2);
  await page.goBack();
  await expect(page).not.toHaveURL(/[?&]s=/);
  await expect(role(page, "folder-passage-title")).toHaveText(labels.slice(1));
  await expect(role(page, "folder-count")).toHaveText("2 miesta");
  await finish(opened);
});

test("phone 390: an empty folder offers no reading; a folder with an NLT place reads the others and says so", async ({
  browser,
}) => {
  const opened = await openStudy(browser, baseURL, PHONE_390);
  const { page } = opened;
  await clean(page);
  // The default folder, empty: the sheet offers no "Čítať", its view says it is empty.
  await role(page, "study-bookmarks").tap();
  await expect(role(page, "bookmarks")).toHaveAttribute("data-state", "ready");
  await expect(role(page, "bookmarks-empty")).toBeVisible();
  await expect(role(page, "bookmarks-read")).toHaveCount(0);
  await page.goto("/ui/study?view=folder&t=slk-seb");
  await page.waitForSelector('body[data-wasm-ready="true"]', { state: "attached", timeout: 30_000 });
  await expect(role(page, "folder-view")).toHaveAttribute("data-state", "ready");
  await expect(role(page, "folder-title")).toHaveText("Kde som skončil");
  await expect(role(page, "folder-empty")).toBeVisible();
  await expect(role(page, "folder-listen")).toHaveCount(0);

  // The NLT is never read aloud: it is skipped, the SEB place is read.
  const { id } = await folderWith(page, "Zmiešané", [
    ["slk-seb", "HEB", 11, 1],
    ["eng-nlt", "HEB", 11, 6],
  ]);
  await page.goto(`/ui/study?view=folder&t=slk-seb&folder=${id}`);
  await page.waitForSelector('body[data-wasm-ready="true"]', { state: "attached", timeout: 30_000 });
  await expect(role(page, "folder-view")).toHaveAttribute("data-state", "ready");
  await expect(role(page, "folder-passage-translation")).toHaveText(["NLT", "SEB"]);
  await expect(role(page, "folder-listen")).toBeEnabled();
  await expect(role(page, "folder-listen-skipped")).toBeVisible();
  await watch(page);
  await role(page, "folder-listen").tap();
  await expect(passages(page).nth(1)).toHaveAttribute("data-reading", "now");
  await readToTheEnd(page);
  const read = await watched(page);
  expect(read.passages).toEqual([1]);
  expect(read.verses).toEqual(["1:1"]);
  expect(read.sources).toHaveLength(1);
  expect(read.sources[0]).toMatch(/\.mp3\?from=1&to=1&place=[0-9a-f]{64}$/);
  // The NLT's text is asked from its API (a dead loopback here): a 503.
  dropDeliberateNlt503(opened);
  await finish(opened);
});
