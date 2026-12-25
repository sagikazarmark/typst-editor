import { test, expect, openStarter, preview, change, resizeAndFit, saveAndReopen } from "./support.mjs";

test("Classic Uni Thesis: edit the introduction, results and appendix across file switches", async ({ page }, info) => {
  const main = await openStarter(page, "classic-uni-thesis");
  const intro = "chapters/01-introduction.typ";
  const results = "chapters/03-results.typ";
  const appendix = "chapters/05-appendix.typ";
  const sources = new Map([["main.typ", main]]);
  for (const [file, heading] of [
    [intro, "Introducción"],
    ["chapters/02-methodology.typ", "Metodología"],
    [results, "Resultados"],
    ["chapters/04-discussion.typ", "Discusión"],
    [appendix, "Material complementario"],
  ]) {
    await page.selectOption("#file", file);
    await expect(page.locator("#source")).toHaveValue(new RegExp(`^= ${heading}$`, "m"));
    sources.set(file, await page.inputValue("#source"));
  }

  async function checkLayout(file, width, index) {
    await expect(page.locator("#file")).toHaveValue(file);
    await expect(page.locator("#rich")).toBeFocused();
    await expect(page.locator(`.page[data-page="${index}"] #marker`)).toBeInViewport({ ratio: 1 });
    await page.screenshot({ path: info.outputPath(`chapter-${width}.png`), animations: "disabled" });
    const clipped = await page.evaluate(() => {
      const panes = [document.scrollingElement, ...document.querySelectorAll(".topbar, .formatbar, .rich-scroll, .preview-bar, #pages")];
      return panes.filter((e) => e.scrollWidth > e.clientWidth + 1).map((e) => e.className || e.tagName);
    });
    expect(clipped, `Horizontal overflow at ${width}px`).toEqual([]);
  }

  let pages = await preview(page);
  expect(pages).toHaveLength(14);
  async function edit(file, { width, target, key, anchor, text, changed }) {
    await resizeAndFit(page, width);
    await page.selectOption("#file", file);
    const original = sources.get(file);
    await expect(page.locator("#source")).toHaveValue(original);
    await target.click({ position: { x: 8, y: 10 } });
    await page.keyboard.press(key);
    const replacement = key === "Home" ? text + anchor : anchor + text;
    const revised = original.replace(anchor, replacement);
    expect(revised).not.toBe(original);
    await change(page, revised, () => page.keyboard.type(text));
    sources.set(file, revised);
    await expect(page.locator("#rich")).toContainText(replacement);
    await expect(page.locator("#doc-state")).toHaveText("Edited");
    const next = await preview(page);
    expect(next).toHaveLength(pages.length);
    expect(next.flatMap((hash, i) => hash === pages[i] ? [] : [i]), file).toEqual(changed);
    pages = next;
    await checkLayout(file, width, changed.at(-1));
  }

  // The introduction heading also appears in the table of contents (page index 4).
  await edit(intro, {
    width: 1024, target: page.locator("#rich h1"), key: "End",
    anchor: "Introducción", text: " general", changed: [4, 7],
  });
  await edit(results, {
    width: 1100, target: page.locator("#rich .cell").getByText("3.97", { exact: true }), key: "End",
    anchor: "3.97", text: "5", changed: [10],
  });
  await edit(appendix, {
    width: 1500, target: page.locator("#rich .ln").filter({ hasText: "Agrega tantas secciones" }), key: "Home",
    anchor: "Agrega tantas secciones", text: "Nota: ", changed: [13],
  });
  await resizeAndFit(page, 1280);
  await checkLayout(appendix, 1280, 13);

  async function checkFiles(p) {
    for (const [file, source] of sources) {
      await p.selectOption("#file", file);
      await expect(p.locator("#file")).toHaveValue(file);
      await expect(p.locator("#source")).toHaveValue(source);
      if (file === intro) await expect(p.locator("#rich h1")).toHaveText("Introducción general");
      if (file === results) await expect(p.locator("#rich .cell").getByText("3.975", { exact: true })).toBeVisible();
      if (file === appendix) await expect(p.locator("#rich")).toContainText("Nota: Agrega tantas secciones");
    }
    expect(await preview(p)).toEqual(pages);
  }
  await checkFiles(page);
  await saveAndReopen(page, info, main, async (fresh) => {
    await expect(fresh.locator("#file")).toHaveValue("main.typ");
    await checkFiles(fresh);
  });
});
