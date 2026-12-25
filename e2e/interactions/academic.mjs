import { test, expect, openStarter, preview, change, resizeAndFit, saveAndReopen, downloadPdf, poppler } from "./support.mjs";

async function checkPdf(page, info) {
  const file = await downloadPdf(page, info, "paper");
  const pages = poppler("pdftotext", "-layout", file, "-").trimEnd().split("\f");
  expect(pages).toHaveLength(await page.locator(".page > img").count());
  expect(pages[0]).toMatch(/Author 22,\* +Zoë Li1/);
  expect(pages[0]).toMatch(/author2@example\.com +zoe@example\.org/);
  expect(pages[0]).not.toContain("author1@example.com");
  expect(pages[0]).toMatch(/𝑛\(𝑛 \+ 1\)\s+∑𝑘 = +\(2\.1\)/u);
  expect(pages[0]).toContain("like this: (2.1)");
  expect(pages[1]).toContain("a citation [1].");
  expect(pages[1]).toContain("[1] J. W. Cooley and J. W. Tukey");
}

async function checkAuthors(page) {
  await expect(page.locator("#field-authors-0-name")).toHaveValue("Author 2");
  await expect(page.locator("#field-authors-0-affiliation-id")).toHaveValue("2,*");
  await expect(page.locator("#field-authors-0-orcid")).toHaveCount(0);
  await expect(page.locator("#field-authors-1-name")).toHaveValue("Zoë Li");
  await expect(page.locator("#field-authors-1-affiliation-id")).toHaveValue("1");
  await expect(page.locator("#field-authors-1-email")).toHaveValue("zoe@example.org");
  await expect(page.locator("#field-authors-2-name")).toHaveCount(0);
}

test("Clean Math Paper: add, edit and remove authors, replay history and reopen", async ({ page, browserName }, info) => {
  const original = await openStarter(page, "clean-math-paper");
  const states = [{ source: original, pages: await preview(page) }];
  async function edit(from, to, action) {
    const source = states.at(-1).source.replace(from, to);
    expect(source).not.toBe(states.at(-1).source);
    await change(page, source, action);
    states.push({ source, pages: await preview(page) });
  }

  // The new author follows the last record's shape, not the first one's numeric ID and ORCID.
  const first = '    (name: "Author 1", affiliation-id: 1, email: "author1@example.com", orcid: "0000-0000-0000-0000"),\n';
  const second = '    (name: "Author 2",  affiliation-id: "2,*", email: "author2@example.com"),\n';
  await edit(second, second + '    (name: "", affiliation-id: "", email: ""),\n', () => page.click("#field-authors-add"));
  await edit('name: ""', 'name: "Zoë Li"', () => page.fill("#field-authors-2-name", "Zoë Li"));
  await edit('affiliation-id: ""', 'affiliation-id: "1"', () => page.fill("#field-authors-2-affiliation-id", "1"));
  await edit('email: ""', 'email: "zoe@example.org"', () => page.fill("#field-authors-2-email", "zoe@example.org"));
  expect(states.at(-1).pages[0]).not.toBe(states[0].pages[0]);

  for (const width of [1024, 1100, 1280, 1500]) {
    await resizeAndFit(page, width);
    const clipped = await page.evaluate(() => {
      const panes = [document.scrollingElement, ...document.querySelectorAll(".toolbar, .rich-scroll, .fields, .record-row, #pages, .preview-bar")];
      return panes.filter((e) => e.scrollWidth > e.clientWidth + 1).map((e) => [e.className, e.scrollWidth, e.clientWidth]);
    });
    expect(clipped, `${width}px`).toEqual([]);
    await expect(page.locator("#field-authors-2-email")).toHaveValue("zoe@example.org");
    expect(await preview(page)).toEqual(states.at(-1).pages);
    await page.screenshot({ path: info.outputPath(`authors-${width}.png`), animations: "disabled" });
  }

  await edit(first, "", () => page.click("#field-authors-0-remove"));
  expect(states.at(-1).pages[0]).not.toBe(states.at(-2).pages[0]);
  await checkAuthors(page);
  for (const [command, steps] of [["undo", states.slice(0, -1).reverse()], ["redo", states.slice(1)]]) {
    for (const { source, pages } of steps) {
      await change(page, source, () => page.click(`#${command}`));
      expect(await preview(page)).toEqual(pages);
    }
    await expect(page.locator(`#${command}`)).toBeDisabled();
  }
  await checkAuthors(page);
  await saveAndReopen(page, info, states.at(-1).source, async (fresh) => {
    await checkAuthors(fresh);
    if (browserName === "chromium") await checkPdf(fresh, info);
  });
});
