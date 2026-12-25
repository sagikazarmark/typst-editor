import { test, expect, openStarter, preview, change, saveAndReopen } from "./support.mjs";

test("Invar: undo and redo across the saved state (#48)", async ({ page }, info) => {
  const source = await openStarter(page, "invar");
  const original = await preview(page);
  const edited = source.replace("SENDER NAME", "Northstar");
  await change(page, edited, () => page.fill("#field-sender-name", "Northstar"));
  await expect(page.locator("#doc-state")).toHaveText("Edited");
  await change(page, source, () => page.click("#undo"));
  expect(await preview(page)).toEqual(original);
  await expect(page.locator("#doc-state")).toHaveText("Saved");
  await change(page, edited, () => page.click("#redo"));
  await expect(page.locator("#doc-state")).toHaveText("Edited");
  await saveAndReopen(page, info, edited, async (fresh) => {
    await expect(fresh.locator("#field-sender-name")).toHaveValue("Northstar");
  });
  await change(page, source, () => page.click("#undo"));
  await expect(page.locator("#doc-state")).toHaveClass(/edited/);
  await change(page, edited, () => page.click("#redo"));
  await expect(page.locator("#doc-state")).not.toHaveClass(/edited/);
  await page.click("#new");
  await expect(page.locator("#source")).toHaveValue(/Untitled/);
});
