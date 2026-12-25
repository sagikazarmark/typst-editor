import { change, expect, openStarter, resizeAndFit, test } from "./support.mjs";

const widths = [1024, 1100, 1280, 1500];

// Match both ends of the actual DOM selection to the expected cell, even for
// indistinguishable blank signatures.
async function selection(page, cell, anchor = 0, head = anchor) {
  await page.waitForFunction(() => window.__rich.idle());
  const line = await cell.evaluate((c) =>
    [...document.querySelectorAll("#rich [data-len]")].indexOf(c.querySelector("[data-len]")));
  expect(line).toBeGreaterThanOrEqual(0);
  expect(await page.evaluate(() => window.__rich.domSel())).toEqual([[line, anchor], [line, head]]);
}

async function move(page, key, cell) {
  await page.keyboard.press(key);
  await selection(page, cell);
}

async function checkLayout(page, grid, info, width) {
  const editor = page.getByRole("textbox", { name: "Document", exact: true });
  await expect(editor).toBeFocused();
  await expect(editor).toHaveAttribute("aria-multiline", "true");
  await expect(page.getByRole("button", { name: "Bold", exact: true })).toBeEnabled();
  await grid.evaluate((g) => g.scrollIntoView({ block: "center" }));
  await expect(grid).toBeInViewport({ ratio: 1 });
  await page.screenshot({ path: info.outputPath(`table-${width}.png`), animations: "disabled" });

  // Bars may wrap, but every control must fit and be reachable. Neither the
  // fixed 12 cm column nor the four Results columns should need side scrolling.
  const clipped = await grid.evaluate((g) => {
    const pane = g.closest(".rich-scroll");
    const bars = [...document.querySelectorAll(".topbar, .formatbar")];
    const failures = [];
    for (const el of [document.documentElement, pane, ...bars, g, ...g.children]) {
      if (el.scrollWidth > el.clientWidth + 1 || (el !== pane && el.scrollHeight > el.clientHeight + 1))
        failures.push(el.className || el.tagName);
    }
    for (const box of [g, ...bars]) {
      const bounds = box.getBoundingClientRect();
      const items = box === g ? g.children : box.querySelectorAll("button, select, input:not([type=file])");
      for (const item of items) {
        const r = item.getBoundingClientRect();
        if (box !== g && !r.width && !r.height) continue; // folded controls
        const hit = document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2);
        if (!r.width || !r.height || r.left < bounds.left - 1 || r.right > bounds.right + 1 ||
            r.top < bounds.top - 1 || r.bottom > bounds.bottom + 1 || !item.contains(hit))
          failures.push(item.id || item.outerHTML);
      }
    }
    return failures;
  });
  expect(clipped, `Clipped or unreachable at ${width}px`).toEqual([]);
}

test("Classic MSc Thesis: nested certificate roles and blank signatures", async ({ page }, info) => {
  const source = await openStarter(page, "classic-msc-thesis");
  const grid = page.locator('#rich .hole[data-name="certificate"] .table-grid');
  const cells = grid.locator(".cell");
  await expect(cells).toHaveCount(6);
  const tutor = cells.nth(0), signature = cells.nth(1);
  for (const width of widths) {
    await resizeAndFit(page, width);
    await tutor.getByText("Academic Tutor").click();
    await move(page, "Home", tutor);
    await move(page, "Tab", signature);
    // Put the previous cell above the viewport. Up must reveal it without a click.
    await signature.evaluate((c) => c.scrollIntoView({ block: "start" }));
    await expect(tutor.locator(".ln")).not.toBeInViewport();
    await move(page, "ArrowUp", tutor);
    await expect(tutor.locator(".ln")).toBeInViewport({ ratio: 0.96 }); // allow subpixel scroll rounding
    await move(page, "ArrowDown", signature);
    await move(page, "Tab", cells.nth(2));
    await move(page, "Shift+Tab", signature);
    await checkLayout(page, grid, info, width);
  }
  await expect(page.locator("#source")).toHaveValue(source);
  const signed = source.replace("[Dr. Tutor Name]], [],", "[Dr. Tutor Name]], [A. Chen],");
  await change(page, signed, () => page.keyboard.type("A. Chen"));
  await selection(page, signature, 7);
  await move(page, "Shift+Tab", tutor);
  await page.keyboard.press("End");
  for (let i = 0; i < 4; i++) await page.keyboard.press("Shift+ArrowLeft");
  await selection(page, tutor, 31, 27);
  expect(await page.evaluate(() => getSelection().toString())).toBe("Name");
  const renamed = signed.replace("[Dr. Tutor Name]", "[Dr. Tutor Chen]");
  await change(page, renamed, () => page.keyboard.type("Chen"));
  await selection(page, tutor, 31);
});

