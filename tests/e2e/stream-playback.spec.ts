/**
 * #843 — the stream PLAYBACK element: a Google Drive folder of photos and
 * videos played in a loop inside the element's frame.
 *
 * The test server's Drive hosts (`PRESENTER_DRIVE_URL` +
 * `PRESENTER_DRIVE_DOWNLOAD_URL`) point at a tiny mock started in this spec:
 * it serves the keyless folder listing (`/embeddedfolderview`, Drive's
 * `flip-entry` markup) and the download endpoint (`/download`, HEAD + GET) with
 * the committed fixtures `tests/e2e/fixtures/playback/` (two 64×64 PNGs and a
 * 1 s 64×64 H.264 MP4). Nothing reaches Google.
 *
 * - Editor (default chromium project): add a playback element, an invalid link
 *   shows an inline hint, the folder link + seconds / sound / fit / transition
 *   save, the status line reaches "2 fotky / 1 video, synchronizované HH:MM",
 *   and Obnoviť lists the folder again.
 * - Output (`@video-codec` → real Chrome with H.264 and a strict autoplay
 *   policy): the loop plays photo → photo → video (to its `ended`) → the first
 *   photo again.
 * - #868, hidden page (default chromium project, a photos-only folder): while
 *   `document.visibilityState` is "hidden" no new layer mounts; once visible
 *   the next item mounts at once. OBS hides a browser source that no view
 *   shows (`WasHidden`), and Playwright disables renderer backgrounding, so
 *   the test overrides `visibilityState` and dispatches `visibilitychange`.
 * - #868, video release (`@video-codec`): a video layer that left the DOM has
 *   no `src` and `networkState` NETWORK_EMPTY (its media player is gone).
 *
 * - #1185, music (default chromium project; two short tones as mp3): the songs go
 *   round under the photographs, the same player goes on through changes of the
 *   photograph and of the output's configuration, rests while the page is hidden,
 *   and the editor's preview has none.
 *
 * - #1188, copies (default chromium project: Playwright's own Chromium has
 *   neither H.264 nor AAC, like vswitcher's and streamer's): the film and the
 *   `m4a` play from the server's `webm` copies, to their end and round again.
 *   The same page in Chrome (`@video-codec`) goes on with the originals.
 *
 * - #1206, one fetch: a film that comes round again plays from the page's memory
 *   and asks the server for nothing; the editor's preview keeps none.
 *
 * Every test asserts a clean browser console last.
 */

import { readFileSync } from "fs";
import http from "http";
import path from "path";
import type { AddressInfo } from "net";
import { test, expect, type APIRequestContext, type Page } from "@playwright/test";
import {
  attachConsoleErrorCollector,
  attachEditorConsoleCollector,
  deriveTestConfig,
  refreshDevData,
  REPO_ROOT,
  startTestServer,
  stopServer,
  type ServerHandle,
} from "./support";
import {
  addScene,
  openScene,
  pressAddElement,
} from "./stream-editor-support";

test.describe.configure({ timeout: 180_000 });

const FIXTURES = path.join(REPO_ROOT, "tests", "e2e", "fixtures", "playback");
const FOLDER_ID = "1E2EPlaybackFolderAAAAAAAAAAAAAA";
const RED = "1E2ERedPhotoAAAAAAAAAAAAAAAAAAA1";
const BLUE = "1E2EBluePhotoAAAAAAAAAAAAAAAAAA2";
const CLIP = "1E2EClipVideoAAAAAAAAAAAAAAAAAA3";
const SUBFOLDER = "1E2ESubfolderAAAAAAAAAAAAAAAAAA4";
const PDF = "1E2EProgramPdfAAAAAAAAAAAAAAAAA5";
const FOLDER_LINK = `https://drive.google.com/drive/folders/${FOLDER_ID}?usp=sharing`;
/** #868: a second folder holding only the two photos (no H.264 needed). */
const PHOTO_FOLDER_ID = "1E2EPhotoFolderAAAAAAAAAAAAAAAA6";
const PHOTO_LINK = `https://drive.google.com/drive/folders/${PHOTO_FOLDER_ID}?usp=sharing`;
/** #1185: a third folder with two songs, 3 s and 2 s. */
const MUSIC_FOLDER_ID = "1E2EMusicFolderAAAAAAAAAAAAAAAA7";
const MUSIC_LINK = `https://drive.google.com/drive/folders/${MUSIC_FOLDER_ID}?usp=sharing`;
const LOW = "1E2ELowSongAAAAAAAAAAAAAAAAAAAAA8";
const HIGH = "1E2EHighSongAAAAAAAAAAAAAAAAAAAA9";
/** #1188: a fourth folder, one film with sound (H.264, AAC) and one `m4a`. */
const FILM_FOLDER_ID = "1E2EFilmFolderAAAAAAAAAAAAAAAAA10";
const FILM_LINK = `https://drive.google.com/drive/folders/${FILM_FOLDER_ID}?usp=sharing`;
const FILM = "1E2EFilmAAAAAAAAAAAAAAAAAAAAAAAA11";
const SONG = "1E2ESongAAAAAAAAAAAAAAAAAAAAAAAA12";
const LAST_MODIFIED = "Mon, 12 Oct 2026 08:00:00 GMT";

