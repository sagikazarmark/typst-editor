import { test, expect, openStarter, change, saveAndReopen } from "./support.mjs";

test("Classic MSc Thesis: first edit after switching files targets the clicked cell (#51)", async ({ page }, info) => {
  const source = await openStarter(page, "classic-msc-thesis");
  const keywords = page.locator("#rich .ln").filter({ hasText: "first keyword" });
  await keywords.click({ position: { x: 8, y: 10 } });
  await page.keyboard.press("Home");
  const main = source.replace("first keyword", "Alpha, first keyword");
  await change(page, main, () => page.keyboard.type("Alpha, "));
  const chapter = "chapters/03-results.typ";
  await page.selectOption("#file", chapter);
  const cell = page.locator("#rich .cell").getByText("Group B", { exact: true });
  await cell.click();
  await page.keyboard.press("End");
  const original = await page.inputValue("#source");
  expect(original).toContain("[Group B]");
  const revised = original.replace("[Group B]", "[Group B Beta]");
  await change(page, revised, () => page.keyboard.type(" Beta"));
  await expect(page.locator("#file")).toHaveValue(chapter);
  await expect(page.locator("#rich h1")).toHaveText("Results");
  await change(page, original, () => page.click("#undo"));
  await expect(page.locator("#doc-state")).toHaveText("Edited"); // main.typ still differs.
  await change(page, revised, () => page.click("#redo"));
  await saveAndReopen(page, info, main, async (fresh) => {
    await expect(fresh.locator("#file")).toHaveValue("main.typ");
    await fresh.selectOption("#file", chapter);
    await expect(fresh.locator("#source")).toHaveValue(revised);
  });
});
