import { test, expect, openStarter, preview, change, saveAndReopen, mod } from "./support.mjs";

// Check both ends of the browser selection and the model's rendered selection.
async function expectCaret(page, file, line, offset) {
  await expect(page.locator("#file")).toHaveValue(file);
  const row = await line.evaluate((el) => [...document.querySelectorAll("#rich [data-len]")].indexOf(el));
  expect(row).toBeGreaterThanOrEqual(0);
  const point = [row, offset];
  await expect(page.locator("#rich")).toBeFocused();
  await expect(page.locator("#rich")).toHaveAttribute("data-sel", [...point, ...point].join(","));
  expect(await page.evaluate(() => window.__rich.domSel())).toEqual([point, point]);
}

test("Classic MSc Thesis: grouped prose, table and chapter undo/redo, then save and reopen", async ({ page }, info) => {
  const source = await openStarter(page, "classic-msc-thesis");
  await expect(page.locator("#file")).toHaveValue("main.typ");
  const initial = await preview(page);
  const undo = (text) => change(page, text, () => page.keyboard.press(`${mod}+z`));
  const redo = (text) => change(page, text, () => page.keyboard.press(`${mod}+Shift+z`));
  const abstract = page.locator("#rich .ln").filter({ hasText: "The abstract is" });
  const note = source.replace("The abstract is", "Note: The abstract is");
  await abstract.click({ position: { x: 20, y: 10 } });
  await page.keyboard.press("Home");
  await change(page, note, () => page.keyboard.type("Note: "));
  await expectCaret(page, "main.typ", abstract, "Note: ".length);
  const withNote = await preview(page);
  expect(withNote).not.toEqual(initial);
  await undo(source);
  await expectCaret(page, "main.typ", abstract, 0);
  expect(await preview(page)).toEqual(initial);
  await redo(note);
  await expectCaret(page, "main.typ", abstract, "Note: ".length);
  expect(await preview(page)).toEqual(withNote);

  // The certificate's styled name follows a bold label and a one-character #h atom.
  const author = page.locator("#rich .cell .ln").filter({ hasText: "Your Name" });
  const end = "Author \uFFFC Your Name".length;
  const main = note.replace("[Your Name]]", "[Your Name III]]");
  await author.getByText("Your Name", { exact: true }).click();
  await page.keyboard.press("End");
  await change(page, main, () => page.keyboard.type(" III"));
  await expectCaret(page, "main.typ", author, end + " III".length);
  const signed = await preview(page);
  expect(signed).not.toEqual(withNote);
  await undo(note);
  await expectCaret(page, "main.typ", author, end);
  expect(await preview(page)).toEqual(withNote);

  // A read-only trip through Source preserves redo even if we click elsewhere.
  await page.click("#mode-source");
  await expect(page.locator("#file")).toHaveValue("main.typ");
  await expect(page.locator("#source")).toBeVisible();
  await expect(page.locator("#source")).toHaveValue(note);
  await page.click("#mode-rich");
  await abstract.click();
  await redo(main);
  await expectCaret(page, "main.typ", author, end + " III".length);
  expect(await preview(page)).toEqual(signed);

  // A file switch, in contrast, starts a new history for the selected file.
  const chapter = "chapters/01-introduction.typ";
  await page.selectOption("#file", chapter);
  await expect(page.locator("#source")).toHaveValue(/^= Introduction\n/);
  const original = await page.locator("#source").inputValue();
  const revised = original.replace("= Introduction", "= An Introduction");
  const heading = page.locator("#rich h1").filter({ hasText: "Introduction" });
  await expect(page.locator("#undo")).toBeDisabled();
  await expect(page.locator("#redo")).toBeDisabled();
  await heading.click();
  await page.keyboard.press("Home");
  await change(page, revised, () => page.keyboard.type("An "));
  await expectCaret(page, chapter, heading, "An ".length);
  const complete = await preview(page);
  expect(complete).not.toEqual(signed);
  await undo(original);
  await expectCaret(page, chapter, heading, 0);
  await expect(page.locator("#undo")).toBeDisabled();
  expect(await preview(page)).toEqual(signed);
  await redo(revised);
  await expectCaret(page, chapter, heading, "An ".length);
  expect(await preview(page)).toEqual(complete);

  await page.selectOption("#file", "main.typ");
  await expect(page.locator("#source")).toHaveValue(main);
  await expect(page.locator("#file")).toHaveValue("main.typ");
  await expect(page.locator("#undo")).toBeDisabled();
  await saveAndReopen(page, info, main, async (fresh) => {
    await expect(fresh.locator("#file")).toHaveValue("main.typ");
    await expect(fresh.locator("#rich .cell .styled").filter({ hasText: "Your Name III" })).toBeVisible();
    await fresh.selectOption("#file", chapter);
    await expect(fresh.locator("#source")).toHaveValue(revised);
    await expect(fresh.locator("#file")).toHaveValue(chapter);
    await expect(fresh.locator("#rich h1")).toHaveText("An Introduction");
  });
});
