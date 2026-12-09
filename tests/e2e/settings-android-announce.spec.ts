import { test, expect, type APIRequestContext } from '@playwright/test';
import { randomUUID } from 'node:crypto';
import WebSocket from 'ws';
import {
  deriveTestConfig,
  refreshDevData,
  startTestServer,
  stopServer,
  type ServerHandle,
} from './support';

// #1062: a stage TV announces itself. Its page connects to /live/ws with its
// persistent client id; the server learns the TV's real address. A display
// bound to an Android row that comes back from a NEW address moves the row's
// host by itself, and Settings → Android shows where it last announced from.
//
// The test server listens on loopback, and from a loopback peer the server
// takes the client address from X-Forwarded-For (#793) — so a node WebSocket
// client with that header plays a TV on another address.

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
  label: string;
  host: string;
  deviceBound: boolean;
  announcedHost: string | null;
  announcedAt: string | null;
};

async function listDisplays(request: APIRequestContext): Promise<DisplayDto[]> {
  const response = await request.get(new URL('/integrations/android-stage/displays', baseURL).toString());
  expect(response.ok()).toBeTruthy();
  return (await response.json()) as DisplayDto[];
}

async function display(request: APIRequestContext, id: string): Promise<DisplayDto | undefined> {
  return (await listDisplays(request)).find((d) => d.id === id);
}

/** A stage page announcing itself from `address`; resolves once the socket is open. */
async function stageClient(clientId: string, address: string): Promise<WebSocket> {
  const url = new URL('/live/ws', baseURL);
  url.protocol = url.protocol.replace('http', 'ws');
  const socket = new WebSocket(url.toString(), { headers: { 'X-Forwarded-For': address } });
  await new Promise<void>((resolve, reject) => {
    socket.once('open', () => resolve());
    socket.once('error', reject);
  });
  socket.send(
    JSON.stringify({ type: 'stage_presence', client_id: clientId, layout_code: 'worship-snv' }),
  );
  return socket;
}

async function closeClient(socket: WebSocket) {
  await new Promise<void>((resolve) => {
    socket.once('close', () => resolve());
    socket.close();
  });
}

test('a bound stage display that comes back from a new address moves its Android row', async ({
  page,
}) => {
  const consoleMessages: string[] = [];
  page.on('console', (msg) => {
    if (msg.type() === 'error' || msg.type() === 'warning') {
      consoleMessages.push(`[${msg.type()}] ${msg.text()}`);
    }
  });

  const oldAddress = '10.250.62.11';
  const newAddress = '10.250.62.12';
  const created = await page.request.post(
    new URL('/integrations/android-stage/displays', baseURL).toString(),
    { data: { label: `Announce ${Date.now()}`, host: oldAddress, port: 5555, isEnabled: false } },
  );
  expect(created.ok()).toBeTruthy();
  const { id } = (await created.json()) as { id: string };
  const tv = randomUUID();

  // First connection from the row's own address binds the TV to the row.
  const first = await stageClient(tv, oldAddress);
  await expect
    .poll(async () => (await display(page.request, id))?.announcedHost)
    .toBe(oldAddress);
  const bound = await display(page.request, id);
  expect(bound?.deviceBound).toBe(true);
  expect(bound?.host).toBe(oldAddress);

  // A foreign page from another address moves nothing.
  const intruder = await stageClient(randomUUID(), '10.250.62.40');

  await page.goto(new URL('/ui/settings', baseURL).toString());
  await page.waitForSelector('body[data-wasm-ready="true"]', { timeout: 30_000 });
  const row = page.locator(`[data-role="android-display-list"] li[data-id="${id}"]`);
  await expect(row).toContainText(oldAddress);
  await expect(row.locator('[data-role="android-announced"]')).toContainText(
    `naposledy ohlásená z ${oldAddress}`,
  );

  // The router gives the TV a new address: it reconnects and announces itself.
  await closeClient(first);
  const moved = await stageClient(tv, newAddress);
  await expect
    .poll(async () => (await display(page.request, id))?.host)
    .toBe(newAddress);

  // Settings shows the new address without a reload (the list's poll).
  await expect(row).toContainText(newAddress);
  await expect(row.locator('[data-role="android-announced"]')).toContainText(
    `naposledy ohlásená z ${newAddress}`,
  );
  expect((await display(page.request, id))?.deviceBound).toBe(true);

  // The change is audited as the display's own, not an operator's.
  const audit = await page.request.get(
    new URL(`/integrations/audit?table=android_stage_display&settingId=${id}`, baseURL).toString(),
  );
  expect(audit.ok()).toBeTruthy();
  const entries = (await audit.json()) as Array<{ source: string; actor: string }>;
  const announced = entries.filter((e) => e.source === 'display_announce');
  // One for the binding, one for the move.
  expect(announced).toHaveLength(2);
  expect(announced.every((e) => e.actor === `display:${tv}`)).toBe(true);

  await closeClient(moved);
  await closeClient(intruder);
  expect(consoleMessages).toEqual([]);
});