type MockFile = { mime: string; name: string; bytes: Buffer };
const FILES: Record<string, MockFile> = {
  [RED]: { mime: "image/png", name: "red.png", bytes: readFileSync(path.join(FIXTURES, "red.png")) },
  [BLUE]: { mime: "image/png", name: "blue.png", bytes: readFileSync(path.join(FIXTURES, "blue.png")) },
  [LOW]: { mime: "audio/mpeg", name: "low.mp3", bytes: readFileSync(path.join(FIXTURES, "low.mp3")) },
  [HIGH]: { mime: "audio/mpeg", name: "high.mp3", bytes: readFileSync(path.join(FIXTURES, "high.mp3")) },
  [FILM]: { mime: "video/mp4", name: "film.mp4", bytes: readFileSync(path.join(FIXTURES, "film.mp4")) },
  [SONG]: { mime: "audio/x-m4a", name: "song.m4a", bytes: readFileSync(path.join(FIXTURES, "song.m4a")) },
  [CLIP]: { mime: "video/mp4", name: "clip.mp4", bytes: readFileSync(path.join(FIXTURES, "clip.mp4")) },
};

let server: ServerHandle | undefined;
let mockDrive: http.Server | undefined;
let baseURL = "";
/** Folder listings the mock answered (Obnoviť must add one). */
let listingRequests = 0;
/** The blue photo was removed from the mock folder (the Obnoviť step). */
let blueRemoved = false;
/** Another film lies in the folder of the film. */
let filmReplaced = false;

/** One entry of the listing, in Drive's `flip-entry` markup. */
function fileEntry(id: string, mime: string, name: string): string {
  return (
    `<div class="flip-entry" id="entry-${id}" tabindex="0" role="link"><div class="flip-entry-info">` +
    `<a href="https://drive.google.com/file/d/${id}/view?usp=drive_web" target="_blank">` +
    `<div class="flip-entry-list-icon"><img src="https://drive-thirdparty.googleusercontent.com/16/type/${mime}" alt=""/></div>` +
    `<div class="flip-entry-title">${name}</div></a></div>` +
    `<div class="flip-entry-last-modified"><div>Oct 12</div></div></div>`
  );
}

/** A listing page around `entries`. */
function listingHtml(entries: string): string {
  return (
    '<!DOCTYPE html><html><head><title>Playback E2E</title></head><body class="flip-embedded">' +
    '<div id="flip-contents" class="flip-contents flip-list-view"><div class="flip-entries">' +
    entries +
    "</div></div></body></html>"
  );
}

/** red, a subfolder (skipped), blue, a PDF (skipped), the clip. */
function listingPage(): string {
  const folder =
    `<div class="flip-entry" id="entry-${SUBFOLDER}" tabindex="0" role="link"><div class="flip-entry-info">` +
    `<a href="https://drive.google.com/drive/folders/${SUBFOLDER}" target="_blank">` +
    `<div class="flip-entry-list-icon"><div aria-label="Folder" class="icon-color-1"></div></div>` +
    `<div class="flip-entry-title">Archív</div></a></div></div>`;
  return listingHtml(
    fileEntry(RED, "image/png", "red.png") +
      folder +
      (blueRemoved ? "" : fileEntry(BLUE, "image/png", "blue.png")) +
      fileEntry(PDF, "application/pdf", "program.pdf") +
      fileEntry(CLIP, "video/mp4", "clip.mp4"),
  );
}

/** #868: the photos-only folder — red, blue. */
function photoListingPage(): string {
  return listingHtml(fileEntry(RED, "image/png", "red.png") + fileEntry(BLUE, "image/png", "blue.png"));
}

/** #1185: the folder of songs. */
function musicListingPage(): string {
  return listingHtml(fileEntry(LOW, "audio/mpeg", "low.mp3") + fileEntry(HIGH, "audio/mpeg", "high.mp3"));
}

/** #1188: the folder of the film and its song. */
function filmListingPage(): string {
  const film = filmReplaced ? CLIP : FILM;
  return listingHtml(fileEntry(film, "video/mp4", "film.mp4") + fileEntry(SONG, "audio/x-m4a", "song.m4a"));
}

function startMockDrive(): Promise<http.Server> {
  const mock = http.createServer((req, res) => {
    const url = new URL(req.url ?? "/", "http://127.0.0.1");
    const id = url.searchParams.get("id") ?? "";
    if (req.method === "GET" && url.pathname === "/embeddedfolderview" && id === FOLDER_ID) {
      listingRequests += 1;
      res.writeHead(200, { "content-type": "text/html; charset=utf-8" });
      res.end(listingPage());
      return;
    }
    if (req.method === "GET" && url.pathname === "/embeddedfolderview" && id === PHOTO_FOLDER_ID) {
      res.writeHead(200, { "content-type": "text/html; charset=utf-8" });
      res.end(photoListingPage());
      return;
    }
    if (req.method === "GET" && url.pathname === "/embeddedfolderview" && id === MUSIC_FOLDER_ID) {
      res.writeHead(200, { "content-type": "text/html; charset=utf-8" });
      res.end(musicListingPage());
      return;
    }
    if (req.method === "GET" && url.pathname === "/embeddedfolderview" && id === FILM_FOLDER_ID) {
      res.writeHead(200, { "content-type": "text/html; charset=utf-8" });
      res.end(filmListingPage());
      return;
    }
    const file = FILES[id];
    if (url.pathname === "/download" && file && (req.method === "GET" || req.method === "HEAD")) {
      res.writeHead(200, {
        "content-type": file.mime,
        "content-length": String(file.bytes.length),
        "last-modified": LAST_MODIFIED,
        "accept-ranges": "bytes",
      });
      res.end(req.method === "GET" ? file.bytes : undefined);
      return;
    }
    res.writeHead(404, { "content-type": "text/html" });
    res.end("<html>not found</html>");
  });
  return new Promise((resolve) => mock.listen(0, "127.0.0.1", () => resolve(mock)));
}

