import { spawn, type ChildProcess } from "child_process";
import { createHash } from "crypto";
import dgram from "dgram";
import { once } from "events";
import {
  constants,
  copyFileSync,
  existsSync,
  mkdirSync,
  readdirSync,
  renameSync,
  rmSync,
  statSync,
} from "fs";
import http from "http";
import path from "path";
import type { AddressInfo } from "net";
import type { TestInfo } from "@playwright/test";
import { expect, test, type Locator, type Page } from "@playwright/test";
import { resolvePrebuiltCommand } from "./prebuilt-binary";

/**
 * Open an operator section from the DESKTOP header (#875 H1): Piesne, Biblia
 * and ⚙ (settings) are direct buttons, Časovače / AI / Menovky sit in the
 * Stránky menu, which is opened first unless it already is. Every section
 * button keeps `data-role="view-toggle"` + `data-view`, wherever it lives.
 * A phone context uses the tab bar (`[data-role="phone-tab"]`) instead.
 */
export async function openView(page: Page, view: string): Promise<void> {
  const toggle = page.locator(`[data-role="bar"] [data-role="view-toggle"][data-view="${view}"]`);
  if (!(await toggle.isVisible())) {
    await page.locator('[data-role="header-menu-toggle"][data-menu="pages"]').click();
  }
  await toggle.click();
}

/**
 * Look a passage up the way an operator does since #850 B2c: type it into the
 * verse console on Biblia's Live tab (any spelling the resolver reads, e.g.
 * "jan 1", "zid 11 1", "Ján 3:16-18"), then wait until the console's preview
 * is ready for it and its slide is on the page: on a computer among the slides
 * of its chapter, on a phone under the choice. While the chapter is still coming
 * a tap on a card shows nothing.
 */
export async function selectPassage(page: Page, query: string): Promise<void> {
  const root = page.locator('[data-bible-panel="live"] [data-role="bible-console"]');
  await expect(root).toHaveAttribute("data-books-translation", /.+/, { timeout: 30_000 });
  await root.locator('[data-role="console-field"]').fill(query);
  await expect(root).toHaveAttribute("data-preview-ready", "true");
  const ready = '[data-view-panel="bible"] [data-role="slide-card"][data-ready="true"]';
  await expect(page.locator(ready)).toBeVisible();
  await expect(page.locator('[data-view-panel="bible"] [data-role="slides"][aria-busy="true"]')).toHaveCount(0);
}

/** The question the page asks before it takes something away. */
export async function answer(page: Page, yes: boolean): Promise<void> {
  const question = page.locator('[data-role="question"]');
  await expect(question).toHaveAttribute("data-open", "true");
  await question.locator(`[data-role="${yes ? "question-yes" : "question-no"}"]`).click();
  await expect(question).toHaveAttribute("data-open", "false");
}

/** The desktop header menus (#875 H1): `pages` (Stránky), `screens` (Obrazovky), `connections` (Pripojenia). */
export function headerMenu(page: Page, id: "pages" | "screens" | "connections") {
  return {
    toggle: page.locator(`[data-role="header-menu-toggle"][data-menu="${id}"]`),
    panel: page.locator(`[data-role="header-menu-panel"][data-menu="${id}"]`),
  };
}

/**
 * Subscribe to console events on `page` and append error/warning messages to
 * `errors`. Pass the array to `expect(errors).toEqual([])` at the end of the
 * test to assert a clean browser console.
 */
export function attachConsoleErrorCollector(page: Page, errors: string[]): void {
  page.on("console", (msg) => {
    if (msg.type() === "error" || msg.type() === "warning") {
      errors.push(`[${msg.type()}] ${msg.text()}`);
    }
  });
  page.on("pageerror", (err) => {
    errors.push(`[pageerror] ${err.message}\n${err.stack ?? "no stack"}`);
  });
}

/**
 * Console collector for the STREAM EDITOR specs. Same as
 * {@link attachConsoleErrorCollector}, but ignores the one EXPECTED transient it
 * would otherwise red on: the editor's preview iframe renders the output page,
 * which requests `/stream/assets/<id>` for an image element and legitimately
 * 404s while that element still references a not-yet-picked / placeholder asset
 * (an authoring transient, not a bug). Still captures the iframe's console
 * (WASM/JS errors, any OTHER 404) so a genuine output-page fault fails the test;
 * the output page's full console cleanliness is separately covered by its own
 * specs + the dedicated preview test.
 */
export function attachEditorConsoleCollector(page: Page, errors: string[]): void {
  page.on("console", (msg) => {
    const type = msg.type();
    if (type !== "error" && type !== "warning") return;
    const url = msg.location()?.url ?? "";
    if (msg.text().includes("Failed to load resource") && url.includes("/stream/assets/")) {
      return;
    }
    errors.push(`[${type}] ${msg.text()}`);
  });
  page.on("pageerror", (err) => {
    errors.push(`[pageerror] ${err.message}\n${err.stack ?? "no stack"}`);
  });
}

