import { test, expect, type Page } from "@playwright/test";
import { mkdtempSync, readdirSync, readFileSync, rmSync } from "node:fs";
import os from "node:os";
import path from "node:path";
import {
  attachConsoleErrorCollector,
  deriveTestConfig,
  refreshDevData,
  startTestServer,
  stopServer,
  type ServerHandle,
  openView,
} from "./support";
import { MIC, MICS, TEST_IFACE, fallSilent, speak } from "./test-mics";

// #852 C1b, #933 — Settings → "Počúvanie": the four microphones, the channels
// "mic 1" … "mic 4" of Presenter's own Dante device. The card only shows them: what
// feeds a channel is Dante patching. This server has the test device, so a 1 kHz tone
// plays into the first microphone: its row shows the health, the recorder is switched
// on for today and off again and the WAV is read back from this file's temp folder.
// One test fails the status poll twice and sees the card show nothing instead of stale
// numbers; one hides the operator's Settings panel (mounted under display: none) and
// sees it fetch nothing and open again without the status it held. A box without the
// device: settings-listen-dante.spec.ts.

let serverHandle: ServerHandle | undefined;
let baseURL: string;
let recordings: string | undefined;

test.describe.configure({ timeout: 120_000 });

test.beforeAll(async ({}, testInfo) => {
  const config = deriveTestConfig(testInfo);
  baseURL = config.baseURL;
  await refreshDevData(config.dbUrl);
  recordings = mkdtempSync(path.join(os.tmpdir(), "presenter-recordings-"));
  process.env.PRESENTER_LISTEN_RECORDINGS_DIR = recordings;
  process.env.PRESENTER_LISTEN_DANTE_IFACE = TEST_IFACE;
  try {
    serverHandle = await startTestServer(config.port, config.dbUrl, config.oscPort);
  } finally {
    delete process.env.PRESENTER_LISTEN_RECORDINGS_DIR;
    delete process.env.PRESENTER_LISTEN_DANTE_IFACE;
  }
});

test.afterAll(async () => {
  await stopServer(serverHandle);
  serverHandle = undefined;
  if (recordings) rmSync(recordings, { recursive: true, force: true });
});

test.beforeEach(async ({ request }) => {
  expect((await request.put(url("/listen/recorder"), { data: { enabled: false } })).ok()).toBe(true);
});

function url(p: string): string {
  return new URL(p, baseURL).toString();
}

async function openSettings(page: Page): Promise<void> {
  await page.goto(url("/ui/settings"));
  await page.waitForSelector('body[data-wasm-ready="true"]', { timeout: 30_000 });
}

// The page's scroll container must not scroll sideways (phone widths).
async function assertFitsPhone(page: Page): Promise<void> {
  const fit = await page.evaluate(async () => {
    await document.fonts.ready;
    const layout = document.querySelector(".settings-layout");
    if (!layout) throw new Error("no .settings-layout");
    return { scrollWidth: layout.scrollWidth, clientWidth: layout.clientWidth };
  });
  expect(fit.scrollWidth).toBeLessThanOrEqual(fit.clientWidth);
}

test("the four microphones show read-only, their device runs, and the card fits a phone", async ({ page }) => {
  const errors: string[] = [];
  attachConsoleErrorCollector(page, errors);
  await page.setViewportSize({ width: 360, height: 800 });
  await openSettings(page);
  const card = page.locator('[data-role="listen-card"]');
  await expect(card.locator('[data-role="listen-count"]')).toHaveText("4");
  await expect(card.locator('[data-role="listen-dante"]')).toHaveText(
    "Dante: zariadenie presenter-listen beží na test — kanály „mic 1“ až „mic 4“, zdroj sa zapája v Dante.",
  );
  const rows = card.locator('[data-role="listen-mics"] [data-role="listen-mic"]');
  await expect(rows.locator(".settings__host-label")).toHaveText([
    "Dante mic 1",
    "Dante mic 2",
    "Dante mic 3",
    "Dante mic 4",
  ]);
  await expect(rows.locator('[data-role="listen-channel"]')).toHaveText([
    "kanál Dante „mic 1“",
    "kanál Dante „mic 2“",
    "kanál Dante „mic 3“",
    "kanál Dante „mic 4“",
  ]);
  await expect(rows.locator('[data-role="listen-config"]')).toHaveText(MICS.map((id) => `id ${id}`));
  await expect(rows.locator('[data-role="listen-health"]').last()).toHaveText("Zatiaľ žiadny zvuk z Dante.");
  // nothing to edit, add or delete
  await expect(rows.locator("button")).toHaveCount(0);
  await assertFitsPhone(page);
  expect(errors).toEqual([]);
});

type RecorderMic = {
  id: string;
  state: string;
  file: string | null;
  bytes: number;
  droppedFrames: number;
  error: string | null;
};

type ListenStatus = {
  recorder: { enabled: boolean; mics: RecorderMic[] };
};

async function listenStatus(page: Page): Promise<ListenStatus> {
  const reply = await page.request.get(url("/listen/status"));
  expect(reply.ok()).toBe(true);
  return reply.json();
}

