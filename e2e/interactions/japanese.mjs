import { change, expect, mod, openStarter, preview, resizeAndFit, saveAndReopen, test, downloadPdf, poppler } from "./support.mjs";

async function selection(page, text) {
  await expect.poll(() => page.evaluate(() => getSelection().toString())).toBe(text);
  await expect.poll(() => page.evaluate(() => window.__rich.clip()?.text)).toBe(text);
}

async function select(page, line, prefix, text) {
  await line.click({ position: { x: 4, y: 8 } });
  await page.keyboard.press("Home");
  for (const _ of prefix) await page.keyboard.press("ArrowRight");
  for (const _ of text) await page.keyboard.press("Shift+ArrowRight");
  await selection(page, text);
}

async function checkPdf(page, info) {
  const file = await downloadPdf(page, info, "reopened");
  // Poppler can insert spaces between Japanese and Latin runs and at line wraps.
  const text = poppler("pdftotext", "-layout", file, "-").replace(/\s/g, "");
  expect(text).not.toMatch(/[\u0000\uFFFD]/u);
  expect(text).toContain("山田太郎");
  expect(text).toContain("貴社のAI開発に強く興味を持ち");
  expect(text).toContain("AI開発を希望します。");
  expect(text).not.toMatch(/事業内容|研究職|貴社の規程に従います/);
}

test("Hadronic Rirekisho: copy a mixed-script selection between Japanese sections", async ({ page }, info) => {
  const source = await openStarter(page, "hadronic-rirekisho");
  const original = await preview(page);
  const lines = page.locator("#rich .hole .ln");
  const motivation = lines.filter({ hasText: "強く興味" });
  const preferences = lines.last();
  await select(page, preferences, "", "貴社の規程に従います");
  const desired = source.replace("貴社の規程に従います。", "研究職を希望します。");
  await change(page, desired, () => page.keyboard.insertText("研究職を希望します"));
  // Firefox sends insertText as a composition. Let the editor reclaim the line.
  await expect(page.locator("#rich")).toHaveAttribute("data-ime", "false");

  await select(page, motivation, "貴社の", "事業内容");
  const edited = desired.replace("事業内容", "AI開発");
  await change(page, edited, () => page.keyboard.insertText("AI開発"));
  await expect(page.locator("#rich")).toHaveAttribute("data-ime", "false");
  for (const _ of "AI開発") await page.keyboard.press("Shift+ArrowLeft");
  await selection(page, "AI開発");
  const bold = edited.replace("AI開発", "#strong[AI開発]");
  await change(page, bold, () => page.keyboard.press(`${mod}+b`));
  for (const width of [1024, 1100, 1280, 1500]) {
    await resizeAndFit(page, width);
    await expect(motivation.locator(".strong")).toBeInViewport();
    expect(await page.evaluate(() => getSelection().toString())).toBe("AI開発");
    const clipped = await page.evaluate(() => {
      const panes = [document.scrollingElement, ...document.querySelectorAll(".toolbar, .rich-scroll, .hole .ln, .preview-bar, #pages")];
      return panes.filter((e) => e.scrollWidth > e.clientWidth + 1).map((e) => [e.className, e.scrollWidth, e.clientWidth]);
    });
    expect(clipped, `Overflow at ${width}px`).toEqual([]);
    await page.screenshot({ path: info.outputPath(`selection-${width}.png`), animations: "disabled" });
  }
  await expect.poll(() => page.evaluate(() => window.__rich.clip())).toMatchObject({
    text: "AI開発", typst: "#strong[AI開発]", html: expect.stringContaining("<strong>AI開発</strong>"),
  });
  await page.keyboard.press(`${mod}+c`);
  await select(page, preferences, "", "研究職");
  const pasted = bold.replace("研究職", "#strong[AI開発]");
  await change(page, pasted, () => page.keyboard.press(`${mod}+v`));
  await change(page, bold, () => page.keyboard.press(`${mod}+z`));
  await selection(page, "研究職");
  await change(page, pasted, () => page.keyboard.press(`${mod}+Shift+z`));
  expect(await preview(page)).not.toEqual(original);
  await saveAndReopen(page, info, pasted, async (fresh) => {
    await expect(fresh.locator("#rich .hole .strong")).toHaveText(["AI開発", "AI開発"]);
    await expect(fresh.getByLabel(/^Add font for .+ \(U\+/)).toHaveCount(0);
    await checkPdf(fresh, info);
  });
});

test("Hadronic Rirekisho: convert kana over a Japanese selection in one IME edit", async ({ page, browserName }) => {
  test.skip(browserName !== "chromium", "CDP composition events require Chromium");
  const source = await openStarter(page, "hadronic-rirekisho");
  const line = page.locator("#rich .hole .ln").last();
  await select(page, line, "貴社の", "規程");
  const cdp = await page.context().newCDPSession(page);
  for (const text of ["h", "ほ", "ほう", "ほうし", "ほうしん"]) {
    await cdp.send("Input.imeSetComposition", { text, selectionStart: text.length, selectionEnd: text.length });
  }
  await expect(line).toHaveText("貴社のほうしんに従います。");
  expect(await page.textContent("#source-hl code")).toBe(source);
  const edited = source.replace("規程", "方針");
  await change(page, edited, () => cdp.send("Input.insertText", { text: "方針" }));
  await expect(page.locator("#rich")).toHaveAttribute("data-ime", "false");
  await expect(line).toHaveText("貴社の方針に従います。");
  await change(page, source, () => page.keyboard.press(`${mod}+z`));
  await selection(page, "規程");
  await change(page, edited, () => page.keyboard.press(`${mod}+Shift+z`));
  await expect(line).toHaveText("貴社の方針に従います。");
});