test.beforeAll(async ({}, testInfo) => {
  blueRemoved = false;
  listingRequests = 0;
  mockDrive = await startMockDrive();
  const mockUrl = `http://127.0.0.1:${(mockDrive.address() as AddressInfo).port}`;
  const cfg = deriveTestConfig(testInfo);
  baseURL = cfg.baseURL;
  await refreshDevData(cfg.dbUrl);
  const previous = {
    list: process.env.PRESENTER_DRIVE_URL,
    download: process.env.PRESENTER_DRIVE_DOWNLOAD_URL,
  };
  process.env.PRESENTER_DRIVE_URL = mockUrl;
  process.env.PRESENTER_DRIVE_DOWNLOAD_URL = mockUrl;
  try {
    server = await startTestServer(cfg.port, cfg.dbUrl, cfg.oscPort);
  } finally {
    if (previous.list === undefined) delete process.env.PRESENTER_DRIVE_URL;
    else process.env.PRESENTER_DRIVE_URL = previous.list;
    if (previous.download === undefined) delete process.env.PRESENTER_DRIVE_DOWNLOAD_URL;
    else process.env.PRESENTER_DRIVE_DOWNLOAD_URL = previous.download;
  }
});

test.afterAll(async () => {
  await stopServer(server);
  server = undefined;
  const mock = mockDrive;
  if (mock) {
    await new Promise<void>((resolve) => mock.close(() => resolve()));
  }
  mockDrive = undefined;
});

// ── Shared REST helpers ────────────────────────────────────────────────────────

type Copy = { state: "making" | "ready" | "failed"; url?: string; reason?: string };
type Playlist = {
  folderId: string;
  items: { fileId: string; kind: string; name: string; url: string; copy?: Copy }[];
  songs: { fileId: string; name: string; url: string; copy?: Copy }[];
  syncedAt: string | null;
  error: string | null;
  syncing: boolean;
};

async function playlist(request: APIRequestContext, link = FOLDER_LINK): Promise<Playlist> {
  const resp = await request.get(`${baseURL}/stream/api/playback?url=${encodeURIComponent(link)}`);
  expect(resp.ok(), `playlist -> ${resp.status()}`).toBeTruthy();
  return (await resp.json()) as Playlist;
}

type ElementDef = { id: number; props: Record<string, any> & { kind: string } };
type OutputDef = { scenes: { id: number; elements: ElementDef[] }[] };

async function getDef(request: APIRequestContext, slug: string): Promise<OutputDef> {
  const res = await request.get(`${baseURL}/stream/api/outputs/${slug}/def`);
  expect(res.ok()).toBeTruthy();
  return (await res.json()) as OutputDef;
}

// ── Editor ────────────────────────────────────────────────────────────────────

const sel = {
  editor: '[data-role="stream-editor"]',
  scene: '[data-role="stream-scene"]',
  save: '[data-role="stream-prop-save"]',
  propForm: '[data-role="stream-prop-form"]',
  link: '[data-role="stream-playback-link"]',
  linkError: '[data-role="stream-playback-link-error"]',
  status: '[data-role="stream-playback-status"]',
  refresh: '[data-role="stream-playback-refresh"]',
};

async function openEditor(page: Page) {
  await page.goto(`${baseURL}/ui/stream`);
  await page.waitForSelector('body[data-wasm-ready="true"]', { timeout: 30_000 });
  await page.waitForSelector(sel.editor, { timeout: 30_000 });
}

/** Add a playback element through the panel; returns its id once the page
 *  selected it and seeded its draft. */
async function addPlayback(page: Page, sceneId: string): Promise<string> {
  await openScene(page, sceneId);
  await pressAddElement(page, "playback");
  let newId = "";
  await expect
    .poll(async () => {
      const scene = (await getDef(page.request, "stream")).scenes.find(
        (s) => String(s.id) === sceneId,
      );
      newId = scene?.elements[0] ? String(scene.elements[0].id) : "";
      return newId;
    })
    .not.toBe("");
  await expect(
    page.locator(`[data-role="stream-overlay-element"][data-element-id="${newId}"]`),
  ).toHaveAttribute("data-selected", "true", { timeout: 15_000 });
  await page.waitForSelector(sel.propForm, { timeout: 10_000 });
  return newId;
}

