/**
 * #1114: the Bible study at an address of its own. The study stands at `/`
 * there, its links stay there, it installs as its own app, an open sermon
 * still follows other devices, and nothing else of presenter answers. Nothing
 * here reaches a wall (T11).
 */
import { test, expect, type Page } from "@playwright/test";
import { deriveTestConfig, PHONE_390, refreshDevData, startTestServer, stopServer, type ServerHandle } from "./support";
import { expectChapter, finish, openStudy } from "./study-support";

test.describe.configure({ timeout: 180_000 });

/** Chromium leads every `*.localhost` name to this machine. */
const HOST = "study.localhost";
let serverHandle: ServerHandle | undefined;
let presenter = "";
let own = "";

test.beforeAll(async ({}, testInfo) => {
  const cfg = deriveTestConfig(testInfo);
  presenter = cfg.baseURL;
  own = `http://${HOST}:${cfg.port}`;
  await refreshDevData(cfg.dbUrl);
  process.env.PRESENTER_STUDY_HOST = HOST;
  try {
    serverHandle = await startTestServer(cfg.port, cfg.dbUrl, cfg.oscPort);
  } finally {
    delete process.env.PRESENTER_STUDY_HOST;
  }
});

test.afterAll(async () => {
  await stopServer(serverHandle);
  serverHandle = undefined;
});

test("the study stands at the bare address and stays there", async ({ browser }) => {
  // The usage log counts only a person's browser.
  const asPerson = (page: Page): Promise<void> =>
    page.addInitScript(() => Object.defineProperty(navigator, "webdriver", { get: () => false }));
  const opened = await openStudy(browser, own, PHONE_390, "/?t=eng-kjv&p=HEB.11", "eng-kjv:HEB.11", asPerson);
  const { page } = opened;
  await expectChapter(page, "eng-kjv:HEB.11");
  await expect(page).toHaveTitle("Študovanie Biblie");
  await expect(page.locator('link[rel="manifest"]')).toHaveAttribute("href", "/manifest.json");

  await page.locator('[data-role="study-bookmarks"]').tap();
  await expect(page).toHaveURL(new RegExp(`^${own}/\\?.*s=zalozky`));
  await expect(page.locator('[data-role="bookmarks"]')).toHaveAttribute("data-state", "ready");
  await page.goBack();
  await expect(page.locator('[data-role="bookmarks"]')).toHaveCount(0);

  // The bare address opens where the reader was.
  await page.goto(`${own}/`);
  await expectChapter(page, "eng-kjv:HEB.11");
  await expect(page).toHaveURL(new RegExp(`^${own}/\\?`));

  // Its use is counted under the study's name, not under "/".
  await page.locator('[data-role="study-bookmarks"]').tap();
  await expect
    .poll(async () => JSON.stringify(await (await page.request.get(`${presenter}/ui/usage?days=1`)).json()), {
      timeout: 20_000,
    })
    .toContain("study-bookmarks");
  const usage = JSON.stringify(await (await page.request.get(`${presenter}/ui/usage?days=1`)).json());
  expect(usage).toContain("/ui/study");
  expect(usage).not.toContain('"page":"/"');
  await finish(opened);
});

test("an open sermon follows other devices there", async ({ browser }) => {
  const opened = await openStudy(browser, own, PHONE_390, "/?t=eng-kjv&p=HEB.11", "eng-kjv:HEB.11");
  const { page } = opened;
  const made = await page.request.post(`${presenter}/bible/sermons`, { data: { title: "Viera" } });
  expect(made.ok(), await made.text()).toBe(true);
  const { id } = await made.json();
  await page.goto(`${own}/?view=sermon&id=${id}`);
  await expect(page.locator('[data-live="true"]')).toBeVisible();
  await finish(opened);
});

test("nothing else of presenter answers there", async ({ request }) => {
  const headers = { host: HOST };
  for (const path of ["/ui/operator", "/stage", "/libraries", "/bible/wall", "/ai/settings"]) {
    expect((await request.get(`${presenter}${path}`, { headers })).status(), path).toBe(404);
    expect((await request.get(`${presenter}${path}`)).status(), path).toBe(200);
  }
});
