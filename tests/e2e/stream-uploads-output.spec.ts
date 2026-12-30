/**
 * #1202: the page of the stream plays uploaded files in the order of the list.
 *
 * - default chromium project: photographs and a video, one of them twice in the
 *   list; Playwright's own Chromium has no H.264, so the video is the server's
 *   copy. Then uploaded songs: a changed list does not begin the music anew.
 * - `@video-codec` (real Chrome): a film as an iPhone makes it (HEVC in MOV).
 *   Chrome plays only its sound and says no error, so it gets the copy too.
 */
import { randomUUID } from "crypto";
import { readFileSync } from "fs";
import path from "path";
import { test, expect, type APIRequestContext, type Page } from "@playwright/test";
import { attachConsoleErrorCollector, REPO_ROOT, useTestServer } from "./support";

test.describe.configure({ timeout: 120_000 });

const app = useTestServer();

type Part = "pictures" | "songs";
type Listed = { fileId: string; copy?: { state: string; reason?: string } };

async function upload(request: APIRequestContext, name: string, part: Part): Promise<string> {
  const buffer = readFileSync(path.join(REPO_ROOT, "tests", "e2e", "fixtures", "playback", name));
  const address = `${app.baseURL}/stream/api/playback/uploads/${randomUUID()}`;
  const begun = await request.put(address, { data: { name, size: buffer.length, part } });
  expect(begun.ok(), `begin ${name}: ${begun.status()}`).toBeTruthy();
  const sent = await request.post(`${address}/0`, {
    multipart: { file: { name, mimeType: "application/octet-stream", buffer } },
  });
  expect(sent.ok(), `send ${name}: ${sent.status()}`).toBeTruthy();
  const arrived = (await sent.json()) as { bytes: number; fileId?: string };
  expect(arrived.bytes).toBe(buffer.length);
  return arrived.fileId!;
}

/** What was uploaded has its copy for browsers without the licensed codecs. */
async function copiesAreMade(request: APIRequestContext, ids: string[]) {
  const states = async () => {
    const read = await request.get(`${app.baseURL}/stream/api/playback/uploaded?ids=${ids.join(".")}`);
    const { items, songs } = (await read.json()) as { items: Listed[]; songs: Listed[] };
    return [...items, ...songs].map(({ copy }) => copy?.reason ?? copy?.state);
  };
  await expect.poll(states, { timeout: 60_000 }).toEqual(ids.map(() => "ready"));
}

const uploaded = (ids: string[]) => ({ source: "uploaded", source_url: "", uploaded: ids });

type Seeded = { slug: string; element: number; props: Record<string, unknown> };

async function seed(request: APIRequestContext, slug: string, pictures: string[], songs: string[]): Promise<Seeded> {
  const make = async (address: string, data: unknown) => {
    const made = await request.post(`${app.baseURL}/stream/api/${address}`, { data });
    expect(made.ok(), `${address}: ${made.status()}`).toBeTruthy();
    return (await made.json()).id as number;
  };
  await make("outputs", { slug, name: slug });
  const scene = await make(`outputs/${slug}/scenes`, { name: "Dookola", kind: "base" });
  const props = {
    kind: "playback",
    ...uploaded(pictures),
    fit: "contain",
    frame: { xPct: 10, yPct: 10, wPct: 40, hPct: 40 },
    opacity: 1,
    image_seconds: 1,
    muted: true,
    content_transition: { mode: "cut" },
    music: { ...uploaded(songs), volume: 0.1 },
  };
  const element = await make(`scenes/${scene}/elements`, props);
  const on = await request.put(`${app.baseURL}/stream/api/outputs/${slug}/active-scene`, {
    data: { sceneId: scene },
  });
  expect(on.ok()).toBeTruthy();
  return { slug, element, props };
}

/** Write down which files the page puts on the screen, one after another. */
async function watch(page: Page) {
  await page.addInitScript(() => {
    const shown: string[] = [];
    (window as unknown as { __shown: string[] }).__shown = shown;
    const LAYER = '[data-role="stream-playback-layer"]';
    new MutationObserver((records) => {
      for (const node of records.flatMap((record) => Array.from(record.addedNodes))) {
        if (!(node instanceof Element)) continue;
        const layers = node.matches(LAYER) ? [node] : Array.from(node.querySelectorAll(LAYER));
        for (const layer of layers) shown.push((layer as HTMLElement).dataset.fileId ?? "");
      }
    }).observe(document, { childList: true, subtree: true });
  });
  return () => page.evaluate(() => (window as unknown as { __shown: string[] }).__shown);
}

async function open(page: Page, slug: string) {
  await page.goto(`${app.baseURL}/stream/${slug}`);
  await page.waitForSelector('body[data-wasm-ready="true"]', { state: "attached" });
}

