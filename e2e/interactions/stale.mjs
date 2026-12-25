import { test, expect, openStarter, mod } from "./support.mjs";

test("MinimalBC: a compilation error cannot export the stale preview", async ({ page }, info) => {
  const original = await openStarter(page, "minimalbc");
  const image = page.locator(".page > img").first();
  const good = await image.getAttribute("src");
  const downloads = [];
  page.on("download", (d) => downloads.push(d.suggestedFilename()));
  await page.click("#mode-source");
  await page.click("#source");
  await page.keyboard.press(`${mod}+End`);
  await page.keyboard.insertText("\n#missingFunction()");
  await expect(page.locator(".pages.stale")).toBeVisible();
  await expect(page.locator("#diagnostics li.error").first()).toContainText("missingFunction");
  expect(await image.getAttribute("src")).toBe(good);
  await page.click("#save-menu");
  await page.click("#export-pdf");
  await expect(page.getByRole("alert")).toContainText("the document has errors, so there is no PDF yet");
  await page.screenshot({ path: info.outputPath("stale.png"), animations: "disabled" });
  await page.click(".notice-close");
  await page.locator("#source").press(`${mod}+z`);
  await expect(page.locator("#source")).toHaveValue(original);
  await expect(page.locator("#status")).toHaveAttribute("data-errors", "0");
  await expect(page.locator(".pages.stale")).toHaveCount(0);
  expect(downloads).toEqual([]);
});
