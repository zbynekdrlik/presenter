/**
 * A page's live socket in the hands of the test: it can be made deaf (what the
 * server says meanwhile is lost for good) and broken, so that the page has to
 * connect again. The operator's page also holds the socket of the small stage
 * picture inside it, so a test names the surface it means.
 */
import { expect, type Page, type WebSocketRoute } from "@playwright/test";

export type LiveLine = {
  /** The page's sockets so far, the newest last. */
  routes: WebSocketRoute[];
  deaf: Set<WebSocketRoute>;
  /** Messages that reached the page. */
  frames: number;
};

/** Relay the page's `/live/ws` of `surface` (all of them when none is named). */
export async function routeLive(page: Page, surface?: string): Promise<LiveLine> {
  const line: LiveLine = { routes: [], deaf: new Set(), frames: 0 };
  await page.routeWebSocket(/\/live\/ws/, (ws: WebSocketRoute) => {
    const server = ws.connectToServer();
    const asks = new URL(ws.url()).searchParams;
    if (surface && (asks.get("surface") !== surface || asks.has("preview"))) return;
    line.routes.push(ws);
    server.onMessage((message) => {
      if (line.deaf.has(ws)) return;
      line.frames += 1;
      ws.send(message);
    });
  });
  return line;
}

/** The socket has delivered a frame (one without any does not count as a
 *  connect), then stops hearing: what is published next is missed. */
export async function goDeaf(line: LiveLine): Promise<WebSocketRoute> {
  await expect.poll(() => line.frames, { timeout: 10_000 }).toBeGreaterThan(0);
  const dying = line.routes[line.routes.length - 1];
  line.deaf.add(dying);
  return dying;
}

/** The deaf socket breaks, and the page has opened another one. */
export async function reconnect(line: LiveLine, dying: WebSocketRoute): Promise<void> {
  const before = line.routes.length;
  await dying.close({ code: 4000, reason: "reset" });
  await expect.poll(() => line.routes.length, { timeout: 20_000 }).toBeGreaterThan(before);
}