test("#843 editor: a playback element takes a Drive folder link and shows its sync status", async ({
  page,
}) => {
  const errors: string[] = [];
  attachEditorConsoleCollector(page, errors);
  await openEditor(page);
  const sceneId = await addScene(page, "SC_843_Playback", "base");
  const elementId = await addPlayback(page, sceneId);

  // The row is labelled. A new element begins with uploading (#1202); the folder
  // is the other choice, and it has no link yet: no status line.
  await expect(
    page.locator(`[data-role="stream-element"][data-element-id="${elementId}"]`),
  ).toHaveAttribute("data-kind", "playback");
  await expect(page.locator(sel.link)).toHaveCount(0);
  await page.locator('[data-role="stream-playback-drive"]').click();
  await expect(page.locator(sel.link)).toHaveValue("");
  await expect(page.locator(sel.status)).toHaveCount(0);

  // A link that is not a Drive folder is explained inline — nothing is sent.
  await page.locator(sel.link).fill("https://example.com/photos");
  await expect(page.locator(sel.linkError)).toContainText("Google Drive");
  await expect(page.locator(sel.status)).toHaveCount(0);
  await page
    .locator(sel.link)
    .fill(`https://drive.google.com/file/d/${RED}/view?usp=sharing`);
  await expect(page.locator(sel.linkError)).toContainText("jeden súbor");

  // The folder link: the hint goes away, the status line appears.
  await page.locator(sel.link).fill(FOLDER_LINK);
  await expect(page.locator(sel.linkError)).toHaveCount(0);
  await expect(page.locator(sel.status)).toBeVisible();

  await page.locator('[data-role="stream-playback-seconds"]').fill("7");
  await page.locator('[data-role="stream-playback-muted"]').uncheck();
  await page.locator('[data-role="stream-playback-fit"]').selectOption("cover");
  await page.locator('[data-role="stream-transition-cut"]').click();
  await page.locator(sel.save).click();
  await expect(page.locator(sel.save)).toHaveAttribute("data-dirty", "false", {
    timeout: 15_000,
  });

  // Saved as typed.
  const def = await getDef(page.request, "stream");
  const saved = def.scenes
    .find((s) => String(s.id) === sceneId)
    ?.elements.find((e) => String(e.id) === elementId);
  expect(saved?.props).toMatchObject({
    kind: "playback",
    source_url: FOLDER_LINK,
    image_seconds: 7,
    muted: false,
    fit: "cover",
    content_transition: { mode: "cut" },
  });

  // The save triggers a sync of the new folder; the status line follows it.
  const status = page.locator(sel.status);
  await expect(status).toHaveAttribute("data-state", "synced", { timeout: 60_000 });
  await expect(status).toContainText(/2 fotky \/ 1 video, synchronizované \d\d:\d\d/);
  const server = await playlist(page.request);
  expect(server.items.map((i) => i.name)).toEqual(["red.png", "blue.png", "clip.mp4"]);

  // The blue photo leaves the folder on Drive. Nothing re-lists it by itself
  // within this test (the periodic sync is 5 min away), so only Obnoviť can
  // make the status line show the new folder content.
  blueRemoved = true;
  const before = listingRequests;
  await page.locator(sel.refresh).click();
  await expect.poll(() => listingRequests, { timeout: 30_000 }).toBeGreaterThan(before);
  await expect(status).toContainText(/1 fotka \/ 1 video, synchronizované \d\d:\d\d/, {
    timeout: 30_000,
  });
  await expect(status).toHaveAttribute("data-state", "synced");
  expect((await playlist(page.request)).items.map((i) => i.name)).toEqual([
    "red.png",
    "clip.mp4",
  ]);

  expect(errors).toEqual([]);
});

test("#1185 editor: the folder of music has its own link, state and volume", async ({ page }) => {
  const errors: string[] = [];
  attachEditorConsoleCollector(page, errors);
  await openEditor(page);
  const sceneId = await addScene(page, "SC_1185_Music", "base");
  const elementId = await addPlayback(page, sceneId);
  const link = page.locator('[data-role="stream-music-link"]');
  const status = page.locator('[data-role="stream-music-status"]');
  const volume = page.locator('[data-role="stream-music-volume"]');

  // No music yet: nothing to be loud or copied.
  await page.locator('[data-role="stream-music-drive"]').click();
  await expect(link).toHaveValue("");
  await expect(status).toHaveCount(0);
  await expect(volume).toHaveCount(0);

  await link.fill("https://example.com/music");
  await expect(page.locator('[data-role="stream-music-link-error"]')).toContainText("Google Drive");
  await expect(page.locator(sel.linkError)).toHaveCount(0);

  await link.fill(MUSIC_LINK);
  await expect(page.locator('[data-role="stream-music-link-error"]')).toHaveCount(0);
  await expect(volume).toHaveValue("10");
  await volume.fill("8");
  await page.locator(sel.save).click();
  await expect(page.locator(sel.save)).toHaveAttribute("data-dirty", "false", { timeout: 15_000 });
  const def = await getDef(page.request, "stream");
  const saved = def.scenes
    .find((s) => String(s.id) === sceneId)
    ?.elements.find((e) => String(e.id) === elementId);
  expect(saved?.props.music.source_url).toBe(MUSIC_LINK);
  expect(saved?.props.music.volume).toBeCloseTo(0.08, 5);

  // The save has the folder copied; it counts the songs, not photographs.
  await expect(status).toHaveAttribute("data-state", "synced", { timeout: 60_000 });
  await expect(status).toContainText(/^2 skladby, synchronizované \d\d:\d\d/);
  await expect(page.locator(sel.status)).toHaveCount(0);

  // The preview beside the form is seen, not heard.
  const preview = page.frameLocator('[data-role="stream-preview-frame"]');
  await expect(preview.locator('[data-role="stream-element-playback"]')).toHaveCount(1);
  await expect(preview.locator('[data-role="stream-music"]')).toHaveCount(0);

  expect(errors).toEqual([]);
});

// ── Output loop (real Chrome: H.264 + strict autoplay policy) ───────────────────

const LOOP_SLUG = "t843-loop";

/** The output a loop test seeds: its slug, the folder link, how many items
 *  the mirror must hold before the page opens and the photo time (default 1 s). */
type LoopSeed = {
  slug: string;
  link: string;
  items: number;
  imageSeconds?: number;
  music?: { source_url: string; volume: number };
};

/** Seed an own output whose base scene holds one playback element: photos 1 s
 *  (or `imageSeconds`), hard cuts, muted. Returns once the mirror holds all the
 *  folder's items. */
async function seedLoopOutput(
  request: APIRequestContext,
  seed: LoopSeed = { slug: LOOP_SLUG, link: FOLDER_LINK, items: 3 },
): Promise<void> {
  const { slug, link, items, imageSeconds = 1, music } = seed;
  const created = await request.post(`${baseURL}/stream/api/outputs`, {
    data: { slug, name: `Playback loop ${slug}` },
  });
  expect(created.ok(), `create output -> ${created.status()}`).toBeTruthy();
  const scene = await request.post(`${baseURL}/stream/api/outputs/${slug}/scenes`, {
    data: { name: "Loop", kind: "base" },
  });
  expect(scene.ok(), `create scene -> ${scene.status()}`).toBeTruthy();
  const sceneId = (await scene.json()).id as number;
  const element = await request.post(`${baseURL}/stream/api/scenes/${sceneId}/elements`, {
    data: {
      kind: "playback",
      source_url: link,
      fit: "contain",
      frame: { xPct: 10, yPct: 10, wPct: 40, hPct: 40 },
      opacity: 1,
      image_seconds: imageSeconds,
      muted: true,
      content_transition: { mode: "cut" },
      ...(music ? { music } : {}),
    },
  });
  expect(element.ok(), `create element -> ${element.status()}`).toBeTruthy();
  const active = await request.put(`${baseURL}/stream/api/outputs/${slug}/active-scene`, {
    data: { sceneId },
  });
  expect(active.ok(), `activate -> ${active.status()}`).toBeTruthy();
  const refresh = await request.post(`${baseURL}/stream/api/playback/refresh`, {
    data: { url: link },
  });
  expect(refresh.status()).toBe(202);
  await expect
    .poll(async () => (await playlist(request, link)).items.length, { timeout: 60_000 })
    .toBe(items);
}

