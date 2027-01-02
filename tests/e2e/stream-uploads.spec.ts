/**
 * #1202: photographs, videos and songs are sent straight into Presenter from the
 * stream editor and arranged there. Real files go through the page's own field to
 * a real server, in pieces, and the list is what the element stores.
 *
 * What the page of the stream does with them is in `stream-uploads-output.spec.ts`,
 * what goes wrong and who else is there in `stream-uploads-mishaps.spec.ts`.
 */
import { test, expect, type Browser, type Locator, type Page, type Route } from "@playwright/test";
import {
  assertNoHorizontalOverflow,
  attachEditorConsoleCollector,
  PHONE_360,
  PHONE_390,
  useTestServer,
} from "./support";
import { answerQuestion, DISCARD, elementRow, role } from "./stream-editor-support";
import {
  BLUE,
  CLIP,
  elementsOf,
  expectNames,
  file,
  LARGE,
  PIECE,
  RED,
  save,
  send,
  songs,
  tiles,
  type Sent,
} from "./stream-uploads-support";

test.describe.configure({ timeout: 120_000 });

const app = useTestServer();
const { makeElement, stored, open } = elementsOf(app);

test("photographs and a video are sent from the computer, arranged, taken away and put back", async ({ page }) => {
  const errors: string[] = [];
  attachEditorConsoleCollector(page, errors);
  const made = await makeElement(page, "SC_1202 poradie");
  await open(page, made);
  await expect(role(page, "stream-playback-uploaded")).toHaveAttribute("aria-pressed", "true");
  await expect(role(page, "stream-playback-status")).toHaveCount(0);

  // By their names as a person counts, not in the order they were given.
  await send(page, [RED, CLIP, BLUE]);
  await expectNames(tiles(page), [CLIP.name, BLUE.name, RED.name]);
  await expect(role(page, "stream-playback-sending")).toHaveCount(0);
  await expect(role(page, "stream-playback-status")).toContainText("2 fotky a 1 video");
  // Each has its small picture, also the video.
  const drawn = () =>
    tiles(page).evaluateAll((all) => all.map((one) => (one.querySelector("img")?.naturalWidth ?? 0) > 0));
  await expect.poll(drawn).toEqual([true, true, true]);

  // Nothing is on the stream before „Uložiť“.
  expect((await stored(page, made.element)).uploaded).toEqual([]);
  await save(page);
  const ids = (await stored(page, made.element)).uploaded;
  expect(ids).toHaveLength(3);
  const [clip, blue, red] = ids;

  // A mouse drags it, and the list is in the new order before it is let go.
  const from = (await tiles(page).nth(0).boundingBox())!;
  const to = (await tiles(page).nth(2).boundingBox())!;
  await page.mouse.move(from.x + from.width / 2, from.y + from.height / 2);
  await page.mouse.down();
  await page.mouse.move(to.x + to.width / 2, to.y + to.height / 2, { steps: 8 });
  await expectNames(tiles(page), [BLUE.name, RED.name, CLIP.name]);
  await expect(role(page, "stream-unsaved")).toHaveText("Uložené");
  await page.mouse.up();
  await expectNames(tiles(page), [BLUE.name, RED.name, CLIP.name]);
  await expect(role(page, "stream-unsaved")).toHaveText(/^Neuložené/);
  // It is the chosen one now; its keys move it by one.
  await expect(role(page, "stream-playback-chosen")).toContainText(CLIP.name);
  await expect(role(page, "stream-playback-later")).toBeDisabled();
  await role(page, "stream-playback-earlier").click();
  await expectNames(tiles(page), [BLUE.name, CLIP.name, RED.name]);

  // Escape during the drag leaves everything as it was.
  const first = (await tiles(page).nth(0).boundingBox())!;
  await page.mouse.move(first.x + 20, first.y + 20);
  await page.mouse.down();
  await page.mouse.move(to.x + 20, to.y + 20, { steps: 6 });
  await expectNames(tiles(page), [CLIP.name, RED.name, BLUE.name]);
  await page.keyboard.press("Escape");
  await expectNames(tiles(page), [BLUE.name, CLIP.name, RED.name]);
  await page.mouse.up();
  await expectNames(tiles(page), [BLUE.name, CLIP.name, RED.name]);

  // The arrows of the keyboard, and the focus stays on the one that moves.
  await tiles(page).nth(0).focus();
  if ((await tiles(page).nth(0).getAttribute("aria-pressed")) !== "true") await page.keyboard.press("Enter");
  await expect(tiles(page).nth(0)).toHaveAttribute("aria-pressed", "true");
  await page.keyboard.press("ArrowRight");
  await expectNames(tiles(page), [CLIP.name, BLUE.name, RED.name]);
  await expect(tiles(page).nth(1)).toBeFocused();
  await page.keyboard.press("ArrowRight");
  await expectNames(tiles(page), [CLIP.name, RED.name, BLUE.name]);
  await expect(tiles(page).nth(2)).toBeFocused();
  await save(page);
  expect((await stored(page, made.element)).uploaded).toEqual([clip, red, blue]);

  // One away and back at its place, then all of them.
  await role(page, "stream-playback-take").click();
  await expectNames(tiles(page), [CLIP.name, RED.name]);
  await page.getByRole("button", { name: "Späť", exact: true }).click();
  await expectNames(tiles(page), [CLIP.name, RED.name, BLUE.name]);
  await expect(role(page, "stream-unsaved")).toHaveText("Uložené");
  await role(page, "stream-playback-take-all").click();
  await expect(tiles(page)).toHaveCount(0);
  await expect(role(page, "stream-playback-status")).toHaveCount(0);
  await role(page, "stream-prop-restore").click();
  await expectNames(tiles(page), [CLIP.name, RED.name, BLUE.name]);

  // After a new opening the names and pictures come from the server.
  await open(page, made);
  await expectNames(tiles(page), [CLIP.name, RED.name, BLUE.name]);
  await expect.poll(drawn).toEqual([true, true, true]);
  expect(errors).toEqual([]);
});

