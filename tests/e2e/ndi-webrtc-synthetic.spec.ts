import {
  test,
  expect,
  type Page,
  type APIRequestContext,
} from "@playwright/test";
import { spawn, type ChildProcess } from "child_process";
import { once } from "events";
import {
  deriveTestConfig,
  refreshDevData,
  startTestServer,
  stopServer,
  REPO_ROOT,
  type ServerHandle,
} from "./support";
import { resolvePrebuiltCommand } from "./prebuilt-binary";

// ─────────────────────────────────────────────────────────────────────────
// REQUIRED real-frame NDI→WebRTC tests (the regression guards for the
// "connected but black screen" bugs: #336, #372, #373).
//
// These tests do NOT skip — they assert that actual H264 frames decode in a real browser. They are
// driven by the `e2e-ndi` self-hosted CI lane, which:
//   1. Starts the synthetic NDI sender (`ndi_test_sender`, publishes
//      "<host> (PRESENTER-TEST)") BEFORE Playwright runs, and
//   2. Runs ONLY this file (`--grep "@synthetic-ndi"`).
// The default ubuntu `e2e` job EXCLUDES it (`--grep-invert "@synthetic-ndi"`)
// because that runner has no NDI SDK / GPU encoder.
//
// Tags: @video-codec routes it to the real-Chrome (H.264) Playwright project;
// @synthetic-ndi selects it into the self-hosted lane.
// ─────────────────────────────────────────────────────────────────────────

test.describe.configure({ timeout: 180_000 });

let server: ServerHandle | undefined;
let baseURL = "";
let dbUrl = "";
let port = 0;

test.beforeAll(async ({}, testInfo) => {
  const cfg = deriveTestConfig(testInfo);
  baseURL = cfg.baseURL;
  dbUrl = cfg.dbUrl;
  port = cfg.port;
  await refreshDevData(dbUrl);
  server = await startTestServer(port, dbUrl, cfg.oscPort);
});

test.afterAll(async () => {
  await stopServer(server);
  server = undefined;
});

/** Discover the synthetic NDI source the lane published. The machine-name
 * prefix varies per host, so match on the "(PRESENTER-TEST)" suffix. NDI
 * discovery on a freshly-started server takes a few seconds, so poll (up to
 * ~30s) rather than querying once. */
async function discoverSyntheticSource(
  request: APIRequestContext,
): Promise<{ name: string } | undefined> {
  for (let i = 0; i < 30; i++) {
    const resp = await request.get(new URL("/ndi/sources", baseURL).toString());
    if (resp.ok()) {
      const list = await resp.json();
      if (Array.isArray(list)) {
        const synthetic = list.find((s: { name: string }) =>
          s.name.includes("(PRESENTER-TEST)"),
        );
        if (synthetic) return synthetic;
      }
    }
    await new Promise((r) => setTimeout(r, 1000));
  }
  return undefined;
}

/** Clean slate, then create + activate a video source for the synthetic NDI
 * name. Returns the created source row (with `.id`). */
async function createAndActivateSource(
  request: APIRequestContext,
  ndiName: string,
  label: string,
): Promise<{ id: string }> {
  await request.post(
    new URL("/integrations/video-sources/deactivate", baseURL).toString(),
  );
  const created = await request.post(
    new URL("/integrations/video-sources", baseURL).toString(),
    { data: { label, ndiName } },
  );
  expect(created.status(), "creating the video source must succeed").toBe(200);
  const src = await created.json();
  expect(
    (
      await request.post(
        new URL(
          `/integrations/video-sources/${src.id}/activate`,
          baseURL,
        ).toString(),
        { data: {} },
      )
    ).status(),
  ).toBe(200);
  return src;
}

/** Poll /healthz until the given source's pipeline reports `streaming`. */
async function waitForPipelineStreaming(
  request: APIRequestContext,
  sourceId: string,
): Promise<void> {
  for (let i = 0; i < 30; i++) {
    const resp = await request.get(new URL("/healthz", baseURL).toString());
    if (resp.ok()) {
      const body = await resp.json();
      const entry = (body.ndi_pipelines ?? []).find(
        (p: { source_id: string; state: string }) => p.source_id === sourceId,
      );
      if (entry && entry.state === "streaming") return;
    }
    await new Promise((r) => setTimeout(r, 1000));
  }
  throw new Error(`pipeline for source ${sourceId} never reached streaming`);
}

type InboundStats = {
  framesDecoded: number;
  bytesReceived: number;
  frameWidth: number;
  conn: string;
};

/** Connect `n` WHEP consumers nearly-simultaneously from the browser page,
 * each offering VIDEO + AUDIO recvonly (#336: the original "connected but
 * black" only dropped video when an audio m-line was also negotiated, so a
 * video-only offer would be a false pass), then poll getStats (up to ~25s)
 * until every consumer decodes a frame.
 *
 * Assert via getStats (framesDecoded / bytesReceived) not <video>.videoWidth:
 * headless Chrome decodes WebRTC media but does not reliably surface <video>
 * dimensions, so getStats is the precise measure. */
async function connectAndMeasure(
  page: Page,
  sourceId: string,
  n: number,
): Promise<{ error?: string; stats?: InboundStats[] }> {
  return page.evaluate(
    async ({ sourceId, n }) => {
      async function connectOne() {
        const pc = new RTCPeerConnection();
        pc.addTransceiver("video", { direction: "recvonly" });
        pc.addTransceiver("audio", { direction: "recvonly" });
        const offer = await pc.createOffer();
        await pc.setLocalDescription(offer);
        await new Promise<void>((res) => {
          if (pc.iceGatheringState === "complete") return res();
          pc.addEventListener("icegatheringstatechange", () => {
            if (pc.iceGatheringState === "complete") res();
          });
          setTimeout(res, 4000);
        });
        const resp = await fetch(`/ndi/whep/${sourceId}`, {
          method: "POST",
          headers: { "Content-Type": "application/sdp" },
          body: pc.localDescription!.sdp,
        });
        if (!resp.ok) {
          pc.close();
          return { ok: false as const, reason: `WHEP POST ${resp.status}` };
        }
        await pc.setRemoteDescription({
          type: "answer",
          sdp: await resp.text(),
        });
        return { ok: true as const, pc };
      }

      const conns = await Promise.all(
        Array.from({ length: n }, () => connectOne()),
      );
      const bad = conns.find((c) => !c.ok);
      if (bad) {
        // Close the connections that DID succeed so partial failures don't
        // leave dangling peer connections (and server-side consumers) behind.
        for (const c of conns) {
          if (c.ok) (c as { pc: RTCPeerConnection }).pc.close();
        }
        return { error: (bad as { reason: string }).reason };
      }
      const pcs = conns.map((c) => (c as { pc: RTCPeerConnection }).pc);

      const read = async () =>
        Promise.all(
          pcs.map(async (pc) => {
            const out = {
              framesDecoded: 0,
              bytesReceived: 0,
              frameWidth: 0,
              conn: pc.connectionState,
            };
            (await pc.getStats()).forEach((s) => {
              if (s.type === "inbound-rtp" && s.kind === "video") {
                out.framesDecoded = s.framesDecoded || 0;
                out.bytesReceived = s.bytesReceived || 0;
                out.frameWidth = s.frameWidth || 0;
              }
            });
            return out;
          }),
        );
      let stats = await read();
      for (let i = 0; i < 50; i++) {
        await new Promise((r) => setTimeout(r, 500));
        stats = await read();
        if (stats.every((s) => s.framesDecoded > 0)) break;
      }
      pcs.forEach((pc) => pc.close());
      return { stats };
    },
    { sourceId, n },
  );
}

/** Assert every consumer decoded frames AND the stream was downscaled.
 * The synthetic source is 2560×1440; the pipeline MUST downscale ≤1280 before
 * encoding or the browser cannot decode the high H264 level. */
function assertAllDecoded(stats: InboundStats[], scenario: string): void {
  stats.forEach((s, i) => {
    expect(
      s.framesDecoded,
      `[${scenario}] consumer ${i} must DECODE video frames (framesDecoded > 0); ` +
        `connected-but-zero-frames is the black-stage bug. Got: ${JSON.stringify(s)}`,
    ).toBeGreaterThan(0);
  });
  stats.forEach((s, i) => {
    expect(
      s.frameWidth,
      `[${scenario}] consumer ${i} decoded frame must be downscaled ≤1280 wide, got ${s.frameWidth}`,
    ).toBeLessThanOrEqual(1280);
  });
}

/** Collect console errors/warnings (browser-console-zero-errors rule). */
function collectConsoleErrors(page: Page): string[] {
  const consoleErrors: string[] = [];
  page.on("console", (msg) => {
    if (msg.type() === "error" || msg.type() === "warning") {
      consoleErrors.push(`[${msg.type()}] ${msg.text()}`);
    }
  });
  return consoleErrors;
}

