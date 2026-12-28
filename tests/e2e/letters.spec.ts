/**
 * Every letter of a Slovak or a Czech text is drawn in the font of the text
 * (#1180). The bundled fonts come in two files each, and a letter that is in
 * neither is drawn in another font, in the middle of a word.
 */
import { test, expect, type Page } from "@playwright/test";
import { attachConsoleErrorCollector, useTestServer } from "./support";

const app = useTestServer();

const SLOVAK = "aáäbcčdďeéfghiíjklĺľmnňoóôpqrŕsštťuúvwxyýzž";
const CZECH = "ěřůťďňó";
const LETTERS = [SLOVAK, SLOVAK.toUpperCase(), CZECH, CZECH.toUpperCase(), "0123456789 „“ – …"].join(" ");

async function open(page: Page, address: string): Promise<string[]> {
  const errors: string[] = [];
  attachConsoleErrorCollector(page, errors);
  await page.goto(new URL(address, app.baseURL).toString());
  await page.waitForSelector('body[data-wasm-ready="true"]', { state: "attached", timeout: 30_000 });
  return errors;
}

/** The fonts the browser really drew `family` with. */
async function drawnWith(page: Page, family: string): Promise<{ name: string; ours: boolean }[]> {
  await page.evaluate(
    async ([family, letters]) => {
      const text = document.createElement("p");
      text.id = "letters";
      text.style.font = `400 40px "${family}", sans-serif`;
      text.textContent = letters;
      document.body.replaceChildren(text);
      await document.fonts.load(`400 40px "${family}"`, letters);
      await document.fonts.ready;
    },
    [family, LETTERS],
  );
  const cdp = await page.context().newCDPSession(page);
  await cdp.send("DOM.enable");
  await cdp.send("CSS.enable");
  const { root } = await cdp.send("DOM.getDocument");
  const { nodeId } = await cdp.send("DOM.querySelector", { nodeId: root.nodeId, selector: "#letters" });
  const { fonts } = await cdp.send("CSS.getPlatformFontsForNode", { nodeId });
  return fonts.map((font) => ({ name: font.familyName, ours: font.isCustomFont }));
}

for (const family of ["Inter", "Oswald", "Bebas Neue"]) {
  test(`every Slovak and Czech letter of ${family} is its own`, async ({ page }) => {
    const errors = await open(page, "/ui/tablet");
    const fonts = await drawnWith(page, family);
    expect(fonts.length).toBeGreaterThan(0);
    expect(fonts.filter((font) => !font.ours)).toEqual([]);
    expect(errors).toEqual([]);
  });
}

test("a stage display has all letters before the first song", async ({ page }) => {
  const errors = await open(page, "/stage");
  const isThere = () => page.evaluate(() => document.fonts.check('700 40px "Inter"', "aľ"));
  await expect.poll(isThere, { timeout: 10_000 }).toBe(true);
  // `check` also says yes for a letter that no file of the font promises.
  const files = await page.evaluate(() =>
    [...document.fonts].filter((face) => face.family.includes("Inter")).map((face) => face.status),
  );
  expect(files).toEqual(["loaded", "loaded"]);
  expect(errors).toEqual([]);
});
