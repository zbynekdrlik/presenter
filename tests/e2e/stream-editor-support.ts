import { expect, type Locator, type Page } from "@playwright/test";
import { answer } from "./support";

// What an operator does in the stream editor (`/ui/stream`), for every spec that
// needs a scene or an element there. It works on a computer and on a phone: a
// menu is a panel there and a sheet here, with the same content.

export const role = (page: Page, name: string): Locator => page.locator(`[data-role="${name}"]`);

type Menu = "preset" | "output" | "scene" | "add" | "transition-base" | "transition-overlay";

/** The content of a menu, open or closed. */
export const menu = (page: Page, id: Menu): Locator =>
  page.locator(`[data-role="stream-menu"][data-menu="${id}"]`);

export async function openMenu(page: Page, id: Menu): Promise<Locator> {
  const content = menu(page, id);
  if (!(await content.isVisible())) {
    await page.locator(`[data-role="stream-menu-toggle"][data-menu="${id}"]`).click();
  }
  await expect(content).toBeVisible();
  return content;
}

export async function closeMenu(page: Page, id: Menu): Promise<void> {
  await page.keyboard.press("Escape");
  await expect(menu(page, id)).toBeHidden();
}

/** Press `name` in the menu; it closes the menu. */
export async function pickInMenu(page: Page, id: Menu, name: string): Promise<void> {
  await (await openMenu(page, id)).locator(`[data-role="${name}"]`).click();
  await expect(menu(page, id)).toBeHidden();
}

export const sceneRow = (page: Page, id: string | number): Locator =>
  page.locator(`[data-role="stream-editor"] [data-role="stream-scene"][data-scene-id="${id}"]`);

/** Write a name that the page asks for. */
export async function giveName(page: Page, name: string): Promise<void> {
  await expect(role(page, "name-wanted")).toHaveAttribute("data-open", "true");
  await role(page, "name-field").fill(name);
  await role(page, "name-yes").click();
  await expect(role(page, "name-wanted")).toHaveAttribute("data-open", "false");
}

/** Make a scene and return its id. The page opens it. */
export async function addScene(page: Page, name: string, kind: "base" | "overlay"): Promise<string> {
  await page.locator(`[data-role="stream-scene-new"][data-kind="${kind}"]`).click();
  await giveName(page, name);
  const row = role(page, "stream-scene").filter({ has: page.getByText(name, { exact: true }) });
  await expect(row).toHaveCount(1, { timeout: 15_000 });
  await expect(row).toHaveAttribute("data-selected", "true");
  return (await row.getAttribute("data-scene-id")) as string;
}

/** Open a scene: its picture and its elements. */
export async function openScene(page: Page, id: string | number): Promise<void> {
  if ((await sceneRow(page, id).getAttribute("data-selected")) !== "true") {
    await sceneRow(page, id).locator('[data-role="stream-scene-edit"]').click();
  }
  await expect(sceneRow(page, id)).toHaveAttribute("data-selected", "true");
  await expect(role(page, "stream-element-panel")).toBeVisible();
}

export async function renameScene(page: Page, id: string | number, name: string): Promise<void> {
  await openScene(page, id);
  await pickInMenu(page, "scene", "stream-scene-rename");
  await giveName(page, name);
  await expect(sceneRow(page, id).locator('[data-role="stream-scene-name"]')).toHaveText(name);
}

export type ElementKind =
  | "image"
  | "color"
  | "countdown"
  | "lyrics"
  | "verse"
  | "lower_third"
  | "playback";

/** Press „Pridať“ and the kind; the page chooses the element when it is made. */
export async function pressAddElement(page: Page, kind: ElementKind): Promise<void> {
  await pickInMenu(page, "add", `stream-add-element-${kind}`);
}

export const elementRow = (page: Page, id: string | number): Locator =>
  page.locator(`[data-role="stream-element"][data-element-id="${id}"]`);

/** Choose an element of the open scene and wait for its values. */
export async function openElement(page: Page, id: string | number): Promise<void> {
  await elementRow(page, id).locator('[data-role="stream-element-select"]').click();
  await expect(elementRow(page, id)).toHaveAttribute("data-selected", "true");
  await expect(role(page, "stream-prop-form")).toBeVisible();
}

export async function pickOutput(page: Page, slug: string): Promise<void> {
  await (await openMenu(page, "output"))
    .locator(`[data-role="stream-output-option"][data-slug="${slug}"]`)
    .click();
  await expect(menu(page, "output")).toBeHidden();
}

/** The output that is edited, as its menu says it. */
export async function expectOutput(page: Page, slug: string): Promise<void> {
  const edited = page.locator('[data-role="stream-output-option"][aria-current="true"]');
  await expect(edited).toHaveAttribute("data-slug", slug, { timeout: 15_000 });
}

/** The question the page asks; it is answered. */
export async function answerQuestion(page: Page, words: string, yes: boolean): Promise<void> {
  await expect(role(page, "question")).toHaveAttribute("data-open", "true");
  await expect(role(page, "question")).toContainText(words);
  await answer(page, yes);
}

export const DISCARD = "Zahodiť neuložené zmeny prvku?";
