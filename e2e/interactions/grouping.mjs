import { test, expect, openStarter, change } from "./support.mjs";

test("Invar: quick edits in distinct fields undo separately (#49)", async ({ page }) => {
  const source = await openStarter(page, "invar");
  const due = source.replace("due: 14", "due: 30");
  const both = due.replace('"VAT": 10', '"VAT": 20');
  await change(page, both, async () => {
    await page.fill("#field-due", "30");
    await page.fill("#field-taxes-VAT", "20");
  });
  await change(page, due, () => page.click("#undo"));
  await expect(page.locator("#field-due")).toHaveValue("30");
  await expect(page.locator("#field-taxes-VAT")).toHaveValue("10");
  await change(page, source, () => page.click("#undo"));
  await change(page, due, () => page.click("#redo"));
  await change(page, both, () => page.click("#redo"));
});
