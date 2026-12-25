import { test, expect, mod, openStarter, change, preview } from "./support.mjs";

test("Zhaji: replace a multibyte character in Source and undo in Visual (#50)", async ({ page }) => {
  const source = await openStarter(page, "zhaji");
  const before = await preview(page);
  const edited = source.replace("这是引论", "A是引论");
  await page.click("#mode-source");
  await page.click("#source");
  await page.keyboard.press(`${mod}+Home`);
  for (let i = 0; i < 4; i++) await page.keyboard.press("ArrowDown");
  await page.keyboard.press("Shift+ArrowRight");
  expect(await page.locator("#source").evaluate((e) => e.value.slice(e.selectionStart, e.selectionEnd))).toBe("这");
  await change(page, edited, () => page.keyboard.press("A"));
  await page.click("#mode-rich");
  await expect(page.locator("#rich")).toContainText("A是引论");
  expect(await preview(page)).not.toEqual(before);
  await change(page, source, () => page.click("#undo"));
  expect(await preview(page)).toEqual(before);
  await change(page, edited, () => page.click("#redo"));
});
