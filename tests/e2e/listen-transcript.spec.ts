import { test, expect, type Browser, type BrowserContextOptions, type Page } from "@playwright/test";
import { createHash } from "node:crypto";
import path from "node:path";
import {
  REPO_ROOT,
  PHONE_390,
  TABLET_1180,
  assertMinTapTarget,
  assertNoHorizontalOverflow,
  attachConsoleErrorCollector,
  deriveTestConfig,
  refreshDevData,
  startTestServer,
  stopServer,
  type ServerHandle,
} from "./support";
import { startFakeRecorder, type FakeRecorder } from "./fake-recorder";
import { startFakeSoniox, type FakeSoniox } from "./fake-soniox";
import { MIC, MICS, TEST_IFACE, fallSilent, speak } from "./test-mics";

// #852 C3-9 — the guest's live English transcript, end to end, against a
// scripted fake Soniox (tests/e2e/fake-soniox.ts; the real service is never
// reached). The test server dials the fake through PRESENTER_LISTEN_SONIOX_URL
// with the key `e2e-test-key-not-real`. A real browser switches the paid
// transcription on in Settings → Počúvanie → "Prepis mikrofónov" (switch, daily
// cap; the status endpoint reflects it), presses "Spustiť teraz", and a voiced
// tone plays into the first microphone as the guest: on /ui/interpreter (tablet, touch) the live tail shows the
// fixture's words and the closed sentence appears; the fake saw the Bearer key,
// the measured config and NO `api_key`. An outage of the fake shows the C-S7
// banner within 3 s and the words come back after it; scrolling the column up
// shows "▼ Naživo · N nové", a tap returns to the bottom. The fake must never
// receive a WebSocket ping. The no-key warning is pinned in
// settings-listen.spec.ts (its server has no key).

const KEY = "e2e-test-key-not-real";
/** The key of the program that reads the transcripts (#1163). */
const READER_KEY = "e2e-reader-key-not-real";
const FIXTURE = path.join(REPO_ROOT, "tests", "e2e", "fixtures", "listen", "soniox-basic.jsonl");
const FIRST_SENTENCE = "Turn with me to the book of James.";
const OUTAGE_BANNER = "Služba prepisu nedostupná — skúšam znova";

// Every test has a server and a fake of its own: which language a microphone
// speaks is remembered for the whole day, and they all speak into the same one.
let serverHandle: ServerHandle | undefined;
let baseURL: string;
let fake: FakeSoniox;
let recorder: FakeRecorder;

test.describe.configure({ timeout: 180_000 });

test.beforeAll(async ({}, testInfo) => {
  await refreshDevData(deriveTestConfig(testInfo).dbUrl);
});

test.beforeEach(async ({ request }, testInfo) => {
  const config = deriveTestConfig(testInfo);
  baseURL = config.baseURL;
  fake = await startFakeSoniox(FIXTURE);
  process.env.PRESENTER_LISTEN_SONIOX_URL = fake.url;
  process.env.PRESENTER_LISTEN_SONIOX_API_KEY = KEY;
  process.env.PRESENTER_LISTEN_DANTE_IFACE = TEST_IFACE;
  recorder = await startFakeRecorder();
  process.env.PRESENTER_RECORDER_URL = recorder.url;
  const hash = createHash("sha256").update(READER_KEY).digest("hex");
  process.env.PRESENTER_TRANSCRIPT_READERS = `clips:${hash}`;
  try {
    serverHandle = await startTestServer(config.port, config.dbUrl, config.oscPort);
  } finally {
    delete process.env.PRESENTER_LISTEN_SONIOX_URL;
    delete process.env.PRESENTER_LISTEN_SONIOX_API_KEY;
    delete process.env.PRESENTER_LISTEN_DANTE_IFACE;
    delete process.env.PRESENTER_RECORDER_URL;
    delete process.env.PRESENTER_TRANSCRIPT_READERS;
  }
  // the database is the file's: what the test before stored goes back
  expect((await request.put(url("/listen/session"), { data: { mode: "auto" } })).ok()).toBe(true);
  const off = { enabled: false, dailyCapMinutes: 240 };
  expect((await request.put(url("/listen/transcription"), { data: off })).ok()).toBe(true);
});

test.afterEach(async () => {
  await stopServer(serverHandle);
  serverHandle = undefined;
  await fake?.stop();
  await recorder?.stop();
});

function url(p: string): string {
  return new URL(p, baseURL).toString();
}

