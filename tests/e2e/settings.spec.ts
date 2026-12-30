import { test, expect, type Page } from '@playwright/test';
import {
  answer,
  assertVersionLabel,
  deriveTestConfig,
  refreshDevData,
  startTestServer,
  startMockResolume,
  stopServer,
  type MockResolumeHandle,
  type ServerHandle,
} from './support';

let serverHandle: ServerHandle | undefined;
let baseURL: string;
let mockResolume: MockResolumeHandle | undefined;

// #819: there is no permanent add/edit form any more. "+ Add …" opens the inline
// editor at the top of the list and a row's Edit opens it IN that row; one editor per
// card at a time, so the field data-roles below stay unique on the page.
const selectors = {
  addButton: '[data-role="host-add"]',
  editor: '[data-role="host-editor"]',
  labelInput: '[data-role="host-label"]',
  hostInput: '[data-role="host-host"]',
  portInput: '[data-role="host-port"]',
  enabledCheckbox: '[data-role="host-enabled"]',
  submitButton: '[data-role="host-submit"]',
  toast: '[data-role="toast"]',
  list: '[data-role="resolume-host-list"]',
  companionToggle: '[data-role="feature-companion-toggle"]',
  companionStatus: '[data-role="feature-status"]',
  companionPort: '[data-role="feature-companion-port"]',
  companionSubmit: '[data-role="feature-submit"]',
  androidAdd: '[data-role="android-add"]',
  androidEditor: '[data-role="android-editor"]',
  androidLabel: '[data-role="android-label"]',
  androidHost: '[data-role="android-host"]',
  androidPort: '[data-role="android-port"]',
  androidEnabled: '[data-role="android-enabled"]',
  androidSubmit: '[data-role="android-submit"]',
  androidList: '[data-role="android-display-list"]',
};

/** Open the "+ Add connection" editor at the top of the Resolume list. */
async function openResolumeAdd(page: Page) {
  await page.click(selectors.addButton);
  await expect(page.locator(`[data-role="host-new-item"] ${selectors.editor}`)).toBeVisible();
}

/** Open the "+ Add display" editor at the top of the Android list. */
async function openAndroidAdd(page: Page) {
  await page.click(selectors.androidAdd);
  await expect(
    page.locator(`[data-role="android-new-item"] ${selectors.androidEditor}`),
  ).toBeVisible();
}

test.describe.configure({ timeout: 180_000 });

test.beforeAll(async ({}, testInfo) => {
  const config = deriveTestConfig(testInfo);
  baseURL = config.baseURL;
  await refreshDevData(config.dbUrl);
  serverHandle = await startTestServer(config.port, config.dbUrl, config.oscPort);
  mockResolume = await startMockResolume();
});

test.afterAll(async () => {
  await stopServer(serverHandle);
  serverHandle = undefined;
  if (mockResolume) {
    await mockResolume.close();
    mockResolume = undefined;
  }
});

async function waitForToast(page: Page, expected: string | RegExp) {
  const toast = page.locator(selectors.toast);
  await expect(toast).toHaveAttribute('data-visible', 'true', { timeout: 20_000 });
  await expect(toast).toHaveText(expected);
  await expect(toast).toHaveAttribute('data-visible', 'false');
}

async function getHostsViaApi(page: Page) {
  const response = await page.request.get(new URL('/integrations/resolume/hosts', baseURL).toString(), {
    timeout: 60_000,
  });
  expect(response.ok()).toBeTruthy();
  return (await response.json()) as Array<{
    id: string;
    label: string;
    host: string;
    status: { state: string; consecutiveFailures?: number };
  }>;
}

async function getAndroidDisplaysViaApi(page: Page) {
  const response = await page.request.get(
    new URL('/integrations/android-stage/displays', baseURL).toString(),
    { timeout: 60_000 }
  );
  expect(response.ok()).toBeTruthy();
  return (await response.json()) as Array<{
    id: string;
    label: string;
    host: string;
    port: number;
    launchComponent: string;
    launch_component?: string;
    isEnabled?: boolean;
    is_enabled?: boolean;
  }>;
}

async function getFeatureFlags() {
  const response = await fetch(new URL('/settings/features', baseURL).toString(), {
    headers: { Accept: 'application/json' },
  });
  expect(response.ok).toBeTruthy();
  return (await response.json()) as {
    companionEnabled?: boolean;
    companionPort?: number;
  };
}

