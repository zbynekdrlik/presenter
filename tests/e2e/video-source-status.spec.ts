import { test, expect } from "@playwright/test";
import {
  deriveTestConfig,
  refreshDevData,
  startTestServer,
  stopServer,
  type ServerHandle,
} from "./support";

// #546 — the settings page must SAY why a mapped NDI source is not showing video.
//
// At PP an operator mapped `cgpp → RESOLUME-PP (cg-obs)`, activated it, and the stage
// stayed blank with no explanation anywhere in the UI. The sending machine simply was
// not broadcasting that name. Hours went into the (genuinely broken) encoder chain
// before the log revealed it. The server knew all along; nothing told the human.
//
// This spec runs on the DEFAULT lane, whose HOST may or may not have libndi: the
// GitHub runners do not, dev2 — where the same suite is run before a merge — does. So
// it asserts the contract that must hold EITHER WAY and takes its branch from what the
// server reports about itself:
//
//   * blind server (no SDK) → `unknown` / "NDI unavailable". It must NEVER say "not
//     found on the network" about a network it cannot see; that sends the operator off
//     to check a sending machine that is perfectly fine.
//   * seeing server        → a name nobody broadcasts reads `not-found`, with the hint
//     and the list of what IS on the air. That is the PP reproduction.
//
// Hard-coding the SDK-less branch made this spec pass on CI and fail on dev2 — a guard
// that is green on only one host is not a guard. The full synthetic reproduction (a
// mapped ghost name while a REAL NDI sender is on the air) is in
// `ndi-source-status.spec.ts`, on the self-hosted lane.

test.describe.configure({ timeout: 180_000 });

/** A name nothing on any of our networks broadcasts. */
const GHOST = "GHOST-SOURCE (nope)";

let server: ServerHandle | undefined;
let baseURL = "";
let dbUrl = "";
let port = 0;

test.beforeAll(async ({}, testInfo) => {
  const cfg = deriveTestConfig(testInfo);
  baseURL = cfg.baseURL;
  dbUrl = cfg.dbUrl;
  port = cfg.port;
  await refreshDevData(dbUrl);
  server = await startTestServer(port, dbUrl, cfg.oscPort);
});

test.afterAll(async () => {
  await stopServer(server);
  server = undefined;
});

async function createSource(request: any, label: string, ndiName: string) {
  const res = await request.post(
    new URL("/integrations/video-sources", baseURL).toString(),
    { data: { label, ndiName } },
  );
  expect(res.status()).toBe(200);
  return await res.json();
}

async function readStatus(request: any) {
  const res = await request.get(
    new URL("/integrations/video-sources/status", baseURL).toString(),
  );
  expect(res.status()).toBe(200);
  return await res.json();
}

test("status endpoint joins the rows, the network and the pipelines", async ({
  request,
}) => {
  const source = await createSource(request, "cgpp", GHOST);

  const body = await readStatus(request);

  const entry = body.sources.find((s: any) => s.id === source.id);
  expect(
    entry,
    "the created source must appear in the status snapshot",
  ).toBeTruthy();
  expect(entry.ndiName).toBe(GHOST);

  if (body.ndiAvailable) {
    // The PP case: the mapped name is simply not being broadcast.
    expect(body.discovered).not.toContain(GHOST);
    expect(entry.state).toBe("not-found");
  } else {
    // A blind server says so — it never accuses a sender it cannot see.
    expect(body.discovered).toEqual([]);
    expect(entry.state).toBe("unknown");
  }
});

test("the settings card shows the source's status badge", async ({
  page,
  request,
}) => {
  const errors: string[] = [];
  page.on("console", (m) => {
    if (m.type() === "error") errors.push(m.text());
  });

  const source = await createSource(request, "cam-status", GHOST);
  const ndiAvailable: boolean = (await readStatus(request)).ndiAvailable;

  await page.goto(new URL("/ui/settings", baseURL).toString());
  await page.waitForSelector('body[data-wasm-ready="true"]', {
    timeout: 60_000,
  });

  const badge = page.locator(
    `[data-role="video-source-status"][data-source-id="${source.id}"]`,
  );
  const hint = page.locator(
    `[data-role="video-source-hint"][data-source-id="${source.id}"]`,
  );

  if (ndiAvailable) {
    await expect(badge).toHaveText("Nie je v sieti", {
      timeout: 30_000,
    });
    await expect(badge).toHaveAttribute("data-state", "not-found");
    // The sentence that would have ended the PP outage in a minute.
    await expect(hint).toContainText("nie je v sieti", { timeout: 30_000 });
    // And what IS on the air, right there, to compare the mapped name against.
    await expect(page.locator('[data-role="ndi-discovered"]')).toHaveCount(1);
  } else {
    await expect(badge).toHaveText("NDI nedostupné", { timeout: 30_000 });
    await expect(badge).toHaveAttribute("data-state", "unknown");
    // Nothing can be discovered without the SDK, so the "on the network now" line must
    // not be there claiming an empty network.
    await expect(page.locator('[data-role="ndi-discovered"]')).toHaveCount(0);
  }

  // The card HEADER must agree with the server, and must never sit on the red failure
  // copy — it used to be a bool initialised to false, so a healthy server painted "NDI
  // Unavailable" on every load until the first poll landed.
  const headerBadge = page.locator('[data-role="ndi-header-badge"]');
  await expect(headerBadge).toHaveText(
    ndiAvailable ? "NDI dostupné" : "NDI nedostupné",
    { timeout: 30_000 },
  );

  expect(errors, `console errors: ${errors.join(" | ")}`).toEqual([]);
});

