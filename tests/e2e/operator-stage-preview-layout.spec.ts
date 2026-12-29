/**
 * What is on now, on a computer (#875, #1142): the LAST block of the left
 * column. On Piesne the live mirror under the lists, on Biblia the verse on the
 * wall under the tabs. It is as wide as the column and ends at its bottom edge;
 * the lists end above it. The count of displays lies on the picture; Ableton,
 * Sledovať and Zmazať stand under it (beside it in a low window). Every other
 * section keeps the count and Zmazať in the bar. Exactly one copy is mounted at
 * any time.
 *
 * Also asserts zero browser console errors/warnings per
 * ci/browser-console-zero-errors.md.
 */

import { test, expect, type Page } from "@playwright/test";
import {
  attachConsoleErrorCollector,
  openView,
  selectPassage,
  useTestServer,
} from "./support";

test.describe.configure({ timeout: 180_000 });

const app = useTestServer();

const VIEWPORTS = [
  { width: 1280, height: 720 },
  { width: 1920, height: 1080 },
];

type Box = { top: number; bottom: number; left: number; right: number; width: number; height: number };

/** The boxes of the column, the preview in it and the given parts. */
async function boxes(page: Page, panel: string, parts: string[]) {
  return page.evaluate(
    ({ panel, parts }) => {
      const box = (el: Element | null): Box | null => {
        if (!el) return null;
        const r = el.getBoundingClientRect();
        return { top: r.top, bottom: r.bottom, left: r.left, right: r.right, width: r.width, height: r.height };
      };
      const column = document.querySelector(`[data-view-panel="${panel}"] [data-role="catalog"]`);
      return {
        column: box(column),
        preview: box(column?.querySelector('[data-role="stage-status"]') ?? null),
        parts: Object.fromEntries(
          // A part is a data-role, or a class selector (the Biblia tabs area has no role).
          parts.map((part) => {
            const selector = part.startsWith(".") ? part : `[data-role="${part}"]`;
            return [part, box(column?.querySelector(selector) ?? null)];
          }),
        ) as Record<string, Box | null>,
      };
    },
    { panel, parts },
  );
}

/** The element under the centre of each control is the control (or inside it). */
async function hitTargets(page: Page, roles: string[]): Promise<Record<string, boolean>> {
  return page.evaluate((roles) => {
    const result: Record<string, boolean> = {};
    for (const role of roles) {
      const el = document.querySelector(`[data-role="${role}"]`);
      if (!el) {
        result[role] = false;
        continue;
      }
      const r = el.getBoundingClientRect();
      const hit = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2);
      result[role] = !!hit && el.contains(hit);
    }
    return result;
  }, roles);
}

function expectInside(inner: Box, outer: Box, what: string) {
  expect(inner.left, what).toBeGreaterThanOrEqual(outer.left - 1);
  expect(inner.right, what).toBeLessThanOrEqual(outer.right + 1);
  expect(inner.top, what).toBeGreaterThanOrEqual(outer.top - 1);
  expect(inner.bottom, what).toBeLessThanOrEqual(outer.bottom + 1);
}

/** Full width of the column, flush with its bottom edge. */
function expectPinned(column: Box, preview: Box, where: string) {
  expect(Math.abs(preview.width - column.width), `${where}: width`).toBeLessThanOrEqual(2);
  expect(Math.abs(preview.left - column.left), `${where}: left`).toBeLessThanOrEqual(2);
  expect(Math.abs(preview.bottom - column.bottom), `${where}: bottom`).toBeLessThanOrEqual(2);
}

async function open(page: Page, path: string) {
  await page.goto(`${app.baseURL}${path}`);
  await page.waitForSelector('body[data-wasm-ready="true"]', { state: "attached" });
  await expect(page.locator("body")).toHaveAttribute("data-shell", "desktop");
}