test('resolume settings CRUD with status feedback', async ({ page }) => {
  const testLabel = `Resolume Arena ${Date.now()}`;
  await page.goto(new URL('/ui/settings', baseURL).toString());
  // Settings is now a Leptos WASM page (#347) — wait for the bundle to mount
  // before interacting, like every other WASM surface's E2E.
  await page.waitForSelector('body[data-wasm-ready="true"]', { timeout: 30_000 });
  await page.waitForLoadState('networkidle');

  await expect(page.locator('[data-role="osc-port"]')).toHaveCount(1);
  await expect(page.locator('[data-role="ableset-form"] [data-role="osc-port"]').first()).toHaveValue(/\d+/);

  const abletonToggle = page.locator('[data-role="ableset-enabled"]');
  await abletonToggle.check();
  await page.click('[data-role="ableset-submit"]');
  await waitForToast(page, 'Nastavenia Abletonu sú uložené.');
  await expect(page.locator('[data-role="ableset-status-indicator"]').first()).toHaveAttribute('data-state', /(enabled|tracking)/);

  // Nobody says how AbleSet and the notes are: the card says so, and shows no old
  // state for a true one.
  const states = ['ableset', 'osc'].map((name) => page.locator(`[data-role="${name}-status-indicator"]`));
  const status = /\/integrations\/(ableset|osc)\/status$/;
  await page.route(status, (route) => route.fulfill({ contentType: 'application/json', body: 'no state' }));
  for (const state of states) {
    await expect(state).toHaveAttribute('data-state', 'checking', { timeout: 30_000 });
    await expect(state).toHaveText('Zisťujem…');
  }
  await page.unroute(status);
  for (const state of states) {
    await expect(state).toHaveAttribute('data-state', /(enabled|tracking|listening)/, { timeout: 30_000 });
  }

  // Ensure the list starts empty.
  await expect(page.locator('[data-role="resolume-host-list"]').first()).toContainText('Zatiaľ žiadne pripojenie Resolume.');

  if (!mockResolume) {
    throw new Error('Mock Resolume server not started');
  }
  const mockHost = '127.0.0.1';
  const mockPort = String(mockResolume.port);

  // Create a new connection through "+ Add connection" (#819).
  await openResolumeAdd(page);
  await page.fill(selectors.labelInput, testLabel);
  await page.fill(selectors.hostInput, mockHost);
  await page.fill(selectors.portInput, mockPort);
  await page.check(selectors.enabledCheckbox);
  await page.click(selectors.submitButton);
  await waitForToast(page, 'Pripojenie Resolume je pridané.');
  // A successful save closes the editor.
  await expect(page.locator(selectors.editor)).toHaveCount(0);

  const listItem = page.locator(`[data-role="resolume-host-list"] li[data-id]`).first();
  await expect(listItem).toContainText(testLabel);
  await expect(listItem).toContainText(mockHost);

  // Wait for the mock Resolume to report as connected.
  await expect.poll(async () => {
    const hosts = await getHostsViaApi(page);
    return hosts[0]?.status.state;
  }, { timeout: 30_000 }).toEqual('connected');

  // Simulate a disconnect and verify the UI reflects it.
  mockResolume.setOnline(false);
  await expect.poll(async () => {
    const hosts = await getHostsViaApi(page);
    return hosts[0]?.status.state;
  }, { timeout: 30_000 }).toEqual('error');
  await expect(listItem.locator('.settings__list-meta--warning')).toContainText('⚠', {
    timeout: 30_000,
  });
  mockResolume.setOnline(true);

  const hostsAfterCreate = await getHostsViaApi(page);
  expect(hostsAfterCreate).toHaveLength(1);
  expect(hostsAfterCreate[0].label).toBe(testLabel);
  expect(hostsAfterCreate[0].host).toBe(mockHost);
  const hostId = hostsAfterCreate[0].id;
  const hostRow = page.locator(`[data-role="resolume-host-list"] li[data-id="${hostId}"]`);

  // Edit the connection — the editor opens IN this row, loaded with its values (#819).
  await page.locator(`[data-role="host-edit"][data-id="${hostId}"]`).click();
  await expect(hostRow.locator(selectors.editor)).toBeVisible();
  await expect(page.locator(selectors.labelInput)).toHaveValue(testLabel);
  const updatedLabel = `${testLabel} Updated`;
  await page.fill(selectors.labelInput, updatedLabel);
  await page.fill(selectors.hostInput, mockHost);
  await page.fill(selectors.portInput, mockPort);
  await page.click(selectors.submitButton);
  await waitForToast(page, 'Pripojenie Resolume je uložené.');
  await expect(hostRow).toContainText(updatedLabel);

  const hostsAfterUpdate = await getHostsViaApi(page);
  expect(hostsAfterUpdate[0].label).toBe(updatedLabel);
  expect(hostsAfterUpdate[0].host).toBe(mockHost);

  // Delete the connection.
  await page.locator(`[data-role="host-delete"][data-id="${hostId}"]`).click();
  await answer(page, true);
  await waitForToast(page, 'Pripojenie Resolume je odstránené.');
  await expect(page.locator(selectors.list)).toContainText('Zatiaľ žiadne pripojenie Resolume.');

  const hostsAfterDelete = await getHostsViaApi(page);
  expect(hostsAfterDelete).toHaveLength(0);
});

