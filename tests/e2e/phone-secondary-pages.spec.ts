import { test, expect, type Page } from "@playwright/test";
import {
  attachConsoleErrorCollector,
  deriveTestConfig,
  startTestServer,
  stopServer,
  type ServerHandle,
} from "./support";

// #850 spec §14: the Bible Tablet and the Stream editor on a phone. The sidebar
// took 2/3 of the width, the header ran off the screen, Clear was 29 px.
test.describe.configure({ timeout: 120_000 });
test.use({ viewport: { width: 390, height: 844 }, hasTouch: true });

let serverHandle: ServerHandle | undefined;
let baseURL: string;

test.beforeAll(async ({}, testInfo) => {
  const config = deriveTestConfig(testInfo);
  baseURL = config.baseURL;
  serverHandle = await startTestServer(config.port, config.dbUrl, config.oscPort);
});

test.afterAll(async () => {
  await stopServer(serverHandle);
  serverHandle = undefined;
});

/** The right edge of every visible control under `selector`, past the viewport. */
function offScreen(page: Page, selector: string) {
  return page.evaluate((sel) => {
    return [...document.querySelectorAll<HTMLElement>(`${sel} button, ${sel} input, ${sel} select`)]
      .filter((el) => el.getClientRects().length > 0)
      .filter((el) => el.getBoundingClientRect().right > window.innerWidth + 0.5)
      .map((el) => el.dataset.role ?? el.tagName);
  }, selector);
}

/** Visible buttons, selects and text fields under 44 px high. Checkboxes have their own rule. */
function smallTargets(page: Page, selector: string) {
  return page.evaluate((sel) => {
    const own = ["checkbox", "radio", "range", "color", "file", "hidden"];
    return [...document.querySelectorAll<HTMLElement>(`${sel} button, ${sel} select, ${sel} input, ${sel} a`)]
      .filter((el) => el.getClientRects().length > 0)
      .filter((el) => !(el instanceof HTMLInputElement && own.includes(el.type)))
      .filter((el) => el.getBoundingClientRect().height < 43.5)
      .map((el) => `${el.dataset.role ?? el.tagName} ${el.getBoundingClientRect().height.toFixed(0)}`);
  }, selector);
}

test("the Bible Tablet on a phone: the list takes the screen, a pick opens the slides, Back returns", async ({
  page,
  request,
}) => {
  const errors: string[] = [];
  attachConsoleErrorCollector(page, errors);
  const name = `Telefón ${Date.now()}`;
  const created = await request.post(new URL("/bible/presentations", baseURL).toString(), {
    data: { name },
  });
  expect(created.ok()).toBeTruthy();

  await page.goto(new URL("/ui/tablet", baseURL).toString());
  await page.waitForSelector('body[data-wasm-ready="true"]');
  await expect(page.locator('[data-role="presentation-list"]')).toContainText(name);

  const sidebar = page.locator(".tablet-sidebar");
  expect((await sidebar.boundingBox())!.width).toBe(390);
  expect(await offScreen(page, ".tablet-header")).toEqual([]);
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(390);
  expect(await smallTargets(page, "body.tablet")).toEqual([]);
  // The close button sits above the list, not on its first row.
  const close = (await page.locator('[data-role="sidebar-close"]').boundingBox())!;
  const firstRow = (await page.locator('[data-role="presentation-button"]').first().boundingBox())!;
  expect(close.y + close.height).toBeLessThanOrEqual(firstRow.y);

  await page.locator('[data-role="presentation-button"]', { hasText: name }).click();
  await expect
    .poll(async () => (await page.locator(".tablet-main").boundingBox())!.width)
    .toBe(390);
  const back = page.locator('[data-role="sidebar-toggle"]');
  await expect(back).toBeVisible();
  expect(await smallTargets(page, "body.tablet")).toEqual([]);

  await back.click();
  await expect.poll(async () => (await sidebar.boundingBox())!.width).toBe(390);
  expect(errors).toEqual([]);
});

test("a tablet held wide keeps its sidebar next to the slides", async ({ page }) => {
  const errors: string[] = [];
  attachConsoleErrorCollector(page, errors);
  await page.setViewportSize({ width: 1024, height: 768 });
  await page.goto(new URL("/ui/tablet", baseURL).toString());
  await page.waitForSelector('body[data-wasm-ready="true"]');
  expect((await page.locator(".tablet-sidebar").boundingBox())!.width).toBe(260);
  expect((await page.locator(".tablet-main").boundingBox())!.width).toBe(764);
  expect(errors).toEqual([]);
});

