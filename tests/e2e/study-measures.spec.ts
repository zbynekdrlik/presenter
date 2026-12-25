/**
 * #1129 — the lengths of a chapter in metres (owner, 25.12.2026: "chcel by som na to vedieť ťuknúť
 * a by sa mi to preplo na dĺžku v metroch"): one tap turns every length of the chapter, the next
 * one turns them back; the KJV, tagged word by word, reads each length once.
 */
import { test, expect, type Page } from "@playwright/test";
import {
  deriveTestConfig,
  PHONE_390,
  refreshDevData,
  startTestServer,
  stopServer,
  type ServerHandle,
} from "./support";
import { expectChapter, finish, openStudy, verse } from "./study-support";

test.describe.configure({ timeout: 180_000 });

let serverHandle: ServerHandle | undefined;
let baseURL = "";

test.beforeAll(async ({}, testInfo) => {
  const cfg = deriveTestConfig(testInfo);
  baseURL = cfg.baseURL;
  await refreshDevData(cfg.dbUrl);
  serverHandle = await startTestServer(cfg.port, cfg.dbUrl, cfg.oscPort);
});

test.afterAll(async () => {
  await stopServer(serverHandle);
});

const lengths = (page: Page) => page.locator('[data-role="bible-measure"]');

test("phone: a tap on a length turns the whole chapter into metres and back", async ({ browser }) => {
  const opened = await openStudy(
    browser,
    baseURL,
    PHONE_390,
    "/ui/study?t=slk-seb&p=1KI.7",
    "slk-seb:1KI.7",
  );
  const { page } = opened;
  const own = await lengths(page).allTextContents();
  expect(own.length).toBeGreaterThan(15);
  expect(own.every((text) => !/\d/.test(text)), own.join(" | ")).toBe(true);
  const second = verse(page, 2).locator('[data-role="bible-measure"]');
  await expect(second).toHaveText([/lakťov$/, /lakťov$/, /lakťov$/]);

  await second.first().tap();
  await expect(second).toHaveText(["45 m", "22,5 m", "13,5 m"]);
  await expect(second.first()).toHaveCSS("white-space", "nowrap");
  for (const text of await lengths(page).allTextContents()) {
    expect(text).toMatch(/^\d+(,\d+)?(-metrov.*| (cm|m|km))$/);
  }
  // Neither a sheet nor the verse's selection: the tap belongs to the length.
  await expect(page).not.toHaveURL(/[?&](s|v)=/);

  await lengths(page).last().tap();
  await expect(second.first()).toHaveText(own[0]);
  expect(await lengths(page).allTextContents()).toEqual(own);
  await finish(opened);
});

test("desktop: the KJV reads a length cut into its tagged words once", async ({ browser }) => {
  const opened = await openStudy(
    browser,
    baseURL,
    { viewport: { width: 1280, height: 800 } },
    "/ui/study?t=eng-kjv&p=1KI.7",
    "eng-kjv:1KI.7",
  );
  const { page } = opened;
  await expectChapter(page, "eng-kjv:1KI.7");
  await verse(page, 2).locator('[data-role="bible-measure"]').first().click();
  await expect(verse(page, 2)).toContainText(
    /the length thereof was 45 m, and the breadth thereof 22\.5 m, and the height thereof 13\.5 m, upon/,
  );
  await finish(opened);
});