test('resolume connection diagnostics and test button', async ({ page }) => {
  const consoleMessages: string[] = [];
  page.on('console', (msg) => {
    if (msg.type() === 'error' || msg.type() === 'warning') {
      consoleMessages.push(`[${msg.type()}] ${msg.text()}`);
    }
  });

  if (!mockResolume) {
    throw new Error('Mock Resolume server not started');
  }

  const mockHost = '127.0.0.1';
  const mockPort = String(mockResolume.port);

  await page.goto(new URL('/ui/settings', baseURL).toString());
  // Settings is now a Leptos WASM page (#347) — wait for the bundle to mount
  // before interacting, like every other WASM surface's E2E.
  await page.waitForSelector('body[data-wasm-ready="true"]', { timeout: 30_000 });
  await page.waitForLoadState('networkidle');

  // Create a connection pointing at mock Resolume
  const testLabel = `Diag Test ${Date.now()}`;
  await openResolumeAdd(page);
  await page.fill(selectors.labelInput, testLabel);
  await page.fill(selectors.hostInput, mockHost);
  await page.fill(selectors.portInput, mockPort);
  await page.check(selectors.enabledCheckbox);
  await page.click(selectors.submitButton);
  await waitForToast(page, 'Pripojenie Resolume je pridané.');

  // Wait for connected state
  await expect.poll(async () => {
    const hosts = await getHostsViaApi(page);
    return hosts[0]?.status.state;
  }, { timeout: 30_000 }).toEqual('connected');

  // Test Connection button should work
  const hostsAfter = await getHostsViaApi(page);
  const hostId = hostsAfter[0].id;

  // Reload to get the Test button rendered
  await page.reload();
  await page.waitForSelector('body[data-wasm-ready="true"]', { timeout: 30_000 });
  await page.waitForLoadState('networkidle');

  // Click test button
  const testBtn = page.locator(`[data-role="host-test"][data-id="${hostId}"]`);
  await expect(testBtn).toBeVisible({ timeout: 10_000 });
  await testBtn.click();
  await waitForToast(page, /Pripojenie funguje/);

  // Take connection offline — verify diagnostics appear
  mockResolume.setOnline(false);

  // Wait for error state with consecutive failures
  await expect.poll(async () => {
    const hosts = await getHostsViaApi(page);
    const status = hosts[0]?.status;
    return status?.state === 'error' && (status?.consecutiveFailures ?? 0) > 0;
  }, { timeout: 30_000 }).toBeTruthy();

  // Verify the error detail is displayed in UI
  await page.reload();
  await page.waitForSelector('body[data-wasm-ready="true"]', { timeout: 30_000 });
  await page.waitForLoadState('networkidle');
  const errorDetail = page.locator('[data-role="host-error-detail"]');
  await expect(errorDetail).toContainText('Skúšam znova', { timeout: 20_000 });
  await expect(errorDetail).toContainText(/zlyhan(ie|ia|í)/, { timeout: 5_000 });

  // Test connection while offline should fail
  const testBtnAfterReload = page.locator(`[data-role="host-test"][data-id="${hostId}"]`);
  await testBtnAfterReload.click();
  await waitForToast(page, /Pripojenie zlyhalo/);

  // Bring back online — should recover
  mockResolume.setOnline(true);
  await expect.poll(async () => {
    const hosts = await getHostsViaApi(page);
    return hosts[0]?.status.state;
  }, { timeout: 30_000 }).toEqual('connected');

  // Verify diagnostics reset
  await expect.poll(async () => {
    const hosts = await getHostsViaApi(page);
    return hosts[0]?.status.consecutiveFailures;
  }, { timeout: 10_000 }).toEqual(0);

  // Clean up — delete the host
  await page.locator(`[data-role="host-delete"][data-id="${hostId}"]`).click();
  await answer(page, true);
  await waitForToast(page, 'Pripojenie Resolume je odstránené.');

  // Clean console check
  expect(consoleMessages).toEqual([]);
});

