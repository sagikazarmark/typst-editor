// Real template projects from `just starters`. Exercise both form and rich-text edits.
import { test, expect } from "@playwright/test";
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { offline, open, preview, starter, templates } from "./projects.mjs";

async function editText(page, text, replacement) {
  await page.evaluate((text) => {
    const lines = window.__rich.lineTexts();
    const row = lines.findIndex((line) => line.includes(text));
    if (row === -1) throw new Error(`Not in Visual: ${text}`);
    const line = lines[row];
    const start = [...line.slice(0, line.indexOf(text))].length;
    window.__rich.setSel([row, start], [row, start + [...text].length]);
  }, text);
  await page.waitForFunction((s) => document.getSelection().toString() === s, text);
  await page.keyboard.insertText(replacement);
}

// Compare the actual bytes, including files that are never displayed or imported.
function contents(file, entrypoint) {
  const unzip = (...args) => execFileSync("unzip", args, { maxBuffer: 128 * 1024 * 1024 });
  const names = unzip("-Z1", file).toString().trimEnd().split("\n");
  return {
    main: unzip("-p", file, `project/${entrypoint}`).toString(),
    names,
    digest: createHash("sha256").update(unzip("-p", file, "-x", "typst-pack.toml", `project/${entrypoint}`)).digest("hex"),
  };
}

for (const template of templates) {
  const { name, version, field, edit, replacement = `${edit} II`, sourceEdit, checkGlyphs,
    dependencies = [], entrypoint = "main.typ" } = template;
  test(`${name}:${version}`, async ({ page, browser, baseURL }, info) => {
    const { file, source } = starter(name);
    const errors = [];
    await offline(page, baseURL, errors);
    const start = Date.now();
    const before = await open(page, file, source);
    const openMs = Date.now() - start;
    if (checkGlyphs) {
      await expect(page.getByLabel(/^Add font for .+ \(U\+[0-9A-F]+\)$/u)).toHaveCount(0);
    }
    const compile = async () => Number(await page.getAttribute("#status", "data-compile-ms"));
    const initialCompileMs = await compile();
    const generation = Number(await page.getAttribute("#status", "data-generation"));
    if (sourceEdit) {
      await page.click("#mode-source");
      await page.locator("#source").evaluate((el, text) => {
        el.focus();
        const start = el.value.indexOf(text);
        el.setSelectionRange(start, start + text.length);
      }, edit);
    }
    const action = Date.now();
    if (sourceEdit) {
      await page.keyboard.insertText(replacement);
    } else if (field) {
      const input = page.locator(`#field-${field}`);
      await expect(input).toHaveValue(edit);
      await input.fill(replacement);
    } else {
      await editText(page, edit, replacement);
    }
    await page.waitForFunction((g) => Number(document.querySelector("#status")?.dataset.generation) > g, generation);
    await expect(page.locator("#doc-state")).toHaveText("Edited");
    const edited = await preview(page);
    const editMs = Date.now() - action;
    const editCompileMs = await compile();
    expect(edited).not.toEqual(before);
    await page.click("#mode-source");
    const expected = source.replace(edit, replacement);
    await expect(page.locator("#source")).toHaveValue(expected.replaceAll("\r\n", "\n"));
    await page.screenshot({ path: info.outputPath("source.png"), animations: "disabled" });
    const saving = Date.now();
    const [download] = await Promise.all([page.waitForEvent("download"), page.click("#save")]);
    const saved = info.outputPath(`${name}.typk`);
    await download.saveAs(saved);
    const saveMs = Date.now() - saving;
    const original = contents(file, entrypoint);
    for (const spec of [`${name}:${version}`, ...dependencies]) {
      expect(original.names).toContain(`packages/preview/${spec.replace(":", "/")}/typst.toml`);
    }
    expect(contents(saved, entrypoint)).toEqual({ ...original, main: expected });

    // A new context cannot fall back to the original session's packages, fonts or draft.
    const fresh = await browser.newPage({ baseURL, serviceWorkers: "block" });
    try {
      await offline(fresh, baseURL, errors);
      const reopening = Date.now();
      expect(await open(fresh, saved, expected)).toEqual(edited);
      console.log(name, JSON.stringify({ pages: before.length, openMs, initialCompileMs,
        editMs, editCompileMs, saveMs, reopenMs: Date.now() - reopening }));
      // Identical missing-glyph boxes would also pass the SVG comparison.
      if (checkGlyphs) {
        await expect(fresh.getByLabel(/^Add font for .+ \(U\+[0-9A-F]+\)$/u)).toHaveCount(0);
      }
      await fresh.screenshot({ path: info.outputPath("reopened.png"), animations: "disabled" });
      expect(errors).toEqual([]);
    } finally {
      await fresh.close();
    }
  });
}