export const REPO_ROOT = process.cwd();

/**
 * Assert that a container uses a two-column layout with left and right
 * columns rendered side-by-side at the expected widths.
 */
export async function assertTwoColumnLayout(
  container: Locator,
  leftColumn: Locator,
  rightColumn: Locator,
  options: {
    expectedLeftWidth?: number;
    leftWidthTolerance?: number;
    expectedDisplay?: string;
  } = {},
) {
  const {
    expectedLeftWidth = 320,
    leftWidthTolerance = 10,
    expectedDisplay = "grid",
  } = options;

  // Container uses expected display mode
  const display = await container.evaluate(
    (el) => window.getComputedStyle(el).display,
  );
  expect(display).toBe(expectedDisplay);

  // Get bounding boxes
  const leftBox = await leftColumn.boundingBox();
  const rightBox = await rightColumn.boundingBox();
  expect(leftBox).toBeTruthy();
  expect(rightBox).toBeTruthy();
  if (!leftBox || !rightBox) return;

  // Side-by-side: same vertical position (not stacked)
  expect(Math.abs(leftBox.y - rightBox.y)).toBeLessThan(5);

  // Left column width ~expected
  expect(leftBox.width).toBeGreaterThan(expectedLeftWidth - leftWidthTolerance);
  expect(leftBox.width).toBeLessThan(expectedLeftWidth + leftWidthTolerance);

  // No overlap
  expect(rightBox.x).toBeGreaterThanOrEqual(leftBox.x + leftBox.width - 1);

  // Right column fills remaining space
  expect(rightBox.width).toBeGreaterThan(leftBox.width);
}

function stableHash(input: string): number {
  let hash = 0;
  for (let i = 0; i < input.length; i += 1) {
    hash = (hash * 31 + input.charCodeAt(i)) >>> 0;
  }
  return hash;
}

export type ServerHandle = {
  // `spawn(..., { stdio: "inherit" })` returns a plain `ChildProcess` whose
  // .stdout/.stderr are `null` (inherited by the parent), NOT a
  // `ChildProcessWithoutNullStreams`. Type it as `ChildProcess` to match.
  process: ChildProcess;
  port: number;
  stop: () => Promise<void>;
};

export type MockResolumeHandle = {
  port: number;
  setOnline: (online: boolean) => void;
  /** requests received for `method` + exact `path` (query ignored), #808 */
  requestCount: (method: string, path: string) => number;
  close: () => Promise<void>;
};

export type MockAbleSetHandle = {
  port: number;
  /** update the active song name returned by the mock */
  setActiveSong: (name: string, id?: string, order?: number) => void;
  /**
   * #1010: serve a whole setlist and make `activeId` the active song. From
   * then on `setActiveId` moves AbleSet through it; `setActiveSong` goes back
   * to the one-song setlist.
   */
  setSetlist: (songs: MockAbleSetSong[], activeId: string) => void;
  /** #1010: AbleSet now reports this song of the setlist as the active one. */
  setActiveId: (id: string) => void;
  /** #1010: only the NEXT answer names this song as the active one. */
  nameOnce: (id: string) => void;
  /**
   * #1010: how long an answer takes. It describes the moment its request
   * ARRIVED, so a slow answer is as stale as it can be.
   */
  setLatency: (ms: number) => void;
  close: () => Promise<void>;
};

export type MockAbleSetSong = { id: string; name: string };

export type TestConfig = {
  workerIndex: number;
  port: number;
  dbUrl: string;
  baseURL: string;
  oscPort: number;
};

export function deriveTestConfig(testInfo: TestInfo): TestConfig {
  const workerIndex = testInfo.workerIndex ?? 0;
  const basePort = Number.parseInt(
    process.env.PRESENTER_PORT_BASE ?? "18999",
    10,
  );
  const scopeKey = testInfo.file ?? testInfo.title ?? `worker-${workerIndex}`;
  const fileOffset = stableHash(scopeKey) % 50;
  const port = basePort + workerIndex * 100 + fileOffset;
  const explicitDbUrl = process.env.PRESENTER_DB_URL;
  const defaultDbPath = path.join(
    REPO_ROOT,
    "var",
    "tmp",
    `presenter_e2e_${workerIndex}.db`,
  );
  const dbUrl = explicitDbUrl ?? `sqlite://${defaultDbPath}`;
  const baseURL = `http://127.0.0.1:${port}`;
  const oscPort = port + 1;
  return { workerIndex, port, dbUrl, baseURL, oscPort };
}

