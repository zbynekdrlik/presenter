import { execFileSync } from "child_process";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "fs";
import { createServer, type AddressInfo } from "net";
import os from "os";
import path from "path";
import { chromium, expect, test, type Browser } from "@playwright/test";
import {
  attachConsoleErrorCollector,
  deriveTestConfig,
  refreshDevData,
  startTestServer,
  stopServer,
  type ServerHandle,
} from "./support";

// #1011: the tablet over the server's own HTTPS. Certificate checks stay ON:
// the spec makes a CA for this run and adds it to a certificate store of its
// own (a fake HOME with an NSS database, which Chromium on Linux reads), so
// nothing on the machine changes. The public name is mapped to loopback inside
// the browser only. The server gets the CA's certificate as its stored one and
// no DNS token, so it never asks any certificate authority.
//
// Needs `openssl` and `certutil` (libnss3-tools); a missing one fails the spec.

const NAME = "app.presenter.test";

test.describe.configure({ timeout: 180_000 });

let serverHandle: ServerHandle | undefined;
let baseURL: string;
let httpsURL: string;
let dir: string;

test.beforeAll(async ({}, testInfo) => {
  const config = deriveTestConfig(testInfo);
  baseURL = config.baseURL;
  dir = mkdtempSync(path.join(os.tmpdir(), "presenter-https-"));
  makeCertificates();
  await refreshDevData(config.dbUrl);
  // Another program can take the free port before the server does. The server
  // then says so on /healthz: start it again with another port.
  for (let attempt = 1; ; attempt++) {
    const port = await freePort();
    httpsURL = `https://${NAME}:${port}`;
    serverHandle = await startWithPort(port, config);
    const https = await settled();
    if (!https.listenError) return;
    await stopServer(serverHandle);
    serverHandle = undefined;
    if (attempt === 3) throw new Error(`no HTTPS port after 3 tries: ${https.listenError}`);
  }
});

async function startWithPort(
  port: number,
  config: ReturnType<typeof deriveTestConfig>,
): Promise<ServerHandle> {
  const env = {
    PRESENTER_TLS_NAME: NAME,
    PRESENTER_TLS_PORT: String(port),
    PRESENTER_TLS_DIR: path.join(dir, "tls"),
  };
  Object.assign(process.env, env);
  try {
    return await startTestServer(config.port, config.dbUrl, config.oscPort);
  } finally {
    for (const name of Object.keys(env)) delete process.env[name];
  }
}

/** `/healthz`'s `https` once the port is open or could not be opened. */
async function settled(): Promise<{ states: string[]; listenError: string | null }> {
  let https = { states: [] as string[], listenError: null as string | null };
  await expect
    .poll(async () => {
      https = (await (await fetch(`${baseURL}/healthz`)).json()).https;
      const closed = ["noCertificate", "notListening"];
      return https.listenError !== null || !https.states.some((state) => closed.includes(state));
    })
    .toBe(true);
  return https;
}

test.afterAll(async () => {
  await stopServer(serverHandle);
  serverHandle = undefined;
  if (dir) rmSync(dir, { recursive: true, force: true });
});

/** A port nothing listens on right now. */
async function freePort(): Promise<number> {
  const server = createServer();
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", () => resolve()));
  const { port } = server.address() as AddressInfo;
  await new Promise<void>((resolve) => server.close(() => resolve()));
  return port;
}

/**
 * In `dir`: a CA, its certificate for NAME where the server keeps its own
 * (`tls/<NAME>/certificate.sealed`, plain text on Linux), and the home folder of a
 * browser that trusts the CA.
 */
function makeCertificates(): void {
  const openssl = (...args: string[]) => execFileSync("openssl", args, { cwd: dir, stdio: "pipe" });
  const newKey = ["-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:prime256v1", "-nodes"];
  openssl(
    ...["req", "-x509", ...newKey, "-keyout", "ca.key", "-out", "ca.pem", "-days", "2"],
    ...["-subj", "/CN=presenter E2E CA", "-addext", "keyUsage=critical,keyCertSign"],
  );
  openssl("req", ...newKey, "-keyout", "leaf.key", "-out", "leaf.csr", "-subj", `/CN=${NAME}`);
  writeFileSync(
    path.join(dir, "leaf.ext"),
    `subjectAltName=DNS:${NAME}\nextendedKeyUsage=serverAuth\nkeyUsage=critical,digitalSignature\n`,
  );
  openssl(
    ...["x509", "-req", "-in", "leaf.csr", "-CA", "ca.pem", "-CAkey", "ca.key"],
    ...["-CAcreateserial", "-days", "30", "-extfile", "leaf.ext", "-out", "leaf.pem"],
  );
  const read = (file: string) => readFileSync(path.join(dir, file), "utf8");
  const store = path.join(dir, "tls", NAME);
  mkdirSync(store, { recursive: true, mode: 0o700 });
  writeFileSync(
    path.join(store, "certificate.sealed"),
    read("leaf.key") + read("leaf.pem") + read("ca.pem"),
    { mode: 0o600 },
  );
  for (const home of ["trusting", "plain"]) {
    const database = path.join(dir, home, ".pki", "nssdb");
    mkdirSync(database, { recursive: true });
    const certutil = (...args: string[]) =>
      execFileSync("certutil", ["-d", `sql:${database}`, ...args], { stdio: "pipe" });
    certutil("-N", "--empty-password");
    if (home === "trusting") {
      certutil("-A", "-n", "presenter E2E CA", "-t", "C,,", "-i", path.join(dir, "ca.pem"));
    }
  }
}