type Transcription = {
  keyConfigured: boolean;
  model: string;
  setting: { enabled: boolean; dailyCapMinutes: number };
  mode: string;
  mics: {
    micId: string;
    state: string;
    reason: string | null;
    spokenLanguage?: string | null;
    guest?: boolean;
  }[];
};

async function transcription(page: Page): Promise<Transcription> {
  const reply = await page.request.get(url("/listen/status"));
  expect(reply.ok()).toBe(true);
  return (await reply.json()).transcription;
}

async function openPage(
  browser: Browser,
  profile: BrowserContextOptions,
  route: string,
  errors: string[],
): Promise<Page> {
  const context = await browser.newContext({ ...profile, baseURL });
  const page = await context.newPage();
  attachConsoleErrorCollector(page, errors);
  await page.goto(route);
  await page.waitForSelector('body[data-wasm-ready="true"]', { timeout: 30_000 });
  return page;
}

test("the owner switches the guest transcription on in Settings", async ({ browser }) => {
  const errors: string[] = [];
  const page = await openPage(browser, { viewport: { width: 1400, height: 900 } }, "/ui/settings", errors);
  const section = page.locator('[data-role="listen-transcription"]');
  await expect(section).toBeVisible();
  const toggle = section.locator('[data-role="listen-transcription-toggle"]');
  await expect(toggle).toBeEnabled();
  await expect(toggle).not.toBeChecked();
  await expect(section.locator('[data-role="listen-transcription-line"]')).toContainText(
    "Prepis je vypnutý",
  );
  await expect(section.locator('[data-role="listen-transcription-key"]')).toHaveCount(0);

  await toggle.check();
  await expect.poll(async () => (await transcription(page)).setting.enabled).toBe(true);
  const cap = section.locator('[data-role="listen-transcription-cap"]');
  await cap.fill("30");
  await cap.press("Enter");
  await expect.poll(async () => (await transcription(page)).setting).toEqual({
    enabled: true,
    dailyCapMinutes: 30,
  });
  const status = await transcription(page);
  expect(status.keyConfigured).toBe(true);
  expect(status.model).toBe("stt-rt-v6");

  // #1043: nobody needs the transcript yet (no interpreter screen, no
  // operator's AI tips), so nothing runs and the line says why
  const line = section.locator('[data-role="listen-transcription-line"]');
  const state = section.locator('[data-role="listen-transcription-state"]');
  await expect(line).toContainText("Prepis nikto nepotrebuje (nevidno nahrávanie, ");
  await expect(state).toHaveAttribute("data-state", "off");
  // an interpreter screen opens: auto runs at every service (#852 T1), armed,
  // it connects on the first voiced frame; the three choices show today's mode
  const interpreter = await openPage(browser, TABLET_1180, "/ui/interpreter", errors);
  await expect(state).toHaveAttribute("data-state", "armed");
  await expect.poll(async () => (await transcription(page)).mics.map((m) => m.state)).toEqual(MICS.map(() => "armed"));
  await expect(line).toContainText("/ 30 min dnes");
  const auto = section.locator('[data-role="listen-session-auto"]');
  await expect(auto).toHaveAttribute("aria-pressed", "true");
  await section.locator('[data-role="listen-session-off"]').click();
  await expect(section.locator('[data-role="listen-session-off"]')).toHaveAttribute("data-state", "on");
  await expect(auto).toHaveAttribute("data-state", "off");
  expect((await transcription(page)).mode).toBe("off");
  await expect(line).toContainText("Prepis je dnes zastavený");
  await auto.click();
  await expect.poll(async () => (await transcription(page)).mode).toBe("auto");

  // a cap out of range is not sent: the field goes back to what is stored
  await cap.fill("5");
  await cap.press("Enter");
  await expect(cap).toHaveValue("30");
  expect((await transcription(page)).setting.dailyCapMinutes).toBe(30);

  // the same section fits a 360-390 px phone
  const phone = await openPage(browser, PHONE_390, "/ui/settings", errors);
  await expect(phone.locator('[data-role="listen-transcription"]')).toBeVisible();
  await expect(phone.locator('[data-role="listen-transcription-toggle"]')).toBeChecked();
  const fit = await phone.evaluate(async () => {
    await document.fonts.ready;
    const layout = document.querySelector(".settings-layout");
    if (!layout) throw new Error("no .settings-layout");
    return { scrollWidth: layout.scrollWidth, clientWidth: layout.clientWidth };
  });
  expect(fit.scrollWidth).toBeLessThanOrEqual(fit.clientWidth);

  await interpreter.context().close();
  await page.context().close();
  await phone.context().close();
  expect(errors).toEqual([]);
});

