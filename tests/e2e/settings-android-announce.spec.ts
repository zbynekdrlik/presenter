import { test, expect, type APIRequestContext, type Page } from '@playwright/test';
import { randomUUID } from 'node:crypto';
import { networkInterfaces } from 'node:os';
import WebSocket from 'ws';
import {
  deriveTestConfig,
  refreshDevData,
  startTestServer,
  stopServer,
  type ServerHandle,
} from './support';

// #1062: a stage TV announces itself. Its page connects to /live/ws with its
// persistent client id; the server learns the TV's real address from the
// socket. A display bound to an Android row that comes back from a NEW
// address moves the row's host by itself, and Settings → Android shows where
// it last announced from.
//
// Only a DIRECT LAN peer may move a row (a loopback peer is the tunnel, whose
// address is a client-supplied header). So the test talks to the server over
// two of this machine's own non-loopback addresses (the server listens on
// 0.0.0.0): the real stage page in the browser connects over the first, the
// "same TV after DHCP gave it a new lease" over the second (a node socket
// whose source address is the second one).

let serverHandle: ServerHandle | undefined;
let baseURL: string;

test.describe.configure({ timeout: 120_000 });

test.beforeAll(async ({}, testInfo) => {
  const config = deriveTestConfig(testInfo);
  baseURL = config.baseURL;
  await refreshDevData(config.dbUrl);
  serverHandle = await startTestServer(config.port, config.dbUrl, config.oscPort);
});

test.afterAll(async () => {
  await stopServer(serverHandle);
  serverHandle = undefined;
});

type DisplayDto = {
  id: string;
  host: string;
  deviceBound: boolean;
  announcedHost: string | null;
  announcedAt: string | null;
};

/** Two distinct non-loopback IPv4 addresses of this machine. */
function lanAddresses(): string[] {
  const found = new Set<string>();
  for (const list of Object.values(networkInterfaces())) {
    for (const nic of list ?? []) {
      if (nic.family === 'IPv4' && !nic.internal && !nic.address.startsWith('169.254.')) {
        found.add(nic.address);
      }
    }
  }
  return [...found];
}

function urlOn(address: string, path: string): string {
  const url = new URL(path, baseURL);
  url.hostname = address;
  return url.toString();
}

async function display(request: APIRequestContext, id: string): Promise<DisplayDto | undefined> {
  const response = await request.get(new URL('/integrations/android-stage/displays', baseURL).toString());
  expect(response.ok()).toBeTruthy();
  return ((await response.json()) as DisplayDto[]).find((d) => d.id === id);
}

async function connectedIds(request: APIRequestContext): Promise<string[]> {
  const response = await request.get(new URL('/stage/connections', baseURL).toString());
  expect(response.ok()).toBeTruthy();
  const body = (await response.json()) as Array<{ id: string; status: string }>;
  return body.filter((c) => c.status !== 'disconnected').map((c) => c.id);
}

/** A stage page announcing `clientId` from this machine's `address`. */
async function stageSocket(clientId: string, address: string): Promise<WebSocket> {
  const url = new URL(urlOn(address, '/live/ws'));
  url.protocol = url.protocol.replace('http', 'ws');
  const socket = new WebSocket(url.toString(), { localAddress: address });
  await new Promise<void>((resolve, reject) => {
    socket.once('open', () => resolve());
    socket.once('error', reject);
  });
  socket.send(
    JSON.stringify({ type: 'stage_presence', client_id: clientId, layout_code: 'worship-snv' }),
  );
  return socket;
}

async function closeSocket(socket: WebSocket) {
  await new Promise<void>((resolve) => {
    socket.once('close', () => resolve());
    socket.close();
  });
}

function collectConsole(page: Page, into: string[]) {
  page.on('console', (msg) => {
    if (msg.type() === 'error' || msg.type() === 'warning') {
      into.push(`[${msg.type()}] ${msg.text()}`);
    }
  });
}

