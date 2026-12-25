import { test, expect, openStarter, change, mod, preview } from "./support.mjs";

// Copy from a plain textarea, like a user bringing text from another application.
// The browser supplies its own trusted paste and insertFromPaste events.
async function copyPlain(page, text) {
  await page.evaluate(() => {
    const external = document.createElement("textarea");
    external.id = "external";
    document.body.append(external);
  });
  const external = page.locator("#external");
  await external.fill(text);
  await external.press(`${mod}+a`);
  await external.press(`${mod}+c`);
  await external.evaluate((e) => e.remove());
}

async function selection(page, text) {
  await expect.poll(() => page.evaluate(() => document.getSelection().toString())).toBe(text);
  await page.waitForFunction(() => window.__rich.clip(), null, { timeout: 5000 });
}

test("Zhaji: paste multiline text over the paragraph start, retaining its tail", async ({ page }, info) => {
  const source = await openStarter(page, "zhaji");
  const original = await preview(page);
  await copyPlain(page, "前言 β\n下一行\n\n第二段 ");
  await page.locator("#rich").getByText("这是引论", { exact: true }).click();
  await page.keyboard.press("Home");
  await page.keyboard.press("Shift+ArrowRight");
  await page.keyboard.press("Shift+ArrowRight");
  await selection(page, "这是");
  const edited = source.replace("这是引论", "前言 β\n\n下一行\n\n第二段 引论");
  await change(page, edited, () => page.keyboard.press(`${mod}+v`));
  const final = await preview(page);
  expect(final).not.toEqual(original);
  const end = await page.evaluate(() => [window.__rich.lineTexts().indexOf("第二段 引论"), 4]);
  expect(end[0]).toBeGreaterThan(0);
  expect(await page.evaluate(() => window.__rich.domSel())).toEqual([end, end]);
  await change(page, source, () => page.keyboard.press(`${mod}+z`));
  await selection(page, "这是");
  expect(await preview(page)).toEqual(original);
  await change(page, edited, () => page.keyboard.press(`${mod}+Shift+z`));
  expect(await preview(page)).toEqual(final);
  await expect(page.getByLabel(/^Add font for .+ \(U\+/)).toHaveCount(0);
  await page.screenshot({ path: info.outputPath("multiline.png"), animations: "disabled" });
});

test("Araby Book: copy Arabic into a heading, cut a word and undo", async ({ page }, info) => {
  const source = await openStarter(page, "araby-book");
  async function select(phrase, word) {
    // Locate the painted word rather than assuming a direction for the line.
    const line = page.locator("#rich .ln").filter({ hasText: phrase });
    await line.scrollIntoViewIfNeeded();
    const [x, y] = await line.evaluate((el, word) => {
      const walker = document.createTreeWalker(el, NodeFilter.SHOW_TEXT);
      while (walker.nextNode()) {
        const node = walker.currentNode;
        const start = node.data.indexOf(word);
        if (start < 0) continue;
        const range = document.createRange();
        range.setStart(node, start);
        range.setEnd(node, start + word.length);
        const r = range.getBoundingClientRect();
        return [r.left + r.width / 2, r.top + r.height / 2];
      }
      throw new Error(`Missing word: ${word}`);
    }, word);
    await page.mouse.dblclick(x, y);
    await selection(page, word);
  }
  await select("المقدمة", "المقدمة");
  expect(await page.evaluate(() => window.__rich.clip().typst)).toBe("= المقدمة");
  await page.keyboard.press(`${mod}+c`);
  await expect(page.locator("#source")).toHaveValue(source);
  await select("الشعر والاستشهاد", "والاستشهاد");
  // Copying a whole heading brings its block type. A word within prose is inline.
  const blocks = source.replace("الشعر والاستشهاد", "الشعر \n\n= المقدمة");
  await change(page, blocks, () => page.keyboard.press(`${mod}+v`));
  await change(page, source, () => page.keyboard.press(`${mod}+z`));
  await select("هذا نص تجريبي", "تجريبي");
  await page.keyboard.press(`${mod}+c`);
  await select("الشعر والاستشهاد", "والاستشهاد");
  const edited = source.replace("الشعر والاستشهاد", "الشعر تجريبي");
  await change(page, edited, () => page.keyboard.press(`${mod}+v`));
  await change(page, source, () => page.keyboard.press(`${mod}+z`));
  await selection(page, "والاستشهاد");
  await change(page, edited, () => page.keyboard.press(`${mod}+Shift+z`));
  await select("هذا نص تجريبي", "تجريبي");
  await change(page, edited.replace("نص تجريبي يوضح", "نص يوضح"), () => page.keyboard.press(`${mod}+x`));
  await change(page, edited, () => page.keyboard.press(`${mod}+z`));
  await selection(page, "تجريبي");
  await expect(page.getByLabel(/^Add font for .+ \(U\+/)).toHaveCount(0);
  await page.screenshot({ path: info.outputPath("arabic.png"), animations: "disabled" });
});