// #808: the driver must not re-read Arena's whole composition (16 MB on SNV)
// on a timer. After the cold-start read, the 10 s ticks only probe
// /api/v1/product; the composition is read again only when the operator clicks
// "Refresh mapping".
test('resolume refresh mapping re-reads the composition only on demand', async ({ page }) => {
  const consoleMessages: string[] = [];
  page.on('console', (msg) => {
    if (msg.type() === 'error' || msg.type() === 'warning') {
      consoleMessages.push(`[${msg.type()}] ${msg.text()}`);
    }
  });
  if (!mockResolume) {
    throw new Error('Mock Resolume server not started');
  }
  const mock = mockResolume;
  const compositionGets = () => mock.requestCount('GET', '/api/v1/composition');
  const productGets = () => mock.requestCount('GET', '/api/v1/product');

  await page.goto(new URL('/ui/settings', baseURL).toString());
  await page.waitForSelector('body[data-wasm-ready="true"]', { timeout: 30_000 });
  await page.waitForLoadState('networkidle');
  await expect(page.locator('[data-role="resolume-mapping-hint"]')).toContainText('Načítať klipy');

  const compositionBefore = compositionGets();
  const productBefore = productGets();
  const testLabel = `Refresh Mapping ${Date.now()}`;
  await openResolumeAdd(page);
  await page.fill(selectors.labelInput, testLabel);
  await page.fill(selectors.hostInput, '127.0.0.1');
  await page.fill(selectors.portInput, String(mock.port));
  await page.check(selectors.enabledCheckbox);
  await page.click(selectors.submitButton);
  await waitForToast(page, 'Pripojenie Resolume je pridané.');

  await expect.poll(async () => {
    const hosts = await getHostsViaApi(page);
    return hosts.find((h) => h.label === testLabel)?.status.state;
  }, { timeout: 30_000 }).toEqual('connected');
  const hostId = (await getHostsViaApi(page)).find((h) => h.label === testLabel)?.id;
  expect(hostId).toBeTruthy();

  // Wait for at least one liveness tick: it must be a /product probe, and the
  // composition must still have been read only once (the cold start).
  await expect.poll(() => productGets() - productBefore, { timeout: 30_000 }).toBeGreaterThanOrEqual(1);
  expect(compositionGets() - compositionBefore).toBe(1);

  // Hold the request briefly so the in-flight state is observable: one
  // refresh at a time (each is a full composition fetch on Arena).
  await page.route('**/integrations/resolume/hosts/*/refresh-mapping', async (route) => {
    await new Promise((resolve) => setTimeout(resolve, 1_000));
    await route.continue();
  });
  const refreshButton = page.locator(`[data-role="host-refresh-mapping"][data-id="${hostId}"]`);
  await expect(refreshButton).toBeVisible({ timeout: 10_000 });
  await expect(refreshButton).toBeEnabled();
  await refreshButton.click();
  await expect(refreshButton).toBeDisabled();
  await waitForToast(page, /Klipy sú načítané/);
  await expect(refreshButton).toBeEnabled();
  expect(compositionGets() - compositionBefore).toBe(2);
  await page.unroute('**/integrations/resolume/hosts/*/refresh-mapping');

  await page.locator(`[data-role="host-delete"][data-id="${hostId}"]`).click();
  await answer(page, true);
  await waitForToast(page, 'Pripojenie Resolume je odstránené.');

  expect(consoleMessages).toEqual([]);
});

