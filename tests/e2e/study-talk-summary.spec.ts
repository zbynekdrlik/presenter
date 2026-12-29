/**
 * #1080 — the summary of a recorded talk in Study (☰ "Zhrnutie videa"): a
 * YouTube link → its points, verses and meaning in Slovak, each point with a
 * link to its time in the video, each verse opening the reader. The server
 * talks to a FAKE yt-dlp (a shell script that writes a json3 caption file, or
 * the "audio" of a video without captions), a FAKE Soniox async API (a node
 * server transcribing that audio to timed words) and a FAKE AI backend (a node
 * server answering the one structured call). Never YouTube, never Soniox,
 * never OpenRouter. Nothing here reaches a wall (T11).
 */
import http from "node:http";
import { randomUUID } from "node:crypto";
import { chmodSync, mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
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
import { expectChapter, finish, openStudy } from "./study-support";

test.describe.configure({ timeout: 180_000 });

const VIDEO = "5Ct8xlTMhiY";
const NO_CAPTIONS = "NoCaptions1";
/** The fake Soniox's key: made up per run, only this spec's server knows it. */
const FAKE_SONIOX_KEY = `fake-${randomUUID()}`;
/** No captions, and Soniox fails on its audio. */
const NO_SPEECH = "NoSpeech001";

/** The captions the fake yt-dlp writes: two lines, at 0:01 and 1:01. */
const JSON3 = JSON.stringify({
  events: [
    { tStartMs: 1000, segs: [{ utf8: "Where there is no vision" }] },
    { tStartMs: 61000, segs: [{ utf8: "Proverbs 29 18 says the people perish" }] },
  ],
});

/** What the fake AI answers (the model's JSON as the message content). */
const ANSWER = {
  meaningSk: "Vízia je od Boha a dáva ľuďom smer.",
  points: [
    {
      title: "Zákon 1: Bez vízie ľud hynie",
      verses: ["Proverbs 29:18", "Hezekiah 1:1"],
      keySentence: "Where there is no vision, the people perish",
      summarySk: "Bez vízie ľudia blúdia. Boh dáva víziu tým, ktorí ho hľadajú.",
      startS: 61,
    },
    {
      title: "Zákon 2: Vízia sa zapisuje",
      verses: ["Habakkuk 2:2"],
      keySentence: "Write the vision",
      summarySk: "Víziu treba zapísať, aby sa dala niesť ďalej.",
      startS: 125,
    },
  ],
};

let fakeAi: http.Server | undefined;
let fakeSoniox: http.Server | undefined;
/** What was asked of the fake Soniox: `<method> <path>` (+ the uploaded file's name).
 * Without the reading of its log: the server does that by itself, for the overview of the costs. */
const sonioxCalls: string[] = [];
/** How long the fake AI takes to answer (a test leaving a running view raises it). */
let aiDelayMs = 1500;
const asked: Array<Record<string, unknown>> = [];
let serverHandle: ServerHandle | undefined;
let baseURL = "";

/**
 * A fake yt-dlp: the `-o` template + the URL's id → `<id>.en.json3` (none for
 * the caption-less ids); a run without `--skip-download` (the audio path)
 * writes `<id>.webm`.
 */
function writeFakeYtdlp(dir: string): string {
  const path = join(dir, "yt-dlp");
  const script = `#!/bin/sh
set -eu
out=''; prev=''; id=''; skip=0
for arg in "$@"; do
  if [ "$prev" = '-o' ]; then out="$arg"; fi
  case "$arg" in *watch?v=*) id=\${arg##*v=} ;; --skip-download) skip=1 ;; esac
  prev=$arg
done
out=$(printf '%s' "$out" | sed "s/%(id)s/$id/; s/%(ext)s/webm/")
if [ $skip = 0 ]; then
  printf '%s' 'FAKE-AUDIO' > "$out"
elif [ "$id" != "${NO_CAPTIONS}" ] && [ "$id" != "${NO_SPEECH}" ]; then
  printf '%s' '${JSON3}' > "$out.en.json3"
fi
echo '{"title": "40 Laws of Vision (test)", "duration": 8258}'
`;
  writeFileSync(path, script);
  chmodSync(path, 0o755);
  return path;
}

/**
 * A fake Soniox async API: an upload's file id is the uploaded file's name
 * (`<id>.webm`); the transcription of NO_SPEECH's audio fails, any other one
 * is two timed sentences.
 */
function startFakeSoniox(): Promise<number> {
  fakeSoniox = http.createServer((req, res) => {
    const chunks: Buffer[] = [];
    req.on("data", (chunk) => chunks.push(chunk));
    req.on("end", () => {
      const body = Buffer.concat(chunks).toString("latin1");
      const url = req.url ?? "";
      const json = (status: number, value: unknown) => {
        res.writeHead(status, { "content-type": "application/json" });
        res.end(JSON.stringify(value));
      };
      if (url.startsWith("/v1/usage-logs?")) return json(200, { usage_logs: [], next_page_cursor: null });
      sonioxCalls.push(`${req.method} ${url}`);
      if (req.headers.authorization !== `Bearer ${FAKE_SONIOX_KEY}`) return json(401, { error_message: "key" });
      if (req.method === "POST" && url === "/v1/files") {
        const name = /filename="([^"]+)\.webm"/.exec(body)?.[1] ?? "none";
        sonioxCalls.push(`upload ${name} ${body.includes("FAKE-AUDIO") ? "with-audio" : "empty"}`);
        return json(201, { id: name });
      }
      if (req.method === "POST" && url === "/v1/transcriptions") {
        return json(201, { id: `tr-${JSON.parse(body).file_id}` });
      }
      const status = /^\/v1\/transcriptions\/tr-([^/]+)$/.exec(url);
      if (req.method === "GET" && status) {
        return status[1] === NO_SPEECH
          ? json(200, { status: "error", error_message: "Audio decoding failed." })
          : json(200, { status: "completed" });
      }
      if (req.method === "GET" && /\/transcript$/.test(url)) {
        return json(200, {
          tokens: [
            { text: "Where there is no vision", start_ms: 3000 },
            { text: " Proverbs 29:18 says the people perish", start_ms: 64000 },
          ],
        });
      }
      if (req.method === "DELETE") {
        res.writeHead(204);
        return res.end();
      }
      json(404, { error_message: "unknown" });
    });
  });
  return new Promise((resolve) =>
    fakeSoniox?.listen(0, "127.0.0.1", () => resolve((fakeSoniox?.address() as AddressInfo).port)),
  );
}