export function runShell(
  command: string,
  extraEnv: NodeJS.ProcessEnv = {},
): Promise<void> {
  return new Promise((resolve, reject) => {
    const child = spawn("bash", ["-lc", command], {
      cwd: REPO_ROOT,
      env: {
        ...process.env,
        ...extraEnv,
      },
      stdio: "inherit",
    });

    child.on("error", reject);
    child.on("exit", (code) => {
      if (code === 0) {
        resolve();
      } else {
        reject(new Error(`Command failed (${code ?? "unknown"}): ${command}`));
      }
    });
  });
}

/** Invented songs (`crates/presenter-importer/examples/make_test_songs.rs`, #1146). */
const TEST_LIBRARIES = path.join(REPO_ROOT, "tests", "fixtures", "libraries");

/**
 * Fill a database with the tests' songs and the Bibles. KJV is public
 * domain and lives in the repo; SEB / Roháček / SEVP / Milosť are
 * licence-restricted and come from the private repo
 * zbynekdrlik/presenter-bibles, checked out into the gitignored
 * data/bibles-private/ (CI: the "Check out the private Bible modules" step;
 * local: `git clone git@github.com:zbynekdrlik/presenter-bibles
 * data/bibles-private`). A missing module fails the import loudly (#859).
 */
async function importInto(dbUrl: string): Promise<void> {
  const bibleDir = path.join(REPO_ROOT, "data", "bibles");
  const privateBibleDir = path.join(REPO_ROOT, "data", "bibles-private");
  await runShell(
    `PRESENTER_DB_URL=${dbUrl} ./scripts/dev/refresh-dev-data.sh "${TEST_LIBRARIES}"`,
    {
      PRESENTER_DB_URL: dbUrl,
      PRESENTER_BIBLE_KJV: path.join(bibleDir, "kjv.usfm.zip"),
      PRESENTER_BIBLE_SEB: path.join(privateBibleDir, "seb.bbl.mybible.zip"),
      PRESENTER_BIBLE_ROHACEK: path.join(
        privateBibleDir,
        "rohacek.bbl.mybible.zip",
      ),
      PRESENTER_BIBLE_SEVP: path.join(privateBibleDir, "sevp.obohu.mybible.zip"),
      PRESENTER_BIBLE_MILOST: path.join(
        privateBibleDir,
        "milost.bbl.mybible.zip",
      ),
    },
  );
}

/** What the import depends on: a change of any of it needs a new import. */
function importInputs(): string[] {
  const files = ["import_propresenter", "ingest_bibles"].flatMap((bin) =>
    ["release", "debug"].map((profile) => path.join(REPO_ROOT, "target", profile, bin)),
  );
  for (const dir of [
    TEST_LIBRARIES,
    path.join(REPO_ROOT, "data", "bibles"),
    path.join(REPO_ROOT, "data", "bibles-private"),
    path.join(REPO_ROOT, "data", "study"),
    // An importer older than its sources is refused by the import (#559), so a
    // change of them must get that far.
    ...["importer", "persistence", "migration", "core"].map((crate) =>
      path.join(REPO_ROOT, "crates", `presenter-${crate}`, "src"),
    ),
  ]) {
    if (!existsSync(dir)) continue;
    const names = readdirSync(dir, { recursive: true, encoding: "utf8" });
    files.push(...names.sort().map((name) => path.join(dir, name)));
  }
  return files;
}

/**
 * The imported database, made once and kept for every spec (#1142). When each
 * file imported for itself, that took about 40 % of the browser tests' time.
 */
async function importedDatabase(): Promise<string> {
  const key = createHash("sha1");
  for (const file of importInputs()) {
    if (!existsSync(file)) continue;
    const { mtimeMs, size } = statSync(file);
    key.update(`${file} ${mtimeMs} ${size}\n`);
  }
  const dir = path.join(REPO_ROOT, "var", "tmp");
  const ready = path.join(dir, `imported_${key.digest("hex").slice(0, 12)}.db`);
  if (existsSync(ready)) return ready;

  const making = `${ready}.${process.pid}`;
  await importInto(`sqlite://${making}`);
  for (const name of readdirSync(dir)) {
    if (/^imported_[0-9a-f]+\.db$/.test(name)) rmSync(path.join(dir, name));
  }
  // The importer closed the database, so nothing waits in a write-ahead log.
  if (existsSync(`${making}-wal`)) {
    throw new Error(`the import left a write-ahead log behind: ${making}-wal`);
  }
  renameSync(making, ready);
  return ready;
}

