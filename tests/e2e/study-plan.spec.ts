/**
 * #1067 — the chronological Gospels reading plan on `/ui/study` (owner's
 * ROZHODNUTÉ 10.12.2026: Study only, by days as in his workbook, the Gospel
 * named above every passage, MIL, read aloud). ☰ → Čítací plán opens the day
 * list (today's day when the plan covers today); a day shows its passages in
 * order under their headings; "▶ Počúvať deň" reads the day's verse ranges one
 * after another over the #1051 chapter recordings — the verses between two
 * ranges are skipped, a range of the chapter already loaded is a seek. Before a
 * chapter's first range the voice says the passage's place (#1171), and the
 * list marks the day being read, or read last, and its week.
 *
 * The server talks to a FAKE Soniox (`PRESENTER_STUDY_TTS_URL`) answering
 * silent MP3 frames: 30 frames of 24 ms = 0.72 s per verse. Nothing here
 * reaches a wall (T11).
 */
import http from "node:http";
import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { AddressInfo } from "node:net";
import { test, expect, type Locator, type Page } from "@playwright/test";
import {
  deriveTestConfig,
  PHONE_390,
  refreshDevData,
  startTestServer,
  stopServer,
  type ServerHandle,
} from "./support";
import { dropDeliberate } from "./sermon-support";
import { expectChapter, finish, openStudy } from "./study-support";

test.describe.configure({ timeout: 180_000 });

const FAKE_KEY = "e2e-test-key-not-real";
/** One silent MPEG-2 Layer III frame: 24 kHz mono 32 kbps, 576 samples = 24 ms. */
const FRAME = Buffer.concat([Buffer.from([0xff, 0xf3, 0x44, 0xc0]), Buffer.alloc(92)]);
const FRAMES_PER_VERSE = 30;

const asked: Array<Record<string, unknown>> = [];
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
      asked.push(JSON.parse(raw));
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
    within: process.env.PRESENTER_STUDY_TTS_ANSWER_WITHIN_MS,
  };
  process.env.PRESENTER_STUDY_TTS_DIR = mkdtempSync(join(tmpdir(), "study-plan-audio-"));
  // #1067: every chapter ask answers 202 "preparing" at once, so each day here
  // also proves the page asks again until the recording is there.
  process.env.PRESENTER_STUDY_TTS_ANSWER_WITHIN_MS = "0";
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
    if (saved.within === undefined) delete process.env.PRESENTER_STUDY_TTS_ANSWER_WITHIN_MS;
    else process.env.PRESENTER_STUDY_TTS_ANSWER_WITHIN_MS = saved.within;
  }
});

test.afterAll(async () => {
  await stopServer(serverHandle);
  serverHandle = undefined;
  await new Promise<void>((resolve) => (fake ? fake.close(() => resolve()) : resolve()));
});

const role = (page: Page, name: string): Locator => page.locator(`[data-role="${name}"]`);
const day = (page: Page, number: number): Locator =>
  page.locator(`[data-role="plan-day"][data-day="${number}"]`);
const passages = (page: Page): Locator => role(page, "plan-passage");
/** Where the browser keeps the day read last. */
const READ_LAST = "presenter:study.planRead";

type Watched = { seen: string[]; playedWhilePreparing: boolean };

/** Every verse the player shows, in order, and whether the element ever played
 * while the next chapter was being prepared (a MutationObserver: no polling gap). */
async function watchPlayer(page: Page): Promise<void> {
  await page.evaluate(() => {
    const state: Watched = { seen: [], playedWhilePreparing: false };
    (window as unknown as { __plan: Watched }).__plan = state;
    new MutationObserver(() => {
      const text = document.querySelector('[data-role="study-player-verse"]')?.textContent ?? "";
      if (text && state.seen[state.seen.length - 1] !== text) state.seen.push(text);
      const preparing = document.querySelector('[data-role="study-player"][data-state="preparing"]');
      const media = document.querySelector('[data-role="study-audio"]') as HTMLAudioElement | null;
      // The 48 ms silent unlock clip (a data: URL) plays in the tap itself, by design.
      const recording = media !== null && !media.src.startsWith("data:");
      if (preparing && recording && !media.paused) state.playedWhilePreparing = true;
    }).observe(document.body, { subtree: true, childList: true, characterData: true, attributes: true });
  });
}

async function watched(page: Page): Promise<Watched> {
  return page.evaluate(() => (window as unknown as { __plan: Watched }).__plan);
}

async function openPlanFromMenu(page: Page): Promise<void> {
  await role(page, "study-menu").tap();
  await expect(role(page, "study-menu-sheet")).toBeVisible();
  await role(page, "study-menu-plan").tap();
  await expect(role(page, "study-plan")).toHaveAttribute("data-state", "ready");
  await expect(page).toHaveURL(/view=plan/);
  await expect(page).not.toHaveURL(/[?&]s=/);
}

