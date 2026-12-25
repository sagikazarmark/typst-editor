import { test, expect, openStarter, preview, change, saveAndReopen } from "./support.mjs";

test("Invar: replay field and payment history across modes", async ({ page }, info) => {
  const original = await openStarter(page, "invar");
  await expect(page.locator("#file")).toHaveCount(0);
  const states = [{ source: original, pages: await preview(page) }];
  async function edit(from, to, action) {
    const source = states.at(-1).source.replace(from, to);
    expect(source).not.toBe(states.at(-1).source);
    await change(page, source, action);
    states.push({ source, pages: await preview(page) });
  }

  const sender = page.locator("#field-sender-name");
  await sender.click();
  await page.keyboard.press("End");
  await edit("SENDER NAME", "SENDER NAME ABC", () => page.keyboard.type(" ABC"));
  const caret = () => sender.evaluate((e) => [e.selectionStart, e.selectionEnd]);
  expect(await caret()).toEqual([15, 15]);
  await change(page, original, () => page.click("#undo"));
  expect(await caret()).toEqual([11, 11]);
  await change(page, states[1].source, () => page.click("#redo"));
  expect(await caret()).toEqual([15, 15]);
  await edit("year: 2026,\n      month: 9,\n      day: 1,", "year: 2028,\n      month: 2,\n      day: 29,",
    () => page.fill("#field-date", "2028-02-29"));
  await edit("due: 14", "due: 30", () => page.fill("#field-due", "30"));
  await edit('"Item 1":', '"Design":', async () => {
    await page.fill("#field-items-key-0", "Design");
    await page.keyboard.press("Tab");
  });
  await edit('"Design": 0', '"Design": 360', () => page.fill("#field-items-Design", "360"));
  const record = '    (\n      "FIELD": "ENTRY",\n    ),\n';
  await edit(record, record + '    ("FIELD": ""),\n', () => page.click("#field-payment-add"));
  await edit('"FIELD": ""', '"FIELD": "Bank"', () => page.fill("#field-payment-1-FIELD", "Bank"));
  await edit(record, "", () => page.click("#field-payment-0-remove"));
  expect(states.at(-1).pages).not.toEqual(states[0].pages);
  await expect(page.locator("#doc-state")).toHaveText("Edited");
  await page.click("#mode-source");
  await expect(page.locator("#source")).toHaveValue(states.at(-1).source);
  await page.click("#mode-rich");

  for (const [command, steps] of [["undo", states.slice(0, -1).reverse()], ["redo", states.slice(1)]]) {
    for (const { source, pages } of steps) {
      await change(page, source, () => page.click(`#${command}`));
      expect(await preview(page)).toEqual(pages);
    }
    await expect(page.locator(`#${command}`)).toBeDisabled();
  }
  await saveAndReopen(page, info, states.at(-1).source, async (fresh) => {
    await expect(fresh.locator("#field-date")).toHaveValue("2028-02-29");
    await expect(fresh.locator("#field-items-Design")).toHaveValue("360");
    await expect(fresh.locator("#field-payment-0-FIELD")).toHaveValue("Bank");
    await expect(fresh.locator("#field-payment-1-FIELD")).toHaveCount(0);
  });
});