/** Give a test its own copy of the imported songs and Bibles. */
export async function refreshDevData(dbUrl: string): Promise<void> {
  const file = dbUrl.replace(/^sqlite:\/\//, "").replace(/\?.*$/, "");
  const imported = await importedDatabase();
  mkdirSync(path.dirname(file), { recursive: true });
  for (const old of [file, `${file}-shm`, `${file}-wal`]) rmSync(old, { force: true });
  copyFileSync(imported, file, constants.COPYFILE_FICLONE);
}

async function waitForServerReady(baseURL: string, timeoutMs = 240_000) {
  const startedAt = Date.now();
  const healthUrl = new URL("/healthz", baseURL).toString();

  while (Date.now() - startedAt < timeoutMs) {
    try {
      const response = await fetch(healthUrl, {
        signal: AbortSignal.timeout(5_000),
      });
      if (response.ok) {
        return;
      }
    } catch {
      // retry after delay
    }
    await new Promise((resolve) => setTimeout(resolve, 1_000));
  }

  throw new Error(
    `Presenter server did not become ready within ${timeoutMs}ms`,
  );
}

export async function startTestServer(
  port: number,
  dbUrl: string,
  oscPort?: number,
): Promise<ServerHandle> {
  const env = {
    ...process.env,
    PRESENTER_DB_URL: dbUrl,
    PRESENTER_PORT: String(port),
    ...(oscPort ? { PRESENTER_OSC_LISTEN_PORT: String(oscPort) } : {}),
    PRESENTER_ANDROID_ADB_BIN: process.env.PRESENTER_ANDROID_ADB_BIN ?? "true",
    // #762 CI follow-up: point the AI backend at a DEAD loopback endpoint with
    // NO key so no E2E test ever depends on (or egresses to) a third party.
    // Since #762 the default apiUrl is OpenRouter, so an unset URL made the
    // keyless test server call openrouter.ai and 401 (run 34720592378). A spec
    // that needs a specific backend overrides these via process.env before
    // calling startTestServer.
    PRESENTER_AI_API_URL:
      process.env.PRESENTER_AI_API_URL ?? "http://127.0.0.1:1/v1",
    // #826: same for the NLT translation (eng-nlt is fetched from Tyndale's
    // NLT API): a dead loopback by default, so no spec ever egresses to
    // api.nlt.to. `bible-nlt-translation.spec.ts` points it at its own mock.
    PRESENTER_NLT_API_URL:
      process.env.PRESENTER_NLT_API_URL ?? "http://127.0.0.1:1",
    // #1051: the study read-aloud (Soniox TTS) never reaches Soniox from a
    // spec: a dead loopback unless `study-audio.spec.ts` points it at its fake.
    PRESENTER_STUDY_TTS_URL:
      process.env.PRESENTER_STUDY_TTS_URL ?? "http://127.0.0.1:1",
    // #843: same for Google Drive (the playback element's folder mirror):
    // listing + download hosts default to a dead loopback, so no spec ever
    // egresses to Google. `stream-playback.spec.ts` points both at its mock.
    PRESENTER_DRIVE_URL:
      process.env.PRESENTER_DRIVE_URL ?? "http://127.0.0.1:1",
    PRESENTER_DRIVE_DOWNLOAD_URL:
      process.env.PRESENTER_DRIVE_DOWNLOAD_URL ?? "http://127.0.0.1:1",
    // No Dante device, so no microphones, unless a spec names an interface
    // (tests/e2e/test-mics.ts: `test` = the device a spec plays sound into).
    PRESENTER_LISTEN_DANTE_IFACE: process.env.PRESENTER_LISTEN_DANTE_IFACE ?? "",
    // #852 C3-8: the guest transcription (Soniox) gets a dead loopback and NO
    // key by default (an empty value counts as unset), so no spec ever dials
    // stt-rt.soniox.com or spends a paid minute. A spec that needs it sets
    // both in process.env (its own fake Soniox + a `e2e-test-key-not-real`).
    PRESENTER_LISTEN_SONIOX_URL:
      process.env.PRESENTER_LISTEN_SONIOX_URL ?? "ws://127.0.0.1:9",
    PRESENTER_LISTEN_SONIOX_API_KEY:
      process.env.PRESENTER_LISTEN_SONIOX_API_KEY ?? "",
    // #1163: nothing records and nobody reads the transcripts, unless a spec
    // brings its own recorder and reader.
    PRESENTER_RECORDER_URL: process.env.PRESENTER_RECORDER_URL ?? "",
    PRESENTER_TRANSCRIPT_READERS: process.env.PRESENTER_TRANSCRIPT_READERS ?? "",
    // #999: the guests' live translation (Gemini Live) the same way: a dead
    // loopback and NO key unless a spec sets its own fake + key; no guest
    // listener / hostname unless a spec names them.
    PRESENTER_LISTEN_GEMINI_URL:
      process.env.PRESENTER_LISTEN_GEMINI_URL ?? "ws://127.0.0.1:9",
    PRESENTER_LISTEN_GEMINI_API_KEY:
      process.env.PRESENTER_LISTEN_GEMINI_API_KEY ?? "",
    PRESENTER_GUEST_HOST: process.env.PRESENTER_GUEST_HOST ?? "",
    PRESENTER_GUEST_PORT: process.env.PRESENTER_GUEST_PORT ?? "",
    // #1080: no talk summaries (paid AI + YouTube) unless a spec turns them on
    // with its own fake yt-dlp and fake AI; the binary is a path that cannot
    // exist, so no spec ever reaches YouTube.
    PRESENTER_TALK_SUMMARY: process.env.PRESENTER_TALK_SUMMARY ?? "",
    PRESENTER_TALK_YTDLP:
      process.env.PRESENTER_TALK_YTDLP ?? "/nonexistent/presenter-e2e/yt-dlp",
    // #1080 audio path: a dead loopback as Soniox's async API (the key above
    // is empty anyway) unless the summary spec names its own fake.
    PRESENTER_TALK_STT_URL:
      process.env.PRESENTER_TALK_STT_URL ?? "http://127.0.0.1:9",
    // #1089: no place stories (paid AI + web search) unless a spec turns them
    // on with its own fake AI; YouTube oEmbed, Wikidata and Commons are dead
    // loopbacks, so no spec ever reaches them.
    PRESENTER_STUDY_PLACES_AI: process.env.PRESENTER_STUDY_PLACES_AI ?? "",
    PRESENTER_STUDY_PLACES_OEMBED_URL:
      process.env.PRESENTER_STUDY_PLACES_OEMBED_URL ?? "http://127.0.0.1:9/oembed",
    PRESENTER_STUDY_PLACES_WIKIDATA_URL:
      process.env.PRESENTER_STUDY_PLACES_WIKIDATA_URL ?? "http://127.0.0.1:9/wikidata",
    PRESENTER_STUDY_PLACES_COMMONS_URL:
      process.env.PRESENTER_STUDY_PLACES_COMMONS_URL ?? "http://127.0.0.1:9/commons",
    // #1011: no local HTTPS unless a spec asks for it, and NEVER a DNS
    // token: without one nothing asks Let's Encrypt or Cloudflare (#1138).
    PRESENTER_TLS_NAME: process.env.PRESENTER_TLS_NAME ?? "",
    PRESENTER_ACME_DNS_TOKEN: "",
    RUST_LOG:
      process.env.RUST_LOG ?? "presenter_server=info,tower_http=warn,sqlx=warn",
  };

  // Prebuilt binary only (#802, Tier-0): CI downloads/builds it before the
  // E2E run; locally, `gh run download` the CI artifact. When both profiles
  // exist the NEWER one wins so a stale target/release/ never shadows a fresh
  // target/debug/. A missing binary throws — never a silent local compile.
  const command = resolvePrebuiltCommand(REPO_ROOT, {
    bin: "presenter-server",
    pkg: "presenter-server",
    // Same features CI's build job uses for the E2E server (opt-in compile only).
    features: ["mock-integrations", "test-helpers"],
  });
  console.log(`[e2e] test server binary: ${command}`);

  const processHandle = spawn(
    "bash",
    [
      "-lc",
      `PRESENTER_DB_URL=${dbUrl} PRESENTER_PORT=${port} ${oscPort ? `PRESENTER_OSC_LISTEN_PORT=${oscPort} ` : ""}${command}`,
    ],
    {
      cwd: REPO_ROOT,
      env,
      stdio: "inherit",
    },
  );

  await waitForServerReady(`http://127.0.0.1:${port}`);

  return {
    process: processHandle,
    port,
    stop: async () => {
      processHandle.kill("SIGTERM");
      await once(processHandle, "exit");
    },
  };
}

export async function stopServer(handle?: ServerHandle) {
  if (!handle) return;
  handle.process.kill("SIGTERM");
  await once(handle.process, "exit");
}

export interface TestServer {
  baseURL: string;
  dbUrl: string;
  port: number;
  oscPort: number;
}

/**
 * One server with its own copy of the songs and Bibles for all tests of the
 * calling file. The addresses are known once the tests run, so read them from
 * the returned object inside a test: `app.baseURL`.
 */
export function useTestServer(): TestServer {
  const app: TestServer = { baseURL: "", dbUrl: "", port: 0, oscPort: 0 };
  let server: ServerHandle | undefined;

  test.beforeAll(async ({}, testInfo) => {
    const { baseURL, dbUrl, port, oscPort } = deriveTestConfig(testInfo);
    Object.assign(app, { baseURL, dbUrl, port, oscPort });
    await refreshDevData(dbUrl);
    server = await startTestServer(port, dbUrl, oscPort);
  });

  test.afterAll(async () => {
    await stopServer(server);
    server = undefined;
  });

  return app;
}

export async function startMockResolume(): Promise<MockResolumeHandle> {
  let online = true;
  // #808: the composition lists one selected deck, like a real Arena.
  const MOCK_DECK_ID = 1;
  const mockDeck = {
    id: MOCK_DECK_ID,
    name: { value: "Mock Deck" },
    selected: { value: true },
  };
  // "<METHOD> <path>" → number of requests received (online or not), so a
  // test can prove how often the driver pulled the composition (#808).
  const requestCounts = new Map<string, number>();

  const server = http.createServer((req, res) => {
    const { method, url } = req;
    if (!url) {
      res.statusCode = 400;
      return res.end("bad request");
    }
    const key = `${method} ${url.split("?")[0]}`;
    requestCounts.set(key, (requestCounts.get(key) ?? 0) + 1);

    if (!online) {
      res.statusCode = 503;
      return res.end("resolume offline");
    }

    // #808: the driver's 10 s liveness probe — the real `ProductInfo` shape.
    if (method === "GET" && url === "/api/v1/product") {
      res.writeHead(200, { "content-type": "application/json" });
      res.end(
        JSON.stringify({ name: "Arena", major: 7, minor: 13, micro: 2, revision: 0 }),
      );
      return;
    }

    // #808: the driver's deck check before every lyric/Bible push. The one
    // mock deck is always selected; any other id is a 404, as on Arena. It
    // must come before the prefix-matched composition route below.
    const deckCheck =
      method === "GET"
        ? /^\/api\/v1\/composition\/decks\/by-id\/(\d+)$/.exec(url)
        : null;
    if (deckCheck) {
      if (Number(deckCheck[1]) !== MOCK_DECK_ID) {
        res.statusCode = 404;
        return res.end("not found");
      }
      res.writeHead(200, { "content-type": "application/json" });
      res.end(JSON.stringify(mockDeck));
      return;
    }

    if (method === "GET" && url.startsWith("/api/v1/composition")) {
      res.writeHead(200, { "content-type": "application/json" });
      const body = {
        decks: [mockDeck],
        layers: [
          {
            clips: [
              clip(100, "#main-a", 1),
              clip(101, "#main-b", 2),
              clip(200, "#translate-a", 10),
              clip(201, "#translate-b", 20),
              clip(300, "#bible-a", 30),
              clip(301, "#bible-b", 31),
              clip(400, "#bible-translate-a", 40),
              clip(401, "#bible-translate-b", 41),
              clip(600, "#timer", 60),
              clip(700, "#song-name", undefined),
              clip(701, "#band-name", undefined),
            ],
          },
        ],
      };
      const payload = JSON.stringify(body);
      res.end(payload);
      return;
    }

    if (method === "PUT" && url.startsWith("/api/v1/parameter/by-id/")) {
      res.statusCode = 200;
      res.end();
      return;
    }

    if (
      method === "POST" &&
      url.startsWith("/api/v1/composition/clips/by-id/")
    ) {
      res.statusCode = 200;
      res.end();
      return;
    }

    res.statusCode = 404;
    res.end("not found");
  });

  function clip(id: number, name: string, param?: number) {
    const sourceparams = param
      ? {
          text: {
            valuetype: "ParamText",
            id: param,
          },
        }
      : {};

    return {
      id,
      name: { value: name },
      video: { sourceparams },
    };
  }

  await new Promise<void>((resolve, reject) => {
    server.listen(0, "127.0.0.1", (err?: Error) => {
      if (err) reject(err);
      else resolve();
    });
  });

  const address = server.address() as AddressInfo;

  return {
    port: address.port,
    setOnline: (value: boolean) => {
      online = value;
    },
    requestCount: (method: string, path: string) =>
      requestCounts.get(`${method} ${path}`) ?? 0,
    close: () =>
      new Promise<void>((resolve, reject) => {
        server.close((err) => {
          if (err) reject(err);
          else resolve();
        });
      }),
  };
}

/**
 * Assert that the version label on the current page exists, has the expected
 * format, and matches the backend `/healthz` response.
 *
 * Format: `v<major>.<minor>.<patch>(-dev.<n>)?( (<channel>))?`
 * Examples: `v0.4.52`, `v0.4.52 (dev)`, `v0.4.52-dev.3 (dev)`
 *
 * Frontend version MUST equal `/healthz` `version` field — single source of
 * truth. Channel suffix appears only for non-release builds.
 */
export async function assertVersionLabel(
  page: Page,
  baseURL: string,
): Promise<void> {
  const versionEl = page.locator('[data-testid="version"]').first();
  await expect(versionEl).toBeVisible({ timeout: 10_000 });
  // VersionLabel renders an empty <span> immediately; the version text
  // populates asynchronously after /healthz resolves. Wait for non-empty
  // text before reading, otherwise the assertion races with the WASM fetch.
  await expect(versionEl).not.toHaveText("", { timeout: 10_000 });

  const text = (await versionEl.textContent())?.trim() ?? "";
  expect(text).toMatch(/^v\d+\.\d+\.\d+(-dev\.\d+)?(\s\(\w+\))?$/);

  const healthRes = await page.request.get(
    new URL("/healthz", baseURL).toString(),
  );
  const health = (await healthRes.json()) as {
    version: string;
    channel: string;
  };
  const expected =
    health.channel === "release" || health.channel === ""
      ? `v${health.version}`
      : `v${health.version} (${health.channel})`;
  expect(text).toBe(expected);
}

/**
 * What Ableton sends for slide `index`: a real OSC packet with note 20 and, as
 * in production, the velocity `index + 1`.
 */
export function sendAbletonNote(oscPort: number, index: number): Promise<void> {
  const pad = (text: string) => {
    const raw = Buffer.from(`${text}\0`);
    return Buffer.concat([raw, Buffer.alloc((4 - (raw.length % 4)) % 4)]);
  };
  const int = (value: number) => {
    const raw = Buffer.alloc(4);
    raw.writeInt32BE(value);
    return raw;
  };
  const packet = Buffer.concat([pad("/note"), pad(",ii"), int(20), int(index + 1)]);
  const socket = dgram.createSocket("udp4");
  return new Promise((resolve, reject) => {
    socket.send(packet, oscPort, "127.0.0.1", (err) => {
      socket.close();
      if (err) reject(err);
      else resolve();
    });
  });
}

export async function startMockAbleSet(): Promise<MockAbleSetHandle> {
  let activeId = "song-1";
  let activeName = "014 Hlboká studňa za dverami";
  let activeOrder: number | undefined = 5;
  let setlist: MockAbleSetSong[] | undefined;
  let latencyMs = 0;
  let onceId: string | undefined;

  const server = http.createServer((req, res) => {
    const { method, url } = req;
    if (!url) {
      res.statusCode = 400;
      return res.end("bad request");
    }
    if (method === "GET" && url.startsWith("/api/setlist")) {
      const payload = {
        activeSongId: onceId ?? activeId,
        songs: setlist
          ? setlist.map((song, order) => ({
              id: song.id,
              meta: { name: song.name, raw: song.name },
              internalMeta: { order },
            }))
          : [
              {
                id: activeId,
                meta: { name: activeName, raw: activeName },
                internalMeta:
                  activeOrder != null ? { order: activeOrder } : undefined,
              },
            ],
      };
      onceId = undefined;
      const body = JSON.stringify(payload);
      // #1095: like the real one (Express), a weak ETag of the content, and a
      // 304 without a body for a request that already has this setlist.
      const etag = `W/"${createHash("sha1").update(body).digest("base64")}"`;
      const answer = () => {
        if (req.headers["if-none-match"] === etag) {
          res.writeHead(304, { etag });
          res.end();
          return;
        }
        res.writeHead(200, { "content-type": "application/json", etag });
        res.end(body);
      };
      if (latencyMs > 0) setTimeout(answer, latencyMs);
      else answer();
      return;
    }
    res.statusCode = 404;
    res.end("not found");
  });

  await new Promise<void>((resolve, reject) => {
    server.listen(0, "127.0.0.1", (err?: Error) =>
      err ? reject(err) : resolve(),
    );
  });
  const address = server.address() as AddressInfo;
  return {
    port: address.port,
    setActiveSong: (name: string, id = "song-1", order = 0) => {
      activeName = name;
      activeId = id;
      activeOrder = order;
      setlist = undefined;
    },
    setSetlist: (songs, id) => {
      setlist = songs;
      activeId = id;
    },
    setActiveId: (id) => {
      activeId = id;
    },
    nameOnce: (id) => {
      onceId = id;
    },
    setLatency: (ms) => {
      latencyMs = ms;
    },
    close: () =>
      new Promise<void>((resolve, reject) => {
        server.close((err) => (err ? reject(err) : resolve()));
      }),
  };
}

// ─── Device profiles + phone/tablet fit checks (A+B spec §11; first used by #852) ───

/** iPhone-class phone, portrait. */
export const PHONE_390 = {
  viewport: { width: 390, height: 844 },
  deviceScaleFactor: 3,
  isMobile: true,
  hasTouch: true,
  userAgent:
    "Mozilla/5.0 (iPhone; CPU iPhone OS 17_5 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/17.5 Mobile/15E148 Safari/604.1",
};

/** Small Android phone, portrait (#850 S4; 360x740 is shorter than the spec's 360x800). */
export const PHONE_360 = { ...PHONE_390, viewport: { width: 360, height: 740 } };

/** A phone turned sideways (#850 S4): the phone shell via a coarse pointer. */
export const PHONE_LANDSCAPE = { ...PHONE_390, viewport: { width: 844, height: 390 } };

/** Landscape tablet, touch (#852 interpreter target, spec §8.2). */
export const TABLET_1180 = {
  viewport: { width: 1180, height: 820 },
  deviceScaleFactor: 2,
  isMobile: true,
  hasTouch: true,
};

/** No visible element reaches past the right edge and the page is not wider than the viewport. */
export async function assertNoHorizontalOverflow(page: Page): Promise<void> {
  // The verses of a chapter are one row on a phone, moved sideways with a finger
  // inside its own box: that box counts, its verses do not.
  const goesSideways = '[data-role="chapter"] *';
  const report = await page.evaluate((goesSideways) => {
    const width = window.innerWidth;
    const pageOverflow =
      Math.max(document.documentElement.scrollWidth, document.body.scrollWidth) - width;
    const offenders = Array.from(document.body.querySelectorAll<HTMLElement>("*"))
      .filter((el) => {
        const rect = el.getBoundingClientRect();
        if (el.matches(goesSideways)) return false;
        return rect.width > 0 && rect.height > 0 && rect.right > width + 1;
      })
      .slice(0, 5)
      .map(
        (el) =>
          `${el.tagName.toLowerCase()}[data-role=${el.dataset.role ?? ""}] right=${Math.round(
            el.getBoundingClientRect().right,
          )}`,
      );
    return { pageOverflow, offenders };
  }, goesSideways);
  expect(report.offenders, "elements past the right edge").toEqual([]);
  expect(report.pageOverflow, "page wider than the viewport").toBeLessThanOrEqual(0);
}

/** Every element the locator matches has a computed font size ≥ `minPx` (iOS zooms below 16 px). */
export async function assertMinFontSize(locator: Locator, minPx: number): Promise<void> {
  const sizes = await locator.evaluateAll((els) =>
    els.map((el) => parseFloat(getComputedStyle(el).fontSize)),
  );
  expect(sizes.length, "the locator must match something").toBeGreaterThan(0);
  for (const size of sizes) expect(size).toBeGreaterThanOrEqual(minPx);
}

/** Every element the locator matches is at least `minPx` × `minPx`. */
export async function assertMinTapTarget(locator: Locator, minPx: number): Promise<void> {
  const boxes = await locator.evaluateAll((els) =>
    els.map((el) => {
      const rect = el.getBoundingClientRect();
      return { w: rect.width, h: rect.height };
    }),
  );
  expect(boxes.length, "the locator must match something").toBeGreaterThan(0);
  for (const box of boxes) {
    expect(box.w).toBeGreaterThanOrEqual(minPx);
    expect(box.h).toBeGreaterThanOrEqual(minPx);
  }
}

/**
 * A one-finger drag through CDP touch events (Playwright's touchscreen only
 * taps). `whileHeld` runs after the last move and BEFORE the finger lifts, so
 * a test can assert what the page shows mid-drag.
 */
export async function touchDrag(
  page: Page,
  from: { x: number; y: number },
  to: { x: number; y: number },
  steps = 8,
  whileHeld?: () => Promise<void>,
): Promise<void> {
  const cdp = await page.context().newCDPSession(page);
  await cdp.send("Input.dispatchTouchEvent", {
    type: "touchStart",
    touchPoints: [{ x: from.x, y: from.y }],
  });
  for (let i = 1; i <= steps; i += 1) {
    await cdp.send("Input.dispatchTouchEvent", {
      type: "touchMove",
      touchPoints: [
        {
          x: from.x + ((to.x - from.x) * i) / steps,
          y: from.y + ((to.y - from.y) * i) / steps,
        },
      ],
    });
  }
  try {
    if (whileHeld) await whileHeld();
  } finally {
    await cdp.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
    await cdp.detach();
  }
}

/** The two references of the ready verse, read from its fields in Úprava. */
export async function readyReferences(page: Page) {
  const mode = (name: string) =>
    page.locator(`[data-role="mode-toggle"][data-mode="${name}"]`);
  await mode("edit").click();
  const card = page.locator('[data-role="slide-card"][data-ready="true"]').first();
  const main = await card.locator('[data-role="slide-main-ref"]').inputValue();
  const second = await card.locator('[data-role="slide-translation-ref"]').inputValue();
  await mode("live").click();
  await expect(card.locator('[data-role="slide-trigger-zone"]')).toBeVisible();
  return { main, second };
}

/** Two taps by a finger that is slow: the second one is still down when the
 *  moment without taps is over. */
export async function slowDoubleTap(page: Page, at: { x: number; y: number }): Promise<void> {
  const touch = await page.context().newCDPSession(page);
  for (const held of [60, 300]) {
    await touch.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x: at.x, y: at.y }] });
    await page.waitForTimeout(held);
    await touch.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
    await page.waitForTimeout(150);
  }
  await touch.detach();
}
