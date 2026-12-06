/**
 * #852 C4 v1, spec §7.4: "Návrhy AI" in the verse console. A guest says
 * "Turn with me to John three sixteen." into a real VBAN input; the scripted
 * fake Soniox (tests/e2e/fake-soniox.ts) transcribes it, the server's detector
 * reads the closed sentence, and a card "Ján 3:16" with the heard words and
 * the mic appears in the console without a reload. A tap only PREVIEWS (no
 * trigger request); only ZOBRAZIŤ puts it on the wall, after which the card
 * is marked "už bolo na stene". Auto-show is off: nothing reaches the wall by
 * itself. Its own server (the list and the fake are per file).
 *
 * #1043: the operator's "AI tipy" switch starts OFF — with no interpreter
 * screen open nothing is transcribed (the fake gets no connection) while the
 * guest speaks; the switch turns the transcription on, the card then carries
 * the speaker, when, and the passage's text; switching off stops it again.
 */
import { test, expect, type Browser, type Page, type Request } from "@playwright/test";
import { spawn, type ChildProcess } from "node:child_process";
import { once } from "node:events";
import path from "node:path";
import {
  REPO_ROOT,
  attachConsoleErrorCollector,
  deriveTestConfig,
  refreshDevData,
  startTestServer,
  stopServer,
  type ServerHandle,
} from "./support";
import { startFakeSoniox, type FakeSoniox } from "./fake-soniox";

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
const FIXTURE = path.join(REPO_ROOT, "tests", "e2e", "fixtures", "listen", "soniox-verse.jsonl");

let serverHandle: ServerHandle | undefined;
let baseURL = "";
let fake: FakeSoniox;

test.describe.configure({ timeout: 180_000 });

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

/** A voiced 1 kHz tone as the guest; `seconds` only bounds a leaked process. */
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

async function openConsole(browser: Browser, errors: string[]): Promise<Page> {
  const context = await browser.newContext({ viewport: { width: 1280, height: 800 }, baseURL });
  const page = await context.newPage();
  attachConsoleErrorCollector(page, errors);
  await page.goto("/ui/operator/bible");
  await page.waitForSelector('body[data-wasm-ready="true"]', { timeout: 30_000 });
  await expect(page.locator('[data-role="bible-console"]')).toHaveAttribute(
    "data-books-translation",
    "slk-seb",
  );
  return page;
}

