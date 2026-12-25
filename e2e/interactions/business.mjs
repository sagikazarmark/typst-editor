import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import { test, expect, mod, openStarter, preview, change, saveAndReopen, downloadPdf, poppler } from "./support.mjs";

// Select only the intended source span. Let the browser and editor handle the edit and history.
async function replace(page, source, from, to) {
  const start = source.indexOf(from);
  expect(start).toBeGreaterThanOrEqual(0);
  expect(source.lastIndexOf(from)).toBe(start);
  const input = page.locator("#source");
  await input.focus();
  await input.evaluate((el, [a, b]) => el.setSelectionRange(a, b), [start, start + from.length]);
  const expected = source.replace(from, to);
  // Uncomment the CV header in a single undo step; type invoice values key by key.
  await change(page, expected, () => to.includes("\n") ? page.keyboard.insertText(to) : page.keyboard.type(to));
  await expect(input).toHaveValue(expected);
  return expected;
}

async function exportPdf(page, info, stage) {
  const file = await downloadPdf(page, info, stage);
  const render = info.outputPath(`${stage}-1`);
  poppler("pdftoppm", "-png", "-singlefile", "-scale-to", "1100", file, render);
  // Compare rendered content and image dimensions, independent of PDF object IDs.
  const images = poppler("pdfimages", "-list", file).matchAll(/^ *1 +\d+ +image +(\d+) +(\d+) /gm);
  return {
    layout: poppler("pdftotext", "-layout", file, "-"),
    images: Array.from(images, ([, width, height]) => `${width}x${height}`),
    render: createHash("sha256").update(readFileSync(`${render}.png`)).digest("hex"),
  };
}

test("classy-german-invoice: edit price and date in Source and export totals", async ({ page }, info) => {
  const source = await openStarter(page, "classy-german-invoice");
  const original = await preview(page);
  await page.click("#mode-source");
  const priced = await replace(page, source, "150.2", "175.25");
  const updated = await preview(page);
  expect(updated).not.toEqual(original);
  const dated = await replace(page, priced, "03", "29");
  expect(await preview(page)).not.toEqual(updated);
  await page.screenshot({ path: info.outputPath("source.png"), animations: "disabled" });

  // The starter uses the small-business exemption: subtotal and total must agree.
  const edited = await exportPdf(page, info, "edited");
  expect(edited.layout).toContain("29.09.2024");
  expect(edited.layout).toMatch(/The second service provided +175,25€/);
  expect(edited.layout).toMatch(/Summe: +375,25€/);
  expect(edited.layout).toMatch(/Gesamt: +375,25€/);
  expect(edited.layout).not.toMatch(/03\.09\.2024|150,20€|350,20€/);
  expect(edited.images).toContain("820x200"); // example_signature.png
  await saveAndReopen(page, info, dated, async (fresh) => {
    expect(await exportPdf(fresh, info, "reopened")).toEqual(edited);
  });
});

test("basic-cv-with-photo: enable the portrait, undo, redo and reopen", async ({ page }, info) => {
  const source = await openStarter(page, "basic-cv-with-photo");
  const original = await preview(page);
  expect((await exportPdf(page, info, "original")).images).not.toContain("1152x1152");
  await page.click("#mode-source");
  const header = `  // jobtitle: "Software Engineer",
  // header: "vertical",
  // profile-image: read("profile.jpg", encoding: none),`;
  const enabled = await replace(page, source, header, header.replaceAll("// ", ""));
  const withPhoto = await preview(page);
  expect(withPhoto).not.toEqual(original);
  const input = page.locator("#source");
  await change(page, source, () => input.press(`${mod}+z`));
  await expect(input).toHaveValue(source);
  expect(await preview(page)).toEqual(original);
  await change(page, enabled, () => input.press(`${mod}+Shift+z`));
  await expect(input).toHaveValue(enabled);
  expect(await preview(page)).toEqual(withPhoto);
  await page.screenshot({ path: info.outputPath("redo.png"), animations: "disabled" });
  const edited = await exportPdf(page, info, "edited");
  expect(edited.images).toContain("1152x1152"); // profile.jpg
  expect(edited.layout).toContain("Software Engineer");
  await saveAndReopen(page, info, enabled, async (fresh) => {
    await expect(fresh.locator("#field-header")).toHaveValue("vertical");
    await expect(fresh.locator("#field-jobtitle")).toHaveValue("Software Engineer");
    expect(await exportPdf(fresh, info, "reopened")).toEqual(edited);
  });
});
