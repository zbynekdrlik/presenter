/**
 * #1009 — switching a verse on the Bible tablet: real browser, real server,
 * the real /stage page (layout "bible") and the embedded mock Resolume (the
 * production wall).
 *
 * The budget is a hard limit: the median of the switches ≤ 300 ms and every
 * switch < 1 s, from the tap's own input event to the verse painted on
 * /stage, with both pages' CPU throttled 4×. Never raise it and never let it
 * be retried: find what got slower.
 */
import {
  test,
  expect,
  type APIRequestContext,
  type Browser,
  type BrowserContext,
  type Locator,
  type Page,
  type Route,
  type WebSocketRoute,
} from "@playwright/test";
import { Worker } from "node:worker_threads";
import {
  attachConsoleErrorCollector,
  deriveTestConfig,
  refreshDevData,
  startTestServer,
  stopServer,
  type ServerHandle,
} from "./support";

// A retry could pass a missed budget or a lost race.
test.describe.configure({ timeout: 180_000, retries: 0 });

const MEDIAN_BUDGET_MS = 300;
const SWITCH_BUDGET_MS = 1_000;
const SWITCHES = 15;
const BURSTS = 3;
const BURST_TAPS = 4;
const CPU_SLOWDOWN = 4;

/** Must match state/wall_tap.rs. */
const ATTEMPT_PATIENCE_MS = 2_000;
const TAP_LIFETIME_MS = 10_000;

/**
 * A person sees another device's change and then taps. It takes longer than
 * the margins of the page's proof (a few ms), which a test can undercut.
 */
const PERSON_REACTS_MS = 500;

const MOCK_RESOLUME = "http://127.0.0.1:8091";
const TRIGGER = "**/bible/presentations/*/slides/*/trigger";

let server: ServerHandle | undefined;
let baseURL = "";

test.beforeAll(async ({}, testInfo) => {
  const config = deriveTestConfig(testInfo);
  baseURL = config.baseURL;
  await refreshDevData(config.dbUrl);
  server = await startTestServer(config.port, config.dbUrl, config.oscPort);
});

test.afterAll(async () => {
  await stopServer(server);
  server = undefined;
});

type Sermon = { id: string; slides: string[]; texts: string[] };

async function prepare(request: APIRequestContext, count: number): Promise<Sermon> {
  const run = `${Date.now()}-${Math.floor(Math.random() * 1e6)}`;
  const created = await request.post("/bible/presentations", {
    data: { name: `Verse switch ${run}` },
  });
  expect(created.ok()).toBeTruthy();
  const { id } = (await created.json()) as { id: string };
  const texts = Array.from({ length: count }, (_, n) => `Verš ${n + 1} (${run})`);
  const appended = await request.post(`/bible/presentations/${id}/append`, {
    data: {
      slides: texts.map((text, n) => ({
        bibleMain: text,
        bibleTranslation: "",
        bibleMainReference: `Žalm 119:${n + 1}`,
        bibleTranslationReference: "",
      })),
    },
  });
  expect(appended.ok()).toBeTruthy();
  const detail = await (await request.get(`/bible/presentations/${id}`)).json();
  const slides = (detail.slides as { id: string }[]).map((slide) => slide.id);
  return { id, slides, texts };
}

type Rig = {
  tablet: Page;
  stage: Page;
  request: APIRequestContext;
  sermon: Sermon;
  errors: string[];
  card: (n: number) => Locator;
  /**
   * Tablet sockets, newest last. A `deaf` one passes only heartbeats on (a
   * silent one is replaced by the app after 5 s, in the middle of a test);
   * what it did not pass on is in `kept`, for `flush`.
   */
  sockets: WebSocketRoute[];
  deaf: Set<WebSocketRoute>;
  /** Deliver everything a deaf socket kept, late. */
  flush: (ws: WebSocketRoute) => void;
  /** The newest socket has told the page everything that is on now. */
  liveFrame: () => Promise<void>;
  /** The tablet gets the next live event of this type. */
  nextEvent: (type: string) => Promise<void>;
  /** How many reads of the wall the tablet has sent. */
  wallReads: () => number;
};