test("a reference the guest says becomes a card; a tap previews and only Zobraziť shows it", async ({
  browser,
  request,
}) => {
  const errors: string[] = [];
  expect(
    (
      await request.put(url("/bible/preferences"), {
        data: { mainTranslation: "slk-seb", characterLimit: 320 },
      })
    ).ok(),
  ).toBe(true);
  expect((await request.put(url("/listen/mics"), { data: [GUEST] })).ok()).toBe(true);
  const setting = { enabled: true, guestMic: "guest", dailyCapMinutes: 30 };
  expect((await request.put(url("/listen/transcription"), { data: setting })).ok()).toBe(true);
  expect((await request.put(url("/listen/session"), { data: { mode: "on" } })).ok()).toBe(true);

  const page = await openConsole(browser, errors);
  // #1043: the switch is this operator's, OFF by default; nothing is
  // transcribed for anybody and the quiet line says so.
  const section = page.locator('[data-role="console-suggested"]');
  const tips = page.locator('[data-role="console-ai-tips"]');
  const tipsLine = page.locator('[data-role="console-ai-tips-line"]');
  await expect(section).toHaveAttribute("data-tips", "off");
  await expect(tips).toHaveAttribute("data-state", "off");
  await expect(tips).toHaveText("AI tipy: vypnuté");
  await expect(tipsLine).toContainText(
    "Prepis teraz nebeží (žiadny operátor nemá tipy zapnuté, tlmočník nie je otvorený).",
  );
  await expect(page.locator('[data-role="console-suggestion"]')).toHaveCount(0);
  const triggers: Request[] = [];
  page.on("request", (req) => {
    if (req.method() === "POST" && new URL(req.url()).pathname.startsWith("/bible/trigger")) {
      triggers.push(req);
    }
  });

  const sender = startSender(await vbanPort(page), 170);
  try {
    // The guest speaks, but nobody needs the transcript: no connection.
    await expect
      .poll(async () => {
        const t = (await (await request.get(url("/listen/status"))).json()).transcription;
        return t.mics.map((m: { reason: string | null }) => m.reason);
      })
      .toEqual(["noDemand"]);
    // A negative check needs a window: voiced audio connects within ~1 s
    // (lazy connect on the first voiced frame), so 4 s with no connection
    // proves the gate held.
    await page.waitForTimeout(4_000);
    expect(fake.connections).toBe(0);

    // The operator switches the tips on: the server stores today's switch and
    // the transcription starts.
    await tips.click();
    await expect(tips).toHaveAttribute("data-state", "on");
    await expect(tips).toHaveText("AI tipy: zapnuté");
    await expect(section).toHaveAttribute("data-tips", "on");
    await expect(tipsLine).toContainText("Prepis beží pre teba.");
    const demand = await (await request.get(url("/bible/suggestions/tips"))).json();
    expect(demand.tipsOperators).toHaveLength(1);
    expect(demand.needed).toBe(true);

    const card = page.locator('[data-role="console-suggestion"]').first();
    await expect(card).toBeVisible({ timeout: 60_000 });
    await expect(page.locator('[data-role="console-suggested"]')).toContainText("Návrhy AI");
    await expect(card.locator(".console-row__label")).toHaveText("Ján 3:16");
    await expect(card.locator('[data-role="console-suggestion-heard"]')).toHaveText(
      "počul som: „Turn with me to John three sixteen.“",
    );
    // #1043: who said it, when, and the passage itself to check it by.
    await expect(card.locator('[data-role="console-suggestion-source"]')).toHaveText("hosť");
    await expect(card.locator('[data-role="console-suggestion-source"]')).toHaveAttribute(
      "data-source",
      "guest",
    );
    await expect(card.locator('[data-role="console-suggestion-when"]')).toHaveText(/^pred \d+ (s|min)$/);
    await expect(card.locator('[data-role="console-suggestion-text"]')).toContainText("svet");
    expect(fake.connections).toBeGreaterThan(0);
    await expect(card).toHaveAttribute("data-already-shown", "false");
    // Auto-show is off: the wall is untouched by the detection.
    const wall = await (await request.get(url("/bible/active-slide"))).json();
    expect(wall).toBeNull();

    // A tap previews in the console's main translation; nothing is sent.
    await card.click();
    const root = page.locator('[data-role="bible-console"]');
    await expect(root).toHaveAttribute("data-preview-reference", "Ján 3:16 (SEB)");
    await expect(root).toHaveAttribute("data-preview-ready", "true");
    await expect(card).toHaveAttribute("aria-pressed", "true");
    expect(triggers).toHaveLength(0);

    // Only ZOBRAZIŤ sends it to the wall; the card is then marked.
    await page.locator('[data-role="console-show"]').click();
    await expect
      .poll(async () => {
        const slide = await (await request.get(url("/bible/active-slide"))).json();
        return slide?.mainReference ?? null;
      })
      .toContain("3:16");
    expect(triggers).toHaveLength(1);
    await expect(page.locator('[data-role="console-suggestion"]').first()).toHaveAttribute(
      "data-already-shown",
      "true",
    );
    await expect(page.locator('[data-role="console-suggestion"]').first()).toContainText(
      "už bolo na stene",
    );
    const listed = await (await request.get(url("/bible/suggestions"))).json();
    expect(listed[0].bookCode).toBe("JHN");
    expect(listed[0].alreadyShown).toBe(true);
    expect(listed[0].speaker).toBe("guest");

    // Off again: the list goes, the transcription stops for nobody.
    await tips.click();
    await expect(tips).toHaveAttribute("data-state", "off");
    await expect(page.locator('[data-role="console-suggestion"]')).toHaveCount(0);
    await expect
      .poll(async () => {
        const t = (await (await request.get(url("/listen/status"))).json()).transcription;
        return t.mics.map((m: { state: string; reason: string | null }) => `${m.state}:${m.reason}`);
      })
      .toEqual(["off:noDemand"]);
  } finally {
    await stopSender(sender);
  }
  expect((await request.put(url("/listen/session"), { data: { mode: "auto" } })).ok()).toBe(true);
  await page.context().close();
  expect(errors).toEqual([]);
});
