// The program that records the service (vswitcher), as presenter asks it (#1163):
// `GET /api/v1/state`, of which only `recording.active` matters. The test server
// is pointed at it through `PRESENTER_RECORDER_URL`.

import { createServer } from "node:http";
import type { AddressInfo } from "node:net";

export type FakeRecorder = {
  /** For `PRESENTER_RECORDER_URL`. */
  url: string;
  /** Whether the service is being recorded. */
  recording: boolean;
  stop(): Promise<void>;
};

export async function startFakeRecorder(): Promise<FakeRecorder> {
  const server = createServer((request, response) => {
    if (request.url !== "/api/v1/state") {
      response.writeHead(404).end();
      return;
    }
    response.writeHead(200, { "content-type": "application/json" });
    const file = fake.recording ? "2026-12-31 17-00-00.mkv" : null;
    response.end(JSON.stringify({ rev: 1, atMs: 0, recording: { active: fake.recording, file } }));
  });
  await new Promise<void>((resolve, reject) => {
    server.once("error", reject);
    server.listen(0, "127.0.0.1", resolve);
  });
  const fake: FakeRecorder = {
    url: `http://127.0.0.1:${(server.address() as AddressInfo).port}`,
    recording: false,
    stop: () =>
      new Promise((resolve) => {
        server.close(() => resolve());
        server.closeAllConnections();
      }),
  };
  return fake;
}