/** Record, from the first byte of the page: every playback layer mounted (by
 *  file id, in order), whence each film came and every media `ended` / `error`. */
async function installLoopRecorder(page: Page): Promise<void> {
  await page.addInitScript(() => {
    const rec: LoopRecord = { shown: [], films: [], ended: [], errors: [] };
    (window as unknown as { __playback: typeof rec }).__playback = rec;
    const LAYER = '[data-role="stream-playback-layer"]';
    new MutationObserver((records) => {
      for (const record of records) {
        record.addedNodes.forEach((node) => {
          if (!(node instanceof Element)) return;
          const layers = node.matches(LAYER) ? [node] : Array.from(node.querySelectorAll(LAYER));
          for (const layer of layers) rec.shown.push((layer as HTMLElement).dataset.fileId ?? "");
          for (const film of Array.from(node.querySelectorAll("video"))) {
            rec.films.push(new URL(film.src).protocol === "blob:" ? "memory" : "server");
          }
        });
      }
    }).observe(document, { childList: true, subtree: true });
    const media = (event: Event) => {
      const target = event.target as HTMLElement | null;
      return target?.dataset?.role === "stream-playback-media" ? target.dataset.fileId ?? "" : null;
    };
    document.addEventListener("ended", (event) => {
      const id = media(event);
      if (id !== null) rec.ended.push(id);
    }, true);
    document.addEventListener("error", (event) => {
      const id = media(event);
      if (id !== null) rec.errors.push(id);
    }, true);
  });
}

type LoopRecord = {
  shown: string[];
  films: ("server" | "memory")[];
  ended: string[];
  errors: string[];
};

async function loopRecord(page: Page): Promise<LoopRecord> {
  return page.evaluate(
    () => (window as unknown as { __playback: LoopRecord }).__playback,
  );
}

/** `true` when `shown` holds red → blue → clip → red back to back. */
function loopedOnce(shown: string[]): boolean {
  for (let i = 0; i + 3 < shown.length; i += 1) {
    if (shown[i] === RED && shown[i + 1] === BLUE && shown[i + 2] === CLIP && shown[i + 3] === RED) {
      return true;
    }
  }
  return false;
}

test("#843 output: the loop plays photo, photo, video to its end, then the first photo again @video-codec", async ({
  page,
}) => {
  const errors: string[] = [];
  attachConsoleErrorCollector(page, errors);
  await seedLoopOutput(page.request);
  await installLoopRecorder(page);

  await page.goto(`${baseURL}/stream/${LOOP_SLUG}`);
  await page.waitForSelector('body[data-wasm-ready="true"]', { timeout: 30_000 });
  const element = page.locator('[data-role="stream-element-playback"]');
  await expect(element).toHaveAttribute("data-item-count", "3", { timeout: 30_000 });

  // A photo really rendered (served from the mirror, decoded at 64 px).
  await expect
    .poll(
      () =>
        page.evaluate(() => {
          const img = document.querySelector<HTMLImageElement>(
            'img[data-role="stream-playback-media"]',
          );
          return img?.complete ? img.naturalWidth : 0;
        }),
      { timeout: 15_000 },
    )
    .toBe(64);

  // One full loop, the clip played to its `ended`.
  await expect
    .poll(async () => loopedOnce((await loopRecord(page)).shown), { timeout: 60_000 })
    .toBe(true);
  const record = await loopRecord(page);
  expect(record.ended).toContain(CLIP);
  expect(record.errors).toEqual([]);
  // Hard cuts: never more than one layer on screen.
  await expect(page.locator('[data-role="stream-playback-layer"]')).toHaveCount(1);

  expect(errors).toEqual([]);
});

// ── #868: no media churn while hidden; a removed video lets go of its media ──

/** Make the page report itself hidden (`true`) or visible (`false`) and fire
 *  `visibilitychange`, as obs-browser's `WasHidden` does for a source no view
 *  shows. The overrides are own properties on `document`, so the WASM
 *  `visibilityState` getter reads them; deleting them restores the real
 *  (visible) state. The real event bubbles from the document to the window,
 *  where the element listens. Returns the layers mounted so far. */
async function setPageHidden(page: Page, hidden: boolean): Promise<number> {
  return page.evaluate((hide) => {
    const doc = document as unknown as Record<string, unknown>;
    if (hide) {
      Object.defineProperty(document, "visibilityState", { value: "hidden", configurable: true });
      Object.defineProperty(document, "hidden", { value: true, configurable: true });
    } else {
      delete doc.visibilityState;
      delete doc.hidden;
    }
    (window as unknown as { __visibilityAt: number }).__visibilityAt = performance.now();
    document.dispatchEvent(new Event("visibilitychange", { bubbles: true }));
    return (window as unknown as { __playback: { shown: string[] } }).__playback.shown.length;
  }, hidden);
}