/** A tablet (touch) with the sermon open and a stage display, both live. */
async function withRig(
  browser: Browser,
  count: number,
  run: (rig: Rig) => Promise<void>,
  beforeLoad: (tablet: Page) => Promise<void> = async () => {},
  /** Live events of these types never reach the tablet. */
  untold: string[] = [],
) {
  const contexts: BrowserContext[] = [];
  const open = async (options: Parameters<Browser["newContext"]>[0]) => {
    const context = await browser.newContext({ baseURL, ...options });
    contexts.push(context);
    return context;
  };
  try {
    const tabletContext = await open({
      viewport: { width: 1024, height: 768 },
      hasTouch: true,
    });
    const stageContext = await open({ viewport: { width: 1280, height: 720 } });
    const request = tabletContext.request;
    await request.post("/bible/clear");
    await request.post("/stage/layout", { data: { code: "bible" } });
    const sermon = await prepare(request, count);

    const errors: string[] = [];
    const tablet = await tabletContext.newPage();
    const stage = await stageContext.newPage();
    attachConsoleErrorCollector(tablet, errors);
    attachConsoleErrorCollector(stage, errors);

    const sockets: WebSocketRoute[] = [];
    const deaf = new Set<WebSocketRoute>();
    const kept = new Map<WebSocketRoute, (string | Buffer)[]>();
    const flush = (ws: WebSocketRoute) => {
      for (const message of kept.get(ws) ?? []) ws.send(message);
      kept.delete(ws);
    };
    let wallReads = 0;
    tablet.on("request", (sent) => {
      if (new URL(sent.url()).pathname === "/bible/wall") wallReads += 1;
    });
    let passedOn: (type: string) => void = () => {};
    const nextEvent = (type: string) =>
      new Promise<void>((resolve) => {
        passedOn = (passed) => {
          if (passed === type) resolve();
        };
      });
    const heard = new Set<WebSocketRoute>();
    const liveFrame = () =>
      expect.poll(() => heard.has(sockets[sockets.length - 1]), { timeout: 20_000 }).toBe(true);
    await tablet.routeWebSocket(/\/live\/ws/, (ws) => {
      sockets.push(ws);
      const upstream = ws.connectToServer();
      upstream.onMessage((message) => {
        const { type } = JSON.parse(message.toString()) as { type: string };
        if (untold.includes(type)) return;
        if (deaf.has(ws) && type !== "heartbeat") {
          kept.set(ws, [...(kept.get(ws) ?? []), message]);
          return;
        }
        ws.send(message);
        // The last of what the server tells a new socket.
        if (type === "broadcast_live") heard.add(ws);
        passedOn(type);
      });
    });

    await stage.goto("/stage");
    await stage.waitForFunction(() => window.__presenterStageConnectionState === "connected");
    await expect(stage.locator("body")).toHaveAttribute("data-layout-code", "bible");
    await beforeLoad(tablet);
    await tablet.goto("/ui/tablet");
    await tablet.locator(`[data-presentation-id="${sermon.id}"]`).tap();
    await expect(tablet.locator('[data-role="tablet-slide"]')).toHaveCount(count);
    // The tablet's worker has the scope /ui/tablet/, which /ui/tablet is not
    // in: it controls nothing. If that ever changes, every tap goes through
    // it, and page.route below cannot see through a worker.
    expect(await tablet.evaluate(() => navigator.serviceWorker.controller)).toBeNull();
    await liveFrame();

    const card = (n: number) => tablet.locator(`[data-slide-id="${sermon.slides[n]}"]`);
    await run({
      tablet,
      stage,
      request,
      sermon,
      errors,
      card,
      sockets,
      deaf,
      flush,
      liveFrame,
      nextEvent,
      wallReads: () => wallReads,
    });
    expect(errors).toEqual([]);
  } finally {
    for (const context of contexts) await context.close();
  }
}

/** Another device shows a verse, and a person has had time to see it. */
async function operatorShows(request: APIRequestContext, stage: Page, text: string) {
  const shown = await request.post("/bible/trigger-slide", {
    data: { mainText: text, mainReference: "Ján 1:1" },
  });
  expect(shown.ok()).toBeTruthy();
  await expect(verse(stage)).toHaveText(text);
  await stage.waitForTimeout(PERSON_REACTS_MS);
}

const verse = (stage: Page) => stage.locator(".stage__bible-text");
const toast = (tablet: Page) => tablet.locator('[data-role="toast"]');

/** The tablet's card is marked as on the wall, and as nothing else. */
/** What is written on the card besides the verse. */
function state(card: Locator): Locator {
  return card.locator('[data-role="slide-state"]');
}

async function expectOnWall(card: Locator) {
  await expect(state(card)).toHaveText("na stene");
  await expect(card).toHaveClass(/(^|\s)is-active(\s|$)/);
  await expect(card).not.toHaveClass(/is-pending|is-failed/);
}

async function wallText(request: APIRequestContext): Promise<string | null> {
  const output = await (await request.get("/bible/active-slide")).json();
  return output === null ? null : (output.mainText as string);
}

/**
 * Deliver a held request to the server LATE, after the tablet gave up on it:
 * the same bytes the stalled connection still had on the way.
 */
async function deliverLate(request: APIRequestContext, held: Route) {
  const sent = held.request();
  const response = await request.post(sent.url(), {
    data: sent.postData() ?? "",
    headers: { "Content-Type": "application/json" },
  });
  expect(response.ok()).toBeTruthy();
}

/** Hold the next `count` requests to `url`; the rest pass. */
async function holdFirst(page: Page, url: string, count: number): Promise<Route[]> {
  const held: Route[] = [];
  await page.route(url, async (route) => {
    if (held.length < count) held.push(route);
    else await route.continue();
  });
  return held;
}

/** Follows every text the stage shows, with the time it was painted. */
async function watchStage(stage: Page) {
  await stage.evaluate(() => {
    const painted: Record<string, number> = {};
    (window as unknown as { __painted: typeof painted }).__painted = painted;
    const look = () => {
      const text = document.querySelector(".stage__bible-text")?.textContent;
      if (!text || text in painted) return;
      painted[text] = Infinity;
      // The frame after the one with the new text: it is on the screen.
      requestAnimationFrame(() =>
        requestAnimationFrame(() => {
          painted[text] = performance.timeOrigin + performance.now();
        }),
      );
    };
    new MutationObserver(look).observe(document.body, {
      childList: true,
      subtree: true,
      characterData: true,
    });
  });
}

/** The time of the tap's own input event, before any of the page's work. */
async function watchTaps(tablet: Page) {
  await tablet.evaluate(() => {
    window.addEventListener(
      "pointerdown",
      (event) => {
        (window as unknown as { __tappedAt: number }).__tappedAt =
          performance.timeOrigin + event.timeStamp;
      },
      true,
    );
  });
}