/** A browser with the certificate store of `home`; NAME is this machine. */
function launch(home: "trusting" | "plain"): Promise<Browser> {
  return chromium.launch({
    env: { ...process.env, HOME: path.join(dir, home) } as Record<string, string>,
    args: [`--host-resolver-rules=MAP ${NAME} 127.0.0.1`],
  });
}

test("the tablet switches a verse over local HTTPS with a clean console", async ({ request }) => {
  const health = async () => (await (await request.get(`${baseURL}/healthz`)).json()).https;
  // It works, and it says that an old iPad does not know this CA.
  await expect.poll(async () => (await health())?.states).toEqual(["certificateProblem"]);
  expect(await health()).toMatchObject({
    name: NAME,
    certificate: { daysLeft: 29 },
    problem: expect.stringContaining("old devices do not trust the certificate"),
  });

  const name = `Local HTTPS ${Date.now()}`;
  const post = async (url: string, data: object) => {
    const response = await request.post(`${baseURL}${url}`, { data, timeout: 60_000 });
    expect(response.ok(), `${url}: ${response.status()}`).toBe(true);
    return response.json();
  };
  const { id } = await post("/bible/presentations", { name });
  const { slides } = await post("/bible/resolve", {
    mainTranslation: "eng-kjv",
    book: "John",
    bookCode: "JHN",
    chapter: 3,
    verseStart: 1,
    verseEnd: 18,
  });
  await post(`/bible/presentations/${id}/append`, { slides });
  expect(slides.length).toBeGreaterThan(1);

  const browser = await launch("trusting");
  try {
    const page = await browser.newPage();
    const errors: string[] = [];
    attachConsoleErrorCollector(page, errors);
    const sockets: string[] = [];
    page.on("websocket", (socket) => sockets.push(socket.url()));

    const response = await page.goto(`${httpsURL}/ui/tablet`);
    expect(response?.status()).toBe(200);
    expect((await response?.securityDetails())?.issuer).toBe("presenter E2E CA");
    await page.waitForSelector('body[data-wasm-ready="true"]', { timeout: 30_000 });
    // A trusted origin: the Home Screen app's service worker installs here.
    // (Not `serviceWorker.ready`: its scope, /ui/tablet/, leaves out /ui/tablet.)
    expect(await page.evaluate(() => window.isSecureContext)).toBe(true);
    await expect
      .poll(() =>
        page.evaluate(async () => {
          const workers = await navigator.serviceWorker.getRegistrations();
          return workers.map((worker) => worker.active?.scriptURL);
        }),
      )
      .toEqual([`${httpsURL}/ui/tablet/sw.js`]);
    const mode = await page.evaluate(async () => (await fetch("/api/network-mode")).json());
    expect(mode).toEqual({ mode: "local" });

    await page.locator(`[data-role="presentation-button"][data-presentation-id="${id}"]`).click();
    const cards = page.locator('[data-role="tablet-slide"]');
    await expect(cards).toHaveCount(slides.length);
    for (const index of [0, 1]) {
      await cards.nth(index).click();
      await expect(cards.nth(index)).toHaveClass(/is-active/);
      await expect
        .poll(async () => {
          const shown = await request.get(`${baseURL}/bible/active-slide`);
          return JSON.stringify(await shown.json());
        })
        .toContain(slides[index].bibleMainReference);
    }
    expect(sockets.length).toBeGreaterThan(0);
    for (const socket of sockets) {
      expect(socket.startsWith(`wss://${new URL(httpsURL).host}/`), socket).toBe(true);
    }
    expect(errors).toEqual([]);
  } finally {
    await browser.close();
  }
});

test("a browser that does not trust the CA refuses the page (the checks are on)", async () => {
  const browser = await launch("plain");
  try {
    const page = await browser.newPage();
    await expect(page.goto(`${httpsURL}/ui/tablet`)).rejects.toThrow(
      "net::ERR_CERT_AUTHORITY_INVALID",
    );
  } finally {
    await browser.close();
  }
});