async function cleanupSource(
  request: APIRequestContext,
  sourceId: string,
): Promise<void> {
  await request.post(
    new URL("/integrations/video-sources/deactivate", baseURL).toString(),
  );
  await request.delete(
    new URL(`/integrations/video-sources/${sourceId}`, baseURL).toString(),
  );
}

// ── Test 1: the #372 guard — a from-zero BURST of simultaneous consumers.
// The shipped bug delivered video to the FIRST consumer only — every
// additional one reached connectionState=connected but received ZERO RTP
// ("connected, black"), because a per-consumer webrtcbin added to the live
// pipeline had its rtpsession's latency unconfigured and dropped every
// outgoing packet. A single-consumer test passed while every real
// multi-display setup was black. We connect all three nearly-simultaneously
// (a from-zero burst, the way displays come up together) and require EVERY
// one to decode.
test("NDI video decodes real frames for MULTIPLE simultaneous consumers (synthetic source) @video-codec @synthetic-ndi", async ({
  page,
  request,
}) => {
  const synthetic = await discoverSyntheticSource(request);
  // NOT a skip: on the e2e-ndi lane the synthetic sender MUST be running. If
  // it isn't, that is a real failure (broken lane), per test-strictness.
  expect(
    synthetic,
    "synthetic NDI source '(PRESENTER-TEST)' must be on the network — start ndi_test_sender",
  ).toBeTruthy();

  const src = await createAndActivateSource(
    request,
    synthetic!.name,
    "Synthetic-E2E-Burst",
  );

  const consoleErrors = collectConsoleErrors(page);
  await page.goto(new URL("/", baseURL).toString());

  // Connect immediately after activation — the from-zero burst.
  const results = await connectAndMeasure(page, src.id, 3);
  expect(
    results.error,
    `all WHEP POSTs must succeed — ${results.error}`,
  ).toBeFalsy();
  assertAllDecoded(results.stats!, "from-zero burst");

  expect(
    consoleErrors,
    `browser console must have zero errors/warnings, got: ${consoleErrors.join("; ")}`,
  ).toEqual([]);

  await cleanupSource(request, src.id);
});

type CompatStats = {
  framesDecoded: number;
  frameWidth: number;
  mimeType: string;
  conn: string;
};

/** Connect ONE WHEP consumer with a PLAIN offer (no codec games) to the
 * `?profile=compat` WHEP URL. There is exactly ONE shipped stream — 1280×720
 * hardware-H264 — and `?profile=compat` (a stale param from the retired
 * realtime-VP8 experiment) is now PARSED BUT IGNORED: the server resolves any
 * profile value to the same 720p H264 stream and the join must succeed
 * undisturbed. Waits ~8s for steady decode, then keeps polling getStats (up to
 * ~25s total) so a loaded runner doesn't flake the decode assertion. Returns
 * the inbound codec mimeType (inbound-rtp codecId → codec report) and
 * frameWidth so the test can assert the param was harmlessly ignored (a
 * decodable 1280-wide H264 frame, NOT a broken join). Releases the server-side
 * consumer via WHEP DELETE on the Location before returning. */
async function connectCompatAndMeasure(
  page: Page,
  origin: string,
  sourceId: string,
): Promise<{ error?: string; stats?: CompatStats }> {
  return page.evaluate(
    async ({ origin, sourceId }) => {
      const pc = new RTCPeerConnection();
      try {
        pc.addTransceiver("video", { direction: "recvonly" });
        pc.addTransceiver("audio", { direction: "recvonly" });

        // WHEP dance — same as the other tests in this file, except the
        // URL carries ?profile=compat. The param is parsed but ignored; the
        // answer is the single shipped 720p H264 stream regardless.
        const offer = await pc.createOffer();
        await pc.setLocalDescription(offer);
        await new Promise<void>((res) => {
          if (pc.iceGatheringState === "complete") return res();
          pc.addEventListener("icegatheringstatechange", () => {
            if (pc.iceGatheringState === "complete") res();
          });
          setTimeout(res, 4000);
        });
        const resp = await fetch(`/ndi/whep/${sourceId}?profile=compat`, {
          method: "POST",
          headers: { "Content-Type": "application/sdp" },
          body: pc.localDescription!.sdp,
        });
        if (!resp.ok) return { error: `WHEP POST ${resp.status}` };
        const location =
          resp.headers.get("Location") ?? resp.headers.get("location");
        await pc.setRemoteDescription({
          type: "answer",
          sdp: await resp.text(),
        });

        const read = async () => {
          const out = {
            framesDecoded: 0,
            frameWidth: 0,
            mimeType: "",
            conn: pc.connectionState,
          };
          const report = await pc.getStats();
          report.forEach((s) => {
            if (s.type === "inbound-rtp" && s.kind === "video") {
              out.framesDecoded = s.framesDecoded || 0;
              out.frameWidth = s.frameWidth || 0;
              const codec = s.codecId ? report.get(s.codecId) : undefined;
              out.mimeType = (codec && codec.mimeType) || "";
            }
          });
          return out;
        };
        // Sample after ~8s, then poll up to ~25s total for decode + width.
        await new Promise((r) => setTimeout(r, 8000));
        let stats = await read();
        for (let i = 0; i < 34; i++) {
          if (stats.framesDecoded > 0 && stats.frameWidth > 0) break;
          await new Promise((r) => setTimeout(r, 500));
          stats = await read();
        }

        // Release the server-side consumer (WHEP DELETE on the Location).
        if (location) {
          await fetch(new URL(location, origin).toString(), {
            method: "DELETE",
          }).catch(() => {});
        }
        return { stats };
      } catch (e) {
        return { error: String(e) };
      } finally {
        pc.close();
      }
    },
    { origin, sourceId },
  );
}

// ── Test 2: the #373 guard — STRAGGLER consumers joining an ALREADY-STREAMING
// pipeline. This is the dominant real-world scenario: a stage display loads
// /stage after the operator already activated the source, or a display's
// watchdog reconnects after a stall. The shipped bug: a webrtcbin added to a
// pipeline that had been PLAYING for a while never got its rtpsession latency
// configured ("Can't determine running time for this packet without knowing
// configured latency") and forwarded ZERO RTP — connected, but black — while
// the from-zero burst (test 1) passed, which is exactly how CI stayed green
// while every real stage display was black.
test("NDI video decodes for STRAGGLER consumers joining an already-streaming pipeline (synthetic source) @video-codec @synthetic-ndi", async ({
  page,
  request,
}) => {
  const synthetic = await discoverSyntheticSource(request);
  expect(
    synthetic,
    "synthetic NDI source '(PRESENTER-TEST)' must be on the network — start ndi_test_sender",
  ).toBeTruthy();

  const src = await createAndActivateSource(
    request,
    synthetic!.name,
    "Synthetic-E2E-Straggler",
  );

  // Let the pipeline reach streaming and then run ALONE — zero consumers —
  // long enough that any later consumer is a genuine straggler (well past the
  // initial latency distribution of the PLAYING transition).
  await waitForPipelineStreaming(request, src.id);
  await new Promise((r) => setTimeout(r, 10_000));

  const consoleErrors = collectConsoleErrors(page);
  await page.goto(new URL("/", baseURL).toString());

  // NOW connect 3 simultaneous stragglers — every one must decode.
  const results = await connectAndMeasure(page, src.id, 3);
  expect(
    results.error,
    `all WHEP POSTs must succeed — ${results.error}`,
  ).toBeFalsy();
  assertAllDecoded(results.stats!, "straggler");

  expect(
    consoleErrors,
    `browser console must have zero errors/warnings, got: ${consoleErrors.join("; ")}`,
  ).toEqual([]);

  await cleanupSource(request, src.id);
});