test.beforeAll(async ({}, testInfo) => {
  const sonioxPort = await startFakeSoniox();
  fakeAi = http.createServer((req, res) => {
    let raw = "";
    req.on("data", (chunk) => (raw += chunk));
    req.on("end", () => {
      if (req.method !== "POST" || !req.url?.endsWith("/chat/completions")) {
        res.writeHead(404);
        res.end();
        return;
      }
      asked.push(JSON.parse(raw));
      // A summary takes a while: the page shows it running first.
      setTimeout(() => {
        res.writeHead(200, { "content-type": "application/json" });
        res.end(
          JSON.stringify({
            choices: [{ message: { role: "assistant", content: JSON.stringify(ANSWER) }, finish_reason: "stop" }],
            usage: { prompt_tokens: 100, completion_tokens: 200, total_tokens: 300 },
          }),
        );
      }, aiDelayMs);
    });
  });
  await new Promise<void>((resolve) => fakeAi?.listen(0, "127.0.0.1", () => resolve()));
  const port = (fakeAi.address() as AddressInfo).port;
  const cfg = deriveTestConfig(testInfo);
  baseURL = cfg.baseURL;
  await refreshDevData(cfg.dbUrl);
  const names = [
    "PRESENTER_TALK_SUMMARY",
    "PRESENTER_TALK_YTDLP",
    "PRESENTER_AI_API_URL",
    "PRESENTER_LISTEN_SONIOX_API_KEY",
    "PRESENTER_TALK_STT_URL",
  ] as const;
  const saved = Object.fromEntries(names.map((name) => [name, process.env[name]]));
  process.env.PRESENTER_TALK_SUMMARY = "on";
  process.env.PRESENTER_TALK_YTDLP = writeFakeYtdlp(mkdtempSync(join(tmpdir(), "talk-ytdlp-")));
  process.env.PRESENTER_AI_API_URL = `http://127.0.0.1:${port}/v1`;
  process.env.PRESENTER_LISTEN_SONIOX_API_KEY = FAKE_SONIOX_KEY;
  process.env.PRESENTER_TALK_STT_URL = `http://127.0.0.1:${sonioxPort}`;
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
  await new Promise<void>((resolve) => (fakeAi ? fakeAi.close(() => resolve()) : resolve()));
  await new Promise<void>((resolve) => (fakeSoniox ? fakeSoniox.close(() => resolve()) : resolve()));
});

const role = (page: Page, name: string) => page.locator(`[data-role="${name}"]`);

