/** What a page looks like, measured: shared by the `*-room.spec.ts` files. */
import { type Locator } from "@playwright/test";

/** The contrast of an element's text against the colour that lies under it. */
export const contrast = (of: Locator) =>
  of.evaluate((el) => {
    const canvas = document.createElement("canvas").getContext("2d", { willReadFrequently: true })!;
    const rgba = (color: string) => {
      canvas.clearRect(0, 0, 1, 1);
      canvas.fillStyle = color;
      canvas.fillRect(0, 0, 1, 1);
      return Array.from(canvas.getImageData(0, 0, 1, 1).data);
    };
    const light = (color: string) =>
      rgba(color).slice(0, 3).map((v) => v / 255).map((v) => (v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4))
        .reduce((sum, v, i) => sum + v * [0.2126, 0.7152, 0.0722][i], 0);
    // What is seen through a ground that is not wholly opaque counts too.
    const grounds: string[] = [];
    for (let under: Element | null = el; under; under = under.parentElement) {
      grounds.unshift(getComputedStyle(under).backgroundColor);
      if (rgba(grounds[0])[3] === 255) break;
    }
    canvas.clearRect(0, 0, 1, 1);
    for (const ground of grounds) {
      canvas.fillStyle = ground;
      canvas.fillRect(0, 0, 1, 1);
    }
    const seen = `rgb(${Array.from(canvas.getImageData(0, 0, 1, 1).data).slice(0, 3).join(",")})`;
    const [a, b] = [light(getComputedStyle(el).color), light(seen)].sort((x, y) => y - x);
    return (a + 0.05) / (b + 0.05);
  });

/** How wide and high the two overlap; 0 = they do not. */
export async function overlap(one: Locator, other: Locator): Promise<number> {
  const [a, b] = [(await one.boundingBox())!, (await other.boundingBox())!];
  const wide = Math.min(a.x + a.width, b.x + b.width) - Math.max(a.x, b.x);
  const high = Math.min(a.y + a.height, b.y + b.height) - Math.max(a.y, b.y);
  return Math.max(0, Math.min(wide, high));
}