// ── Test 3: the `?profile=compat` harmless-ignore guard. The shipped design
// has exactly ONE stream — 1280×720 hardware-H264 fanned to every consumer via
// StreamProducer. `StreamProfile` has a single `Default` variant and
// `from_query` ALWAYS returns Default, so a stale `?profile=compat` query (left
// over from the retired realtime-VP8 experiment) is parsed but IGNORED — it
// must never break a join. This guard proves it: a consumer that POSTs its WHEP
// offer with `?profile=compat` still gets the standard, decodable H264 720p
// stream (framesDecoded > 0, codec video/H264, frameWidth 1280). A failure here
// means the ignored param leaked into a different/broken stream.
test("?profile=compat is harmlessly ignored — consumer still decodes H264 720p @video-codec @synthetic-ndi", async ({
  page,
  request,
}) => {
  const synthetic = await discoverSyntheticSource(request);
  // NOT a skip: on the e2e-ndi lane the synthetic sender MUST be running. If
  // it isn't, that is a real failure (broken lane), per test-strictness.
  expect(
    synthetic,
    "synthetic NDI source '(PRESENTER-TEST)' must be on the network — start ndi_test_sender",
  ).toBeTruthy();

  const src = await createAndActivateSource(request, synthetic!.name, "compat");
  try {
    const consoleErrors = collectConsoleErrors(page);
    await page.goto(new URL("/", baseURL).toString());

    const result = await connectCompatAndMeasure(page, baseURL, src.id);
    expect(
      result.error,
      `WHEP connect with ?profile=compat must succeed (param is ignored, ` +
        `never breaks a join) — ${result.error}`,
    ).toBeFalsy();
    const s = result.stats!;
    console.log(`[e2e-evidence] profile=compat stats: ${JSON.stringify(s)}`);
    expect(
      s.framesDecoded,
      `?profile=compat consumer must DECODE video frames (framesDecoded > 0); ` +
        `connected-but-zero-frames is the black-stage bug. Got: ${JSON.stringify(s)}`,
    ).toBeGreaterThan(0);
    // EXACTLY 1280 — the single shipped 720p stream. The ?profile=compat
    // query is parsed but ignored; the same H264 720p stream is served.
    expect(
      s.frameWidth,
      `?profile=compat must resolve to the shipped 1280-wide H264 stream, got ${s.frameWidth}`,
    ).toBe(1280);
    expect(
      s.mimeType,
      `the single shipped stream is H264 (?profile=compat is ignored, ` +
        `never selects a different codec), got: ${JSON.stringify(s)}`,
    ).toBe("video/H264");

    expect(
      consoleErrors,
      `browser console must have zero errors/warnings, got: ${consoleErrors.join("; ")}`,
    ).toEqual([]);
  } finally {
    await cleanupSource(request, src.id);
  }
});

// ── Test 4: the deactivate→reactivate guard (prod TV white-screen incident,
// 2026-06). After the operator deactivates the active source and activates
// it again, the REAL stage page (WASM UI at /stage) must unmount the video,
// then REMOUNT it and resume decoding — without a page reload. The shipped
// bug: a TV that missed the ndi_source_activated live event (zombie WS /
// broadcast lag) showed a white stage with ZERO WHEP attempts until someone
// reloaded the page. This drives the same user-visible flow end-to-end
// through the stage UI's reactive chain (WS event → signals → <NdiVideo>).
test("stage remounts NDI video and resumes decoding after deactivate→reactivate (synthetic source) @video-codec @synthetic-ndi", async ({
  page,
  request,
}) => {
  const synthetic = await discoverSyntheticSource(request);
  expect(
    synthetic,
    "synthetic NDI source '(PRESENTER-TEST)' must be on the network — start ndi_test_sender",
  ).toBeTruthy();

  const src = await createAndActivateSource(
    request,
    synthetic!.name,
    "Synthetic-E2E-Reactivate",
  );
  try {
    await waitForPipelineStreaming(request, src.id);

    // Real stage page on the ndi-fullscreen layout.
    const layoutResp = await request.post(
      new URL("/stage/layout", baseURL).toString(),
      { data: { code: "ndi-fullscreen" } },
    );
    expect(
      layoutResp.ok(),
      "switching stage layout to ndi-fullscreen must succeed",
    ).toBe(true);

    // Errors only: the deactivate phase legitimately emits watchdog/reconnect
    // console WARNINGS by design.
    const consoleErrors: string[] = [];
    page.on("console", (msg) => {
      if (msg.type() === "error") consoleErrors.push(msg.text());
    });

    await page.goto(new URL("/stage", baseURL).toString());
    await page.waitForSelector('body[data-wasm-ready="true"]', {
      timeout: 30_000,
    });
    await page.waitForSelector('body[data-layout-code="ndi-fullscreen"]', {
      timeout: 10_000,
    });

    const video = page.locator('video[data-role="ndi-video"]');
    await expect(video).toBeVisible({ timeout: 15_000 });

    // Frames PRESENTED by the (current) video element — the same signal the
    // frame-based watchdog uses. Resets when the element is remounted.
    const framesPresented = () =>
      video.evaluate(
        (v: HTMLVideoElement) => v.getVideoPlaybackQuality().totalVideoFrames,
      );

    // Phase 1: initial playback presents frames.
    await expect
      .poll(framesPresented, {
        timeout: 25_000,
        message: "initial NDI playback never presented a frame",
      })
      .toBeGreaterThan(0);

    // #732: with REAL decoded frames presenting, the <video> element MUST
    // be revealed (not dormant/opacity:0). The hook-driven
    // stage-ndi-hidden-until-frames spec cannot exercise the real-frame
    // reveal path — this guards it on the actual Chrome decode pipeline
    // (class assertion, not videoWidth, per this file's headless caveat).
    await expect(video).not.toHaveClass(/stage-ndi-video--dormant/, {
      timeout: 10_000,
    });

    // Phase 2: deactivate server-side → the stage must unmount the video.
    await request.post(
      new URL("/integrations/video-sources/deactivate", baseURL).toString(),
    );
    await expect(video).toHaveCount(0, { timeout: 10_000 });

    // Phase 3: reactivate → the stage must remount <NdiVideo> and decode
    // again WITHOUT a reload (white screen + zero WHEP attempts = the bug).
    const reactivate = await request.post(
      new URL(
        `/integrations/video-sources/${src.id}/activate`,
        baseURL,
      ).toString(),
      { data: {} },
    );
    expect(reactivate.ok(), "reactivating the source must succeed").toBe(true);

    await expect(video).toBeVisible({ timeout: 15_000 });
    await expect
      .poll(framesPresented, {
        timeout: 30_000,
        message:
          "stage never resumed presenting frames after deactivate→reactivate (bug-A regression)",
      })
      .toBeGreaterThan(0);

    expect(
      consoleErrors,
      `browser console must have zero errors, got: ${consoleErrors.join("; ")}`,
    ).toEqual([]);
  } finally {
    await cleanupSource(request, src.id);
  }
});

// ── Two stage displays on one source: the church's normal state. Both play
// through ONE encoder (#336), and a display that is opened again (a TV switched
// off and on) plays again: the state of the fan-out used to drift between
// visits, so the first visit worked and the second stayed black.
test("two stage displays play through one encoder, also when opened again (synthetic source) @video-codec @synthetic-ndi", async ({
  browser,
  request,
}) => {
  const synthetic = await discoverSyntheticSource(request);
  expect(
    synthetic,
    "synthetic NDI source '(PRESENTER-TEST)' must be on the network — start ndi_test_sender",
  ).toBeTruthy();
  const src = await createAndActivateSource(
    request,
    synthetic!.name,
    "Synthetic-E2E-Two-Displays",
  );
  try {
    await waitForPipelineStreaming(request, src.id);
    const layout = await request.post(
      new URL("/stage/layout", baseURL).toString(),
      { data: { code: "ndi-fullscreen" } },
    );
    expect(layout.ok()).toBe(true);

    for (const visit of ["first", "second", "third"]) {
      const contexts = await Promise.all([
        browser.newContext(),
        browser.newContext(),
      ]);
      const pages = await Promise.all(contexts.map((c) => c.newPage()));
      const errors = pages.map((page) => collectConsoleErrors(page));
      await Promise.all(
        pages.map(async (page) => {
          await page.goto(new URL("/stage", baseURL).toString());
          await page.waitForSelector('body[data-layout-code="ndi-fullscreen"]', {
            timeout: 30_000,
          });
          const video = page.locator('video[data-role="ndi-video"]');
          await expect(video).toHaveAttribute("data-source-id", src.id);
          await expect
            .poll(
              () =>
                video.evaluate(
                  (v: HTMLVideoElement) =>
                    v.getVideoPlaybackQuality().totalVideoFrames,
                ),
              {
                timeout: 30_000,
                message: `${visit} visit: a display never presented a frame`,
              },
            )
            .toBeGreaterThan(0);
          await expect(page.locator(".stage-ndi__overlay")).toHaveCount(0);
        }),
      );

      const snapshot = await request.get(
        new URL(`/ndi/snapshot/${src.id}`, baseURL).toString(),
      );
      const { encoderCount, consumerCount } = await snapshot.json();
      expect(
        { encoderCount, consumerCount },
        `${visit} visit: one encoder for both displays`,
      ).toEqual({ encoderCount: 1, consumerCount: 2 });
      expect(errors.flat(), "the consoles must stay clean").toEqual([]);

      // A page that is left says goodbye. (A closed browser may not get to it;
      // the server then waits a minute before it lets go.)
      await Promise.all(pages.map((page) => page.goto("about:blank")));
      await expect
        .poll(
          async () => {
            const now = await request.get(
              new URL(`/ndi/snapshot/${src.id}`, baseURL).toString(),
            );
            return (await now.json()).consumerCount;
          },
          { timeout: 30_000, message: `${visit} visit: the displays left` },
        )
        .toBe(0);
      await Promise.all(contexts.map((c) => c.close()));
    }
  } finally {
    await cleanupSource(request, src.id);
  }
});