test("phone: ☰ Zhrnutie videa → a link → points with times and verses that open the reader", async ({ browser }) => {
  const before = asked.length;
  const opened = await openStudy(browser, baseURL, PHONE_390, "/ui/study?t=eng-kjv&p=PSA.117", "eng-kjv:PSA.117");
  const { page } = opened;
  await role(page, "study-menu").tap();
  await role(page, "study-menu-summary").tap();
  await expect(page).toHaveURL(/view=zhrnutie/);
  await expect(role(page, "talk-summaries")).toHaveAttribute("data-state", "ready");
  await expect(role(page, "talk-off")).toHaveCount(0);
  await expect(role(page, "talk-start")).toBeDisabled();

  await role(page, "talk-url").fill(`https://www.youtube.com/watch?v=${VIDEO}&t=3`);
  await role(page, "talk-start").click();
  await expect(page).toHaveURL(/view=zhrnutie.*[?&]id=\d+|view=zhrnutie&.*id=\d+/);
  const summary = role(page, "talk-summary");
  await expect(summary).toHaveAttribute("data-status", "running");
  await expect(role(page, "talk-running")).toBeVisible();
  await expect(summary).toHaveAttribute("data-status", "ready", { timeout: 30_000 });

  await expect(role(page, "talk-title")).toHaveText("40 Laws of Vision (test)");
  await expect(role(page, "talk-source"), "from captions: no audio note").toHaveCount(0);
  expect(sonioxCalls, "a video with captions never reaches Soniox").toEqual([]);
  await expect(role(page, "talk-meaning")).toContainText("Vízia je od Boha");
  const points = role(page, "talk-point");
  await expect(points).toHaveCount(2);
  await expect(points.first()).toContainText("Zákon 1: Bez vízie ľud hynie");
  await expect(points.first()).toContainText("Bez vízie ľudia blúdia.");
  const time = points.first().locator('[data-role="talk-time"]');
  await expect(time).toHaveText("▶ 1:01");
  await expect(time).toHaveAttribute("href", `https://youtu.be/${VIDEO}?t=61`);
  await expect(role(page, "talk-video")).toHaveAttribute("href", `https://youtu.be/${VIDEO}?t=0`);
  // A book no Bible has stays text; a real one is a button into the reader.
  await expect(points.first().locator('[data-role="talk-verse-text"]')).toHaveText("Hezekiah 1:1");

  // ONE structured call carried the stamped captions.
  const mine = asked.slice(before);
  expect(mine.length).toBe(1);
  const messages = mine[0].messages as Array<{ content: string }>;
  expect(messages[1].content).toContain("[0:01] Where there is no vision");
  expect(messages[1].content).toContain("[1:01] Proverbs 29 18");
  expect((mine[0].response_format as { json_schema: { name: string } }).json_schema.name).toBe("talk_summary");

  // The phone layout holds: nothing wider than the screen.
  const overflow = await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth);
  expect(overflow).toBeLessThanOrEqual(0);

  await points.first().locator('[data-role="talk-verse"]').click();
  await expect(page).toHaveURL(/p=PRO\.29/);
  await expect(page).toHaveURL(/v=18/);
  await expect(role(page, "study-chapter")).toHaveAttribute("data-loaded-for", /:PRO\.29$/);

  // Back to the list: the summary is a row there and opens again without a new call.
  await page.goBack();
  await expect(summary).toHaveAttribute("data-status", "ready");
  await role(page, "talk-back").click();
  const row = role(page, "talk-summary-row").first();
  await expect(row).toHaveAttribute("data-status", "ready");
  await expect(row).toContainText("40 Laws of Vision (test)");
  await expect(row).toContainText("Hotové");
  await role(page, "talk-url").fill(`https://youtu.be/${VIDEO}`);
  await role(page, "talk-start").click();
  await expect(summary).toHaveAttribute("data-status", "ready");
  expect(asked.length - before, "the stored summary is handed back").toBe(1);
  await finish(opened);
});

test("a video without captions is summarised from its audio, marked so on the page", async ({ browser }) => {
  const before = asked.length;
  const opened = await openStudy(browser, baseURL, PHONE_390, "/ui/study?view=zhrnutie&t=eng-kjv", null);
  const { page } = opened;
  await expect(role(page, "talk-summaries")).toHaveAttribute("data-state", "ready");
  // A bare video id is taken too (the field is text, not a browser-checked URL).
  await role(page, "talk-url").fill(NO_CAPTIONS);
  await role(page, "talk-start").click();
  const summary = role(page, "talk-summary");
  await expect(summary).toHaveAttribute("data-status", "ready", { timeout: 30_000 });
  await expect(role(page, "talk-source")).toContainText("z prepisu zvuku (video nemá titulky)");
  await expect(role(page, "talk-point")).toHaveCount(2);
  // The audio yt-dlp wrote went to Soniox and was deleted there after.
  expect(sonioxCalls).toContain(`upload ${NO_CAPTIONS} with-audio`);
  expect(sonioxCalls).toContain(`DELETE /v1/files/${NO_CAPTIONS}`);
  expect(sonioxCalls).toContain(`DELETE /v1/transcriptions/tr-${NO_CAPTIONS}`);
  // ONE model call, reading the transcript's stamped text.
  const mine = asked.slice(before);
  expect(mine.length).toBe(1);
  const messages = mine[0].messages as Array<{ content: string }>;
  expect(messages[1].content).toContain("[0:03] Where there is no vision");
  expect(messages[1].content).toContain("[1:04] Proverbs 29:18 says the people perish");
  const overflow = await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth);
  expect(overflow).toBeLessThanOrEqual(0);
  await finish(opened);
});