test("a song that is in the list twice plays twice, and the folder's link is kept beside it", async ({ page }) => {
  const errors: string[] = [];
  attachEditorConsoleCollector(page, errors);
  const made = await makeElement(page, "SC_1202 skladby");
  await open(page, made);
  await expect(role(page, "stream-music-volume")).toHaveCount(0);
  const low = file("Nízka.mp3", "low.mp3", "audio/mpeg");
  const high = file("Vysoká.mp3", "high.mp3", "audio/mpeg");
  await send(page, [high, low], "music");
  await expectNames(songs(page), ["Nízka.mp3", "Vysoká.mp3"]);
  await send(page, [low], "music");
  await expectNames(songs(page), ["Nízka.mp3", "Vysoká.mp3", "Nízka.mp3"]);
  await expect(role(page, "stream-music-status")).toHaveText("3 skladby");
  await expect(role(page, "stream-music-volume")).toHaveValue("10");
  // One of the two that are the same: the other stays where it is.
  await songs(page).nth(2).click();
  await role(page, "stream-music-earlier").click();
  await expectNames(songs(page), ["Nízka.mp3", "Nízka.mp3", "Vysoká.mp3"]);
  await expect(songs(page).nth(1)).toHaveAttribute("aria-pressed", "true");
  await expect(songs(page).nth(0)).toHaveAttribute("aria-pressed", "false");

  // The other source, and back: nothing of either is lost.
  await role(page, "stream-music-drive").click();
  await expect(songs(page)).toHaveCount(0);
  const link = "https://drive.google.com/drive/folders/1E2ENobodyAsksForThisFolderAAAA";
  await role(page, "stream-music-link").fill(link);
  await role(page, "stream-music-uploaded").click();
  await expectNames(songs(page), ["Nízka.mp3", "Nízka.mp3", "Vysoká.mp3"]);
  await save(page);
  const { music } = await stored(page, made.element);
  expect(music).toMatchObject({ source: "uploaded", source_url: link });
  expect(new Set(music.uploaded).size).toBe(2);
  expect(music.uploaded).toHaveLength(3);
  expect(errors).toEqual([]);
});

test("a lost connection does not begin a large file anew", async ({ page }) => {
  const errors: string[] = [];
  attachEditorConsoleCollector(page, errors);
  const made = await makeElement(page, "SC_1202 spojenie");
  await open(page, made);
  const asked: number[] = [];
  let release: () => void = () => {};
  const seen = new Promise<void>((resolve) => (release = resolve));
  await page.route("**/stream/api/playback/uploads/*/*", async (route: Route) => {
    const from = Number(new URL(route.request().url()).pathname.split("/").pop());
    const times = asked.filter((one) => one === from).length;
    asked.push(from);
    // The second piece does not arrive at all; the answer to the third is lost.
    if (from === PIECE && times === 0) return route.abort("connectionreset");
    if (from === 2 * PIECE && times === 0) {
      await route.fetch();
      return route.abort("connectionreset");
    }
    if (from === PIECE) await seen;
    return route.continue();
  });
  await send(page, [LARGE]);
  await expect(role(page, "stream-playback-sending")).toHaveText("Spojenie vypadlo, skúšam ďalej (49 %)");
  release();
  await expectNames(tiles(page), [LARGE.name]);
  await expect(role(page, "stream-playback-refused")).toHaveCount(0);
  expect(asked).toEqual([0, PIECE, PIECE, 2 * PIECE, 2 * PIECE]);

  // All of it is there, byte for byte.
  await save(page);
  const [id] = (await stored(page, made.element)).uploaded;
  const back = await page.request.get(`${app.baseURL}/stream/playback/uploaded/${id}`);
  expect((await back.body()).equals(LARGE.buffer)).toBe(true);
  // The browser itself writes down the two lost requests.
  expect(errors.filter((error) => !error.includes("ERR_CONNECTION_RESET"))).toEqual([]);
});

