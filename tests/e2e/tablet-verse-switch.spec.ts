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
const CPU_SLOWDOWN = 4;

/** Must match state/wall_tap.rs: one attempt's limit and the first pause. */
const ATTEMPT_TIMEOUT_MS = 2_000;
const FIRST_PAUSE_MS = 250;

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
  /** Tablet sockets, newest last; `deaf` ones pass no more frames on. */
  sockets: WebSocketRoute[];
  deaf: Set<WebSocketRoute>;
  /** The newest socket has delivered a frame (the hub beats every 1.5 s). */
  liveFrame: () => Promise<void>;
};

/** A tablet (touch) with the sermon open and a stage display, both live. */
async function withRig(browser: Browser, count: number, run: (rig: Rig) => Promise<void>) {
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
    const heard = new Set<WebSocketRoute>();
    const liveFrame = () =>
      expect.poll(() => heard.has(sockets[sockets.length - 1]), { timeout: 20_000 }).toBe(true);
    await tablet.routeWebSocket(/\/live\/ws/, (ws) => {
      sockets.push(ws);
      const upstream = ws.connectToServer();
      upstream.onMessage((message) => {
        if (deaf.has(ws)) return;
        ws.send(message);
        heard.add(ws);
      });
    });

    await stage.goto("/stage");
    await stage.waitForFunction(() => window.__presenterStageConnectionState === "connected");
    await expect(stage.locator("body")).toHaveAttribute("data-layout-code", "bible");
    await tablet.goto("/ui/tablet");
    await tablet.locator(`[data-presentation-id="${sermon.id}"]`).tap();
    await expect(tablet.locator('[data-role="tablet-slide"]')).toHaveCount(count);
    // The tablet's worker has the scope /ui/tablet/, which /ui/tablet is not
    // in: it controls nothing. If that ever changes, every tap goes through
    // it, and page.route below cannot see through a worker.
    expect(await tablet.evaluate(() => navigator.serviceWorker.controller)).toBeNull();
    // A socket counts as connected (and its end as a gap) from its first frame.
    await liveFrame();

    const card = (n: number) => tablet.locator(`[data-slide-id="${sermon.slides[n]}"]`);
    await run({ tablet, stage, request, sermon, errors, card, sockets, deaf, liveFrame });
    expect(errors).toEqual([]);
  } finally {
    for (const context of contexts) await context.close();
  }
}

const verse = (stage: Page) => stage.locator(".stage__bible-text");
const toast = (tablet: Page) => tablet.locator('[data-role="toast"]');

/** The tablet's card is marked as on the wall, and as nothing else. */
async function expectOnWall(card: Locator) {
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

test("every verse switch is on /stage and in Resolume within the budget", async ({
  browser,
}, testInfo) => {
  // Up to a third more switches may replace ones the machine froze in.
  const spare = Math.ceil(SWITCHES / 3);
  await withRig(browser, SWITCHES + spare, async ({ tablet, stage, request, sermon, card }) => {
    const host = await request.post("/integrations/resolume/hosts", {
      data: { label: "Verse switch", host: "127.0.0.1", port: 8091, isEnabled: true },
    });
    expect(host.ok()).toBeTruthy();
    const { id: hostId } = (await host.json()) as { id: string };
    const witness = new Witness();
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

      const onStage: number[] = [];
      const inResolume: number[] = [];
      let frozen = 0;
      for (let n = 0; onStage.length < SWITCHES; n += 1) {
        expect(
          n,
          `no verdict: the machine itself froze during ${frozen} switches; this is not a pass`,
        ).toBeLessThan(sermon.texts.length);
        const text = sermon.texts[n];
        await card(n).tap();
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
        await expect
          .poll(async () => shownInResolume(await resolumeLog(request), text))
          .not.toBeNull();
        const connectedAt = shownInResolume(await resolumeLog(request), text) ?? Infinity;
        const end = Math.max(paintedAt, connectedAt);
        // By the witness alone, never by the measured time.
        if (await witness.frozeBetween(tappedAt, end)) {
          frozen += 1;
          continue;
        }
        onStage.push(paintedAt - tappedAt);
        inResolume.push(connectedAt - tappedAt);
      }

      const round = (values: number[]) => values.map((value) => Math.round(value));
      const summary =
        `stage ms ${round(onStage).join(" ")} (median ${Math.round(median(onStage))}), ` +
        `Resolume ms ${round(inResolume).join(" ")} (median ${Math.round(median(inResolume))}), ` +
        `${frozen} switches replaced`;
      console.log(`[verse-switch] ${summary}`);
      testInfo.annotations.push({ type: "verse-switch", description: summary });
      for (const measured of [onStage, inResolume]) {
        expect(measured.length).toBeGreaterThanOrEqual(10);
        expect(Math.min(...measured), summary).toBeGreaterThan(0);
        expect(median(measured), summary).toBeLessThanOrEqual(MEDIAN_BUDGET_MS);
        expect(Math.max(...measured), summary).toBeLessThan(SWITCH_BUDGET_MS);
      }
    } finally {
      await witness.stop();
      await request.delete(`/integrations/resolume/hosts/${hostId}`);
    }
  });
});