/** Frames that the page's own picture showed during the next second. */
async function framesInASecond(page: Page): Promise<number> {
  return page.evaluate(async () => {
    const shown = () =>
      document
        .querySelector<HTMLVideoElement>('video[data-role="ndi-video"]')
        ?.getVideoPlaybackQuality().totalVideoFrames ?? 0;
    const before = shown();
    await new Promise((resolve) => setTimeout(resolve, 1000));
    return shown() - before;
  });
}

// The usual way back: the pipeline ends once (the source had an error), the
// server builds it again and the display goes on by itself. Only when that
// fails for a minute does the page reload itself (the next test).
test("stage goes on playing after the pipeline ended once, without a reload (synthetic source) @video-codec @synthetic-ndi", async ({
  page,
  request,
}) => {
  const synthetic = await discoverSyntheticSource(request);
  expect(
    synthetic,
    "synthetic NDI source '(PRESENTER-TEST)' must be on the network — start ndi_test_sender",
  ).toBeTruthy();
  const src = await createAndActivateSource(
    request,
    synthetic!.name,
    "Synthetic-E2E-Pipeline-Ended",
  );
  try {
    await waitForPipelineStreaming(request, src.id);
    const layout = await request.post(
      new URL("/stage/layout", baseURL).toString(),
      { data: { code: "ndi-fullscreen" } },
    );
    expect(layout.ok()).toBe(true);
    let loads = 0;
    page.on("load", () => {
      loads += 1;
    });
    await page.goto(new URL("/stage", baseURL).toString());
    await page.waitForSelector('body[data-layout-code="ndi-fullscreen"]', {
      timeout: 30_000,
    });
    await expect
      .poll(() => framesInASecond(page), {
        timeout: 30_000,
        message: "the display never played",
      })
      .toBeGreaterThan(15);

    const kill = await request.post(
      new URL(`/test/ndi/kill-pipeline/${src.id}`, baseURL).toString(),
    );
    expect(kill.status(), await kill.text()).toBe(204);
    // The picture really stops, or the next wait would prove nothing.
    await expect
      .poll(() => framesInASecond(page), {
        timeout: 10_000,
        intervals: [0],
        message: "the picture did not stop after the pipeline ended",
      })
      .toBe(0);
    await expect
      .poll(() => framesInASecond(page), {
        timeout: 20_000,
        intervals: [0],
        message: "the picture did not come back by itself",
      })
      .toBeGreaterThan(15);
    expect(loads, "the page must not reload for this").toBe(1);
  } finally {
    await cleanupSource(request, src.id);
  }
});

// ── Test 5: the #401 LAST-RESORT page-reload guard. When the stage stream
// stays dead (no decoded frames) long enough that reconnect+backoff alone has
// NOT recovered it, the WASM watchdog escalates to a full `window.location.
// reload()` — the adb-independent replacement for the Fully Kiosk auto-reload
// lost on com.tcl.browser. The reload horizon is normally 60s; this test
// lowers it to a few seconds via the read-only `?ndiReloadMs` query param
// (production pages never carry it) so the full reload path runs
// deterministically. We get real frames flowing, then kill the server-side
// pipeline so frames stop, and assert the document RELOADS (a fresh page load
// the test observes), then resumes presenting frames after re-negotiation.
//
// What this proves: the end-to-end wiring — page-session escalation timer →
// `should_escalate_reload` → real `window.location.reload()` → fresh WHEP
// negotiation. The conservative 60s threshold and "never fire during a normal
// reconnect" property are proven separately by the WASM unit suite
// (ndi_watchdog::tests) — a real 60s no-frames E2E wait is impractical, so the
// override exercises the same code path on a short clock.
test("stage performs LAST-RESORT page reload after prolonged video stall (synthetic source) @video-codec @synthetic-ndi", async ({
  page,
  request,
}) => {
  const synthetic = await discoverSyntheticSource(request);
  expect(
    synthetic,
    "synthetic NDI source '(PRESENTER-TEST)' must be on the network — start ndi_test_sender",
  ).toBeTruthy();

  const src = await createAndActivateSource(
    request,
    synthetic!.name,
    "Synthetic-E2E-Reload",
  );
  try {
    await waitForPipelineStreaming(request, src.id);

    const layoutResp = await request.post(
      new URL("/stage/layout", baseURL).toString(),
      { data: { code: "ndi-fullscreen" } },
    );
    expect(
      layoutResp.ok(),
      "switching stage layout to ndi-fullscreen must succeed",
    ).toBe(true);

    // Count document loads the test observes — the initial load plus any
    // reload the watchdog triggers. `page.on("load")` fires once per committed
    // navigation (incl. location.reload()).
    let loadCount = 0;
    page.on("load", () => {
      loadCount += 1;
    });

    // Errors only: the stall phase legitimately emits watchdog/reconnect
    // WARNINGS by design (same convention as the recovery/reactivate tests).
    const consoleErrors: string[] = [];
    page.on("console", (msg) => {
      if (msg.type() === "error") consoleErrors.push(msg.text());
    });

    // #850 §14: what each page load found in the back-off counter, logged where
    // a reload cannot lose it.
    await page.addInitScript(() => {
      const seen = sessionStorage.getItem("presenter:ndiFruitlessReloads");
      const log = sessionStorage.getItem("e2eFruitlessAtLoad") ?? "";
      sessionStorage.setItem("e2eFruitlessAtLoad", `${log}|${seen ?? "none"}`);
    });

    // Lower the reload horizon to ~3s so the escalation fires within the
    // pipeline-rebuild gap instead of after 60s. Production never sets this.
    const stageUrl = new URL("/stage", baseURL);
    stageUrl.searchParams.set("ndiReloadMs", "3000");
    // #422: bypass the #410 /healthz streaming gate so the reload fires on the
    // no-frames horizon alone. The continuous pipeline-kill below makes the
    // server NOT streaming, which the #410 gate would (correctly) treat as
    // "source down → don't reload" — so without this the reload never fires and
    // the test deadlocks. A pipeline-kill cannot create the gate's real
    // "server-streaming-but-this-consumer-stuck" precondition; that branch stays
    // covered by the ndi_reload_guard unit tests. Production never sets this.
    stageUrl.searchParams.set("ndiReloadSkipHealthz", "1");
    await page.goto(stageUrl.toString());
    await page.waitForSelector('body[data-wasm-ready="true"]', {
      timeout: 30_000,
    });
    await page.waitForSelector('body[data-layout-code="ndi-fullscreen"]', {
      timeout: 10_000,
    });

    const video = page.locator('video[data-role="ndi-video"]').first();
    await expect(video).toBeVisible({ timeout: 15_000 });

    const framesPresented = () =>
      video.evaluate(
        (v: HTMLVideoElement) => v.getVideoPlaybackQuality().totalVideoFrames,
      );

    // Phase 1: initial playback presents frames (timer keeps resetting).
    await expect
      .poll(framesPresented, {
        timeout: 25_000,
        message: "initial NDI playback never presented a frame",
      })
      .toBeGreaterThan(0);

    const loadsBeforeStall = loadCount;

    // Phase 2: kill the server pipeline repeatedly so frames stay GONE past
    // the lowered reload horizon (each kill triggers a rebuild that would
    // otherwise recover within a few seconds; re-killing keeps the no-frames
    // window open long enough for the ~3s escalation to fire). The
    // test-helpers route is required on the e2e-ndi lane.
    const kill = async () =>
      request.post(
        new URL(`/test/ndi/kill-pipeline/${src.id}`, baseURL).toString(),
      );
    const firstKill = await kill();
    if (
      firstKill.status() === 404 &&
      (await firstKill.text()).includes("Not Found")
    ) {
      throw new Error("binary built without `test-helpers` feature; the kill route is absent");
    }
    expect(firstKill.status(), "kill endpoint must return 204").toBe(204);

    // Phase 3: within the reload horizon + margin, the document must RELOAD.
    // Re-kill on each poll so a fast rebuild can't feed frames and reset the
    // page-session timer before the escalation fires.
    await expect
      .poll(
        async () => {
          if (loadCount > loadsBeforeStall) return true;
          await kill().catch(() => {});
          return loadCount > loadsBeforeStall;
        },
        {
          timeout: 30_000,
          intervals: [500, 500, 1000, 1000, 1000, 1000, 1000],
          message:
            "stage did not perform a LAST-RESORT page reload while video " +
            "stayed dead past the (lowered) reload horizon (#401)",
        },
      )
      .toBe(true);

    // After the reload fired, assert recovery on a PRODUCTION-threshold page:
    // re-navigate to a clean /stage (no ndiReloadMs) so the post-reload page
    // uses the real 60s horizon and can't re-escalate while the killed pipeline
    // rebuilds and the fresh DOM negotiates WHEP. On a loaded runner first frame
    // can exceed the lowered 3s horizon, which would churn extra reloads
    // (flake-hardening, #401 review).
    const cleanStageUrl = new URL("/stage", baseURL);
    await page.goto(cleanStageUrl.toString());
    await page.waitForSelector('body[data-wasm-ready="true"]', {
      timeout: 30_000,
    });
    const videoAfter = page.locator('video[data-role="ndi-video"]').first();
    await expect(videoAfter).toBeVisible({ timeout: 15_000 });
    await expect
      .poll(
        () =>
          videoAfter.evaluate(
            (v: HTMLVideoElement) =>
              v.getVideoPlaybackQuality().totalVideoFrames,
          ),
        {
          timeout: 30_000,
          message: "stage never resumed presenting frames after the reload",
        },
      )
      .toBeGreaterThan(0);

    // The reload counted itself for the next page; a decoded frame forgets it.
    expect(
      await page.evaluate(() => sessionStorage.getItem("e2eFruitlessAtLoad")),
    ).toContain('|"1"');
    await expect
      .poll(() =>
        page.evaluate(() =>
          sessionStorage.getItem("presenter:ndiFruitlessReloads"),
        ),
      )
      .toBeNull();

    // This test DELIBERATELY kills the server NDI pipeline repeatedly, so the
    // browser logs transient "Failed to load resource … 503 (Service
    // Unavailable)" while the server is mid-kill/rebuild — an expected artifact
    // of the test's own kill loop, not an app bug (#413, was flaking PRs). Drop
    // those resource-load errors; any OTHER console error (uncaught exception,
    // WASM panic, WebRTC failure) still fails the test.
    const unexpectedErrors = consoleErrors.filter(
      (e) => !/Failed to load resource/i.test(e),
    );
    expect(
      unexpectedErrors,
      `browser console must have zero unexpected errors, got: ${unexpectedErrors.join("; ")}`,
    ).toEqual([]);
  } finally {
    await cleanupSource(request, src.id);
  }
});

