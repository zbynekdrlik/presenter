import { test, expect, type Browser, type BrowserContextOptions, type Page } from "@playwright/test";
import { spawn, type ChildProcess } from "node:child_process";
import { once } from "node:events";
import path from "node:path";
import {
  REPO_ROOT,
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
import { startFakeSoniox, type FakeSoniox } from "./fake-soniox";
import { watchWallRequests } from "./study-support";

// #1042 (owner 6.12.2026, mockup v1 @47aeea92): the interpreter's screen
// shows the Bible places the GUEST names — while he is still speaking — with
// a history, the translation he named, and a reader of the interpreter's
// OWN in the right column that the wall never drives. A scripted fake
// Soniox (tests/e2e/fake-soniox.ts) plays `soniox-places.jsonl` in a loop:
// "Luke chapter 24, from verse 38, I'm reading from the NIV." / "Mark
// 10:45" / "John 3:16 in the King James" (the E2E main translation, the
// Milosť sample, has only the four gospels: a place it lacks is dropped). The real VBAN sender plays a
// voiced tone as the guest's mic (configured `en`: its speaker is foreign).
//
// Latency (the owner's "extremely low latency"): from the moment the fake
// SENT the words "…verse 38" (still an open sentence) to the place on the
// tablet, polled every 25 ms — budget 1 s.

const KEY = "e2e-test-key-not-real";
const GUEST_STREAM = "E2E_GUEST";
const GUEST = {
  id: "guest",
  name: "Hosť (test)",
  streamName: GUEST_STREAM,
  senderIp: null,
  channel: "left",
  language: "en",
  role: "guest",
};
const FIXTURE = path.join(REPO_ROOT, "tests", "e2e", "fixtures", "listen", "soniox-places.jsonl");
const LATENCY_BUDGET_MS = 1_000;

let serverHandle: ServerHandle | undefined;
let baseURL: string;
let fake: FakeSoniox;

test.describe.configure({ timeout: 240_000 });

test.beforeAll(async ({}, testInfo) => {
  const config = deriveTestConfig(testInfo);
  baseURL = config.baseURL;
  await refreshDevData(config.dbUrl);
  fake = await startFakeSoniox(FIXTURE);
  process.env.PRESENTER_LISTEN_SONIOX_URL = fake.url;
  process.env.PRESENTER_LISTEN_SONIOX_API_KEY = KEY;
  try {
    serverHandle = await startTestServer(config.port, config.dbUrl, config.oscPort);
  } finally {
    delete process.env.PRESENTER_LISTEN_SONIOX_URL;
    delete process.env.PRESENTER_LISTEN_SONIOX_API_KEY;
  }
});

test.afterAll(async () => {
  await stopServer(serverHandle);
  serverHandle = undefined;
  await fake?.stop();
});

function url(p: string): string {
  return new URL(p, baseURL).toString();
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

async function vbanPort(page: Page): Promise<number> {
  let port = 0;
  await expect
    .poll(async () => {
      const reply = await page.request.get(url("/listen/status"));
      const localAddr: string = (await reply.json()).socket.localAddr ?? "";
      port = Number(localAddr.split(":").pop());
      return port;
    })
    .toBeGreaterThan(0);
  return port;
}

function startSender(port: number, seconds: number): ChildProcess {
  return spawn(
    "python3",
    [
      path.join(REPO_ROOT, "scripts", "dev", "listen", "vban_send.py"),
      "--to",
      `127.0.0.1:${port}`,
      "--stream",
      GUEST_STREAM,
      "--seconds",
      String(seconds),
      "--amplitude",
      "0.5",
    ],
    { stdio: "inherit" },
  );
}

async function stopSender(sender: ChildProcess): Promise<void> {
  if (sender.exitCode !== null || sender.signalCode !== null) return;
  sender.kill("SIGTERM");
  await once(sender, "exit");
}

const sleep = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

test("the interpreter sees the guest's places at once and reads them on his own", async ({ browser }) => {
  const errors: string[] = [];
  const owner = await openPage(browser, { viewport: { width: 1400, height: 900 } }, "/ui/settings", errors);
  expect((await owner.request.put(url("/listen/mics"), { data: [GUEST] })).ok()).toBe(true);
  const setting = { enabled: true, guestMic: "guest", dailyCapMinutes: 30 };
  expect((await owner.request.put(url("/listen/transcription"), { data: setting })).ok()).toBe(true);
  expect((await owner.request.put(url("/listen/session"), { data: { mode: "on" } })).ok()).toBe(true);
  const tablet = await openPage(browser, TABLET_1180, "/ui/interpreter", errors);
  const wallRequests = watchWallRequests(tablet);
  const places = tablet.locator('[data-role="interpreter-place"]');
  const luke = places.filter({ has: tablet.locator('[data-role="interpreter-place-label"]', { hasText: /24:38$/ }) });
  const sentBefore = fake.sent.length;
  const sender = startSender(await vbanPort(owner), 220);
  try {
    // LATENCY: the words "… verse 38" were sent (the sentence still open)
    // → the place on the tablet, polled every 25 ms.
    let seenAt = 0;
    const deadline = Date.now() + 60_000;
    while (Date.now() < deadline) {
      if ((await luke.count()) > 0) {
        seenAt = Date.now();
        break;
      }
      await sleep(25);
    }
    expect(seenAt, "the guest's place reached the tablet").toBeGreaterThan(0);
    const said = fake.sent.slice(sentBefore).find((s) => / 38\b/.test(s.text));
    expect(said, "the fake sent the reference").toBeTruthy();
    const latency = seenAt - (said?.at ?? 0);
    console.log(`[#1042] guest said "verse 38" → place on the tablet: ${latency} ms`);
    expect(latency).toBeLessThanOrEqual(LATENCY_BUDGET_MS);

    // the translation he named rides on the place
    await expect(luke.first().locator('[data-role="interpreter-place-translation"]')).toHaveText("NIV", {
      timeout: 20_000,
    });
    // a history: three places, newest on top, each with its translation (or none)
    await expect.poll(async () => places.count(), { timeout: 30_000 }).toBeGreaterThanOrEqual(3);
    const mark = places.filter({ has: tablet.locator('[data-role="interpreter-place-label"]', { hasText: /10:45$/ }) });
    const john = places.filter({ has: tablet.locator('[data-role="interpreter-place-label"]', { hasText: /3:16$/ }) });
    await expect(mark.locator('[data-role="interpreter-place-no-translation"]')).toHaveText("preklad nepovedal");
    await expect(john.locator('[data-role="interpreter-place-translation"]')).toHaveText("KJV");
    await expect(places.first().locator('[data-role="interpreter-place-when"]')).toHaveText("teraz");
    await assertMinTapTarget(tablet.locator('[data-role="interpreter-place-read"]'), 44);
    await assertNoHorizontalOverflow(tablet);

    // mockup v1 screen 1: in the transcript the words that named each place
    // are underlined (teal), the rest of the sentence stays plain
    const underlined = tablet.locator('[data-role="transcript"] [data-role="transcript-place"]');
    await expect
      .poll(async () => underlined.allTextContents(), { timeout: 20_000 })
      .toEqual(expect.arrayContaining(["Luke chapter 24, from verse 38", "Mark 10:45", "John 3:16"]));
    const turn = tablet.locator('[data-role="transcript-sentence"]', { hasText: "Turn with me to" }).first();
    await expect(turn.locator('[data-role="transcript-place"]')).toHaveText("Luke chapter 24, from verse 38");
    await expect(turn).toContainText("Turn with me to Luke chapter 24, from verse 38, I'm reading from the NIV.");
    const look = await underlined.first().evaluate((el) => {
      const style = getComputedStyle(el);
      return { shadow: style.boxShadow, background: style.backgroundColor };
    });
    expect(look.shadow).toContain("rgb(45, 212, 191)");
    expect(look.background).toBe("rgba(0, 0, 0, 0)");
    // a sentence naming no place has no mark (wait until it is there)
    const peace = tablet.locator('[data-role="transcript-sentence"]', { hasText: "peace be with you" }).first();
    await expect(peace).toBeVisible({ timeout: 20_000 });
    await expect(peace.locator("mark")).toHaveCount(0);

    // HIS reader: Luke 24 in the main translation, the cited verse marked and in view
    await luke.first().locator('[data-role="interpreter-place-read"]').tap();
    const reader = tablet.locator('[data-role="interpreter-reader"]');
    const text = reader.locator('[data-role="interpreter-reader-text"]');
    await expect(reader.locator('[data-role="interpreter-reader-own"]')).toContainText(
      "Len pre teba · na stene sa nič nemení",
    );
    await expect(text).toHaveAttribute("data-state", "ready");
    await expect(text).toHaveAttribute("data-loaded-for", /:LUK\.24$/);
    await expect(reader.locator('[data-role="interpreter-reader-subtitle"]')).toContainText("citované 38");
    const cited = text.locator('[data-verse="38"]');
    await expect(cited).toHaveAttribute("data-cited", "true");
    await expect(text.locator('[data-verse="37"]')).toHaveAttribute("data-cited", "false");
    // the whole chapter is there, not one verse
    expect(await text.locator('[data-role="interpreter-reader-verse"]').count()).toBeGreaterThan(40);
    await expect
      .poll(async () => {
        const box = await text.boundingBox();
        const verse = await cited.boundingBox();
        return Boolean(box && verse && verse.y >= box.y - 1 && verse.y < box.y + box.height / 2);
      })
      .toBe(true);
    await expect(tablet.locator('[data-role="interpreter-places"]')).toBeHidden();

    // the wall changes: his reading does not
    const shown = await owner.request.post(url("/bible/trigger-slide"), {
      data: { mainText: "Lebo tak Boh miloval svet.", mainReference: "Ján 3:16 (SEB)" },
    });
    expect(shown.ok()).toBe(true);
    // the wall really changed (the server says so) before the absence is read
    await expect
      .poll(async () => JSON.stringify(await (await owner.request.get(url("/bible/active-slide"))).json()))
      .toContain("Lebo tak Boh miloval svet.");
    await sleep(500);
    await expect(text).toHaveAttribute("data-loaded-for", /:LUK\.24$/);
    await expect(tablet.locator("body")).not.toContainText("Lebo tak Boh miloval svet.");

    // ▶ walks on across the book bound, ◀ back
    await reader.locator('[data-role="interpreter-reader-next"]').tap();
    await expect(text).toHaveAttribute("data-loaded-for", /:JHN\.1$/);
    await expect(text).toHaveAttribute("data-state", "ready");
    await reader.locator('[data-role="interpreter-reader-prev"]').tap();
    await expect(text).toHaveAttribute("data-loaded-for", /:LUK\.24$/);
    // his own translation: the KJV, for him only
    await reader.locator('[data-role="interpreter-reader-translation"][data-code="eng-kjv"]').tap();
    await expect(text).toHaveAttribute("data-loaded-for", "eng-kjv:LUK.24");
    await expect(text).toHaveAttribute("data-state", "ready");
    await expect(
      reader.locator('[data-role="interpreter-reader-translation"][data-code="eng-kjv"]'),
    ).toHaveAttribute("aria-pressed", "true");

    // the guest names another place meanwhile: a bar, never a jump
    const banner = reader.locator('[data-role="interpreter-reader-new"]');
    await expect(banner).toBeVisible({ timeout: 30_000 });
    await expect(text).toHaveAttribute("data-loaded-for", "eng-kjv:LUK.24");
    const named = (await banner.locator("b").textContent()) ?? "";
    await banner.locator('[data-role="interpreter-reader-new-open"]').tap();
    await expect(text).not.toHaveAttribute("data-loaded-for", /:LUK\.24$/);
    await expect(reader.locator('[data-role="interpreter-reader-title"]')).toContainText(
      named.replace(/:.*$/, "").trim(),
    );

    // ‹ Miesta: the list again; the place he read last says "Späť"
    await reader.locator('[data-role="interpreter-reader-back"]').tap();
    await expect(reader).toHaveCount(0);
    await expect(places.first()).toBeVisible();
    const reading = tablet.locator('[data-role="interpreter-place"][data-state="reading"]');
    await expect(reading).toHaveCount(1);
    await expect(reading.locator('[data-role="interpreter-place-read"]')).toHaveText("Späť");
    await reading.locator('[data-role="interpreter-place-read"]').tap();
    await expect(tablet.locator('[data-role="interpreter-reader-text"]')).toHaveAttribute("data-state", "ready");
    await tablet.locator('[data-role="interpreter-reader-back"]').tap();

    // the TV reads the same places, no control at all
    const tv = await openPage(browser, { viewport: { width: 1920, height: 1080 } }, "/ui/interpreter?layout=tv", errors);
    await expect(tv.locator('[data-role="interpreter-place"]').first()).toBeVisible({ timeout: 20_000 });
    await expect(tv.locator('[data-role="interpreter"] button')).toHaveCount(0);
    await tv.context().close();

    // nothing on the interpreter's page ever touched the wall
    expect(wallRequests).toEqual([]);
  } finally {
    await stopSender(sender);
  }
  expect((await owner.request.put(url("/listen/session"), { data: { mode: "off" } })).ok()).toBe(true);
  expect((await owner.request.post(url("/bible/clear"), { data: {} })).ok()).toBe(true);
  await owner.context().close();
  await tablet.context().close();
  expect(errors).toEqual([]);
});
