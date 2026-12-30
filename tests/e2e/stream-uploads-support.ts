/**
 * #1202: what the specs of the uploads have in common: drawn files, an element of
 * Playback, and the lists of the editor.
 */
import { readFileSync } from "fs";
import path from "path";
import { expect, type Locator, type Page } from "@playwright/test";
import { REPO_ROOT } from "./support";
import { openElement, openScene, role } from "./stream-editor-support";

const FIXTURES = path.join(REPO_ROOT, "tests", "e2e", "fixtures", "playback");
export const PIECE = 4 * 1024 * 1024;

export type Sent = { name: string; mimeType: string; buffer: Buffer };
export const file = (name: string, from: string, mimeType: string): Sent => ({
  name,
  mimeType,
  buffer: readFileSync(path.join(FIXTURES, from)),
});
export const RED = file("IMG_10.png", "red.png", "image/png");
export const BLUE = file("IMG_9.png", "blue.png", "image/png");
export const CLIP = file("Film zo zboru.mp4", "clip.mp4", "video/mp4");
/** A picture that is sent in three pieces: a browser stops at the end of the
 *  image and does not mind what follows. */
export const LARGE: Sent = {
  name: "Veľká.png",
  mimeType: "image/png",
  buffer: Buffer.concat([readFileSync(path.join(FIXTURES, "red.png")), Buffer.alloc(2 * PIECE + 1000, 7)]),
};

export type Files = { source: string; source_url: string; uploaded: string[] };
export type Playback = Files & { kind: string; music: Files & { volume: number } };

export type Made = { scene: number; element: number };

/** The element on the server of one spec. */
export function elementsOf(app: { baseURL: string }) {
  async function makeElement(page: Page, name: string): Promise<Made> {
    const make = async (address: string, data: unknown) => {
      const made = await page.request.post(`${app.baseURL}/stream/api/${address}`, { data });
      expect(made.ok(), `${address}: ${made.status()}`).toBeTruthy();
      return (await made.json()).id as number;
    };
    const scene = await make("outputs/stream/scenes", { name, kind: "base" });
    const element = await make(`scenes/${scene}/elements`, {
      kind: "playback",
      source: "uploaded",
      source_url: "",
      fit: "contain",
      frame: { xPct: 10, yPct: 10, wPct: 40, hPct: 40 },
      opacity: 1,
      image_seconds: 1,
      muted: true,
      music: { source: "uploaded", source_url: "", volume: 0.1 },
    });
    return { scene, element };
  }

  async function stored(page: Page, element: number): Promise<Playback> {
    const read = await page.request.get(`${app.baseURL}/stream/api/outputs/stream/def`);
    const def = (await read.json()) as { scenes: { elements: { id: number; props: Playback }[] }[] };
    const elements = def.scenes.flatMap((scene) => scene.elements);
    return elements.find((one) => one.id === element)!.props;
  }

  async function open(page: Page, made: Made) {
    await page.goto(`${app.baseURL}/ui/stream`);
    await page.waitForSelector('body[data-wasm-ready="true"]', { state: "attached" });
    await openScene(page, made.scene);
    await openElement(page, made.element);
  }

  return { makeElement, stored, open };
}

export const tiles = (page: Page): Locator => role(page, "stream-playback-file");
export const songs = (page: Page): Locator => role(page, "stream-music-file");
export const names = (files: Locator) =>
  files.evaluateAll((all) => all.map((one) => (one.getAttribute("aria-label") ?? "").replace(/^\d+\. /, "")));
export const expectNames = (files: Locator, wanted: string[]) =>
  expect.poll(() => names(files), { timeout: 20_000 }).toEqual(wanted);

export const send = (page: Page, files: Sent[], part: "playback" | "music" = "playback") =>
  role(page, `stream-${part}-upload`).setInputFiles(files);

export async function save(page: Page) {
  await role(page, "stream-prop-save").click();
  await expect(role(page, "stream-unsaved")).toHaveText("Uložené");
}