// ── Test 6: the #757 regression — re-activating the ALREADY-active source must
// NOT permanently hide the stage video. Live on prod v0.4.268 (2026-09-01): the
// operator pressing "zapnúť NDI" on the source that was already active flipped
// the <video> to `stage-ndi-video--dormant` (opacity:0) within ~500ms and it
// NEVER recovered, while frames kept presenting at 30fps. Root cause: the
// `NdiSourceActivated` handler reset `ndi_frames_live` false on every
// activation, but `mark_frames_live` only re-emits true on the per-session
// frames_live Cell's false→true transition — and on a same-source
// re-activation the pipeline never stopped, so the Cell stayed true → the
// shared signal was stuck false forever. This drives the exact user-visible
// flow end-to-end (real frames flowing → activate the SAME source → the video
// must stay revealed). Frame-advance past the ~500ms bug window is the settle
// signal — no arbitrary sleep.
test("stage keeps NDI video revealed after re-activating the ALREADY-active source (#757 regression) @video-codec @synthetic-ndi", async ({
  page,
  request,
}) => {
  const synthetic = await discoverSyntheticSource(request);
  expect(
    synthetic,
    "synthetic NDI source '(PRESENTER-TEST)' must be on the network — start ndi_test_sender",
  ).toBeTruthy();

  const src = await createAndActivateSource(
    request,
    synthetic!.name,
    "Synthetic-E2E-Reactivate-Same",
  );
  try {
    await waitForPipelineStreaming(request, src.id);

    const layoutResp = await request.post(
      new URL("/stage/layout", baseURL).toString(),
      { data: { code: "ndi-fullscreen" } },
    );
    expect(
      layoutResp.ok(),
      "switching stage layout to ndi-fullscreen must succeed",
    ).toBe(true);

    const consoleErrors: string[] = [];
    page.on("console", (msg) => {
      if (msg.type() === "error") consoleErrors.push(msg.text());
    });

    await page.goto(new URL("/stage", baseURL).toString());
    await page.waitForSelector('body[data-wasm-ready="true"]', {
      timeout: 30_000,
    });
    await page.waitForSelector('body[data-layout-code="ndi-fullscreen"]', {
      timeout: 10_000,
    });

    const video = page.locator('video[data-role="ndi-video"]');
    await expect(video).toBeVisible({ timeout: 15_000 });

    const framesPresented = () =>
      video.evaluate(
        (v: HTMLVideoElement) => v.getVideoPlaybackQuality().totalVideoFrames,
      );

    // Phase 1: initial playback presents frames and the <video> is revealed
    // (not dormant/opacity:0) — the healthy baseline before the re-activation.
    await expect
      .poll(framesPresented, {
        timeout: 25_000,
        message: "initial NDI playback never presented a frame",
      })
      .toBeGreaterThan(0);
    await expect(video).not.toHaveClass(/stage-ndi-video--dormant/, {
      timeout: 10_000,
    });
    const baseline = await framesPresented();

    // Phase 2: re-activate the SAME already-active source (exactly what the
    // operator's "zapnúť NDI" does). No deactivate — the pipeline never stops,
    // and <NdiVideo> is NOT remounted (same source id dedups), so the same
    // <video> element keeps presenting frames throughout.
    const reactivate = await request.post(
      new URL(
        `/integrations/video-sources/${src.id}/activate`,
        baseURL,
      ).toString(),
      { data: {} },
    );
    expect(reactivate.ok(), "re-activating the same source must succeed").toBe(
      true,
    );

    // #757 core: the <video> must NEVER go dormant during/after the same-source
    // re-activation. We sample the dormant class on EVERY poll across the
    // frame-advance settle window (frame advance is the settle signal, not an
    // arbitrary sleep) and latch if it is EVER observed. A plain
    // `.not.toHaveClass` only asserts the END state (retries until the class is
    // absent), so a regression of the layer-1 handler guard alone — which the
    // layer-2 ticker heals after ~1s — would leave only a ~1s dormant BLINK
    // that a trailing end-state check misses while the user-visible black flash
    // returns on every "zapnúť NDI". Sampling across the window (~150ms cadence)
    // catches both the permanent stuck-dormant (original bug) and the transient
    // blink (handler-guard-only regression). The desync is that frames KEEP
    // flowing while the shared signal is stuck false, so frame advance alone
    // cannot mask it — the class sampling is what catches it.
    let everDormant = false;
    await expect
      .poll(
        async () => {
          everDormant ||= await video.evaluate((v: HTMLVideoElement) =>
            v.classList.contains("stage-ndi-video--dormant"),
          );
          return framesPresented();
        },
        {
          timeout: 25_000,
          intervals: [150],
          message:
            "frames stopped presenting after same-source re-activation (unexpected — pipeline should be untouched)",
        },
      )
      .toBeGreaterThan(baseline + 30);
    expect(
      everDormant,
      "video went dormant (stage-ndi-video--dormant) at any point during/after same-source re-activation",
    ).toBe(false);

    // End-state belt-and-braces: also confirm the <video> is not dormant now.
    await expect(video).not.toHaveClass(/stage-ndi-video--dormant/, {
      timeout: 10_000,
    });

    expect(
      consoleErrors,
      `browser console must have zero errors, got: ${consoleErrors.join("; ")}`,
    ).toEqual([]);
  } finally {
    await cleanupSource(request, src.id);
  }
});

