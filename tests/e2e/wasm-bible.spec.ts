/**
 * WASM Operator Bible Tests
 *
 * Tests Bible functionality in the WASM operator: tab navigation, book/verse
 * selection, slide loading, trigger, selection, presentations, preferences.
 */

import { test, expect } from "@playwright/test";
import {
  assertTwoColumnLayout,
  attachConsoleErrorCollector,
  selectPassage,
  useTestServer,
} from "./support";

test.describe.configure({ timeout: 180_000 });

const app = useTestServer();

/** Navigate to operator and switch to Bible view. */
async function navigateToBible(page: import("@playwright/test").Page) {
  await page.goto(`${app.baseURL}/ui/operator`);
  await page.waitForSelector('body[data-wasm-ready="true"]', { timeout: 30_000 });

  // Navigate to bible view
  const bibleButton = page.locator(
    '[data-role="view-toggle"][data-view="bible"]',
  );
  if ((await bibleButton.count()) > 0) {
    await bibleButton.click();
  } else {
    const bibleTab = page.locator('button:has-text("Biblia")').first();
    if ((await bibleTab.count()) > 0) {
      await bibleTab.click();
    }
  }

  // Wait for bible view to be active
  await page.waitForFunction(
    () => document.body.getAttribute("data-view") === "bible",
    { timeout: 5_000 },
  );
}

/** Get the bible view panel as a scoped locator. */
function biblePanel(page: import("@playwright/test").Page) {
  return page.locator('[data-view-panel="bible"]');
}

/** A button of the console's translation bar (`kind` = main | secondary, "" = Žiadny). */
function translationButton(
  page: import("@playwright/test").Page,
  kind: "main" | "secondary",
  code: string,
) {
  return page.locator(
    `[data-role="console-translation"][data-kind="${kind}"][data-translation="${code}"]`,
  );
}

/** What can be written on a verse's card: the role of the field and its name. */
const WRITTEN = [
  ["slide-main-edit", "Hlavný text"],
  ["slide-translation-edit", "Preklad"],
  ["slide-main-ref", "Odkaz hlavného textu"],
  ["slide-translation-ref", "Odkaz prekladu"],
] as const;
const WRITTEN_NAMES = WRITTEN.map(([, name]) => name).sort();

/** The names of every field of a card. */
async function fieldNames(card: import("@playwright/test").Locator) {
  const names = await card
    .locator("textarea, input")
    .evaluateAll((fields) => fields.map((field) => field.getAttribute("aria-label")));
  return names.sort();
}

/** Puts the ready verses into a new prepared presentation. */
async function putIntoNew(page: import("@playwright/test").Page, name: string) {
  await page.locator('[data-role="put-verses"]').click();
  await page.locator('[data-role="put-verses-name"]').fill(name);
  await page.locator('[data-role="presentation-add"]').click();
}

/** The card whose text is on the wall. */
const onWall = (page: import("@playwright/test").Page) =>
  page.locator('[data-role="slide-card"][data-on-wall="true"]');

/** Clear any active Bible broadcast before tests that need clean state. */
async function clearBroadcast() {
  try {
    await fetch(`${app.baseURL}/bible/clear`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: "{}",
    });
  } catch {
    // Ignore errors
  }
}

