import { test, expect, type Page, type TestInfo } from "@playwright/test";
import {
  attachConsoleErrorCollector,
  deriveTestConfig,
  refreshDevData,
  startTestServer,
  stopServer,
  type ServerHandle,
} from "./support";
import { MICS } from "./test-mics";

// #933 — Settings → "Počúvanie" when Presenter's Dante device does not run. The box
// names an interface it does not have: dlink itself refuses to start (the start path
// is the real one, only the network interface is missing), the device's line says why
// and that it retries, and the microphones are there, waiting. The box names no
// interface at all (dev, CI): there are no microphones and nothing to record.

const IFACE = "e2e-no-dante";

let serverHandle: ServerHandle | undefined;

test.describe.configure({ timeout: 120_000 });

test.beforeAll(async ({}, testInfo) => {
  await refreshDevData(deriveTestConfig(testInfo).dbUrl);
});

test.afterEach(async () => {
  await stopServer(serverHandle);
  serverHandle = undefined;
});

/** Settings of a server whose Dante interface is `iface` ("" = none named). */
async function openSettings(page: Page, testInfo: TestInfo, iface: string): Promise<string> {
  const config = deriveTestConfig(testInfo);
  process.env.PRESENTER_LISTEN_DANTE_IFACE = iface;
  try {
    serverHandle = await startTestServer(config.port, config.dbUrl, config.oscPort);
  } finally {
    delete process.env.PRESENTER_LISTEN_DANTE_IFACE;
  }
  await page.goto(new URL("/ui/settings", config.baseURL).toString());
  await page.waitForSelector('body[data-wasm-ready="true"]', { timeout: 30_000 });
  return config.baseURL;
}

test("a device that cannot start says why and its microphones wait", async ({ page }, testInfo) => {
  const errors: string[] = [];
  attachConsoleErrorCollector(page, errors);
  const baseURL = await openSettings(page, testInfo, IFACE);
  const card = page.locator('[data-role="listen-card"]');
  const device = card.locator('[data-role="listen-dante"]');
  await expect(device).toContainText("zariadenie presenter-listen nebeží — skúšam znova.");
  await expect(device).toContainText("zariadenie Dante sa nedá spustiť");
  const states = card.locator('[data-role="listen-mic"] [data-role="listen-state"]');
  await expect(states).toHaveText(MICS.map(() => "čaká na zvuk"));
  const status = await (await page.request.get(new URL("/listen/status", baseURL).toString())).json();
  expect(status.dante).toMatchObject({ state: "retrying", device: "presenter-listen", interface: IFACE });
  expect(status.mics.map((mic: { channel: string }) => mic.channel)).toEqual(["mic 1", "mic 2", "mic 3", "mic 4"]);
  expect(errors).toEqual([]);
});

test("a box that names no Dante interface has no microphones and nothing to record", async ({ page }, testInfo) => {
  const errors: string[] = [];
  attachConsoleErrorCollector(page, errors);
  const baseURL = await openSettings(page, testInfo, "");
  const card = page.locator('[data-role="listen-card"]');
  await expect(card.locator('[data-role="listen-dante"]')).toContainText("PRESENTER_LISTEN_DANTE_IFACE");
  await expect(card.locator('[data-role="listen-count"]')).toHaveText("0");
  await expect(card.locator('[data-role="listen-mics"]')).toHaveCount(0);
  await expect(card.locator('[data-role="listen-recorder-state"]')).toContainText("nemá žiadne mikrofóny");
  await expect(card.locator('[data-role="listen-recorder-toggle"]')).toBeDisabled();
  const status = await (await page.request.get(new URL("/listen/status", baseURL).toString())).json();
  expect(status.dante.state).toBe("no_interface");
  expect(status.mics).toEqual([]);
  expect(errors).toEqual([]);
});
