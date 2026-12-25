import { test, expect, openStarter, change, mod, resizeAndFit } from "./support.mjs";

async function markerVisible(page, index) {
  const marker = page.locator(`.page[data-page="${index}"] #marker`);
  await expect(marker).toBeInViewport();
  await expect.poll(() => marker.evaluate((m) => {
    const r = m.getBoundingClientRect();
    const pane = m.closest(".pages").getBoundingClientRect();
    const ruler = document.querySelector("#ruler")?.getBoundingClientRect();
    const bar = document.querySelector(".preview-bar").getBoundingClientRect();
    return r.left >= pane.left && r.right <= pane.right &&
      r.top >= (ruler?.bottom ?? pane.top) - 1 && r.bottom <= bar.top + 1;
  })).toBe(true);
  return marker;
}

for (const width of [1024, 1100, 1280, 1500]) {
  test(`Alcyone: follow the active slide at ${width}px`, async ({ page }, info) => {
    await page.setViewportSize({ width, height: 820 });
    const source = await openStarter(page, "alcyone");
    await expect(page.locator(".page")).toHaveCount(3);
    const line = page.locator("#rich .ln").filter({ hasText: "Lorem ipsum" });
    await line.click();
    await page.keyboard.press("End");
    await markerVisible(page, 2);
    await page.keyboard.press("Shift+ArrowLeft");
    // Typst projects the source shorthand "..." as one selectable character.
    await expect.poll(() => page.evaluate(() => getSelection().toString())).toBe("…");
    await page.keyboard.press("ArrowRight");

    // Let the reader inspect the cover until the next interaction in Visual.
    const pages = page.locator("#pages");
    await pages.hover({ position: { x: 25, y: 120 } });
    await page.mouse.wheel(0, -3000);
    await expect.poll(() => pages.evaluate((p) => p.scrollTop)).toBe(0);
    await expect(page.locator('.page[data-page="0"]')).toBeInViewport();
    await expect(page.locator("#marker")).not.toBeInViewport();
    const suffix = " Weekly update.";
    await change(page, source.replace("amet...", `amet...${suffix}`), () => page.keyboard.type(suffix));
    await markerVisible(page, 2);
    await expect(line).toContainText(suffix);
    await expect(page.locator("#rich")).toBeFocused();
    const clipped = await page.evaluate(() => {
      const panes = [document.scrollingElement, ...document.querySelectorAll(".toolbar, .rich-scroll, .preview-bar, #pages")];
      return panes.filter((e) => e.scrollWidth > e.clientWidth + 1).map((e) => [e.className, e.scrollWidth, e.clientWidth]);
    });
    expect(clipped).toEqual([]);
    await page.screenshot({ path: info.outputPath("slide.png"), animations: "disabled" });
  });
}

test("Classic MSc Thesis: Fit keeps a visible Results selection in view across resize (#58)", async ({ page }, info) => {
  await openStarter(page, "classic-msc-thesis");
  await resizeAndFit(page, 1100);
  const chapter = "chapters/03-results.typ";
  await page.selectOption("#file", chapter);
  const pages = page.locator("#pages");
  const sheet = pages.locator('.page[data-page="10"]');
  await page.locator("#rich .cell").getByText("3.97", { exact: true }).click();
  await page.keyboard.press("End");
  await page.keyboard.press("Shift+ArrowLeft");
  await page.keyboard.press("Shift+ArrowLeft");
  await expect.poll(() => page.evaluate(() => getSelection().toString())).toBe("97");
  await markerVisible(page, 10);
  await resizeAndFit(page, 1500);
  await markerVisible(page, 10);
  await expect(page.locator("#file")).toHaveValue(chapter);
  expect(await page.evaluate(() => getSelection().toString())).toBe("97");
  await page.screenshot({ path: info.outputPath("resize.png"), animations: "disabled" });

  // A reader who deliberately scrolled to the front should stay there.
  await pages.hover({ position: { x: 25, y: 120 } });
  // Firefox caps a single wheel event at roughly one viewport.
  const scrollTop = () => pages.evaluate((p) => p.scrollTop);
  for (let y = await scrollTop(); y > 0; y = await scrollTop()) {
    await page.mouse.wheel(0, -y);
    await expect.poll(scrollTop).toBeLessThan(y);
  }
  expect(await scrollTop()).toBe(0);
  await resizeAndFit(page, 1100);
  await expect(pages.locator('.page[data-page="0"]')).toBeInViewport();
  await expect(sheet.locator("#marker")).not.toBeInViewport();
  await expect(page.locator("#doc-state")).toHaveText("Saved");
});

test("Classic MSc Thesis: follow the source caret and click back from the preview", async ({ page }, info) => {
  await openStarter(page, "classic-msc-thesis");
  await page.click("#mode-source");
  const chapter = "chapters/01-introduction.typ";
  await page.selectOption("#file", chapter);
  const source = page.locator("#source");
  await expect(source).toBeFocused();
  await expect(source).toHaveValue(/^= Introduction\n\nThis is the introduction/);
  const original = await source.inputValue();
  await page.keyboard.press(`${mod}+Home`);
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("ArrowDown");
  for (let i = 0; i < 3; i++) await page.keyboard.press("ArrowRight");
  const offset = original.indexOf("This is") + 3;
  expect(await source.evaluate((e) => e.selectionStart)).toBe(offset);
  const marker = await markerVisible(page, 7);
  await marker.evaluate((m) => Promise.all(m.getAnimations().map((a) => a.finished)));
  const { x, y, width, height } = await marker.boundingBox();
  await page.selectOption("#file", "chapters/02-methodology.typ");
  await expect(source).toHaveValue(/^= Methodology$/m);
  await page.mouse.click(x + width / 2 + 1, y + height * 0.6);
  await expect(page.locator("#file")).toHaveValue(chapter);
  await expect(source).toHaveValue(original);
  await expect(source).toBeFocused();
  await expect.poll(() => source.evaluate((e) => e.selectionStart)).toBe(offset);
  await expect(page.locator("#doc-state")).toHaveText("Saved");
  await page.screenshot({ path: info.outputPath("chapter.png"), animations: "disabled" });
});

test("Classic MSc Thesis: Source selection clears the preview controls (#53)", async ({ page }, info) => {
  await openStarter(page, "classic-msc-thesis");
  await page.click("#mode-source");
  await page.selectOption("#file", "chapters/01-introduction.typ");
  const source = page.locator("#source");
  await expect(source).toBeFocused();
  for (let i = 0; i < 5; i++) await page.keyboard.press("ArrowDown");
  await expect(page.locator('.page[data-page="7"] #marker')).toBeInViewport();
  // Return to the preceding lines, where the zoom controls used to obscure the marker.
  for (let i = 0; i < 43; i++) await page.keyboard.press("ArrowRight");
  await page.keyboard.press("ArrowUp");
  await page.keyboard.press("ArrowUp");
  await page.keyboard.press("Shift+End");
  expect(await source.evaluate((e) => e.value.slice(e.selectionStart, e.selectionEnd)))
    .toBe("ad context, narrow to the specific");
  await markerVisible(page, 7);
  await page.screenshot({ path: info.outputPath("selection.png"), animations: "disabled" });
});