test("Classic MSc Thesis: the certificate comment does not hide table actions (#55)", async ({ page }) => {
  const source = await openStarter(page, "classic-msc-thesis");
  const grid = page.locator('#rich .hole[data-name="certificate"] .table-grid');
  await grid.getByText("Academic Tutor").click();
  await page.keyboard.press("Home");
  await expect(page.getByRole("group", { name: "Table", exact: true }).getByRole("button")).toHaveCount(4);
  const added = source.replace("[Dr. Tutor Name]], [],", "[Dr. Tutor Name]], [], [],");
  await change(page, added, () => page.click("#row-add"));
  await expect(grid.locator(".cell")).toHaveCount(7);
  await change(page, source, () => page.click("#undo"));
  await expect(grid.locator(".cell")).toHaveCount(6);
});

test("Classic MSc Thesis: Tab reveals cells beyond either pane edge (#54)", async ({ page }) => {
  const source = await openStarter(page, "classic-msc-thesis");
  const cells = page.locator('#rich .hole[data-name="certificate"] .table-grid .cell');
  await cells.nth(0).getByText("Academic Tutor").click();
  await move(page, "Home", cells.nth(0));
  await move(page, "Tab", cells.nth(1));
  for (const [edge, key, from, to] of [["end", "Tab", 1, 2], ["start", "Shift+Tab", 2, 1]]) {
    await cells.nth(from).evaluate((c, block) => c.scrollIntoView({ block }), edge);
    const line = cells.nth(to).locator(".ln");
    await expect(line).not.toBeInViewport();
    await move(page, key, cells.nth(to));
    await expect(line).toBeInViewport({ ratio: 0.96 });
  }
  await expect(page.locator("#source")).toHaveValue(source);
});

test("Classic MSc Thesis: navigate the Results figure and edit a mean", async ({ page }, info) => {
  await openStarter(page, "classic-msc-thesis");
  await page.getByRole("combobox", { name: "File" }).selectOption("chapters/03-results.typ");
  const source = page.locator("#source");
  await expect(source).toHaveValue(/= Results/);
  const original = await source.inputValue();
  const grid = page.locator("#rich .table-grid");
  const cells = grid.locator(".cell");
  await expect(cells).toHaveCount(20);
  await expect(grid.locator(".header")).toHaveText(["Group", "n", "Mean", "SD"]);
  const ops = page.getByRole("group", { name: "Table", exact: true });
  for (const width of widths) {
    await resizeAndFit(page, width);
    await grid.getByText("Mean", { exact: true }).click();
    await move(page, "Home", cells.nth(2));
    await expect(page.getByRole("button", { name: "Bold", exact: true })).toHaveAttribute("aria-pressed", "true");
    await move(page, "ArrowDown", cells.nth(6));
    await move(page, "Tab", cells.nth(7));
    await move(page, "Tab", cells.nth(8)); // across the row boundary
    await move(page, "Shift+Tab", cells.nth(7));
    await move(page, "ArrowUp", cells.nth(3)); // SD header
    await move(page, "ArrowDown", cells.nth(7));
    await move(page, "ArrowDown", cells.nth(11));
    await move(page, "Shift+Tab", cells.nth(10)); // Group B mean
    await page.keyboard.press("ArrowRight");
    await page.keyboard.press("ArrowRight");
    await page.keyboard.press("Shift+ArrowRight");
    await page.keyboard.press("Shift+ArrowRight");
    await selection(page, cells.nth(10), 2, 4);
    expect(await page.evaluate(() => getSelection().toString())).toBe("97");
    for (const name of ["Add a row below", "Add a column to the right", "Delete this row", "Delete this column"])
      await expect(ops.getByRole("button", { name })).toBeEnabled();
    await expect(page.locator('.page[data-page="10"] #marker')).toBeInViewport();
    await checkLayout(page, grid, info, width);
  }
  await expect(source).toHaveValue(original);
  const edited = original.replace("[Group B], [131], [3.97]", "[Group B], [131], [3.95]");
  await change(page, edited, () => page.keyboard.type("95"));
  await selection(page, cells.nth(10), 4);
  await expect(cells.nth(10)).toHaveText("3.95");
});