test("what cannot be played is said by its name, and the others go on", async ({ page }) => {
  const errors: string[] = [];
  attachEditorConsoleCollector(page, errors);
  const made = await makeElement(page, "SC_1202 odmietnuté");
  await open(page, made);
  const text: Sent = { name: "Program.pdf", mimeType: "application/pdf", buffer: Buffer.from("%PDF-1.7 nothing") };
  const empty: Sent = { name: "Prázdny.png", mimeType: "image/png", buffer: Buffer.alloc(0) };
  const song = file("Pieseň.mp3", "low.mp3", "audio/mpeg");
  await send(page, [text, RED, empty, song]);
  await expectNames(tiles(page), [RED.name]);
  const refused = role(page, "stream-playback-refused").locator("li");
  await expect(refused).toHaveCount(3);
  await expect(refused.nth(0)).toHaveText(/^Pieseň\.mp3: Toto je skladba, patrí do časti Hudba$/);
  await expect(refused.nth(1)).toHaveText(/^Prázdny\.png: Súbor je prázdny$/);
  await expect(refused.nth(2)).toHaveText(/^Program\.pdf: Toto nie je fotka ani film/);
  // It is about the last time files were chosen.
  await send(page, [BLUE]);
  await expectNames(tiles(page), [RED.name, BLUE.name]);
  await expect(refused).toHaveCount(0);
  await send(page, [text]);
  await expect(refused).toHaveCount(1);
  await role(page, "stream-playback-refused-close").click();
  await expect(refused).toHaveCount(0);
  // The browser itself writes down each refusal (422).
  expect(errors.filter((error) => !error.includes("422"))).toEqual([]);
});

test("the sending is stopped, and whoever leaves meanwhile is asked", async ({ page }) => {
  const errors: string[] = [];
  attachEditorConsoleCollector(page, errors);
  const made = await makeElement(page, "SC_1202 zastaviť");
  const other = await makeElement(page, "SC_1202 iná");
  await open(page, made);
  const held: Route[] = [];
  const stopped: string[] = [];
  await page.route("**/stream/api/playback/uploads/*/*", (route) => void held.push(route));
  page.on("request", (request) => {
    if (request.method() === "DELETE") stopped.push(new URL(request.url()).pathname);
  });

  await send(page, [RED, BLUE]);
  await expect.poll(() => held.length).toBe(1);
  await expect(role(page, "stream-playback-sending")).toHaveText("Nahrávam 1 z 2 (0 %)");
  await role(page, "stream-playback-stop").click();
  await expect(role(page, "stream-playback-sending")).toHaveCount(0);
  await expect.poll(() => stopped.length).toBe(1);
  expect(new URL(held[0].request().url()).pathname.startsWith(`${stopped[0]}/`)).toBe(true);
  await expect(role(page, "stream-unsaved")).toHaveText("Uložené");

  // Nothing is changed yet, but the files would not come any more.
  await send(page, [RED]);
  await expect.poll(() => held.length).toBe(2);
  await page.locator(`[data-role="stream-scene"][data-scene-id="${other.scene}"] [data-role="stream-scene-edit"]`).click();
  await expect(role(page, "question")).toContainText("Nahrávanie súborov sa zastaví.");
  await answerQuestion(page, DISCARD, false);
  await expect(role(page, "stream-playback-sending")).toBeVisible();
  await page.locator(`[data-role="stream-scene"][data-scene-id="${other.scene}"] [data-role="stream-scene-edit"]`).click();
  await answerQuestion(page, DISCARD, true);
  await expect(elementRow(page, other.element)).toHaveAttribute("data-selected", "true");
  await expect.poll(() => stopped.length).toBe(2);
  await expect(role(page, "stream-playback-sending")).toHaveCount(0);
  await expect(tiles(page)).toHaveCount(0);
  expect(errors.filter((error) => !error.includes("ERR_ABORTED"))).toEqual([]);
});

