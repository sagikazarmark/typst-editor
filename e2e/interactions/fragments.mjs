import { change, expect, mod, openStarter, preview, resizeAndFit, test, downloadPdf, poppler } from "./support.mjs";

// Copy a marked fragment, undo the formatting and paste over the restored
// selection. The result must preserve the original list, paragraph or slide.
for (const [name, line, word] of [
  ["basic-cv-with-photo", "Played God with tiny molecules", "Played"],
  ["ntnu-physics-report-replica", "Her begynner rapporten", "Her"],
  ["touying-aqua", "Slide content.", "Slide"],
  ["min-book", "Que, no alto do principal", "Que"],
  ["gakusyun-doc", "这是一个基于Typst", "这是一个"],
]) {
  test(`${name}: paste a formatted selection back into its original context`, async ({ page, browserName }, info) => {
    const source = await openStarter(page, name);
    // Inside a run of Chinese characters, asterisks would be literal Typst text.
    const marked = name === "gakusyun-doc" ? `#strong[${word}]` : `*${word}*`;
    const formatted = source.replace(line, marked + line.slice(word.length));
    expect(formatted).not.toBe(source);
    const selected = () => page.evaluate(() => getSelection().toString());
    // Click the text itself: the bullet gutter is outside the editable span in Firefox.
    await page.locator("#rich .ln").filter({ hasText: line }).locator("span").first().click({ position: { x: 4, y: 8 } });
    await page.keyboard.press("Home");
    for (const char of word) await page.keyboard.press("Shift+ArrowRight");
    await expect.poll(selected).toBe(word);
    await page.waitForFunction(() => window.__rich.clip());
    expect(await page.evaluate(() => window.__rich.clip().text)).toBe(word);
    await change(page, formatted, () => page.keyboard.press(`${mod}+b`));
    const bold = await preview(page);
    await expect.poll(selected).toBe(word);
    await page.waitForFunction((text) => window.__rich.clip()?.typst === text, marked);
    await page.keyboard.press(`${mod}+c`);
    await change(page, source, () => page.keyboard.press(`${mod}+z`));
    await expect.poll(selected).toBe(word);
    await change(page, formatted, () => page.keyboard.press(`${mod}+v`));
    expect(await preview(page)).toEqual(bold);
    await change(page, source, () => page.keyboard.press(`${mod}+z`));
    await change(page, formatted, () => page.keyboard.press(`${mod}+Shift+z`));
    for (const width of [1024, 1100, 1280, 1500]) {
      await resizeAndFit(page, width);
      await expect(page.locator("#rich")).toBeFocused();
      await expect(page.locator("#rich .ln").filter({ hasText: line })).toBeInViewport();
      await page.screenshot({ path: info.outputPath(`paste-${width}.png`), animations: "disabled" });
    }
    if (browserName === "chromium") {
      const file = await downloadPdf(page, info, "formatted");
      const text = poppler("pdftotext", file, "-");
      expect(text.replace(/\s+/g, "")).toContain(line.replace(/\s+/g, ""));
    }
  });
}