/**
 * An independent witness of the machine. A thread that only sleeps 10 ms at
 * a time shares no code, no event loop and no lock with the browser, the
 * server or this test. If it sleeps more than 150 ms too long, the operating
 * system ran nothing for that long, and a time measured meanwhile says
 * nothing about the product.
 */
class Witness {
  private readonly frozen: [number, number][] = [];
  private readonly worker = new Worker(
    `const { parentPort } = require("node:worker_threads");
     const cell = new Int32Array(new SharedArrayBuffer(4));
     const now = () => performance.timeOrigin + performance.now();
     parentPort.on("message", () => parentPort.postMessage("flushed"));
     const beat = () => {
       const before = now();
       Atomics.wait(cell, 0, 0, 10);
       const after = now();
       if (after - before > 160) parentPort.postMessage([before, after]);
       setImmediate(beat);
     };
     beat();`,
    { eval: true },
  );

  constructor() {
    this.worker.on("message", (message: [number, number] | "flushed") => {
      if (message !== "flushed") this.frozen.push(message);
    });
  }

  async frozeBetween(from: number, to: number): Promise<boolean> {
    const flushed = new Promise<void>((resolve) => {
      const listen = (message: unknown) => {
        if (message !== "flushed") return;
        this.worker.off("message", listen);
        resolve();
      };
      this.worker.on("message", listen);
    });
    this.worker.postMessage("flush");
    await flushed;
    return this.frozen.some(([start, end]) => start < to && end > from);
  }

  async stop() {
    await this.worker.terminate();
  }
}

type MockRequest = { at: string; method: string; path: string; bodyPreview: string | null };

async function resolumeLog(request: APIRequestContext): Promise<MockRequest[]> {
  const response = await request.get(`${MOCK_RESOLUME}/__mock/log`);
  expect(response.ok(), "the E2E server must run the embedded mock Resolume").toBeTruthy();
  return (await response.json()) as MockRequest[];
}

/** When Resolume was told to show `text`: its clip's connect after the text. */
function shownInResolume(log: MockRequest[], text: string): number | null {
  const put = log.findIndex(
    (entry) => entry.method === "PUT" && (entry.bodyPreview ?? "").includes(text),
  );
  if (put < 0) return null;
  // #bible-a / #bible-b: text parameter 1005 / 1006 of clip 105 / 106.
  const clip = Number(/by-id\/(\d+)$/.exec(log[put].path)?.[1]) - 900;
  const connect = log.find(
    (entry, n) => n > put && entry.method === "POST" && entry.path.endsWith(`/${clip}/connect`),
  );
  return connect ? Date.parse(connect.at) : null;
}

const median = (values: number[]) => {
  const sorted = [...values].sort((a, b) => a - b);
  const middle = Math.floor(sorted.length / 2);
  return sorted.length % 2 === 1 ? sorted[middle] : (sorted[middle - 1] + sorted[middle]) / 2;
};

type Measured = { onStage: number; inResolume: number };

/**
 * From the newest tap to slide `n` on /stage and in Resolume; `null` when the
 * machine itself froze meanwhile (by the witness alone, never by the time).
 */
async function measure(rig: Rig, n: number, witness: Witness): Promise<Measured | null> {
  const { tablet, stage, request, sermon, card } = rig;
  const text = sermon.texts[n];
  // Generous on purpose: a slow switch must be measured, not time out.
  const paintedAt = (await (
    await stage.waitForFunction((wanted) => {
      const { __painted } = window as unknown as { __painted: Record<string, number> };
      return Number.isFinite(__painted[wanted]) ? __painted[wanted] : false;
    }, text)
  ).jsonValue()) as number;
  await expectOnWall(card(n));
  const tappedAt = await tablet.evaluate(
    () => (window as unknown as { __tappedAt: number }).__tappedAt,
  );
  await expect.poll(async () => shownInResolume(await resolumeLog(request), text)).not.toBeNull();
  const connectedAt = shownInResolume(await resolumeLog(request), text) ?? Infinity;
  if (await witness.frozeBetween(tappedAt, Math.max(paintedAt, connectedAt))) return null;
  return { onStage: paintedAt - tappedAt, inResolume: connectedAt - tappedAt };
}

/** Hold the measurements to the budget; returns them as one line. */
function checkTheBudget(what: string, measured: Measured[], atLeast: number): string {
  expect(measured.length).toBeGreaterThanOrEqual(atLeast);
  const lines = (["onStage", "inResolume"] as const).map((where) => {
    const times = measured.map((one) => one[where]);
    const rounded = times.map((time) => Math.round(time)).join(" ");
    return { times, line: `${where} ms ${rounded} (median ${Math.round(median(times))})` };
  });
  const summary = `${what}: ${lines.map(({ line }) => line).join(", ")}`;
  console.log(`[verse-switch] ${summary}`);
  for (const { times } of lines) {
    expect(Math.min(...times), summary).toBeGreaterThan(0);
    expect(median(times), summary).toBeLessThanOrEqual(MEDIAN_BUDGET_MS);
    expect(Math.max(...times), summary).toBeLessThan(SWITCH_BUDGET_MS);
  }
  return summary;
}

