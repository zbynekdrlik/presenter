/**
 * A page's live socket in the hands of the test: it can be made deaf (what the
 * server says meanwhile is lost for good) and broken, so that the page has to
 * connect again.
 */
import { expect, type Page, type WebSocketRoute } from "@playwright/test";

export type LiveLine = {
  /** The page's sockets so far, the newest last. */
  routes: WebSocketRoute[];
  deaf: Set<WebSocketRoute>;
  /** Messages that reached the page. */
  frames: number;
};

/** Relay the page's `/live/ws` of `surface`. The small pictures inside a page (the
 *  operator's stage, the outputs in the stream editor) have sockets of their own,
 *  which may come at any moment and are left alone. */
export async function routeLive(page: Page, surface: string): Promise<LiveLine> {
  const line: LiveLine = { routes: [], deaf: new Set(), frames: 0 };
  await page.routeWebSocket(/\/live\/ws/, (ws: WebSocketRoute) => {
    const server = ws.connectToServer();
    const asks = new URL(ws.url()).searchParams;
    if (asks.get("surface") !== surface || asks.has("preview")) return;
    line.routes.push(ws);
    server.onMessage((message) => {
      if (line.deaf.has(ws)) return;
      line.frames += 1;
      ws.send(message);
    });
  });
  return line;
}

/** The page hears `message` in place of every message of its type. */
export async function tellInstead(page: Page, message: { type: string; [field: string]: unknown }): Promise<void> {
  await page.routeWebSocket(/\/live\/ws/, (ws: WebSocketRoute) => {
    ws.connectToServer().onMessage((told) => {
      const { type } = JSON.parse(told.toString()) as { type: string };
      ws.send(type === message.type ? JSON.stringify(message) : told);
    });
  });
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
