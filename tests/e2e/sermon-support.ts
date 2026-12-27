/** The sermon's API and its editor (#1150), shared by the sermon specs. */
import { expect, type Page } from "@playwright/test";

/** Hebrews 11:1 in the test translation. */
export const HEB_11_1 = "Viera je zárukou toho, v čo dúfame, a zdôvodnením toho, čo nevidíme,";
/** Its place in a sermon's text. */
export const HEB_11_1_LINE = "Hebrejom 11:1 (SEB)";

export type SermonPlace = {
  label: string;
  verseStart: number;
  verseEnd: number;
  /** The words are the Bible's, not the preacher's. */
  bibleText: boolean;
};
export type SermonSlide = {
  id: string;
  place: number | null;
  mainText: string;
  mainReference: string;
  secondaryText: string;
  secondaryReference: string;
};
export type Sermon = {
  id: string;
  revision: number;
  text: string;
  places: SermonPlace[];
  slides: SermonSlide[];
  secondaryTranslation: string | null;
};

export const role = (page: Page, name: string) => page.locator(`[data-role="${name}"]`);

/** The sermons of one test server, as another device would change them. */
export function sermonsOf(app: { baseURL: string }) {
  const json = async <T>(path: string, method = "GET", body?: unknown): Promise<T> => {
    const response = await fetch(`${app.baseURL}${path}`, {
      method,
      headers: body === undefined ? undefined : { "content-type": "application/json" },
      body: body === undefined ? undefined : JSON.stringify(body),
    });
    expect(response.ok, `${method} ${path}: ${response.status}`).toBe(true);
    return (await response.json()) as T;
  };
  const read = (id: string) => json<Sermon>(`/bible/sermons/${id}`);
  /** Hebrews 11, from verse to verse, at the end of the sermon. */
  const addVerses = async (id: string, verseStart: number, verseEnd = verseStart) =>
    json<Sermon>(`/bible/sermons/${id}/passages`, "POST", {
      expectedRevision: (await read(id)).revision,
      translation: "slk-seb",
      bookCode: "HEB",
      chapter: 11,
      verseStart,
      verseEnd,
    });
  return {
    json,
    read,
    addVerses,
    create: async (title: string, verses: (number | [number, number])[] = [], serviceDate = "2030-06-02") => {
      const { id } = await json<Sermon>("/bible/sermons", "POST", {
        title,
        serviceDate,
        defaultTranslation: "slk-seb",
      });
      for (const verse of verses) {
        const [from, to] = Array.isArray(verse) ? verse : [verse, verse];
        await addVerses(id, from, to);
      }
      return id;
    },
    write: async (id: string, text: string) =>
      json<Sermon>(`/bible/sermons/${id}/text`, "PUT", {
        expectedRevision: (await read(id)).revision,
        text,
      }),
    remove: async (id: string) => {
      const response = await fetch(`${app.baseURL}/bible/sermons/${id}`, { method: "DELETE" });
      expect(response.status).toBe(204);
    },
    /** The verses the places begin with, in their order. */
    order: async (id: string) => (await read(id)).places.map((place) => place.verseStart),
  };
}

/** The whole sermon as one field. */
export const text = (page: Page) => role(page, "sermon-text-edit");

export const saved = (page: Page) =>
  expect(role(page, "sermon-save")).toHaveAttribute("data-save-state", "saved");

/** "Upraviť": the open sermon becomes one text. */
export async function startEditing(page: Page): Promise<void> {
  const button = role(page, "sermon-edit");
  await button.click();
  await expect(button).toHaveAttribute("aria-pressed", "true");
  await expect(text(page)).toBeEditable();
}

export async function stopEditing(page: Page): Promise<void> {
  const button = role(page, "sermon-edit");
  await button.click();
  await expect(button).toHaveAttribute("aria-pressed", "false");
  await expect(text(page)).toHaveCount(0);
}

/** Type and do something in the same moment, before the save's pause ends. */
export const typeAtOnce = (page: Page, written: string, thenClick?: string) =>
  page.evaluate(
    ({ written, thenClick }) => {
      const field = document.querySelector('[data-role="sermon-text-edit"]') as HTMLTextAreaElement;
      field.value = written;
      field.dispatchEvent(new Event("input", { bubbles: true }));
      if (thenClick) (document.querySelector(thenClick) as HTMLElement).click();
    },
    { written, thenClick },
  );

/** Chrome's own line of a request the test refused, cut off or let conflict. */
export function dropDeliberate(opened: { errors: string[] }, ...parts: string[]): void {
  const kept = opened.errors.filter((line) => !parts.some((part) => line.includes(part)));
  opened.errors.splice(0, opened.errors.length, ...kept);
}
export const CUT_OFF = ["Failed to fetch", "ERR_FAILED"];