test("every verse switch is on /stage and in Resolume within the budget", async ({
  browser,
}, testInfo) => {
  // Up to a third more switches, and one more burst, may replace ones the
  // machine froze in.
  const switches = SWITCHES + Math.ceil(SWITCHES / 3);
  const slides = switches + (BURSTS + 1) * BURST_TAPS;
  await withRig(browser, slides, async (rig) => {
    const { tablet, stage, request, card } = rig;
    const host = await request.post("/integrations/resolume/hosts", {
      data: { label: "Verse switch", host: "127.0.0.1", port: 8091, isEnabled: true },
    });
    expect(host.ok()).toBeTruthy();
    const { id: hostId } = (await host.json()) as { id: string };
    const witness = new Witness();
    const noVerdict = "no verdict: the machine itself froze too often; this is not a pass";
    try {
      await expect
        .poll(async () =>
          (await resolumeLog(request)).some((entry) => entry.path === "/api/v1/composition"),
        )
        .toBe(true);
      for (const page of [tablet, stage]) {
        const cdp = await page.context().newCDPSession(page);
        await cdp.send("Emulation.setCPUThrottlingRate", { rate: CPU_SLOWDOWN });
      }
      await watchStage(stage);
      await watchTaps(tablet);

      const single: Measured[] = [];
      for (let n = 0; single.length < SWITCHES; n += 1) {
        expect(n, noVerdict).toBeLessThan(switches);
        await card(n).tap();
        const one = await measure(rig, n, witness);
        if (one) single.push(one);
      }

      // Someone looks for the right verse: quick taps, only the last counts.
      const bursts: Measured[] = [];
      for (let n = switches; bursts.length < BURSTS; n += BURST_TAPS) {
        expect(n, noVerdict).toBeLessThan(slides);
        const last = n + BURST_TAPS - 1;
        for (let tap = n; tap <= last; tap += 1) await card(tap).tap();
        const one = await measure(rig, last, witness);
        if (one) bursts.push(one);
      }

      for (const summary of [
        checkTheBudget("switches", single, SWITCHES),
        checkTheBudget("last of a burst", bursts, BURSTS),
      ]) {
        testInfo.annotations.push({ type: "verse-switch", description: summary });
      }
    } finally {
      await witness.stop();
      await request.delete(`/integrations/resolume/hosts/${hostId}`);
    }
  });
});

test("a tap is pending at once; a hung first request is followed and dropped", async ({
  browser,
}) => {
  await withRig(browser, 2, async ({ tablet, stage, request, sermon, card }) => {
    const held = await holdFirst(tablet, TRIGGER, 1);
    const cancelled: string[] = [];
    tablet.on("requestfailed", (sent) => cancelled.push(sent.url()));
    const started = Date.now();
    await card(0).tap();

    await expect(card(0)).toHaveClass(/is-pending/, { timeout: 1_000 });
    await expect(state(card(0))).toHaveText("posielam…", { timeout: 1_000 });
    await expect(card(0)).not.toHaveClass(/is-active/);
    expect(await wallText(request)).toBeNull();

    await expect(verse(stage)).toHaveText(sermon.texts[0]);
    const took = Date.now() - started;
    expect(took).toBeGreaterThanOrEqual(ATTEMPT_PATIENCE_MS);
    expect(took).toBeLessThan(2 * ATTEMPT_PATIENCE_MS);
    await expectOnWall(card(0));
    // The second one was confirmed, so nobody waits for the first any more.
    await expect.poll(() => cancelled).toEqual([held[0].request().url()]);
    await expect(toast(tablet)).toHaveText("Na stene");

    // The first request gets through after all: nothing happens twice.
    const before = await (await request.get("/bible/active")).json();
    await deliverLate(request, held[0]);
    const after = await (await request.get("/bible/active")).json();
    expect(after).toEqual(before);
    expect(await wallText(request)).toBe(sermon.texts[0]);
  });
});

test("the newest tap wins when an older request arrives late", async ({ browser }) => {
  await withRig(browser, 3, async ({ tablet, stage, request, sermon, card }) => {
    const held = await holdFirst(tablet, TRIGGER, 2);
    await card(0).tap();
    await expect.poll(() => held.length).toBe(1);
    await card(1).tap();
    await expect.poll(() => held.length).toBe(2);
    await expect(card(0)).not.toHaveClass(/is-pending/);
    await expect(card(1)).toHaveClass(/is-pending/);
    await card(2).tap();
    await expect(verse(stage)).toHaveText(sermon.texts[2]);
    await expectOnWall(card(2));

    for (const late of [held[1], held[0]]) {
      await deliverLate(request, late);
      expect(await wallText(request)).toBe(sermon.texts[2]);
    }
    await expect(verse(stage)).toHaveText(sermon.texts[2]);
    await expectOnWall(card(2));
    for (const older of [0, 1]) {
      await expect(card(older)).not.toHaveClass(/is-active|is-pending|is-failed/);
    }
  });
});

test("Clear during a pending tap leaves the wall empty", async ({ browser }) => {
  await withRig(browser, 2, async ({ tablet, stage, request, sermon, card }) => {
    await card(0).tap();
    await expect(verse(stage)).toHaveText(sermon.texts[0]);

    const held = await holdFirst(tablet, TRIGGER, 1);
    await card(1).tap();
    await expect(card(1)).toHaveClass(/is-pending/);
    await tablet.locator('[data-role="clear-bible"]').tap();
    await expect(verse(stage)).toHaveCount(0);
    await expect(toast(tablet)).toHaveText("Verš je zo steny preč");

    await deliverLate(request, held[0]);
    expect(await wallText(request)).toBeNull();
    await expect(verse(stage)).toHaveCount(0);
    for (const n of [0, 1]) {
      await expect(card(n)).not.toHaveClass(/is-active|is-pending|is-failed/);
    }

    // A new tap after the Clear shows its verse.
    await card(1).tap();
    await expect(verse(stage)).toHaveText(sermon.texts[1]);
  });
});

