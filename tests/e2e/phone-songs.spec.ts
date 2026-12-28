/**
 * Piesne on a phone (#1144, #1142). Upright the lists scroll as one column: a
 * tapped library or playlist brings its songs to the top, a tapped song opens
 * over the whole screen, and Back (the page's and the phone's own) returns to
 * the lists. On its side the phone shows the lists and the song together.
 */
import { test, expect, type Browser, type BrowserContextOptions, type Locator, type Page } from "@playwright/test";
import {
  assertMinTapTarget,
  assertNoHorizontalOverflow,
  attachConsoleErrorCollector,
  PHONE_360,
  PHONE_390,
  PHONE_LANDSCAPE,
  touchDrag,
  useTestServer,
} from "./support";

test.describe.configure({ timeout: 180_000 });

const app = useTestServer();
const PLAYLIST = "_E2E Nedeľa";
const LIBRARY = "_E2E Veľká knižnica";
const SONGS = 40;

/** One of the 40 songs, by its number. */
const songName = (n: number) => `_E2E Pieseň ${String(n).padStart(2, "0")}`;

interface Song {
  id: string;
  slides: { id: string }[];
}
const songs: Song[] = [];

async function send(method: string, path: string, body?: unknown) {
  const response = await fetch(new URL(path, app.baseURL), {
    method,
    headers: { "Content-Type": "application/json" },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  const text = await response.text();
  expect(response.ok, `${method} ${path} → ${response.status} ${text.slice(0, 200)}`).toBeTruthy();
  return text ? JSON.parse(text) : null;
}

test.beforeAll(async () => {
  const library = await send("POST", "/libraries", { name: LIBRARY });
  await send("POST", `/libraries/${library.id}/favorite`, { favorite: true });
  // As many favourites as SNV has, so the lists alone fill the screen.
  for (let i = 1; i <= 8; i += 1) {
    const other = await send("POST", "/libraries", { name: `_E2E Knižnica ${i}` });
    await send("POST", `/libraries/${other.id}/favorite`, { favorite: true });
  }
  for (let n = 1; n <= SONGS; n += 1) {
    const slides = Array.from({ length: 12 }, (_, i) => ({ main: `Pieseň ${n}, sloha ${i + 1}\nDruhý riadok` }));
    const created = await send("POST", `/libraries/${library.id}/presentations`, { name: songName(n), slides });
    songs.push(created.presentation);
  }
  const playlist = await send("POST", "/playlists", { name: PLAYLIST, showInDashboard: true });
  await send("PUT", `/playlists/${playlist.id}/entries`, {
    entries: songs.slice(0, 5).map((song) => ({ type: "presentation", presentationId: song.id })),
  });
});

/** Piesne as it opens on a phone, nothing picked yet. */
async function openSongs(browser: Browser, profile: BrowserContextOptions) {
  const context = await browser.newContext({ ...profile, baseURL: app.baseURL });
  const page = await context.newPage();
  const errors: string[] = [];
  attachConsoleErrorCollector(page, errors);
  await page.goto("/ui/operator");
  await page.waitForSelector('body[data-wasm-ready="true"]', { timeout: 30_000 });
  await expect(page.locator("body")).toHaveAttribute("data-shell", "phone");
  await expect(row(page, "playlist-list", PLAYLIST)).toBeVisible();
  // Safari does not keep the place of what one reads when something above it
  // grows; Chrome does, and would hide a page that jumps on an iPhone.
  await page.addStyleTag({ content: "* { overflow-anchor: none !important; }" });
  return { context, page, errors };
}

async function searchFor(page: Page, kind: "library" | "presentation", name: string) {
  await page.locator('[data-role="global-search-query"]').fill(name);
  await page.locator(`[data-role="search-result-item"][data-kind="${kind}"]`).filter({ hasText: name }).first().tap();
}

const row = (page: Page, list: string, name: string) =>
  page.locator(`[data-view-panel="worship"] [data-role="${list}"] li`).filter({ hasText: name });
const song = (page: Page, n: number) =>
  page.locator('[data-role="presentation-item"]').filter({ hasText: songName(n) });
const slide = (page: Page, n: number, index: number) =>
  page.locator(`[data-role="slides"] [data-slide-id="${songs[n - 1]!.slides[index]!.id}"]`);
const lists = (page: Page) => page.locator('[data-view-panel="worship"] [data-role="catalog"]');
const back = (page: Page) => page.locator('[data-role="song-close"]');

/** The song lies over the whole page: its name in the bar, its slides, no lists. */
async function expectSongOver(page: Page, n: number) {
  await expect(page.locator('[data-role="phone-title"]')).toHaveText(songName(n));
  await expect(slide(page, n, 0)).toBeInViewport({ ratio: 1 });
  await expect(lists(page)).toBeHidden();
}

/** The lists are back, and nothing of the song is over them. */
async function expectLists(page: Page) {
  await expect(lists(page)).toBeVisible();
  await expect(page.locator('[data-role="song"]')).toBeHidden();
  await expect(back(page)).toBeHidden();
}

/** Tapped by a finger where it is: nothing scrolls it into view first. */
async function tapWhereItIs(page: Page, target: Locator) {
  await expect(target).toBeInViewport({ ratio: 1 });
  const box = (await target.boundingBox())!;
  await page.touchscreen.tap(box.x + box.width / 3, box.y + box.height / 2);
}

/** The finger drags by `distance` again and again until `target` is on the screen. */
async function dragUntilSeen(page: Page, target: Locator, distance: number) {
  await expect(async () => {
    const from = distance > 0 ? 300 : 640;
    // It rests before it lifts, or the page glides on past the target.
    await touchDrag(page, { x: 150, y: from }, { x: 150, y: from + distance }, 8, () => page.waitForTimeout(150));
    await expect(target).toBeInViewport({ ratio: 1, timeout: 200 });
  }).toPass({ timeout: 40_000, intervals: [50] });
}

for (const [name, profile] of [
  ["360×740", PHONE_360],
  ["390×844", PHONE_390],
] as const) {
  test(`phone ${name}: a tapped playlist shows its songs, a tapped song opens over the whole screen`, async ({
    browser,
  }) => {
    const { context, page, errors } = await openSongs(browser, profile);
    try {
      for (const list of ["library-list", "playlist-list"]) {
        await assertMinTapTarget(page.locator(`[data-role="${list}"] .ws-row`), 44);
      }
      await row(page, "playlist-list", PLAYLIST).tap();
      await expect(song(page, 1)).toBeInViewport({ ratio: 1 });
      await expect(song(page, 3)).toBeInViewport({ ratio: 1 });
      await assertMinTapTarget(page.locator('[data-role="presentation-item"]'), 44);

      await tapWhereItIs(page, song(page, 3));
      await expectSongOver(page, 3);
      await expect(slide(page, 3, 1)).toBeInViewport({ ratio: 1 });
      await assertMinTapTarget(back(page), 44);
      await assertNoHorizontalOverflow(page);

      await back(page).tap();
      await expectLists(page);
      // The finger is where it was: the same song is still under it.
      await expect(song(page, 3)).toBeInViewport({ ratio: 1 });
      expect(errors).toEqual([]);
    } finally {
      await context.close();
    }
  });
}

test("phone: the phone's own Back closes the song, a page loaded again keeps it open", async ({ browser }) => {
  const { context, page, errors } = await openSongs(browser, PHONE_390);
  try {
    await row(page, "playlist-list", PLAYLIST).tap();
    await tapWhereItIs(page, song(page, 2));
    await expectSongOver(page, 2);

    await page.reload();
    await page.waitForSelector('body[data-wasm-ready="true"]', { timeout: 30_000 });
    await expectSongOver(page, 2);

    await page.goBack();
    await expectLists(page);
    await expect(page.locator("body")).toHaveAttribute("data-view", "worship");
    await page.goForward();
    await expectSongOver(page, 2);
    await page.locator('[data-role="phone-tab"][data-view="worship"]').tap();
    await expectLists(page);
    expect(errors).toEqual([]);
  } finally {
    await context.close();
  }
});

test("phone: the piece of the map jumps to its slide, and the slide on the wall is the red one", async ({ browser }) => {
  const { context, page, errors } = await openSongs(browser, PHONE_390);
  try {
    await row(page, "playlist-list", PLAYLIST).tap();
    await tapWhereItIs(page, song(page, 4));
    await expectSongOver(page, 4);
    const pieces = page.locator('[data-role="song-map"] [data-role="song-map-slide"]');
    await expect(pieces).toHaveCount(12);
    await expect(slide(page, 4, 11)).not.toBeInViewport();

    const sent: string[] = [];
    page.on("request", (request) => {
      if (request.method() !== "GET") sent.push(`${request.method()} ${new URL(request.url()).pathname}`);
    });
    await pieces.nth(11).tap();
    await expect(slide(page, 4, 11)).toBeInViewport({ ratio: 0.9 });
    expect(sent.filter((what) => what.includes("/stage/"))).toEqual([]);

    await slide(page, 4, 11).tap();
    await expect(slide(page, 4, 11)).toHaveClass(/is-active/);
    await expect(pieces.nth(11)).toHaveClass(/is-live/);
    await expect(pieces.nth(0)).not.toHaveClass(/is-live/);
    expect(errors).toEqual([]);
  } finally {
    await context.close();
    await send("POST", "/stage/clear");
  }
});

test("phone on its side: the lists and the song beside each other", async ({ browser }) => {
  const { context, page, errors } = await openSongs(browser, PHONE_LANDSCAPE);
  try {
    await row(page, "playlist-list", PLAYLIST).tap();
    await song(page, 3).tap();
    await expect(slide(page, 3, 0)).toBeInViewport({ ratio: 1 });
    await expect(lists(page)).toBeVisible();
    await expect(back(page)).toBeHidden();
    await assertNoHorizontalOverflow(page);
    expect(errors).toEqual([]);
  } finally {
    await context.close();
  }
});

test("phone: the last of forty songs is reached by a finger, and Back returns to its place in the list", async ({
  browser,
}) => {
  const { context, page, errors } = await openSongs(browser, PHONE_390);
  try {
    await row(page, "library-list", LIBRARY).tap();
    await expect(song(page, 1)).toBeInViewport({ ratio: 1 });

    await dragUntilSeen(page, song(page, SONGS), -350);
    await tapWhereItIs(page, song(page, SONGS));
    await expectSongOver(page, SONGS);
    await back(page).tap();
    await expect(song(page, SONGS)).toBeInViewport({ ratio: 1 });

    await dragUntilSeen(page, row(page, "playlist-list", PLAYLIST), 350);
    expect(errors).toEqual([]);
  } finally {
    await context.close();
  }
});

test("phone: the song that is open is tapped again and its slides are back", async ({ browser }) => {
  const { context, page, errors } = await openSongs(browser, PHONE_390);
  try {
    await row(page, "playlist-list", PLAYLIST).tap();
    await tapWhereItIs(page, song(page, 2));
    await expectSongOver(page, 2);
    await back(page).tap();
    await tapWhereItIs(page, song(page, 2));
    await expectSongOver(page, 2);
    expect(errors).toEqual([]);
  } finally {
    await context.close();
  }
});

for (const [way, open] of [
  [
    "a library picked from all of them",
    async (page: Page) => {
      await page.locator('[data-role="library-more"]').tap();
      await page.locator('[data-role="library-row"]').filter({ hasText: LIBRARY }).locator('[data-role="library-row-open"]').tap();
    },
  ],
  [
    "a playlist picked from all of them",
    async (page: Page) => {
      await page.locator('[data-role="playlist-more"]').tap();
      await page.locator('[data-role="playlist-row"]').filter({ hasText: PLAYLIST }).locator('[data-role="playlist-row-open"]').tap();
    },
  ],
  ["a library found by the search", (page: Page) => searchFor(page, "library", LIBRARY)],
] as const) {
  test(`phone: ${way} shows its songs`, async ({ browser }) => {
    const { context, page, errors } = await openSongs(browser, PHONE_390);
    try {
      await open(page);
      await expect(song(page, 1)).toBeInViewport({ ratio: 1 });
      await expect(song(page, 5)).toBeInViewport({ ratio: 1 });
      expect(errors).toEqual([]);
    } finally {
      await context.close();
    }
  });
}

test("phone: a song found by the search shows its slides, and the list that comes after them pushes nothing away", async ({
  browser,
}) => {
  const { context, page, errors } = await openSongs(browser, PHONE_390);
  try {
    await page.route("**/libraries/summary", async (route) => {
      await page.waitForTimeout(1500);
      await route.continue();
    });
    await searchFor(page, "presentation", songName(7));
    await expectSongOver(page, 7);
    await expect(song(page, SONGS)).toBeAttached();
    await expectSongOver(page, 7);
    // The page may be asking twice (at the start and when the live connection
    // comes): Playwright then lets the second one through itself.
    await page.unrouteAll({ behavior: "ignoreErrors" });
    expect(errors).toEqual([]);
  } finally {
    await context.close();
  }
});

test("phone: with Sledovať on a song of the stage leaves the lists alone, a tap on the strip shows it", async ({
  browser,
}) => {
  await send("POST", "/integrations/ableset/follow", { enabled: true });
  const { context, page, errors } = await openSongs(browser, PHONE_390);
  const strip = page.locator('[data-role="stage-strip"]');
  const onStage = (n: number, index: number) =>
    send("POST", "/stage/state", { presentationId: songs[n - 1]!.id, currentSlideId: songs[n - 1]!.slides[index]!.id });
  try {
    // The operator looks for a playlist and the band starts: a finger on its
    // way to the list must not hit a slide.
    await expect(page.locator('[data-role="ableset-follow"]').first()).toHaveAttribute("data-state", "on");
    const playlist = row(page, "playlist-list", PLAYLIST);
    const place = await playlist.boundingBox();
    await onStage(3, 0);
    await expect(slide(page, 3, 0)).toHaveClass(/is-active/);
    await expect(song(page, SONGS)).toBeAttached();
    await expect(slide(page, 3, 0)).not.toBeInViewport();
    expect(await playlist.boundingBox()).toEqual(place);

    // The strip says what is on the wall, and a tap opens that song.
    await expect(strip).toContainText("Pieseň 3, sloha 1");
    await strip.tap();
    await expectSongOver(page, 3);

    // At the slides the next song takes the place of the last one.
    await onStage(4, 11);
    await expect(slide(page, 4, 11)).toHaveClass(/is-active/);
    // The end of the list, where the browser rounds a part of a pixel away.
    await expect(slide(page, 4, 11)).toBeInViewport({ ratio: 0.99 });
    expect(errors).toEqual([]);
  } finally {
    await context.close();
    await send("POST", "/integrations/ableset/follow", { enabled: false });
  }
});