test('android stage launchers CRUD', async ({ page }) => {
  await page.goto(new URL('/ui/settings', baseURL).toString());
  // Settings is now a Leptos WASM page (#347) — wait for the bundle to mount
  // before interacting, like every other WASM surface's E2E.
  await page.waitForSelector('body[data-wasm-ready="true"]', { timeout: 30_000 });
  await page.waitForLoadState('networkidle');

  // The seed migration adds 4 displays on a fresh DB — establish the baseline
  // so we can write assertions relative to it instead of assuming an empty list.
  // Lock in the seed's existence so a future regression that empties the table
  // silently makes this test "pass" with a zero baseline.
  const initialDisplays = await getAndroidDisplaysViaApi(page);
  const initialCount = initialDisplays.length;
  expect(initialCount).toBeGreaterThanOrEqual(4);

  const label = `Stage Display ${Date.now()}`;
  await openAndroidAdd(page);
  await page.fill(selectors.androidLabel, label);
  await page.fill(selectors.androidHost, 'test-stage.invalid');
  await page.fill(selectors.androidPort, '5555');
  await page.check(selectors.androidEnabled);
  await page.click(selectors.androidSubmit);
  await waitForToast(page, 'Obrazovka je pridaná.');

  const displaysAfterCreate = await getAndroidDisplaysViaApi(page);
  expect(displaysAfterCreate).toHaveLength(initialCount + 1);
  const created = displaysAfterCreate.find((d) => d.label === label);
  expect(created).toBeDefined();
  expect(created!.host).toBe('test-stage.invalid');
  const androidListItem = page.locator(
    `${selectors.androidList} li[data-id="${created!.id}"]`
  );
  await expect(androidListItem).toContainText(label);

  // Edit display details — in the row itself (#819).
  await page.locator(`[data-role="android-edit"][data-id="${created!.id}"]`).click();
  await expect(androidListItem.locator(selectors.androidEditor)).toBeVisible();
  await expect(page.locator(selectors.androidLabel)).toHaveValue(label);
  const updatedLabel = `${label} Updated`;
  await page.fill(selectors.androidLabel, updatedLabel);
  await page.fill(selectors.androidHost, 'other-stage.invalid');
  await page.fill(selectors.androidPort, '5566');
  await page.uncheck(selectors.androidEnabled);
  await page.click(selectors.androidSubmit);
  await waitForToast(page, 'Obrazovka je uložená.');
  await expect(androidListItem).toContainText(updatedLabel);
  await expect(androidListItem).toContainText('other-stage.invalid');

  const displaysAfterUpdate = await getAndroidDisplaysViaApi(page);
  const updated = displaysAfterUpdate.find((d) => d.id === created!.id);
  expect(updated).toBeDefined();
  expect(updated!.label).toBe(updatedLabel);
  expect(updated!.host).toBe('other-stage.invalid');
  expect(updated!.port).toBe(5566);
  expect(
    updated!.launchComponent ?? updated!.launch_component
  ).toBe('sk.newlevel.presenterstage');

  // Delete the display.
  await page
    .locator(`[data-role="android-delete"][data-id="${created!.id}"]`)
    .click();
  await answer(page, true);
  await waitForToast(page, 'Obrazovka je odstránená.');

  const displaysAfterDelete = await getAndroidDisplaysViaApi(page);
  expect(displaysAfterDelete).toHaveLength(initialCount);
  expect(displaysAfterDelete.find((d) => d.id === created!.id)).toBeUndefined();
});

test('companion settings reflect feature flags', async ({ page }) => {
  await page.goto(new URL('/ui/settings', baseURL).toString());
  // Settings is now a Leptos WASM page (#347) — wait for the bundle to mount
  // before interacting, like every other WASM surface's E2E.
  await page.waitForSelector('body[data-wasm-ready="true"]', { timeout: 30_000 });
  await page.waitForLoadState('networkidle');

  const toggle = page.locator(selectors.companionToggle);
  const portInput = page.locator(selectors.companionPort);

  const initialFeatures = await getFeatureFlags();
  const initiallyEnabled = Boolean(initialFeatures.companionEnabled);
  const initialPort = initialFeatures.companionPort ?? 18175;

  const randomPort = () => 20000 + Math.floor(Math.random() * 10000);
  let desiredPort = randomPort();
  if (desiredPort === initialPort) {
    desiredPort += 1;
  }

  const updateFeatures = async (enabled: boolean, port: number) => {
    const response = await page.request.post(new URL('/settings/features', baseURL).toString(), {
      data: {
        companionEnabled: enabled,
        companionPort: port,
      },
    });
    if (!response.ok()) {
      const body = await response.text();
      throw new Error(`Failed to update features (${response.status()}): ${body}`);
    }
  };

  await updateFeatures(true, desiredPort);
  await page.reload();
  await page.waitForSelector('body[data-wasm-ready="true"]', { timeout: 30_000 });
  await expect(toggle).toBeChecked();
  await expect(portInput).toHaveValue(String(desiredPort));

  await updateFeatures(false, desiredPort);
  await page.reload();
  await page.waitForSelector('body[data-wasm-ready="true"]', { timeout: 30_000 });
  await expect(toggle).not.toBeChecked();

  await updateFeatures(initiallyEnabled, initialPort);
  await page.reload();
  await page.waitForSelector('body[data-wasm-ready="true"]', { timeout: 30_000 });
  await expect(toggle).toHaveJSProperty('checked', initiallyEnabled);
  await expect(portInput).toHaveValue(String(initialPort));
});