test("phone: ☰ Čítací plán lists the 59 days by week; a day reads its passages in order under their Gospel", async ({
  browser,
}) => {
  const opened = await openStudy(browser, baseURL, PHONE_390);
  const { page } = opened;
  // 10.12.2026 is before the plan (1.1.–28.2.2027): the list, nothing marked.
  await page.clock.setFixedTime(new Date("2026-12-10T08:00:00"));
  await openPlanFromMenu(page);
  await expect(role(page, "plan-week")).toHaveCount(8);
  await expect(role(page, "plan-day-open")).toHaveCount(59);
  await expect(page.locator('[data-role="plan-day-open"][data-today="true"]')).toHaveCount(0);
  await expect(role(page, "plan-today")).toHaveCount(0);
  await expect(role(page, "plan-week").first()).toContainText("Adrián Šesták");

  await page.locator('[data-role="plan-day-open"][data-day="1"]').tap();
  await expect(day(page, 1)).toHaveAttribute("data-state", "ready");
  await expect(role(page, "plan-day-title")).toHaveText("Deň 1 · pi 1. 1.");
  await expect(role(page, "plan-passage-title")).toHaveText([
    "Lukáš 1:1-4",
    "Ján 1:1-5, 9-14, 16-18",
    "Matúš 1:1-17",
    "Lukáš 3:23-38",
  ]);
  // Every passage of day 1 is MIL: no translation tag.
  await expect(role(page, "plan-passage-translation")).toHaveCount(0);
  const luke = passages(page).nth(0).locator('[data-role="plan-verse"]');
  await expect(luke).toHaveCount(4);
  await expect(luke.first()).toHaveAttribute("data-verse", "1");
  const john = passages(page).nth(1).locator('[data-role="plan-verse"]');
  // 1-5, 9-14, 16-18: the verses between the ranges are not shown.
  await expect(john).toHaveCount(5 + 6 + 3);
  const numbers = await john.evaluateAll((els) => els.map((el) => el.getAttribute("data-verse")));
  expect(numbers).toEqual(["1", "2", "3", "4", "5", "9", "10", "11", "12", "13", "14", "16", "17", "18"]);

  // ◀ ▶ walk the days; day 59 reads Acts and 1 Corinthians from the SEB (MIL is the Gospels only).
  await role(page, "plan-day-next").tap();
  await expect(day(page, 2)).toHaveAttribute("data-state", "ready");
  await page.goto("/ui/study?view=plan&t=slk-seb&day=59");
  await page.waitForSelector('body[data-wasm-ready="true"]', { state: "attached", timeout: 30_000 });
  await expect(day(page, 59)).toHaveAttribute("data-state", "ready");
  await expect(role(page, "plan-passage-title")).toHaveCount(4);
  await expect(role(page, "plan-passage-title").nth(0)).toContainText("1:3-12");
  await expect(role(page, "plan-passage-title").nth(1)).toHaveText("Marek 16:19-20");
  await expect(role(page, "plan-passage-translation")).toHaveText(["SEB", "SEB"]);
  await expect(passages(page).nth(0).locator('[data-role="plan-verse"]')).toHaveCount(10);
  await expect(role(page, "plan-day-next")).toBeDisabled();

  // ‹ Všetky dni = the list; Biblia = back to reading.
  await role(page, "plan-all-days").tap();
  await expect(role(page, "plan-day-open")).toHaveCount(59);
  await role(page, "study-bible").tap();
  await expectChapter(page, "slk-seb:HEB.11");
  await finish(opened);
});

test("phone: in the plan's dates ☰ Čítací plán opens today's day, the list marks it", async ({ browser }) => {
  const opened = await openStudy(browser, baseURL, PHONE_390);
  const { page } = opened;
  await page.clock.setFixedTime(new Date("2027-01-05T07:30:00"));
  await openPlanFromMenu(page);
  await expect(day(page, 5)).toHaveAttribute("data-state", "ready");
  await expect(page).toHaveURL(/day=5/);
  await expect(role(page, "plan-passage-title").first()).toHaveText("Lukáš 3:19-20");
  await role(page, "plan-all-days").tap();
  const today = page.locator('[data-role="plan-day-open"][data-today="true"]');
  await expect(today).toHaveCount(1);
  await expect(today).toHaveAttribute("data-day", "5");
  await expect(role(page, "plan-today")).toHaveText("Dnešné čítanie · deň 5");
  // Nothing was read here yet: the list opens at today's day, far down in it.
  await page.clock.setFixedTime(new Date("2027-02-20T07:30:00"));
  await page.goto("/ui/study?view=plan&t=slk-seb");
  await page.waitForSelector('body[data-wasm-ready="true"]', { state: "attached", timeout: 30_000 });
  await expect(today).toHaveAttribute("data-day", "51");
  await expect(today).toBeInViewport();
  await finish(opened);
});

