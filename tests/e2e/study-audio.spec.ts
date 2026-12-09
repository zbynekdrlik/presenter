/**
 * #1051 — the Bible read aloud on `/ui/study` (mockup study-audio-v1, option A
 * of the owner's ROZHODNUTÉ 08.12, provider Soniox TTS): "▶ Počúvať" in the
 * verse sheet, the player bar in the chapter bar's place, the verse being read
 * marked and moving on, ⏭ / Space / speed / a tap on a verse, the next chapter
 * after the last verse, a chapter paid once; the 🎧 header button (owner bounce
 * 09.12: visible right after a study link opens) reads the chapter from verse 1. The server talks to a FAKE Soniox
 * (`PRESENTER_STUDY_TTS_URL`) that answers silent MP3 frames: 30 frames of
 * 24 ms = 0.72 s per verse. Nothing here reaches a wall (T11).
 */
import http from "node:http";
import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { AddressInfo } from "node:net";
import { test, expect, type BrowserContextOptions, type Page } from "@playwright/test";
import {
  deriveTestConfig,
  PHONE_360,
  PHONE_390,
  PHONE_LANDSCAPE,
  refreshDevData,
  startTestServer,
  stopServer,
  type ServerHandle,
} from "./support";
import { expectChapter, finish, openStudy, openVerseSheet, verse } from "./study-support";

test.describe.configure({ timeout: 180_000 });

const DESKTOP: BrowserContextOptions = { viewport: { width: 1280, height: 900 } };
const FAKE_KEY = "e2e-test-key-not-real";
/** One silent MPEG-2 Layer III frame: 24 kHz mono 32 kbps, 576 samples = 24 ms. */
const FRAME = Buffer.concat([Buffer.from([0xff, 0xf3, 0x44, 0xc0]), Buffer.alloc(92)]);
const FRAMES_PER_VERSE = 30;

type Asked = { auth: string; body: Record<string, unknown> };
const asked: Asked[] = [];
let fake: http.Server | undefined;
let serverHandle: ServerHandle | undefined;
let baseURL = "";