for (const viewport of VIEWPORTS) {
  const size = `${viewport.width}×${viewport.height}`;

  test(`Piesne: the live mirror is the bottom of the lists column at ${size}`, async ({ page }) => {
    const errors: string[] = [];
    attachConsoleErrorCollector(page, errors);
    await page.setViewportSize(viewport);
    await open(page, "/ui/operator");

    // One copy, in the column, with the mirror.
    await expect(page.locator('[data-role="stage-status"]')).toHaveCount(1);
    const column = page.locator('[data-view-panel="worship"] [data-role="catalog"]');
    await expect(column.locator('[data-role="stage-status"]')).toBeVisible();
    await expect(column.locator('[data-role="stage-preview-frame"]')).toBeVisible();
    await expect(page.locator('[data-role="bar"] [data-role="stage-status"]')).toHaveCount(0);

    const roles = ["catalog-top", "catalog-bottom", "stage-preview-frame", "ableset-enable", "ableset-follow", "clear-slide", "stage-monitor"];
    const b = await boxes(page, "worship", roles);
    const preview = b.preview!;
    expectPinned(b.column!, preview, size);
    // The lists end above it.
    expect(b.parts["catalog-top"]!.bottom, "library + playlist lists").toBeLessThanOrEqual(preview.top + 1);
    expect(b.parts["catalog-bottom"]!.bottom, "song list").toBeLessThanOrEqual(preview.top + 1);
    expect(b.parts["catalog-bottom"]!.height, "song list keeps rows").toBeGreaterThanOrEqual(100);
    // The whole mirror is seen, as wide as the wall is to its height; only the
    // count of displays lies on it, the keys stand free of it.
    const frame = b.parts["stage-preview-frame"]!;
    expect(Math.abs(frame.height - (frame.width * 9) / 16), "mirror 16:9").toBeLessThanOrEqual(1);
    for (const role of ["stage-preview-frame", "ableset-enable", "ableset-follow", "clear-slide"]) {
      expectInside(b.parts[role]!, preview, role);
    }
    expectInside(b.parts["stage-monitor"]!, frame, "count on the mirror");
    for (const role of ["ableset-enable", "ableset-follow", "clear-slide"]) {
      const key = b.parts[role]!;
      const free = key.top >= frame.bottom || key.left >= frame.right;
      expect(free, `${role} beside or under the mirror`).toBe(true);
    }
    // The whole display is in the picture, not a corner of it.
    const mirror = (await page.locator('[data-role="stage-mirror"]').boundingBox())!;
    expect(Math.abs(mirror.width - frame.width)).toBeLessThanOrEqual(1);
    expect(Math.abs(mirror.height - frame.height)).toBeLessThanOrEqual(1);

    expect(await hitTargets(page, ["ableset-enable", "ableset-follow", "clear-slide", "stage-monitor"])).toEqual({
      "ableset-enable": true,
      "ableset-follow": true,
      "clear-slide": true,
      "stage-monitor": true,
    });
    // A real click reaches the counter (it resets the stage baseline, no request).
    await page.locator('[data-role="stage-monitor"]').click();

    expect(errors).toEqual([]);
  });

  test(`Biblia: the verse on the wall is the bottom of the left column at ${size}`, async ({ page }) => {
    const errors: string[] = [];
    attachConsoleErrorCollector(page, errors);
    await page.setViewportSize(viewport);
    await open(page, "/ui/operator/bible");

    await expect(page.locator('[data-role="stage-status"]')).toHaveCount(1);
    const column = page.locator('[data-view-panel="bible"] [data-role="catalog"]');
    await expect(column.locator('[data-role="stage-status"]')).toBeVisible();
    await expect(column.locator('[data-role="bible-preview"]')).toBeVisible();
    await expect(page.locator('[data-role="stage-preview-frame"]')).toHaveCount(0);
    await expect(page.locator('[data-role="worship-preview"]')).toBeHidden();

    const b = await boxes(page, "bible", [".operator__catalog-top", "bible-preview", "clear-slide", "stage-monitor"]);
    const preview = b.preview!;
    expectPinned(b.column!, preview, size);
    // The Piesne frame (#875 mockup v3): a 360 px column + its 1 px line at
    // x = 0, no card.
    expect(Math.abs(b.column!.left), "column at x = 0").toBeLessThanOrEqual(0.5);
    expect(Math.abs(b.column!.width - 361), "column width").toBeLessThanOrEqual(0.5);
    expect(Math.abs(preview.width - 360), "preview width").toBeLessThanOrEqual(0.5);
    const frame = await column.evaluate((el) => {
      const cs = getComputedStyle(el);
      return {
        right: cs.borderRightWidth,
        left: cs.borderLeftWidth,
        top: cs.borderTopWidth,
        radius: cs.borderTopLeftRadius,
      };
    });
    expect(frame).toEqual({ right: "1px", left: "0px", top: "0px", radius: "0px" });
    const work = await page
      .locator('[data-view-panel="bible"] [data-role="slides-column"]')
      .evaluate((el) => {
        const r = el.getBoundingClientRect();
        return { left: r.left, border: getComputedStyle(el).borderLeftWidth };
      });
    expect(Math.abs(work.left - 361), "work area flush with the line").toBeLessThanOrEqual(0.5);
    expect(work.border).toBe("0px");
    expect(b.parts[".operator__catalog-top"]!.bottom, "Bible tabs").toBeLessThanOrEqual(preview.top + 1);
    for (const role of ["bible-preview", "clear-slide", "stage-monitor"]) {
      expectInside(b.parts[role]!, preview, role);
    }
    expect(await hitTargets(page, ["clear-slide", "stage-monitor"])).toEqual({
      "clear-slide": true,
      "stage-monitor": true,
    });

    expect(errors).toEqual([]);
  });
}