test("phone: Počúvať deň reads the passages in order and skips the verses between ranges", async ({ browser }) => {
  const opened = await openStudy(browser, baseURL, PHONE_390, "/ui/study?view=plan&t=slk-seb&day=1", null);
  const { page } = opened;
  await expect(day(page, 1)).toHaveAttribute("data-state", "ready");
  await watchPlayer(page);
  const listen = role(page, "plan-listen");
  await expect(listen).toBeEnabled();
  await expect(role(page, "plan-listen-why")).toHaveCount(0);
  await listen.tap();
  await expect(role(page, "study-player")).toHaveAttribute("data-state", "ready");
  await expect(passages(page).nth(0)).toHaveAttribute("data-reading", "now");
  // Luke 1:1-4 (4 × 0.72 s), then John 1: 1-5, a seek to 9-14, a seek to 16-18.
  await expect(passages(page).nth(1)).toHaveAttribute("data-reading", "now", { timeout: 30_000 });
  await expect(passages(page).nth(0)).not.toHaveAttribute("data-reading", "now");
  await expect(passages(page).nth(2)).toHaveAttribute("data-reading", "now", { timeout: 45_000 });
  const { seen, playedWhilePreparing } = await watched(page);
  // Luke 1 is left at 1:4: while John 1 is prepared nothing plays.
  expect(playedWhilePreparing).toBe(false);
  const verseOf = (text: string) => Number(/verš (\d+)/.exec(text)?.[1] ?? 0);
  // "verš N z 80" = Luke 1, "z 51" = John 1 (MIL's verse counts).
  const luke = seen.filter((text) => text.endsWith(" z 80")).map(verseOf);
  const john = seen.filter((text) => text.endsWith(" z 51")).map(verseOf);
  expect(luke).toEqual([1, 2, 3, 4]);
  expect(john[0]).toBe(1);
  for (const skipped of [6, 7, 8, 15]) expect(john, `John 1:${skipped} is not read`).not.toContain(skipped);
  for (const read of [5, 9, 14, 16]) expect(john).toContain(read);
  // MIL is Slovak: every verse Soniox was asked for is sk, the default voice.
  expect(asked.length).toBeGreaterThanOrEqual(80 + 51);
  for (const body of asked) expect(body).toMatchObject({ language: "sk", voice: "Adrian" });
  await role(page, "study-player-close").tap();
  await expect(role(page, "study-player")).toHaveCount(0);
  await expect(passages(page).nth(2)).not.toHaveAttribute("data-reading", "now");
  await finish(opened);
});

test("phone: a range that ends with its chapter goes on to the next passage; the day stops at its last verse", async ({
  browser,
}) => {
  // Day 22: Lk 7:18-35; Lk 7:36-50 (Luke 7's last verse); Lk 8:1-3; Mk 6:1-6;
  // Mt 13:54-58 (Matthew 13's last verse, the day's end). At 1,5×.
  const opened = await openStudy(browser, baseURL, PHONE_390, "/ui/study?view=plan&t=slk-seb&day=22", null, (page) =>
    page.addInitScript(() => localStorage.setItem("study.audioSpeed", "1.5")),
  );
  const { page } = opened;
  await expect(day(page, 22)).toHaveAttribute("data-state", "ready");
  await expect(role(page, "plan-passage-title")).toHaveText([
    "Lukáš 7:18-35",
    "Lukáš 7:36-50",
    "Lukáš 8:1-3",
    "Marek 6:1-6",
    "Matúš 13:54-58",
  ]);
  await watchPlayer(page);
  // "Pokračovať ďalším dňom" is off by default: the day stops at its end.
  await expect(role(page, "plan-continue")).not.toBeChecked();
  await role(page, "plan-listen").tap();
  await expect(passages(page).nth(1)).toHaveAttribute("data-reading", "now", { timeout: 60_000 });
  // Luke 7's file ends: the next PASSAGE (Luke 8:1-3), not the reader's next chapter.
  await expect(passages(page).nth(2)).toHaveAttribute("data-reading", "now", { timeout: 60_000 });
  await expect(passages(page).nth(4)).toHaveAttribute("data-reading", "now", { timeout: 60_000 });
  // Matthew 13:58 ends its file and the day: the player stops, nothing reads on.
  await expect(role(page, "study-player-verse")).toHaveText("verš 58 z 58", { timeout: 30_000 });
  await expect(role(page, "study-player-toggle")).toHaveAttribute("data-playing", "false", { timeout: 10_000 });
  await expect(passages(page).nth(4)).not.toHaveAttribute("data-reading", "now");
  await expect(page).toHaveURL(/view=plan&.*day=22/);
  const { seen, playedWhilePreparing } = await watched(page);
  expect(playedWhilePreparing).toBe(false);
  const verses = (suffix: string) =>
    seen.filter((text) => text.endsWith(suffix)).map((text) => Number(/verš (\d+)/.exec(text)?.[1]));
  const lukeSeven = verses(" z 50");
  expect(lukeSeven[0]).toBe(18);
  expect(lukeSeven).toContain(50);
  // Luke 8 and Mark 6 both have 56 verses: Luke 8:1-3, then Mark 6 from 1 — never Luke 8:4.
  expect(verses(" z 56").slice(0, 4)).toEqual([1, 2, 3, 1]);
  expect(verses(" z 58")).toEqual([54, 55, 56, 57, 58]);
  await finish(opened);
});

