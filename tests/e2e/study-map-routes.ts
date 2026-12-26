/**
 * #1089 — the place sheet's external requests answered inside the test, so CI
 * needs no internet and the console stays clean: OpenFreeMap's TileJSON, its
 * vector tiles and glyphs (empty: a map with no data draws nothing and logs
 * nothing), AWS Terrain Tiles (a real 256 × 256 Terrarium PNG at sea level:
 * MapLibre refuses a smaller one), EOX's satellite tiles, Wikimedia photos, YouTube thumbnails and
 * the privacy-enhanced embed. Every asked URL is recorded.
 */
import type { Page } from "@playwright/test";
import { crc32, deflateSync } from "node:zlib";

/** The WebGL the era map needs, in headless Chromium (SwiftShader). */
export const WEBGL_LAUNCH = {
  launchOptions: {
    args: ["--enable-unsafe-swiftshader", "--use-angle=swiftshader", "--ignore-gpu-blocklist"],
  },
};

function chunk(type: string, data: Buffer): Buffer {
  const length = Buffer.alloc(4);
  length.writeUInt32BE(data.length);
  const body = Buffer.concat([Buffer.from(type, "ascii"), data]);
  const crc = Buffer.alloc(4);
  crc.writeUInt32BE(crc32(body) >>> 0);
  return Buffer.concat([length, body, crc]);
}

/** A square RGB PNG of one colour. */
export function solidPng(size: number, [r, g, b]: [number, number, number]): Buffer {
  const header = Buffer.alloc(13);
  header.writeUInt32BE(size, 0);
  header.writeUInt32BE(size, 4);
  header[8] = 8; // bit depth
  header[9] = 2; // RGB
  const row = Buffer.alloc(1 + size * 3);
  for (let x = 0; x < size; x++) row.set([r, g, b], 1 + x * 3);
  const pixels = Buffer.concat(Array.from({ length: size }, () => row));
  return Buffer.concat([
    Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
    chunk("IHDR", header),
    chunk("IDAT", deflateSync(pixels)),
    chunk("IEND", Buffer.alloc(0)),
  ]);
}

/** Terrarium encodes height as R*256 + G + B/256 − 32768: 0 m = (128, 0, 0). */
const SEA_LEVEL = solidPng(256, [128, 0, 0]);
const LAND = solidPng(256, [90, 110, 70]);
const PHOTO = solidPng(8, [180, 170, 150]);

const TILEJSON = {
  tilejson: "3.0.0",
  tiles: ["https://tiles.openfreemap.org/planet/e2e/{z}/{x}/{y}.pbf"],
  minzoom: 0,
  maxzoom: 14,
  vector_layers: [
    { id: "water", fields: {} },
    { id: "waterway", fields: {} },
    { id: "landcover", fields: {} },
  ],
};

/** The caption track the stub player tells it has; `null` = an automatic one only, never listed. */
export interface StubVideo {
  track: Record<string, string> | null;
  /** It keeps its captions to itself until the test sends the frame `{event: "tell"}`. */
  silent?: boolean;
}
const UPLOADED: StubVideo = { track: { languageCode: "en", kind: "", vss_id: ".en" } };

/**
 * YouTube's embedded player as the page sees it (#1118): it answers `listening` with the messages
 * the real one sent on 23.12.2026, and keeps what it was told to do in `#heard`.
 */
function stubPlayer({ track, silent }: StubVideo): string {
  const captions = { track: track ?? {}, tracklist: track ? [track] : [] };
  return `<!doctype html><title>video</title><pre id="heard" data-commands="0"></pre><script>
    const page = new URLSearchParams(location.search).get("origin");
    const say = (event, info) =>
      parent.postMessage(JSON.stringify({ event, info, channel: "widget" }), page);
    const tell = () =>
      say("apiInfoDelivery", { namespaces: ["captions"], captions: ${JSON.stringify(captions)} });
    addEventListener("message", (ev) => {
      if (ev.origin !== page) return;
      const told = JSON.parse(ev.data);
      if (told.event === "listening") {
        say("initialDelivery", { playerState: 3 });
        if (!${Boolean(silent)}) tell();
        say("infoDelivery", { playerState: 1, currentTime: 0.1 });
        return;
      }
      if (told.event === "tell") return tell();
      const heard = document.getElementById("heard");
      if (told.args[1] === "fontSize") {
        heard.dataset.size = told.args[2];
        return;
      }
      heard.textContent = ev.data;
      heard.dataset.commands = String(Number(heard.dataset.commands) + 1);
      heard.dataset.last = told.args[2].languageCode;
    });
  </script>`;
}

export async function serveMapAndMedia(
  page: Page,
  asked: string[],
  video: StubVideo = UPLOADED,
): Promise<void> {
  await page.route(/^https:\/\/tiles\.openfreemap\.org\//, (route) => {
    const url = route.request().url();
    asked.push(url);
    if (url === "https://tiles.openfreemap.org/planet") {
      return route.fulfill({ status: 200, contentType: "application/json", body: JSON.stringify(TILEJSON) });
    }
    return route.fulfill({ status: 200, contentType: "application/x-protobuf", body: Buffer.alloc(0) });
  });
  await page.route(/^https:\/\/s3\.amazonaws\.com\/elevation-tiles-prod\//, (route) => {
    asked.push(route.request().url());
    return route.fulfill({ status: 200, contentType: "image/png", body: SEA_LEVEL });
  });
  await page.route(/^https:\/\/tiles\.maps\.eox\.at\//, (route) => {
    asked.push(route.request().url());
    return route.fulfill({ status: 200, contentType: "image/png", body: LAND });
  });
  await page.route(/^https:\/\/(upload|commons)\.wikimedia\.org\/|^https:\/\/i\.ytimg\.com\//, (route) => {
    asked.push(route.request().url());
    return route.fulfill({ status: 200, contentType: "image/png", body: PHOTO });
  });
  await page.route(/^https:\/\/www\.youtube-nocookie\.com\//, (route) => {
    asked.push(route.request().url());
    return route.fulfill({ status: 200, contentType: "text/html", body: stubPlayer(video) });
  });
}