// #347: the settings page was migrated from a 1307-line vanilla-JS blob to a
// Leptos WASM component. This is the migration safety net — it proves the WASM
// page mounts, every card renders, the version label shows, the toast fires on a
// real save, and the browser console stays clean (browser-console-zero-errors).
test('migrated WASM settings page renders every card with a clean console', async ({ page }) => {
  const consoleMessages: string[] = [];
  page.on('console', (msg) => {
    if (msg.type() === 'error' || msg.type() === 'warning') {
      consoleMessages.push(`[${msg.type()}] ${msg.text()}`);
    }
  });

  await page.goto(new URL('/ui/settings', baseURL).toString());
  await page.waitForSelector('body[data-wasm-ready="true"]', { timeout: 30_000 });
  await page.waitForLoadState('networkidle');

  // Every integration card the old blob managed must render in the WASM page.
  await expect(page.locator('[data-role="feature-companion-form"]')).toHaveCount(1);
  await expect(page.locator('[data-role="pref-line-limit"]')).toHaveCount(1);
  // #819: the Resolume / Android cards add through "+ Add …"; no editor is open
  // until the operator asks for one.
  await expect(page.locator(selectors.addButton)).toHaveCount(1);
  await expect(page.locator(selectors.androidAdd)).toHaveCount(1);
  await expect(page.locator(selectors.editor)).toHaveCount(0);
  await expect(page.locator(selectors.androidEditor)).toHaveCount(0);
  await expect(page.locator('[data-role="ableset-form"]')).toHaveCount(1);
  await expect(page.locator('[data-role="video-sources-card"]')).toHaveCount(1);

  // Version label is build-time injected and matches the backend /healthz.
  await assertVersionLabel(page, baseURL);

  // A real save says so.
  await page.check('[data-role="ableset-enabled"]');
  await page.click('[data-role="ableset-submit"]');
  await expect(page.locator('[data-role="toast"]')).toHaveAttribute('data-visible', 'true', {
    timeout: 20_000,
  });
  await expect(page.locator('[data-role="toast"]')).toHaveText('Nastavenia Abletonu sú uložené.');

  // #272 line-limit pref persists to localStorage from the migrated component.
  // The WASM session layer namespaces keys with the `presenter:` prefix and
  // JSON-encodes values (gloo-storage), so the raw value is the quoted string
  // "48" — the same key the operator reads back (state/operator.rs), so the
  // pref now round-trips across pages.
  await page.fill('[data-role="pref-line-limit"]', '48');
  await expect
    .poll(async () => page.evaluate(() => window.localStorage.getItem('presenter:lineLimit')), {
      timeout: 5_000,
    })
    .toBe(JSON.stringify('48'));

  expect(consoleMessages).toEqual([]);
});