test("the files play in the order of the list, one that is there twice twice", async ({ page }) => {
  const errors: string[] = [];
  attachConsoleErrorCollector(page, errors);
  const red = await upload(page.request, "red.png", "pictures");
  const blue = await upload(page.request, "blue.png", "pictures");
  const clip = await upload(page.request, "clip.mp4", "pictures");
  await copiesAreMade(page.request, [clip]);
  const list = [red, clip, red, blue];
  const { slug } = await seed(page.request, "t1202-order", list, []);
  const shown = await watch(page);
  await open(page, slug);
  await expect(page.locator('[data-role="stream-element-playback"]')).toHaveAttribute("data-item-count", "4");
  await expect.poll(async () => (await shown()).length, { timeout: 60_000 }).toBeGreaterThanOrEqual(9);
  expect((await shown()).slice(0, 9)).toEqual([...list, ...list, red]);
  await expect(page.locator('[data-role="stream-music"]')).toHaveCount(0);
  expect(errors).toEqual([]);
});

test("another list of songs does not begin the music anew", async ({ page }) => {
  const errors: string[] = [];
  attachConsoleErrorCollector(page, errors);
  const red = await upload(page.request, "red.png", "pictures");
  const low = await upload(page.request, "low.mp3", "songs");
  const high = await upload(page.request, "high.mp3", "songs");
  const { slug, element, props } = await seed(page.request, "t1202-music", [red], [low, high]);
  const change = async (songs: string[]) => {
    const changed = await page.request.patch(`${app.baseURL}/stream/api/elements/${element}`, {
      data: { ...props, music: { ...uploaded(songs), volume: 0.1 } },
    });
    expect(changed.ok(), `change: ${changed.status()}`).toBeTruthy();
  };
  await open(page, slug);
  const player = page.locator('[data-role="stream-music"]');
  type Mine = HTMLAudioElement & { mine?: boolean };
  const now = () =>
    player.evaluate((node) => {
      const audio = node as Mine;
      return { song: audio.dataset.song, mine: audio.mine === true, at: audio.currentTime };
    });
  await expect(player).toHaveAttribute("data-song", low);
  // A browser may refuse sound until somebody clicks; the click starts it.
  await page.mouse.click(5, 5);
  await expect(player).toHaveAttribute("data-song", high, { timeout: 15_000 });
  await player.evaluate((node) => ((node as Mine).mine = true));

  // `low` begins its second round: long enough for the change to arrive in it.
  await expect(player).toHaveAttribute("data-song", low, { timeout: 15_000 });
  const before = await now();
  const canvas = page.locator('[data-role="stream-canvas"]');
  const revision = async () => Number(await canvas.getAttribute("data-config-revision"));
  const was = await revision();
  await change([high, low, low]);
  await expect.poll(revision, { timeout: 5_000 }).toBeGreaterThan(was);
  await expect.poll(async () => (await now()).at, { timeout: 5_000 }).toBeGreaterThan(before.at + 0.3);
  expect(await now()).toMatchObject({ song: low, mine: true });

  // It is taken away while it plays: the other one follows at once, on the same
  // player, and goes round alone.
  await change([high]);
  await expect(player).toHaveAttribute("data-song", high, { timeout: 5_000 });
  await expect(player).toHaveCount(1);
  await page.waitForTimeout(3_000);
  expect(await now()).toMatchObject({ song: high, mine: true });

  // The list that was lost on the way is asked for again soon, not in a minute.
  let asked = 0;
  await page.route(`**/stream/api/playback/uploaded?ids=${low}*`, (route) => {
    asked += 1;
    return asked === 1
      ? route.fulfill({ status: 200, contentType: "application/json", body: "cut o" })
      : route.continue();
  });
  await change([low]);
  await expect.poll(() => asked).toBeGreaterThan(0);
  await expect(player).toHaveAttribute("data-song", low, { timeout: 15_000 });

  await change([]);
  await expect(player).toHaveCount(0);
  expect(errors).toEqual([]);
});

test("a film as an iPhone makes it plays its picture to the end @video-codec", async ({ page }) => {
  const errors: string[] = [];
  attachConsoleErrorCollector(page, errors);
  const film = await upload(page.request, "iphone.mov", "pictures");
  const blue = await upload(page.request, "blue.png", "pictures");
  await copiesAreMade(page.request, [film]);
  const { slug } = await seed(page.request, "t1202-mov", [film, blue], []);
  const shown = await watch(page);
  await open(page, slug);
  const video = page.locator(`video[data-role="stream-playback-media"][data-file-id="${film}"]`);
  await expect.poll(() => video.evaluate((node: HTMLVideoElement) => node.videoWidth)).toBeGreaterThan(0);
  await expect.poll(async () => (await shown()).length, { timeout: 30_000 }).toBeGreaterThanOrEqual(3);
  expect((await shown()).slice(0, 3)).toEqual([film, blue, film]);
  const played = await page.evaluate(() =>
    performance.getEntriesByType("resource").map((entry) => new URL(entry.name).pathname),
  );
  expect(played).toContain(`/stream/playback/uploaded/${film}/copy`);
  expect(played).not.toContain(`/stream/playback/uploaded/${film}`);
  expect(errors).toEqual([]);
});
