// Browser checks of the two-field example (typst-editor-dioxus embedded in a form): two editors on
// one page stay independent. Run from e2e/ after `just build-fields`: node fields.mjs [chromium]
// Prints PASS/FAIL per check and exits non-zero on any failure.
import * as pw from "@playwright/test";
import { spawn } from "node:child_process";

const root = process.env.BUNDLE ?? "../target/dx/typst-editor-example-fields/release/web/public";
const server = spawn("node", ["serve.mjs", root, "4203"], { stdio: "ignore" });
await new Promise((r) => setTimeout(r, 500));
// A server left on the port would be tested instead of this bundle.
if (server.exitCode !== null) throw new Error("port 4203 is taken: is an old serve.mjs still running?");

let failures = 0;
const check = (name, ok, detail = "") => {
  if (!ok) failures++;
  console.log(`${ok ? "PASS" : "FAIL"} ${name}${detail ? ` — ${detail}` : ""}`);
};

const browser = await pw[process.argv[2] ?? "chromium"].launch();
const page = await browser.newPage({ viewport: { width: 1400, height: 900 } });
page.on("pageerror", (e) => check("no browser errors", false, e.message));
const mod = process.platform === "darwin" ? "Meta" : "Control";
const text = (sel) => page.$eval(sel, (e) => e.textContent);
// Whether an element shows whole: nothing clips or covers its corners.
const shown = (sel) => page.$eval(sel, (e) => {
  const r = e.getBoundingClientRect();
  return [[r.left + 12, r.top + 12], [r.right - 12, r.top + 12], [r.left + 12, r.bottom - 12], [r.right - 12, r.bottom - 12]]
    .every(([x, y]) => x < innerWidth && y < innerHeight && e.contains(document.elementFromPoint(x, y)));
});
const gen = (id) => page.$eval(`#${id}-status`, (e) => Number(e.dataset.generation));

