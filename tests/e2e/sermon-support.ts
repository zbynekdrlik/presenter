/** The sermon editor's edit mode (#1111), shared by the sermon specs. */
import { expect, type Page } from "@playwright/test";

/** Hebrews 11:1 in the test translation. */
export const HEB_11_1 = "Viera je zárukou toho, v čo dúfame, a zdôvodnením toho, čo nevidíme,";

export const texts = (page: Page) => page.locator('[data-role="sermon-text-edit"]');

/** "Upraviť": every text of the open sermon becomes a field. */
export async function startEditing(page: Page): Promise<void> {
  const button = page.locator('[data-role="sermon-edit"]');
  await button.click();
  await expect(button).toHaveAttribute("aria-pressed", "true");
  await expect(texts(page).first()).toBeEditable();
}

export async function stopEditing(page: Page): Promise<void> {
  const button = page.locator('[data-role="sermon-edit"]');
  await button.click();
  await expect(button).toHaveAttribute("aria-pressed", "false");
  await expect(texts(page)).toHaveCount(0);
}

/** Type and do something in the same moment, before the save's pause ends. */
export const typeAtOnce = (page: Page, text: string, thenClick?: string) =>
  page.evaluate(
    ({ text, thenClick }) => {
      const field = document.querySelector('[data-role="sermon-text-edit"]') as HTMLTextAreaElement;
      field.value = text;
      field.dispatchEvent(new Event("input", { bubbles: true }));
      if (thenClick) (document.querySelector(thenClick) as HTMLElement).click();
    },
    { text, thenClick },
  );