// ---- #1067 owner bug reports 1 + 2 (10.12.2026) ---------------------------

/** Every recording URL the page's `<audio>` element was given, in order (the
 * 48 ms unlock clip, a data: URL, left out). */
async function watchSources(page: Page): Promise<void> {
  await page.evaluate(() => {
    const seen: string[] = [];
    (window as unknown as { __sources: string[] }).__sources = seen;
    const record = () => {
      const media = document.querySelector('[data-role="study-audio"]') as HTMLAudioElement | null;
      const src = media?.getAttribute("src") ?? "";
      if (src && !src.startsWith("data:") && seen[seen.length - 1] !== src) seen.push(src);
    };
    new MutationObserver(record).observe(document.body, { subtree: true, attributes: true, attributeFilter: ["src"] });
  });
}

async function sources(page: Page): Promise<string[]> {
  return page.evaluate(() => (window as unknown as { __sources: string[] }).__sources);
}

type Mark = { verse: string; time: number };

/** Every verse of the plan as it is marked, on the clock of the file playing. A
 * verse lasts under a second: a look from outside would miss it. */
async function watchMarks(page: Page): Promise<void> {
  await page.evaluate(() => {
    const marks: Mark[] = [];
    (window as unknown as { __marks: Mark[] }).__marks = marks;
    new MutationObserver(() => {
      const verse = document.querySelector('[data-role="plan-verse"][data-reading="now"]')?.getAttribute("data-verse");
      const media = document.querySelector('[data-role="study-audio"]') as HTMLAudioElement;
      if (verse && marks[marks.length - 1]?.verse !== verse) marks.push({ verse, time: media.currentTime });
    }).observe(document.body, { subtree: true, attributes: true, attributeFilter: ["data-reading"] });
  });
}

const marks = (page: Page): Promise<Mark[]> =>
  page.evaluate(() => (window as unknown as { __marks: Mark[] }).__marks);
const isRead = (page: Page, verse: number) =>
  expect
    .poll(async () => (await marks(page)).map((mark) => mark.verse), { timeout: 60_000 })
    .toContain(String(verse));

/** The reading stops by itself as soon as `verse` is read, so that it can be looked at. */
async function stopAt(page: Page, verse: number): Promise<void> {
  await page.evaluate((verse) => {
    const media = document.querySelector('[data-role="study-audio"]') as HTMLAudioElement;
    const look = () => {
      const isNow = document.querySelector(`[data-role="plan-verse"][data-verse="${verse}"][data-reading="now"]`);
      if (!isNow || media.paused || media.currentTime === 0 || media.src.startsWith("data:")) return;
      media.removeEventListener("timeupdate", look);
      media.pause();
    };
    media.addEventListener("timeupdate", look);
  }, verse);
}
const isStopped = (page: Page) =>
  expect(role(page, "study-player-toggle")).toHaveAttribute("data-playing", "false", { timeout: 60_000 });
const readOn = (page: Page) => role(page, "study-player-toggle").tap();
const fileTime = (page: Page) =>
  role(page, "study-audio").evaluate((el) => (el as HTMLAudioElement).currentTime);

/** The states of the player, one after another. */
async function watchStates(page: Page): Promise<() => Promise<string[]>> {
  await page.evaluate(() => {
    const states: string[] = [];
    (window as unknown as { __states: string[] }).__states = states;
    new MutationObserver(() => {
      const state = document.querySelector('[data-role="study-player"]')?.getAttribute("data-state");
      if (state && state !== "off" && states[states.length - 1] !== state) states.push(state);
    }).observe(document.body, { subtree: true, childList: true, attributes: true, attributeFilter: ["data-state"] });
  });
  return () => page.evaluate(() => (window as unknown as { __states: string[] }).__states);
}

/** The plan verse marked as being read: exactly one, or none. */
const readVerse = (page: Page): Locator => page.locator('[data-role="plan-verse"][data-reading="now"]');