test("files are dropped onto the part they are for, and beside it they do not open", async ({ page }) => {
  const errors: string[] = [];
  attachEditorConsoleCollector(page, errors);
  const made = await makeElement(page, "SC_1202 pretiahnuť");
  await open(page, made);
  const brought = await page.evaluateHandle(
    (files) => {
      const transfer = new DataTransfer();
      for (const { name, mimeType, base64 } of files) {
        const bytes = Uint8Array.from(atob(base64), (letter) => letter.charCodeAt(0));
        transfer.items.add(new File([bytes], name, { type: mimeType }));
      }
      return transfer;
    },
    [RED, BLUE].map(({ name, mimeType, buffer }) => ({ name, mimeType, base64: buffer.toString("base64") })),
  );
  const zone = role(page, "stream-playback-drop");
  await zone.dispatchEvent("dragover", { dataTransfer: brought });
  await expect(zone).toHaveAttribute("data-over", "true");
  await zone.dispatchEvent("dragleave", { dataTransfer: brought });
  await expect(zone).not.toHaveAttribute("data-over", "true");
  await zone.dispatchEvent("dragover", { dataTransfer: brought });
  await zone.dispatchEvent("drop", { dataTransfer: brought });
  await expect(zone).not.toHaveAttribute("data-over", "true");
  await expectNames(tiles(page), [BLUE.name, RED.name]);

  const opensInstead = (kind: string) =>
    role(page, "stream-editor").evaluate(
      (node, [kind, dataTransfer]) =>
        node.dispatchEvent(
          new DragEvent(kind as string, { bubbles: true, cancelable: true, dataTransfer: dataTransfer as DataTransfer }),
        ),
      [kind, brought] as const,
    );
  expect(await opensInstead("dragover")).toBe(false);
  expect(await opensInstead("drop")).toBe(false);
  await expectNames(tiles(page), [BLUE.name, RED.name]);
  expect(errors).toEqual([]);
});

// ── A phone ──────────────────────────────────────────────────────────────────

async function onPhone(browser: Browser, phone: typeof PHONE_390) {
  const context = await browser.newContext(phone);
  const page = await context.newPage();
  const errors: string[] = [];
  attachEditorConsoleCollector(page, errors);
  const finger = await context.newCDPSession(page);
  const touch = (type: "touchStart" | "touchMove" | "touchEnd", at?: { x: number; y: number }) =>
    finger.send("Input.dispatchTouchEvent", { type, touchPoints: at ? [at] : [] });
  const middle = async (one: Locator) => {
    const box = (await one.boundingBox())!;
    return { x: box.x + box.width / 2, y: box.y + box.height / 2 };
  };
  const drag = async (from: Locator, to: Locator) => {
    const [a, b] = [await middle(from), await middle(to)];
    await touch("touchStart", a);
    for (let step = 1; step <= 8; step += 1) {
      await touch("touchMove", { x: a.x + ((b.x - a.x) * step) / 8, y: a.y + ((b.y - a.y) * step) / 8 });
    }
    // A finger that puts something down stands still first. One that lets go in full
    // flight throws the page, and Chromium takes the next touch only as the end of that.
    for (let rest = 0; rest < 6; rest += 1) {
      await page.waitForTimeout(30);
      await touch("touchMove", { x: b.x + (rest % 2), y: b.y });
    }
    await touch("touchEnd");
  };
  return { context, page, errors, drag };
}

test("on a phone a finger sends, chooses and drags the chosen one", async ({ browser }) => {
  const { context, page, errors, drag } = await onPhone(browser, PHONE_390);
  const made = await makeElement(page, "SC_1202 telefón");
  await open(page, made);
  await send(page, [RED, BLUE, CLIP]);
  await expectNames(tiles(page), [CLIP.name, BLUE.name, RED.name]);
  await tiles(page).nth(0).scrollIntoViewIfNeeded();

  // One that is not chosen lets the page scroll and stays where it is.
  await drag(tiles(page).nth(0), tiles(page).nth(2));
  await expectNames(tiles(page), [CLIP.name, BLUE.name, RED.name]);
  await expect(role(page, "stream-playback-chosen")).toHaveCount(0);

  await tiles(page).nth(0).tap();
  await expect(tiles(page).nth(0)).toHaveAttribute("aria-pressed", "true");
  await drag(tiles(page).nth(0), tiles(page).nth(2));
  await expectNames(tiles(page), [BLUE.name, RED.name, CLIP.name]);
  await role(page, "stream-playback-earlier").tap();
  await expectNames(tiles(page), [BLUE.name, CLIP.name, RED.name]);

  // A finger hits every key.
  for (const key of ["earlier", "later", "take", "take-all"]) {
    const box = (await role(page, `stream-playback-${key}`).boundingBox())!;
    expect(Math.round(box.height), key).toBeGreaterThanOrEqual(44);
  }
  expect((await tiles(page).nth(0).boundingBox())!.height).toBeGreaterThanOrEqual(44);
  await save(page);
  expect((await stored(page, made.element)).uploaded).toHaveLength(3);
  expect(errors).toEqual([]);
  await context.close();
});

