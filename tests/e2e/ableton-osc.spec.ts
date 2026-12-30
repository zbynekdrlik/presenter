import { test, expect, type Page } from '@playwright/test';
import dgram from 'dgram';
import {
  attachConsoleErrorCollector,
  deriveTestConfig,
  openView,
  refreshDevData,
  startTestServer,
  stopServer,
  startMockAbleSet,
  type ServerHandle,
  type MockAbleSetHandle,
} from './support';

let server: ServerHandle | undefined;
let ableSet: MockAbleSetHandle | undefined;
let baseURL: string;
let dbUrl: string;
let port: number;
let oscPort: number;

test.describe.configure({ timeout: 180_000 });

test.beforeAll(async ({}, testInfo) => {
  const cfg = deriveTestConfig(testInfo);
  ({ baseURL, dbUrl, port, oscPort } = cfg);
  await refreshDevData(dbUrl);
  server = await startTestServer(port, dbUrl, oscPort);
  ableSet = await startMockAbleSet();
});

test.afterAll(async () => {
  await stopServer(server);
  if (ableSet) await ableSet.close();
});

async function apiJson(path: string, init?: RequestInit) {
  const res = await fetch(new URL(path, baseURL).toString(), init as any);
  expect(res.ok).toBeTruthy();
  return res.json();
}

/** As another page of the settings, or a tablet with the key, does it. */
async function saveAbleton(enabled: boolean) {
  await apiJson('/integrations/ableset/settings', {
    method: 'PUT',
    headers: { 'Content-Type': 'application/json', Accept: 'application/json' },
    body: JSON.stringify({
      enabled,
      host: '127.0.0.1',
      httpPort: ableSet!.port,
      oscPort,
      libraryName: 'NEW LEVEL',
      songPrefixLength: 3,
    }),
  });
}

const listens = async () => ((await apiJson('/integrations/osc/status')) as any).listening;

async function openPage(page: Page, path: string) {
  await page.goto(new URL(path, baseURL).toString());
  await page.waitForSelector('body[data-wasm-ready="true"]', { timeout: 30_000 });
}

function sendOscNote(note: number, velocity: number, port: number) {
  // Minimal OSC packet: address '/note', types ',ii', args (note, velocity)
  const pack = (s: string) => {
    const buf = Buffer.from(s + '\0');
    const pad = (4 - (buf.length % 4)) % 4;
    return pad ? Buffer.concat([buf, Buffer.alloc(pad)]) : buf;
  };
  const msg = Buffer.concat([
    pack('/note'),
    pack(',ii'),
    Buffer.from([0, 0, 0, note & 0xff]),
    Buffer.from([0, 0, 0, velocity & 0xff]),
  ]);
  const sock = dgram.createSocket('udp4');
  return new Promise<void>((resolve, reject) => {
    sock.send(msg, port, '127.0.0.1', (err) => {
      sock.close();
      if (err) reject(err);
      else resolve();
    });
  });
}

test('AbleSet tracking + OSC note-on drives status and stage', async () => {
  test.info().annotations.push({ type: 'component', description: 'Ableton/AbleSet/OSC' });

  // 1) Configure AbleSet to our mock and enable automation (also align OSC port)
  await saveAbleton(true);

  // 2) Wait until tracker reports current song (from mock) with prefix 014
  await expect.poll(async () => {
    const status = (await apiJson('/integrations/ableset/status')) as any;
    return status?.lastSong?.prefix ?? null;
  }, { timeout: 30_000 }).toBe('014');

  // 3) Send a note-on (note 19, velocity 6) and verify OSC status reflects it (note-on only)
  await sendOscNote(19, 6, oscPort);
  await expect.poll(async () => {
    const osc = (await apiJson('/integrations/osc/status')) as any;
    return `${osc?.lastNote ?? ''}/${osc?.lastVelocity ?? ''}`;
  }, { timeout: 15_000 }).toBe('19/6');

  // 4) Stage snapshot should settle with a current slide id
  let firstSlideId: string | null = null;
  {
    const start = Date.now();
    while (Date.now() - start < 20_000) {
      const snap = (await apiJson('/stage/snapshot')) as any;
      const id = (snap?.currentSlideId ?? null) as string | null;
      if (id) { firstSlideId = id; break; }
      await new Promise((r) => setTimeout(r, 250));
    }
  }
  expect(firstSlideId).not.toBeNull();

  // 5) Trigger a different slide (velocity 7) and assert the stage current slide id changes
  await sendOscNote(19, 7, oscPort);
  await expect
    .poll(async () => {
      const snap = (await apiJson('/stage/snapshot')) as any;
      return snap?.currentSlideId ?? null;
    }, { timeout: 20_000 })
    .not.toBe(firstSlideId);

  // 6) Note-off (velocity 0) should not overwrite lastVelocity in status
  await sendOscNote(19, 0, oscPort);
  await expect.poll(async () => {
    const osc = (await apiJson('/integrations/osc/status')) as any;
    return `${osc?.lastNote ?? ''}/${osc?.lastVelocity ?? ''}`;
  }, { timeout: 10_000 }).toBe('19/7');
});

