/**
 * What the operator page asks and says is its own (#1142): a question lies over
 * the dialog it was asked from, and the page goes on under it. A browser's own
 * question stops the page, and with it the line on which the hall's slides come.
 */
import { test, expect, type Page } from "@playwright/test";
import { answer, attachConsoleErrorCollector, useTestServer } from "./support";

test.describe.configure({ timeout: 120_000 });

const app = useTestServer();

const role = (page: Page, name: string) => page.locator(`[data-role="${name}"]`);

async function newPlaylist(name: string): Promise<string> {
  const made = await fetch(`${app.baseURL}/playlists`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ name, showInDashboard: true }),
  });
  expect(made.ok, `POST /playlists: ${made.status}`).toBe(true);
  return (await made.json()).id;
}

async function playlistNames(): Promise<string[]> {
  const all = (await (await fetch(`${app.baseURL}/playlists`)).json()) as { name: string }[];
  return all.map((playlist) => playlist.name);
}

/** The dialog of the playlist `name`, opened from the list. */
async function openPlaylist(page: Page, name: string): Promise<void> {
  await page.goto(`${app.baseURL}/ui/operator`);
  await page.waitForSelector('body[data-wasm-ready="true"]', { state: "attached" });
  const row = page.locator("li", { has: page.locator(`[data-role="playlist-item"]`, { hasText: name }) });
  await row.locator('[data-action="playlist-edit"]').click();
  await expect(role(page, "playlist-edit-modal")).toHaveAttribute("data-open", "true");
  await expect(role(page, "playlist-edit-name")).toHaveValue(name);
}

test("a question lies over its dialog, and only the key that does it does it", async ({ page }) => {
  const messages: string[] = [];
  attachConsoleErrorCollector(page, messages);
  const name = `Skúšobný zoznam ${Date.now()}`;
  await newPlaylist(name);
  await openPlaylist(page, name);
  const question = role(page, "question");
  const remove = role(page, "playlist-edit-delete");

  // Escape closes the question alone, and the keyboard is where it was before.
  await remove.click();
  await expect(question).toHaveAttribute("data-open", "true");
  await expect(question).toContainText(name);
  await expect(role(page, "question-yes")).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(question).toHaveAttribute("data-open", "false");
  await expect(role(page, "playlist-edit-modal")).toHaveAttribute("data-open", "true");
  await expect(remove).toBeFocused();

  // Enter that is still held from the key that asked is no answer.
  await page.keyboard.down("Enter");
  await expect(question).toHaveAttribute("data-open", "true");
  await page.keyboard.down("Enter");
  await page.keyboard.down("Enter");
  await expect(question).toHaveAttribute("data-open", "true");
  await page.keyboard.up("Enter");
  await answer(page, false);
  expect(await playlistNames(), "nothing was taken away yet").toContain(name);

  await remove.click();
  await answer(page, true);
  await expect(role(page, "playlist-edit-modal")).toHaveAttribute("data-open", "false");
  await expect(role(page, "toast")).toHaveAttribute("data-variant", "success");
  await expect.poll(playlistNames).not.toContain(name);
  expect(messages).toEqual([]);
});

test("while a question waits, what happens in the hall comes to the page", async ({ page }) => {
  const messages: string[] = [];
  attachConsoleErrorCollector(page, messages);
  const name = `Čakajúci zoznam ${Date.now()}`;
  await newPlaylist(name);
  await openPlaylist(page, name);
  await role(page, "playlist-edit-delete").click();
  await expect(role(page, "question")).toHaveAttribute("data-open", "true");

  const layouts = role(page, "stage-layout-select");
  const other = (await layouts.inputValue()) === "timer" ? "worship-snv" : "timer";
  const changed = await fetch(`${app.baseURL}/stage/layout`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code: other }),
  });
  expect(changed.ok).toBe(true);
  await expect(layouts).toHaveValue(other);
  await expect(role(page, "question"), "the question still waits").toHaveAttribute("data-open", "true");
  await answer(page, false);
  expect(messages).toEqual([]);
});

test("what failed is said as an alert, in the one place for messages", async ({ page }) => {
  const name = `Nezmazateľný zoznam ${Date.now()}`;
  await newPlaylist(name);
  await openPlaylist(page, name);
  await page.route("**/playlists/*", (route) =>
    route.request().method() === "DELETE" ? route.fulfill({ status: 500, body: "nejde to" }) : route.continue(),
  );
  await role(page, "playlist-edit-delete").click();
  await answer(page, true);
  await expect(role(page, "toast")).toHaveCount(1);
  await expect(role(page, "toast")).toHaveAttribute("data-variant", "error");
  await expect(role(page, "toast").getByRole("alert")).not.toBeEmpty();
  // The dialog stays, so it can be tried again.
  await expect(role(page, "playlist-edit-modal")).toHaveAttribute("data-open", "true");
  expect(await playlistNames()).toContain(name);
});
