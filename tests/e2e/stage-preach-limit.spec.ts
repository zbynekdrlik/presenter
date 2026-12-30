/** The preacher's display turns red at the limit that is set for the sermon, as
 *  the operator's page and the tablet do, not at a time of its own. */
import { expect, test } from "@playwright/test";
import { attachConsoleErrorCollector, useTestServer } from "./support";

const app = useTestServer();
const RED = "rgb(239, 68, 68)";

test("the preacher's display is red from the sermon's limit on", async ({ page, request }) => {
  const errors: string[] = [];
  attachConsoleErrorCollector(page, errors);
  const command = async (data: object) => {
    const answer = await request.post(`${app.baseURL}/timers/command`, { data });
    expect(answer.ok(), await answer.text()).toBeTruthy();
  };
  await command({ command: "reset_preach" });
  await command({ command: "set_preach_limit", seconds: 6 });
  await request.post(`${app.baseURL}/stage/layout`, { data: { code: "preach" } });
  await page.goto(`${app.baseURL}/stage`);
  const time = page.locator(".stage-preach__text");
  await expect(time).toHaveText("00:00");
  await command({ command: "start_preach" });
  await expect(time).toHaveText(/00:0[1-4]/);
  await expect(time).not.toHaveCSS("color", RED);
  await expect(time).toHaveText(/00:(0[6-9]|1\d)/);
  await expect(time).toHaveCSS("color", RED);
  // More time than that: no reason to be red any more.
  await command({ command: "set_preach_limit", seconds: 3600 });
  await expect(time).not.toHaveCSS("color", RED);
  expect(errors).toEqual([]);
});
