// The four microphones of a test server. `PRESENTER_LISTEN_DANTE_IFACE=test`
// gives it a Dante device that plays what a spec hands it into a microphone's
// channel (`POST /test/listen/{mic}`, test builds only), through the same rings,
// frames and health as the real one.

import { expect, type APIRequestContext } from "@playwright/test";

/** The Dante interface of a server whose microphones a spec plays into. */
export const TEST_IFACE = "test";
export const MICS = ["dante-mic-1", "dante-mic-2", "dante-mic-3", "dante-mic-4"];
/** The microphone the specs speak into unless they need a second one. */
export const MIC = MICS[0];

const RATE = 16_000;

/** One second of a 1 kHz tone at half scale (voiced), 16 kHz mono s16le. */
function tone(): Buffer {
  const sound = Buffer.alloc(RATE * 2);
  for (let n = 0; n < RATE; n += 1) {
    sound.writeInt16LE(Math.round(16_383 * Math.sin((2 * Math.PI * n) / 16)), n * 2);
  }
  return sound;
}

async function play(request: APIRequestContext, baseURL: string, mic: string, sound: Buffer): Promise<void> {
  // the device starts right after the server answers: until then it has no such mic
  await expect
    .poll(async () => {
      const reply = await request.post(new URL(`/test/listen/${mic}`, baseURL).toString(), {
        headers: { "content-type": "application/octet-stream" },
        data: sound,
      });
      return reply.status();
    })
    .toBe(204);
}

/** Someone speaks into `mic` until [`fallSilent`]. */
export async function speak(request: APIRequestContext, baseURL: string, mic: string = MIC): Promise<void> {
  await play(request, baseURL, mic, tone());
}

/** `mic`'s channel stops: after 3 s it reads "žiadny zvuk". */
export async function fallSilent(request: APIRequestContext, baseURL: string, mic: string = MIC): Promise<void> {
  await play(request, baseURL, mic, Buffer.alloc(0));
}