test("#868 output: the loop holds while the page is hidden; once visible the photo gets a fresh full time", async ({
  page,
}) => {
  const errors: string[] = [];
  attachConsoleErrorCollector(page, errors);
  await seedLoopOutput(page.request, {
    slug: "t868-hidden",
    link: PHOTO_LINK,
    items: 2,
    imageSeconds: 2,
  });
  await installLoopRecorder(page);

  await page.goto(`${baseURL}/stream/t868-hidden`);
  await page.waitForSelector('body[data-wasm-ready="true"]', { timeout: 30_000 });
  await expect(page.locator('[data-role="stream-element-playback"]')).toHaveAttribute(
    "data-item-count",
    "2",
    { timeout: 30_000 },
  );
  // The loop runs (photos at 2 s): at least red → blue.
  await expect
    .poll(async () => (await loopRecord(page)).shown.length, { timeout: 15_000 })
    .toBeGreaterThanOrEqual(2);

  // Hidden: the photo on screen runs out within 2 s, but no new layer mounts.
  // A fixed wait is the only way to show that nothing happens; 3.5 s covers
  // the rest of that photo plus most of the next one of a loop that kept going.
  const atHide = await setPageHidden(page, true);
  await page.waitForTimeout(3_500);
  expect((await loopRecord(page)).shown.length, "no layer mounts while hidden").toBe(atHide);
  await expect(page.locator('[data-role="stream-playback-layer"]')).toHaveCount(1);

  // Visible again (a view, OBS preview or program, starts showing the output):
  // the photo that ran out while hidden is NOT changed at that moment. It
  // stays a fresh full 2 s, then the loop moves on. Both times are taken in
  // the page (the visibility dispatch and the next layer mount), so runner lag
  // cannot shorten or stretch the measured gap.
  await page.evaluate(() => {
    const w = window as unknown as { __nextMountAt?: number };
    new MutationObserver((records, observer) => {
      for (const record of records) {
        for (const node of Array.from(record.addedNodes)) {
          if (node instanceof Element && node.matches('[data-role="stream-playback-layer"]')) {
            w.__nextMountAt = performance.now();
            observer.disconnect();
            return;
          }
        }
      }
    }).observe(document, { childList: true, subtree: true });
  });
  const atShow = await setPageHidden(page, false);
  expect(atShow).toBe(atHide);
  await expect
    .poll(async () => (await loopRecord(page)).shown.length, { timeout: 6_000 })
    .toBeGreaterThan(atHide);
  const gapMs = await page.evaluate(() => {
    const w = window as unknown as { __visibilityAt: number; __nextMountAt?: number };
    return (w.__nextMountAt ?? Number.NaN) - w.__visibilityAt;
  });
  expect(gapMs, "the parked photo stays a fresh full 2 s after visible").toBeGreaterThanOrEqual(1_800);
  expect((await loopRecord(page)).errors).toEqual([]);

  expect(errors).toEqual([]);
});

test("#868 output: a video layer that left the page has no source and no media resource @video-codec", async ({
  page,
}) => {
  const errors: string[] = [];
  attachConsoleErrorCollector(page, errors);
  await seedLoopOutput(page.request, { slug: "t868-video", link: FOLDER_LINK, items: 3 });
  await installLoopRecorder(page);
  // Keep every <video> that leaves the DOM (alone or inside its layer).
  await page.addInitScript(() => {
    const removed: HTMLVideoElement[] = [];
    (window as unknown as { __removedVideos: HTMLVideoElement[] }).__removedVideos = removed;
    new MutationObserver((records) => {
      for (const record of records) {
        record.removedNodes.forEach((node) => {
          if (node instanceof HTMLVideoElement) removed.push(node);
          else if (node instanceof Element) removed.push(...Array.from(node.querySelectorAll("video")));
        });
      }
    }).observe(document, { childList: true, subtree: true });
  });

  await page.goto(`${baseURL}/stream/t868-video`);
  await page.waitForSelector('body[data-wasm-ready="true"]', { timeout: 30_000 });
  await expect(page.locator('[data-role="stream-element-playback"]')).toHaveAttribute(
    "data-item-count",
    "3",
    { timeout: 30_000 },
  );

  // The clip played to its end and the next photo replaced it (hard cut).
  await expect
    .poll(async () => loopedOnce((await loopRecord(page)).shown), { timeout: 60_000 })
    .toBe(true);
  const record = await loopRecord(page);
  expect(record.ended).toContain(CLIP);
  expect(record.errors).toEqual([]);

  // The removed clip let go of its media: no `src`, NETWORK_EMPTY (0).
  await expect
    .poll(
      () =>
        page.evaluate(() =>
          (window as unknown as { __removedVideos: HTMLVideoElement[] }).__removedVideos.map(
            (video) => ({
              fileId: video.dataset.fileId ?? "",
              src: video.getAttribute("src"),
              networkState: video.networkState,
            }),
          ),
        ),
      { timeout: 10_000 },
    )
    .toContainEqual({ fileId: CLIP, src: null, networkState: 0 });

  expect(errors).toEqual([]);
});

// ── #1206: a film is fetched once ────────────────────────────────────────────

/** The requests for the film `id`, as they leave the page. */
function requestsFor(page: Page, id: string): string[] {
  const asked: string[] = [];
  page.on("request", (request) => {
    const { protocol, pathname } = new URL(request.url());
    if (protocol === "http:" && pathname.includes(id)) asked.push(pathname);
  });
  return asked;
}