// The row's dot and ACTIVE/Activate button used to come from a list only THIS tab
// refetches — so an activation from anywhere else (a second tab, Companion) left the row
// contradicting its own badge until a manual reload. They now come from the same polled
// status the badge does.
test("the row's active state follows the server, not this tab's own actions", async ({
  page,
  request,
}) => {
  const source = await createSource(request, "cam-elsewhere", GHOST);

  await page.goto(new URL("/ui/settings", baseURL).toString());
  await page.waitForSelector('body[data-wasm-ready="true"]', {
    timeout: 60_000,
  });

  const row = page.locator(
    `[data-role="video-source-row"][data-source-id="${source.id}"]`,
  );
  // #875 H4: one "Aktívny" toggle; its state is data-state + aria-pressed.
  const toggle = row.locator('[data-role="video-source-active"]');
  await expect(toggle).toHaveAttribute("data-state", "off", {
    timeout: 30_000,
  });
  await expect(toggle).toHaveAttribute("aria-pressed", "false");

  // Activate OUT OF BAND — as another operator's tab or Companion would. A source whose
  // broadcaster is silent still ACTIVATES (#448), with or without the NDI SDK, so this is
  // deterministic on both lanes.
  const res = await request.post(
    new URL(
      `/integrations/video-sources/${source.id}/activate`,
      baseURL,
    ).toString(),
  );
  expect(res.status()).toBe(200);
  const entry = (await readStatus(request)).sources.find(
    (s: any) => s.id === source.id,
  );
  expect(entry.isActive, "the server considers the source active").toBe(true);

  // No reload, no click in this tab: the 5s poll alone must bring the row in line.
  await expect(toggle).toHaveAttribute("data-state", "on", {
    timeout: 30_000,
  });
  await expect(toggle).toHaveAttribute("aria-pressed", "true");
  await expect(row.locator(".settings__source-dot--active")).toHaveCount(1);
});

// #925 — SNV: SP-program was on the network (the finder listed it at its Dante address
// 10.77.7.107) but this server could not connect, and the row read exactly like a
// sender with NDI switched off. The server now reports `unreachable` + the finder's
// address while the silent streak lasts. Neither CI lane has a multi-homed sender, so
// the server's answer is rewritten in the browser (the real response, one entry
// changed) — the server half is pinned by the tests of presenter-cameras. The same
// goes for a source this server could not start.
test("an unreachable source names the address, and clears once it streams", async ({
  page,
  request,
}) => {
  const errors: string[] = [];
  page.on("console", (m) => {
    if (m.type() === "error" || m.type() === "warning") errors.push(m.text());
  });

  const source = await createSource(request, "sp-program", GHOST);
  // The wire contract: every entry carries `unreachableAddress` (null unless unreachable).
  const real = (await readStatus(request)).sources.find(
    (s: any) => s.id === source.id,
  );
  expect(real).toHaveProperty("unreachableAddress", null);

  let served: {
    state: string;
    unreachableAddress: string | null;
    detail: string | null;
  } = {
    state: "unreachable",
    unreachableAddress: "10.77.7.107:5961",
    detail: null,
  };
  await page.route("**/integrations/video-sources/status", async (route) => {
    const response = await route.fetch();
    const body = await response.json();
    body.sources = body.sources.map((s: any) =>
      s.id === source.id ? { ...s, isActive: true, ...served } : s,
    );
    await route.fulfill({ response, json: body });
  });

  await page.goto(new URL("/ui/settings", baseURL).toString());
  await page.waitForSelector('body[data-wasm-ready="true"]', {
    timeout: 60_000,
  });

  const badge = page.locator(
    `[data-role="video-source-status"][data-source-id="${source.id}"]`,
  );
  const hint = page.locator(
    `[data-role="video-source-hint"][data-source-id="${source.id}"]`,
  );
  await expect(badge).toHaveText("Nedá sa pripojiť", { timeout: 30_000 });
  await expect(badge).toHaveAttribute("data-state", "unreachable");
  await expect(badge).toHaveClass(/settings__status--unreachable/);
  await expect(hint).toContainText(
    "Zdroj je v sieti, ale nedá sa pripojiť (adresa 10.77.7.107:5961).",
  );

  // This server cannot start it: it says so and why, and nobody goes to the sender.
  served = {
    state: "failed",
    unreachableAddress: null,
    detail: "no hardware encoder",
  };
  await expect(badge).toHaveText("Nespustil sa", { timeout: 30_000 });
  await expect(badge).toHaveClass(/settings__status--failed/);
  await expect(hint).toContainText("Chyba je v tomto serveri");
  const row = page.locator(
    `[data-role="video-source-row"][data-source-id="${source.id}"]`,
  );
  await expect(row.locator('[data-role="video-source-detail"]')).toHaveText(
    "no hardware encoder",
  );

  // It works again: the next poll says live, the hint goes away.
  served = { state: "live", unreachableAddress: null, detail: null };
  await expect(badge).toHaveText("Naživo", { timeout: 30_000 });
  await expect(badge).toHaveAttribute("data-state", "live");
  await expect(hint).toHaveCount(0);

  expect(errors, `console errors: ${errors.join(" | ")}`).toEqual([]);
});