test("another device's change beats a tap that was still on its way", async ({ browser }) => {
  await withRig(browser, 2, async ({ tablet, stage, request, sermon, card }) => {
    await card(0).tap();
    await expect(verse(stage)).toHaveText(sermon.texts[0]);
    await expectOnWall(card(0));

    // The operator clears while the tablet's next tap is stuck.
    const held = await holdFirst(tablet, TRIGGER, 1);
    await card(1).tap();
    await expect.poll(() => held.length).toBe(1);
    await request.post("/bible/clear");
    await expect(verse(stage)).toHaveCount(0);
    await expect(card(0)).not.toHaveClass(/is-active/);
    await deliverLate(request, held[0]);
    expect(await wallText(request)).toBeNull();

    // The tablet's own retry is refused too, and the tablet says so.
    await expect(card(1)).toHaveClass(/is-failed/);
    await expect(card(1)).not.toHaveClass(/is-active|is-pending/);
    await expect(toast(tablet)).toContainText("zmenilo iné zariadenie");
    expect(await wallText(request)).toBeNull();

    // A verse from another device takes the mark from the tablet's card.
    await card(0).tap();
    await expectOnWall(card(0));
    await operatorShows(request, stage, "Od operátora");
    await expect(card(0)).not.toHaveClass(/is-active/);

    // A tap made after it applies at once.
    await card(1).tap();
    await expect(verse(stage)).toHaveText(sermon.texts[1]);
    await expectOnWall(card(1));
  });
});

test("taps work while the live socket is down, and the reconnect catches up", async ({
  browser,
}) => {
  await withRig(browser, 4, async (rig) => {
    const { stage, request, sermon, card, sockets, deaf, liveFrame } = rig;
    const dying = sockets[sockets.length - 1];
    deaf.add(dying);
    await card(0).tap();
    await expect(verse(stage)).toHaveText(sermon.texts[0]);
    await expectOnWall(card(0));

    // It misses another device's show; the next tap still needs one touch.
    await operatorShows(request, stage, "Od operátora");
    await card(1).tap();
    await expect(verse(stage)).toHaveText(sermon.texts[1]);
    await expectOnWall(card(1));
    await expect(card(0)).not.toHaveClass(/is-active/);

    // Taps on both sides of the reconnect; the newest is on the wall.
    const before = sockets.length;
    await card(2).tap();
    await dying.close({ code: 4000, reason: "reset" });
    await card(3).tap();
    await expect(verse(stage)).toHaveText(sermon.texts[3]);
    await expect.poll(() => sockets.length, { timeout: 20_000 }).toBeGreaterThan(before);
    await liveFrame();
    await expectOnWall(card(3));
    for (const older of [0, 1, 2]) {
      await expect(card(older)).not.toHaveClass(/is-active|is-pending|is-failed/);
    }

    // A Clear missed during a gap takes the mark away after the reconnect.
    const second = sockets[sockets.length - 1];
    deaf.add(second);
    await request.post("/bible/clear");
    await expect(verse(stage)).toHaveCount(0);
    await second.close({ code: 4000, reason: "reset" });
    await expect(card(3)).not.toHaveClass(/is-active/);
  });
});

test("a tap without any answer ends as a failure that stays visible", async ({ browser }) => {
  await withRig(browser, 2, async ({ tablet, stage, request, sermon, card }) => {
    const held = await holdFirst(tablet, TRIGGER, Infinity);
    let cancelled = 0;
    let mostOpen = 0;
    tablet.on("request", () => {
      mostOpen = Math.max(mostOpen, held.length - cancelled);
    });
    tablet.on("requestfailed", () => {
      cancelled += 1;
    });
    const started = Date.now();
    await card(0).tap();
    await expect(card(0)).toHaveClass(/is-failed/);
    const took = Date.now() - started;
    expect(took).toBeGreaterThanOrEqual(TAP_LIFETIME_MS);
    expect(took).toBeLessThan(TAP_LIFETIME_MS + ATTEMPT_PATIENCE_MS);
    // At 0, 2, 4, 6 and 8 s, each listened to for 4 s. A browser has six
    // connections to a server over plain http.
    expect(held.length).toBe(5);
    expect(mostOpen).toBeLessThanOrEqual(3);
    await expect(card(0)).not.toHaveClass(/is-active|is-pending/);
    await expect(toast(tablet)).toHaveAttribute("data-visible", "true");
    await expect(toast(tablet)).toHaveAttribute("data-variant", "error");
    await expect(toast(tablet)).toContainText("Nie je na stene");

    // Longer than a normal message stays (2.5 s), and nothing more is sent.
    await tablet.waitForTimeout(4_000);
    await expect(toast(tablet)).toHaveAttribute("data-visible", "true");
    await expect(card(0)).toHaveClass(/is-failed/);
    await expect(state(card(0))).toHaveText("nie je na stene");
    expect(held.length).toBe(5);
    expect(await wallText(request)).toBeNull();
    // One of them gets through after all: the server refuses it.
    await deliverLate(request, held[0]);
    expect(await wallText(request)).toBeNull();

    await tablet.unroute(TRIGGER);
    await card(1).tap();
    await expect(verse(stage)).toHaveText(sermon.texts[1]);
    await expectOnWall(card(1));
    await expect(card(0)).not.toHaveClass(/is-failed/);
    await expect(toast(tablet)).toHaveText("Na stene");
  });
});

