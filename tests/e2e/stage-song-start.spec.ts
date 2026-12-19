import { test, expect, type Page } from "@playwright/test";
import dgram from "dgram";
import {
  deriveTestConfig,
  refreshDevData,
  startMockAbleSet,
  startTestServer,
  stopServer,
  type MockAbleSetHandle,
  type ServerHandle,
} from "./support";

/**
 * #1010: at a song start the stage display must never show another song's
 * text, singers or next text, nor one song's name with another song's slide.
 *
 * The real chain: OSC UDP notes and AbleSet's HTTP setlist into the server,
 * its live socket into the real /stage page (`worship-snv`). Two recorders
 * run for the whole scenario, so a wrong state that lasts one frame fails:
 *  - the page: every state of the six boxes (a MutationObserver, read once the
 *    page finished applying the update, plus one read per animation frame);
 *  - the wire: every `stage` frame the page's socket received.
 */

const ALPHA = "901 Alpha Song";
const BETA = "902 Beta Song";
const GAMMA = "903 Gamma Song";
/** In AbleSet's setlist, but not in Presenter. */
const FOREIGN = "950 Foreign Song";
const SETLIST = [ALPHA, BETA, GAMMA, FOREIGN].map((name) => ({ id: name, name }));
const WORDS = ["alpha", "beta", "gamma"];

/** The six boxes of worship-snv, as the display shows them (lower case). */
type StageBoxes = {
  song: string;
  group: string;
  text: string;
  nextSong: string;
  nextGroup: string;
  nextText: string;
};

type Recorded = StageBoxes & { source: "page" | "wire" };

const LIBRARY = "_E2E Song Start #1010";

let server: ServerHandle | undefined;
let ableSet: MockAbleSetHandle | undefined;
let baseURL = "";
let oscPort = 0;
let libraryId = "";
const presentationIds: Record<string, { id: string; slides: string[] }> = {};

test.describe.configure({ timeout: 180_000 });

