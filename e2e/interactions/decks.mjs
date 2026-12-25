import { change, expect, mod, openStarter, preview, resizeAndFit, test } from "./support.mjs";

async function selectLine(page, text) {
  await page.locator("#rich").getByText(text, { exact: true }).click();
  await page.keyboard.press("Home");
  await page.keyboard.press("Shift+End");
}

async function replaceAndUndo(page, source, from, to, slides) {
  const before = await preview(page);
  const selected = () => page.evaluate(() => getSelection().toString());
  await expect.poll(selected).toBe(from);
  await change(page, source.replace(from, to), () => page.keyboard.insertText(to));
  const after = await preview(page);
  expect(after).toHaveLength(before.length);
  expect(after.flatMap((hash, i) => hash === before[i] ? [] : [i])).toEqual(slides);
  await change(page, source, () => page.keyboard.press(`${mod}+z`));
  expect(await preview(page)).toEqual(before);
  await expect.poll(selected).toBe(from);
}

test("Touying Aqua: edit the title, outline and active slide across Fit widths", async ({ page }, info) => {
  const source = await openStarter(page, "touying-aqua");
  await expect(page.locator("#pages .page")).toHaveCount(4);
  await selectLine(page, "Start Your Writing in Touying");
  await replaceAndUndo(page, source, "Start Your Writing in Touying", "Writing in Touying", [0]);

  // The section name appears in both the generated outline and the divider.
  await selectLine(page, "The Section");
  await replaceAndUndo(page, source, "The Section", "Overview", [1, 2]);
  await selectLine(page, "Slide Title");
  await replaceAndUndo(page, source, "Slide Title", "Introduction", [3]);
  await page.keyboard.press("End");
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("Home");
  await page.keyboard.press("Shift+End");
  const marker = page.locator('.page[data-page="3"] #marker');
  await expect(marker).toBeInViewport();
  for (const width of [1024, 1100, 1280, 1500]) {
    await resizeAndFit(page, width);
    await expect(page.locator("#rich")).toBeFocused();
    expect(await page.evaluate(() => getSelection().toString())).toBe("Slide content.");
    await expect(marker).toBeInViewport({ ratio: 1 });
    const clipped = await page.evaluate(() => {
      const panes = [document.scrollingElement, ...document.querySelectorAll(".topbar, .formatbar, .rich-scroll, .preview-bar, #pages")];
      return panes.filter((e) => e.scrollWidth > e.clientWidth + 1).map((e) => [e.className, e.scrollWidth, e.clientWidth]);
    });
    expect(clipped, `Overflow at ${width}px`).toEqual([]);
    await page.screenshot({ path: info.outputPath(`aqua-${width}.png`), animations: "disabled" });
  }
  await replaceAndUndo(page, source, "Slide content.", "Welcome.", [3]);
});

test("Clean Math Presentation: edits before and after #pause preserve the two theorem overlays", async ({ page }, info) => {
  const source = await openStarter(page, "clean-math-presentation");
  await expect(page.locator("#pages .page")).toHaveCount(7);
  await selectLine(page, "Using theorems is easy.");
  await replaceAndUndo(page, source, "Using theorems is easy.", "Here is a theorem.", [3, 4]);

  // Move past the inline #pause atom and its separating space.
  await page.locator("#rich .ln").filter({ hasText: "A definition already given" }).click();
  await page.keyboard.press("Home");
  await page.keyboard.press("ArrowRight");
  await page.keyboard.press("ArrowRight");
  for (const char of "A definition") await page.keyboard.press("Shift+ArrowRight");
  await expect(page.locator('.page[data-page="4"] #marker')).toBeInViewport();
  await page.screenshot({ path: info.outputPath("pause.png"), animations: "disabled" });
  await replaceAndUndo(page, source, "A definition", "One definition", [4]);
});
