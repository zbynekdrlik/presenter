/**
 * #1102 — a person named in the Bible text (owner, 22.12.2026: "si chcel vedieť
 * kliknúť na meno, ktoré je súčasťou nejakého rodokmeňu"): the mark, the sheet
 * with the years, the family tree both ways, the AI text made once, the verses
 * by book; a relative opens their own sheet, Back returns to the one before
 * with its folds and its offset, ✕ leaves them all. The AI is a node fake.
 */
import http from "node:http";
import type { AddressInfo } from "node:net";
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

const SEB_RUT_4 = "/ui/study?t=slk-seb&p=RUT.4";
const DAVID = "david-rut-4-17";

let serverHandle: ServerHandle | undefined;
let baseURL = "";
let fake: http.Server | undefined;
/** Texts asked of the AI, by the English name in the prompt. */
let made = 0;

test.beforeAll(async ({}, testInfo) => {
  fake = http.createServer((req, res) => {
    let raw = "";
    req.on("data", (chunk) => (raw += chunk));
    req.on("end", () => {
      if (req.method !== "POST" || !raw.includes("bible_person")) {
        res.writeHead(404);
        res.end();
        return;
      }
      made += 1;
      const text = `Vydanie ${made}. Najmladší syn Izaja (1 Sam 16:11–13).\n\nVládol v Hebrone (2 Sam 5:4).`;
      const body = {
        choices: [
          { message: { role: "assistant", content: JSON.stringify({ text }) }, finish_reason: "stop" },
        ],
        usage: { prompt_tokens: 10, completion_tokens: 20, total_tokens: 30 },
      };
      setTimeout(() => {
        res.writeHead(200, { "content-type": "application/json" });
        res.end(JSON.stringify(body));
      }, 400);
    });
  });
  await new Promise<void>((resolve) => fake?.listen(0, "127.0.0.1", () => resolve()));
  const port = (fake.address() as AddressInfo).port;
  const cfg = deriveTestConfig(testInfo);
  baseURL = cfg.baseURL;
  await refreshDevData(cfg.dbUrl);
  const names = ["PRESENTER_STUDY_PLACES_AI", "PRESENTER_AI_API_URL"] as const;
  const saved = names.map((name) => process.env[name]);
  process.env.PRESENTER_STUDY_PLACES_AI = "on";
  process.env.PRESENTER_AI_API_URL = `http://127.0.0.1:${port}/v1`;
  try {
    serverHandle = await startTestServer(cfg.port, cfg.dbUrl, cfg.oscPort);
  } finally {
    names.forEach((name, at) => {
      const value = saved[at];
      if (value === undefined) delete process.env[name];
      else process.env[name] = value;
    });
  }
});

test.afterAll(async () => {
  await stopServer(serverHandle);
  serverHandle = undefined;
  await new Promise<void>((resolve) => (fake ? fake.close(() => resolve()) : resolve()));
});

const sheet = (page: Page) => page.locator('[data-role="person-sheet"]');
const role = (page: Page, name: string) => sheet(page).locator(`[data-role="${name}"]`);
const mark = (page: Page, number: number, id: string) =>
  verse(page, number).locator(`[data-role="bible-person"][data-person="${id}"]`);
const relative = (page: Page, id: string) =>
  sheet(page).locator(`[data-role="person-relative"][data-person="${id}"]`);
const title = (page: Page, name: string) =>
  expect(sheet(page).getByRole("heading", { level: 2 })).toHaveText(name);

test("phone: a name opens the years, the family tree, the AI text and the verses by book", async ({
  browser,
}) => {
  const opened = await openStudy(browser, baseURL, PHONE_390, SEB_RUT_4, "slk-seb:RUT.4");
  const { page } = opened;
  await mark(page, 22, DAVID).tap();
  await expect(sheet(page)).toHaveAttribute("data-state", "ready");
  expect(new URL(page.url()).searchParams.get("s")).toBe(`osoba-${DAVID}`);
  await title(page, "Dávid");
  await expect(role(page, "person-when")).toHaveText("Žil okolo 1040 – 970 pred Kr.");
  await expect(role(page, "person-facts")).toContainText("kráľ · z kmeňa Júda");

  // The whole screen of a phone, as the place sheet (#1100).
  const box = await sheet(page).boundingBox();
  expect(box?.height ?? 0).toBeGreaterThanOrEqual(PHONE_390.viewport.height - 1);

  // The forefathers, folded in the middle until asked for.
  await expect(relative(page, "jesse-rut-4-17")).toContainText("otec");
  await expect(relative(page, "obed-rut-4-17")).toBeVisible();
  await expect(relative(page, "abraham-gen-11-26")).toHaveCount(0);
  await role(page, "person-fathers-more").tap();
  await expect(relative(page, "abraham-gen-11-26")).toBeVisible();
  await expect(role(page, "person-fathers-more")).toHaveCount(0);

  // The children by their mothers; the heirs of the line are marked.
  await expect(role(page, "person-tree")).toContainText("Matka: Batšeba");
  await expect(relative(page, "solomon-2sa-5-14").locator("svg")).toHaveCount(1);
  await expect(relative(page, "solomon-2sa-5-14")).toHaveClass(/study-tree__chip--heir/);
  await expect(role(page, "person-descendant")).toContainText("Ježiš Kristus");

  // The text is made at the first opening, its references are links.
  await expect(role(page, "person-story")).toContainText("Vydanie 1. Najmladší syn Izaja");
  await expect(role(page, "person-story-note")).toContainText("Uložené ");
  await expect(role(page, "person-story").locator('[data-role="place-text-ref"]')).toHaveText([
    "1 Sam 16:11–13",
    "2 Sam 5:4",
  ]);
  await role(page, "person-story-update").tap();
  await expect(role(page, "person-story")).toContainText("Vydanie 2.");
  expect(made).toBe(2);

  // The verses by book, with the years of the chapters.
  const books = role(page, "person-book");
  await expect(books.first()).toContainText("Rút");
  await expect(books.nth(1)).toHaveAttribute("data-book", "1SA");
  await expect(books.nth(1).locator("h4")).toContainText("pred Kr.");
  const chips = books.nth(1).locator('[data-role="person-verse"]');
  const few = await chips.count();
  await books.nth(1).locator('[data-role="person-verses-more"]').tap();
  expect(await chips.count()).toBeGreaterThan(few);

  // Nothing wider than the phone.
  const overflow = await sheet(page)
    .locator(".study-sheet__body")
    .evaluate((el) => el.scrollWidth - el.clientWidth);
  expect(overflow).toBeLessThanOrEqual(0);

  // Stored: the second opening asks the AI nothing.
  await page.goBack();
  await expect(sheet(page)).toHaveCount(0);
  await mark(page, 22, DAVID).tap();
  await expect(role(page, "person-story")).toContainText("Vydanie 2.");
  expect(made).toBe(2);
  await finish(opened);
});