test("phone 390: each range is its own recording from its first verse; the VERSE read is marked and kept in view", async ({
  browser,
}) => {
  // Day 22 at 1,5×: Lk 7:18-35 (18 verses, longer than a phone screen), Lk 7:36-50, …
  const opened = await openStudy(browser, baseURL, PHONE_390, "/ui/study?view=plan&t=slk-seb&day=22", null, (page) =>
    page.addInitScript(() => localStorage.setItem("study.audioSpeed", "1.5")),
  );
  const { page } = opened;
  await expect(day(page, 22)).toHaveAttribute("data-state", "ready");
  await watchSources(page);
  const states = await watchStates(page);
  await stopAt(page, 18);
  await role(page, "plan-listen").tap();
  await expect(role(page, "study-player")).toHaveAttribute("data-state", "ready");
  await isStopped(page);
  // The verse, not the whole passage: one verse marked, the range's first.
  await expect(readVerse(page)).toHaveCount(1);
  await expect(readVerse(page)).toHaveAttribute("data-verse", "18");
  // The mark is SEEN, not only set: the verse read has its own wash, the others none
  // (SNV 10.12.2026: the attribute was set but no style drew it).
  const wash = (loc: Locator) => loc.evaluate((el) => getComputedStyle(el).backgroundColor);
  expect(await wash(readVerse(page))).not.toBe("rgba(0, 0, 0, 0)");
  expect(await wash(passages(page).nth(0).locator('[data-role="plan-verse"][data-verse="19"]'))).toBe("rgba(0, 0, 0, 0)");
  await expect(passages(page).nth(0).locator('[data-role="plan-verse"][data-reading="now"]')).toHaveCount(1);
  // Further down the long passage the verse read is scrolled into view.
  const late = passages(page).nth(0).locator('[data-role="plan-verse"][data-verse="33"]');
  await stopAt(page, 33);
  await readOn(page);
  await expect(late).toHaveAttribute("data-reading", "now", { timeout: 30_000 });
  await isStopped(page);
  await expect(readVerse(page)).toHaveCount(1);
  await expect(late).toBeInViewport();
  await readOn(page);
  await expect(passages(page).nth(1)).toHaveAttribute("data-reading", "now", { timeout: 30_000 });
  // The next passage of the chapter starts at once, its place is there already.
  expect(await states()).toEqual(["preparing", "ready"]);
  const urls = await sources(page);
  // No seek and no end detection: the server cuts each range as its own file.
  expect(urls[0]).toMatch(/\/bible\/study\/audio\/file\/[0-9a-f]{64}\.mp3\?from=18&to=35&place=[0-9a-f]{64}$/);
  expect(urls[1]).toMatch(/\.mp3\?from=36&to=50&place=[0-9a-f]{64}$/);
  // The bar names what is read: the passage's range and the verse.
  await expect(role(page, "study-player-place")).toHaveText("Lukáš 7:36-50");
  // The soft fade runs through Web Audio: routed, running, at full gain mid-range.
  await expect(role(page, "study-audio")).toHaveAttribute("data-fade", "on");
  const fade = () =>
    page.evaluate(() => {
      const hook = (window as unknown as { __presenterStudyFade?: { context: AudioContext; gain: GainNode } })
        .__presenterStudyFade;
      return hook ? { state: hook.context.state, gain: hook.gain.gain.value } : null;
    });
  await expect.poll(async () => (await fade())?.gain ?? 0, { timeout: 5_000 }).toBeGreaterThan(0.9);
  expect((await fade())?.state).toBe("running");
  // A seek inside the range (→) keeps the gain up: no silent rest of the range.
  await page.keyboard.press("ArrowRight");
  await page.waitForTimeout(400);
  expect((await fade())?.gain ?? 0).toBeGreaterThan(0.9);
  await role(page, "study-player-close").tap();
  await expect(readVerse(page)).toHaveCount(0);
  await finish(opened);
});

test("phone 360 and 390: the player bar fits the screen and holds only ▶/❚❚, what is read and ✕", async ({ browser }) => {
  const opened = await openStudy(browser, baseURL, PHONE_390, "/ui/study?view=plan&t=slk-seb&day=1", null);
  const { page } = opened;
  await expect(day(page, 1)).toHaveAttribute("data-state", "ready");
  await role(page, "plan-listen").tap();
  const bar = role(page, "study-player");
  await expect(bar).toHaveAttribute("data-state", "ready");
  // Owner: no speed, no voice, no skipping in the bar.
  for (const gone of ["study-player-speed", "study-player-voice", "study-player-prev", "study-player-next"]) {
    await expect(role(page, gone), gone).toHaveCount(0);
  }
  await expect(role(page, "study-player-toggle")).toBeVisible();
  await expect(role(page, "study-player-close")).toBeVisible();
  await expect(role(page, "study-player-place")).toHaveText("Lukáš 1:1-4");
  for (const width of [390, 360]) {
    await page.setViewportSize({ width, height: 844 });
    const fits = await bar.evaluate((el, w) => {
      const inside = [...el.querySelectorAll("button, span")].every((child) => {
        const rect = child.getBoundingClientRect();
        return rect.width === 0 || (rect.left >= 0 && rect.right <= w + 0.5);
      });
      return inside && el.scrollWidth <= el.clientWidth + 1 && document.documentElement.scrollWidth <= w;
    }, width);
    expect(fits, `the bar fits ${width} px`).toBe(true);
  }
  await finish(opened);
});