test("the next tap carries the previous tap's time and attempts", async ({ browser }) => {
  await withRig(browser, 2, async ({ tablet, stage, sermon, card }) => {
    const bodies: Record<string, unknown>[] = [];
    const held = await holdFirst(tablet, TRIGGER, 1);
    tablet.on("request", (sent) => {
      if (sent.url().includes("/trigger")) bodies.push(sent.postDataJSON());
    });
    await card(0).tap();
    await expectOnWall(card(0));
    expect(held.length).toBe(1);
    await card(1).tap();
    await expect(verse(stage)).toHaveText(sermon.texts[1]);

    expect(bodies.length).toBe(3);
    const [first, retry, second] = bodies as {
      tap: { pageId: string; seq: number; serverId: string; tappedAfter: number };
      previousTap?: { seq: number; roundTripMs: number; attempts: number; outcome: string };
    }[];
    expect(retry).toEqual(first);
    expect(first.previousTap).toBeUndefined();
    expect(first.tap.serverId, "read when the page loaded").not.toBe("");
    expect(first.tap.tappedAfter).toBeGreaterThan(0);
    expect(second.tap.pageId).toBe(first.tap.pageId);
    expect(second.tap.seq).toBeGreaterThan(first.tap.seq);
    expect(second.previousTap).toMatchObject({
      seq: first.tap.seq,
      attempts: 2,
      outcome: "confirmed",
    });
    const measured = second.previousTap?.roundTripMs ?? 0;
    expect(measured).toBeGreaterThanOrEqual(ATTEMPT_PATIENCE_MS);
    expect(measured).toBeLessThan(2 * ATTEMPT_PATIENCE_MS);

    // A new page load is a new page for the server.
    await tablet.reload();
    await tablet.locator(`[data-presentation-id="${sermon.id}"]`).tap();
    await card(0).tap();
    await expect(verse(stage)).toHaveText(sermon.texts[0]);
    const reloaded = bodies[3] as typeof first;
    expect(reloaded.tap.pageId).not.toBe(first.tap.pageId);
  });
});

test("a newer tap wins when the event of an older change arrives after it", async ({
  browser,
}) => {
  await withRig(browser, 1, async (rig) => {
    const { tablet, stage, request, sermon, card, sockets, deaf, flush } = rig;
    const stalled = sockets[sockets.length - 1];
    deaf.add(stalled);
    await operatorShows(request, stage, "Od operátora");
    // The stalled socket delivers it between the tap and its answer.
    await tablet.route(TRIGGER, async (route) => {
      flush(stalled);
      await tablet.waitForTimeout(100);
      await route.continue();
    });
    await card(0).tap();
    await expect(verse(stage)).toHaveText(sermon.texts[0]);
    await expectOnWall(card(0));
    await expect(toast(tablet)).toHaveText("Na stene");
  });
});

test("a newer tap wins after a missed change and a lost first attempt", async ({ browser }) => {
  await withRig(browser, 1, async (rig) => {
    const { tablet, stage, request, sermon, card, sockets, deaf } = rig;
    deaf.add(sockets[sockets.length - 1]);
    await operatorShows(request, stage, "Od operátora");
    await holdFirst(tablet, TRIGGER, 1);
    await card(0).tap();
    await expect(verse(stage)).toHaveText(sermon.texts[0]);
    await expectOnWall(card(0));
    await expect(toast(tablet)).toHaveText("Na stene");
  });
});

/** Answer every trigger only `ms` after the server did. */
async function delayAnswers(tablet: Page, ms: number): Promise<{ answers: () => number }> {
  let answers = 0;
  await tablet.route(TRIGGER, async (route) => {
    const response = await route.fetch();
    await new Promise((resolve) => setTimeout(resolve, ms));
    answers += 1;
    // The tap may have ended meanwhile, and with it this request.
    await route.fulfill({ response }).catch(() => {});
  });
  return { answers: () => answers };
}

test("the first tap of a page that knows nothing yet wins over slow answers", async ({
  browser,
}) => {
  const answerDelay = 1_100;
  await withRig(
    browser,
    1,
    async ({ tablet, stage, request, sermon, card, sockets, deaf }) => {
      await delayAnswers(tablet, answerDelay);
      // The last change before the tap is one the page never hears of. A tap
      // within one slow answer of it cannot be proven newer and is refused
      // (the documented limit), so it is made here, as fast as any setup
      // can be, and the tap comes later than an answer takes.
      deaf.add(sockets[sockets.length - 1]);
      expect((await request.post("/bible/clear")).ok()).toBeTruthy();
      await tablet.waitForTimeout(answerDelay + PERSON_REACTS_MS);
      await card(0).tap();
      await expect(verse(stage)).toHaveText(sermon.texts[0]);
      await expectOnWall(card(0));
      await expect(toast(tablet)).toHaveText("Na stene");
    },
    undefined,
    // The page is never told about the wall.
    ["bible_wall"],
  );
});

