// Shared by the pinned round trips and the interaction suite.
import { expect } from "@playwright/test";
import { createHash } from "node:crypto";
import fs from "node:fs";
import { fileURLToPath } from "node:url";

const manifest = JSON.parse(fs.readFileSync(new URL("../corpus/starters.json", import.meta.url)));
const edits = JSON.parse(fs.readFileSync(new URL("./starter-edits.json", import.meta.url)));
export const templates = manifest.templates.map((template) => {
  const edit = edits[template.name];
  if (!edit) throw new Error(`Missing starter edit for ${template.name}`);
  return { ...template, ...edit };
});

export function starter(name) {
  const { version, entryImport } = templates.find((t) => t.name === name);
  const stem = fileURLToPath(new URL(`../target/starters/${name}`, import.meta.url));
  const source = fs.readFileSync(`${stem}.typ`, "utf8");
  expect(source).toContain(`@preview/${entryImport ?? `${name}:${version}`}`);
  return { file: `${stem}.typk`, source };
}

export async function offline(page, baseURL, errors) {
  page.on("pageerror", (e) => errors.push(e.message));
  await page.route("**/*", (route) => {
    const url = new URL(route.request().url());
    if (url.origin === baseURL) return route.continue();
    errors.push(`Unexpected request: ${url}`);
    return route.abort();
  });
}

export async function open(page, file, source) {
  await page.goto("/");
  await page.locator("#status[data-pages]").waitFor();
  await page.setInputFiles("#open-input", file);
  // Large embedded fonts can take longer than the default assertion timeout to unpack.
  // HTML textareas expose LF even when the file (e.g. Bookly) uses CRLF.
  await expect(page.locator("#source")).toHaveValue(source.replaceAll("\r\n", "\n"), { timeout: 15000 });
  await page.waitForFunction(() => window.__rich?.idle());
  return preview(page);
}

export async function preview(page) {
  const status = page.locator("#status[data-pages]");
  await expect(status).toHaveAttribute("data-errors", "0");
  const count = Number(await status.getAttribute("data-pages"));
  expect(count).toBeGreaterThan(0);
  const images = page.locator(".page > img");
  await expect(images).toHaveCount(count);
  // Compare all rendered pages across sessions, without logging huge SVG data URLs.
  const sources = await images.evaluateAll(async (imgs) => {
    await Promise.all(imgs.map((img) => img.decode()));
    return imgs.map((img) => img.src);
  });
  return sources.map((src) => createHash("sha256").update(src).digest("hex"));
}
