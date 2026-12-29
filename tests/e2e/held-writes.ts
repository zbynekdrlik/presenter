/**
 * A line to the server on which chosen writes hang for good.
 *
 * `page.route` cannot stand in for it when the page then goes: the browser
 * drops a request it has handed to Playwright, also one sent with `keepalive`,
 * so a text sent in the page's last moment was lost by the test (3 of 40 runs)
 * and never by the page (0 of 40 on a real line).
 */
import { createServer, request, type IncomingMessage } from "node:http";
import { connect, type AddressInfo } from "node:net";

export interface HeldWrites {
  /** Where the page opens the server. */
  readonly baseURL: string;
  /** How many writes hang. */
  readonly held: number;
  close(): Promise<void>;
}

/** Stands in front of `target`; a write whose JSON body `holds` never gets an answer. */
export async function holdWrites(target: string, holds: (path: string, body: any) => boolean): Promise<HeldWrites> {
  const { hostname, port } = new URL(target);
  let held = 0;

  const isHeld = (asked: IncomingMessage, body: Buffer): boolean =>
    asked.method !== "GET" && body.length > 0 && holds(asked.url ?? "", JSON.parse(body.toString()));

  const server = createServer(async (asked, answer) => {
    const parts: Buffer[] = [];
    for await (const part of asked) parts.push(part as Buffer);
    const body = Buffer.concat(parts);
    if (isHeld(asked, body)) {
      held += 1;
      return;
    }
    const { method, url: path, headers } = asked;
    const passed = request({ hostname, port, method, path, headers }, (got) => {
      answer.writeHead(got.statusCode ?? 502, got.headers);
      got.pipe(answer);
    });
    passed.on("error", () => answer.destroy());
    passed.end(body);
  });
  // The live line goes through as it is.
  server.on("upgrade", (asked, socket, first) => {
    const passed = connect(Number(port), hostname, () => {
      const lines = asked.rawHeaders.flatMap((value, at, all) => (at % 2 ? [] : [`${value}: ${all[at + 1]}`]));
      passed.write(`${asked.method} ${asked.url} HTTP/1.1\r\n${lines.join("\r\n")}\r\n\r\n`);
      passed.write(first);
      passed.pipe(socket).pipe(passed);
    });
    passed.on("error", () => socket.destroy());
    socket.on("error", () => passed.destroy());
  });

  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  return {
    baseURL: `http://127.0.0.1:${(server.address() as AddressInfo).port}`,
    get held() {
      return held;
    },
    close: () =>
      new Promise((resolve) => {
        server.close(() => resolve());
        server.closeAllConnections();
      }),
  };
}