test("answers slightly slower than the next attempt are no failure", async ({ browser }) => {
  await withRig(browser, 1, async (rig) => {
    const { tablet, stage, request, sermon, card, sockets, deaf } = rig;
    // Without live events only an answer can confirm the tap.
    deaf.add(sockets[sockets.length - 1]);
    await delayAnswers(tablet, ATTEMPT_PATIENCE_MS + 300);
    const started = Date.now();
    await card(0).tap();
    await expect(verse(stage)).toHaveText(sermon.texts[0]);
    const shown = await (await request.get("/bible/active")).json();
    await expectOnWall(card(0));
    expect(Date.now() - started).toBeLessThan(2 * ATTEMPT_PATIENCE_MS);
    await expect(toast(tablet)).toHaveText("Na stene");
    await tablet.waitForTimeout(ATTEMPT_PATIENCE_MS);
    await expectOnWall(card(0));
    // The second attempt did not show it again.
    expect(await (await request.get("/bible/active")).json()).toEqual(shown);
  });
});

test("a late event takes back a failure that was none", async ({ browser }) => {
  await withRig(browser, 1, async (rig) => {
    const { tablet, stage, sermon, card, sockets, deaf, flush } = rig;
    const stalled = sockets[sockets.length - 1];
    deaf.add(stalled);
    // The server shows the verse, but no answer ever comes back.
    await tablet.route(TRIGGER, async (route) => {
      await route.fetch();
    });
    await card(0).tap();
    await expect(verse(stage)).toHaveText(sermon.texts[0]);
    await expect(card(0)).toHaveClass(/is-failed/);
    await expect(toast(tablet)).toContainText("Nie je na stene");

    flush(stalled);
    await expectOnWall(card(0));
    await expect(toast(tablet)).toHaveText("Na stene");
    await expect(toast(tablet)).toHaveAttribute("data-variant", "success");
  });
});

test("a tap is never sent after the tablet slept past its deadline", async ({ browser }) => {
  await withRig(
    browser,
    2,
    async ({ tablet, stage, request, sermon, card }) => {
      const held = await holdFirst(tablet, TRIGGER, 1);
      await card(0).tap();
      await expect(card(0)).toHaveClass(/is-pending/);
      await expect.poll(() => held.length).toBe(1);
      let sent = 0;
      tablet.on("request", (request) => {
        if (request.url().includes("/trigger")) sent += 1;
      });

      // Like a closed lid: every timer that was due fires at once.
      await tablet.clock.fastForward(TAP_LIFETIME_MS + 1_000);
      await tablet.evaluate(() => document.dispatchEvent(new Event("visibilitychange")));

      await expect(card(0)).toHaveClass(/is-failed/);
      await expect(toast(tablet)).toContainText("Nie je na stene");
      await stage.waitForTimeout(1_000);
      expect(sent).toBe(0);
      expect(await wallText(request)).toBeNull();

      await card(1).tap();
      await expect(verse(stage)).toHaveText(sermon.texts[1]);
      await expectOnWall(card(1));
    },
    async (tablet) => tablet.clock.install(),
  );
});

test("a restarted server shows the tap and is not another device", async ({
  browser,
}, testInfo) => {
  const config = deriveTestConfig(testInfo);
  // While the server is down, whatever the tablet sends waits (a refused
  // connection would be an error in its console); the tap is sent first.
  let up: Promise<void> = Promise.resolve();
  await withRig(browser, 2, async (rig) => {
    const { tablet, stage, request, sermon, card, sockets, deaf } = rig;
    await card(0).tap();
    await expect(verse(stage)).toHaveText(sermon.texts[0]);
    await expectOnWall(card(0));
    const before = (await (await request.get("/bible/wall")).json()) as { serverId: string };
    await stage.goto("about:blank");

    let started = () => {};
    up = new Promise((resolve) => {
      started = resolve;
    });
    await tablet.route("**/*", async (route) => {
      await up;
      // A read that reached its own limit meanwhile is already cancelled.
      await route.continue().catch(() => {});
    });
    // The page hears nothing from the new server before its tap.
    deaf.add(sockets[sockets.length - 1]);
    await tablet.routeWebSocket(/\/live\/ws/, () => {});
    await stopServer(server);
    server = await startTestServer(config.port, config.dbUrl, config.oscPort);
    const after = (await (await request.get("/bible/wall")).json()) as {
      serverId: string;
      changedAt: number;
    };
    expect(after.serverId).not.toBe(before.serverId);
    // The verse stays on, and it is no change the tap could be older than.
    expect(after.changedAt).toBe(0);
    expect(await wallText(request)).toBe(sermon.texts[0]);

    const taps: { serverId: string }[] = [];
    tablet.on("request", (sent) => {
      if (sent.url().includes("/trigger")) taps.push(sent.postDataJSON().tap);
    });
    await card(1).tap();
    await expect(card(1)).toHaveClass(/is-pending/);
    started();

    await expect.poll(() => wallText(request)).toBe(sermon.texts[1]);
    await expectOnWall(card(1));
    await expect(card(0)).not.toHaveClass(/is-active/);
    await expect(toast(tablet)).toHaveText("Na stene");
    expect(taps.map((tap) => tap.serverId)).toEqual([before.serverId, after.serverId]);
  });
});