// #455 regression — out-of-range ports must be REJECTED, not silently saved.
// The migrated `parse_port` did `parse::<u16>().unwrap_or(fallback)`, so a value
// > 65535 (e.g. 99999) overflow-failed the u16 parse and fell back to the
// default port (8090 resolume / 5555 android). The `port == 0` guard never
// caught it (the fallback is non-zero), so the form SAVED a host with the wrong
// port. The fix parses as u32 and rejects 1..=65535 → the form shows
// "Port must be between 1 and 65535." and creates nothing. Mirrors the original
// settings_script.js (`if (port < 1 || port > 65535) throw`).
test('#455 out-of-range port is rejected, not silently saved', async ({ page }) => {
  const consoleMessages: string[] = [];
  page.on('console', (msg) => {
    if (msg.type() === 'error' || msg.type() === 'warning') {
      consoleMessages.push(`[${msg.type()}] ${msg.text()}`);
    }
  });

  await page.goto(new URL('/ui/settings', baseURL).toString());
  await page.waitForSelector('body[data-wasm-ready="true"]', { timeout: 30_000 });
  await page.waitForLoadState('networkidle');

  // ── Resolume: a too-large port must show the range error and create no host ──
  const resolumeBefore = await getHostsViaApi(page);
  const resolumeLabel = `Range Test ${Date.now()}`;
  await openResolumeAdd(page);
  await page.fill(selectors.labelInput, resolumeLabel);
  await page.fill(selectors.hostInput, 'resolume.invalid');
  // The <input type=number max=65535> only blocks the spinner arrows, not a
  // typed/pasted value — fill() injects 99999 exactly as a paste would.
  await page.fill(selectors.portInput, '99999');
  await page.check(selectors.enabledCheckbox);
  await page.click(selectors.submitButton);

  const resolumeStatus = page.locator('[data-role="form-status"]');
  await expect(resolumeStatus).toHaveText('Port musí byť od 1 do 65535.');
  await expect(resolumeStatus).toHaveAttribute('data-state', 'error');

  // The bug: a host would have been created with port 8090. The fix: none.
  const resolumeAfter = await getHostsViaApi(page);
  expect(resolumeAfter).toHaveLength(resolumeBefore.length);
  expect(resolumeAfter.find((h) => h.label === resolumeLabel)).toBeUndefined();

  // ── Android: same regression on the second port call site ──────────────────
  const androidBefore = await getAndroidDisplaysViaApi(page);
  const androidLabel = `Range Display ${Date.now()}`;
  await openAndroidAdd(page);
  await page.fill(selectors.androidLabel, androidLabel);
  await page.fill(selectors.androidHost, 'stage.invalid');
  await page.fill(selectors.androidPort, '99999');
  await page.check(selectors.androidEnabled);
  await page.click(selectors.androidSubmit);

  const androidStatus = page.locator('[data-role="android-form-status"]');
  await expect(androidStatus).toHaveText('Port musí byť od 1 do 65535.');
  await expect(androidStatus).toHaveAttribute('data-state', 'error');

  const androidAfter = await getAndroidDisplaysViaApi(page);
  expect(androidAfter).toHaveLength(androidBefore.length);
  expect(androidAfter.find((d) => d.label === androidLabel)).toBeUndefined();

  expect(consoleMessages).toEqual([]);
});

test('resolume settings shows the static supported-clip-names reference panel (#697)', async ({
  page,
}) => {
  const consoleMessages: string[] = [];
  page.on('console', (msg) => {
    if (msg.type() === 'error' || msg.type() === 'warning') {
      consoleMessages.push(`[${msg.type()}] ${msg.text()}`);
    }
  });

  await page.goto(new URL('/ui/settings', baseURL).toString());
  await page.waitForSelector('body[data-wasm-ready="true"]', { timeout: 30_000 });

  // The panel is compiled-in (no live Arena fetch) — it must render regardless
  // of whether any Resolume host is connected (#697).
  const legend = page.locator('[data-role="resolume-clip-legend"]');
  await expect(legend).toBeVisible();
  await expect(legend.locator('h3')).toHaveText('Podporované názvy klipov');

  // Every supported magic clip name is documented — spot-check the full set,
  // including #timer (which the pre-WASM-migration legend omitted).
  for (const token of [
    '#main-a',
    '#translate-a',
    '#bible-a',
    '#bible-reference-a',
    '#bible-translate-a',
    '#bible-translate-reference-a',
    '#timer',
    '#song-name',
    '#band-name',
  ]) {
    await expect(legend).toContainText(token);
  }
  // #841/#848: a Bible clear triggers no clip. It fades the Bible clips out and
  // the clip tagged #bible-clear (e.g. a sermon title) back to its own opacity,
  // which is full only by default; the legend says so.
  const clearNote = legend.locator('[data-role="resolume-bible-clear-note"]');
  await expect(clearNote).toContainText('#bible-clear');
  await expect(clearNote).toContainText('nespustí žiadny klip');
  await expect(clearNote).toContainText('vráti na jeho priehľadnosť (predvolene plnú)');

  expect(consoleMessages).toEqual([]);
});

