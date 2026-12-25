import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import { test, expect, openStarter, change, saveAndReopen, downloadPdf, poppler } from "./support.mjs";
import { templates } from "../projects.mjs";

async function checkPages(page, file) {
  // Read the SVG's native point sizes, independent of preview zoom and pixel rounding.
  const sizes = await page.locator(".page > img").evaluateAll((imgs) => imgs.map((img) => {
    const start = img.src.indexOf(",") + 1;
    const header = atob(img.src.slice(start, start + 512));
    const width = header.match(/width="([\d.]+)pt"/)[1];
    const height = header.match(/height="([\d.]+)pt"/)[1];
    return [Number(width), Number(height)];
  }));
  const count = Number(await page.getAttribute("#status", "data-pages"));
  expect(sizes).toHaveLength(count);
  const metadata = poppler("pdfinfo", "-f", "1", "-l", String(count), file);
  expect(Number(metadata.match(/^Pages:\s+(\d+)/m)[1])).toBe(count);
  const pages = [...metadata.matchAll(/^Page\s+\d+ size:\s+([\d.]+) x ([\d.]+) pts/gm)];
  expect(pages).toHaveLength(count);
  for (const [i, [, width, height]] of pages.entries()) {
    expect(Number(width), `page ${i + 1} width`).toBeCloseTo(sizes[i][0], 2);
    expect(Number(height), `page ${i + 1} height`).toBeCloseTo(sizes[i][1], 2);
  }
}

function checkLayout(name, layout, file, expected) {
  const pages = layout.split("\f");
  const [first, second] = pages;
  expect(first).toContain(expected);
  if (name === "charged-ieee") {
    expect(first).toMatch(/haug@typst\.app {10,}maedje@typst\.app/);
    expect(first).toMatch(/𝑎\s*\+\s*𝑏\s*=\s*𝛾\s+\(1\)/u);
    expect(first).toContain("researchers [1], [2]");
    expect(second).toMatch(/Earth +149\.6/);
    expect(second).toContain("[1] R. Astley and L. Morris");
    expect(second).toContain("[2] L. Morris and R. Astley");
    return [1, 2];
  }

  const images = poppler("pdfimages", "-list", file);
  if (name === "minimalbc") {
    expect(first).toMatch(/📱 +\+000 00 000000\s+📧 +me@me\.com\s+🌐 +example\.com/u);
    expect(images).toMatch(/^ *1 +\d+ +image +837 +1166 /m); // company_logo.png
    return [1];
  }

  expect(first).toContain("Goro Akechi");
  expect(layout).toContain("citation [1]; this one is more specific [2, page. 162]");
  expect(layout).toContain("[2] J. Smith and A. Jones, Book Title");
  expect(images).toMatch(/^ *1 +\d+ +image +582 +832 /m); // cover
  const figure = pages.findIndex((p) => p.includes("Figure 4.1: Figure caption."));
  expect(figure, "page with Figure 4.1").toBeGreaterThan(0);
  expect(pages[figure]).toMatch(/Treatment 1 +0\.0003262 +0\.562/);
  expect(images).toMatch(new RegExp(`^ *${figure + 1} +\\d+ +image +830 +169 `, "m"));
  return [1, figure + 1];
}

async function exportPdf(page, info, stage, name, expected, absent) {
  await expect(page.getByLabel(/^Add font for .+ \(U\+[0-9A-F]+\)$/u)).toHaveCount(0);
  const file = await downloadPdf(page, info, stage);
  await checkPages(page, file);
  const fonts = poppler("pdffonts", file).trimEnd().split("\n").slice(2);
  expect(fonts.length).toBeGreaterThan(0);
  for (const font of fonts) {
    // emb, sub, uni, object ID: every font embedded with a Unicode map.
    expect(font).toMatch(/ +yes +(?:yes|no) +yes +\d+ +\d+$/);
  }

  const layout = poppler("pdftotext", "-layout", file, "-");
  expect(layout).not.toMatch(/[\u0000\uFFFD]/u);
  expect(layout).not.toContain(absent);
  const renders = checkLayout(name, layout, file, expected).map((number) => {
    const path = info.outputPath(`${stage}-${number}`);
    poppler("pdftoppm", "-png", "-singlefile", "-scale-to", "1100", "-f", String(number), file, path);
    return createHash("sha256").update(readFileSync(`${path}.png`)).digest("hex");
  });
  return { layout, renders };
}

for (const [name, replacement] of [
  ["charged-ieee", "Renée Park"],
  ["minimalbc", "André Silva"],
  ["orange-book", "A Field Guide"],
]) {
  test(`${name} PDF export`, async ({ page }, info) => {
    const { field, edit } = templates.find((t) => t.name === name);
    const source = await openStarter(page, name);
    const original = await exportPdf(page, info, "original", name, edit, replacement);
    const expected = source.replace(edit, replacement);
    await change(page, expected, () => page.locator(`#field-${field}`).fill(replacement));
    const edited = await exportPdf(page, info, "edited", name, replacement, edit);
    expect(edited.renders[0]).not.toBe(original.renders[0]);
    await saveAndReopen(page, info, expected, async (fresh) => {
      expect(await exportPdf(fresh, info, "reopened", name, replacement, edit)).toEqual(edited);
    });
  });
}