test("the Stream editor on a phone: 44 px targets and checkboxes a finger can hit", async ({ page }) => {
  const errors: string[] = [];
  attachConsoleErrorCollector(page, errors);
  // A fresh database has no scenes: without them the cards are not under test.
  const stamp = Date.now();
  for (const kind of ["base", "overlay"]) {
    const scene = await page.request.post(new URL("/stream/api/outputs/stream/scenes", baseURL).toString(), {
      data: { name: `Telefón ${kind} ${stamp}`, kind },
    });
    expect(scene.ok()).toBeTruthy();
  }
  await page.goto(new URL("/ui/stream", baseURL).toString());
  await page.waitForSelector('body[data-wasm-ready="true"]');
  await expect(page.locator('[data-role="stream-output-select"]')).toBeVisible();
  await expect(page.locator('[data-role="stream-scene"]')).toHaveCount(2);

  // A card takes the width of its list: no empty third of the screen beside it.
  const narrowCards = await page.evaluate(() =>
    [...document.querySelectorAll<HTMLElement>('[data-role="stream-scene"]')]
      .map((el) => ({
        card: el.getBoundingClientRect().width,
        list: el.parentElement!.getBoundingClientRect().width,
      }))
      .filter((w) => w.card < w.list - 0.5),
  );
  expect(narrowCards).toEqual([]);
  expect(await smallTargets(page, "body")).toEqual([]);
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(390);

  const boxes = await page.evaluate(() =>
    [...document.querySelectorAll<HTMLInputElement>('input[type="checkbox"]')]
      .filter((el) => el.getClientRects().length > 0)
      .map((el) => {
        const box = el.getBoundingClientRect();
        const label = el.closest("label")?.getBoundingClientRect();
        return { w: box.width, labelH: label?.height ?? 0 };
      }),
  );
  expect(boxes.length).toBeGreaterThan(0);
  expect(boxes.filter((b) => b.w < 20 || b.labelH < 43.5)).toEqual([]);
  expect(errors).toEqual([]);
});

/** Can a finger bring the whole control into the part of the page over a phone's tabs? */
async function isReachable(page: Page, role: string): Promise<boolean> {
  const control = page.locator(`[data-role="${role}"]`);
  await control.scrollIntoViewIfNeeded();
  // A script scrolls also a box that cuts what sticks out; a finger does not.
  const byScriptOnly = await control.evaluate((el) => {
    for (let box = el.parentElement; box; box = box.parentElement) {
      if (box.scrollTop > 0 && !/auto|scroll/.test(getComputedStyle(box).overflowY)) return true;
    }
    return false;
  });
  const box = (await control.boundingBox())!;
  const main = (await page.locator(".operator__main").boundingBox())!;
  return !byScriptOnly && box.y >= main.y - 0.5 && box.y + box.height <= main.y + main.height + 0.5;
}

for (const size of [
  { width: 844, height: 390 },
  { width: 390, height: 844 },
  { width: 320, height: 568 },
]) {
  test(`AI at ${size.width}×${size.height}: its settings and the field for a message are both reached`, async ({
    page,
  }) => {
    const errors: string[] = [];
    attachConsoleErrorCollector(page, errors);
    await page.setViewportSize(size);
    await page.goto(new URL("/ui/operator/ai", baseURL).toString());
    await page.waitForSelector('body[data-wasm-ready="true"]', { state: "attached" });
    await page.locator('[data-role="ai-settings-toggle"]').click();
    await expect(page.locator('[data-role="ai-save-settings"]')).toBeVisible();

    for (const role of ["ai-save-settings", "ai-input", "ai-send"]) {
      expect(await isReachable(page, role), role).toBe(true);
    }
    // The page itself has not moved: its bar is where it was.
    expect(await page.evaluate(() => document.querySelector(".bar")!.getBoundingClientRect().top)).toBe(0);

    // What takes the talk away stands away from the key beside it.
    const box = async (role: string) => (await page.locator(`[data-role="${role}"]`).boundingBox())!;
    const [status, clear, settings] = [await box("ai-connection"), await box("ai-clear"), await box("ai-settings-toggle")];
    if (size.width > 390) {
      expect(clear.x - (status.x + status.width)).toBeGreaterThan(100);
    }
    expect(settings.width).toBeGreaterThanOrEqual(43.5);
    expect(settings.x + settings.width).toBeLessThanOrEqual(size.width);
    expect(await smallTargets(page, ".talk")).toEqual([]);
    expect(errors).toEqual([]);
  });
}