// #789: an NDI source is added by PICKING it from what is on the network — no hand-typed
// label. The NDI name (`MACHINE (Source)`) already says which PC sends which source, so
// the row shows exactly those two parts.
//
// The default E2E lane has no NDI SDK, so the discovery half of the status poll is
// mocked: the real server answers `GET /integrations/video-sources/status` (so the rows'
// per-source state stays real) and the test only patches in `ndiAvailable: true` + a
// `discovered` list. Create/list/delete go to the real server untouched.
test('#789 add an NDI source by clicking a discovered name — no label, row shows PC + source', async ({
  page,
}) => {
  const consoleMessages: string[] = [];
  page.on('console', (msg) => {
    if (msg.type() === 'error' || msg.type() === 'warning') {
      consoleMessages.push(`[${msg.type()}] ${msg.text()}`);
    }
  });

  const stamp = Date.now();
  const machine = `E2E-PC-${stamp}`;
  const discoveredName = `${machine} (cg-obs)`;
  const plainName = `E2E-PLAIN-${stamp}`;

  await page.route('**/integrations/video-sources/status', async (route) => {
    const response = await route.fetch();
    const body = await response.json();
    await route.fulfill({
      response,
      json: { ...body, ndiAvailable: true, discovered: [discoveredName] },
    });
  });

  try {
    await page.goto(new URL('/ui/settings', baseURL).toString());
    await page.waitForSelector('body[data-wasm-ready="true"]', { timeout: 30_000 });
    await page.waitForLoadState('networkidle');

    // The form asks for no label at all any more.
    await expect(page.locator('[data-role="video-source-label"]')).toHaveCount(0);

    // Pick the source straight from the "on the network now" list — nothing typed.
    const pick = page.locator(
      `[data-role="ndi-discovered-name"][data-ndi-name="${discoveredName}"]`,
    );
    await expect(pick).toBeVisible({ timeout: 30_000 });
    await expect(pick).toBeEnabled();
    // The chip itself shows the same source + PC split.
    await expect(pick.locator('[data-role="ndi-discovered-source"]')).toHaveText('cg-obs');
    await expect(pick.locator('[data-role="ndi-discovered-machine"]')).toHaveText(machine);
    await pick.click();
    await waitForToast(page, 'Zdroj je pridaný');

    // The server stored exactly the NDI name, and returns no label.
    const listed = await page.request.get(
      new URL('/integrations/video-sources', baseURL).toString(),
    );
    expect(listed.ok()).toBeTruthy();
    const sources = (await listed.json()) as Array<Record<string, unknown>>;
    const created = sources.filter((s) => s.ndiName === discoveredName);
    expect(created, `exactly one source named ${discoveredName} was created`).toHaveLength(1);
    expect(created[0]).not.toHaveProperty('label');

    // The row shows the source (bold) and the PC it comes from.
    const row = page.locator(
      `[data-role="video-source-row"][data-source-id="${created[0].id as string}"]`,
    );
    await expect(row.locator('[data-role="video-source-name"]')).toHaveText('cg-obs');
    await expect(row.locator('[data-role="video-source-machine"]')).toHaveText(machine);

    // An already-mapped name cannot be added twice — not from the list…
    await expect(pick).toBeDisabled({ timeout: 10_000 });
    // …and not by typing it either.
    await page.fill('[data-role="video-source-ndi-name"]', discoveredName);
    await page.click('[data-role="video-source-add"]');
    await waitForToast(page, 'Tento zdroj NDI už je pridaný');
    await expect(
      page.locator(`[data-role="video-source-row"]`, {
        has: page.locator('[data-role="video-source-machine"]', { hasText: machine }),
      }),
    ).toHaveCount(1);

    // Fallback: type an NDI name that is not (yet) on the network. A name without the
    // `MACHINE (Source)` shape shows as-is, with no PC line.
    await page.fill('[data-role="video-source-ndi-name"]', plainName);
    await page.click('[data-role="video-source-add"]');
    await waitForToast(page, 'Zdroj je pridaný');
    const plainRow = page.locator('[data-role="video-source-row"]', {
      has: page.locator('[data-role="video-source-name"]', { hasText: plainName }),
    });
    await expect(plainRow).toHaveCount(1);
    await expect(plainRow.locator('[data-role="video-source-machine"]')).toHaveCount(0);
    await expect(page.locator('[data-role="video-source-ndi-name"]')).toHaveValue('');
  } finally {
    // Clean up even when an assertion failed, so the shared server's other tests see
    // the list they expect.
    const after = (await (
      await page.request.get(new URL('/integrations/video-sources', baseURL).toString())
    ).json()) as Array<{ id: string; ndiName: string }>;
    for (const s of after.filter((x) => x.ndiName === discoveredName || x.ndiName === plainName)) {
      await page.request.delete(new URL(`/integrations/video-sources/${s.id}`, baseURL).toString());
    }
  }

  expect(consoleMessages).toEqual([]);
});