test("a failed transcription says why and offers Zhrnúť znova; a non-YouTube link is refused", async ({ browser }) => {
  const before = asked.length;
  const opened = await openStudy(browser, baseURL, PHONE_390, "/ui/study?view=zhrnutie&t=eng-kjv", null);
  const { page } = opened;
  await expect(role(page, "talk-summaries")).toHaveAttribute("data-state", "ready");

  await role(page, "talk-url").fill("https://vimeo.com/123456");
  await role(page, "talk-start").click();
  await expect(role(page, "talk-error")).toHaveText("Toto nie je odkaz na video na YouTube.");

  await role(page, "talk-url").fill(`https://youtu.be/${NO_SPEECH}`);
  await role(page, "talk-start").click();
  const summary = role(page, "talk-summary");
  await expect(summary).toHaveAttribute("data-status", "failed", { timeout: 30_000 });
  await expect(role(page, "talk-failed")).toHaveText("Prepis zvuku zlyhal: Audio decoding failed.");
  // Zhrnúť znova makes a NEW summary of the same video (and fails the same way).
  const firstId = await summary.getAttribute("data-id");
  await role(page, "talk-again").click();
  await expect(summary).not.toHaveAttribute("data-id", firstId ?? "");
  await expect(page).toHaveURL(new RegExp(`id=(?!${firstId}\\b)\\d+`));
  await expect(summary).toHaveAttribute("data-status", "failed", { timeout: 30_000 });
  expect(asked.length - before, "no AI call without a transcript").toBe(0);
  // The deliberate 422 of the vimeo link is logged by the browser.
  const deliberate = /status of 422/;
  expect(opened.errors.filter((text) => deliberate.test(text)).length).toBe(1);
  opened.errors.splice(0, opened.errors.length, ...opened.errors.filter((text) => !deliberate.test(text)));
  await finish(opened);
});

test("leaving a running summary stops its polling", async ({ browser }) => {
  aiDelayMs = 8000;
  try {
    const opened = await openStudy(browser, baseURL, PHONE_390, "/ui/study?view=zhrnutie&t=eng-kjv", null);
    const { page } = opened;
    const polls: string[] = [];
    page.on("request", (request) => {
      if (request.method() === "GET" && /\/study\/talk-summaries\/\d+$/.test(request.url())) {
        polls.push(request.url());
      }
    });
    await expect(role(page, "talk-summaries")).toHaveAttribute("data-state", "ready");
    await role(page, "talk-url").fill("https://www.youtube.com/watch?v=LeaveRunnin");
    await role(page, "talk-start").click();
    const summary = role(page, "talk-summary");
    await expect(summary).toHaveAttribute("data-status", "running");
    const id = await summary.getAttribute("data-id");
    await role(page, "talk-back").click();
    await expect(role(page, "talk-summaries")).toHaveAttribute("data-state", "ready");
    const atLeave = polls.length;
    // The server finishes the summary later than one poll interval (3 s).
    await expect
      .poll(async () => (await (await page.request.get(`/study/talk-summaries/${id}`)).json()).status, {
        timeout: 30_000,
      })
      .toBe("ready");
    expect(polls.length - atLeave, "no poll after the view was left (one in flight at most)").toBeLessThanOrEqual(1);
    await finish(opened);
  } finally {
    aiDelayMs = 1500;
  }
});

test("a site without paid AI says so and keeps the field off", async ({ browser }) => {
  const opened = await openStudy(browser, baseURL, PHONE_390, "/ui/study?view=zhrnutie&t=eng-kjv", null, async (page) => {
    await page.route("**/study/talk-summaries", (route) =>
      route.request().method() === "GET"
        ? route.fulfill({ json: { enabled: false, summaries: [] } })
        : route.continue(),
    );
  });
  const { page } = opened;
  await expect(role(page, "talk-summaries")).toHaveAttribute("data-state", "ready");
  await expect(role(page, "talk-off")).toContainText("nie je zapnuté");
  await expect(role(page, "talk-url")).toBeDisabled();
  await expect(role(page, "talk-start")).toBeDisabled();
  await finish(opened);
});