/** The recordings folder of this file's server (set in `beforeAll`). */
function recordingsRoot(): string {
  if (!recordings) throw new Error("the recordings folder was not created");
  return recordings;
}

/**
 * A recorded WAV after its header is checked against the file: PCM, mono, 16 kHz,
 * 16 bit, `length = 44 + data`, RIFF size = `36 + data`. Returns its audio.
 */
function readWav(file: string): Buffer {
  const wav = readFileSync(file);
  expect(wav.subarray(0, 4).toString("ascii")).toBe("RIFF");
  expect(wav.subarray(8, 16).toString("ascii")).toBe("WAVEfmt ");
  expect(wav.readUInt16LE(20)).toBe(1); // PCM
  expect(wav.readUInt16LE(22)).toBe(1); // mono
  expect(wav.readUInt32LE(24)).toBe(16_000);
  expect(wav.readUInt16LE(34)).toBe(16); // bits per sample
  expect(wav.subarray(36, 40).toString("ascii")).toBe("data");
  const dataBytes = wav.readUInt32LE(40);
  expect(wav.length).toBe(44 + dataBytes);
  expect(wav.readUInt32LE(4)).toBe(36 + dataBytes);
  return wav.subarray(44);
}

test("a received microphone shows its health and the recorder writes today's WAV", async ({ page }) => {
  const errors: string[] = [];
  attachConsoleErrorCollector(page, errors);
  await openSettings(page);
  const card = page.locator('[data-role="listen-card"]');
  const toggle = card.locator('[data-role="listen-recorder-toggle"]');
  const recorderState = card.locator('[data-role="listen-recorder-state"]');
  await expect(recorderState).toContainText("Zapína sa vždy len na dnešný deň");
  // #852 C3-9: this server has no Soniox key — the guest transcription says so
  await expect(card.locator('[data-role="listen-transcription-key"]')).toContainText(
    "Chýba kľúč služby prepisu (Soniox)",
  );

  const row = card.locator(`li[data-id="${MIC}"]`);
  const state = row.locator('[data-role="listen-state"]');
  await expect(state).toHaveAttribute("data-state", "waiting");
  await expect(toggle).toBeEnabled();

  await speak(page.request, baseURL);
  try {
    await expect(state).toHaveAttribute("data-state", "receiving");
    await expect(row.locator('[data-role="listen-health"]')).toContainText("dBFS ● hlas");
    // half scale; and the microphones nobody speaks into stay as they were
    await expect(row.locator('[data-role="listen-health"]')).toContainText("-9,0 dBFS");
    await expect(row.locator('[data-role="listen-health"]')).toContainText("od 1@test (prijíma)");
    await expect(card.locator(`li[data-id="${MICS[1]}"] [data-role="listen-state"]`)).toHaveAttribute(
      "data-state",
      "waiting",
    );

    // the recorder: on for today
    await toggle.check();
    await expect(recorderState).toContainText("vypne sa samo o polnoci");
    await expect(row.locator('[data-role="listen-recording"]')).toContainText(/Nahráva: dante-mic-1_\d{6}(-\d)?\.wav/);
    expect((await listenStatus(page)).recorder.enabled).toBe(true);
    // more than half a second recorded before it is switched off
    await expect
      .poll(async () => (await listenStatus(page)).recorder.mics[0].bytes)
      .toBeGreaterThan(16_000);

    // off again: the file is closed with its header
    await toggle.uncheck();
    await expect(recorderState).toContainText("Nahrávanie je vypnuté");
    await expect.poll(async () => (await listenStatus(page)).recorder.mics[0].state).toBe("off");
  } finally {
    await fallSilent(page.request, baseURL);
  }

  // The WAVs on disk: one day folder; one file per continuous stretch (a stall of
  // more than a second on a loaded runner starts a new one, as designed — never
  // loosen the 1 s rule for it), each with a header that matches its audio.
  const root = recordingsRoot();
  const days = readdirSync(root);
  expect(days).toHaveLength(1);
  expect(days[0]).toMatch(/^\d{4}-\d{2}-\d{2}$/);
  const dayDir = path.join(root, days[0]);
  const files = readdirSync(dayDir);
  expect(files.length).toBeGreaterThanOrEqual(1);
  for (const name of files) expect(name).toMatch(/^dante-mic-1_\d{6}(-\d)?\.wav$/);
  const audio = files.map((name) => readWav(path.join(dayDir, name)));
  expect(audio.reduce((sum, data) => sum + data.length, 0)).toBeGreaterThan(16_000);
  // the status names the last file and its audio bytes: the file's own data size
  const last = (await listenStatus(page)).recorder.mics[0];
  expect(last.error).toBeNull();
  const lastName = path.basename(last.file ?? "");
  expect(files).toContain(lastName);
  expect(audio[files.indexOf(lastName)].length).toBe(last.bytes);
  // real audio, not silence: the half-scale tone peaks near 16 384
  let peak = 0;
  for (const data of audio) {
    for (let at = 0; at + 1 < data.length; at += 2) peak = Math.max(peak, Math.abs(data.readInt16LE(at)));
  }
  expect(peak).toBeGreaterThan(8_000);
  await expect(row.locator('[data-role="listen-recording"]')).toContainText("Posledná nahrávka:");
  // its channel stopped: 3 s later it is no longer said to receive
  await expect(state).toHaveAttribute("data-state", "no_audio");
  expect(errors).toEqual([]);
});