test("Biblia: in a low window what is on the wall leaves the key Zobraziť whole", async ({ page }) => {
  const errors: string[] = [];
  attachConsoleErrorCollector(page, errors);
  await page.setViewportSize({ width: 1280, height: 720 });
  await open(page, "/ui/operator/bible");
  await selectPassage(page, "jn 3:16");
  for (const viewport of [
    { width: 1024, height: 768 },
    { width: 1280, height: 720 },
    { width: 1366, height: 650 },
  ]) {
    await page.setViewportSize(viewport);
    const key = (await page.locator('[data-role="console-show"]').boundingBox())!;
    const now = (await page.locator('[data-role="stage-status"]').boundingBox())!;
    const size = `${viewport.width}×${viewport.height}`;
    expect(key.y + key.height, size).toBeLessThanOrEqual(now.y);
    expect(await hitTargets(page, ["console-show", "clear-slide"]), size).toEqual({
      "console-show": true,
      "clear-slide": true,
    });
  }
  expect(errors).toEqual([]);
});

test("other sections keep the counter and the broom in the header; one copy across view switches", async ({
  page,
}) => {
  const errors: string[] = [];
  attachConsoleErrorCollector(page, errors);
  await page.setViewportSize({ width: 1280, height: 720 });
  await open(page, "/ui/operator");
  const copies = page.locator('[data-role="stage-status"]');
  const mirror = page.locator('[data-role="stage-preview-frame"]');

  for (const view of ["timers", "ai", "menovky", "settings"]) {
    await openView(page, view);
    await expect(page.locator("body")).toHaveAttribute("data-view", view);
    await expect(copies).toHaveCount(1);
    await expect(page.locator('[data-role="bar"] [data-role="stage-status"]')).toHaveCount(1);
    await expect(mirror).toHaveCount(0);
    await expect(page.locator('[data-role="clear-slide"]')).toBeVisible();
    await expect(page.locator('[data-role="stage-monitor"]')).toBeVisible();
    const header = (await page.locator('[data-role="bar"]').boundingBox())!;
    expect(header.height, view).toBeLessThanOrEqual(56);
    expect(await hitTargets(page, ["clear-slide", "stage-monitor"]), view).toEqual({
      "clear-slide": true,
      "stage-monitor": true,
    });
  }

  await openView(page, "bible");
  await expect(copies).toHaveCount(1);
  await expect(page.locator('[data-view-panel="bible"] [data-role="stage-status"]')).toHaveCount(1);
  await expect(mirror).toHaveCount(0);

  await openView(page, "worship");
  await expect(copies).toHaveCount(1);
  await expect(page.locator('[data-view-panel="worship"] [data-role="stage-status"]')).toHaveCount(1);
  await expect(mirror).toHaveCount(1);

  expect(errors).toEqual([]);
});