test("phone: a relative opens, Back returns to the person as they were, the cross leaves them all", async ({
  browser,
}) => {
  const opened = await openStudy(browser, baseURL, PHONE_390, SEB_RUT_4, "slk-seb:RUT.4");
  const { page } = opened;
  await mark(page, 22, DAVID).tap();
  await expect(role(page, "person-story")).toContainText("Najmladší syn");
  await role(page, "person-fathers-more").tap();
  const body = sheet(page).locator(".study-sheet__body");
  const offset = () => body.evaluate((el) => Math.round(el.scrollTop));
  await relative(page, "solomon-2sa-5-14").evaluate((el) => el.scrollIntoView({ block: "center" }));
  await body.evaluate((el) => (el.scrollTop = Math.floor(el.scrollTop)));
  const left = await offset();
  expect(left).toBeGreaterThan(100);

  await relative(page, "solomon-2sa-5-14").tap();
  await title(page, "Šalamún");
  await expect(relative(page, DAVID)).toContainText("otec");
  await expect.poll(offset, { message: "a new person starts at the top" }).toBe(0);

  await page.goBack();
  await title(page, "Dávid");
  await expect(relative(page, "abraham-gen-11-26"), "the fold is still open").toBeVisible();
  await expect.poll(offset).toBe(left);

  // A verse, and Back to the person.
  await role(page, "person-verse").first().tap();
  await expect(sheet(page)).toHaveCount(0);
  await page.goBack();
  await title(page, "Dávid");

  // Two people deep, one ✕ leads back to the text.
  await relative(page, "jesse-rut-4-17").tap();
  await title(page, "Izaj");
  await sheet(page).locator('[data-role="study-sheet-close"]').tap();
  await expect(sheet(page)).toHaveCount(0);
  await expectChapter(page, "slk-seb:RUT.4");
  await finish(opened);
});

test("desktop: a cold link opens a person; the keyboard opens a name", async ({ browser }) => {
  const opened = await openStudy(
    browser,
    baseURL,
    { viewport: { width: 1280, height: 800 } },
    `${SEB_RUT_4}&s=osoba-boaz-rut-2-1`,
    "slk-seb:RUT.4",
  );
  const { page } = opened;
  await title(page, "Bóaz");
  await expect(role(page, "person-tree")).toContainText("Matka: Rút");
  // The brothers and sisters fold out and in again.
  await relative(page, "obed-rut-4-17").click();
  await relative(page, "jesse-rut-4-17").click();
  await relative(page, DAVID).click();
  await title(page, "Dávid");
  const siblings = role(page, "person-siblings");
  await expect(siblings).toHaveAttribute("aria-expanded", "false");
  await siblings.click();
  await expect(relative(page, "eliab-1sa-16-6")).toBeVisible();
  await siblings.click();
  await expect(relative(page, "eliab-1sa-16-6")).toHaveCount(0);
  // The list started on a sheet: one ✕ still leaves all four people.
  await sheet(page).locator('[data-role="study-sheet-close"]').click();
  await expect(sheet(page)).toHaveCount(0);
  await mark(page, 22, DAVID).focus();
  await page.keyboard.press("Enter");
  await title(page, "Dávid");
  await finish(opened);
});

// #1130, the owner's chapter: neither Hiram nor "the Tyrian" could be tapped.
test("phone: Hiram, who has no family in the data, and the Tyrian open", async ({ browser }) => {
  const opened = await openStudy(
    browser,
    baseURL,
    PHONE_390,
    "/ui/study?t=slk-seb&p=1KI.7",
    "slk-seb:1KI.7",
  );
  const { page } = opened;
  await mark(page, 13, "hiram-1ki-7-13").tap();
  await title(page, "Chíram");
  await expect(role(page, "person-facts")).toContainText("remeselník z Týru");
  await expect(role(page, "person-story")).toContainText("Vydanie");
  await expect(role(page, "person-tree"), "no family, no family tree").toHaveCount(0);
  await expect(role(page, "person-verses")).toBeVisible();
  await sheet(page).locator('[data-role="study-sheet-close"]').tap();
  await expect(
    verse(page, 13).locator('[data-role="bible-place"][data-place="a160272"]'),
  ).toHaveText("Týrčana");
  await finish(opened);
});