test("a status poll that fails twice shows the card as unknown, not stale, and it recovers", async ({ page }) => {
  const errors: string[] = [];
  attachConsoleErrorCollector(page, errors);
  await openSettings(page);
  const card = page.locator('[data-role="listen-card"]');
  const toggle = card.locator('[data-role="listen-recorder-toggle"]');
  const row = card.locator(`li[data-id="${MICS[3]}"]`);
  const state = row.locator('[data-role="listen-state"]');
  await expect(state).toHaveAttribute("data-state", "waiting");
  await expect(card.locator('[data-role="listen-dante"]')).toContainText("beží na test");
  await expect(toggle).toBeEnabled();
  await expect(toggle).toHaveJSProperty("indeterminate", false);

  // The status answer turns unreadable: a malformed 200, because Chrome logs its
  // own console error for every mocked non-2xx (ui skill #598). Two failed polls
  // in a row and the card shows nothing it cannot vouch for.
  let refused = 0;
  await page.route("**/listen/status", async (route) => {
    refused += 1;
    await route.fulfill({ status: 200, contentType: "application/json", body: "not-json" });
  });
  await expect(state).toHaveAttribute("data-state", "unknown");
  await expect(state).toHaveText("—");
  await expect(card.locator('[data-role="listen-dante"]')).toHaveText("");
  // the switch is neither on nor off now, and the line says why
  await expect(card.locator('[data-role="listen-recorder-state"]')).toHaveText("Stav nahrávania nie je známy.");
  await expect(toggle).toBeDisabled();
  await expect(toggle).toHaveJSProperty("indeterminate", true);
  expect(refused).toBeGreaterThanOrEqual(2);

  // it answers again: the card is back with what the server says
  await page.unroute("**/listen/status");
  await expect(state).toHaveAttribute("data-state", "waiting");
  await expect(card.locator('[data-role="listen-dante"]')).toContainText("beží na test");
  await expect(toggle).toBeEnabled();
  await expect(toggle).toHaveJSProperty("indeterminate", false);

  // the console holds exactly ONE line: the warn at the second failure in a row
  const staleWarn = /^\[warning\] listen status poll failed 2x in a row — showing it as unknown/;
  expect(errors.filter((line) => staleWarn.test(line))).toHaveLength(1);
  expect(errors.filter((line) => !staleWarn.test(line))).toEqual([]);
});

test("the operator's hidden Settings panel fetches nothing and shows no old status when it opens again", async ({ page }) => {
  const errors: string[] = [];
  attachConsoleErrorCollector(page, errors);
  let statusRequests = 0;
  page.on("request", (request) => {
    if (new URL(request.url()).pathname === "/listen/status") statusRequests += 1;
  });
  await page.goto(url("/ui/operator/settings"));
  await page.waitForSelector('body[data-wasm-ready="true"]', { timeout: 30_000 });
  const card = page.locator('[data-role="listen-card"]');
  const state = card.locator(`li[data-id="${MICS[3]}"] [data-role="listen-state"]`);
  const toggle = card.locator('[data-role="listen-recorder-toggle"]');
  await expect(card).toBeVisible();
  await expect(state).toHaveAttribute("data-state", "waiting");
  await expect(toggle).toBeEnabled();

  // Another view: the Settings panel stays mounted but hidden (display: none), and
  // within a tick the card forgets the status it held ...
  await page.locator('[data-role="view-toggle"][data-view="worship"]').click();
  await expect(card).toBeHidden();
  await expect(state).toHaveAttribute("data-state", "unknown");
  await expect(toggle).toBeDisabled();
  // ... and asks for nothing while hidden: no request over more than one 2 s tick
  const whenHidden = statusRequests;
  await page.waitForTimeout(2_500);
  expect(statusRequests).toBe(whenHidden);

  // Settings again, the first answer held back: until it comes the card claims nothing
  let release = (): void => {};
  const held = new Promise<void>((resolve) => {
    release = resolve;
  });
  await page.route("**/listen/status", async (route) => {
    await held;
    await route.continue();
  });
  await openView(page, "settings");
  await expect(card).toBeVisible();
  await expect.poll(() => statusRequests).toBeGreaterThan(whenHidden);
  await expect(state).toHaveAttribute("data-state", "unknown");
  await expect(toggle).toBeDisabled();
  release();
  await expect(state).toHaveAttribute("data-state", "waiting");
  await expect(toggle).toBeEnabled();
  await page.unroute("**/listen/status");
  expect(errors).toEqual([]);
});