/** The wall of another start of the server, up for longer than this one. */
const otherStart = (n: number) => ({
  serverId: `00000000-0000-4000-8000-${String(n).padStart(12, "0")}`,
  now: 900_000_000,
  changedAt: 899_000_000,
});

/** A new tap is on the wall, and its first or second request put it there. */
async function expectTapWorks({ tablet, stage, sermon, card }: Rig, n: number) {
  let requests = 0;
  tablet.on("request", (sent) => {
    if (sent.url().includes("/trigger")) requests += 1;
  });
  await card(n).tap();
  await expect(verse(stage)).toHaveText(sermon.texts[n], { timeout: 1_500 });
  await expectOnWall(card(n));
  await expect(toast(tablet)).toHaveText("Na stene");
  expect(requests).toBeLessThanOrEqual(2);
}

test("an answer about the wall that was overtaken does not stop the taps", async ({ browser }) => {
  await withRig(browser, 1, async (rig) => {
    const { tablet, sockets } = rig;
    const says = (n: number) =>
      sockets[sockets.length - 1].send(JSON.stringify({ type: "bible_wall", wall: otherStart(n) }));
    // In doubt which server runs, the page reads the wall, and hears of a
    // third server before the answer comes: that answer proves nothing.
    const held = await holdFirst(tablet, "**/bible/wall", 1);
    says(1);
    await expect.poll(() => held.length).toBe(1);
    says(2);
    const read = tablet.waitForResponse("**/bible/wall");
    await held[0].fulfill({ json: otherStart(1) });
    await read;
    // The page reads the wall again by itself, with no tap.
    await expect.poll(() => rig.wallReads()).toBeGreaterThan(1);
    await expectTapWorks(rig, 0);
  });
});

test("live events of other servers make the page read the wall, not too often", async ({
  browser,
}) => {
  await withRig(browser, 1, async (rig) => {
    const { tablet, sockets, card } = rig;
    // The reads get no answer, so the page stays in doubt.
    const held: Route[] = [];
    await tablet.route("**/bible/wall", (route) => {
      held.push(route);
    });
    const socket = sockets[sockets.length - 1];
    for (let n = 1; n <= 20; n += 1) {
      const wall = otherStart(n);
      socket.send(JSON.stringify({ type: "bible_wall", wall }));
    }
    await expect.poll(() => held.length).toBe(1);
    await tablet.waitForTimeout(500);
    expect(held, "one read at a time").toHaveLength(1);
    await expect(card(0)).not.toHaveClass(/is-active/);
    // A tap does not wait for it.
    await expectTapWorks(rig, 0);
  });
});

test("an older server's answers are final: shown once, never sent again", async ({
  browser,
}) => {
  await withRig(browser, 1, async ({ tablet, stage, request, sermon, card, sockets, deaf }) => {
    // After a rollback the server knows no tap fields: it shows at once and
    // answers {"success":true,...} to a show and 204 to a Clear. It sends no
    // bible_wall events either.
    deaf.add(sockets[sockets.length - 1]);
    const sent: string[] = [];
    for (const url of [TRIGGER, "**/bible/clear"]) {
      await tablet.route(url, async (route) => {
        sent.push(new URL(route.request().url()).pathname);
        const { tap: _tap, previousTap: _previous, ...rest } = route.request().postDataJSON();
        await route.continue({ postData: JSON.stringify(rest) });
      });
    }
    await card(0).tap();
    await expect(verse(stage)).toHaveText(sermon.texts[0]);
    await expectOnWall(card(0));
    await expect(toast(tablet)).toHaveText("Na stene");
    await tablet.locator('[data-role="clear-bible"]').tap();
    await expect.poll(() => wallText(request)).toBeNull();
    await expect(toast(tablet)).toHaveText("Verš je zo steny preč");
    await expect(card(0)).not.toHaveClass(/is-active|is-pending|is-failed/);
    await tablet.waitForTimeout(ATTEMPT_PATIENCE_MS + 500);
    expect(sent).toHaveLength(2);
  });
});

test("a stalled list refresh never piles up requests in front of a tap", async ({ browser }) => {
  await withRig(browser, 1, async ({ tablet, stage, sermon, card }) => {
    // Over plain http a browser has six connections per server: six hung
    // refreshes and no tap can leave the tablet.
    // Counted as they happen: between two refreshes the tablet may have none
    // for a few milliseconds only, which a poll of the state would miss.
    let started = 0;
    let ended = 0;
    let most = 0;
    await tablet.route("**/bible/presentations", () => {
      started += 1;
      most = Math.max(most, started - ended);
    });
    tablet.on("requestfailed", (sent) => {
      if (new URL(sent.url()).pathname === "/bible/presentations") ended += 1;
    });
    // A tablet that is picked up again and again refreshes every time.
    for (let n = 0; n < 8; n += 1) {
      await tablet.evaluate(() => document.dispatchEvent(new Event("visibilitychange")));
    }
    await expect.poll(() => started).toBeGreaterThan(0);
    await tablet.waitForTimeout(500);
    expect(most).toBe(1);

    await card(0).tap();
    await expect(verse(stage)).toHaveText(sermon.texts[0]);
    // The hung one has its own limit, so the refresh works again later.
    await expect.poll(() => ended, { timeout: 15_000 }).toBeGreaterThan(0);
    await tablet.evaluate(() => document.dispatchEvent(new Event("visibilitychange")));
    await expect.poll(() => started).toBeGreaterThan(1);
    expect(most).toBe(1);
  });
});
