import { test, expect, type WebSocketRoute } from "@playwright/test";
import { useTestServer } from "./support";

test.describe.configure({ timeout: 180_000 });

const app = useTestServer();

test("tablet network indicator renders LAN for direct fetch", async ({
  page,
  request,
}) => {
  const consoleMessages: string[] = [];
  page.on("console", (msg) => {
    if (msg.type() === "error" || msg.type() === "warning") {
      consoleMessages.push(`[${msg.type()}] ${msg.text()}`);
    }
  });

  // Wait for server readiness
  await expect(async () => {
    const response = await request.get(
      new URL("/healthz", app.baseURL).toString(),
      { timeout: 120_000 },
    );
    expect(response.ok()).toBeTruthy();
  }).toPass({ timeout: 180_000 });

  await page.goto(new URL("/ui/tablet", app.baseURL).toString());
  await page.waitForSelector('body[data-wasm-ready="true"]', {
    timeout: 30_000,
  });

  // Network indicator pill should be visible with "LAN" text.
  // Test server has no CF headers and client is loopback → local (private-range fallback).
  const indicator = page.locator('[data-role="network-indicator"]');
  await expect(indicator).toBeVisible({ timeout: 10_000 });
  await expect(indicator).toHaveText("LAN");

  // Info button opens the info popover.
  const infoBtn = page.locator('[data-role="info-button"]');
  await expect(infoBtn).toBeVisible({ timeout: 5_000 });
  await infoBtn.click();

  const popover = page.locator('[data-role="info-popover"]');
  await expect(popover).toBeVisible({ timeout: 5_000 });
  await expect(popover).toContainText("Verzia");
  await expect(popover).toContainText("Adresa");
  await expect(popover).toContainText("Sieť");
  await expect(popover).toContainText("LAN");

  // #1121: the running server's version and channel, as on every other page.
  const health = (await (
    await request.get(new URL("/healthz", app.baseURL).toString())
  ).json()) as { version: string; channel: string };
  const suffix = health.channel === "release" ? "" : ` (${health.channel})`;
  await expect(popover.locator("dd").first()).toHaveText(
    `v${health.version}${suffix}`,
  );

  // Must have zero console errors/warnings throughout.
  expect(consoleMessages).toEqual([]);
});

test("the tablet says that it has no line to the server, and takes it back", async ({ page }) => {
  let isGone = false;
  const lines: WebSocketRoute[] = [];
  await page.routeWebSocket(/\/live\/ws/, (line) => {
    if (isGone) {
      void line.close();
      return;
    }
    line.connectToServer();
    lines.push(line);
  });
  await page.goto(new URL("/ui/tablet", app.baseURL).toString());
  const mark = page.locator('[data-role="network-indicator"]');
  await expect(mark).toHaveText("LAN");

  isGone = true;
  await lines[0].close();
  // Its next try is not told at once: a short gap is no loss (12 s, `live/line.rs`).
  await expect(mark).toHaveText("bez spojenia", { timeout: 30_000 });
  await expect(mark).toHaveAttribute("data-way", "lost");

  isGone = false;
  await expect(mark).toHaveText("LAN", { timeout: 20_000 });
});
