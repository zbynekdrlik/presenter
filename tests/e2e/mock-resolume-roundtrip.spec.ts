/**
 * E2E test for issue #279: dev's outbound Resolume calls must hit the
 * embedded mock listener on 127.0.0.1:8091, NOT a real Resolume Arena.
 *
 * Skipped on prod builds (channel === "release") because the mock
 * isn't compiled into prod binaries.
 *
 * The mock's request log is on 127.0.0.1:8091/__mock/log. The test
 * runs from the CI runner which lives on the same machine as the dev
 * server, so 127.0.0.1 resolves to the dev server.
 */

import { test, expect } from "@playwright/test";
import { attachConsoleErrorCollector, useTestServer } from "./support";

test.describe.configure({ timeout: 180_000 });

const app = useTestServer();

test("dev resolume calls hit the mock, not real arena", async ({
  page,
  request,
}) => {
  const consoleMessages: string[] = [];
  page.on("console", (msg) => {
    if (msg.type() === "error" || msg.type() === "warning") {
      consoleMessages.push(`[${msg.type()}] ${msg.text()}`);
    }
  });

  // Skip on prod (release channel) — mock-integrations feature isn't built.
  const healthRes = await request.get(new URL("/healthz", app.baseURL).toString());
  expect(healthRes.ok()).toBeTruthy();
  const health = (await healthRes.json()) as { channel: string };
  if (health.channel === "release") {
    throw new Error("mock-integrations not built into release binaries");
  }

  // Verify the embedded mock is reachable.
  // If not, skip (e.g. binary built without mock-integrations feature).
  const mockLogUrl = "http://127.0.0.1:8091/__mock/log";
  let beforeRes: import("@playwright/test").APIResponse;
  try {
    beforeRes = await request.get(mockLogUrl, { timeout: 5_000 });
  } catch {
    throw new Error("mock-resolume not reachable — binary missing mock-integrations feature");
  }
  if (!beforeRes.ok()) {
    throw new Error("mock-resolume returned non-OK — not available in this build");
  }

  const beforeEntries = (await beforeRes.json()) as Array<{
    mock: string;
    method: string;
    path: string;
  }>;
  const beforeCount = beforeEntries.length;

  // Open the operator UI settings page so console capture is active.
  await page.goto(new URL("/ui/operator/settings", app.baseURL).toString());
  await page.waitForLoadState("networkidle");

  // Create a Resolume host pointing at the embedded mock (127.0.0.1:8091).
  // The fresh test DB has no hosts, so we add one here.
  const createRes = await request.post(
    new URL("/integrations/resolume/hosts", app.baseURL).toString(),
    {
      data: {
        label: "E2E mock roundtrip",
        host: "127.0.0.1",
        port: 8091,
        isEnabled: true,
      },
      headers: { "Content-Type": "application/json" },
    },
  );
  expect(createRes.ok()).toBeTruthy();
  const created = (await createRes.json()) as { id: string };
  const hostId = created.id;

  // POST test-connection — this causes presenter-server to call
  // GET /api/v1/product on 127.0.0.1:8091 (#808: never the whole
  // composition), which the embedded mock records in its request log.
  const testRes = await request.post(
    new URL(`/integrations/resolume/hosts/${hostId}/test`, app.baseURL).toString(),
  );
  expect(testRes.ok()).toBeTruthy();

  // Allow the async driver call to complete.
  await page.waitForTimeout(500);

  // Assert the mock log gained at least one resolume entry.
  const afterRes = await request.get(mockLogUrl);
  expect(afterRes.ok()).toBeTruthy();
  const afterEntries = (await afterRes.json()) as Array<{
    mock: string;
    method: string;
    path: string;
  }>;
  expect(afterEntries.length).toBeGreaterThan(beforeCount);

  const newEntries = afterEntries.slice(beforeCount);
  const resolumeEntries = newEntries.filter((e) => e.mock === "resolume");
  expect(resolumeEntries.length).toBeGreaterThan(0);

  // The next test has a wall of its own.
  const removed = await request.delete(
    new URL(`/integrations/resolume/hosts/${hostId}`, app.baseURL).toString(),
  );
  expect(removed.ok()).toBeTruthy();

  // Console must be clean.
  expect(consoleMessages).toEqual([]);
});

type Entry = { method: string; path: string; bodyPreview: string | null };

/**
 * The owner, 28.12.2026 (#1142): a word corrected in the slide that is on is on
 * the wall at once, like on the TVs, and the wall does not blend to it.
 */
test("a corrected word is written on the wall and starts no clip", async ({ page, request }) => {
  const errors: string[] = [];
  attachConsoleErrorCollector(page, errors);
  const at = (path: string) => new URL(path, app.baseURL).toString();
  const post = async <T>(path: string, data: unknown): Promise<T> => {
    const answer = await request.post(at(path), { data });
    expect(answer.ok(), `${path}: ${answer.status()}`).toBeTruthy();
    return (answer.status() === 204 ? undefined : await answer.json()) as T;
  };
  /** What the wall was told since `from`, without what only reads. */
  const told = async (from: number) => {
    const log = (await (await request.get("http://127.0.0.1:8091/__mock/log")).json()) as Entry[];
    return log.slice(from).filter((entry) => entry.method !== "GET");
  };
  const written = (entries: Entry[], words: string) =>
    entries.filter((entry) => (entry.bodyPreview ?? "").includes(words)).map((entry) => entry.path);
  const started = (entries: Entry[]) => entries.filter((entry) => entry.path.endsWith("/connect"));

  await post("/integrations/resolume/hosts", { label: "Stena", host: "127.0.0.1", port: 8091, isEnabled: true });
  const library = await post<{ id: string }>("/libraries", { name: "Oprava na stene" });
  const { presentation: song } = await post<{ presentation: { id: string; slides: { id: string }[] } }>(
    `/libraries/${library.id}/presentations`,
    { name: "Oprava", slides: [{ main: "Jednotka" }, { main: "Dvojka" }] },
  );
  await post("/stage/state", { presentationId: song.id, currentSlideId: song.slides[0].id });
  await expect.poll(async () => started(await told(0)).length).toBeGreaterThan(0);
  const [filled] = written(await told(0), "Jednotka");
  expect(filled).toMatch(/by-id\/100[12]$/);

  await page.addInitScript((id) => {
    sessionStorage.setItem("presenter:currentPresentationId", JSON.stringify(id));
  }, song.id);
  await page.goto(at("/ui/operator"));
  const slide = page.locator(`[data-slide-id="${song.slides[0].id}"]`);
  await expect(slide).toBeVisible({ timeout: 30_000 });
  await page.locator('[data-role="mode-toggle"][data-mode="edit"]').click();
  const field = slide.locator('textarea[data-field="main"]');
  const before = ((await (await request.get("http://127.0.0.1:8091/__mock/log")).json()) as Entry[]).length;
  await field.fill("Opravené");
  // Longer than a pause in the typing.
  await page.waitForTimeout(1_000);
  expect(written(await told(before), "Opravené"), "never in the middle of a word").toEqual([]);
  await field.blur();

  await expect.poll(async () => written(await told(before), "Opravené")).toEqual([filled]);
  // The first clip that starts after it is the next slide's.
  await post("/stage/state", { presentationId: song.id, currentSlideId: song.slides[1].id });
  await expect.poll(async () => started(await told(before)).length).toBeGreaterThan(0);
  const since = await told(before);
  const start = since.findIndex((entry) => entry.path.endsWith("/connect"));
  expect(written(since.slice(0, start), "Dvojka")).toHaveLength(1);
  expect(errors).toEqual([]);
});