test("AI on a phone on its side: what was asked ends where the answer does", async ({ page }) => {
  const errors: string[] = [];
  attachConsoleErrorCollector(page, errors);
  await page.setViewportSize({ width: 844, height: 390 });
  await page.route("**/ai/conversation?*", (route) =>
    route.fulfill({
      json: {
        messages: [
          { role: "user", content: "Priprav verše o viere", actions: [] },
          { role: "assistant", content: "Hotovo.", actions: [] },
        ],
      },
    }),
  );
  await page.goto(new URL("/ui/operator/ai", baseURL).toString());
  await page.waitForSelector('body[data-wasm-ready="true"]', { state: "attached" });
  const right = async (speaker: string) => {
    const box = (await page.locator(`[data-role="ai-message"][data-message-role="${speaker}"]`).boundingBox())!;
    return box.x + box.width;
  };
  expect(Math.abs((await right("user")) - (await right("assistant")))).toBeLessThanOrEqual(1);
  expect(errors).toEqual([]);
});

test("AI says that it is looking until it knows whether it is connected", async ({ page }) => {
  const errors: string[] = [];
  attachConsoleErrorCollector(page, errors);
  let answer = () => {};
  const asked = new Promise<void>((resolve) => (answer = resolve));
  await page.route("**/ai/status", async (route) => {
    await asked;
    await route.fulfill({ json: { connected: true, error: null, modelValid: true } });
  });
  await page.goto(new URL("/ui/operator/ai", baseURL).toString());
  await page.waitForSelector('body[data-wasm-ready="true"]', { state: "attached" });
  const status = page.locator('[data-role="ai-connection"]');
  await expect(status).toHaveText("Overujem…");
  answer();
  await expect(status).toHaveText("Pripojený");
  expect(errors).toEqual([]);
});

for (const path of ["/ui/settings", "/ui/operator/settings"]) {
  for (const size of [
    { width: 844, height: 390 },
    { width: 390, height: 844 },
  ]) {
    test(`${path} at ${size.width}×${size.height}: every control can be hit by a finger`, async ({ page }) => {
      const errors: string[] = [];
      attachConsoleErrorCollector(page, errors);
      await page.setViewportSize(size);
      await page.goto(new URL(path, baseURL).toString());
      await page.waitForSelector('body[data-wasm-ready="true"]', { state: "attached" });
      await expect(page.locator('[data-role="feature-companion-form"]')).toBeVisible();
      // The way back is a line of text: what a finger hits is higher than it.
      const small = await smallTargets(page, ".settings-layout");
      expect(small.filter((one) => !one.startsWith("settings-home"))).toEqual([]);
      const home = page.locator('[data-role="settings-home"]');
      if ((await home.count()) > 0) {
        const hit = await home.evaluate((link) => {
          const { left, right, top, bottom } = link.getBoundingClientRect();
          const [x, y] = [(left + right) / 2, (top + bottom) / 2];
          let rows = 0;
          for (let at = Math.max(0, y - 40); at < y + 40; at += 1) {
            if (document.elementFromPoint(x, at) === link) rows += 1;
          }
          return rows;
        });
        expect(hit).toBeGreaterThanOrEqual(40);
      }
      const lowTicks = await page.evaluate(() =>
        [...document.querySelectorAll<HTMLElement>(".settings-layout label")]
          .filter((label) => label.querySelector('input[type="checkbox"]') && label.getClientRects().length > 0)
          .filter((label) => label.getBoundingClientRect().height < 43.5)
          .map((label) => label.textContent),
      );
      expect(lowTicks).toEqual([]);
      expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(size.width);
      expect(errors).toEqual([]);
    });
  }
}

test("the settings alone: what gets the focus is not under the page's head", async ({ page }) => {
  const errors: string[] = [];
  attachConsoleErrorCollector(page, errors);
  await page.goto(new URL("/ui/settings", baseURL).toString());
  await page.waitForSelector('body[data-wasm-ready="true"]', { state: "attached" });
  await expect(page.locator('[data-role="feature-companion-form"]')).toBeVisible();
  await page.evaluate(() => {
    const layout = document.querySelector(".settings-layout")!;
    layout.scrollTop = layout.scrollHeight;
    const all = [...layout.querySelectorAll<HTMLElement>("main button, main input, main select")];
    all.filter((one) => one.getClientRects().length > 0 && !one.matches(":disabled")).pop()!.focus();
  });
  const covered: string[] = [];
  for (let step = 0; step < 40; step += 1) {
    const at = await page.evaluate(() => {
      const one = document.activeElement as HTMLElement;
      if (!one.closest("main")) return null;
      const head = document.querySelector(".settings__header")!.getBoundingClientRect();
      return { role: one.dataset.role ?? one.id, over: one.getBoundingClientRect().top - head.bottom };
    });
    if (at === null) break;
    if (at.over < 0) covered.push(`${at.role} ${at.over.toFixed(0)}`);
    await page.keyboard.press("Shift+Tab");
  }
  expect(covered).toEqual([]);
  expect(errors).toEqual([]);
});