test.describe("WASM Operator Bible Tests", () => {
  // -----------------------------------------------------------------------
  // Tab navigation
  // -----------------------------------------------------------------------

  test("bible tab is visible and navigable", async ({ page }) => {
    await page.goto(`${app.baseURL}/ui/operator`);
    await page.waitForSelector('body[data-wasm-ready="true"]', {
      timeout: 30_000,
    });

    const bibleButton = page.locator(
      '[data-role="view-toggle"][data-view="bible"]',
    );
    if ((await bibleButton.count()) > 0) {
      await expect(bibleButton).toBeVisible();
    } else {
      const bibleTab = page.locator('button:has-text("Biblia")').first();
      await expect(bibleTab).toBeVisible();
    }
  });

  test("bible sub-tabs are visible (Live, Prepared, Settings)", async ({
    page,
  }) => {
    await navigateToBible(page);

    const tabNav = page.locator('[data-role="bible-tab-nav"]');
    await expect(tabNav).toBeVisible();

    const liveTab = page.locator('[data-role="bible-tab"][data-tab="live"]');
    const preparedTab = page.locator(
      '[data-role="bible-tab"][data-tab="prepared"]',
    );
    const settingsTab = page.locator(
      '[data-role="bible-tab"][data-tab="settings"]',
    );

    await expect(liveTab).toBeVisible();
    await expect(preparedTab).toBeVisible();
    await expect(settingsTab).toBeVisible();
  });

  test("tab switching shows correct panels", async ({ page }) => {
    await navigateToBible(page);

    // Live tab should be active by default
    const livePanel = page.locator('[data-bible-panel="live"]');
    await expect(livePanel).toHaveAttribute("data-visible", "true");

    // Click Prepared tab
    await page.locator('[data-role="bible-tab"][data-tab="prepared"]').click();
    const preparedPanel = page.locator('[data-bible-panel="prepared"]');
    await expect(preparedPanel).toHaveAttribute("data-visible", "true");
    await expect(livePanel).toHaveAttribute("data-visible", "false");

    // Click Settings tab
    await page.locator('[data-role="bible-tab"][data-tab="settings"]').click();
    const settingsPanel = page.locator('[data-bible-panel="settings"]');
    await expect(settingsPanel).toHaveAttribute("data-visible", "true");
    await expect(preparedPanel).toHaveAttribute("data-visible", "false");

    // Click Live tab again
    await page.locator('[data-role="bible-tab"][data-tab="live"]').click();
    await expect(livePanel).toHaveAttribute("data-visible", "true");
    await expect(settingsPanel).toHaveAttribute("data-visible", "false");
  });

  // -----------------------------------------------------------------------
  // Live tab: the console's translation buttons (#850 B2c replaced the selects)
  // -----------------------------------------------------------------------

  test("translation buttons are visible: a main row and a second row with Žiadny", async ({
    page,
  }) => {
    await navigateToBible(page);

    const bar = page.locator('[data-role="console-translations"]');
    await expect(bar).toBeVisible({ timeout: 10_000 });
    const main = bar.locator('[data-role="console-translation"][data-kind="main"]');
    await expect(main.first()).toBeVisible();
    expect(await main.count()).toBeGreaterThanOrEqual(2);
    await expect(main.filter({ hasText: "SEB" })).toBeVisible();
    const none = bar.locator(
      '[data-role="console-translation"][data-kind="secondary"][data-translation=""]',
    );
    await expect(none).toHaveText("Žiadny");
    // Exactly one main translation is on.
    await expect(main.and(page.locator('[aria-pressed="true"]'))).toHaveCount(1);
  });

  // -----------------------------------------------------------------------
  // Live tab: the console loads a passage into the slide grid
  // -----------------------------------------------------------------------

  test("loading a passage generates slides", async ({ page }) => {
    await navigateToBible(page);
    await selectPassage(page, "jan 1:1");
    const slideCount = await page.locator('[data-role="slide-card"]').count();
    expect(slideCount).toBeGreaterThan(0);
  });

  // -----------------------------------------------------------------------
  // Slide trigger
  // -----------------------------------------------------------------------

  test("slide trigger sends to stage", async ({ page }) => {
    await navigateToBible(page);
    await clearBroadcast();

    // Load a passage
    await selectPassage(page, "jan 1");

    // Wait for slides
    await page.waitForFunction(
      () => document.querySelectorAll('[data-role="slide-card"]').length > 0,
      { timeout: 15_000 },
    );

    // Click trigger zone on first slide
    const firstTrigger = page
      .locator('[data-role="slide-trigger-zone"]')
      .first();
    await firstTrigger.click();

    await expect(onWall(page)).toHaveCount(1);

    // Verify actual stage content via active-slide API (poll for propagation)
    await expect(async () => {
      const activeSlide = await page.evaluate(async (url: string) => {
        const resp = await fetch(`${url}/bible/active-slide`);
        return resp.json();
      }, app.baseURL);
      expect(activeSlide).not.toBeNull();
      expect(activeSlide.mainText).toBeTruthy();
      expect(activeSlide.mainText.length).toBeGreaterThan(0);
      expect(activeSlide.mainReference).toBeTruthy();
    }).toPass({ timeout: 10_000, intervals: [500] });
  });

  // -----------------------------------------------------------------------
  // Edit mode
  // -----------------------------------------------------------------------

  test("edit mode shows textareas in slide cards", async ({ page }) => {
    await navigateToBible(page);

    // Load a passage
    await selectPassage(page, "jan 1");

    await page.waitForFunction(
      () => document.querySelectorAll('[data-role="slide-card"]').length > 0,
      { timeout: 15_000 },
    );

    // Switch to edit mode
    const editButton = page.locator(
      '[data-role="mode-toggle"][data-mode="edit"]',
    );
    await editButton.click();

    // Wait for edit textareas
    await page.waitForSelector('[data-role="slide-main-edit"]', {
      timeout: 5_000,
    });

    const editTextarea = page.locator('[data-role="slide-main-edit"]').first();
    await expect(editTextarea).toBeVisible();

    // Switch back to live mode
    const liveButton = page.locator(
      '[data-role="mode-toggle"][data-mode="live"]',
    );
    await liveButton.click();

    // Textareas should be gone, content should show
    await expect(page.locator('[data-role="slide-main-edit"]')).toHaveCount(0);
    await expect(
      biblePanel(page).locator('[data-role="slides"] [data-role="slide-trigger-zone"]').first(),
    ).toBeVisible();
  });

  test("a verse's card holds its text and, below it, which verse it is", async ({
    page,
  }) => {
    await navigateToBible(page);
    await translationButton(page, "main", "eng-kjv").click();
    await selectPassage(page, "jan 1:1");

    const card = page.locator('[data-role="slide-card"][data-ready="true"]').first();
    const text = card.locator('[data-role="slide-trigger-zone"] .slide-main');
    const name = card.locator('[data-role="slide-caption"]');
    await expect(text).toBeVisible();
    await expect(name).toHaveText("John 1:1");
    expect(await text.evaluate((el) => getComputedStyle(el).textAlign)).toBe("left");
    const textBox = (await text.boundingBox())!;
    const nameBox = (await name.boundingBox())!;
    expect(nameBox.y).toBeGreaterThanOrEqual(textBox.y + textBox.height);
  });

  test("edit mode shows labeled textareas and reference inputs", async ({
    page,
  }) => {
    await navigateToBible(page);

    await selectPassage(page, "jan 1");

    await page.waitForFunction(
      () => document.querySelectorAll('[data-role="slide-card"]').length > 0,
      { timeout: 15_000 },
    );

    // Switch to edit mode
    const editButton = page.locator(
      '[data-role="mode-toggle"][data-mode="edit"]',
    );
    await editButton.click();

    const firstCard = page.locator('[data-role="slide-card"]').first();
    for (const [role, label] of WRITTEN) {
      const field = firstCard.locator(`[data-role="${role}"]`);
      await expect(field).toBeVisible();
      await expect(field).toHaveAccessibleName(label);
    }
  });

  test("the second translation stands under the first and is quieter", async ({
    page,
  }) => {
    await navigateToBible(page);

    // SEB under main, KJV as the line below.
    await translationButton(page, "main", "slk-seb").click();
    await translationButton(page, "secondary", "eng-kjv").click();
    await expect(translationButton(page, "secondary", "eng-kjv")).toHaveAttribute(
      "aria-pressed",
      "true",
    );
    await selectPassage(page, "jan 1:1");

    const card = page.locator('[data-role="slide-card"][data-ready="true"]').first();
    const first = card.locator(".slide-main");
    const second = card.locator(".slide-translation");
    await expect(second).toBeVisible();
    const firstBox = (await first.boundingBox())!;
    expect((await second.boundingBox())!.y).toBeGreaterThanOrEqual(firstBox.y + firstBox.height);
    const color = (el: Element) => getComputedStyle(el).color;
    expect(await second.evaluate(color)).not.toBe(await first.evaluate(color));
  });

  // -----------------------------------------------------------------------
  // Unified slide editor (Prepared tab)
  // -----------------------------------------------------------------------

  test("prepared tab edit mode shows Main Reference and Translation Reference fields", async ({
    page,
  }) => {
    await navigateToBible(page);

    // Create a presentation with a slide via API
    const presResponse = await page.evaluate(async (url: string) => {
      const resp = await fetch(`${url}/bible/presentations`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ name: "Editor Fields Test" }),
      });
      return resp.json();
    }, app.baseURL);
    const presId = presResponse.id;

    await page.evaluate(
      async ({ url, id }: { url: string; id: string }) => {
        await fetch(`${url}/bible/presentations/${id}/append`, {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify({
            slides: [
              {
                bibleMain: "Test verse text",
                bibleTranslation: "Translated text",
                bibleMainReference: "Gen 1:1",
                bibleTranslationReference: "",
              },
            ],
          }),
        });
      },
      { url: app.baseURL, id: presId },
    );

    // Switch to Prepared tab and load presentation
    await page.locator('[data-role="bible-tab"][data-tab="prepared"]').click();
    await page.locator('[data-role="bible-tab"][data-tab="live"]').click();
    await page.locator('[data-role="bible-tab"][data-tab="prepared"]').click();

    await page.waitForFunction(
      (id: string) =>
        document.querySelector(`[data-presentation-id="${id}"]`) !== null,
      presId,
      { timeout: 10_000 },
    );

    await page.locator(`[data-presentation-id="${presId}"]`).click();

    await page.waitForFunction(
      () => document.querySelectorAll('[data-role="slide-card"]').length > 0,
      { timeout: 10_000 },
    );

    // Switch to edit mode
    await page.locator('[data-role="mode-toggle"][data-mode="edit"]').click();
    await page.waitForSelector('[data-role="slide-main-edit"]', {
      timeout: 5_000,
    });

    const firstCard = page.locator('[data-role="slide-card"]').first();

    for (const [role, label] of WRITTEN) {
      const field = firstCard.locator(`[data-role="${role}"]`);
      await expect(field).toBeVisible();
      await expect(field).toHaveAccessibleName(label);
    }
    // A verse has no text for the stage and no part of a song.
    expect(await fieldNames(firstCard)).toEqual(WRITTEN_NAMES);

    // Cleanup
    await page.evaluate(
      async ({ url, id }: { url: string; id: string }) => {
        await fetch(`${url}/bible/presentations/${id}`, { method: "DELETE" });
      },
      { url: app.baseURL, id: presId },
    );
  });

  test("prepared slide editor matches live slide editor fields", async ({
    page,
  }) => {
    await navigateToBible(page);

    // Load a passage on Live tab
    await selectPassage(page, "jan 1");

    await page.waitForFunction(
      () => document.querySelectorAll('[data-role="slide-card"]').length > 0,
      { timeout: 15_000 },
    );

    // Switch to edit mode on Live tab and collect field labels
    await page.locator('[data-role="mode-toggle"][data-mode="edit"]').click();
    await page.waitForSelector('[data-role="slide-main-edit"]', {
      timeout: 5_000,
    });

    const liveCard = page.locator('[data-role="slide-card"]').first();
    expect(await fieldNames(liveCard)).toEqual(WRITTEN_NAMES);

    // Create a presentation with slides via API
    const presResponse = await page.evaluate(async (url: string) => {
      const resp = await fetch(`${url}/bible/presentations`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ name: "Field Match Test" }),
      });
      return resp.json();
    }, app.baseURL);
    const presId = presResponse.id;

    await page.evaluate(
      async ({ url, id }: { url: string; id: string }) => {
        await fetch(`${url}/bible/presentations/${id}/append`, {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify({
            slides: [
              {
                bibleMain: "Match test",
                bibleTranslation: "Trans",
                bibleMainReference: "Ref",
                bibleTranslationReference: "",
              },
            ],
          }),
        });
      },
      { url: app.baseURL, id: presId },
    );

    // Switch to Prepared tab and select the presentation
    await page.locator('[data-role="mode-toggle"][data-mode="live"]').click();
    await page.locator('[data-role="bible-tab"][data-tab="prepared"]').click();
    await page.locator('[data-role="bible-tab"][data-tab="live"]').click();
    await page.locator('[data-role="bible-tab"][data-tab="prepared"]').click();

    await page.waitForFunction(
      (id: string) =>
        document.querySelector(`[data-presentation-id="${id}"]`) !== null,
      presId,
      { timeout: 10_000 },
    );

    await page.locator(`[data-presentation-id="${presId}"]`).click();

    await page.waitForFunction(
      () => document.querySelectorAll('[data-role="slide-card"]').length > 0,
      { timeout: 10_000 },
    );

    // Switch to edit mode on Prepared tab and collect field labels
    await page.locator('[data-role="mode-toggle"][data-mode="edit"]').click();
    await page.waitForSelector('[data-role="slide-main-edit"]', {
      timeout: 5_000,
    });

    const prepCard = page.locator('[data-role="slide-card"]').first();
    expect(await fieldNames(prepCard)).toEqual(WRITTEN_NAMES);

    // Cleanup
    await page.evaluate(
      async ({ url, id }: { url: string; id: string }) => {
        await fetch(`${url}/bible/presentations/${id}`, { method: "DELETE" });
      },
      { url: app.baseURL, id: presId },
    );
  });

  test("prepared slide saves main-ref to stage field via blur", async ({
    page,
  }) => {
    await navigateToBible(page);

    // Create a presentation with a slide
    const presResponse = await page.evaluate(async (url: string) => {
      const resp = await fetch(`${url}/bible/presentations`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ name: "Save Ref Test" }),
      });
      return resp.json();
    }, app.baseURL);
    const presId = presResponse.id;

    await page.evaluate(
      async ({ url, id }: { url: string; id: string }) => {
        await fetch(`${url}/bible/presentations/${id}/append`, {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify({
            slides: [
              {
                bibleMain: "Test text",
                bibleTranslation: "",
                bibleMainReference: "Original Ref",
                bibleTranslationReference: "",
              },
            ],
          }),
        });
      },
      { url: app.baseURL, id: presId },
    );

    // Switch to Prepared tab and select presentation
    await page.locator('[data-role="bible-tab"][data-tab="prepared"]').click();
    await page.locator('[data-role="bible-tab"][data-tab="live"]').click();
    await page.locator('[data-role="bible-tab"][data-tab="prepared"]').click();

    await page.waitForFunction(
      (id: string) =>
        document.querySelector(`[data-presentation-id="${id}"]`) !== null,
      presId,
      { timeout: 10_000 },
    );

    await page.locator(`[data-presentation-id="${presId}"]`).click();

    await page.waitForFunction(
      () => document.querySelectorAll('[data-role="slide-card"]').length > 0,
      { timeout: 10_000 },
    );

    // Switch to edit mode
    await page.locator('[data-role="mode-toggle"][data-mode="edit"]').click();
    await page.waitForSelector('[data-role="slide-main-ref"]', {
      timeout: 5_000,
    });

    // Edit the Main Reference input and blur to trigger save
    const mainRefInput = page.locator('[data-role="slide-main-ref"]').first();
    await mainRefInput.fill("Updated Reference 123");
    await mainRefInput.evaluate((el: HTMLInputElement) => el.blur());

    // Wait for save to complete
    await page.waitForTimeout(1_000);

    // Reload and verify persisted
    await page.reload({ waitUntil: "networkidle" });
    await page.waitForSelector('[data-role="bible-tab-nav"]', {
      timeout: 15_000,
    });

    await page.locator('[data-role="bible-tab"][data-tab="prepared"]').click();

    await page.waitForFunction(
      (id: string) =>
        document.querySelector(`[data-presentation-id="${id}"]`) !== null,
      presId,
      { timeout: 10_000 },
    );

    await page.locator(`[data-presentation-id="${presId}"]`).click();

    await page.waitForFunction(
      () => document.querySelectorAll('[data-role="slide-card"]').length > 0,
      { timeout: 10_000 },
    );

    // Switch to edit mode and verify persisted value
    await page.locator('[data-role="mode-toggle"][data-mode="edit"]').click();
    await page.waitForSelector('[data-role="slide-main-ref"]', {
      timeout: 5_000,
    });

    const savedValue = await page
      .locator('[data-role="slide-main-ref"]')
      .first()
      .inputValue();
    expect(savedValue).toBe("Updated Reference 123");

    // Cleanup
    await page.evaluate(
      async ({ url, id }: { url: string; id: string }) => {
        await fetch(`${url}/bible/presentations/${id}`, { method: "DELETE" });
      },
      { url: app.baseURL, id: presId },
    );
  });

  // -----------------------------------------------------------------------
  // Presentations (Prepared tab)
  // -----------------------------------------------------------------------

  test("prepared tab shows create button and empty state", async ({ page }) => {
    await navigateToBible(page);
    const bp = biblePanel(page);

    // Switch to Prepared tab
    await page.locator('[data-role="bible-tab"][data-tab="prepared"]').click();

    const createButton = bp.locator('[data-role="presentation-create"]');
    await expect(createButton).toBeVisible();
  });

  test("create presentation adds to list", async ({ page }) => {
    await navigateToBible(page);
    const bp = biblePanel(page);

    // Switch to Prepared tab
    await page.locator('[data-role="bible-tab"][data-tab="prepared"]').click();

    // Count existing presentations
    const initialCount = await bp
      .locator('[data-role="presentation-card"]')
      .count();

    // The dialog asks for its name.
    await bp.locator('[data-role="presentation-create"]').click();
    await page.locator('[data-role="modal-presentation-name"]').fill("Test Presentation");
    await page.locator('[data-role="modal-save"]').click();

    // Wait for new presentation to appear
    await page.waitForFunction(
      (expected: number) => {
        const cards = document.querySelectorAll(
          '[data-view-panel="bible"] [data-role="presentation-card"]',
        );
        return cards.length > expected;
      },
      initialCount,
      { timeout: 10_000 },
    );

    const newCount = await bp
      .locator('[data-role="presentation-card"]')
      .count();
    expect(newCount).toBeGreaterThan(initialCount);
  });

  test("creating a presentation via API refreshes prepared tab list", async ({
    page,
  }) => {
    await navigateToBible(page);
    const bp = biblePanel(page);

    // Switch to Prepared tab
    await page.locator('[data-role="bible-tab"][data-tab="prepared"]').click();

    // Count existing presentations
    const initialCount = await bp
      .locator('[data-role="presentation-card"]')
      .count();

    // Create a presentation via API (simulates what AI does via create_presentation())
    const presResponse = await page.evaluate(async (url: string) => {
      const resp = await fetch(`${url}/bible/presentations`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ name: "Auto Refresh Test" }),
      });
      return resp.json();
    }, app.baseURL);
    const presId = presResponse.id;

    // Wait for the presentation list to update WITHOUT page reload
    // The BibleSlidesChanged event should trigger a refresh
    await page.waitForFunction(
      (expected: number) => {
        const cards = document.querySelectorAll(
          '[data-view-panel="bible"] [data-role="presentation-card"]',
        );
        return cards.length > expected;
      },
      initialCount,
      { timeout: 15_000 },
    );

    const newCount2 = await bp
      .locator('[data-role="presentation-card"]')
      .count();
    expect(newCount2).toBeGreaterThan(initialCount);

    // Verify the new presentation is visible in the list
    const newPres = page.locator(`[data-presentation-id="${presId}"]`);
    await expect(newPres).toBeVisible();

    // Cleanup
    await page.evaluate(
      async ({ url, id }: { url: string; id: string }) => {
        await fetch(`${url}/bible/presentations/${id}`, { method: "DELETE" });
      },
      { url: app.baseURL, id: presId },
    );
  });

  test("clicking presentation loads its slides in column", async ({ page }) => {
    await navigateToBible(page);
    const bp = biblePanel(page);

    // Switch to Prepared tab
    await page.locator('[data-role="bible-tab"][data-tab="prepared"]').click();

    await fetch(`${app.baseURL}/bible/presentations`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ name: "Opened by a click" }),
    });
    const card = bp.locator('[data-role="presentation-card"]', { hasText: "Opened by a click" });
    await card.first().click();

    // Its row is the chosen one and its name stands over the slides.
    await expect(card.first().locator('[data-role="presentation-open"]')).toHaveAttribute("aria-current", "true");
    await expect(bp.locator('[data-role="slides-column"] h1')).toContainText("Opened by a click");
  });

  test("delete presentation removes it from list", async ({ page }) => {
    await navigateToBible(page);
    const bp = biblePanel(page);

    // Switch to Prepared tab
    await page.locator('[data-role="bible-tab"][data-tab="prepared"]').click();

    // Create a presentation via API, then reload to pick it up
    await page.evaluate(async () => {
      await fetch("/bible/presentations", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ name: "To Delete" }),
      });
    });
    await page.reload({ waitUntil: "networkidle" });
    await page.waitForSelector('[data-role="bible-tab-nav"]', {
      timeout: 15_000,
    });
    await page.locator('[data-role="bible-tab"][data-tab="prepared"]').click();
    await page.waitForFunction(
      () =>
        document.querySelectorAll(
          '[data-view-panel="bible"] [data-role="presentation-card"]',
        ).length > 0,
      { timeout: 15_000 },
    );

    // Select the last created presentation
    const presCards = bp.locator('[data-role="presentation-card"]');
    const countBefore = await presCards.count();
    const lastPres = presCards.last();
    await lastPres.click();
    await expect(lastPres.locator('[data-role="presentation-open"]')).toHaveAttribute(
      "aria-current",
      "true",
    );

    // Open the presentation edit modal
    await lastPres.locator('[data-role="presentation-edit"]').click();
    await expect(page.locator('[data-role="presentation-modal"]')).toBeVisible();

    // #874: the dialog archives instead of deleting (no confirm needed: the
    // presentation can be restored).
    await page.locator('[data-role="modal-archive"]').click();

    // Wait for card count to decrease
    await page.waitForFunction(
      (expected: number) => {
        const cards = document.querySelectorAll(
          '[data-view-panel="bible"] [data-role="presentation-card"]',
        );
        return cards.length < expected;
      },
      countBefore,
      { timeout: 15_000 },
    );

    const countAfter = await presCards.count();
    expect(countAfter).toBeLessThan(countBefore);
  });

  // -----------------------------------------------------------------------
  // Add slides to presentation
  // -----------------------------------------------------------------------

  test("the ready verses go to the end of a prepared presentation", async ({ page }) => {
    await navigateToBible(page);
    const put = page.locator('[data-role="put-verses"]');
    await expect(put).toBeDisabled();
    await selectPassage(page, "jan 1:1");
    const verse = await page
      .locator('[data-role="slide-card"][data-ready="true"] .slide-main')
      .textContent();

    const name = `Verše ${Date.now()}`;
    await putIntoNew(page, name);
    const toast = page.locator('[data-role="toast"]');
    await expect(toast).toContainText("slajd pridaný");
    await expect(page.locator('[data-role="put-verses-dialog"]')).toBeHidden();

    // Another one, into the same presentation: it goes to its end.
    await selectPassage(page, "jan 3:16");
    await put.click();
    await page
      .locator('[data-role="presentation-add-existing"]', { hasText: name })
      .click();
    await expect(page.locator('[data-role="put-verses-dialog"]')).toBeHidden();

    const stored: { id: string; name: string }[] = await (
      await page.request.get(`${app.baseURL}/bible/presentations`)
    ).json();
    const made = stored.find((row) => row.name === name)!;
    const { slides } = await (
      await page.request.get(`${app.baseURL}/bible/presentations/${made.id}`)
    ).json();
    expect(slides).toHaveLength(2);
    expect(slides[0].bibleMain).toBe(verse);
    expect(slides[1].bibleMainReference).toContain("3:16");
    await page.request.delete(`${app.baseURL}/bible/presentations/${made.id}`);
  });

  // -----------------------------------------------------------------------
  // Settings tab: character limit
  // -----------------------------------------------------------------------

  test("settings tab has character limit input", async ({ page }) => {
    await navigateToBible(page);

    // Switch to Settings tab
    await page.locator('[data-role="bible-tab"][data-tab="settings"]').click();

    const charLimit = page.locator('[data-role="char-limit"]');
    await expect(charLimit).toBeVisible();

    // Should have a default value
    const value = await charLimit.inputValue();
    expect(parseInt(value)).toBeGreaterThan(0);
  });

  test("save preferences persists character limit", async ({ page }) => {
    await navigateToBible(page);

    // Switch to Settings tab
    await page.locator('[data-role="bible-tab"][data-tab="settings"]').click();

    const charLimit = page.locator('[data-role="char-limit"]');
    await charLimit.fill("400");

    // Manually trigger change event
    await charLimit.evaluate((el: HTMLInputElement) =>
      el.dispatchEvent(new Event("change", { bubbles: true })),
    );

    // Click save
    await page.locator('[data-role="save-preferences"]').click();

    // Should show success toast
    await page.waitForFunction(
      () => {
        const toast = document.querySelector('[data-role="toast"]');
        return toast && toast.textContent?.includes("Nastavenie uložené");
      },
      { timeout: 5_000 },
    );

    // Reload page and verify persisted
    await navigateToBible(page);
    await page.locator('[data-role="bible-tab"][data-tab="settings"]').click();

    const savedValue = await page
      .locator('[data-role="char-limit"]')
      .inputValue();
    expect(parseInt(savedValue)).toBe(400);

    // Reset to default
    await page.locator('[data-role="char-limit"]').fill("320");
    await page
      .locator('[data-role="char-limit"]')
      .evaluate((el: HTMLInputElement) =>
        el.dispatchEvent(new Event("change", { bubbles: true })),
      );
    await page.locator('[data-role="save-preferences"]').click();
  });

  // -----------------------------------------------------------------------
  // Secondary translation
  // -----------------------------------------------------------------------

  test("secondary translation can be set", async ({ page }) => {
    await navigateToBible(page);

    const kjv = translationButton(page, "secondary", "eng-kjv");
    await expect(kjv).toBeVisible({ timeout: 10_000 });
    await kjv.click();
    await expect(kjv).toHaveAttribute("aria-pressed", "true");
    const none = translationButton(page, "secondary", "");
    await expect(none).toHaveAttribute("aria-pressed", "false");
    await none.click();
    await expect(none).toHaveAttribute("aria-pressed", "true");
    await expect(kjv).toHaveAttribute("aria-pressed", "false");
  });

  // -----------------------------------------------------------------------
  // Slides column layout
  // -----------------------------------------------------------------------

  test("slides column shows empty state initially", async ({ page }) => {
    await navigateToBible(page);
    const bp = biblePanel(page);

    const slidesColumn = bp.locator('[data-role="slides"]');
    await expect(slidesColumn).toBeVisible();

    const emptyState = slidesColumn.locator(".song-none");
    await expect(emptyState).toBeVisible();
    await expect(emptyState).toHaveText("Napíš odkaz alebo vyber knihu a kapitolu.");
  });

  test("prepared tab slides column shows empty state", async ({ page }) => {
    await navigateToBible(page);
    const bp = biblePanel(page);

    // Switch to Prepared tab
    await page.locator('[data-role="bible-tab"][data-tab="prepared"]').click();

    const slidesColumn = bp.locator('[data-role="slides"]');
    const emptyState = slidesColumn.locator(".song-none");
    await expect(emptyState).toHaveText(
      "Vyber prezentáciu vľavo.",
    );
  });

  // -----------------------------------------------------------------------
  // Two-column layout
  // -----------------------------------------------------------------------

  test("two-column layout renders catalog and slides side-by-side (#1142)", async ({
    page,
  }) => {
    await navigateToBible(page);
    const bp = biblePanel(page);

    const catalog = bp.locator('[data-role="catalog"]');
    const slidesColumn = bp.locator('[data-role="slides-column"]');

    await expect(catalog).toBeVisible();
    await expect(slidesColumn).toBeVisible();

    await assertTwoColumnLayout(bp, catalog, slidesColumn, { expectedLeftWidth: 304 });
  });

  // -----------------------------------------------------------------------
  // Trigger sends to stage (verifying actual stage output)
  // -----------------------------------------------------------------------

  test("triggering a slide updates the stage display", async ({ page }) => {
    await navigateToBible(page);
    await clearBroadcast();

    // Load a passage
    await selectPassage(page, "jan 1");

    await page.waitForFunction(
      () => document.querySelectorAll('[data-role="slide-card"]').length > 0,
      { timeout: 15_000 },
    );

    // Click trigger zone on first slide
    const firstTrigger = page
      .locator('[data-role="slide-trigger-zone"]')
      .first();
    await firstTrigger.click();

    await expect(onWall(page)).toHaveCount(1);

    // Verify stage content via active-slide API (poll for propagation)
    await expect(async () => {
      const activeSlide = await page.evaluate(async (url: string) => {
        const resp = await fetch(`${url}/bible/active-slide`);
        return resp.json();
      }, app.baseURL);
      expect(activeSlide).not.toBeNull();
      expect(activeSlide.mainText).toBeTruthy();
      expect(activeSlide.mainText.length).toBeGreaterThan(0);
      expect(activeSlide.mainReference).toBeTruthy();
    }).toPass({ timeout: 10_000, intervals: [500] });
  });

  // -----------------------------------------------------------------------
  // Header Bible preview
  // -----------------------------------------------------------------------

  // #700: on the bible tab the header shows the pre-#460 VERSE preview
  // (`[data-role="bible-preview"]`, text-only, reading the active broadcast),
  // NOT the live stage-mirror iframe (which is worship-only). A triggered verse
  // appears in the verse-preview text; clearing returns it to the empty state.
  // The worship-only quick toggles stay behind `worship-preview` (worship-gated).
  test("bible header verse preview shows a triggered Bible verse", async ({
    page,
  }) => {
    const consoleMessages: string[] = [];
    page.on("console", (msg) => {
      if (msg.type() === "error" || msg.type() === "warning") {
        if (msg.text().includes("crbug.com/981419")) return;
        consoleMessages.push(`[${msg.type()}] ${msg.text()}`);
      }
    });
    await navigateToBible(page);
    await clearBroadcast();

    // #700: the stage-mirror iframe is worship-only — absent on the bible tab.
    await expect(page.locator('[data-role="stage-mirror"]')).toHaveCount(0);
    // The pre-#460 verse preview is shown instead.
    const versePreview = page.locator('[data-role="bible-preview"]');
    await expect(versePreview).toBeVisible();
    // Worship-only quick toggles are hidden in Bible view.
    await expect(page.locator('[data-role="worship-preview"]')).toBeHidden();

    // Load a passage and trigger the first slide via the operator UI. The verse
    // preview reads the active broadcast (pushed over the operator WS on
    // trigger) — no stage-layout change is needed (unlike the removed iframe).
    await selectPassage(page, "jan 1");

    await page.waitForFunction(
      () => document.querySelectorAll('[data-role="slide-card"]').length > 0,
      { timeout: 15_000 },
    );

    const firstTrigger = page
      .locator('[data-role="slide-trigger-zone"]')
      .first();
    await firstTrigger.click();

    await expect(onWall(page)).toHaveCount(1);

    // The triggered verse text + reference appear in the header verse preview.
    const previewText = page.locator('[data-role="bible-preview-text"]');
    await expect(previewText).toBeVisible({ timeout: 15_000 });
    const textContent = await previewText.textContent();
    expect(textContent).toBeTruthy();
    expect(textContent!.length).toBeGreaterThan(0);

    const previewRef = page.locator('[data-role="bible-preview-ref"]');
    await expect(previewRef).toBeVisible();
    expect(await previewRef.textContent()).toBeTruthy();

    // The preview marks itself active while a broadcast is live.
    await expect(versePreview).toHaveAttribute("data-active", "true");

    // Clearing the broadcast returns the preview to its empty state.
    await clearBroadcast();
    await expect(versePreview).toHaveAttribute("data-active", "false", {
      timeout: 15_000,
    });

    // Switch to worship view — the worship-only toggles show again and the live
    // stage-mirror iframe returns (worship-only).
    const worshipButton = page.locator(
      '[data-role="view-toggle"][data-view="worship"]',
    );
    await worshipButton.click();
    await page.waitForFunction(
      () => document.body.getAttribute("data-view") === "worship",
      { timeout: 5_000 },
    );
    await expect(page.locator('[data-role="worship-preview"]')).toBeVisible();
    await expect(page.locator('[data-role="stage-mirror"]')).toBeVisible();

    expect(consoleMessages).toEqual([]);
  });

  test("trigger button in edit mode sends current (edited) text to stage", async ({
    page,
  }) => {
    await navigateToBible(page);
    await clearBroadcast();

    // Load a passage
    await selectPassage(page, "jan 1");

    await page.waitForFunction(
      () => document.querySelectorAll('[data-role="slide-card"]').length > 0,
      { timeout: 15_000 },
    );

    // Switch to edit mode
    await page.locator('[data-role="mode-toggle"][data-mode="edit"]').click();
    await page.waitForSelector('[data-role="slide-main-edit"]', {
      timeout: 5_000,
    });

    // Edit the text
    const mainEdit = page.locator('[data-role="slide-main-edit"]').first();
    await mainEdit.fill("EDITED TEXT FOR TRIGGER TEST");

    // A card that is written in is the ready one: Zobraziť sends it.
    await page.locator('[data-role="console-show"]').click();

    await expect(onWall(page)).toHaveCount(1);

    // Verify the active-slide has the EDITED text (poll for propagation)
    await expect(async () => {
      const activeSlide = await page.evaluate(async (url: string) => {
        const resp = await fetch(`${url}/bible/active-slide`);
        return resp.json();
      }, app.baseURL);
      expect(activeSlide).not.toBeNull();
      expect(activeSlide.mainText).toBe("EDITED TEXT FOR TRIGGER TEST");
    }).toPass({ timeout: 10_000, intervals: [500] });

    await clearBroadcast();
  });

  test("a tap on a verse shows it and makes the next one ready", async ({ page }) => {
    await navigateToBible(page);
    await clearBroadcast();
    await translationButton(page, "main", "eng-kjv").click();
    await selectPassage(page, "jan 1:1");
    // The whole chapter is there to tap on.
    const card = (verse: string) =>
      page.locator('[data-role="slides"] [data-role="slide-card"]').filter({
        has: page.locator('[data-role="slide-caption"]', { hasText: new RegExp(`^John 1:${verse}$`) }),
      });
    await expect(card("3")).toBeVisible();
    await card("3").click();
    await expect(card("3")).toHaveAttribute("data-on-wall", "true");
    await expect(card("4")).toHaveAttribute("data-ready", "true");
    await expect(card("3")).toHaveAttribute("data-ready", "false");
    await clearBroadcast();
  });

  test("a double click on the last verse in view shows that verse only, and what comes next is in view", async ({ page }) => {
    await page.setViewportSize({ width: 1366, height: 768 });
    await navigateToBible(page);
    await clearBroadcast();
    await translationButton(page, "main", "eng-kjv").click();
    await selectPassage(page, "jan 1:1");
    const sent: string[] = [];
    page.on("request", (request) => {
      if (request.url().endsWith("/bible/trigger-slide")) sent.push(request.postData() ?? "");
    });
    // The last one whose text is in view; behind it the grid moves by a row.
    const grid = page.locator('[data-view-panel="bible"] [data-role="slides"]');
    const id = await grid.evaluate((area) => {
      const seen = area.getBoundingClientRect();
      const cards = Array.from(area.querySelectorAll<HTMLElement>("[data-slide-id]"));
      const whole = cards.filter((card) => card.getBoundingClientRect().top + 60 < seen.bottom);
      return whole.at(-1)!.dataset.slideId!;
    });
    const card = grid.locator(`[data-slide-id="${id}"]`);
    const box = (await card.boundingBox())!;
    await page.mouse.dblclick(box.x + box.width / 2, box.y + 30);
    await expect(card).toHaveAttribute("data-on-wall", "true");
    await page.waitForTimeout(600);
    await expect(card).toHaveAttribute("data-on-wall", "true");
    expect(sent).toHaveLength(1);
    // The next one is ready and the row after it is seen too.
    const ready = grid.locator('[data-ready="true"]');
    await expect(ready).toHaveCount(1);
    const under = await grid.evaluate((area) => {
      const seen = area.getBoundingClientRect();
      const now = area.querySelector<HTMLElement>('[data-ready="true"]')!.getBoundingClientRect();
      const later = Array.from(area.querySelectorAll<HTMLElement>("[data-slide-id]"))
        .map((one) => one.getBoundingClientRect())
        .filter((one) => one.top >= now.bottom);
      return { over: now.top - seen.top, next: seen.bottom - Math.min(...later.map((one) => one.bottom)) };
    });
    expect(under.over).toBeGreaterThanOrEqual(0);
    expect(under.next).toBeGreaterThanOrEqual(0);
    await clearBroadcast();
  });

  // Clear broadcast button was removed from Bible UI (user clears via stage preview).
  // Clear functionality is verified via API in wasm-bible-stage.spec.ts.

  // -----------------------------------------------------------------------
  // Bible search
  // -----------------------------------------------------------------------

  // -----------------------------------------------------------------------
  // Delete slide from prepared presentation
  // -----------------------------------------------------------------------

  test("delete slide from prepared presentation", async ({ page }) => {
    await navigateToBible(page);

    // Create a presentation with slides
    const presResponse = await page.evaluate(async (url: string) => {
      const resp = await fetch(`${url}/bible/presentations`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ name: "Delete Slide Test" }),
      });
      return resp.json();
    }, app.baseURL);
    const presId = presResponse.id;

    // Add some slides
    await page.evaluate(
      async ({ url, id }: { url: string; id: string }) => {
        await fetch(`${url}/bible/presentations/${id}/append`, {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify({
            slides: [
              {
                bibleMain: "Slide 1",
                bibleTranslation: "",
                bibleMainReference: "",
                bibleTranslationReference: "",
              },
              {
                bibleMain: "Slide 2",
                bibleTranslation: "",
                bibleMainReference: "",
                bibleTranslationReference: "",
              },
              {
                bibleMain: "Slide 3",
                bibleTranslation: "",
                bibleMainReference: "",
                bibleTranslationReference: "",
              },
            ],
          }),
        });
      },
      { url: app.baseURL, id: presId },
    );

    // Switch to Prepared tab
    await page.locator('[data-role="bible-tab"][data-tab="prepared"]').click();

    // Wait for presentation list to include our new one and click it
    await page.waitForFunction(
      (id: string) => {
        const card = document.querySelector(`[data-presentation-id="${id}"]`);
        return card !== null;
      },
      presId,
      { timeout: 10_000 },
    );

    // Reload presentations by switching tabs
    await page.locator('[data-role="bible-tab"][data-tab="live"]').click();
    await page.locator('[data-role="bible-tab"][data-tab="prepared"]').click();

    await page.waitForFunction(
      (id: string) => {
        const card = document.querySelector(`[data-presentation-id="${id}"]`);
        return card !== null;
      },
      presId,
      { timeout: 10_000 },
    );

    await page.locator(`[data-presentation-id="${presId}"]`).click();

    // Wait for slides to load
    await page.waitForFunction(
      () => document.querySelectorAll('[data-role="slide-card"]').length >= 3,
      { timeout: 10_000 },
    );

    const countBefore = await page.locator('[data-role="slide-card"]').count();

    // Switch to edit mode so delete buttons are visible
    await page.locator('[data-role="mode-toggle"][data-mode="edit"]').click();

    // Handle confirm dialog
    page.once("dialog", (dialog) => dialog.accept());

    // Click delete on first slide
    const deleteBtn = page.locator('[data-role="slide-delete"]').first();
    await expect(deleteBtn).toBeVisible({ timeout: 5_000 });
    await deleteBtn.click();

    // Wait for slide count to decrease
    await page.waitForFunction(
      (expected: number) =>
        document.querySelectorAll('[data-role="slide-card"]').length < expected,
      countBefore,
      { timeout: 10_000 },
    );

    const countAfter = await page.locator('[data-role="slide-card"]').count();
    expect(countAfter).toBeLessThan(countBefore);

    // Cleanup
    await page.evaluate(
      async ({ url, id }: { url: string; id: string }) => {
        await fetch(`${url}/bible/presentations/${id}`, { method: "DELETE" });
      },
      { url: app.baseURL, id: presId },
    );
  });

  // -----------------------------------------------------------------------
  // Drag-drop reorder slides in prepared presentation
  // -----------------------------------------------------------------------

  test("prepared slides are draggable", async ({ page }) => {
    await navigateToBible(page);

    // Create a presentation with slides via API
    const presResponse = await page.evaluate(async (url: string) => {
      const resp = await fetch(`${url}/bible/presentations`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ name: "Drag Test" }),
      });
      return resp.json();
    }, app.baseURL);
    const presId = presResponse.id;

    await page.evaluate(
      async ({ url, id }: { url: string; id: string }) => {
        await fetch(`${url}/bible/presentations/${id}/append`, {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify({
            slides: [
              {
                bibleMain: "First",
                bibleTranslation: "",
                bibleMainReference: "",
                bibleTranslationReference: "",
              },
              {
                bibleMain: "Second",
                bibleTranslation: "",
                bibleMainReference: "",
                bibleTranslationReference: "",
              },
            ],
          }),
        });
      },
      { url: app.baseURL, id: presId },
    );

    // Switch to Prepared tab and select the presentation
    await page.locator('[data-role="bible-tab"][data-tab="prepared"]').click();

    // Reload to get fresh data
    await page.locator('[data-role="bible-tab"][data-tab="live"]').click();
    await page.locator('[data-role="bible-tab"][data-tab="prepared"]').click();

    await page.waitForFunction(
      (id: string) =>
        document.querySelector(`[data-presentation-id="${id}"]`) !== null,
      presId,
      { timeout: 10_000 },
    );

    await page.locator(`[data-presentation-id="${presId}"]`).click();

    await page.waitForFunction(
      () => document.querySelectorAll('[data-role="slide-card"]').length >= 2,
      { timeout: 10_000 },
    );

    // The order is changed in Úprava, as that of a song's slides.
    await expect(page.locator('[data-role="slide-drag-handle"]')).toHaveCount(0);
    await page.locator('[data-role="mode-toggle"][data-mode="edit"]').click();
    const firstDragHandle = page.locator('[data-role="slide-drag-handle"]').first();
    await expect(firstDragHandle).toBeVisible({ timeout: 5_000 });
    await expect(firstDragHandle).toHaveAttribute("draggable", "true");

    // Cleanup
    await page.evaluate(
      async ({ url, id }: { url: string; id: string }) => {
        await fetch(`${url}/bible/presentations/${id}`, { method: "DELETE" });
      },
      { url: app.baseURL, id: presId },
    );
  });

  // -----------------------------------------------------------------------
  // Stage output dropdown
  // -----------------------------------------------------------------------

  test("stage output dropdown has options and is visible in bible view", async ({
    page,
  }) => {
    await navigateToBible(page);

    const stageSelect = page.locator('[data-role="stage-layout-select"]');
    await expect(stageSelect).toBeVisible();

    // Wait for options to load
    await page.waitForFunction(
      () => {
        const select = document.querySelector(
          '[data-role="stage-layout-select"]',
        ) as HTMLSelectElement;
        return select && select.options.length > 0;
      },
      { timeout: 10_000 },
    );

    const optionCount = await stageSelect.locator("option").count();
    expect(optionCount).toBeGreaterThanOrEqual(1);
  });

  // -----------------------------------------------------------------------
  // End-to-end workflow
  // -----------------------------------------------------------------------

  test("full bible workflow: load, trigger, add to presentation, trigger prepared", async ({
    page,
  }) => {
    await navigateToBible(page);
    await clearBroadcast();

    // 1. Load a passage
    await selectPassage(page, "jan 1");

    await page.waitForFunction(
      () => document.querySelectorAll('[data-role="slide-card"]').length > 0,
      { timeout: 15_000 },
    );

    // 2. Trigger first slide
    const firstTrigger = page
      .locator('[data-role="slide-trigger-zone"]')
      .first();
    await firstTrigger.click();

    await expect(onWall(page)).toHaveCount(1);

    // 3. What is ready goes into a new presentation
    await putIntoNew(page, "Full Workflow Pres");
    await expect(page.locator('[data-role="toast"]')).toContainText("pridan");

    // 5. Switch to Prepared tab and select the newly created presentation
    await page.locator('[data-role="bible-tab"][data-tab="prepared"]').click();

    // #874: a new presentation goes to the TOP of the active list, and the
    // archive below it carries `data-presentation-id` too — pick the new
    // card by its name (the newest of that name is the first).
    const newPres = biblePanel(page)
      .locator('[data-role="presentation-card"]', { hasText: "Full Workflow Pres" })
      .first();
    await expect(newPres).toBeVisible({ timeout: 10_000 });
    await newPres.click();

    // 7. Wait for prepared slides to appear
    await page.waitForFunction(
      () => document.querySelectorAll('[data-role="slide-card"]').length > 0,
      { timeout: 10_000 },
    );

    // 8. Trigger first prepared slide
    await clearBroadcast();
    const preparedTrigger = page
      .locator('[data-role="slide-trigger-zone"]')
      .first();
    await preparedTrigger.click();

    await expect(onWall(page)).toHaveCount(1);

    // 9. Verify stage content via active-slide API (poll for propagation)
    await expect(async () => {
      const activeSlide = await page.evaluate(async (url: string) => {
        const resp = await fetch(`${url}/bible/active-slide`);
        return resp.json();
      }, app.baseURL);
      expect(activeSlide).not.toBeNull();
      expect(activeSlide.mainText).toBeTruthy();
    }).toPass({ timeout: 10_000, intervals: [500] });

    // 10. Clear broadcast via API (ClearBroadcastButton component is not mounted in current UI)
    await page.evaluate(async (url: string) => {
      await fetch(`${url}/bible/clear`, { method: "POST" });
    }, app.baseURL);

    // Cleanup — get the presentation ID from the prepared tab
    const lastPresId = await newPres.getAttribute("data-presentation-id");
    if (lastPresId) {
      await page.evaluate(
        async ({ url, id }: { url: string; id: string }) => {
          await fetch(`${url}/bible/presentations/${id}`, { method: "DELETE" });
        },
        { url: app.baseURL, id: lastPresId },
      );
    }
  });

  // -----------------------------------------------------------------------
  // Preferences round-trip
  // -----------------------------------------------------------------------

  test("bible preferences API round-trip with all fields", async ({ page }) => {
    await navigateToBible(page);

    // Set specific preferences via API
    await page.evaluate(async (url: string) => {
      await fetch(`${url}/bible/preferences`, {
        method: "PUT",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({
          characterLimit: 250,
        }),
      });
    }, app.baseURL);

    // Navigate to settings tab
    await page.locator('[data-role="bible-tab"][data-tab="settings"]').click();

    // Reload page to pick up saved preferences
    await navigateToBible(page);
    await page.locator('[data-role="bible-tab"][data-tab="settings"]').click();

    const charLimit = page.locator('[data-role="char-limit"]');
    const value = await charLimit.inputValue();
    expect(parseInt(value)).toBe(250);

    // Reset to default
    await page.evaluate(async (url: string) => {
      await fetch(`${url}/bible/preferences`, {
        method: "PUT",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({
          characterLimit: 320,
        }),
      });
    }, app.baseURL);
  });

  // -----------------------------------------------------------------------
  // Add empty slide in prepared tab
  // -----------------------------------------------------------------------

  test("add empty slide button in prepared tab works", async ({ page }) => {
    await navigateToBible(page);

    // Create a presentation via API
    const presResponse = await page.evaluate(async (url: string) => {
      const resp = await fetch(`${url}/bible/presentations`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ name: "Empty Slide Test" }),
      });
      return resp.json();
    }, app.baseURL);
    const presId = presResponse.id;

    // Switch to Prepared tab
    await page.locator('[data-role="bible-tab"][data-tab="prepared"]').click();

    // Reload to get fresh data
    await page.locator('[data-role="bible-tab"][data-tab="live"]').click();
    await page.locator('[data-role="bible-tab"][data-tab="prepared"]').click();

    await page.waitForFunction(
      (id: string) =>
        document.querySelector(`[data-presentation-id="${id}"]`) !== null,
      presId,
      { timeout: 10_000 },
    );

    await page.locator(`[data-presentation-id="${presId}"]`).click();

    // Click add empty slide
    const addBtn = page.locator('[data-role="add-empty-slide"]');
    await addBtn.click();

    // Wait for slide to appear
    await page.waitForFunction(
      () => document.querySelectorAll('[data-role="slide-card"]').length > 0,
      { timeout: 10_000 },
    );

    const slideCount = await page.locator('[data-role="slide-card"]').count();
    expect(slideCount).toBeGreaterThanOrEqual(1);

    // Cleanup
    await page.evaluate(
      async ({ url, id }: { url: string; id: string }) => {
        await fetch(`${url}/bible/presentations/${id}`, { method: "DELETE" });
      },
      { url: app.baseURL, id: presId },
    );
  });

  // -----------------------------------------------------------------------
  // URL-based navigation
  // -----------------------------------------------------------------------

  test("direct navigation to /ui/operator/bible opens bible view", async ({
    page,
  }) => {
    await page.goto(`${app.baseURL}/ui/operator/bible`);
    await page.waitForSelector('[data-wasm-ready="true"]', { timeout: 30_000 });

    // Bible view should be active
    await page.waitForFunction(
      () => document.body.getAttribute("data-view") === "bible",
      { timeout: 5_000 },
    );

    // Bible tab should show as active
    const bibleButton = page.locator(
      '[data-role="view-toggle"][data-view="bible"]',
    );
    await expect(bibleButton).toHaveAttribute("data-active", "true");
  });

  test("clicking bible tab updates URL to /ui/operator/bible", async ({
    page,
  }) => {
    await page.goto(`${app.baseURL}/ui/operator`);
    await page.waitForSelector('body[data-wasm-ready="true"]', {
      timeout: 30_000,
    });

    // Click Bible tab
    const bibleButton = page.locator(
      '[data-role="view-toggle"][data-view="bible"]',
    );
    await bibleButton.click();
    await page.waitForFunction(
      () => document.body.getAttribute("data-view") === "bible",
      { timeout: 5_000 },
    );

    // URL should now end with /ui/operator/bible
    expect(page.url()).toContain("/ui/operator/bible");
  });

  test("clicking worship tab updates URL to /ui/operator", async ({ page }) => {
    // Start at bible view via URL
    await page.goto(`${app.baseURL}/ui/operator/bible`);
    await page.waitForSelector('[data-wasm-ready="true"]', { timeout: 30_000 });
    await page.waitForFunction(
      () => document.body.getAttribute("data-view") === "bible",
      { timeout: 5_000 },
    );

    // Click Worship tab
    const worshipButton = page.locator(
      '[data-role="view-toggle"][data-view="worship"]',
    );
    await worshipButton.click();
    await page.waitForFunction(
      () => document.body.getAttribute("data-view") === "worship",
      { timeout: 5_000 },
    );

    // URL should be /ui/operator (no subpath)
    const url = new URL(page.url());
    expect(url.pathname).toBe("/ui/operator");
  });

  test("browser back button returns to previous view and URL", async ({
    page,
  }) => {
    await page.goto(`${app.baseURL}/ui/operator`);
    await page.waitForSelector('body[data-wasm-ready="true"]', {
      timeout: 30_000,
    });

    // Navigate to bible via tab click
    const bibleButton = page.locator(
      '[data-role="view-toggle"][data-view="bible"]',
    );
    await bibleButton.click();
    await page.waitForFunction(
      () => document.body.getAttribute("data-view") === "bible",
      { timeout: 5_000 },
    );
    expect(page.url()).toContain("/ui/operator/bible");

    // Press browser back
    await page.goBack();

    // Should return to worship view
    await page.waitForFunction(
      () => document.body.getAttribute("data-view") === "worship",
      { timeout: 5_000 },
    );
    const url = new URL(page.url());
    expect(url.pathname).toBe("/ui/operator");
  });

  test("/ui/bible redirects to /ui/operator/bible", async ({ page }) => {
    // Navigate to legacy /ui/bible URL
    const response = await page.goto(`${app.baseURL}/ui/bible`);

    // Should end up at /ui/operator/bible after redirect
    expect(page.url()).toContain("/ui/operator/bible");

    // Bible view should be active (WASM loaded)
    await page.waitForSelector('[data-wasm-ready="true"]', { timeout: 30_000 });
    await page.waitForFunction(
      () => document.body.getAttribute("data-view") === "bible",
      { timeout: 5_000 },
    );
  });

  test("direct navigation to /ui/operator opens default worship view", async ({
    page,
  }) => {
    // Clear session storage to ensure no saved view
    await page.goto(`${app.baseURL}/ui/operator`);
    await page.waitForSelector('[data-wasm-ready="true"]', { timeout: 30_000 });
    await page.evaluate(() => sessionStorage.clear());

    // Reload to get fresh state
    await page.goto(`${app.baseURL}/ui/operator`);
    await page.waitForSelector('[data-wasm-ready="true"]', { timeout: 30_000 });

    // Should default to worship view
    await page.waitForFunction(
      () => document.body.getAttribute("data-view") === "worship",
      { timeout: 5_000 },
    );
    const url = new URL(page.url());
    expect(url.pathname).toBe("/ui/operator");
  });

  // -----------------------------------------------------------------------
  // Bug fixes (#219)
  // -----------------------------------------------------------------------

  test("translation selection persists after reload (#219 bug 2)", async ({
    page,
  }) => {
    const consoleMessages: string[] = [];
    page.on("console", (msg) => {
      if (msg.type() === "error" || msg.type() === "warning") {
        if (msg.text().includes("crbug.com/981419")) return;
        consoleMessages.push(`[${msg.type()}] ${msg.text()}`);
      }
    });

    await navigateToBible(page);

    // The button that is not on now, then a reload.
    const main = page.locator('[data-role="console-translation"][data-kind="main"]');
    await expect(main.first()).toBeVisible({ timeout: 10_000 });
    const off = main.and(page.locator('[aria-pressed="false"]')).first();
    const chosen = await off.getAttribute("data-translation");
    expect(chosen).toBeTruthy();
    // The server default is written too; the reload must not cut it off.
    const saved = page.waitForResponse(
      (res) => new URL(res.url()).pathname === "/bible/preferences" && res.request().method() === "PUT",
    );
    await off.click();
    await saved;
    // This browser remembers it (#701) before the reload.
    await expect
      .poll(() => page.evaluate(() => localStorage.getItem("presenter:bibleMainTranslation")))
      .toBe(JSON.stringify(chosen));

    await navigateToBible(page);
    await expect(page.locator('[data-role="bible-console"]')).toHaveAttribute(
      "data-books-translation",
      chosen!,
    );
    await expect(translationButton(page, "main", chosen!)).toHaveAttribute(
      "aria-pressed",
      "true",
    );

    expect(consoleMessages).toEqual([]);
  });

  test("broom button clears bible broadcast (#219 bug 3)", async ({
    page,
  }) => {
    const consoleMessages: string[] = [];
    page.on("console", (msg) => {
      if (msg.type() === "error" || msg.type() === "warning") {
        if (msg.text().includes("crbug.com/981419")) return;
        consoleMessages.push(`[${msg.type()}] ${msg.text()}`);
      }
    });

    await navigateToBible(page);

    const panel = biblePanel(page);

    // Select a book and load verses to create a broadcast
    await selectPassage(page, "jan 1");

    // Trigger the first slide to broadcast it
    const slideCard = page
      .locator('[data-role="slide-card"]')
      .first();
    if ((await slideCard.count()) > 0) {
      await slideCard.click();
      await page.waitForTimeout(1000);
    }

    // Click broom button
    const broomButton = page.locator('[data-role="clear-slide"]');
    await expect(broomButton).toBeVisible({ timeout: 5_000 });
    await broomButton.click();

    // Wait for toast confirmation
    await page.waitForTimeout(500);

    // Verify bible broadcast is cleared via API
    const response = await page.evaluate(async (url) => {
      const resp = await fetch(`${url}/bible/active`);
      return resp.json();
    }, app.baseURL);

    // Endpoint returns null when no broadcast is active
    expect(response).toBeNull();

    expect(consoleMessages).toEqual([]);
  });

  test("bible verse text is not truncated with ellipsis (#219 bug 4)", async ({
    page,
  }) => {
    const consoleMessages: string[] = [];
    page.on("console", (msg) => {
      if (msg.type() === "error" || msg.type() === "warning") {
        if (msg.text().includes("crbug.com/981419")) return;
        consoleMessages.push(`[${msg.type()}] ${msg.text()}`);
      }
    });

    await navigateToBible(page);

    const panel = biblePanel(page);

    // Select a book and load verses
    await selectPassage(page, "jan 1");

    // The whole text is seen, its lines as they are written.
    const slideText = page.locator('[data-role="slide-card"] .slide-main').first();
    {
      const styles = await slideText.evaluate((el) => {
        const cs = window.getComputedStyle(el);
        return {
          whiteSpace: cs.whiteSpace,
          textOverflow: cs.textOverflow,
        };
      });
      expect(styles.whiteSpace).toBe("pre-line");
      expect(styles.textOverflow).not.toBe("ellipsis");
    }

    expect(consoleMessages).toEqual([]);
  });

  test("stage preview is legible when inactive (#219 bug 5)", async ({
    page,
  }) => {
    const consoleMessages: string[] = [];
    page.on("console", (msg) => {
      if (msg.type() === "error" || msg.type() === "warning") {
        if (msg.text().includes("crbug.com/981419")) return;
        consoleMessages.push(`[${msg.type()}] ${msg.text()}`);
      }
    });

    await navigateToBible(page);

    const preview = page.locator('[data-role="stage-status"]');
    if ((await preview.count()) > 0) {
      const opacity = await preview.evaluate((el) => {
        return parseFloat(window.getComputedStyle(el).opacity);
      });
      // Should be full opacity (1.0) — no dimming
      expect(opacity).toBe(1);
    }

    expect(consoleMessages).toEqual([]);
  });

  test("bible edit mode textareas are not too small (#219 bug 6)", async ({
    page,
  }) => {
    const consoleMessages: string[] = [];
    page.on("console", (msg) => {
      if (msg.type() === "error" || msg.type() === "warning") {
        if (msg.text().includes("crbug.com/981419")) return;
        consoleMessages.push(`[${msg.type()}] ${msg.text()}`);
      }
    });

    await navigateToBible(page);

    const panel = biblePanel(page);

    // Load some verses
    await selectPassage(page, "jan 1");

    // Switch to edit mode
    const editButton = page.locator(
      '[data-role="mode-toggle"][data-mode="edit"]',
    );
    await editButton.click();
    await page.waitForTimeout(500);

    // Textareas use field-sizing: content — they auto-size to their text.
    // Main textarea with verses should be taller than an empty one.
    const mainTextarea = page
      .locator('[data-role="slide-main-edit"]')
      .first();
    const transTextarea = page
      .locator('[data-role="slide-translation-edit"]')
      .first();
    {
      const mainHeight = await mainTextarea.evaluate((el) => el.getBoundingClientRect().height);
      // Main textarea with verse text should be at least 30px (visible)
      expect(mainHeight).toBeGreaterThan(30);
      // If translation is empty, it should be smaller than main
      if ((await transTextarea.count()) > 0) {
        const transHeight = await transTextarea.evaluate((el) => el.getBoundingClientRect().height);
        const transValue = await transTextarea.inputValue();
        if (!transValue) {
          expect(transHeight).toBeLessThan(mainHeight);
        }
      }
    }

    // Switch back to live mode
    const liveButton = page.locator(
      '[data-role="mode-toggle"][data-mode="live"]',
    );
    await liveButton.click();

    expect(consoleMessages).toEqual([]);
  });
});