test("the operator's key switches the same thing as the settings", async ({ page }) => {
  const errors: string[] = [];
  attachConsoleErrorCollector(page, errors);

  // Off in the settings: nobody listens.
  await openPage(page, '/ui/settings');
  await page.locator('[data-role="ableset-enabled"]').setChecked(false);
  await page.locator('[data-role="ableset-submit"]').click();
  await expect.poll(listens).toBe(false);

  // On with the operator's key: a note is heard again.
  await openPage(page, '/ui/operator');
  const key = page.locator('[data-role="ableset-enable"]');
  await expect(key).toHaveAttribute('data-state', 'off');
  await key.click();
  await expect(key).toHaveAttribute('data-state', 'on');
  await expect.poll(listens).toBe(true);
  await sendOscNote(21, 5, oscPort);
  await expect.poll(async () => {
    const osc = (await apiJson('/integrations/osc/status')) as any;
    return `${osc?.lastNote ?? ''}/${osc?.lastVelocity ?? ''}`;
  }).toBe('21/5');

  // And off with the key: the settings say so too.
  await key.click();
  await expect(key).toHaveAttribute('data-state', 'off');
  await expect.poll(listens).toBe(false);
  await openPage(page, '/ui/settings');
  await expect(page.locator('[data-role="ableset-enabled"]')).toBeEnabled();
  await expect(page.locator('[data-role="ableset-enabled"]')).not.toBeChecked();
  expect(errors).toEqual([]);
});

/** #1142: the key and the form kept what they had read when the page opened, so
 * a save of another field switched back what the key had switched. */
test('a page that stays open follows the switch', async ({ page }) => {
  const errors: string[] = [];
  attachConsoleErrorCollector(page, errors);
  await saveAbleton(true);
  await openPage(page, '/ui/operator');
  const key = page.locator('[data-role="ableset-enable"]');
  await expect(key).toHaveAttribute('data-state', 'on');

  // Off in the settings of the same page.
  await openView(page, 'settings');
  const tick = page.locator('[data-role="ableset-enabled"]');
  const save = page.locator('[data-role="ableset-submit"]');
  const saved = page.locator('[data-role="ableset-form-status"]');
  await expect(tick).toBeChecked();
  await tick.setChecked(false);
  await save.click();
  await expect(saved).toHaveText('Nastavenia Abletonu sú uložené.');
  await openView(page, 'worship');
  await expect(key).toHaveAttribute('data-state', 'off');

  // On with the key: the form is still open under the songs. It has what the key
  // has, also for whoever saves at once.
  await key.click();
  await expect(key).toHaveAttribute('data-state', 'on');
  await openView(page, 'settings');
  expect(await tick.isChecked()).toBe(true);

  // Another tablet switches it off while somebody writes here: the text stays,
  // the tick follows, and the save changes only what was written.
  const library = page.locator('[data-role="ableset-library"]');
  await library.fill('Hymns');
  await saveAbleton(false);
  await expect(tick).not.toBeChecked();
  await expect(library).toHaveValue('Hymns');
  await save.click();
  await expect
    .poll(async () => {
      const { enabled, libraryName } = (await apiJson('/integrations/ableset/settings')) as any;
      return { enabled, libraryName };
    })
    .toEqual({ enabled: false, libraryName: 'Hymns' });
  expect(errors).toEqual([]);
});

/** #1142: the key was lit, the songs changed and no slide came. Why stood only
 * in the settings. */
test('a port that another program has when the server starts is said in the header', async ({ page }) => {
  const errors: string[] = [];
  attachConsoleErrorCollector(page, errors);
  await saveAbleton(true);
  await stopServer(server);
  const theirs = dgram.createSocket('udp4');
  await new Promise<void>((resolve) => theirs.bind(oscPort, resolve));
  const warning = page.locator('[data-role="ableset-status-chip"]');
  try {
    server = await startTestServer(port, dbUrl, oscPort);
    await openPage(page, '/ui/operator');
    await expect(warning).toHaveText('Ableton: noty neprichádzajú');
    await expect(warning).toHaveAttribute('title', `Port ${oscPort} sa nedá použiť, zadaj iný`);
  } finally {
    await new Promise<void>((resolve) => theirs.close(() => resolve()));
  }

  // Off and on with the key takes the port that is free again.
  const key = page.locator('[data-role="ableset-enable"]');
  await key.click();
  await expect(key).toHaveAttribute('data-state', 'off');
  await expect(warning).toHaveCount(0);
  await key.click();
  await expect(key).toHaveAttribute('data-state', 'on');
  await expect.poll(listens).toBe(true);
  await expect(warning).toHaveCount(0);
  expect(errors).toEqual([]);
});