test.beforeAll(async ({}, testInfo) => {
  fake = http.createServer((req, res) => {
    let raw = "";
    req.on("data", (chunk) => (raw += chunk));
    req.on("end", () => {
      if (req.method !== "POST" || req.url !== "/tts") {
        res.writeHead(404);
        res.end();
        return;
      }
      asked.push({ auth: req.headers.authorization ?? "", body: JSON.parse(raw) });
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
  // A fresh cache per run: a retry must pay (and be counted) again.
  process.env.PRESENTER_STUDY_TTS_DIR = mkdtempSync(join(tmpdir(), "study-audio-"));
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

const player = (page: Page) => page.locator('[data-role="study-player"]');
const reading = (page: Page, number: number) => verse(page, number);

async function startListening(page: Page, number: number): Promise<void> {
  await openVerseSheet(page, number);
  const listen = page.locator('[data-role="verse-listen"]');
  await expect(listen).toHaveText("▶ Počúvať");
  await expect(listen).toBeEnabled();
  await expect(page.locator('[data-role="verse-listen-why"]')).toHaveCount(0);
  await listen.click();
  await expect(page.locator('[data-role="verse-actions"]')).toHaveCount(0);
  await expect(player(page)).toHaveAttribute("data-state", "ready");
  // The player takes the chapter bar's place.
  await expect(page.locator('[data-role="study-next-chapter"]')).toBeHidden();
}

test("phone: Počúvať reads from the tapped verse, the mark moves on, the next chapter follows", async ({ browser }) => {
  const before = asked.length;
  const opened = await openStudy(browser, baseURL, PHONE_390, "/ui/study?t=eng-kjv&p=PSA.117", "eng-kjv:PSA.117");
  const { page } = opened;
  await startListening(page, 1);
  await expect(reading(page, 1)).toHaveAttribute("data-reading", "now");
  await expect(reading(page, 2)).toHaveAttribute("data-reading", "now", { timeout: 15_000 });
  await expect(reading(page, 1)).toHaveAttribute("data-reading", "done");
  await expect(page.locator('[data-role="study-player-verse"]')).toHaveText("verš 2 z 2");
  // Psalm 117 has two verses: its end opens Psalm 118 and reads on from verse 1.
  await expectChapter(page, "eng-kjv:PSA.118");
  await expect(reading(page, 1)).toHaveAttribute("data-reading", "now", { timeout: 15_000 });
  await expect(reading(page, 2)).toHaveAttribute("data-reading", "now", { timeout: 15_000 });
  // What reached Soniox: one request per verse, the key as a bearer, KJV = English, the default voice.
  const mine = asked.slice(before);
  expect(mine.length).toBe(2 + 29);
  for (const request of mine) {
    expect(request.auth).toBe(`Bearer ${FAKE_KEY}`);
    expect(request.body).toMatchObject({ model: "tts-rt-v2", language: "en", voice: "Adrian", audio_format: "mp3" });
    expect(typeof request.body.text).toBe("string");
  }
  await page.locator('[data-role="study-player-close"]').click();
  await expect(player(page)).toHaveCount(0);
  await expect(page.locator('[data-role="study-next-chapter"]')).toBeVisible();
  await finish(opened);
});

test("desktop: ⏭, Space, a tap on a verse and the speed; a chapter asked again is not paid again", async ({ browser }) => {
  const opened = await openStudy(browser, baseURL, DESKTOP, "/ui/study?t=eng-kjv&p=PSA.100", "eng-kjv:PSA.100");
  const { page } = opened;
  // Psalm 100 (5 verses) is read here first: five requests, then never again.
  const before = asked.length;
  await startListening(page, 1);
  expect(asked.length - before).toBe(5);
  await page.locator('[data-role="study-player-close"]').click();
  await startListening(page, 2);
  await expect(reading(page, 2)).toHaveAttribute("data-reading", "now");
  expect(asked.length - before, "the second play pays nothing").toBe(5);
  await page.locator('[data-role="study-player-close"]').click();
  await page.goto("/ui/study?t=eng-kjv&p=PSA.118");
  await page.waitForSelector('body[data-wasm-ready="true"]', { state: "attached", timeout: 30_000 });
  await expectChapter(page, "eng-kjv:PSA.118");
  await startListening(page, 3);
  await expect(reading(page, 3)).toHaveAttribute("data-reading", "now");
  await expect(reading(page, 2)).toHaveAttribute("data-reading", "done");
  await page.locator('[data-role="study-player-next"]').click();
  await expect(reading(page, 4)).toHaveAttribute("data-reading", "now");
  // Space pauses (no field has the focus), again plays.
  const toggle = page.locator('[data-role="study-player-toggle"]');
  await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
  await page.keyboard.press("Space");
  await expect(toggle).toHaveAttribute("data-playing", "false");
  await page.keyboard.press("Space");
  await expect(toggle).toHaveAttribute("data-playing", "true");
  // Space on the focused ▶ is the button's own press: ONE toggle, not two.
  await toggle.focus();
  await page.keyboard.press("Space");
  await expect(toggle).toHaveAttribute("data-playing", "false");
  await page.keyboard.press("Space");
  await expect(toggle).toHaveAttribute("data-playing", "true");
  // A tap on a verse while its chapter is read reads from there.
  await verse(page, 12).locator(".study-verse__text").click();
  await expect(reading(page, 12)).toHaveAttribute("data-reading", "now");
  // Speed: the pill opens the Počúvanie sheet; 1,5× is the element's rate.
  await page.locator('[data-role="study-player-speed"]').click();
  const sheet = page.locator('[data-role="study-listen-sheet"]');
  await expect(sheet).toBeVisible();
  await expect(sheet.locator('[data-role="study-listen-voice"][data-voice="Adrian"]')).toHaveAttribute("aria-pressed", "true");
  await sheet.locator('[data-role="study-listen-speed"][data-speed="1.5"]').click();
  await expect(page.locator('[data-role="study-player-speed"]')).toHaveText("1,5×");
  const rate = await page.evaluate(
    () => (document.querySelector('[data-role="study-audio"]') as HTMLAudioElement).playbackRate,
  );
  expect(rate).toBe(1.5);
  // The recording comes back ranged, as Safari needs it.
  const url = await page.evaluate(() => (document.querySelector('[data-role="study-audio"]') as HTMLAudioElement).src);
  const ranged = await page.request.get(url, { headers: { range: "bytes=0-95" } });
  expect(ranged.status()).toBe(206);
  expect(ranged.headers()["content-type"]).toBe("audio/mpeg");
  await finish(opened);
});

// Owner bounce 09.12.2026: "nevidím žiadne tlačidlo počúvať po otvorení study linku".
// The approved mockup's 🎧 in the header: in sight with no tap, verse 1 on a tap
// (even with verse 5 selected by the link). Psalm 18 has 50 verses (36 s), so
// the pause / resume below never race the chapter's end.
for (const [name, profile] of [
  ["phone 360", PHONE_360],
  ["phone landscape", PHONE_LANDSCAPE],
  ["desktop", DESKTOP],
] as const) {
  test(`${name}: the 🎧 header button is there on load and reads the chapter from verse 1`, async ({ browser }) => {
    const opened = await openStudy(browser, baseURL, profile, "/ui/study?t=eng-kjv&p=PSA.18&v=5", "eng-kjv:PSA.18");
    const { page } = opened;
    const width = profile.viewport?.width ?? 0;
    const header = page.getByRole("button", { name: "Počúvať", exact: true });
    await expect(header).toHaveAttribute("data-role", "study-listen-header");
    await expect(header).toBeVisible();
    await expect(header).toBeEnabled();
    await expect(header).toHaveAttribute("aria-pressed", "false");
    // Inside the screen, every header button too, and the chapter's name still
    // reads beside them, never under them.
    const box = await header.boundingBox();
    expect(box, "the button has a box").not.toBeNull();
    expect((box?.x ?? 0) + (box?.width ?? 0)).toBeLessThanOrEqual(width);
    expect(box?.width ?? 0).toBeGreaterThanOrEqual(36);
    for (const role of ["study-sermons", "study-bookmarks", "history-back", "history-forward", "study-text-size"]) {
      await expect(page.locator(`[data-role="${role}"]`)).toBeInViewport({ ratio: 1 });
    }
    await expect(page.locator('[data-role="study-place"] .study-head__chapter')).toBeVisible();
    const title = await page.locator('[data-role="study-place"]').boundingBox();
    const actions = await page.locator(".study-head__actions").boundingBox();
    expect(title?.width ?? 0, "the title keeps some room").toBeGreaterThan(40);
    expect((title?.x ?? 0) + (title?.width ?? 0)).toBeLessThanOrEqual((actions?.x ?? 0) + 1);
    if (name === "phone landscape") {
      const field = await page.locator('[data-role="study-field"]').boundingBox();
      expect(field?.width ?? 0, "the field stays usable beside the header").toBeGreaterThanOrEqual(120);
    }
    await header.click();
    await expect(player(page)).toHaveAttribute("data-state", "ready");
    await expect(reading(page, 1)).toHaveAttribute("data-reading", "now");
    await expect(reading(page, 5)).not.toHaveAttribute("data-reading", "now");
    await expect(header).toHaveAttribute("aria-pressed", "true");
    const toggle = page.locator('[data-role="study-player-toggle"]');
    await expect(toggle).toHaveAttribute("data-playing", "true");
    // A tap while it reads pauses; again goes on.
    await header.click();
    await expect(toggle).toHaveAttribute("data-playing", "false");
    await expect(header).toHaveAttribute("aria-pressed", "false");
    await header.click();
    await expect(toggle).toHaveAttribute("data-playing", "true");
    await expect(header).toHaveAttribute("aria-pressed", "true");
    await page.locator('[data-role="study-player-close"]').click();
    await expect(player(page)).toHaveCount(0);
    await expect(header).toHaveAttribute("aria-pressed", "false");
    // Off the reader the button goes (hidden, never unmounted) and comes back.
    await page.locator('[data-role="study-sermons"]').click();
    await expect(page.locator('[data-role="study-listen-header"]')).toBeHidden();
    await page.locator('[data-role="study-bible"]').click();
    await expect(header).toBeVisible();
    await finish(opened);
  });
}