test("#1206 output: a film that comes round again is played from memory @video-codec", async ({ page }) => {
  const errors: string[] = [];
  attachConsoleErrorCollector(page, errors);
  await seedLoopOutput(page.request, { slug: "t1206-list", link: FOLDER_LINK, items: 3 });
  await installLoopRecorder(page);
  const asked = requestsFor(page, CLIP);

  await page.goto(`${baseURL}/stream/t1206-list`);
  const films = async () => (await loopRecord(page)).films;
  await expect.poll(async () => (await films()).length, { timeout: 60_000 }).toBe(2);
  const before = asked.length;
  await expect.poll(async () => (await films()).length, { timeout: 60_000 }).toBe(4);
  expect(asked.length, "a film in memory asks the server for nothing").toBe(before);
  // Only the first time it may be too early.
  expect((await films()).slice(1)).toEqual(["memory", "memory", "memory"]);
  const { ended, errors: failed } = await loopRecord(page);
  expect(ended.filter((id) => id === CLIP).length).toBeGreaterThanOrEqual(3);
  expect(failed).toEqual([]);

  // The editor may be a phone on its own data: its preview fetches no film whole.
  await page.goto(`${baseURL}/stream/t1206-list?preview=1`);
  await expect.poll(async () => (await films()).length, { timeout: 60_000 }).toBe(2);
  expect(await films()).toEqual(["server", "server"]);
  expect(errors).toEqual([]);
});

test("#1206 output: the only film of a folder gives way to the one that replaced it @video-codec", async ({
  page,
}) => {
  const errors: string[] = [];
  attachConsoleErrorCollector(page, errors);
  await seedLoopOutput(page.request, { slug: "t1206-only", link: FILM_LINK, items: 1 });
  const putIntoFolder = async (film: string) => {
    filmReplaced = film === CLIP;
    const refresh = await page.request.post(`${baseURL}/stream/api/playback/refresh`, {
      data: { url: FILM_LINK },
    });
    expect(refresh.status()).toBe(202);
    const inFolder = async () => (await playlist(page.request, FILM_LINK)).items.map((item) => item.fileId);
    await expect.poll(inFolder, { timeout: 60_000 }).toEqual([film]);
  };
  await installLoopRecorder(page);
  // The page reads its list once in a minute.
  await page.clock.install();
  try {
    await page.goto(`${baseURL}/stream/t1206-only`);
    const films = async () => (await loopRecord(page)).films;
    await expect.poll(films, { timeout: 60_000 }).toEqual(["server", "memory"]);

    await putIntoFolder(CLIP);
    await page.clock.fastForward(61_000);
    const shown = async () => (await loopRecord(page)).shown;
    await expect.poll(shown, { timeout: 20_000 }).toContain(CLIP);
    expect((await shown()).slice(0, 3)).toEqual([FILM, FILM, CLIP]);
    await expect(page.locator('video[data-role="stream-playback-media"]')).toHaveCount(1);
    expect((await loopRecord(page)).errors).toEqual([]);
    expect(errors).toEqual([]);
  } finally {
    await putIntoFolder(FILM);
  }
});

// ── #1185: music under the photographs ───────────────────────────────────────

/** What the page's player is doing. `mine` is a mark this test puts on it: a
 *  player made anew does not have it. */
async function musicNow(page: Page) {
  return page.locator('[data-role="stream-music"]').evaluate((node) => {
    const audio = node as HTMLAudioElement & { mine?: boolean };
    return {
      song: audio.dataset.song,
      paused: audio.paused,
      at: audio.currentTime,
      volume: audio.volume,
      mine: audio.mine === true,
    };
  });
}

test("#1185 output: the music goes round under the photographs and nothing makes it begin anew", async ({
  page,
}) => {
  const errors: string[] = [];
  attachConsoleErrorCollector(page, errors);
  const slug = "t1185-music";
  await seedLoopOutput(page.request, {
    slug,
    link: PHOTO_LINK,
    items: 2,
    music: { source_url: MUSIC_LINK, volume: 0.08 },
  });
  await expect
    .poll(async () => (await playlist(page.request, MUSIC_LINK)).songs.map((s) => s.name), {
      timeout: 60_000,
    })
    .toEqual(["low.mp3", "high.mp3"]);
  await installLoopRecorder(page);

  await page.goto(`${baseURL}/stream/${slug}`);
  await page.waitForSelector('body[data-wasm-ready="true"]', { timeout: 30_000 });
  await expect(page.locator('[data-role="stream-music"]')).toHaveAttribute("data-song", LOW, {
    timeout: 30_000,
  });
  // A browser may refuse sound until somebody clicks; the click starts it.
  await page.mouse.click(5, 5);
  await expect.poll(async () => (await musicNow(page)).at, { timeout: 10_000 }).toBeGreaterThan(0.2);
  expect((await musicNow(page)).volume).toBeCloseTo(0.08, 5);
  await page.locator('[data-role="stream-music"]').evaluate((node) => {
    (node as HTMLAudioElement & { mine?: boolean }).mine = true;
  });

  // The photograph changes every second; the songs go round over it.
  const photosBefore = (await loopRecord(page)).shown.length;
  const song = page.locator('[data-role="stream-music"]');
  await expect(song).toHaveAttribute("data-song", HIGH, { timeout: 15_000 });
  await expect(song).toHaveAttribute("data-song", LOW, { timeout: 15_000 });
  expect((await loopRecord(page)).shown.length).toBeGreaterThan(photosBefore + 1);

  // Somebody changes the output: every element is drawn anew, the player stays,
  // and only its volume follows.
  const canvas = page.locator('[data-role="stream-canvas"]');
  const revision = await canvas.getAttribute("data-config-revision");
  const element = (await getDef(page.request, slug)).scenes[0].elements[0];
  const changed = await page.request.patch(`${baseURL}/stream/api/elements/${element.id}`, {
    data: { ...element.props, opacity: 0.5, music: { source_url: MUSIC_LINK, volume: 0.5 } },
  });
  expect(changed.ok(), `change -> ${changed.status()}`).toBeTruthy();
  await expect(canvas).not.toHaveAttribute("data-config-revision", revision ?? "");
  await expect.poll(async () => (await musicNow(page)).volume).toBeCloseTo(0.5, 5);
  expect(await musicNow(page)).toMatchObject({ mine: true, paused: false });

  // Nobody shows the page: the music rests, and goes on from there.
  await setPageHidden(page, true);
  await expect.poll(async () => (await musicNow(page)).paused).toBe(true);
  const rested = await musicNow(page);
  await page.waitForTimeout(1_200);
  expect(await musicNow(page)).toEqual(rested);
  await setPageHidden(page, false);
  await expect.poll(async () => (await musicNow(page)).paused).toBe(false);
  expect((await musicNow(page)).mine).toBe(true);

  // The scene goes and takes its music along.
  const cleared = await page.request.put(`${baseURL}/stream/api/outputs/${slug}/active-scene`, {
    data: { sceneId: null },
  });
  expect(cleared.ok(), `clear -> ${cleared.status()}`).toBeTruthy();
  await expect(song).toHaveCount(0, { timeout: 15_000 });

  expect(errors).toEqual([]);
});