try {
  await page.goto("http://127.0.0.1:4203/");
  await page.waitForSelector("#te1-status[data-pages]", { timeout: 30000 });
  await page.waitForFunction(() => document.querySelector("#te2-rich")?.textContent.includes("Outline"));

  check("each field shows its own document",
    (await text("#te1-rich")).includes("as you type") && !(await text("#te1-rich")).includes("Outline")
      && (await text("#te2-rich")).includes("incremental"));
  const dupes = await page.evaluate(() => {
    const seen = new Map();
    for (const e of document.querySelectorAll("[id]")) seen.set(e.id, (seen.get(e.id) ?? 0) + 1);
    return [...seen].filter(([, n]) => n > 1).map(([id]) => id);
  });
  check("no element id is used twice", dupes.length === 0, dupes.join(", "));
  check("the preview shows the first field", (await text("#preview-of")) === "Abstract");

  // The preview's marker shows at the cursor's character, not at the start of its text.
  const markerX = () => page.$eval("#te1-marker", (e) => e.getBoundingClientRect().left).catch(() => null);
  await page.click("#te1-rich p");
  await page.keyboard.press("End");
  await page.waitForSelector("#te1-marker");
  await page.waitForTimeout(300);
  const atEnd = await markerX();
  await page.keyboard.press("Home");
  await page.waitForFunction((x) => document.querySelector("#te1-marker")?.getBoundingClientRect().left < x - 50, atEnd)
    .catch(() => {});
  const atStart = await markerX();
  check("the preview's marker follows the cursor along the line", atEnd > atStart + 100, `${atStart} → ${atEnd}`);

  // Typing in the first field changes it alone, and its pages follow.
  const g1 = await gen("te1");
  await page.click("#te1-rich p");
  await page.keyboard.press("End");
  await page.keyboard.type(" Fast.");
  await page.waitForFunction((g) => Number(document.querySelector("#te1-status")?.dataset.generation) > g, g1);
  check("typing reaches the first field", (await text("#te1-rich")).includes("how. Fast."));
  check("and not the second", !(await text("#te2-rich")).includes("Fast."));
  await page.waitForFunction((x) => document.querySelector("#te1-marker")?.getBoundingClientRect().left > x + 5, atEnd)
    .catch(() => {});
  check("once laid out, the marker is after what was typed", (await markerX()) > atEnd + 5);
  // Copy carries the Typst (the host's serde_json has `arbitrary_precision`: the clip's numbers
  // reach the shim as numbers).
  await page.evaluate(() => window.__richEditors["te1-rich"].setSel([0, 0], [0, 5]));
  await page.waitForFunction(() => window.__richEditors["te1-rich"].clip(), null, { timeout: 5000 }).catch(() => {});
  const clip = await page.evaluate(() => window.__richEditors["te1-rich"].clip());
  check("copying a selection carries its Typst", clip?.typst === "Typst", JSON.stringify(clip));

  // Focusing the second field shows its pages.
  await page.click("#te2-rich .item:last-of-type");
  await page.waitForSelector("#te2-status[data-pages]");
  check("the preview follows the focus", (await text("#preview-of")) === "Outline"
    && (await page.$("#te1-status")) === null && (await page.$("#te2-pages .page > img")) !== null);

  // Its own bar formats it.
  await page.dblclick("#te2-rich .item:last-of-type span");
  await page.click("#te2-bold");
  await page.waitForFunction(() => document.querySelector("#te2-rich .item:last-of-type .strong"));
  check("the second field's bar formats the second field",
    (await page.$("#te2-rich .item:last-of-type .strong")) !== null
      // The first field's one bold run ("as you type"), and no more.
      && (await page.$$("#te1-rich .strong")).length === 1);
  check("the first field's bar follows its own caret, not the other's",
    (await page.$eval("#te2-bold", (e) => e.getAttribute("aria-pressed"))) === "true"
      && (await page.$eval("#te1-bold", (e) => e.getAttribute("aria-pressed"))) === "false");

  // Undo is per field.
  await page.click("#te1-rich p");
  await page.keyboard.press(`${mod}+z`);
  await page.waitForFunction(() => !document.querySelector("#te1-rich").textContent.includes("Fast."));
  check("undo in the first field undoes its typing", !(await text("#te1-rich")).includes("Fast."));
  check("and keeps the second field's bold", (await page.$("#te2-rich .strong")) !== null);

  // One popover at a time per editor; a click elsewhere closes it.
  await page.click("#te1-insert");
  check("the first field's Insert opens its menu", (await page.$("#te1-insert-menu")) !== null);
  check("and nothing clips it (Insert)", await shown("#te1-insert-menu"));
  await page.click("#te2-style");
  await page.waitForFunction(() => !document.querySelector("#te1-insert-menu"));
  check("opening the second field's Style menu closes the first's",
    (await page.$("#te2-type-h1")) !== null && (await page.$("#te1-insert-menu")) === null);
  check("the Style menu shows whole", await shown("#te2-type-h6"));
  await page.keyboard.press("Escape");
  await page.waitForFunction(() => !document.querySelector("#te2-type-h1"));
  check("Escape closes it", true);

  // Ctrl+K opens the link popover of the field it is pressed in.
  await page.click("#te2-rich .item:first-of-type");
  await page.keyboard.press(`${mod}+k`);
  await page.waitForSelector("#te2-link-url");
  check("Ctrl+K asks for a link in its own field", (await page.$("#te1-link-url")) === null);
  check("its label is on one line", await page.$eval("#te2-link-url", (i) => {
    const l = i.closest(".link-menu").querySelector("label").getBoundingClientRect();
    return l.height < 1.6 * parseFloat(getComputedStyle(i).fontSize);
  }));
  check("and nothing clips it (Link)", await shown("#te2-link-url"));
  // Enter in the link field applies the link; it does not submit the host's form.
  await page.keyboard.type("https://typst.app");
  await page.keyboard.press("Enter");
  await page.waitForFunction(() => !document.querySelector("#te2-link-url"));
  check("Enter in an editor's field does not submit the host's form", (await page.$("#submitted")) === null);
  await page.keyboard.press(`${mod}+z`);

  // A narrow bar keeps to one row, folding what does not fit into More.
  const bar = (id) => page.$eval(`#${id}-bold`, (b) => {
    const shown = [...b.closest(".format").querySelectorAll("button")].filter((e) => e.offsetParent);
    return { ids: shown.map((e) => e.id.replace(/^te\d-/, "")), rows: new Set(shown.map((e) => Math.round(e.getBoundingClientRect().top))).size };
  });
  const wide = await bar("te1");
  check("a wide bar shows every control, and no More", wide.rows === 1 && wide.ids.includes("indent") && !wide.ids.includes("more"), JSON.stringify(wide));
  await page.setViewportSize({ width: 500, height: 900 });
  await page.waitForFunction(() => document.getElementById("te1-more")?.offsetParent);
  const narrow = await bar("te1");
  check("a narrow bar keeps to one row", narrow.rows === 1 && narrow.ids.includes("more") && !narrow.ids.includes("type-bullet"), JSON.stringify(narrow));
  await page.click("#te1-rich p");
  await page.click("#te1-more");
  await page.waitForSelector("#te1-more-menu");
  check("More holds what the bar folded, and shows whole", await shown("#te1-more-menu")
    && (await page.$eval("#te1-more-menu", (m) => ["undo", "outdent", "bullet"].every((k) => m.querySelector(`[id$="more-${k}"]`)?.offsetParent))));
  await page.click("#te1-more-bullet");
  await page.waitForFunction(() => !document.querySelector("#te1-more-menu"));
  check("its items format the field", (await page.$("#te1-rich .item")) !== null);
  await page.keyboard.press(`${mod}+z`);
  await page.waitForFunction(() => !document.querySelector("#te1-rich .item"));
  // Narrower still, in a panel that clips what overflows it: the bar keeps to one row, the
  // paragraph style showing short, and Insert, at its right, opens leftwards to show whole.
  await page.$eval("#te1-bold", (b) => Object.assign(b.closest("[data-editor]").parentElement.style, { width: "340px", overflow: "hidden", paddingBottom: "24rem" }));
  await page.waitForFunction(() => document.getElementById("te1-style").innerText.trim() === "Text");
  const narrower = await bar("te1");
  check("a bar of 340px keeps to one row", narrower.rows === 1, JSON.stringify(narrower));
  await page.click("#te1-rich p");
  await page.click("#te1-insert");
  await page.waitForSelector("#te1-insert-menu");
  check("and Insert shows whole in a panel that clips it", await shown("#te1-insert-menu"));
  await page.keyboard.press("Escape");
  // Link, wider than the panel, narrows to it, and its field takes the focus without scrolling
  // the panel's content sideways.
  await page.click("#te1-rich p");
  await page.click("#te1-link");
  await page.waitForFunction(() => document.activeElement?.id === "te1-link-url");
  await page.$eval("#te1-link-url", (i) => { i.closest(".link-menu").id = "te1-link-popover"; });
  check("Link fits a panel narrower than it", await shown("#te1-link-popover"));
  check("and leaves the panel where it was", await page.$eval("#te1-bold", (b) => {
    for (let a = b.parentElement; a; a = a.parentElement) if (a.scrollLeft) return false;
    return true;
  }));
  await page.keyboard.press("Escape");
  // A bar sharing its toolbar (the group narrower than the toolbar): still one row, Underline
  // and then Link folding into More, Link's popover opening under the bar from there.
  const group = (px) => page.$eval("#te1-bold", (b, px) => Object.assign(b.closest(".format").style, { flex: px ? "none" : "", width: px ? `${px}px` : "" }), px);
  const rows = {};
  for (const px of [300, 275, 240, 220]) {
    await group(px);
    await page.waitForTimeout(100);
    const b = await bar("te1");
    rows[px] = b.rows === 1 ? b.ids.filter((id) => ["underline", "link"].includes(id)).join("+") || "-" : `${b.rows} rows`;
  }
  check("a group of 300px down to 220px keeps to one row", rows[300] === "link" && Object.values(rows).every((r) => !r.includes("rows")), JSON.stringify(rows));
  await page.click("#te1-rich p");
  await page.click("#te1-more");
  await page.waitForSelector("#te1-more-menu");
  check("More holds Underline and Link then", await page.$eval("#te1-more-menu", (m) => ["underline", "link"].every((k) => m.querySelector(`[id$="more-${k}"]`)?.offsetParent)));
  await page.click("#te1-more-link");
  await page.waitForFunction(() => document.activeElement?.id === "te1-link-url");
  check("and Link opens its popover under the bar", await page.$eval("#te1-link-url", (i) => i.closest(".link-menu").getBoundingClientRect().top >= i.closest(".format").getBoundingClientRect().bottom));
  await page.keyboard.press("Escape");
  await group(0);
  await page.$eval("#te1-bold", (b) => Object.assign(b.closest("[data-editor]").parentElement.style, { width: "", overflow: "", paddingBottom: "" }));
  await page.setViewportSize({ width: 1400, height: 900 });

  // The preview's ruler sets the shown field's margins.
  await page.click("#te1-rich p");
  await page.waitForSelector("#te1-ruler-left");
  const h = await page.$eval("#te1-ruler-left", (e) => { const r = e.getBoundingClientRect(); return { x: r.x + r.width / 2, y: r.y + r.height / 2 }; });
  const g2 = await gen("te1");
  await page.mouse.move(h.x, h.y);
  await page.mouse.down();
  await page.mouse.move(h.x + 20, h.y, { steps: 4 });
  await page.mouse.move(h.x + 40, h.y, { steps: 4 });
  await page.mouse.up();
  await page.waitForFunction((g) => Number(document.querySelector("#te1-status")?.dataset.generation) > g, g2).catch(() => {});

  check("the editors' buttons do not submit the host's form", (await page.$("#submitted")) === null);
  // Submit reads both fields' Typst source.
  await page.click("#submit");
  const submitted = await text("#submitted");
  check("submit reads both fields' source",
    /^\/\/ Abstract\n[^]*Typst lays documents out \*as you type\*\.[^]*\/\/ Outline\n/.test(submitted)
      && submitted.includes("+ *Questions*"),
    JSON.stringify(submitted));
  check("dragging the ruler set the first field's left margin",
    /^#set page\(margin: \(left: [\d.]+cm/m.test(submitted.split("// Outline")[0]) && !/#set page/.test(submitted.split("// Outline")[1]));

  // The host keeps the submitted copy even when the editor owning both roots unmounts.
  await page.click("#review");
  const panel = page.locator("#review-panel");
  const area = panel.locator(".source-text");
  const requests = async () => Number(await panel.getAttribute("data-requests"));
  const generation = async () => Number(await panel.locator(".layout-status").getAttribute("data-generation"));
  await panel.locator(".page > img").first().waitFor();
  check("attachment neither publishes nor recompiles", await requests() === 0 && await generation() === 1);
  await page.click("#add-heading");
  await page.waitForFunction(() => document.querySelector("#review-panel .rich")?.textContent.includes("Review"));
  check("the host edit reaches the rich model once", await requests() === 1 && await generation() === 2);
  await panel.locator('[id$="-undo"]').click();
  await page.waitForFunction(() => !document.querySelector("#review-panel .rich").textContent.includes("Review"));
  await panel.locator('[id$="-mode-source"]').click();
  check("undo reverses the host edit in one step", await area.inputValue() === submitted);
  await page.waitForFunction(() => document.activeElement.matches("#review-panel .source-text"));
  const at = submitted.indexOf("talk shows") + 2;
  await area.evaluate((t, i) => t.setSelectionRange(i, i), at);
  await page.click("#add-heading");
  const heading = "= Review\n\n";
  await page.waitForFunction((i) => {
    const t = document.querySelector("#review-panel .source-text");
    return t === document.activeElement && t.selectionStart === i;
  }, at + heading.length);
  await page.keyboard.type("Fast");
  const edited = heading + submitted.slice(0, at) + "Fast" + submitted.slice(at);
  await page.waitForFunction(() => document.querySelector("#review-panel .marker"));
  check("a host edit preserves source focus and subsequent typing without echoes",
    await area.inputValue() === edited && await requests() === 7);
  const caret = at + heading.length + 4;
  check("the public caret tracks the active file and byte",
    await panel.getAttribute("data-caret") === `main.typ:${Buffer.byteLength(edited.slice(0, caret))}`);
  await panel.locator('[id$="-mode-rich"]').click();
  await page.waitForFunction(() => document.activeElement.matches("#review-panel .rich"));
  await panel.locator('[id$="-zoom-in"]').click();
  await panel.locator(".marker").evaluate(m => {
    m.getAnimations().forEach(a => a.finish());
    m.scrollIntoView({ block: "center" });
  });
  const mark = await panel.locator(".marker").boundingBox();
  await page.mouse.click(mark.x + 1, mark.y + mark.height / 2);
  await page.waitForFunction(() => document.activeElement.matches("#review-panel .rich"));
  check("a zoomed preview in a second root returns focus to the visual editor",
    Math.abs(Number((await panel.getAttribute("data-caret")).split(":")[1]) - caret) <= 1);
  const before = await generation();
  await page.click("#close-review");
  await page.waitForFunction(() => window.__typstEditorUi.size === 2 && Object.keys(window.__richEditors).length === 2);
  check("unmount releases panel listeners and leaves the fields alone",
    (await text("#submitted")) === submitted && !(await text("#te1-rich")).includes("Fast"));
  await page.click("#review");
  await panel.locator(".page > img").first().waitFor();
  await panel.locator('[id$="-mode-source"]').click();
  check("a new editor attaches to the same layout with the latest source",
    await generation() === before && await requests() === 7 && await area.inputValue() === edited);

  // Both edits enter the queue in one turn, before the host prefix reaches the textarea.
  await area.evaluate((t, i) => {
    t.focus();
    t.setSelectionRange(i, i);
    document.getElementById("add-heading").click();
    for (const data of ["é", "!"]) {
      t.setRangeText(data, t.selectionStart, t.selectionEnd, "end");
      t.dispatchEvent(new InputEvent("input", { bubbles: true, inputType: "insertText", data }));
    }
  }, caret);
  const merged = heading + edited.slice(0, caret) + "é!" + edited.slice(caret);
  await page.waitForFunction(s => document.querySelector("#review-panel .source-text").value === s, merged);
  check("typing queued alongside a host edit survives once, without blurring the textarea",
    await requests() === 10 && await area.evaluate((t, i) => t === document.activeElement && t.selectionStart === i,
      caret + heading.length + 2));
  await page.keyboard.press("ArrowRight");
  await panel.locator('[id$="-mode-rich"]').click();
  await page.waitForFunction(() => document.activeElement.matches("#review-panel .rich"));
  const byte = Number((await panel.getAttribute("data-caret")).split(":")[1]);
  await page.click("#add-heading");
  await page.waitForFunction(() => [...document.querySelectorAll("#review-panel .rich h1")]
    .filter(h => h.textContent === "Review").length === 3);
  check("the visual caret follows the same text across a host insertion",
    await requests() === 11 && await panel.getAttribute("data-caret") === `main.typ:${byte + heading.length}`
    && await panel.locator(".rich").evaluate(t => t === document.activeElement));
  await panel.getByRole("button", { name: "Insert", exact: true }).click();
  await panel.locator(".grid-picker").waitFor();
  check("an attachment without asset storage offers no temporary upload",
    await panel.locator('input[accept="image/*"]').count() === 0);
} catch (e) {
  check("no unexpected error", false, e.stack);
} finally {
  await browser.close();
  server.kill();
}
process.exit(failures ? 1 : 0);