test("phone 390: a tap on a plan verse reads the day from that verse on", async ({ browser }) => {
  const opened = await openStudy(browser, baseURL, PHONE_390, "/ui/study?view=plan&t=slk-seb&day=1", null);
  const { page } = opened;
  await expect(day(page, 1)).toHaveAttribute("data-state", "ready");
  await watchSources(page);
  // John 1:10, inside the passage's second range (9-14): nothing plays yet.
  const ten = passages(page).nth(1).locator('[data-role="plan-verse"][data-verse="10"]');
  await watchMarks(page);
  await ten.tap();
  await expect(role(page, "study-player")).toHaveAttribute("data-state", "ready");
  // The day goes on from there: John 1:16-18 next.
  await isRead(page, 16);
  const read = (await marks(page)).map((mark) => mark.verse);
  expect(read.slice(0, 6)).toEqual(["10", "11", "12", "13", "14", "16"]);
  const urls = await sources(page);
  expect(urls[0]).toMatch(/\.mp3\?from=10&to=14$/);
  expect(urls[1]).toMatch(/\.mp3\?from=16&to=18$/);
  await role(page, "study-player-close").tap();
  await finish(opened);
});

// ---- #1171 owner request (28.12.2026): "citaci audio hlas mi necita aj miesto
// v biblii … nesvieti tyzden ktory som mal spustene citanie" -----------------

test("phone 390: the voice says the place before the verses, once for a chapter, over its first verse", async ({
  browser,
}) => {
  const opened = await openStudy(browser, baseURL, PHONE_390, "/ui/study?view=plan&t=slk-seb&day=1", null);
  const { page } = opened;
  await expect(day(page, 1)).toHaveAttribute("data-state", "ready");
  await watchSources(page);
  await watchMarks(page);
  await role(page, "plan-listen").tap();
  await expect(role(page, "study-player")).toHaveAttribute("data-state", "ready");
  // Luke 1:1-4 with its place: 4 verses, the sentence and half a second of silence.
  const length = () =>
    role(page, "study-audio").evaluate((el) => (el as HTMLAudioElement).duration);
  const place = 0.72 + 21 * 0.024;
  await expect.poll(length, { timeout: 5_000 }).toBeCloseTo(place + 4 * 0.72, 1);
  // John 1:1-5, 9-14, 16-18: one place for the three ranges.
  await isRead(page, 16);
  // Its first verse is marked while the place is said, the second after both.
  const read = await marks(page);
  expect(read.slice(0, 4).map((mark) => mark.verse)).toEqual(["1", "2", "3", "4"]);
  expect(read[0].time).toBeLessThan(0.5);
  expect(read[1].time).toBeGreaterThan(place + 0.72 - 0.15);
  const urls = await sources(page);
  expect(urls[0]).toMatch(/\.mp3\?from=1&to=4&place=[0-9a-f]{64}$/);
  expect(urls[1]).toMatch(/\.mp3\?from=1&to=5&place=[0-9a-f]{64}$/);
  expect(urls[2]).toMatch(/\.mp3\?from=9&to=14$/);
  expect(urls[3]).toMatch(/\.mp3\?from=16&to=18$/);
  const texts = asked.map((body) => body.text);
  expect(texts).toContain("Lukáš, kapitola 1, verše 1 až 4.");
  expect(texts).toContain("Ján, kapitola 1, verše 1 až 5, 9 až 14 a 16 až 18.");
  await role(page, "study-player-close").tap();
  await finish(opened);
});

test("phone 390: ← in the place says it again, → goes to its first verse; the day is read on", async ({ browser }) => {
  const opened = await openStudy(browser, baseURL, PHONE_390, "/ui/study?view=plan&t=slk-seb&day=1", null);
  const { page } = opened;
  await expect(day(page, 1)).toHaveAttribute("data-state", "ready");
  await watchSources(page);
  await watchMarks(page);
  await stopAt(page, 1);
  await role(page, "plan-listen").tap();
  await expect(role(page, "study-player")).toHaveAttribute("data-state", "ready");
  await isStopped(page);
  const place = 0.72 + 21 * 0.024;
  // In the place, and in the moment after it.
  for (const time of [0.5, place + 0.4]) {
    await role(page, "study-audio").evaluate((el, time) => ((el as HTMLAudioElement).currentTime = time), time);
    await page.keyboard.press("ArrowLeft");
    expect(await fileTime(page)).toBe(0);
  }
  await page.keyboard.press("ArrowRight");
  expect(await fileTime(page)).toBeCloseTo(place, 1);
  await expect(readVerse(page)).toHaveAttribute("data-verse", "1");
  await expect(role(page, "study-player-place")).toHaveText("Lukáš 1:1-4");
  expect(await sources(page)).toHaveLength(1);
  await readOn(page);
  await expect(passages(page).nth(1)).toHaveAttribute("data-reading", "now", { timeout: 45_000 });
  await role(page, "study-player-close").tap();
  await finish(opened);
});

