import { change, expect, mod, openStarter, test } from "./support.mjs";

const link = '#link("https://amateurs.team")[amateurs.team]';

// Observe what the editor actually wrote before the browser filters clipboard types.
async function observe(page, type) {
  await page.evaluate(type => {
    window.addEventListener(type, e => {
      window.written = {
        type: e.type, trusted: e.isTrusted, handled: e.defaultPrevented,
        text: e.clipboardData.getData("text/plain"),
        html: e.clipboardData.getData("text/html"),
        typst: e.clipboardData.getData("application/x-typst"),
      };
    }, { once: true });
  }, type);
}

async function select(page, a, h) {
  await page.evaluate(([a, h]) => {
    window.__rich.setSel(a, h);
    document.querySelectorAll("#rich [data-len]")[a[0]].scrollIntoView({ block: "center" });
  }, [a, h]);
  await expect(page.locator("#rich")).toBeFocused();
  await expect.poll(() => page.evaluate(() => window.__rich.domSel())).toEqual([a, h ?? a]);
  if (h) await page.waitForFunction(() => window.__rich.clip(), null, { timeout: 5000 });
}

async function copy(page, source, a, h) {
  await select(page, a, h);
  await observe(page, "copy");
  await page.keyboard.press(`${mod}+c`);
  expect(await page.textContent("#source-hl code")).toBe(source);
  expect(await page.evaluate(() => window.__rich.domSel())).toEqual([a, h]);
  return page.evaluate(() => window.written);
}

async function edit(page, key, expected, a, h = a) {
  await change(page, expected, () => page.keyboard.press(`${mod}+${key}`));
  await expect(page.locator("#rich")).toBeFocused();
  expect(await page.evaluate(() => window.__rich.domSel()), key).toEqual([a, h]);
  expect(await page.getAttribute("#rich", "data-sel"), key).toBe([a, h].flat().join(","));
}

test("Basic Resume: copy a formatted list excerpt to the start of another item", async ({ page }, info) => {
  const source = await openStarter(page, "basic-resume");
  const lines = await page.evaluate(() => window.__rich.lineTexts());
  const i = lines.findIndex((l) => l.startsWith("Founder of Les Amateurs"));
  expect(i).toBeGreaterThan(0);
  const bold = source.replace("Founder of", "*Founder* of");
  const formatted = bold.replace("of Les Amateurs", "of _Les Amateurs_");
  await select(page, [i, 0], [i, "Founder".length]);
  await edit(page, "b", bold, [i, 0], [i, "Founder".length]);
  await select(page, [i, "Founder of ".length], [i, "Founder of Les Amateurs".length]);
  await edit(page, "i", formatted, [i, "Founder of ".length], [i, "Founder of Les Amateurs".length]);

  const text = "Founder of Les Amateurs (amateurs.team)";
  const item = `- *Founder* of _Les Amateurs_ (${link})`;
  expect(await copy(page, formatted, [i, 0], [i, text.length])).toEqual({
    type: "copy", trusted: true, handled: true, typst: item, text: `- ${text}`,
    html: expect.stringContaining('<li><strong>Founder</strong> of <em>Les Amateurs</em> (<a href="https://amateurs.team">amateurs.team</a>)</li>'),
  });
  await page.screenshot({ path: info.outputPath("copied.png"), animations: "disabled" });
  await select(page, [i + 1, 0]);
  const pasted = formatted.replace("- Organized", `${item}\n- Organized`);
  await edit(page, "v", pasted, [i + 1, text.length]);
  await edit(page, "z", formatted, [i + 1, 0]);
  await edit(page, "Shift+z", pasted, [i + 1, text.length]);
  await page.screenshot({ path: info.outputPath("pasted.png"), animations: "disabled" });
});

// The starter only has headings, code and list items. Add ordinary paragraphs
// under Skills so a selected fragment can be pasted inline.
async function skills(page, paragraphs) {
  const original = await openStarter(page, "basic-resume");
  const source = original.replace("== Skills", `== Skills\n\n${paragraphs}\n`);
  await page.click("#mode-source");
  await change(page, source, () => page.fill("#source", source));
  await page.click("#mode-rich");
  await expect(page.locator("#rich")).toBeVisible();
  const i = await page.evaluate(() => window.__rich.lineTexts().findIndex((l) => l.startsWith("Focus:")));
  expect(i).toBeGreaterThan(0);
  return { source, i };
}

test("Basic Resume: cut and restore a backwards selection across paragraphs", async ({ page }, info) => {
  const fragment = `*JavaScript* and _Python_.\n\nProjects: ${link}`;
  const { source, i } = await skills(page, `Focus: ${fragment}.`);
  const from = [i, "Focus: ".length];
  const to = [i + 1, "Projects: amateurs.team".length];
  await select(page, to, from);
  await page.screenshot({ path: info.outputPath("selected.png"), animations: "disabled" });
  const cut = source.replace(fragment, "");
  await observe(page, "cut");
  await edit(page, "x", cut, from);
  expect(await page.evaluate(() => window.written)).toEqual({
    type: "cut", trusted: true, handled: true, typst: fragment,
    text: "JavaScript and Python.\nProjects: amateurs.team",
    html: expect.stringContaining('<p><strong>JavaScript</strong> and <em>Python</em>.</p><p>Projects: <a href="https://amateurs.team">amateurs.team</a></p>'),
  });
  await edit(page, "z", source, to, from);
  await edit(page, "Shift+z", cut, from);
  await edit(page, "v", source, to);
  await edit(page, "z", cut, from);
  await edit(page, "Shift+z", source, to);
  await page.screenshot({ path: info.outputPath("restored.png"), animations: "disabled" });
});

test("Basic Resume: pasting over a selection preserves both boundary spaces (#52)", async ({ page }, info) => {
  const fragment = ` *JavaScript* and _Python_ at ${link} `;
  const text = " JavaScript and Python at amateurs.team ";
  const { source, i } = await skills(page, `Focus:${fragment}today.\n\nTools: Git available.`);
  const start = "Focus:".length;
  const copied = await copy(page, source, [i, start], [i, start + text.length]);
  expect(copied.text).toBe(text);
  const from = [i + 1, "Tools:".length];
  const to = [i + 1, "Tools: Git ".length];
  await select(page, from, to);
  await page.screenshot({ path: info.outputPath("replace.png"), animations: "disabled" });
  const pasted = source.replace("Tools: Git ", `Tools:${fragment}`);
  const caret = [i + 1, from[1] + text.length];
  await edit(page, "v", pasted, caret);
  await edit(page, "z", source, from, to);
  await edit(page, "Shift+z", pasted, caret);
  await page.screenshot({ path: info.outputPath("spaces.png"), animations: "disabled" });
});