test('a bound stage display that comes back from a new address moves its Android row', async ({
  page,
  context,
}) => {
  const consoleMessages: string[] = [];
  collectConsole(page, consoleMessages);

  const addresses = lanAddresses();
  expect(addresses.length, `two non-loopback IPv4 addresses on this machine: ${addresses}`).toBeGreaterThanOrEqual(2);
  const [oldAddress, newAddress] = addresses;

  const created = await page.request.post(
    new URL('/integrations/android-stage/displays', baseURL).toString(),
    { data: { label: `Announce ${Date.now()}`, host: oldAddress, port: 5555, isEnabled: false } },
  );
  expect(created.ok()).toBeTruthy();
  const { id } = (await created.json()) as { id: string };

  // The TV: a real stage page, connecting from the row's own address, binds it.
  const stage = await context.newPage();
  collectConsole(stage, consoleMessages);
  await stage.goto(urlOn(oldAddress, '/stage'));
  await stage.waitForSelector('body[data-wasm-ready="true"]', { timeout: 30_000 });
  const tv = await stage.evaluate(
    () => (window as unknown as { __presenterStageClientId: string }).__presenterStageClientId,
  );
  expect(tv).toMatch(/^[0-9a-f-]{36}$/);
  await expect.poll(async () => (await display(page.request, id))?.announcedHost).toBe(oldAddress);
  expect((await display(page.request, id))?.deviceBound).toBe(true);

  // A foreign page from the other address moves nothing. The announcements
  // are applied one at a time, so a later announcement of the TV itself
  // (a second socket from its own address: only "seen", a new announcedAt)
  // proves the intruder's was handled before the row is read.
  const beforeIntruder = (await display(page.request, id))?.announcedAt;
  const intruderId = randomUUID();
  const intruder = await stageSocket(intruderId, newAddress);
  await expect.poll(async () => connectedIds(page.request)).toContain(intruderId);
  const barrier = await stageSocket(tv, oldAddress);
  await expect
    .poll(async () => (await display(page.request, id))?.announcedAt)
    .not.toBe(beforeIntruder);
  const afterIntruder = await display(page.request, id);
  expect(afterIntruder?.host).toBe(oldAddress);
  expect(afterIntruder?.announcedHost).toBe(oldAddress);
  expect(afterIntruder?.deviceBound).toBe(true);
  await closeSocket(intruder);
  await closeSocket(barrier);

  await page.goto(new URL('/ui/settings', baseURL).toString());
  await page.waitForSelector('body[data-wasm-ready="true"]', { timeout: 30_000 });
  const row = page.locator(`[data-role="android-display-list"] li[data-id="${id}"]`);
  await expect(row).toContainText(oldAddress);
  await expect(row.locator('[data-role="android-announced"]')).toContainText(
    `naposledy ohlásená z ${oldAddress}`,
  );

  // The router gives the TV a new address: it comes back and announces itself.
  await stage.close();
  const moved = await stageSocket(tv, newAddress);
  await expect.poll(async () => (await display(page.request, id))?.host).toBe(newAddress);

  // Settings shows the new address without a reload (the list's poll).
  await expect(row).toContainText(newAddress);
  await expect(row.locator('[data-role="android-announced"]')).toContainText(
    `naposledy ohlásená z ${newAddress}`,
  );
  expect((await display(page.request, id))?.deviceBound).toBe(true);

  // Audited as the display's own change, never an operator's: the binding + the move.
  const audit = await page.request.get(
    new URL(`/integrations/audit?table=android_stage_display&settingId=${id}`, baseURL).toString(),
  );
  expect(audit.ok()).toBeTruthy();
  const entries = (await audit.json()) as Array<{ source: string; actor: string }>;
  const announced = entries.filter((e) => e.source === 'display_announce');
  expect(announced).toHaveLength(2);
  expect(announced.every((e) => e.actor === `display:${tv}`)).toBe(true);

  await closeSocket(moved);
  expect(consoleMessages).toEqual([]);
});