// ── Test 7 (#768): the BOOT-RESTORE fan-out drop regression guard.
//
// The 2026-09-13 SNV incident: the NDI pipeline the service restored
// AUTOMATICALLY on startup (Cameras::restore → Turn::start → start_pipeline)
// fed every WHEP consumer ~9.5 fps and dropped ~75% of
// encoded frames in the StreamProducer→appsrc bridge, while `state` stayed
// "streaming". A rebuild via API deactivate/activate produced a healthy 30 fps
// / 0-drop pipeline. This guard reproduces the RESTORE path (activate, then
// RESTART the server so the pipeline is rebuilt by the boot-restore code path,
// not the API-activate one), attaches ≥2 consumers, holds them, and asserts
// the per-pipeline + per-session drop ratio read from /ndi/snapshot stays
// healthy (<0.2). It is the RED test for the root-cause fix: if the restore
// path yields a degraded pipeline, dropRatio climbs toward ~0.75 and this
// fails. (A real reproduction of the incident's timeline offset may require
// long encoder-vs-join uptime that a short synthetic run cannot force; the
// guard still pins the healthy invariant and exercises the #768 metrics
// end-to-end.)
async function connectConsumersAndHold(
  page: Page,
  sourceId: string,
  n: number,
): Promise<{ error?: string }> {
  return page.evaluate(
    async ({ sourceId, n }) => {
      async function connectOne(): Promise<
        { ok: true; pc: RTCPeerConnection } | { ok: false; reason: string }
      > {
        const pc = new RTCPeerConnection();
        pc.addTransceiver("video", { direction: "recvonly" });
        pc.addTransceiver("audio", { direction: "recvonly" });
        await pc.setLocalDescription(await pc.createOffer());
        await new Promise<void>((res) => {
          if (pc.iceGatheringState === "complete") return res();
          pc.addEventListener("icegatheringstatechange", () => {
            if (pc.iceGatheringState === "complete") res();
          });
          setTimeout(res, 4000);
        });
        const resp = await fetch(`/ndi/whep/${sourceId}`, {
          method: "POST",
          headers: { "Content-Type": "application/sdp" },
          body: pc.localDescription!.sdp,
        });
        if (!resp.ok) {
          pc.close();
          return { ok: false, reason: `WHEP POST ${resp.status}` };
        }
        await pc.setRemoteDescription({ type: "answer", sdp: await resp.text() });
        return { ok: true, pc };
      }
      const conns = await Promise.all(
        Array.from({ length: n }, () => connectOne()),
      );
      const bad = conns.find((c) => !c.ok);
      if (bad) {
        for (const c of conns) if (c.ok) c.pc.close();
        return { error: (bad as { reason: string }).reason };
      }
      // Hold the peer connections open on window so the server-side consumers
      // stay attached while the test polls /ndi/snapshot. Released explicitly
      // by releaseHeldConsumers() below.
      (window as unknown as { __ndiHold: RTCPeerConnection[] }).__ndiHold =
        conns.map((c) => (c as { pc: RTCPeerConnection }).pc);
      return {};
    },
    { sourceId, n },
  );
}

async function releaseHeldConsumers(page: Page): Promise<void> {
  await page.evaluate(() => {
    const held = (window as unknown as { __ndiHold?: RTCPeerConnection[] })
      .__ndiHold;
    if (held) held.forEach((pc) => pc.close());
  });
}

test("boot-restore NDI pipeline delivers a healthy (low-drop) fan-out (synthetic source) @video-codec @synthetic-ndi", async ({
  page,
  request,
}, testInfo) => {
  const synthetic = await discoverSyntheticSource(request);
  expect(
    synthetic,
    "synthetic NDI source '(PRESENTER-TEST)' must be on the network — start ndi_test_sender",
  ).toBeTruthy();

  // Activate the source so the DB row is is_active=true — the precondition the
  // startup restore path reads.
  const src = await createAndActivateSource(
    request,
    synthetic!.name,
    "Synthetic-E2E-BootRestore",
  );
  try {
    await waitForPipelineStreaming(request, src.id);

    // RESTART the server on the SAME db + port. On boot it runs
    // `Cameras::restore` (the DB source is active) → the pipeline is
    // rebuilt by the BOOT-RESTORE path, which is what the incident implicated.
    const cfg = deriveTestConfig(testInfo);
    await stopServer(server);
    // Clear the handle BEFORE the (fallible) restart: if startTestServer throws,
    // afterAll's stopServer(undefined) is a safe no-op rather than re-killing an
    // already-dead process and hanging on an exit event that never comes.
    server = undefined;
    server = await startTestServer(port, dbUrl, cfg.oscPort);
    await waitForPipelineStreaming(request, src.id);

    // The page origin was served by the now-restarted server; (re)load it so
    // relative WHEP fetches hit the fresh server.
    await page.goto(new URL("/", baseURL).toString());

    // Attach 2 consumers (the incident showed identical drops across all
    // sessions — 2 is enough to reproduce the shared-encoder fan-out) and HOLD
    // them so they stay attached while we sample the server-side counters.
    const held = await connectConsumersAndHold(page, src.id, 2);
    expect(held.error, `WHEP consumers must connect — ${held.error}`).toBeFalsy();

    // Sample /ndi/snapshot for ~30s; the drop ratio is cumulative-since-join,
    // so the FINAL sample is the steady-state signal (the brief join-until-IDR
    // drop dilutes to nothing over 30s of healthy 30fps delivery).
    type Snap = {
      drop_ratio?: number;
      dropRatio?: number;
      consumer_count?: number;
      consumerCount?: number;
      // #854: the shared-encoder timestamp guard + lead meter.
      encoderTiming?: {
        installed?: boolean;
        encoderFactory?: string;
        framesSeen?: number;
        framesPulledBack?: number;
        correctionMs?: number;
        leadMs30s?: { min: number; max: number } | null;
      };
      sessions?: Array<{
        id?: string;
        dropRatio?: number;
        drop_ratio?: number;
        link?: unknown;
      }>;
    };
    let final: Snap | undefined;
    for (let i = 0; i < 30; i++) {
      await new Promise((r) => setTimeout(r, 1000));
      const resp = await request.get(
        new URL(`/ndi/snapshot/${src.id}`, baseURL).toString(),
      );
      if (resp.ok()) final = (await resp.json()) as Snap;
    }
    expect(final, "/ndi/snapshot must return a body for the restored source").toBeTruthy();

    // #768 D2b: PRINT (never assert) the per-link drop discriminator so CI logs
    // carry it — verdict/enough-data/DISCONT/lateness explain WHY if this ever
    // reds. Logged before the drop-ratio asserts so it survives a failure.
    console.log(
      `[e2e-evidence] #768 D2b link blocks: ${JSON.stringify(
        (final!.sessions ?? []).map((s) => ({ id: s.id, link: s.link })),
      )}`,
    );

    const consumers = final!.consumerCount ?? final!.consumer_count ?? 0;
    expect(consumers, "both held consumers must be attached server-side").toBe(2);

    const pipelineDrop = final!.dropRatio ?? final!.drop_ratio ?? 1;
    expect(
      pipelineDrop,
      `boot-restore pipeline drop ratio must stay healthy (<0.2); the #768 ` +
        `incident sustained ~0.75. Got ${pipelineDrop} — the restore path is ` +
        `dropping most of its encoded frames in the StreamProducer->appsrc bridge.`,
    ).toBeLessThan(0.2);

    for (const [i, s] of (final!.sessions ?? []).entries()) {
      const d = s.dropRatio ?? s.drop_ratio ?? 1;
      expect(
        d,
        `consumer ${i} drop ratio must stay healthy (<0.2), got ${d}`,
      ).toBeLessThan(0.2);
    }

    // #854: the shared-encoder timestamp guard is wired on the REAL ndisrc
    // pipeline and its output never leads the clock. dev2's NVENC keeps the
    // input PTS, so framesPulledBack should stay 0 — printed, not asserted
    // (the frame-counter case is covered by the Rust regression test).
    console.log(
      `[e2e-evidence] #854 encoderTiming: ${JSON.stringify(final!.encoderTiming)}`,
    );
    expect(
      final!.encoderTiming?.installed,
      "#854: the timestamp guard + lead meter must be installed on the restored pipeline",
    ).toBe(true);
    const healthResp = await request.get(new URL("/healthz", baseURL).toString());
    expect(healthResp.ok(), "/healthz must answer").toBe(true);
    const health = (await healthResp.json()) as {
      ndi_pipelines?: Array<{
        source_id: string;
        timestampLeadMs30s?: number | null;
        encoderTimestampGuard?: boolean;
        encoderTimestampCorrectionMs?: number;
        driftRebuilds?: number;
      }>;
    };
    const entry = (health.ndi_pipelines ?? []).find((p) => p.source_id === src.id);
    console.log(`[e2e-evidence] #854 /healthz entry: ${JSON.stringify(entry)}`);
    expect(entry, "/healthz must list the restored pipeline").toBeTruthy();
    expect(entry!.encoderTimestampGuard, "#854 guard flag on /healthz").toBe(true);
    expect(entry!.driftRebuilds, "#854: no drift self-heal rebuild on a healthy pipeline").toBe(0);
    const lead = entry!.timestampLeadMs30s;
    expect(typeof lead, "#854: frames flowed in the last 30 s, so the lead is measured").toBe(
      "number",
    );
    expect(
      lead as number,
      `#854: the shared encoder output must never be stamped ahead of the clock, got ${lead} ms`,
    ).toBeLessThanOrEqual(5);
  } finally {
    // Release the held consumers even on an assertion failure (they live on
    // window across page.evaluate calls); releaseHeldConsumers no-ops if none
    // were held. Then deactivate + delete the source.
    await releaseHeldConsumers(page);
    await cleanupSource(request, src.id);
  }
});