async function api(path: string, method = "GET", body?: unknown) {
  const res = await fetch(new URL(path, baseURL).toString(), {
    method,
    headers: { "Content-Type": "application/json", Accept: "application/json" },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  expect(res.ok, `${method} ${path}: ${res.status}`).toBeTruthy();
  return res.status === 204 ? null : res.json();
}

test.beforeAll(async ({}, testInfo) => {
  const cfg = deriveTestConfig(testInfo);
  baseURL = cfg.baseURL;
  oscPort = cfg.oscPort;
  await refreshDevData(cfg.dbUrl);
  server = await startTestServer(cfg.port, cfg.dbUrl, cfg.oscPort);
  ableSet = await startMockAbleSet();
  ableSet.setSetlist(SETLIST, ALPHA);

  const library = await api("/libraries", "POST", { name: LIBRARY });
  libraryId = library.id;
  for (const [i, name] of [ALPHA, BETA, GAMMA].entries()) {
    const word = WORDS[i];
    // The shape of the six songs of 29.11: slide 0 has no text, only the
    // singers' group; the first text is slide 1.
    const created = await api(
      `/libraries/${library.id}/presentations`,
      "POST",
      {
        name,
        slides: [
          { main: "", group: `${word} singers` },
          { main: `${word} first line`, group: `${word} singers` },
          { main: `${word} second line`, group: `${word} choir` },
          { main: `${word} third line`, group: `${word} choir` },
        ],
      },
    );
    presentationIds[word] = {
      id: created.presentation.id,
      slides: created.presentation.slides.map((s: { id: string }) => s.id),
    };
  }

  await api("/integrations/ableset/settings", "PUT", {
    enabled: true,
    host: "127.0.0.1",
    httpPort: ableSet.port,
    oscPort,
    libraryName: LIBRARY,
    songPrefixLength: 3,
  });
  // Production's mode: velocity 1 is the first slide.
  await api("/integrations/osc/settings", "PUT", {
    enabled: true,
    listenPort: oscPort,
    addressPattern: "/note",
    velocityMode: "one_based",
  });
  await api("/stage/layout", "POST", { code: "worship-snv" });
});

test.afterAll(async () => {
  await stopServer(server);
  await ableSet?.close();
});

/** Send a real OSC packet: note 20, the velocity of slide `index`. */
function sendNote(index: number): Promise<void> {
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

/**
 * Record every state of the six boxes. One live frame updates them in several
 * DOM writes inside one task; the display paints only after all of them, so a
 * state is read in a NEW task after the mutation (and on every animation
 * frame, which is what the display really painted).
 */
async function recordPage(page: Page) {
  await page.evaluate(() => {
    const read = (box: string) =>
      (
        document.querySelector(
          `.stage__${box} .stage__slide-text, .stage__${box} .stage__group-pill, .stage__${box} .stage__song-name-text`,
        )?.textContent ?? "missing"
      )
        .replace(/\s+/g, " ")
        .trim()
        .toLowerCase();
    const states: Record<string, string>[] = [];
    (window as any).__songStartStates = states;
    let last = "";
    const record = () => {
      const state = {
        song: read("current-song"),
        group: read("current-group"),
        text: read("current-slide"),
        nextSong: read("next-song"),
        nextGroup: read("next-group"),
        nextText: read("next-slide"),
      };
      const key = JSON.stringify(state);
      if (key !== last) {
        last = key;
        states.push(state);
      }
    };
    const channel = new MessageChannel();
    channel.port1.onmessage = record;
    new MutationObserver(() => channel.port2.postMessage(null)).observe(document.body, {
      childList: true,
      characterData: true,
      subtree: true,
    });
    const everyFrame = () => {
      record();
      requestAnimationFrame(everyFrame);
    };
    everyFrame();
  });
}

class Stage {
  readonly console: string[] = [];
  private wire: Recorded[] = [];
  private pageMark = 0;

  private constructor(readonly page: Page) {}

  /** Open /stage with both recorders on, Alpha's second line on the display. */
  static async playingAlpha(page: Page): Promise<Stage> {
    const stage = new Stage(page);
    page.on("console", (msg) => {
      if (msg.type() === "error" || msg.type() === "warning") {
        stage.console.push(`[${msg.type()}] ${msg.text()}`);
      }
    });
    page.on("pageerror", (err) => stage.console.push(`[pageerror] ${err.message}`));
    page.on("websocket", (ws) => {
      ws.on("framereceived", (frame) => stage.onFrame(String(frame.payload)));
    });

    ableSet!.setLatency(0);
    ableSet!.setActiveId(ALPHA);
    await expect
      .poll(async () => (await api("/integrations/ableset/status")).lastSong?.prefix, {
        timeout: 30_000,
      })
      .toBe("901");
    await page.goto(new URL("/stage", baseURL).toString(), { waitUntil: "domcontentloaded" });
    await page.waitForSelector('body[data-wasm-ready="true"]', { timeout: 30_000 });
    await page.waitForFunction(
      () => window.__presenterStageConnectionState === "connected",
      undefined,
      { timeout: 30_000 },
    );
    await sendNote(2);
    await stage.expectBoxes({
      song: ALPHA,
      group: "alpha choir",
      text: "alpha second line",
      nextSong: BETA,
    });
    await recordPage(page);
    // The song is mid-way: its own start is long over.
    await page.waitForTimeout(1500);
    await stage.mark();
    return stage;
  }

  private onFrame(payload: string) {
    let message: any;
    try {
      message = JSON.parse(payload);
    } catch {
      return; // not a JSON frame
    }
    if (message.type !== "stage") return;
    const s = message.snapshot;
    const lower = (value: unknown) => String(value ?? "").toLowerCase();
    this.wire.push({
      source: "wire",
      song: lower(s.songName),
      group: lower(s.current?.group),
      text: lower(s.current?.main),
      nextSong: lower(s.nextSongName),
      nextGroup: lower(s.next?.group),
      nextText: lower(s.next?.main),
    });
  }

  /** Forget everything recorded so far, except the state on the display. */
  async mark(pageMark?: number) {
    this.wire = [];
    this.pageMark =
      pageMark ?? (await this.page.evaluate(() => (window as any).__songStartStates.length));
  }

  /** Every state of the page since the last [`mark`]. */
  recordedPage(): Promise<StageBoxes[]> {
    return this.page.evaluate(
      (from) => (window as any).__songStartStates.slice(from),
      this.pageMark,
    );
  }

  /** Every state since the last [`mark`], on the page and on the wire. */
  async recorded(): Promise<Recorded[]> {
    const states = await this.recordedPage();
    expect(states.length, "the page recorder saw the song start").toBeGreaterThan(0);
    expect(this.wire.length, "the wire recorder saw the song start").toBeGreaterThan(0);
    return [...states.map((state) => ({ ...state, source: "page" as const })), ...this.wire];
  }

  async expectBoxes(expected: Partial<StageBoxes>, timeout = 10_000) {
    const boxes: Record<keyof StageBoxes, string> = {
      song: ".stage__current-song .stage__song-name-text",
      group: ".stage__current-group .stage__group-pill",
      text: ".stage__current-slide .stage__slide-text",
      nextSong: ".stage__next-song .stage__song-name-text",
      nextGroup: ".stage__next-group .stage__group-pill",
      nextText: ".stage__next-slide .stage__slide-text",
    };
    for (const [box, text] of Object.entries(expected)) {
      await expect(this.page.locator(boxes[box as keyof StageBoxes])).toHaveText(
        new RegExp(`^\\s*${text.split(" ").join("\\s+")}\\s*$`, "i"),
        { timeout },
      );
    }
  }

  /** The display settled on a song's first slide: its singers, no text yet. */
  async expectFirstSlide(name: string, word: string) {
    await this.expectBoxes({
      song: name,
      group: `${word} singers`,
      text: "",
      nextText: `${word} first line`,
    });
  }
}

/** The songs a state shows. The next song's NAME is another song by design. */
function songsIn(state: StageBoxes): string[] {
  const all = [state.song, state.group, state.text, state.nextGroup, state.nextText].join("|");
  return WORDS.filter((word) => all.includes(word));
}

/** Two songs in one state, or a next song that does not follow the song shown. */
function isMixed(state: StageBoxes): boolean {
  const songs = songsIn(state);
  if (songs.length > 1) return true;
  if (state.nextSong === "" || state.nextSong.includes("foreign")) {
    return state.nextSong !== "" && songs[0] !== "gamma";
  }
  const next = WORDS.findIndex((word) => state.nextSong.includes(word));
  return songs[0] === undefined || WORDS.indexOf(songs[0]) !== next - 1;
}

const ofOtherSongs = (states: Recorded[], allowed: string) =>
  states.filter((state) => songsIn(state).some((song) => song !== allowed));

// 100 ms leaves 0.3 s of the 0.4 s wait for a slow runner; its exact edge is
// pinned by the pure tests of `osc/song_start.rs`.
for (const delay of [0, 100]) {
  test(`a first note ${delay} ms before AbleSet's song change shows only the new song`, async ({
    page,
  }) => {
    const stage = await Stage.playingAlpha(page);

    await sendNote(0);
    if (delay > 0) await page.waitForTimeout(delay);
    ableSet!.setActiveId(BETA);
    await stage.expectFirstSlide(BETA, "beta");
    await page.waitForTimeout(700);

    const states = await stage.recorded();
    expect(ofOtherSongs(states, "beta"), "another song was shown").toEqual([]);
    expect(states.filter(isMixed), "two songs in one state").toEqual([]);

    // The song goes on as usual.
    await sendNote(1);
    await stage.expectBoxes({ text: "beta first line", nextText: "beta second line" });
    expect(stage.console).toEqual([]);
  });
}

test("a song change AbleSet reports after the wait corrects the first slide", async ({ page }) => {
  const stage = await Stage.playingAlpha(page);

  await sendNote(0);
  await stage.expectFirstSlide(ALPHA, "alpha");
  ableSet!.setActiveId(BETA);
  await stage.expectFirstSlide(BETA, "beta");

  const states = await stage.recorded();
  expect(states.filter(isMixed), "two songs in one state").toEqual([]);
  expect(stage.console).toEqual([]);
});

// #1095, the owner's case: AbleSet could not be read at the start of a song,
// and the whole song ran under the previous one's number.
test("a song played while AbleSet is silent is right as soon as it answers", async ({ page }) => {
  const stage = await Stage.playingAlpha(page);
  ableSet!.setLatency(30_000);
  ableSet!.setActiveId(BETA);
  try {
    // Nobody can know better: the last known song.
    await sendNote(0);
    await stage.expectFirstSlide(ALPHA, "alpha");
    await sendNote(1);
    await stage.expectBoxes({ song: ALPHA, text: "alpha first line" });
    await sendNote(2);
    await stage.expectBoxes({ song: ALPHA, text: "alpha second line" });
    await stage.mark();
  } finally {
    ableSet!.setLatency(0);
  }
  // The slide the song has reached, not its first one and not an empty stage.
  await stage.expectBoxes({
    song: BETA,
    group: "beta choir",
    text: "beta second line",
    nextText: "beta third line",
    nextSong: GAMMA,
  });
  const states = await stage.recorded();
  expect(states.filter(isMixed), "two songs in one state").toEqual([]);

  // The song goes on as usual.
  await sendNote(3);
  await stage.expectBoxes({ song: BETA, text: "beta third line" });
  expect(stage.console).toEqual([]);
});

test("a song change before the first note clears the old text and never mixes two songs", async ({
  page,
}) => {
  const stage = await Stage.playingAlpha(page);

  ableSet!.setActiveId(BETA);
  await stage.expectBoxes({
    song: BETA,
    nextSong: GAMMA,
    text: "",
    group: "",
    nextText: "",
    nextGroup: "",
  });
  await sendNote(0);
  await stage.expectFirstSlide(BETA, "beta");
  await sendNote(1);
  await stage.expectBoxes({ text: "beta first line" });

  const states = await stage.recorded();
  expect(states.filter(isMixed), "two songs in one state").toEqual([]);
  expect(ofOtherSongs(states, "beta").filter((state) => songsIn(state)[0] !== "alpha")).toEqual(
    [],
  );
  expect(stage.console).toEqual([]);
});

test("slow AbleSet answers and quick first notes still show only the new song", async ({
  page,
}) => {
  const stage = await Stage.playingAlpha(page);
  ableSet!.setLatency(400);
  await page.waitForTimeout(600);
  await stage.mark();

  await sendNote(0);
  await page.waitForTimeout(250);
  ableSet!.setActiveId(BETA);
  await page.waitForTimeout(100);
  // The first text comes while the song start is still undecided.
  await sendNote(1);
  await stage.expectBoxes({
    song: BETA,
    text: "beta first line",
    nextText: "beta second line",
  });
  await page.waitForTimeout(900);

  const states = await stage.recorded();
  expect(ofOtherSongs(states, "beta"), "another song was shown").toEqual([]);
  expect(states.filter(isMixed), "two songs in one state").toEqual([]);
  expect(stage.console).toEqual([]);
});

test("a restart of the same song shows its first slide again", async ({ page }) => {
  const stage = await Stage.playingAlpha(page);

  await sendNote(0);
  await stage.expectFirstSlide(ALPHA, "alpha");
  await sendNote(1);
  await stage.expectBoxes({ song: ALPHA, text: "alpha first line", nextSong: BETA });

  const states = await stage.recorded();
  expect(ofOtherSongs(states, "alpha")).toEqual([]);
  expect(states.filter(isMixed)).toEqual([]);
  expect(stage.console).toEqual([]);
});

test("a slide the operator clicks during a song start stays, under its own name", async ({
  page,
}) => {
  const stage = await Stage.playingAlpha(page);

  await sendNote(0);
  await page.waitForTimeout(200);
  await stage.mark();
  const gamma = presentationIds.gamma;
  await api("/stage/state", "POST", {
    presentationId: gamma.id,
    currentSlideId: gamma.slides[1],
    nextSlideId: gamma.slides[2],
  });
  await stage.expectBoxes({ song: "Gamma Song", text: "gamma first line", nextSong: "" });
  ableSet!.setActiveId(BETA);
  await expect
    .poll(async () => (await api("/integrations/ableset/status")).lastSong?.prefix)
    .toBe("902");
  await page.waitForTimeout(2500);

  await stage.expectBoxes({
    song: "Gamma Song",
    text: "gamma first line",
    nextText: "gamma second line",
    nextSong: "",
  });
  const states = await stage.recorded();
  expect(ofOtherSongs(states, "gamma")).toEqual([]);
  expect(states.filter(isMixed)).toEqual([]);
  expect(stage.console).toEqual([]);
});

test("a song AbleSet names for a moment does not cost the text on the stage", async ({ page }) => {
  const stage = await Stage.playingAlpha(page);

  ableSet!.nameOnce(BETA);
  // The stage was cleared for Beta, then Alpha's line is back.
  await expect
    .poll(async () => (await stage.recordedPage()).some((state) => state.song.includes("beta")))
    .toBe(true);
  await stage.expectBoxes({
    song: ALPHA,
    text: "alpha second line",
    nextText: "alpha third line",
  });
  await page.waitForTimeout(700);
  await stage.expectBoxes({ text: "alpha second line" });

  const states = await stage.recorded();
  expect(states.filter(isMixed)).toEqual([]);
  expect(stage.console).toEqual([]);
});

test("a first note of a song Presenter lacks never blanks the operator's slide", async ({
  page,
}) => {
  const stage = await Stage.playingAlpha(page);
  const gamma = presentationIds.gamma;
  await api("/stage/state", "POST", {
    presentationId: gamma.id,
    currentSlideId: gamma.slides[1],
    nextSlideId: gamma.slides[2],
  });
  await stage.expectBoxes({ song: "Gamma Song", text: "gamma first line" });
  ableSet!.setActiveId(FOREIGN);
  await expect
    .poll(async () => (await api("/integrations/ableset/status")).lastSong?.prefix)
    .toBe("950");
  // A change this recent would decide the note at once, without any wait.
  await page.waitForTimeout(1800);
  // Nothing may change from here on, so record the display from this state.
  await recordPage(page);
  await stage.mark(0);

  await sendNote(0);
  await page.waitForTimeout(2500);

  const states = await stage.recordedPage();
  expect(states.length).toBeGreaterThan(0);
  expect(states.filter((state) => state.text !== "gamma first line")).toEqual([]);
  expect(stage.console).toEqual([]);
});

test("a layout chosen during a song start stays, and the first slide still shows", async ({
  page,
}) => {
  const stage = await Stage.playingAlpha(page);
  const { id, slides } = presentationIds.beta;
  const marker = `/presentations/${id}/slides/${slides[0]}/stage-layout`;
  await api(marker, "PUT", { layoutCode: "worship-snv" });
  try {
    await sendNote(0);
    await page.waitForTimeout(300);
    await api("/stage/layout", "POST", { code: "preach" });
    ableSet!.setActiveId(BETA);
    await expect
      .poll(async () => (await api("/stage/snapshot")).currentSlideId)
      .toBe(slides[0]);
    await page.waitForTimeout(500);
    await expect(page.locator("body")).toHaveAttribute("data-layout-code", "preach");
    expect((await api("/stage/layout")).code).toBe("preach");
    expect(stage.console).toEqual([]);
  } finally {
    await api(marker, "PUT", { layoutCode: null });
    await api("/stage/layout", "POST", { code: "worship-snv" });
  }
});

/** The operator on Piesne in Live mode, and every slide it sends. */
async function openOperator(page: Page) {
  const console: string[] = [];
  page.on("console", (msg) => {
    if (msg.type() === "error" || msg.type() === "warning") {
      console.push(`[${msg.type()}] ${msg.text()}`);
    }
  });
  page.on("pageerror", (err) => console.push(`[pageerror] ${err.message}`));
  const sent: string[] = [];
  page.on("request", (request) => {
    if (request.method() === "POST" && new URL(request.url()).pathname === "/stage/state") {
      sent.push(request.postDataJSON().currentSlideId);
    }
  });
  // The last stage frame this page's own socket delivered (not the preview's).
  const stage: { pending: boolean; slide: string | null } = { pending: false, slide: null };
  page.on("websocket", (ws) => {
    if (ws.url().includes("preview")) return;
    ws.on("framereceived", (frame) => {
      let message: any;
      try {
        message = JSON.parse(String(frame.payload));
      } catch {
        return; // not a JSON frame
      }
      if (message.type !== "stage") return;
      stage.slide = message.snapshot.currentSlideId ?? null;
      stage.pending = message.snapshot.songName === undefined && stage.slide === null;
    });
  });
  await page.goto(new URL("/ui/operator", baseURL).toString(), { waitUntil: "domcontentloaded" });
  await page.waitForSelector('body[data-wasm-ready="true"]', { timeout: 30_000 });
  const worship = page.locator('[data-view-panel="worship"]');
  // Only favourites are listed outside this dialog.
  await page.locator('[data-role="library-more"]').click();
  await page
    .locator(`[data-role="library-row"][data-library-id="${libraryId}"] .operator__list-button`)
    .click();
  await expect(page.locator("body")).toHaveAttribute("data-mode", "live");
  const open = async (song: "alpha" | "beta" | "gamma") => {
    const name = { alpha: ALPHA, beta: BETA, gamma: GAMMA }[song];
    await worship.locator('[data-role="presentation-item"]', { hasText: name }).click();
    const first = presentationIds[song].slides[0];
    await expect(worship.locator(`[data-slide-id="${first}"]`)).toBeVisible();
  };
  const press = async (key: "ArrowRight" | "ArrowLeft") => {
    await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
    await page.keyboard.press(key);
  };
  return { console, sent, stage, open, press, worship };
}

test("the arrow keys never start a song by accident from an emptied stage, and still start one the operator opened", async ({
  page,
}) => {
  ableSet!.setLatency(0);
  ableSet!.setActiveId(ALPHA);
  await expect
    .poll(async () => (await api("/integrations/ableset/status")).lastSong?.prefix)
    .toBe("901");
  await api("/integrations/ableset/follow", "POST", { enabled: true });
  try {
    const operator = await openOperator(page);
    await operator.open("alpha");
    const slidesOf = (song: string) => presentationIds[song].slides;
    await expect(page.locator('[data-role="ableset-follow"]')).toHaveAttribute("data-state", "on");
    await sendNote(2);
    await expect.poll(() => operator.stage.slide).toBe(slidesOf("alpha")[2]);

    // AbleSet moves on: the stage is cleared and Follow opens Beta.
    ableSet!.setActiveId(BETA);
    await expect(
      operator.worship.locator(`[data-slide-id="${slidesOf("beta")[0]}"]`),
    ).toBeVisible();
    await expect.poll(() => operator.stage.slide).toBe(null);
    await operator.press("ArrowRight");
    await operator.press("ArrowLeft");
    await page.waitForTimeout(500);
    expect(operator.sent, "an arrow started the song Follow opened").toEqual([]);
    expect((await api("/stage/snapshot")).currentSlideId ?? null).toBe(null);

    // The wanted use: open a song and press → on the empty stage, then go on.
    await operator.open("gamma");
    await operator.press("ArrowLeft");
    await operator.press("ArrowRight");
    await expect.poll(() => operator.sent).toEqual([slidesOf("gamma")[0]]);
    await expect.poll(() => operator.stage.slide).toBe(slidesOf("gamma")[0]);
    await operator.press("ArrowRight");
    await expect
      .poll(() => operator.sent)
      .toEqual([slidesOf("gamma")[0], slidesOf("gamma")[1]]);
    await expect.poll(() => operator.stage.slide).toBe(slidesOf("gamma")[1]);

    // Swept in the middle of the song: → must not jump back to its start.
    await api("/stage/clear", "POST");
    await expect.poll(() => operator.stage.slide).toBe(null);
    await operator.press("ArrowRight");
    await operator.press("ArrowLeft");
    await page.waitForTimeout(500);
    expect(operator.sent.length, "an arrow restarted a swept song").toBe(2);
    expect(operator.console).toEqual([]);
  } finally {
    await api("/integrations/ableset/follow", "POST", { enabled: false });
  }
});

test("the arrow keys do nothing while a song start is undecided", async ({ page }) => {
  ableSet!.setLatency(0);
  ableSet!.setActiveId(ALPHA);
  await expect
    .poll(async () => (await api("/integrations/ableset/status")).lastSong?.prefix)
    .toBe("901");
  const operator = await openOperator(page);
  await sendNote(2);
  await expect.poll(() => operator.stage.slide).toBe(presentationIds.alpha.slides[2]);
  // Opened to be started: only the undecided stage may hold the arrow back.
  await operator.open("gamma");
  // The longest wait, so the keys surely land inside it.
  ableSet!.setLatency(5000);
  try {
    await sendNote(0);
    await expect.poll(() => operator.stage.pending).toBe(true);
    await operator.press("ArrowRight");
    await operator.press("ArrowLeft");
    await page.waitForTimeout(400);
    expect(operator.sent, "an arrow sent a slide during a song start").toEqual([]);
    expect(operator.stage.pending, "the keys came inside the wait").toBe(true);
    expect(operator.console).toEqual([]);
  } finally {
    ableSet!.setLatency(0);
  }
});