test("the interpreter reads the guest live, through an outage, and can look back", async ({ browser }) => {
  const errors: string[] = [];
  const setting = { enabled: true, dailyCapMinutes: 30 };
  const owner = await openPage(browser, { viewport: { width: 1400, height: 900 } }, "/ui/settings", errors);
  const switchedOff = { ...setting, enabled: false };
  expect((await owner.request.put(url("/listen/transcription"), { data: switchedOff })).ok()).toBe(true);
  const tablet = await openPage(browser, TABLET_1180, "/ui/interpreter", errors);
  const grid = tablet.locator('[data-role="interpreter-grid"]');
  // nothing runs while the switch is off: the tips keep the whole page
  await expect(grid).toHaveAttribute("data-transcript", "absent");
  expect((await owner.request.put(url("/listen/transcription"), { data: setting })).ok()).toBe(true);
  // auto runs at every service (#852 T1): armed, but with no words yet the
  // tips keep the whole page
  await expect
    .poll(async () => (await transcription(owner)).mics.map((m) => m.state))
    .toEqual(MICS.map(() => "armed"));
  await expect(grid).toHaveAttribute("data-transcript", "absent");

  await owner.locator('[data-role="listen-session-on"]').click();
  await expect.poll(async () => (await transcription(owner)).mode).toBe("on");
  const column = tablet.locator('[data-role="transcript"]');
  const sentences = column.locator('[data-role="transcript-sentence"]');
  await speak(owner.request, baseURL);
  try {
    // the live words first, then the closed sentence
    await expect(column.locator('[data-role="transcript-tail"] [data-partial]')).not.toBeEmpty();
    await expect(sentences.filter({ hasText: FIRST_SENTENCE }).first()).toBeVisible();
    await expect(grid).toHaveAttribute("data-transcript", "present");
    await expect(owner.locator('[data-role="listen-transcription-state"]')).toHaveAttribute(
      "data-state",
      "streaming",
    );

    // what Soniox was sent: the key in the header only, the measured config
    expect(fake.authorizations[0]).toBe(`Bearer ${KEY}`);
    expect(fake.userAgents[0]).toMatch(/^presenter-listen\//);
    const config = fake.configs[0];
    expect(config).toMatchObject({
      model: "stt-rt-v6",
      audio_format: "pcm_s16le",
      sample_rate: 16000,
      num_channels: 1,
      language_hints: ["sk", "en"],
      enable_language_identification: true,
    });
    expect(config).not.toHaveProperty("api_key");
    const terms = (config.context as { terms: string[] }).terms;
    expect(terms).toEqual(expect.arrayContaining(["Habakkuk", "James"]));

    // an outage: the banner within 3 s (C-S7), the words again after it
    await fake.kill();
    const banner = column.locator('[data-role="transcript-banner"]');
    // C-S7: the banner within 3 s — a delivery bound, read without back-off
    await expect
      .poll(async () => ((await banner.count()) > 0 ? banner.textContent() : null), {
        timeout: 3_000,
        intervals: [25],
      })
      .toBe(OUTAGE_BANNER);
    await fake.restart();
    const before = await sentences.count();
    // The session retries 1, 5, 20 s after the drop (listen-asr.md): the fake is
    // back before the 2nd retry, so recovery takes ≤ ~6 s, ≤ 26 s on a slow
    // runner that missed it — hence 40 s, not the config's expect timeout.
    await expect(banner).toHaveCount(0, { timeout: 40_000 });
    await expect.poll(async () => sentences.count(), { timeout: 40_000 }).toBeGreaterThan(before);

    // enough text to scroll: look back, new sentences are counted, a tap returns
    const list = column.locator('[data-role="transcript-list"]');
    // ~1.5 sentences per second of audio; the column holds ~17 one-line ones
    await expect
      .poll(async () => list.evaluate((el) => el.scrollHeight - el.clientHeight), { timeout: 30_000 })
      .toBeGreaterThan(200);
    await list.evaluate((el) => {
      el.scrollTop = 0;
    });
    const live = column.locator('[data-role="transcript-live"]');
    await expect(live).toBeVisible();
    await expect(live).toHaveText(/^▼ Naživo · [1-9]\d* nové$/);
    await live.tap();
    await expect(live).toHaveCount(0);
    await expect
      .poll(async () => list.evaluate((el) => el.scrollHeight - el.scrollTop - el.clientHeight))
      .toBeLessThanOrEqual(24);
    await assertNoHorizontalOverflow(tablet);

    // a phone: the transcript above the tips, nothing past the right edge
    const phone = await openPage(browser, PHONE_390, "/ui/interpreter", errors);
    await expect(phone.locator('[data-role="interpreter-grid"]')).toHaveAttribute(
      "data-transcript",
      "present",
    );
    await expect(phone.locator('[data-role="transcript-sentence"]').first()).toBeVisible();
    await assertNoHorizontalOverflow(phone);
    await phone.context().close();
  } finally {
    await fallSilent(owner.request, baseURL);
  }
  await owner.locator('[data-role="listen-session-off"]').click();
  await expect.poll(async () => (await transcription(owner)).mode).toBe("off");
  expect(fake.pings).toBe(0);
  await owner.context().close();
  await tablet.context().close();
  expect(errors).toEqual([]);
});

// #852 C5a (spec §8.2 / §8.4): ⏸ Pauza freezes the column while sentences
// keep arriving ("N nové"), ▶ jumps back; A+ grows every text and is kept per
// device; the verse on the wall is NOT shown (#1042, ROZHODNUTÉ 6.12.2026:
// the interpreter never sees the wall); the numbers and names of the last
// sentences show in their strip; the TV layout reads the same data without a
// single control.
test("the interpreter pauses, scales the text, never sees the wall and shows the numbers", async ({
  browser,
}) => {
  const errors: string[] = [];
  const owner = await openPage(browser, { viewport: { width: 1400, height: 900 } }, "/ui/settings", errors);
  const setting = { enabled: true, dailyCapMinutes: 30 };
  expect((await owner.request.put(url("/listen/transcription"), { data: setting })).ok()).toBe(true);
  expect((await owner.request.put(url("/listen/session"), { data: { mode: "on" } })).ok()).toBe(true);
  const tablet = await openPage(browser, TABLET_1180, "/ui/interpreter", errors);
  const column = tablet.locator('[data-role="transcript"]');
  const sentences = column.locator('[data-role="transcript-sentence"]');
  await speak(owner.request, baseURL);
  try {
    await expect.poll(async () => sentences.count(), { timeout: 40_000 }).toBeGreaterThan(3);

    // the numbers and names of the newest sentences (fixture: "the book of
    // James", "the twelve tribes")
    const numbers = tablet.locator('[data-role="interpreter-numbers-items"]');
    await expect(numbers).toContainText("James");
    await expect(numbers).toContainText("12");

    // ⏸ Pauza: the view stays, the new sentences are counted
    const pause = column.locator('[data-role="transcript-pause"]');
    await expect(pause).toHaveText("⏸ Pauza");
    await pause.tap();
    await expect(pause).toHaveAttribute("aria-pressed", "true");
    await expect(pause).toHaveText("▶ Naživo");
    const frozen = await sentences.count();
    const lastFrozen = await sentences.last().getAttribute("data-id");
    const live = column.locator('[data-role="transcript-live"]');
    await expect(live).toHaveText(/^▼ Naživo · ([2-9]|\d{2,}) nové$/, { timeout: 30_000 });
    expect(await sentences.count()).toBe(frozen);
    expect(await sentences.last().getAttribute("data-id")).toBe(lastFrozen);
    // listening never stopped
    expect((await transcription(owner)).mics.map((m) => m.state)).toContain("streaming");

    // ▶ jumps back to the live end
    await pause.tap();
    await expect(pause).toHaveAttribute("aria-pressed", "false");
    await expect(live).toHaveCount(0);
    await expect.poll(async () => sentences.count()).toBeGreaterThan(frozen);
    const list = column.locator('[data-role="transcript-list"]');
    await expect
      .poll(async () => list.evaluate((el) => el.scrollHeight - el.scrollTop - el.clientHeight))
      .toBeLessThanOrEqual(24);

    // A+ grows the text; the choice survives a reload (per device)
    const fontPx = async () =>
      sentences.first().evaluate((el) => parseFloat(getComputedStyle(el).fontSize));
    const before = await fontPx();
    await tablet.locator('[data-role="interpreter-text-larger"]').tap();
    await expect.poll(fontPx).toBeGreaterThan(before);
    const larger = await fontPx();
    await tablet.reload();
    await tablet.waitForSelector('body[data-wasm-ready="true"]', { timeout: 30_000 });
    await expect(tablet.locator('[data-role="interpreter"]')).toHaveAttribute("data-scale", "1.15");
    await expect.poll(fontPx).toBe(larger);
    await tablet.locator('[data-role="interpreter-text-smaller"]').tap();
    await expect.poll(fontPx).toBe(before);

    // the verse on the wall never reaches the interpreter (#1042)
    const wallText = "Ale v tomto všetkom slávne víťazíme skrze toho, ktorý si nás zamiloval.";
    const shown = await owner.request.post(url("/bible/trigger-slide"), {
      data: { mainText: wallText, mainReference: "Rimanom 8:37 (SEB)" },
    });
    expect(shown.ok()).toBe(true);
    await expect
      .poll(async () => JSON.stringify(await (await owner.request.get(url("/bible/active-slide"))).json()))
      .toContain(wallText);
    await tablet.waitForTimeout(500);
    await expect(tablet.locator("body")).not.toContainText(wallText);
    await expect(tablet.locator("body")).not.toContainText("Rimanom 8:37");
    await assertNoHorizontalOverflow(tablet);
    const controls = tablet.locator(
      '[data-role="transcript-pause"], [data-role="interpreter-text-larger"], [data-role="interpreter-text-smaller"]',
    );
    await assertMinTapTarget(controls, 44);

    // portrait: tips on top, transcript, the numbers at the bottom
    await tablet.setViewportSize({ width: 820, height: 1180 });
    const tipsBox = await tablet.locator('[data-role="interpreter-tips"]').boundingBox();
    const columnBox = await column.boundingBox();
    const numbersBox = await tablet.locator('[data-role="interpreter-numbers"]').boundingBox();
    expect(tipsBox && columnBox && numbersBox).toBeTruthy();
    if (tipsBox && columnBox && numbersBox) {
      expect(tipsBox.y).toBeLessThan(columnBox.y);
      expect(columnBox.y + columnBox.height).toBeLessThanOrEqual(numbersBox.y + 1);
    }
    await assertNoHorizontalOverflow(tablet);
    // the tips fold into a strip there, and unfold again
    const fold = tablet.locator('[data-role="interpreter-tips-collapse"]');
    await assertMinTapTarget(fold.or(controls), 44);
    const tipsArea = tablet.locator('[data-role="interpreter-tips"]');
    const openHeight = (await tipsArea.boundingBox())?.height ?? 0;
    await fold.tap();
    await expect(tipsArea).toHaveAttribute("data-collapsed", "true");
    await expect
      .poll(async () => (await tipsArea.boundingBox())?.height ?? 0)
      .toBeLessThan(openHeight);
    await fold.tap();
    await expect(tipsArea).toHaveAttribute("data-collapsed", "false");

    // the TV reads the same: sentences, the verse, no control at all
    const tv = await openPage(browser, { viewport: { width: 1920, height: 1080 } }, "/ui/interpreter?layout=tv", errors);
    await expect(tv.locator('[data-role="interpreter-tv-sentence"]').first()).toBeVisible();
    await expect(tv.locator("body")).not.toContainText(wallText);
    await expect(tv.locator('[data-role="interpreter"] button')).toHaveCount(0);
    await tv.context().close();

    expect((await owner.request.post(url("/bible/clear"), { data: {} })).ok()).toBe(true);
  } finally {
    await fallSilent(owner.request, baseURL);
  }
  expect((await owner.request.put(url("/listen/session"), { data: { mode: "off" } })).ok()).toBe(true);
  await owner.context().close();
  await tablet.context().close();
  expect(errors).toEqual([]);
});

/** The ids of `mic`'s sentences in the snapshot a new `/listen/ws` reader gets. */
async function hubSentenceIds(page: Page, mic: string): Promise<number[]> {
  return page.evaluate(
    (mic) =>
      new Promise<number[]>((resolve, reject) => {
        const socket = new WebSocket(`ws://${location.host}/listen/ws`);
        let settled = false;
        const fail = (why: string) => {
          if (settled) return;
          settled = true;
          socket.close();
          reject(new Error(`/listen/ws ${why} before its snapshot`));
        };
        const timer = setTimeout(() => fail("sent nothing for 5 s"), 5_000);
        socket.onmessage = (event) => {
          const message = JSON.parse(String(event.data));
          if (message.type !== "snapshot" || settled) return;
          settled = true;
          clearTimeout(timer);
          socket.close();
          const sentences: { id: number; micId: string }[] = message.snapshot.sentences;
          resolve(sentences.filter((s) => s.micId === mic).map((s) => s.id));
        };
        socket.onerror = () => fail("failed");
        socket.onclose = () => fail("closed");
      }),
    mic,
  );
}

// #1031 (owner, PP service 2.12.2026): the column shows ONLY a mic whose
// speaker speaks a foreign language — the mic decides, never a sentence's own
// tag. Soniox tags some of the Slovak interpreter's words `en` (here: every
// capitalised word, so each sentence STARTS `en`); those sentences reach the
// hub but never the column. Once
// the same mic is known to speak a foreign language, its text — the earlier
// sentences too — shows.
test("the interpreter's column shows only a mic that speaks a foreign language", async ({
  browser,
}) => {
  const errors: string[] = [];
  const owner = await openPage(browser, { viewport: { width: 1400, height: 900 } }, "/ui/settings", errors);
  fake.tag = (text) => (/^\s*[A-Z]/.test(text) ? "en" : "sk");
  const setting = { enabled: true, dailyCapMinutes: 30 };
  expect((await owner.request.put(url("/listen/transcription"), { data: setting })).ok()).toBe(true);
  expect((await owner.request.put(url("/listen/session"), { data: { mode: "on" } })).ok()).toBe(true);
  const tablet = await openPage(browser, TABLET_1180, "/ui/interpreter", errors);
  const grid = tablet.locator('[data-role="interpreter-grid"]');
  const sentences = tablet.locator('[data-role="transcript"] [data-role="transcript-sentence"]');
  const spoken = async () =>
    (await transcription(owner)).mics.find((m) => m.micId === MIC)?.spokenLanguage ?? null;
  await speak(owner.request, baseURL);
  try {
    // its transcript makes the mic Slovak, and the sentences go on
    await expect.poll(spoken, { timeout: 40_000 }).toBe("slovak");
    await expect
      .poll(async () => (await hubSentenceIds(tablet, MIC)).length, { timeout: 40_000 })
      .toBeGreaterThan(2);
    const hidden = await hubSentenceIds(tablet, MIC);
    // the sentences start with an `en`-tagged word, the mic is Slovak: none shows
    await expect(sentences).toHaveCount(0);
    await expect(grid).toHaveAttribute("data-transcript", "absent");
    // still none while more of them arrive
    const seen = hidden.length;
    await expect
      .poll(async () => (await hubSentenceIds(tablet, MIC)).length, { timeout: 20_000 })
      .toBeGreaterThan(seen);
    await expect(sentences).toHaveCount(0);

    // the speaker on this mic turns out to speak English
    fake.tag = () => "en";
    await expect.poll(spoken, { timeout: 30_000 }).toBe("foreign");
    await expect(grid).toHaveAttribute("data-transcript", "present");
    await expect(sentences.filter({ hasText: FIRST_SENTENCE }).first()).toBeVisible();
    // its earlier sentences show too, newest at the bottom
    const earliest = tablet.locator(`[data-role="transcript-sentence"][data-id="${hidden[0]}"]`);
    await expect(earliest).toHaveCount(1);
  } finally {
    await fallSilent(owner.request, baseURL);
  }
  expect((await owner.request.put(url("/listen/session"), { data: { mode: "off" } })).ok()).toBe(true);
  await owner.context().close();
  await tablet.context().close();
  expect(errors).toEqual([]);
});

/** The mic's sentences in the hub's snapshot: id, text and language tag. */
async function hubSentences(page: Page, mic: string): Promise<{ id: number; text: string; language: string | null }[]> {
  return page.evaluate(
    (mic) =>
      new Promise<{ id: number; text: string; language: string | null }[]>((resolve, reject) => {
        const socket = new WebSocket(`ws://${location.host}/listen/ws`);
        const timer = setTimeout(() => {
          socket.close();
          reject(new Error("/listen/ws sent no snapshot for 5 s"));
        }, 5_000);
        socket.onmessage = (event) => {
          const message = JSON.parse(String(event.data));
          if (message.type !== "snapshot") return;
          clearTimeout(timer);
          socket.close();
          const sentences: {
            id: number;
            micId: string;
            text: string;
            language: string | null;
          }[] = message.snapshot.sentences;
          resolve(
            sentences.filter((s) => s.micId === mic).map((s) => ({ id: s.id, text: s.text, language: s.language })),
          );
        };
        socket.onerror = () => {
          clearTimeout(timer);
          reject(new Error("/listen/ws failed before its snapshot"));
        };
      }),
    mic,
  );
}

// #1031 round 2 (2.12.2026 data): the server chooses ONE guest mic — foreign
// for a long, settled stretch — and the column then follows only that mic and
// hides its sentences tagged Slovak (the interpreter heard on the guest's
// handheld).
test("once the guest's mic is chosen, its Slovak-tagged sentences stay hidden", async ({ browser }) => {
  test.setTimeout(300_000);
  const errors: string[] = [];
  const owner = await openPage(browser, { viewport: { width: 1400, height: 900 } }, "/ui/settings", errors);
  const setting = { enabled: true, dailyCapMinutes: 30 };
  expect((await owner.request.put(url("/listen/transcription"), { data: setting })).ok()).toBe(true);
  expect((await owner.request.put(url("/listen/session"), { data: { mode: "on" } })).ok()).toBe(true);
  const tablet = await openPage(browser, TABLET_1180, "/ui/interpreter", errors);
  const sentences = tablet.locator('[data-role="transcript"] [data-role="transcript-sentence"]');
  const chosen = async () => (await transcription(owner)).mics.find((m) => m.micId === MIC)?.guest ?? null;
  await speak(owner.request, baseURL);
  try {
    // English all along: shown at once by the per-mic rule, not yet chosen
    await expect(sentences.filter({ hasText: FIRST_SENTENCE }).first()).toBeVisible({ timeout: 40_000 });
    expect(await chosen()).toBe(false);
    // a settled minute of streaming English makes it the guest's mic
    await expect.poll(chosen, { timeout: 150_000, intervals: [2_000] }).toBe(true);

    // the interpreter now bleeds into it: "He wrote to the twelve tribes." is Slovak
    fake.tag = (text) => (/^\s*(He|wrote|twelve|tribes)\b/.test(text) ? "sk" : "en");
    const bleed = async () =>
      (await hubSentences(tablet, MIC)).filter((s) => s.language === "sk").map((s) => s.id);
    await expect.poll(async () => (await bleed()).length, { timeout: 30_000 }).toBeGreaterThan(1);
    const after = Math.max(...(await bleed()));
    // the guest's own sentences go on showing, newer than the bleed
    await expect
      .poll(
        async () =>
          Math.max(...(await sentences.evaluateAll((els) => els.map((el) => Number(el.getAttribute("data-id")))))),
        {
          timeout: 30_000,
        },
      )
      .toBeGreaterThan(after);
    for (const id of await bleed()) {
      await expect(tablet.locator(`[data-role="transcript-sentence"][data-id="${id}"]`)).toHaveCount(0);
    }
    // the bleed never turned the mic Slovak: it stays the guest's
    expect(await chosen()).toBe(true);
  } finally {
    await fallSilent(owner.request, baseURL);
  }
  expect((await owner.request.put(url("/listen/session"), { data: { mode: "off" } })).ok()).toBe(true);
  await owner.context().close();
  await tablet.context().close();
  expect(errors).toEqual([]);
});

// #1031 round 3 (replay on dev 15.12.2026, ROZHODNUTÉ option A): before a
// guest mic is chosen (or after the choice let go) the interpreter's Slovak
// heard on the guest's foreign-speaking handheld must not reach the column —
// neither as a closed Slovak-tagged sentence nor appended to the guest's
// English tail. The fake tags " Grace" Slovak: it arrives as the partial
// after "He wrote to the twelve tribes." and then opens "Grace and peace to
// you.", a Slovak-tagged sentence.
test("without a chosen guest no Slovak word reaches the column or its tail", async ({ browser }) => {
  const errors: string[] = [];
  const owner = await openPage(browser, { viewport: { width: 1400, height: 900 } }, "/ui/settings", errors);
  fake.tag = (text) => (/^\s*Grace\b/.test(text) ? "sk" : "en");
  const setting = { enabled: true, dailyCapMinutes: 30 };
  expect((await owner.request.put(url("/listen/transcription"), { data: setting })).ok()).toBe(true);
  expect((await owner.request.put(url("/listen/session"), { data: { mode: "on" } })).ok()).toBe(true);
  const tablet = await openPage(browser, TABLET_1180, "/ui/interpreter", errors);
  // every text the tail ever shows, recorded in the page
  await tablet.evaluate(() => {
    const seen: string[] = [];
    (window as unknown as { __tailTexts: string[] }).__tailTexts = seen;
    new MutationObserver(() => {
      const tail = document.querySelector('[data-role="transcript"] [data-role="transcript-tail"]');
      const text = tail?.textContent ?? "";
      if (text && seen[seen.length - 1] !== text) seen.push(text);
    }).observe(document.body, { subtree: true, childList: true, characterData: true });
  });
  const sentences = tablet.locator('[data-role="transcript"] [data-role="transcript-sentence"]');
  const chosen = async () => (await transcription(owner)).mics.find((m) => m.micId === MIC)?.guest ?? null;
  const tailTexts = () => tablet.evaluate(() => (window as unknown as { __tailTexts: string[] }).__tailTexts);
  await speak(owner.request, baseURL);
  try {
    // the guest's English shows by the per-mic rule, no guest chosen yet
    await expect(sentences.filter({ hasText: "He wrote to the twelve tribes." }).first()).toBeVisible({
      timeout: 40_000,
    });
    expect(await chosen()).toBe(false);
    // several loops of the fixture: the Slovak-tagged sentence reached the hub
    await expect
      .poll(
        async () =>
          (await hubSentences(tablet, MIC)).filter((s) => s.language === "sk" && s.text.startsWith("Grace"))
            .length,
        { timeout: 30_000 },
      )
      .toBeGreaterThan(1);
    // ...but never the column, and never the tail after the English
    await expect(sentences.filter({ hasText: "Grace" })).toHaveCount(0);
    const texts = await tailTexts();
    expect(texts.some((t) => t.includes("tribes."))).toBe(true);
    expect(texts.filter((t) => t.includes("Grace"))).toEqual([]);
    // all of it under the no-guest rule (the choice needs ~60 s of settled streaming)
    expect(await chosen()).toBe(false);
  } finally {
    await fallSilent(owner.request, baseURL);
  }
  expect((await owner.request.put(url("/listen/session"), { data: { mode: "off" } })).ok()).toBe(true);
  await owner.context().close();
  await tablet.context().close();
  expect(errors).toEqual([]);
});

type SpokenDay = {
  date: string;
  sentences: {
    micId: string;
    language: string | null;
    text: string;
    words: { text: string; startMs: number; endMs: number }[];
  }[];
};

// #1163 (owner 27.12.2026: "aby ked sa nahrava tak aby robil vzdy prepis"): no
// interpreter screen and no AI tips, only the recording. The operator reads why
// it runs, and the program that cuts clips gets each word with its clock time.
test("a recorded service is transcribed with nobody watching, and a program reads it with its key", async ({
  browser,
}) => {
  const errors: string[] = [];
  const operator = await openPage(browser, { viewport: { width: 1400, height: 900 } }, "/ui/operator/bible", errors);
  const setting = { enabled: true, dailyCapMinutes: 30 };
  expect((await operator.request.put(url("/listen/transcription"), { data: setting })).ok()).toBe(true);
  const states = async () => (await transcription(operator)).mics.map((m) => m.state);
  const line = operator.locator('[data-role="console-ai-tips-line"]');
  await expect(line).toContainText("Prepis teraz nebeží");
  await expect.poll(states).toEqual(MICS.map(() => "off"));

  recorder.recording = true;
  await expect(line).toContainText("Prepis teraz beží, lebo sa nahráva.");
  await expect.poll(states).toEqual(MICS.map(() => "armed"));
  const tips = await operator.request.get(url("/bible/suggestions/tips"));
  const { day, recording } = (await tips.json()) as { day: string; recording: boolean };
  expect(recording).toBe(true);

  const read = (key?: string) =>
    operator.request.get(url(`/listen/transcripts/${day}`), {
      headers: key ? { authorization: `Bearer ${key}` } : {},
    });
  const began = Date.now();
  await speak(operator.request, baseURL);
  let heard: SpokenDay["sentences"] = [];
  try {
    await expect
      .poll(
        async () => {
          const reply = await read(READER_KEY);
          expect(reply.status()).toBe(200);
          const said = ((await reply.json()) as SpokenDay).sentences;
          // the database is the file's: the tests before this one spoke too
          heard = said.filter((sentence) => (sentence.words[0]?.startMs ?? 0) > began - 2_000);
          return heard.map((sentence) => sentence.text);
        },
        { timeout: 40_000 },
      )
      .toContain(FIRST_SENTENCE);
  } finally {
    await fallSilent(operator.request, baseURL);
  }
  const ended = Date.now();
  const first = heard.find((sentence) => sentence.text === FIRST_SENTENCE);
  expect(first).toMatchObject({ micId: MIC, language: "en" });
  const words = first?.words ?? [];
  expect(words.map((word) => word.text).join(" ")).toBe(FIRST_SENTENCE);
  for (const [n, word] of words.entries()) {
    expect(word.endMs).toBeGreaterThanOrEqual(word.startMs);
    expect(word.startMs).toBeGreaterThanOrEqual(words[n - 1]?.startMs ?? began - 2_000);
    expect(word.endMs).toBeLessThanOrEqual(ended + 500);
  }
  expect((await read()).status()).toBe(401);
  expect((await read("another key")).status()).toBe(401);

  // the recording ends, and so does the transcription
  recorder.recording = false;
  await expect(line).toContainText("Prepis teraz nebeží");
  await expect.poll(states).toEqual(MICS.map(() => "off"));
  await operator.context().close();
  expect(errors).toEqual([]);
});
