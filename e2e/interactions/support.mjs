import { test as base, expect } from "@playwright/test";
import { spawnSync } from "node:child_process";
import { offline, open, preview, starter } from "../projects.mjs";

export { expect, preview };
export const mod = process.platform === "darwin" ? "Meta" : "Control";

// Poppler can report font and decoding errors even on a successful exit.
export function poppler(tool, ...args) {
  const { status, error, stdout, stderr } = spawnSync(tool, args, { encoding: "utf8" });
  if (error) throw error;
  expect(stderr, tool).toBe("");
  expect(status, tool).toBe(0);
  return stdout;
}

export async function downloadPdf(page, info, stage) {
  await page.click("#save-menu");
  const [download] = await Promise.all([page.waitForEvent("download"), page.click("#export-pdf")]);
  expect(download.suggestedFilename()).toMatch(/\.pdf$/);
  const file = info.outputPath(`${stage}.pdf`);
  await download.saveAs(file);
  const pages = poppler("pdfinfo", file).match(/^Pages:\s+(\d+)/m)[1];
  await expect(page.locator("#status")).toHaveAttribute("data-pages", pages);
  return file;
}

export const test = base.extend({
  page: async ({ page, baseURL }, use) => {
    const errors = [];
    await offline(page, baseURL, errors);
    await use(page);
    expect(errors).toEqual([]);
  },
});

export async function openStarter(page, name) {
  const { file, source } = starter(name);
  await open(page, file, source);
  await expect(page.locator("#doc-state")).toHaveText("Saved");
  return source;
}

// Fit follows pane measurements asynchronously. Wait for the first page to
// fill the new width, allowing the two 20px gutters and 14px scrollbar reserve.
export async function resizeAndFit(page, width) {
  await page.setViewportSize({ width, height: 820 });
  const first = page.locator("#pages .page").first();
  await expect.poll(() => first.evaluate((sheet) =>
    Math.abs(sheet.parentElement.clientWidth - 54 - sheet.getBoundingClientRect().width))).toBeLessThan(3);
}

export async function change(page, expected, action) {
  const generation = Number(await page.getAttribute("#status", "data-generation"));
  await action();
  await page.waitForFunction(() => window.__rich.idle(), null, { timeout: 10000 });
  // The uncontrolled Source textarea can stay at its last manual edit while
  // hidden. Its highlighted copy tracks the model, including all whitespace.
  await expect.poll(() => page.textContent("#source-hl code")).toBe(expected);
  await expect.poll(async () => Number(await page.getAttribute("#status", "data-generation")))
    .toBeGreaterThan(generation);
  await expect(page.locator("#status")).toHaveAttribute("data-errors", "0");
}

export async function saveAndReopen(page, info, source, check) {
  const edited = await preview(page);
  const [download] = await Promise.all([page.waitForEvent("download"), page.click("#save")]);
  expect(download.suggestedFilename()).toMatch(/\.typk$/);
  const saved = info.outputPath(download.suggestedFilename());
  await download.saveAs(saved);
  await expect(page.locator("#doc-state")).toHaveText(/^Saved/);
  const baseURL = new URL(page.url()).origin;
  const fresh = await page.context().browser().newPage({ baseURL, viewport: page.viewportSize(), serviceWorkers: "block" });
  const errors = [];
  try {
    await offline(fresh, baseURL, errors);
    expect(await open(fresh, saved, source)).toEqual(edited);
    await expect(fresh.locator("#doc-state")).toHaveText("Saved");
    await check(fresh);
    expect(errors).toEqual([]);
  } finally {
    await fresh.screenshot({ path: info.outputPath("reopened.png"), animations: "disabled" });
    await fresh.close();
  }
}