// ── Test 8 (#768 D6): per-session CLIENT stats surface in /ndi/snapshot.
// The stage POSTs its frame stats every ~5s to
// POST /ndi/sessions/{session_id}/client-stats; the server stores them on the
// WHEP session and exposes them under sessions[].client. This guards that a
// real browser stage's client report reaches the snapshot (so stage-side
// stutter is visible server-side without physical presence) — with zero
// console errors.
test("stage reports per-session client frame stats into /ndi/snapshot (synthetic source) @video-codec @synthetic-ndi", async ({
  page,
  request,
}) => {
  const synthetic = await discoverSyntheticSource(request);
  expect(
    synthetic,
    "synthetic NDI source '(PRESENTER-TEST)' must be on the network — start ndi_test_sender",
  ).toBeTruthy();

  const src = await createAndActivateSource(
    request,
    synthetic!.name,
    "Synthetic-E2E-ClientStats",
  );
  try {
    await waitForPipelineStreaming(request, src.id);

    const layoutResp = await request.post(
      new URL("/stage/layout", baseURL).toString(),
      { data: { code: "ndi-fullscreen" } },
    );
    expect(
      layoutResp.ok(),
      "switching stage layout to ndi-fullscreen must succeed",
    ).toBe(true);

    const consoleErrors: string[] = [];
    page.on("console", (msg) => {
      if (msg.type() === "error") consoleErrors.push(msg.text());
    });

    await page.goto(new URL("/stage", baseURL).toString());
    await page.waitForSelector('body[data-wasm-ready="true"]', {
      timeout: 30_000,
    });
    await page.waitForSelector('body[data-layout-code="ndi-fullscreen"]', {
      timeout: 10_000,
    });

    const video = page.locator('video[data-role="ndi-video"]');
    await expect(video).toBeVisible({ timeout: 15_000 });

    // Wait until the stage is genuinely presenting frames — the client
    // reporter's presentedFps is derived from that count.
    await expect
      .poll(
        () =>
          video.evaluate(
            (v: HTMLVideoElement) =>
              v.getVideoPlaybackQuality().totalVideoFrames,
          ),
        {
          timeout: 25_000,
          message: "stage never presented a frame",
        },
      )
      .toBeGreaterThan(0);

    // The reporter POSTs every ~5s; poll the snapshot until a session carries a
    // client block with a live presentedFps (> 0). Give it up to ~20s to allow
    // for the first interval plus one getStats round-trip.
    await expect
      .poll(
        async () => {
          const resp = await request.get(
            new URL(`/ndi/snapshot/${src.id}`, baseURL).toString(),
          );
          if (!resp.ok()) return 0;
          const snap = await resp.json();
          for (const s of snap.sessions ?? []) {
            const fps = s.client?.presentedFps;
            if (typeof fps === "number" && fps > 0) return fps;
          }
          return 0;
        },
        {
          timeout: 20_000,
          intervals: [1000],
          message:
            "no session reported client.presentedFps > 0 into /ndi/snapshot — " +
            "the D6 per-session client-stats POST never reached the server",
        },
      )
      .toBeGreaterThan(0);

    // The stored sample must carry a fresh (recent) ageMs staleness figure.
    const snapResp = await request.get(
      new URL(`/ndi/snapshot/${src.id}`, baseURL).toString(),
    );
    const snap = await snapResp.json();
    const withClient = (snap.sessions ?? []).find(
      (s: { client?: { presentedFps?: number; ageMs?: number } }) =>
        typeof s.client?.presentedFps === "number",
    );
    expect(
      withClient?.client?.ageMs,
      "the stored client sample must carry an ageMs staleness field",
    ).toBeLessThan(30_000);

    expect(
      consoleErrors,
      `browser console must have zero errors, got: ${consoleErrors.join("; ")}`,
    ).toEqual([]);
  } finally {
    await cleanupSource(request, src.id);
  }
});

// ── Test 8b: a 404 from client-stats STOPS that session's reporter.
// The server answers 404 only for a session it no longer has (reaped, e.g. ICE
// never connected), and that id never comes back — so the stage must stop
// POSTing for it instead of logging "Failed to load resource … 404" every ~5s.
// Pins the WIRING, not just the predicate: exactly one POST per session, then
// silence for ~3 more reporter intervals, one "reporter stopped" log line per
// session, and no console error beyond Chrome's own line for each single 404.
test("stage stops the per-session client-stats reporter after a 404 (synthetic source) @video-codec @synthetic-ndi", async ({
  page,
  request,
}) => {
  const synthetic = await discoverSyntheticSource(request);
  expect(
    synthetic,
    "synthetic NDI source '(PRESENTER-TEST)' must be on the network — start ndi_test_sender",
  ).toBeTruthy();

  const src = await createAndActivateSource(
    request,
    synthetic!.name,
    "Synthetic-E2E-ClientStats404",
  );
  try {
    await waitForPipelineStreaming(request, src.id);

    const layoutResp = await request.post(
      new URL("/stage/layout", baseURL).toString(),
      { data: { code: "ndi-fullscreen" } },
    );
    expect(
      layoutResp.ok(),
      "switching stage layout to ndi-fullscreen must succeed",
    ).toBe(true);

    // Every client-stats POST answers 404, counted per session id.
    const hitsBySession = new Map<string, number>();
    await page.route("**/ndi/sessions/*/client-stats", async (route) => {
      const match = /\/ndi\/sessions\/([^/]+)\/client-stats/.exec(
        route.request().url(),
      );
      const id = match ? match[1] : "?";
      hitsBySession.set(id, (hitsBySession.get(id) ?? 0) + 1);
      await route.fulfill({
        status: 404,
        contentType: "application/json",
        body: '{"error":"NDI session not found"}',
      });
    });

    const consoleErrors: string[] = [];
    const stoppedLogs: string[] = [];
    page.on("console", (msg) => {
      const text = msg.text();
      if (msg.type() === "error" || msg.type() === "warning") {
        consoleErrors.push(`[${msg.type()}] ${text}`);
      } else if (/reporter stopped/.test(text)) {
        stoppedLogs.push(text);
      }
    });

    await page.goto(new URL("/stage", baseURL).toString());
    await page.waitForSelector('body[data-wasm-ready="true"]', {
      timeout: 30_000,
    });
    await page.waitForSelector('body[data-layout-code="ndi-fullscreen"]', {
      timeout: 10_000,
    });
    const video = page.locator('video[data-role="ndi-video"]');
    await expect(video).toBeVisible({ timeout: 15_000 });
    // The session is up once frames present (WHEP connect can take ~10s on
    // a loaded runner); only then does the 20s first-POST window start.
    await expect
      .poll(
        () =>
          video.evaluate(
            (v: HTMLVideoElement) =>
              v.getVideoPlaybackQuality().totalVideoFrames,
          ),
        { timeout: 25_000, message: "stage never presented a frame" },
      )
      .toBeGreaterThan(0);

    // The first POST lands ~5s after the session is up (plus getStats).
    await expect
      .poll(() => hitsBySession.size, {
        timeout: 20_000,
        intervals: [500],
        message: "the stage never POSTed its per-session client stats",
      })
      .toBeGreaterThan(0);

    // ~3 more reporter intervals: a reporter that ignores the 404 POSTs again.
    await page.waitForTimeout(16_000);

    for (const [id, hits] of hitsBySession) {
      expect(
        hits,
        `session ${id} kept POSTing client stats after its 404 (${hits} POSTs)`,
      ).toBe(1);
    }
    // Poll the lines themselves: a failure then prints the LAST received list
    // (a message template would freeze the list at poll creation).
    await expect
      .poll(() => [...stoppedLogs], {
        timeout: 5_000,
        message: `one "reporter stopped" log line per 404'd session`,
      })
      .toHaveLength(hitsBySession.size);
    const failedLoads = consoleErrors.filter((e) =>
      /Failed to load resource.*404/i.test(e),
    );
    expect(
      failedLoads.length,
      `at most Chrome's own line for each single 404, got: ${failedLoads.join("; ")}`,
    ).toBeLessThanOrEqual(hitsBySession.size);
    expect(
      consoleErrors.filter((e) => !failedLoads.includes(e)),
      "browser console must have no other errors or warnings",
    ).toEqual([]);
  } finally {
    await cleanupSource(request, src.id);
  }
});

// ── Test 9 (#768 H4): SOURCE-INTERRUPTION mid-stream fan-out drop guard.
//
// H4: between 01:47 and 06:41 on the incident Sunday the Resolume/cg-obs NDI
// SENDER likely restarted/stalled while the presenter pipeline kept running
// with 0 consumers. Hypothesis: the ndisrc timestamp jump / DISCONT / reconnect
// on the source's return leaves the producer branch (encoder + StreamProducer
// appsink) in a state where every LATER consumer join drops ~75%.
//
// This guard reproduces that shape with a DEDICATED synthetic sender the test
// owns (unique ndi-name, so it never disturbs the shared lane sender): stream
// with 0 consumers → hard-kill the sender (~20s source gap, pipeline keeps
// running) → restart it (fresh receive-time timestamps / DISCONT) → attach 2
// WHEP consumers → hold 30s → assert the fan-out stays healthy (dropRatio30s +
// cumulative < 0.2). If H4 reproduces, drops persist after the join and this
// reds; the printed per-session `link.verdict` says queueOverflow (H4) vs
// keyframeWait (join transient). Structural analysis (comment #768 lane 6)
// predicts a proven-negative on the synthetic path — this stays a permanent
// guard for a real scenario either way.