test("the line with the name never lies over the chosen file", async ({ browser }) => {
  const { context, page, errors, drag } = await onPhone(browser, PHONE_390);
  const made = await makeElement(page, "SC_1202 nad lištou");
  await open(page, made);
  await send(page, [RED, BLUE]);
  await send(page, [file("Prvá.mp3", "low.mp3", "audio/mpeg"), file("Druhá.mp3", "high.mp3", "audio/mpeg")], "music");
  await expect(tiles(page)).toHaveCount(2);
  await expect(songs(page)).toHaveCount(2);

  /** Its lower edge stands on the lower edge of what is seen, where the line comes. */
  const lowest = (one: Locator) =>
    one.evaluate((node) => {
      const inside = node.closest(".inside")!;
      inside.scrollTop += node.getBoundingClientRect().bottom - inside.getBoundingClientRect().bottom;
    });
  const isSeen = (one: Locator) =>
    one.evaluate((node) => {
      const at = node.getBoundingClientRect();
      const seen = (y: number) => node.contains(document.elementFromPoint(at.x + at.width / 2, y));
      return seen(at.top + 2) && seen(at.bottom - 2);
    });
  for (const [rows, part] of [[tiles(page), "playback"], [songs(page), "music"]] as const) {
    const first = await rows.nth(0).getAttribute("title");
    await lowest(rows.nth(0));
    expect(await isSeen(rows.nth(0)), part).toBe(true);
    await rows.nth(0).tap();
    await expect(role(page, `stream-${part}-chosen`)).toContainText(first!);
    await expect.poll(() => isSeen(rows.nth(0)), { message: part }).toBe(true);
    // So the finger takes the file and not the line.
    await page.waitForTimeout(100);
    await drag(rows.nth(0), rows.nth(1));
    await expect(rows.nth(1)).toHaveAttribute("title", first!);
    // It gets the focus a frame after it was let go, and the page scrolls to it once more.
    await expect(rows.nth(1)).toBeFocused();
    await expect.poll(() => isSeen(rows.nth(1)), { message: part }).toBe(true);
  }

  // The same with a mouse.
  const desk = await context.browser()!.newPage({ viewport: { width: 1280, height: 720 } });
  attachEditorConsoleCollector(desk, errors);
  await open(desk, made);
  await send(desk, [RED, BLUE]);
  await expect(tiles(desk)).toHaveCount(2);
  await lowest(tiles(desk).nth(0));
  await tiles(desk).nth(0).click();
  await expect.poll(() => isSeen(tiles(desk).nth(0)), { message: "mouse" }).toBe(true);
  expect(errors).toEqual([]);
  await desk.close();
  await context.close();
});

test("nothing sticks out on the narrowest phones, also with long names", async ({ browser }) => {
  for (const width of [PHONE_360.viewport.width, 320]) {
    const phone = { ...PHONE_360, viewport: { ...PHONE_360.viewport, width } };
    const { context, page, errors } = await onPhone(browser, phone);
    const made = await makeElement(page, `SC_1202 úzky ${width}`);
    await open(page, made);
    const long = "Spoločná_fotografia_z_vianočného_stretnutia_mládeže_a_ich_rodičov_v_kultúrnom_dome";
    await send(page, [{ ...RED, name: `${long}.png` }, BLUE]);
    await send(page, [file(`${long}.mp3`, "low.mp3", "audio/mpeg")], "music");
    await expect(tiles(page)).toHaveCount(2);
    await expect(songs(page)).toHaveCount(1);
    await tiles(page).nth(1).tap();
    await songs(page).nth(0).tap();
    await expect(role(page, "stream-playback-chosen")).toContainText(long);
    await assertNoHorizontalOverflow(page);
    expect(errors).toEqual([]);
    await context.close();
  }
});