test.describe("Bible workflow fixes (issue #256)", () => {
  test("#875 a toast goes away by itself, and a new one gets its full time", async ({
    page,
  }) => {
    const consoleMessages: string[] = [];
    attachConsoleErrorCollector(page, consoleMessages);
    const names: string[] = [];
    await navigateToBible(page);
    await page.locator('[data-role="bible-tab"][data-tab="prepared"]').click();
    const create = async () => {
      const name = `Toast ${Date.now()}`;
      names.push(name);
      await biblePanel(page).locator('[data-role="presentation-create"]').click();
      await page.locator('[data-role="modal-presentation-name"]').fill(name);
      await page.locator('[data-role="modal-save"]').click();
    };
    const toast = page.locator('[data-role="toast"]');

    await create();
    await expect(toast).toHaveAttribute("data-visible", "true");
    await expect(toast).toHaveAttribute("data-visible", "false");

    // The second toast outlives the moment the first one would have ended.
    await create();
    await expect(toast).toHaveAttribute("data-visible", "true");
    await page.waitForTimeout(2_500);
    await create();
    await expect(toast).toContainText(names[2]);
    await page.waitForTimeout(2_000);
    await expect(toast).toHaveAttribute("data-visible", "true");
    await expect(toast).toHaveAttribute("data-visible", "false");

    const stored: { id: string; name: string }[] = await (
      await page.request.get(`${app.baseURL}/bible/presentations`)
    ).json();
    for (const presentation of stored.filter((p) => names.includes(p.name))) {
      await page.request.delete(`${app.baseURL}/bible/presentations/${presentation.id}`);
    }
    expect(consoleMessages).toEqual([]);
  });
});