test("phone 390: a day whose recording fails, or that is only opened, is not the day read last", async ({ browser }) => {
  const opened = await openStudy(browser, baseURL, PHONE_390, "/ui/study?view=plan&t=slk-seb&day=36", null, (page) =>
    page.addInitScript((key) => localStorage.setItem(key, JSON.stringify("evanjelia-chronologicky:12")), READ_LAST),
  );
  const { page } = opened;
  await page.route("**/bible/study/audio/chapter", (route) =>
    route.fulfill({ status: 429, json: { message: "Mesačný limit čítania nahlas je vyčerpaný" } }),
  );
  await expect(day(page, 36)).toHaveAttribute("data-state", "ready");
  await role(page, "plan-listen").tap();
  await expect(role(page, "study-player")).toHaveAttribute("data-state", "failed");
  await role(page, "plan-all-days").tap();
  const here = page.locator('[data-role="plan-day-open"][data-here]');
  await expect(here).toHaveCount(1);
  await expect(here).toHaveAttribute("data-day", "12");
  await expect(here).toHaveAttribute("data-here", "last");
  dropDeliberate(opened, "429");
  await finish(opened);
});

test("phone 390: the list marks the day being read and its week, then the day read last, and opens at it", async ({
  browser,
}) => {
  const opened = await openStudy(browser, baseURL, PHONE_390, "/ui/study?view=plan&t=slk-seb&day=36", null);
  const { page } = opened;
  await page.clock.setFixedTime(new Date("2027-01-05T07:30:00"));
  await expect(day(page, 36)).toHaveAttribute("data-state", "ready");
  await role(page, "plan-listen").tap();
  await expect(role(page, "study-player")).toHaveAttribute("data-state", "ready");
  await role(page, "plan-all-days").tap();
  const here = page.locator('[data-role="plan-day-open"][data-here]');
  const week = page.locator('[data-role="plan-week"][data-here="true"]');
  await expect(here).toHaveCount(1);
  await expect(here).toHaveAttribute("data-day", "36");
  await expect(here).toHaveAttribute("data-here", "now");
  await expect(here).toContainText("Číta sa");
  await expect(here).toBeInViewport();
  // Its week is lit, that week only (days 36-42).
  await expect(week).toHaveCount(1);
  await expect(week).toContainText("Týždeň 6");
  await expect(week).toContainText("Tu si");
  const wash = await week.locator("h2").evaluate((el) => getComputedStyle(el).backgroundColor);
  expect(wash).not.toBe("rgba(0, 0, 0, 0)");
  // The reading ended: the day read last keeps the mark.
  await role(page, "study-player-close").tap();
  await expect(here).toHaveAttribute("data-here", "last");
  await expect(here).toContainText("Naposledy");
  // Also in a new visit, although today is day 5.
  await page.goto("/ui/study?view=plan&t=slk-seb");
  await page.waitForSelector('body[data-wasm-ready="true"]', { state: "attached", timeout: 30_000 });
  await expect(here).toHaveAttribute("data-day", "36");
  await expect(here).toBeInViewport();
  await expect(week).toHaveCount(1);
  await expect(page.locator('[data-role="plan-day-open"][data-today="true"]')).toHaveAttribute("data-day", "5");
  // A day opened from it starts at its top.
  await here.tap();
  await expect(day(page, 36)).toHaveAttribute("data-state", "ready");
  await expect(role(page, "plan-day-title")).toBeInViewport();
  await finish(opened);
});

test("phone 390: holding a plan verse opens the verse menu as in the reader", async ({ browser }) => {
  const opened = await openStudy(browser, baseURL, PHONE_390, "/ui/study?view=plan&t=slk-seb&day=1", null);
  const { page } = opened;
  await expect(day(page, 1)).toHaveAttribute("data-state", "ready");
  await passages(page).nth(0).locator('[data-role="plan-verse"][data-verse="3"]').click({ delay: 700 });
  await expect(page.locator('[data-role="verse-actions"]')).toBeVisible();
  await expect(page).toHaveURL(/[?&]v=3(&|$)/);
  await expect(page.locator('[data-role="verse-listen"]')).toBeVisible();
  // The release after the hold is no tap: the sheet is still open a moment later.
  await page.waitForTimeout(300);
  await expect(page.locator('[data-role="verse-actions"]')).toBeVisible();
  // Back closes the sheet over the reader, Back again returns to the day.
  await page.goBack();
  await expect(page.locator('[data-role="verse-actions"]')).toHaveCount(0);
  await expect(page).toHaveURL(/p=LUK\.1/);
  await page.goBack();
  await expect(day(page, 1)).toHaveAttribute("data-state", "ready");
  await finish(opened);
});

// ---- #1067 owner request (10.12.2026): "chcel by som mat moznost aktivovat aj
// citanie automaticky na dalsi den" -------------------------------------------