test("a tap is pending at once; a hung first request is dropped and sent again", async ({
  browser,
}) => {
  await withRig(browser, 2, async ({ tablet, stage, request, sermon, card }) => {
    const held = await holdFirst(tablet, TRIGGER, 1);
    const cancelled = tablet.waitForEvent("requestfailed", (sent) =>
      sent.url().includes("/trigger"),
    );
    const started = Date.now();
    await card(0).tap();

    await expect(card(0)).toHaveClass(/is-pending/, { timeout: 1_000 });
    await expect(card(0)).not.toHaveClass(/is-active/);
    expect(await wallText(request)).toBeNull();

    await cancelled;
    await expect(verse(stage)).toHaveText(sermon.texts[0]);
    const took = Date.now() - started;
    expect(took).toBeGreaterThanOrEqual(ATTEMPT_TIMEOUT_MS);
    expect(took).toBeLessThan(ATTEMPT_TIMEOUT_MS + FIRST_PAUSE_MS + 2_000);
    await expectOnWall(card(0));
    await expect(toast(tablet)).toHaveText("Slide triggered");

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
    await expect(toast(tablet)).toHaveText("Bible cleared");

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
    await expect(toast(tablet)).toContainText("Another device changed the wall");
    expect(await wallText(request)).toBeNull();

    // A verse from another device takes the mark from the tablet's card.
    await card(0).tap();
    await expectOnWall(card(0));
    await request.post("/bible/trigger-slide", {
      data: { mainText: "Od operátora", mainReference: "Ján 1:1" },
    });
    await expect(verse(stage)).toHaveText("Od operátora");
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
    await request.post("/bible/trigger-slide", {
      data: { mainText: "Od operátora", mainReference: "Ján 1:1" },
    });
    await expect(verse(stage)).toHaveText("Od operátora");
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
    const held = await holdFirst(tablet, TRIGGER, 4);
    await card(0).tap();
    await expect(card(0)).toHaveClass(/is-failed/);
    expect(held.length).toBe(4);
    await expect(card(0)).not.toHaveClass(/is-active|is-pending/);
    await expect(toast(tablet)).toHaveAttribute("data-visible", "true");
    await expect(toast(tablet)).toHaveAttribute("data-variant", "error");
    await expect(toast(tablet)).toContainText("Not shown");

    // Longer than a normal message stays (2.5 s).
    await tablet.waitForTimeout(4_000);
    await expect(toast(tablet)).toHaveAttribute("data-visible", "true");
    await expect(card(0)).toHaveClass(/is-failed/);
    expect(await wallText(request)).toBeNull();

    await card(1).tap();
    await expect(verse(stage)).toHaveText(sermon.texts[1]);
    await expectOnWall(card(1));
    await expect(card(0)).not.toHaveClass(/is-failed/);
    await expect(toast(tablet)).toHaveText("Slide triggered");
  });
});

test("the next tap carries the previous tap's time and attempts", async ({ browser }) => {
  await withRig(browser, 2, async ({ tablet, stage, sermon, card }) => {
    const bodies: Record<string, unknown>[] = [];
    // The page read the wall's revision when it loaded.
    await tablet.waitForFunction(() =>
      performance.getEntriesByType("resource").some((read) => read.name.endsWith("/bible/wall")),
    );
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
      tap: { pageId: string; seq: number; wallRevision: number };
      previousTap?: { seq: number; roundTripMs: number; attempts: number; outcome: string };
    }[];
    expect(retry).toEqual(first);
    expect(first.previousTap).toBeUndefined();
    expect(first.tap.wallRevision, "read when the page loaded").toBeGreaterThan(0);
    expect(second.tap.pageId).toBe(first.tap.pageId);
    expect(second.tap.seq).toBeGreaterThan(first.tap.seq);
    expect(second.previousTap).toMatchObject({
      seq: first.tap.seq,
      attempts: 2,
      outcome: "confirmed",
    });
    const measured = second.previousTap?.roundTripMs ?? 0;
    expect(measured).toBeGreaterThanOrEqual(ATTEMPT_TIMEOUT_MS);
    expect(measured).toBeLessThan(ATTEMPT_TIMEOUT_MS + FIRST_PAUSE_MS + 2_000);

    // A new page load is a new page for the server.
    await tablet.reload();
    await tablet.locator(`[data-presentation-id="${sermon.id}"]`).tap();
    await card(0).tap();
    await expect(verse(stage)).toHaveText(sermon.texts[0]);
    const reloaded = bodies[3] as typeof first;
    expect(reloaded.tap.pageId).not.toBe(first.tap.pageId);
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