function ndiSenderCommand(): string {
  // Prebuilt only (#802, Tier-0): CI ships ndi_test_sender in build-artifacts;
  // a missing binary throws with the `gh run download` recipe.
  return resolvePrebuiltCommand(REPO_ROOT, {
    bin: "ndi_test_sender",
    pkg: "presenter-ndi",
    features: ["test-helpers"],
  });
}

/** Start a DEDICATED synthetic NDI sender under `ndiName`, isolated from the
 * shared lane sender so this test can kill/restart it freely. Like that one it
 * sends with the closed library, as Resolume and the cameras do; the job's own
 * NDI_RUNTIME_DIR_V6 names nstack, which only presenter receives with. */
function startDedicatedSyntheticSender(ndiName: string): ChildProcess {
  return spawn(
    "bash",
    ["-lc", `PRESENTER_NDI_TEST_NAME=${ndiName} ${ndiSenderCommand()}`],
    {
      cwd: REPO_ROOT,
      env: { ...process.env, NDI_RUNTIME_DIR_V6: "/usr/lib/ndi" },
      stdio: "inherit",
    },
  );
}

async function killSender(proc: ChildProcess): Promise<void> {
  if (proc.exitCode !== null || proc.signalCode !== null) return;
  proc.kill("SIGKILL");
  await once(proc, "exit").catch(() => {});
}

/** Poll /ndi/sources (up to ~30s, matching discoverSyntheticSource) for a
 * source whose name includes `needle`. */
async function discoverSyntheticSourceByName(
  request: APIRequestContext,
  needle: string,
): Promise<{ name: string } | undefined> {
  for (let i = 0; i < 30; i++) {
    const resp = await request.get(new URL("/ndi/sources", baseURL).toString());
    if (resp.ok()) {
      const list = await resp.json();
      if (Array.isArray(list)) {
        const found = list.find((s: { name: string }) =>
          s.name.includes(needle),
        );
        if (found) return found;
      }
    }
    await new Promise((r) => setTimeout(r, 1000));
  }
  return undefined;
}

test("SOURCE interruption mid-stream keeps the fan-out healthy — H4 (#768) (synthetic source) @video-codec @synthetic-ndi", async ({
  page,
  request,
}) => {
  // This test is wall-clock-bound BY DESIGN (10s zero-consumer hold + 20s source
  // gap + 8s resume + 30s steady-state sampling + discovery/streaming polls), not
  // by a tight assertion. On the shared, load-sensitive dev2 runner those fixed
  // waits + poll budgets + per-GET latencies inflate together, so give it a
  // generous per-test budget above the 180s describe default (#768 review 🟡).
  test.setTimeout(240_000);
  // Unique ndi-name → this test owns the source lifecycle without disturbing the
  // shared "(PRESENTER-TEST)" sender every other @synthetic-ndi test discovers.
  const ndiName = "PRESENTER-TEST-H4";
  const needle = "(PRESENTER-TEST-H4)";
  let sender: ChildProcess | undefined = startDedicatedSyntheticSender(ndiName);
  let src: { id: string } | undefined;
  try {
    const synthetic = await discoverSyntheticSourceByName(request, needle);
    expect(
      synthetic,
      `dedicated H4 synthetic source '${needle}' must appear on the network — start ndi_test_sender`,
    ).toBeTruthy();

    src = await createAndActivateSource(
      request,
      synthetic!.name,
      "Synthetic-E2E-H4-SourceInterrupt",
    );
    await waitForPipelineStreaming(request, src.id);

    // Run the producer branch with ZERO consumers before the interruption — the
    // incident precondition (the Sunday pipeline streamed with 0 consumers).
    await new Promise((r) => setTimeout(r, 10_000));

    // INTERRUPT: hard-kill the sender (abrupt source loss), keep the server
    // pipeline running. ndisrc goes silent without erroring, so the pipeline
    // stays streaming with 0 consumers across the gap (ndi skill: the ~30s
    // reconnect loop holds state=streaming while the source is silent).
    await killSender(sender);
    sender = undefined;
    await new Promise((r) => setTimeout(r, 20_000)); // ~20s source gap

    // RESTART with the SAME ndi-name → ndisrc reconnects by name and resumes
    // with FRESH receive-time timestamps (a timestamp jump / DISCONT on the
    // first post-gap buffer) — the exact H4 condition under test. No re-activate:
    // the pipeline was never torn down; it reconnects to the source by name.
    sender = startDedicatedSyntheticSender(ndiName);
    await waitForPipelineStreaming(request, src.id);
    await new Promise((r) => setTimeout(r, 8_000)); // let frames actually resume

    // Attach 2 consumers to the POST-interruption pipeline and hold them.
    await page.goto(new URL("/", baseURL).toString());
    const held = await connectConsumersAndHold(page, src.id, 2);
    expect(held.error, `WHEP consumers must connect — ${held.error}`).toBeFalsy();

    // Sample /ndi/snapshot for ~30s (each read also warms the trailing-30s
    // window); the FINAL sample is the steady-state signal.
    type Snap = {
      dropRatio?: number;
      drop_ratio?: number;
      dropRatio30s?: number | null;
      drop_ratio_30s?: number | null;
      consumerCount?: number;
      consumer_count?: number;
      sessions?: Array<{
        id?: string;
        dropRatio?: number;
        drop_ratio?: number;
        dropRatio30s?: number | null;
        drop_ratio_30s?: number | null;
        link?: unknown;
      }>;
    };
    let final: Snap | undefined;
    for (let i = 0; i < 30; i++) {
      await new Promise((r) => setTimeout(r, 1000));
      const resp = await request.get(
        new URL(`/ndi/snapshot/${src.id}`, baseURL).toString(),
      );
      if (resp.ok()) final = (await resp.json()) as Snap;
    }
    expect(
      final,
      "/ndi/snapshot must return a body for the source",
    ).toBeTruthy();

    // PRINT (never assert) the per-link discriminator so CI logs explain WHY if
    // this ever reds: link.verdict = queueOverflow (H4 reproduced) vs
    // keyframeWait (join transient). Logged before the asserts so it survives a
    // failure.
    console.log(
      `[e2e-evidence] #768 H4 link blocks: ${JSON.stringify(
        (final!.sessions ?? []).map((s) => ({
          id: s.id,
          dropRatio30s: s.dropRatio30s ?? s.drop_ratio_30s,
          link: s.link,
        })),
      )}`,
    );

    const consumers = final!.consumerCount ?? final!.consumer_count ?? 0;
    expect(consumers, "both held consumers must be attached server-side").toBe(
      2,
    );

    // H4 assertion: the post-interruption pipeline must NOT sustain the ~0.75
    // drop the incident showed. Prefer the trailing-30s window (the sensitive
    // mid-life signal); fall back to cumulative when it has not warmed. Both < 0.2.
    const pipe30 = final!.dropRatio30s ?? final!.drop_ratio_30s;
    if (pipe30 !== null && pipe30 !== undefined) {
      expect(
        pipe30,
        `post-interruption pipeline dropRatio30s must stay healthy (<0.2); ` +
          `H4 (source-interruption fan-out drop) would reproduce at ~0.75. Got ${pipe30}.`,
      ).toBeLessThan(0.2);
    }
    const pipeCum = final!.dropRatio ?? final!.drop_ratio ?? 1;
    expect(
      pipeCum,
      `post-interruption pipeline cumulative dropRatio must stay healthy (<0.2). Got ${pipeCum}.`,
    ).toBeLessThan(0.2);

    for (const [i, s] of (final!.sessions ?? []).entries()) {
      const s30 = s.dropRatio30s ?? s.drop_ratio_30s;
      if (s30 !== null && s30 !== undefined) {
        expect(
          s30,
          `consumer ${i} dropRatio30s must stay healthy (<0.2), got ${s30}`,
        ).toBeLessThan(0.2);
      }
      const sCum = s.dropRatio ?? s.drop_ratio ?? 1;
      expect(
        sCum,
        `consumer ${i} cumulative dropRatio must stay healthy (<0.2), got ${sCum}`,
      ).toBeLessThan(0.2);
    }
  } finally {
    await releaseHeldConsumers(page);
    if (src) await cleanupSource(request, src.id);
    if (sender) await killSender(sender);
  }
});