test("#1185 output: a song that stands still without a word is passed over", async ({ page }) => {
  const errors: string[] = [];
  attachConsoleErrorCollector(page, errors);
  const slug = "t1185-still";
  await seedLoopOutput(page.request, {
    slug,
    link: PHOTO_LINK,
    items: 2,
    music: { source_url: MUSIC_LINK, volume: 0.1 },
  });
  await expect
    .poll(async () => (await playlist(page.request, MUSIC_LINK)).songs.length, { timeout: 60_000 })
    .toBe(2);
  // The first song is asked for and never comes: no end, no error.
  await page.route(`**/stream/playback/${MUSIC_FOLDER_ID}/${LOW}*`, () => {});
  await page.goto(`${baseURL}/stream/${slug}`);
  await page.waitForSelector('body[data-wasm-ready="true"]', { timeout: 30_000 });
  await expect(page.locator('[data-role="stream-music"]')).toHaveAttribute("data-song", LOW, {
    timeout: 30_000,
  });
  await page.mouse.click(5, 5);
  await expect
    .poll(
      async () => {
        const now = await musicNow(page);
        return now.song === HIGH && now.at > 0.2;
      },
      { timeout: 40_000, intervals: [200] },
    )
    .toBe(true);
  await page.unrouteAll({ behavior: "ignoreErrors" });
  expect(errors).toEqual([]);
});

/** The film and the song of the fourth folder play here, from the originals or
 *  from the copies, to their end and round again. */
async function filmPlays(page: Page, slug: string, from: "original" | "copy"): Promise<void> {
  const errors: string[] = [];
  attachConsoleErrorCollector(page, errors);
  await seedLoopOutput(page.request, {
    slug,
    link: FILM_LINK,
    items: 1,
    music: { source_url: FILM_LINK, volume: 0.1 },
  });
  // Two seconds of film and of a song: their copies are made in a moment.
  const copies = async () => {
    const list = await playlist(page.request, FILM_LINK);
    return [list.items[0]?.copy, list.songs[0]?.copy].map((c) => c?.reason ?? c?.state);
  };
  await expect.poll(copies, { timeout: 60_000 }).toEqual(["ready", "ready"]);
  await installLoopRecorder(page);
  const asked = requestsFor(page, FILM);

  await page.goto(`${baseURL}/stream/${slug}`);
  await page.waitForSelector('body[data-wasm-ready="true"]', { timeout: 30_000 });
  const song = page.locator('[data-role="stream-music"]');
  await expect(song).toHaveAttribute("data-song", SONG, { timeout: 30_000 });
  // A browser may refuse sound until somebody clicks; the click starts it.
  await page.mouse.click(5, 5);
  await expect.poll(async () => (await musicNow(page)).at, { timeout: 10_000 }).toBeGreaterThan(0.2);
  // The only film of a folder begins at once, over the network, and at its end goes
  // over to memory (#1206). From then on it goes round by itself: it is not put on
  // the page anew and never says that it ended.
  await expect
    .poll(async () => (await loopRecord(page)).films, { timeout: 30_000 })
    .toEqual(["server", "memory"]);
  const film = page.locator('video[data-role="stream-playback-media"]');
  await expect(film).toHaveCount(1);
  const before = asked.length;
  const laps = film.evaluate(
    (video: HTMLVideoElement) =>
      new Promise<number>((resolve) => {
        let [last, count] = [video.currentTime, 0];
        video.addEventListener("timeupdate", () => {
          if (video.currentTime < last) count += 1;
          last = video.currentTime;
          if (count === 2) resolve(video.duration);
        });
      }),
  );
  expect(await laps).toBeCloseTo(2, 0);
  expect(asked.length).toBe(before);
  const { shown, ended } = await loopRecord(page);
  expect({ shown, ended }).toEqual({ shown: [FILM, FILM], ended: [FILM] });

  const isCopy = from === "copy";
  const played = await page.evaluate(() =>
    performance
      .getEntriesByType("resource")
      .map((entry) => new URL(entry.name).pathname)
      .filter((path) => path.startsWith("/stream/playback/")),
  );
  const addressOf = (id: string) => `/stream/playback/${FILM_FOLDER_ID}/${id}${isCopy ? "/copy" : ""}`;
  expect([...new Set(played)].sort()).toEqual([addressOf(FILM), addressOf(SONG)].sort());
  expect((await loopRecord(page)).errors).toEqual([]);
  expect(errors).toEqual([]);
}

test("#1188 output: a browser without the licensed codecs plays the copies", async ({ page }) => {
  await filmPlays(page, "t1188-plain", "copy");
});

test("#1188 output: a browser with them goes on with the originals @video-codec", async ({ page }) => {
  await filmPlays(page, "t1188-chrome", "original");
});