test("phone 390: with Pokračovať ďalším dňom on, the day's end opens the next day and reads it; the switch survives a reload", async ({
  browser,
}) => {
  const opened = await openStudy(browser, baseURL, PHONE_390, "/ui/study?view=plan&t=slk-seb&day=22", null);
  const { page } = opened;
  await expect(day(page, 22)).toHaveAttribute("data-state", "ready");
  const toggle = role(page, "plan-continue");
  await expect(toggle).not.toBeChecked();
  await toggle.tap();
  await expect(toggle).toBeChecked();
  // Per browser: a reload keeps it on.
  await page.reload();
  await expect(day(page, 22)).toHaveAttribute("data-state", "ready");
  await expect(role(page, "plan-continue")).toBeChecked();
  // The switch fits a 390 and a 360 px phone.
  for (const width of [390, 360]) {
    await page.setViewportSize({ width, height: 844 });
    const fits = await role(page, "plan-continue").evaluate((el, w) => {
      const right = el.closest("label")?.getBoundingClientRect().right ?? Infinity;
      return right <= w + 0.5 && document.documentElement.scrollWidth <= w;
    }, width);
    expect(fits, `the switch fits ${width} px`).toBe(true);
  }
  await page.setViewportSize({ width: 390, height: 844 });
  await watchSources(page);
  // The day's LAST verse (Matthew 13:58): one verse, then day 23 without a tap.
  await passages(page).nth(4).locator('[data-role="plan-verse"][data-verse="58"]').tap();
  await expect(role(page, "study-player")).toHaveAttribute("data-state", "ready");
  await expect(page).toHaveURL(/view=plan&.*day=23/, { timeout: 30_000 });
  await expect(day(page, 23)).toHaveAttribute("data-state", "ready");
  // Day 23 = Mt 9:35-11:1: its first range is Matthew 9:35-38, its own file.
  await expect.poll(async () => (await sources(page)).length, { timeout: 60_000 }).toBeGreaterThanOrEqual(2);
  const urls = await sources(page);
  expect(urls[0]).toMatch(/\.mp3\?from=58&to=58$/);
  expect(urls[1]).toMatch(/\.mp3\?from=35&to=38&place=[0-9a-f]{64}$/);
  // It plays: through the same Web Audio fade, the context running.
  await expect(role(page, "study-player-toggle")).toHaveAttribute("data-playing", "true");
  await expect(role(page, "study-audio")).toHaveAttribute("data-fade", "on");
  const context = await page.evaluate(
    () =>
      (window as unknown as { __presenterStudyFade?: { context: AudioContext } }).__presenterStudyFade?.context.state ??
      null,
  );
  expect(context).toBe("running");
  // The day that went on by itself is the one read last, also when day 22 is opened.
  const readLast = () => page.evaluate((key) => JSON.parse(localStorage.getItem(key) ?? "null"), READ_LAST);
  expect(await readLast()).toBe("evanjelia-chronologicky:23");
  // The move to day 23 is a history step: Back returns to day 22.
  await role(page, "study-player-close").tap();
  await expect(role(page, "study-player")).toHaveCount(0);
  await page.goBack();
  await expect(day(page, 22)).toHaveAttribute("data-state", "ready");
  expect(await readLast()).toBe("evanjelia-chronologicky:23");
  await finish(opened);
});

test("phone 390: the plan's last day stops at its end even with Pokračovať ďalším dňom on", async ({ browser }) => {
  const opened = await openStudy(browser, baseURL, PHONE_390, "/ui/study?view=plan&t=slk-seb&day=59", null);
  const { page } = opened;
  await expect(day(page, 59)).toHaveAttribute("data-state", "ready");
  await role(page, "plan-continue").tap();
  await expect(role(page, "plan-continue")).toBeChecked();
  await watchSources(page);
  // Every end of a recording (the 48 ms unlock clip, a data: URL, left out).
  await page.evaluate(() => {
    const state = { ended: 0 };
    (window as unknown as { __ended: { ended: number } }).__ended = state;
    const media = document.querySelector('[data-role="study-audio"]') as HTMLAudioElement;
    media.addEventListener("ended", () => {
      if (!media.src.startsWith("data:")) state.ended += 1;
    });
  });
  const ended = () => page.evaluate(() => (window as unknown as { __ended: { ended: number } }).__ended.ended);
  // Day 59 ends with 1 Kor 15:5-8 (from the SEB): its last verse, then nothing.
  await passages(page).nth(3).locator('[data-role="plan-verse"][data-verse="8"]').tap();
  await expect(role(page, "study-player")).toHaveAttribute("data-state", "ready");
  await expect.poll(ended, { timeout: 30_000 }).toBe(1);
  // Longer than one "preparing" poll (2 s): nothing goes on after the last day.
  await page.waitForTimeout(3_000);
  await expect(page).toHaveURL(/view=plan&.*day=59/);
  expect(await sources(page)).toHaveLength(1);
  await expect(role(page, "study-player")).toHaveAttribute("data-state", "ready");
  await expect(role(page, "study-player-toggle")).toHaveAttribute("data-playing", "false");
  expect(await ended()).toBe(1);
  await finish(opened);
});
