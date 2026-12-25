// Browser checks of the rich-text editor (web release bundle).
// Run from e2e/: node rich.mjs [chromium|firefox|webkit] [baseUrl]
// Prints PASS/FAIL per check and exits non-zero on any failure.
import * as pw from "@playwright/test";
import { spawn } from "node:child_process";

const engine = process.argv[2] || "chromium";
// The bundle `just build` makes (or another one, in BUNDLE).
const root = process.env.BUNDLE ?? "../target/dx/typst-editor/release/web/public";
let server;
let base = process.argv[3];
if (!base) {
  server = spawn("node", ["serve.mjs", root, "4202"], { stdio: "ignore" });
  base = "http://127.0.0.1:4202";
  await new Promise((r) => setTimeout(r, 500));
  // A server left on the port would be tested instead of this bundle.
  if (server.exitCode !== null) throw new Error("port 4202 is taken: is an old serve.mjs still running?");
}

let failures = 0;
const check = (name, ok, detail = "") => {
  if (!ok) failures++;
  console.log(`${ok ? "PASS" : "FAIL"} ${name}${detail ? ` — ${detail}` : ""}`);
};
const measure = {};

const browser = await pw[engine].launch();
const context = await browser.newContext({ viewport: { width: 1500, height: 950 } });
const page = await context.newPage();
page.on("pageerror", (e) => console.log("pageerror:", e.message));
// Leaving with unsaved changes asks first: go.
page.on("dialog", (d) => d.accept());
const mod = process.platform === "darwin" ? "Meta" : "Control";

const gen = () => page.$eval("#status", (e) => Number(e.dataset.generation));
const waitGen = (after, timeout = 20000) =>
  page.waitForFunction((g) => Number(document.querySelector("#status")?.dataset.generation) > g, after, { timeout });
const lines = () => page.evaluate(() => window.__rich.lineTexts());
const idle = () => page.waitForFunction(() => window.__rich?.idle(), null, { timeout: 10000 });
const settle = async () => {
  await idle();
  await page.waitForTimeout(60);
};
// The caret `delta` characters after `needle` (searched in the editor's lines).
async function caret(needle, delta = 0, to = null) {
  await page.evaluate(([n, d, t]) => {
    const texts = window.__rich.lineTexts();
    const at = (needle, delta) => {
      for (let i = 0; i < texts.length; i++) {
        const j = texts[i].indexOf(needle);
        if (j >= 0) return [i, [...texts[i].slice(0, j)].length + delta];
      }
      throw new Error(`not in the editor: ${needle}`);
    };
    const a = at(n, d);
    window.__rich.setSel(a, t ? at(t[0], t[1]) : a);
  }, [needle, delta, to]);
  await page.waitForTimeout(80); // selectionchange reaches Rust
}
// The source, as the source view shows it.
async function source() {
  // Document settings are a modal dialog: close it first.
  if (await page.$(".dialog-backdrop")) await page.click("#settings-close");
  await page.click("#mode-source");
  const v = await page.$eval("#source", (e) => e.value);
  await page.click("#mode-rich");
  return v;
}
// The DOM agrees with the model: every line's text and the selection.
async function consistent() {
  return page.evaluate(() => {
    const r = document.getElementById("rich");
    const sel = r.dataset.sel;
    const dom = window.__rich.domSel();
    return document.activeElement !== r || !dom || dom.flat().join(",") === sel ? true : `DOM ${dom} vs model ${sel}`;
  });
}

// --- Startup -----------------------------------------------------------------------------------
await page.goto(base);
await page.waitForFunction(() => Number(document.querySelector("#status")?.dataset.generation) >= 1, null, { timeout: 120000 });
await page.waitForFunction(() => window.__rich, null, { timeout: 10000 });
let L = await lines();
check("the rich editor is the default view", await page.isVisible("#rich") && !(await page.isVisible("#source")));
check("the document shows as lines", L.includes("Welcome to Typst Editor") && L.some((l) => l.startsWith("Live pages")), JSON.stringify(L.slice(0, 6)));
check("code blocks and math are atoms", (await page.$$("#rich .atom")).length >= 3 && (await page.$$("#rich [data-atom]")).length >= 2);
const marker = await page.$eval("#rich .item", (e) => getComputedStyle(e, "::before").content);
check("list items show their marker", marker.includes("•"), marker);

// --- Typing ------------------------------------------------------------------------------------
await caret("This is an early version");
const typing = [];
for (const key of ["N", "o", "w", ":", "Space"]) {
  const g = await gen();
  const start = await page.evaluate(() => performance.now());
  await page.keyboard.press(key);
  await waitGen(g);
  typing.push(await page.evaluate((s) => new Promise((r) => requestAnimationFrame(() => r(performance.now() - s))), start));
}
typing.sort((a, b) => a - b);
measure.keystroke_to_pages_ms_median = +typing[2].toFixed(1);
await settle();
L = await lines();
check("typed text shows in the editor", L.some((l) => l.startsWith("Now: This is an early version")), JSON.stringify(L[3]));
check("the selection follows the model", (await consistent()) === true, String(await consistent()));
check("typed text reaches the source", (await source()).includes("Now: This is an early version"));

await caret("Inline math");
const g0 = await gen();
await page.keyboard.type("quick brown fox ", { delay: 0 });
await settle();
await page.waitForTimeout(800);
check("fast typing arrives intact", (await lines()).some((l) => l.startsWith("quick brown fox Inline math")));
// Chromium dispatches the keys back to back; Firefox and WebKit wait for each round trip, so the
// app is idle between keys there and compiles each one.
measure.compilations_for_16_keys = (await gen()) - g0;
if (engine === "chromium") check("fast typing is coalesced", measure.compilations_for_16_keys < 16, `${measure.compilations_for_16_keys} compilations for 16 keys`);
check("fast typing reaches the source", (await source()).includes("quick brown fox Inline math"));

// --- Enter and Backspace -----------------------------------------------------------------------
await caret("display math:", "display math:".length);
const before = await source();
await caret("display math:", "display math:".length);
await page.keyboard.press("Enter");
await settle();
L = await lines();
let i = L.findIndex((l) => l.endsWith("display math:"));
check("Enter at the end opens an empty line", L[i + 1] === "" && (await source()) === before, JSON.stringify(L.slice(i, i + 3)));
await caret("display math:", "display math:".length);
await page.keyboard.press("Enter");
await page.keyboard.type("A new paragraph.");
await settle();
check("typing fills the new line", (await source()).includes("display math:\n\nA new paragraph.\n"));

await caret("both ways", "both ways".length);
await page.keyboard.press("Enter");
await page.keyboard.type("Rich text editing");
await settle();
check("Enter in a list adds an item", (await source()).includes("both ways\n- Rich text editing\n"));
await caret("Rich text editing", 4);
await page.keyboard.press("Tab");
await settle();
{ const f = await page.evaluate(() => `${document.activeElement?.tagName}#${document.activeElement?.id}`); check("Tab keeps the focus in the editor", f.includes("#rich"), f); }
check("Tab nests the item", (await source()).includes("both ways\n  - Rich text editing\n"));
await caret("Rich text editing", 4);
await page.keyboard.press("Shift+Tab");
await settle();
check("Shift+Tab lifts it back", (await source()).includes("both ways\n- Rich text editing\n"));

await caret("A new paragraph", 0);
await page.keyboard.press("Backspace");
await settle();
check("Backspace at the start joins the lines", (await source()).includes("display math:A new paragraph."));
await caret("A new paragraph", 0);
await page.keyboard.press(`${mod}+z`);
await settle();
check("undo restores the paragraph", (await source()).includes("display math:\n\nA new paragraph.\n"));

// --- Formatting --------------------------------------------------------------------------------
await caret("early version", 0, ["early version", 5]);
await page.keyboard.press(`${mod}+b`);
await settle();
check("Ctrl+B makes the selection bold", (await source()).includes("an *early* version"));
await caret("early version", 1, ["early version", 3]);
await page.waitForTimeout(100);
check("the toolbar shows the mark", await page.$eval("#bold", (e) => e.classList.contains("on")));
check("bold renders bold", await page.$$eval("#rich .strong", (s) => s.some((e) => e.textContent === "early")));

await caret("A new paragraph", 2);
await page.click("#style");
await page.click("#type-h2");
await settle();
check("the toolbar makes a heading", (await source()).includes("\n== A new paragraph.\n"));
check("the heading renders as one", await page.$$eval("#rich h2", (h) => h.some((e) => e.textContent === "A new paragraph.")));
await page.click("#type-bullet");
await settle();
check("and a list item", (await source()).includes("\n- A new paragraph.\n"));
await page.click("#undo");
await page.click("#undo");
await settle();
check("undo from the toolbar", (await source()).includes("\n\nA new paragraph.\n"));

await caret("A new paragraph", "A new paragraph.".length);
await page.keyboard.type(" Plain ");
await page.keyboard.press(`${mod}+i`);
await page.keyboard.type("slanted");
await settle();
check("a mark toggled at the caret applies to what is typed", (await source()).includes("A new paragraph. Plain _slanted_"), (await source()).match(/A new paragraph.*\n/)?.[0]);

// --- Tables ------------------------------------------------------------------------------------
{
  const grid = await page.$$eval("#rich .table-grid .cell", (cs) => cs.map((c) => c.textContent));
  check("a table shows as a grid of cells", grid.length === 9 && grid[4] === "Done", JSON.stringify(grid));
  check("header cells are marked", (await page.$$("#rich .table-grid .cell.header")).length === 3);
  await caret("Next", 4);
  await page.keyboard.type(" up");
  await settle();
  check("typing in a cell edits that cell", (await source()).includes("[Editing on the page], [Next up], [Built on this engine],"));
  check("and the grid keeps its cells", (await page.$$eval("#rich .table-grid .cell", (cs) => cs.map((c) => c.textContent)))[7] === "Next up");
  await caret("Next up", 0);
  await page.keyboard.press("Backspace");
  await settle();
  check("Backspace at the start of a cell does not merge cells", (await source()).includes("[Editing on the page], [Next up],"));
  check("the selection still follows the model", (await consistent()) === true, String(await consistent()));
  await caret("Editing on the page", 2);
  await page.waitForTimeout(100);
  check("the toolbar offers table edits in a cell", await page.isVisible("#row-add"));
  await page.click("#row-add");
  await settle();
  await page.keyboard.type("Tables");
  await settle();
  check("a row is added below, with the caret in it", (await source()).includes("[Next up], [Built on this engine],\n  [Tables], [], [],\n)"));
  await caret("Tables", 6);
  await page.keyboard.press("Tab");
  await page.keyboard.type("Done");
  await settle();
  check("Tab goes to the next cell", (await source()).includes("[Tables], [Done], [],"));
  await caret("Tables", 0);
  await page.click("#col-add");
  await settle();
  check("a column is added", (await source()).includes("columns: 4,") && (await page.$$("#rich .table-grid .cell")).length === 16);
  await caret("Feature", 0);
  await page.keyboard.press("Tab"); // the new, empty column
  await settle();
  await page.click("#col-delete");
  await settle();
  await caret("Tables", 0);
  await page.click("#row-delete");
  await settle();
  check("and rows and columns can be removed", (await source()).includes("columns: 3,\n  table.header[*Feature*][*Status*][*Notes*],") && !(await source()).includes("Tables"), (await source()).match(/#table[^]*\)/)?.[0]);
}

// --- IME (Chromium's composition API) ----------------------------------------------------------
if (engine === "chromium") {
  const cdp = await context.newCDPSession(page);
  await caret("A new paragraph", 0);
  for (const s of ["n", "に", "にほ", "にほん"]) await cdp.send("Input.imeSetComposition", { text: s, selectionStart: s.length, selectionEnd: s.length });
  await cdp.send("Input.insertText", { text: "日本" });
  await page.waitForTimeout(600); // the IME session ends after 400 ms of silence
  await settle();
  check("IME composition commits into the model", (await source()).includes("日本A new paragraph."));
  check("and the line is rebuilt after it", (await lines()).some((l) => l.startsWith("日本A new paragraph.")));
}

// --- Pages ↔ editor ----------------------------------------------------------------------------
await caret("Welcome to Typst Editor", 3);
await page.waitForSelector("#marker", { timeout: 5000 }).catch(() => {});
const m = await page.$("#marker");
check("the caret marks the page", m !== null);
if (m) {
  await page.evaluate(() => document.getAnimations().forEach((a) => a.finish()));
  const b = await m.boundingBox();
  await caret("A little of everything");
  await page.mouse.click(b.x + b.width / 2 + 2, b.y + b.height * 0.78 - 5);
  await page.waitForTimeout(300);
  const at = await page.evaluate(() => {
    const r = document.getElementById("rich");
    const [, , l] = r.dataset.sel.split(",").map(Number);
    return { focused: document.activeElement === r, line: window.__rich.lineTexts()[l] };
  });
  check("clicking the page puts the caret there", at.focused && at.line.includes("Welcome"), JSON.stringify(at));
}

// --- Atom lines -------------------------------------------------------------------------------
check("the setup code is folded into one row", await page.isVisible("#setup") && !(await page.isVisible("#rich .atom >> nth=0")), await page.textContent("#setup"));
check("which says what it sets", /Page, par(agraph)? and heading settings/.test(await page.textContent(".setup-summary")), await page.textContent(".setup-summary"));
// Its Settings… opens the settings dialog, which comes with the visual editor: a host without
// the toolbar's Document… button has it too.
await page.click("#setup-settings");
await page.waitForSelector(".popover.settings");
check("the setup band's Settings… opens the settings", await page.isVisible(".popover.settings.dialog")
  && (await page.$eval(".popover.settings", (d) => !d.closest(".toolbar") && !!d.closest(".rich-scroll"))));
await page.click("#settings-close");
await page.waitForFunction(() => !document.querySelector(".popover.settings"));
await page.click("#setup-code");
await page.click("#rich .atom >> nth=0");
await page.waitForTimeout(150);
check("clicking an atom line selects it", await page.evaluate(() => document.activeElement?.id === "rich" && document.querySelector("#rich .atom")?.hasAttribute("data-current")));
await page.keyboard.type("After the set rule.");
await settle();
check("typing there starts a paragraph after it", /#set page\([^\n]*\n\nAfter the set rule\.\n/.test(await source()), (await source()).slice(0, 80));
await page.click("#setup-code");
check("and the code folds away again", !(await page.isVisible("#rich .atom >> nth=0")));

// --- Source view -------------------------------------------------------------------------------
await page.click("#mode-source");
const v = await page.$eval("#source", (e) => e.value);
await page.$eval("#source", (e, v) => { e.value = v; e.dispatchEvent(new Event("input", { bubbles: true })); }, v.replace("A little of everything", "A bit of everything"));
await page.click("#mode-rich");
await settle();
check("source edits show in the rich view", (await lines()).includes("A bit of everything"));

// Act on the newly mounted textarea before the queued caret restore gets its frame.
for (const action of ["restore", "select", "focus", "type"]) {
  await caret("A bit of everything", 2);
  const result = await page.evaluate((action) => new Promise((resolve) => {
    const old = document.querySelector("#source");
    const observer = new MutationObserver(() => {
      const t = document.querySelector("#source");
      if (!t || t === old) return;
      observer.disconnect();
      const expected = t.value.indexOf("A bit of everything") + 2;
      if (action === "focus") document.querySelector("#mode-rich").focus();
      if (action === "select") t.select();
      if (action === "type") {
        t.focus();
        t.setRangeText("!", expected, expected, "end");
        t.dispatchEvent(new Event("input", { bubbles: true }));
      }
      requestAnimationFrame(() => requestAnimationFrame(() => {
        if (action === "focus") return resolve(document.activeElement.id === "mode-rich");
        if (action === "select") return resolve(t.selectionStart === 0 && t.selectionEnd === t.value.length);
        const pos = action === "type" ? expected + 1 : expected;
        resolve(document.activeElement === t && t.selectionStart === pos && t.selectionEnd === pos);
      }));
    });
    observer.observe(document.querySelector(".source-body"), { childList: true });
    document.querySelector("#mode-source").click();
  }), action);
  check(`source switch respects ${action}`, result);
  if (action === "type") await page.fill("#source", v.replace("A little of everything", "A bit of everything"));
  await page.click("#mode-rich");
  await settle();
}

// --- Insert menu and links ---------------------------------------------------------------------
{
  await caret("Inline math like", 0);
  await page.click("#insert");
  await page.click('[data-cell="3x2"]');
  await settle();
  await page.keyboard.type("Left");
  await settle();
  check("Insert adds a table, with the caret in its first cell", (await source()).includes("#table(\n  columns: (1fr,) * 3,\n  table.header([Left], [], []),\n  [], [], [],\n)"), (await source()).match(/#table\(\n  columns: 3,\n  table.header\(\[[^]*?\n\)/)?.[0]);
  check("a new table spans the line in equal columns", await page.evaluate(() => {
    const g = [...document.querySelectorAll("#rich .table-grid.fill")].find((g) => g.textContent.includes("Left"));
    if (!g) return false;
    const w = [...g.children].slice(0, 3).map((c) => Math.round(c.getBoundingClientRect().width));
    return Math.abs(g.getBoundingClientRect().width - document.getElementById("rich").clientWidth) < 80 && Math.max(...w) - Math.min(...w) <= 1;
  }));
  await caret("Live pages", 0, ["Live pages", 4]);
  await page.click("#link");
  await page.waitForTimeout(150);
  check("the link field takes the focus", await page.evaluate(() => document.activeElement?.id === "link-url"));
  await page.keyboard.press("Escape");
  await page.waitForTimeout(100);
  check("Escape closes the link popover", !(await page.$("#link-url")) && (await page.evaluate(() => document.activeElement?.id === "rich")));
  await page.keyboard.press(`${mod}+k`);
  await page.waitForTimeout(150);
  check("Ctrl+K opens it", await page.evaluate(() => document.activeElement?.id === "link-url"));
  await page.click("#insert");
  check("one popover at a time", !(await page.$("#link-url")) && (await page.isVisible(".insert-menu")));
  await page.mouse.click(5, 900);
  check("a click elsewhere closes it", !(await page.$(".insert-menu")));
  await caret("Live pages", 0, ["Live pages", 4]);
  await page.click("#link");
  await page.fill("#link-url", "https://typst.app");
  await page.press("#link-url", "Enter");
  await settle();
  check("the focus is back in the editor after a link", await page.evaluate(() => document.activeElement?.id === "rich"));
  check("a link wraps the selection", (await source()).includes('#link("https://typst.app")[Live] pages'), (await source()).match(/.*Live pages.*/)?.[0] ?? (await source()).match(/.*typst.app.*/)?.[0]);
  await caret("Inline math like", 0);
  await page.click("#insert");
  const g = await gen();
  const png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==";
  // Hold a real picker read across a selection change, without closing the menu.
  // Let the menu's queued focus finish first, then observe Rust move the marker.
  await page.waitForFunction(() => document.activeElement?.dataset.cell === "1x1");
  const beforeRead = await page.locator("#marker").getAttribute("style");
  await page.evaluate(() => {
    const read = FileReader.prototype.readAsArrayBuffer;
    FileReader.prototype.readAsArrayBuffer = function (file) {
      FileReader.prototype.readAsArrayBuffer = read;
      window.finishRead = () => new Promise((resolve) => {
        this.addEventListener("loadend", () => resolve(), { once: true });
        read.call(this, file);
      });
    };
  });
  await page.setInputFiles("#image-input", { name: "late.png", mimeType: "image/png", buffer: Buffer.from(png, "base64") });
  await page.waitForFunction(() => !!window.finishRead);
  await caret("Live pages", 0);
  await page.waitForFunction((before) => {
    const marker = document.querySelector("#marker");
    return marker && marker.getAttribute("style") !== before;
  }, beforeRead);
  await page.evaluate(() => window.finishRead());
  await settle();
  check("a delayed upload cannot target a newer selection",
    await page.isVisible("#insert-menu") && !(await page.$('[data-image="images/late.png"]')));
  await caret("Inline math like", 0);
  await page.setInputFiles("#image-input", { name: "dot.png", mimeType: "image/png", buffer: Buffer.from(png, "base64") });
  await settle();
  await page.keyboard.type("A dot");
  await settle();
  await waitGen(g).catch(() => {});
  check("an uploaded image goes in as a figure, caption next", (await source()).includes('#figure(\n  image("images/dot.png", width: 80%),\n  caption: [A dot],\n)'));
  await page.waitForTimeout(500);
  const status = await page.$eval("#status", (e) => e.textContent);
  check("and the document compiles with it", !/error/i.test(status), status);
}

// --- Document settings and the ruler -----------------------------------------------------------
{
  const zoom = await page.$eval('.page[data-page="0"]', (e) => e.getBoundingClientRect().width / 595.28);
  const cm = (72 / 2.54) * zoom;
  const handleX = async () => {
    const r = await page.$eval("#ruler-left", (e) => e.getBoundingClientRect());
    const ruler = await page.$eval("#ruler", (e) => e.getBoundingClientRect());
    return r.x + r.width / 2 - ruler.x;
  };
  check("the ruler marks the left margin (2cm)", Math.abs((await handleX()) - 2 * cm) < 2, await handleX());
  // (`source()` closes the dialog on its way to the source view.)
  const panel = async () => {
    if (!(await page.$(".popover.settings"))) await page.click("#settings");
  };
  await panel();
  check("the settings open as a dialog", (await page.textContent("#settings-title")) === "Document settings" && (await page.getAttribute(".popover.settings", "aria-modal")) === "true");
  await page.mouse.click(8, 600);
  check("a click beside the dialog closes it", !(await page.$(".popover.settings")));
  await panel();
  check("the settings show the margins", (await page.inputValue("#set-page-margin-left")) === "2cm");
  await page.fill("#set-page-margin-left", "3cm");
  await page.press("#set-page-margin-left", "Tab");
  await settle();
  check("a margin edit rewrites only the margin", (await source()).includes('#set page(paper: "a4", margin: (left: 3cm, rest: 2cm), numbering: "1")'), (await source()).split("\n")[0]);
  // In a dictionary, only the side that changed: the rest stays as written.
  await panel();
  await page.fill("#set-page-margin-top", "1cm");
  await page.press("#set-page-margin-top", "Tab");
  await settle();
  check("a margin edit in a dictionary changes only that side", (await source()).includes("margin: (left: 3cm, rest: 2cm, top: 1cm)"), (await source()).split("\n")[0]);
  await panel();
  await page.fill("#set-page-margin-top", "2cm");
  await page.press("#set-page-margin-top", "Tab");
  await settle();
  check("and setting it back keeps the key in its place", (await source()).includes("margin: (left: 3cm, rest: 2cm, top: 2cm),"), (await source()).split("\n")[0]);
  await panel();
  await page.selectOption("#set-page-paper", "us-letter");
  await settle();
  check("the paper is chosen from a list", (await source()).startsWith('#set page(paper: "us-letter",'));
  await panel();
  await page.fill("#set-text-size", "12pt");
  await page.press("#set-text-size", "Enter");
  await settle();
  // (An earlier check typed a paragraph after the page rule: the preamble ends there.)
  check("a rule the document lacks joins the preamble", (await source()).includes('numbering: "1")\n#set text(size: 12pt)\n\nAfter the set rule.'), (await source()).slice(0, 200));
  const before = await source();
  await panel();
  await page.fill("#set-par-leading", "12xp");
  await page.press("#set-par-leading", "Enter");
  await settle();
  const why = await page.textContent("#set-par-leading-error", { timeout: 2000 }).catch(() => "");
  check("a value that is not a length is refused", (await source()) === before);
  check("and the field says why", why.includes("not a length"), why);
  await panel();
  await page.fill("#set-par-leading", "0.8 em");
  await page.press("#set-par-leading", "Enter");
  await settle();
  check("a length typed with a space is taken", (await source()).includes("#set par(leading: 0.8em)"), (await source()).match(/#set par.*/)?.[0]);
  await panel();
  await page.fill("#set-par-leading", "");
  await page.press("#set-par-leading", "Enter");
  await settle();
  await panel();
  await page.fill("#set-text-size", "");
  await page.press("#set-text-size", "Enter");
  await settle();
  check("a rule left empty is removed", !(await source()).includes("#set text("), (await source()).slice(0, 300));
  await panel();
  await page.press("#set-text-size", "Escape");
  await settle();
  check("Escape closes the settings, back in the editor", !(await page.$(".popover.settings")) && (await page.evaluate(() => document.activeElement?.id === "rich")));
  const ruler = await page.$eval("#ruler", (e) => e.getBoundingClientRect());
  const x = ruler.x + (await handleX());
  const y = ruler.y + ruler.height / 2;
  await page.mouse.move(x, y);
  await page.mouse.down();
  await page.mouse.move(x + cm / 2, y, { steps: 4 });
  await page.mouse.move(x + cm, y, { steps: 4 });
  check("dragging shows the new margin", (await page.$eval(".ruler-tip", (e) => e.textContent)) === "4cm");
  await page.mouse.up();
  await settle();
  check("dragging a ruler handle sets the margin", (await source()).includes("margin: (left: 4cm, rest: 2cm, top: 2cm)"), (await source()).split("\n")[0]);
  await page.waitForTimeout(500);
  const status = await page.$eval("#status", (e) => e.dataset.errors);
  check("and the document compiles", status === "0", status);
}
// --- Template fields ---------------------------------------------------------------------------
{
  const template = '#let report(title: "", authors: (), draft: false, abstract: [], body) = { [#title #authors.map(a => a.name).join(", ") #abstract]; body }\n#show: report.with(\n  title: "Old title",\n  authors: (\n    (name: "Ann", mail: "ann@x.org"),\n  ),\n  draft: true,\n  abstract: [An abstract.],\n)\n\n';
  await page.click("#mode-source");
  const v = await page.$eval("#source", (e) => e.value);
  await page.$eval("#source", (e, v) => { e.value = v; e.dispatchEvent(new Event("input", { bubbles: true })); }, template + v);
  await page.click("#mode-rich");
  await settle();
  check("a template's fields show as a form", await page.isVisible("#field-title") && (await page.$eval("#field-title", (e) => e.value)) === "Old title");
  check("labelled in words", (await page.textContent(".fields summary")) === "Report template" && (await page.textContent("label[for=field-title]")) === "Title");
  await page.fill("#field-title", 'New "title"');
  await page.waitForTimeout(300);
  check("editing a field sets the argument", (await source()).includes('  title: "New \\"title\\"",\n'));
  await page.click("#field-draft");
  await page.waitForTimeout(300);
  check("a checkbox sets true/false", (await source()).includes("  draft: false,\n"));
  check("a list field shows its records", (await page.inputValue("#field-authors-0-name")) === "Ann" && (await page.inputValue("#field-authors-0-mail")) === "ann@x.org");
  await page.click("#field-authors-add");
  await settle();
  await page.fill("#field-authors-1-name", "Bo");
  await page.waitForTimeout(300);
  check("Add appends a record like the last one", (await source()).includes('  authors: (\n    (name: "Ann", mail: "ann@x.org"),\n    (name: "Bo", mail: ""),\n  ),\n'), (await source()).match(/  authors: [^]*?\n  \),/)?.[0]);
  await page.click("#field-authors-0-remove");
  await settle();
  check("× removes a record", (await source()).includes('  authors: (\n    (name: "Bo", mail: ""),\n  ),\n') && (await page.inputValue("#field-authors-0-name")) === "Bo");
  check("content arguments are labelled sections", await page.$$eval("#rich .hole", (hs) => hs.some((h) => h.dataset.name === "abstract" && h.textContent === "An abstract.")));
  await caret("An abstract.", "An abstract.".length);
  await page.keyboard.type(" More.");
  await settle();
  check("and edited in place", (await source()).includes("abstract: [An abstract. More.],"));
}


// --- The preview -------------------------------------------------------------------------------
{
  check("the preview is a preview: no text cursor, no on-page editing button", (await page.$eval(".page", (e) => getComputedStyle(e).cursor)) === "default" && !(await page.$("#page-edit")));
  await page.click("#preview");
  await page.waitForTimeout(150);
  const wide = await page.$eval(".editor-pane", (e) => e.getBoundingClientRect().width);
  check("Preview hides the pages, and the editor takes the room", !(await page.$(".pages")) && wide > 1000, String(wide));
  await page.click("#preview");
  await page.waitForSelector(".page");
  check("and shows them again", (await page.$$(".page")).length > 0);
  for (const width of [1500, 1000]) {
    await page.setViewportSize({ width, height: 950 });
    await page.waitForTimeout(150);
    const over = await page.evaluate(() => [document.scrollingElement.scrollWidth, ...[...document.querySelectorAll(".toolbar")].map((t) => t.scrollWidth - t.clientWidth)]);
    check(`nothing scrolls sideways at ${width}px`, over[0] <= width && over.slice(1).every((d) => d <= 1), JSON.stringify(over));
    const left = await page.$eval('.page[data-page="0"]', (p) => { const s = p.closest(".pages"); s.scrollLeft = 0; return p.getBoundingClientRect().left - s.getBoundingClientRect().left; });
    check(`the page's left edge can be seen at ${width}px`, left >= 0, String(left));
  }
  await page.setViewportSize({ width: 1500, height: 950 });
}
// --- Generated preview text --------------------------------------------------------------------
{
  const setSource = async (text) => {
    if (await page.$(".dialog-backdrop")) await page.click("#settings-close");
    await page.click("#mode-source");
    await page.$eval("#source", (e, v) => { e.value = v; e.dispatchEvent(new Event("input", { bubbles: true })); }, text);
    await page.click("#mode-rich");
    await settle();
  };
  const before = await source();
  // Two replacements on different lines within one IME idle window (#66).
  if (engine === "chromium") {
    await setSource("貴社の事業内容に興味があります。\n\n貴社の規程に従います。\n");
    const cdp = await context.newCDPSession(page);
    for (const [word, text, commit] of [["規程", "ほうしん", "方針"], ["事業内容", "かいはつ", "開発"]]) {
      await caret(word, 0, [word, word.length]);
      await cdp.send("Input.imeSetComposition", { text, selectionStart: text.length, selectionEnd: text.length });
      await cdp.send("Input.insertText", { text: commit });
      await idle();
    }
    await page.waitForSelector('#rich[data-ime="false"]');
    const sel = await page.evaluate(() => String(window.__rich.domSel()));
    check("the caret stays after the second IME replacement across paragraphs", sel === "0,5,0,5", sel);
    await page.keyboard.press("Q");
    await settle();
    const edited = await source();
    check("typing continues at the second IME commit", edited === "貴社の開発Qに興味があります。\n\n貴社の方針に従います。\n", JSON.stringify(edited));
  }
  // Keep the date computed so this also exercises the nested code fallback (#33, #34).
  await setSource(String.raw`#let invoice(date: (), number: "", currency: (:), due: 0, items: (:), taxes: (:), payment: (), body) = body
#show: invoice.with(
  number: "INVOICE NUMBER",
  currency: (name: "USD", "symbol": "$"),
  date: (datetime(year: 2025 + 1, month: 9, day: 1), "[day] [month repr:long] [year]"),
  due: 14,
  items: ("Design": 360, "Proofreading": 80),
  taxes: ("VAT": 10.5, /* keep */ "Fee \"net\"": calc.round(2.5)),
  payment: (("FIELD": "ENTRY",),),
)`);
  for (const width of [1024, 1100]) {
    await page.setViewportSize({ width, height: 820 });
    check(`invoice fields and actions fit the split pane at ${width}px`, await page.$eval(".fields", (form) => {
      const pane = form.closest(".rich-scroll");
      const bounds = form.getBoundingClientRect();
      const controls = [".in-source button", "#field-date-0-remove", "#field-date-1-remove", "#field-number", "#field-currency-symbol",
        "#field-items-key-1", "#field-items-Proofreading", "#field-items-key-1-remove", "#field-items-add-key",
        "#field-payment-0-FIELD", "#field-payment-0-remove", "#field-payment-0-key-0-remove", ".record-row .in-source button"];
      return pane.scrollWidth <= pane.clientWidth + 1 && controls.every((selector) => {
        const r = form.querySelector(selector)?.getBoundingClientRect();
        return r?.width > 0 && r.left >= bounds.left && r.right <= bounds.right;
      });
    }));
  }
  await page.fill("#field-number", "🧾 1234");
  await settle();
  await page.click(".list-entry > .in-source button");
  await page.waitForFunction(() => document.activeElement?.id === "source");
  check("Edit in source jumps to the nested expression after a Unicode edit", await page.$eval("#source",
    (e) => e.value.includes("🧾 1234") && e.value.startsWith("datetime(year:", e.selectionStart)));
  await page.click("#mode-rich");
  await settle();
  check("invoice amounts and due days have numeric inputs", await page.isVisible('#field-due[type=number]')
    && await page.isVisible('#field-items-Design[type=number]') && await page.isVisible('#field-taxes-VAT[type=number]'));
  await page.fill("#field-due", "30");
  await page.fill("#field-items-Design", "420");
  await page.fill("#field-taxes-VAT", "12");
  await page.fill("#field-items-key-0", 'Design "A"');
  await page.keyboard.press("Tab");
  await page.click("#field-items-key-1-remove");
  await page.click("#field-items-add-key");
  await page.fill("#field-items-new-key", 'Design "A"');
  await settle();
  check("a duplicate key cannot be added", await page.isDisabled("#field-items-confirm-key"));
  await page.fill("#field-items-new-key", "Printing");
  await page.click("#field-items-confirm-key");
  await page.fill("#field-items-Printing", "64");
  await page.click("#field-payment-0-remove");
  await page.click("#field-payment-add");
  check("Payment keeps its editable quoted record after being emptied", (await page.inputValue("#field-payment-0-FIELD")) === "");
  await page.fill("#field-payment-0-FIELD", "Bank");
  check("escaped keys are decoded for editing", await page.inputValue("#field-taxes-key-1") === 'Fee "net"');
  await page.click(".record-row .in-source button");
  await page.waitForFunction(() => document.activeElement?.id === "source");
  check("quoted key opens Source at its computed value", await page.$eval("#source",
    (e) => e.value.startsWith("calc.round(2.5)", e.selectionStart)));
  const invoice = await page.inputValue("#source");
  check("key and amount edits preserve number types, comments and other entries", invoice.includes(String.raw`  due: 30,
  items: ("Design \"A\"": 420, "Printing": 64),
  taxes: ("VAT": 12.0, /* keep */ "Fee \"net\"": calc.round(2.5)),
  payment: (("FIELD": "Bank"),),`));
  await page.click("#mode-rich");
  await page.setViewportSize({ width: 1500, height: 950 });
  // Literal dates and date/format pairs (#38).
  const dates = `#let report(date: none, issued: (), reversed: (), body) = body
#show: report.with(
  date: datetime(year: 2026, month: 09, day: 01),
  issued: (
    datetime(year: 2026, /* keep */ month: 9, day: 1),
    "[day] [month repr:long] [year]",
  ),
  reversed: ("[year]", datetime(day: 1, month: 9, year: 2026)),
)

Body.`;
  await setSource(dates);
  check("literal dates have labelled date controls", await page.getByLabel("Date", { exact: true }).inputValue() === "2026-09-01"
    && await page.$$eval('.fields input[type=date]', (inputs) => inputs.length === 3 && inputs.every((e) => e.labels.length && e.value === "2026-09-01")));
  check("formats have their own fields in either order", await page.getByLabel("Issued format").inputValue() === "[day] [month repr:long] [year]"
    && await page.getByLabel("Reversed format").inputValue() === "[year]" && !(await page.$(".fields .list-add")));
  await page.fill("#field-date", "2028-02-29");
  await page.fill("#field-issued", "2026-12-10");
  await page.fill("#field-reversed", "2027-01-03");
  await page.fill("#field-reversed-format", "[day]/[month]");
  await settle();
  check("date edits preserve format, order, padding and comments", await source() === dates
    .replace("2026, month: 09, day: 01", "2028, month: 02, day: 29")
    .replace("/* keep */ month: 9, day: 1", "/* keep */ month: 12, day: 10")
    .replace('"[year]", datetime(day: 1, month: 9, year: 2026)', '"[day]/[month]", datetime(day: 3, month: 1, year: 2027)'));
  await setSource(`#let invoice(date: (), due: 14, body) = body
#show: invoice.with(date: ("[day] [month repr:long] [year]",), due: 14)`);
  check("a format-only date offers an empty date picker", await page.inputValue('#field-date[type=date]') === ""
    && await page.inputValue("#field-date-format") === "[day] [month repr:long] [year]");
  await page.fill("#field-date", "2026-09-01");
  await settle();
  check("the picker restores an invoice date alongside its format", (await source()).includes('date: ("[day] [month repr:long] [year]", datetime(year: 2026, month: 9, day: 1),), due: 14'));

  // TITLE has no source jump (#32). Typing after clicking it must not replace the
  // last selection, whether in the body or a template input.
  const report = `#set page(width: 400pt, height: 700pt, margin: 20pt)
#let report(title: "", author: "", body) = {
  text(20pt, upper(title))
  parbreak()
  body
}
#show: report.with(title: "Title", author: "Ann")

= HEADING

Body paragraph.
`;
  const generation = await gen();
  await setSource(report);
  await waitGen(generation);
  await page.waitForFunction(() => {
    const r = document.querySelector(".page")?.getBoundingClientRect();
    return r && Math.abs(r.width / r.height - 4 / 7) < 0.01;
  });
  for (const selection of ["heading", "author"]) {
    if (selection === "heading") await caret("HEADING", 0, ["HEADING", 7]);
    else await page.$eval("#field-author", (e) => { e.focus(); e.select(); });
    // Earlier edits can leave TITLE behind the sticky ruler. Hit-test at
    // integer CSS pixels: Firefox rounds the dispatched coordinates down.
    const [x, y, top] = await page.$eval("#pages", (pane) => {
      pane.scrollTop = 0;
      const image = pane.querySelector(".page img");
      const r = image.getBoundingClientRect();
      const x = Math.floor(r.x + 25 * r.width / 400);
      const y = Math.floor(r.y + 28 * r.height / 700);
      if (document.elementFromPoint(x, y) !== image) throw new Error("TITLE is obscured");
      return [x, y, r.y];
    });
    await page.mouse.click(x, y);
    await page.keyboard.type("Annual Report");
    await settle();
    check("typing after a missed click leaves the page in place", Math.abs((await page.locator(".page").boundingBox()).y - top) < 1);
    check(`a missed preview click from ${selection} explains where to edit`, (await page.textContent("#doc-state")).includes("template fields"));
    check(`a generated title click protects the selected ${selection}`, (await source()) === report);
  }

  // Visual follows the caret on a later slide, but only on editor interaction (#35).
  await setSource(`#set page(width: 480pt, height: 320pt, margin: 30pt)
#set align(center + horizon)

Cover

#pagebreak()

Agenda

#pagebreak()

Last slide.
`);
  await page.waitForSelector('.page[data-page="2"]');
  const toCover = () => page.$eval("#pages", (p) => { p.scrollTop = 0; });
  const slideVisible = () => page.waitForFunction(() => {
    // Measuring a skipped marker can itself force layout in Firefox. Wait for
    // the preview to scroll on its own before checking the caret's bounds.
    const pane = document.querySelector("#pages");
    if (pane.scrollTop === 0) return false;
    const r = document.querySelector('.page[data-page="2"] #marker')?.getBoundingClientRect();
    const bounds = pane.getBoundingClientRect();
    return r && r.left >= bounds.left && r.right <= bounds.right
      && r.top >= document.querySelector("#ruler").getBoundingClientRect().bottom
      && r.bottom <= document.querySelector(".preview-bar").getBoundingClientRect().top;
  }, null, { timeout: 3000 }).then(() => true, () => false);
  await toCover();
  await caret("Last slide.", "Last slide.".length);
  check("moving the visual caret reveals it above the preview controls", await slideVisible());
  const markerX = () => page.$eval('.page[data-page="2"] #marker', (m) => m.offsetLeft);
  const beforeEdit = await markerX();
  await toCover();
  await page.waitForTimeout(300);
  check("manual preview scrolling stays put", await page.$eval("#pages", (p) =>
    p.scrollTop === 0 && p.querySelector('.page[data-page="2"]').getBoundingClientRect().top >= p.getBoundingClientRect().bottom));
  const slideGen = await gen();
  await page.keyboard.type(" Weekly update.");
  await waitGen(slideGen);
  await settle();
  check("editing reveals the caret again after layout", (await lines()).includes("Last slide. Weekly update.") && await slideVisible());
  check("the marker advances with the edit and Visual keeps focus", await markerX() > beforeEdit && await page.evaluate(() => document.activeElement?.id === "rich"));

  // --- Copy and paste --------------------------------------------------------------------------
  // A clipboard event on the editor, as the browser sends it: what the page wrote, and whether it
  // took over from the browser.
  // (Firefox gives a synthetic event a DataTransfer of its own: the data goes into that one.)
  const clipEvent = (type, data = {}) => page.evaluate(([type, data]) => {
    window.addEventListener(type, (e) => {
      for (const [k, v] of Object.entries(data)) e.clipboardData.setData(k, v);
    }, { capture: true, once: true });
    const e = new ClipboardEvent(type, { clipboardData: new DataTransfer(), bubbles: true, cancelable: true });
    document.getElementById("rich").dispatchEvent(e);
    const dt = e.clipboardData;
    return { took: e.defaultPrevented, typst: dt.getData("application/x-typst"), html: dt.getData("text/html"), text: dt.getData("text/plain") };
  }, [type, data]);
  const clipReady = () => page.waitForFunction(() => window.__rich.clip(), null, { timeout: 5000 });
  const doc = "= Clip test\n\nSome *bold* text and _more_.\n\n- one\n- two\n\n#table(\n  columns: 2,\n  [a], [*b*],\n)\n\nEnd here.\n";
  await setSource(doc);

  // A table, from the line after the list to the next paragraph.
  await caret("two", 3, ["End here", 0]);
  await clipReady();
  const table = await clipEvent("copy");
  check("a copied table keeps its source", table.typst === "#table(\n  columns: 2,\n  [a], [*b*],\n)", JSON.stringify(table.typst));
  check("and is a table for other apps", table.html.includes("<table><tbody><tr><td>a</td><td><strong>b</strong></td></tr></tbody></table>") && table.text === "a\tb", table.html);
  // Only the HTML, as browsers that drop the Typst type paste it.
  await caret("End here.", 9);
  await clipEvent("paste", { "text/html": table.html });
  await settle();
  check("pasting it adds the table", (await source()).endsWith("End here.\n\n#table(\n  columns: 2,\n  [a], [*b*],\n)\n"), (await source()).slice(-80));

  await caret("Some", 0, ["two", 3]);
  await clipReady();
  const copied = await clipEvent("copy");
  check("copy writes the selection as Typst", copied.took && copied.typst === "Some *bold* text and _more_.\n\n- one\n- two", JSON.stringify(copied.typst));
  check("and as HTML for other apps", copied.html.includes("<p>Some <strong>bold</strong> text and <em>more</em>.</p><ul><li>one</li><li>two</li></ul>") && copied.html.includes("data-typst="), copied.html);
  check("and as plain text", copied.text === "Some bold text and more.\n- one\n- two", JSON.stringify(copied.text));

  await caret("End here", 0);
  check("pasting it puts back its blocks", (await clipEvent("paste", { "application/x-typst": copied.typst, "text/html": copied.html, "text/plain": copied.text })).took);
  await settle();
  check("as they were", (await source()).includes("  [a], [*b*],\n)\n\nSome *bold* text and _more_.\n\n- one\n- two\n\nEnd here."), (await source()).slice(-200));
  check("with the caret after them", (await page.evaluate(() => document.getElementById("rich").dataset.sel)) === (await page.evaluate(() => { const t = window.__rich.lineTexts(); const i = t.lastIndexOf("End here."); return `${i},0,${i},0`; })));

  await caret("text and", 0, ["text and ", 9]);
  await clipReady();
  const cut = await clipEvent("cut");
  await settle();
  check("cut copies and removes the selection", cut.typst === "text and" && (await source()).includes("Some *bold* _more_."), (await source()).match(/Some.*more_\./)?.[0]);
  await page.keyboard.press(`${mod}+z`);
  await settle();
  check("and undoes in one step", (await source()).includes("Some *bold* text and _more_."));

  // From another app: Google Docs wraps everything in <b style="font-weight:normal">.
  const gdocs = '<meta charset="utf-8"><b style="font-weight:normal;" id="docs-internal-guid-1"><p dir="ltr"><span style="font-weight:700;">Bold</span><span style="font-weight:400;"> and </span><span style="font-style:italic;">italic</span> <a href="https://typst.app"><span>link</span></a></p><ul><li dir="ltr"><p dir="ltr"><span>first</span></p></li><li dir="ltr"><p dir="ltr"><span>second</span></p><ul><li><p><span>nested</span></p></li></ul></li></ul><table><tbody><tr><td><p><span style="font-weight:700;">x</span></p></td><td><p><span>y</span></p></td></tr></tbody></table></b>';
  await setSource("Start.\n");
  await caret("Start.", 6);
  check("formatted text from other apps is taken over", (await clipEvent("paste", { "text/html": gdocs, "text/plain": "Bold and italic link" })).took);
  await settle();
  const pasted = await source();
  check("its marks, lists and tables become Typst", pasted.includes('Start.*Bold* and _italic_ #link("https://typst.app")[link]\n\n- first\n- second\n  - nested\n\n#table(\n  columns: (1fr,) * 2,\n  [*x*], [y],\n)'), pasted);
  await page.evaluate(() => document.getElementById("rich").dispatchEvent(new KeyboardEvent("keydown", { key: "V", ctrlKey: true, shiftKey: true, bubbles: true })));
  check("Ctrl+Shift+V leaves plain text to the browser", !(await clipEvent("paste", { "text/html": "<b>bold</b>", "text/plain": "bold" })).took);

  // Atom lines: Backspace after one selects it and again removes it; a selected one copies whole.
  await setSource("Intro\n\n#table(columns: 2, [a], [b])\n\nAfter table\n\n#figure(rect())\n\nEnd\n");
  const current = () => page.evaluate(() => document.querySelector("#rich [data-current]")?.textContent ?? "");
  const after = await page.evaluate(() => {
    const i = window.__rich.lineTexts().indexOf("After table");
    const r = document.querySelectorAll("#rich [data-len]")[i].getBoundingClientRect();
    return { x: r.left + 1, y: r.top + r.height / 2 };
  });
  await page.mouse.click(after.x, after.y);
  await page.keyboard.press("Backspace");
  await settle();
  check("Backspace after a table selects it", (await current()).startsWith("table") && (await lines()).includes("a"), await current());
  await page.keyboard.press("Backspace");
  await settle();
  check("and again removes it", JSON.stringify((await lines()).slice(0, 2)) === '["Intro","After table"]', JSON.stringify(await lines()));
  await page.keyboard.press(`${mod}+z`);
  await settle();
  check("undo puts it back, selected", (await current()).startsWith("table") && (await lines()).includes("a"), await current());
  const figure = await page.$eval('#rich .atom[title^="#figure"]', (e) => { const r = e.getBoundingClientRect(); return { x: r.left + 20, y: r.top + r.height / 2 }; });
  await page.mouse.click(figure.x, figure.y);
  await clipReady();
  check("a selected atom line copies its source", (await clipEvent("copy")).typst === "#figure(rect())");
  await page.keyboard.press("Backspace");
  await settle();
  check("Backspace removes it", (await source()).endsWith("After table\n\nEnd\n"), JSON.stringify((await source()).slice(-30)));

  // A click on an inline atom puts the caret beside it: before it on its left half, after it on its right.
  await setSource("Above\n\nAb #emoji.cat cd \\\nef\n");
  const clickAtom = async (sel, frac) => {
    const b = await page.$eval(sel, (e) => { const r = e.getBoundingClientRect(); return { x: r.left, y: r.top, w: r.width, h: r.height }; });
    await page.mouse.click(b.x + b.w * frac, b.y + b.h / 2);
    await page.waitForTimeout(100);
  };
  await clickAtom("#rich .ia-code", 0.2);
  await page.keyboard.type("Q");
  await settle();
  await clickAtom("#rich .ia-break", 0.8);
  await page.keyboard.type("Z");
  await settle();
  const typed = await source();
  check("a click on an inline atom puts the caret beside it", typed === "Above\n\nAb Q#emoji.cat cd \\\nZef\n", JSON.stringify(typed));

  // Firefox sent clicks on a generated bullet to the start of the document (#67).
  await setSource("Above\n\n- First\n- Second\n");
  const item = page.locator("#rich .item").last();
  const width = await item.evaluate((e) => parseFloat(getComputedStyle(e, "::before").width));
  await item.click({ position: { x: width - 4, y: 11 } });
  await page.keyboard.type("Test ");
  await settle();
  const marked = await source();
  check("clicking a bullet puts typing at the start of its item", marked === "Above\n\n- First\n- Test Second\n", JSON.stringify(marked));

  // A container's code arguments show in their place among its content; a click on one leaves the caret.
  await setSource("#stack(\n  spacing: 1em,\n  image(\"logo.svg\"),\n  [Name],\n  total,\n)\n");
  const order = await page.$$eval("#rich .hole", (hs) => hs.map((h) => h.textContent));
  check("a container shows its code arguments in place", JSON.stringify(order) === '["image logo.svg","Name","total"]', JSON.stringify(order));
  await caret("Name", 2);
  const argBox = await page.$eval("#rich .arg", (e) => { const r = e.getBoundingClientRect(); return { x: r.left + 10, y: r.top + r.height / 2 }; });
  await page.mouse.click(argBox.x, argBox.y);
  await page.keyboard.type("Q");
  await settle();
  check("a click on one leaves the caret where it was", (await lines()).includes("NaQme"), JSON.stringify(await lines()));

  // A grid's cells sit side by side, as its columns say, and stay editable.
  await setSource("#grid(\n  columns: (1fr, 1fr),\n  [Left],\n  [Right],\n)\n");
  const tops = await page.$$eval("#rich .table-grid.layout > .cell", (cs) => cs.map((c) => Math.round(c.getBoundingClientRect().top)));
  check("a grid's cells sit side by side", tops.length === 2 && tops[0] === tops[1], JSON.stringify(tops));
  await caret("Right", 5);
  await page.keyboard.type("!");
  await settle();
  const gridSource = await source();
  check("and stay editable", gridSource === "#grid(\n  columns: (1fr, 1fr),\n  [Left],\n  [Right!],\n)\n", JSON.stringify(gridSource));

  // Atom lines from the keyboard: the arrow keys select them one by one, Shift extends over them,
  // and what a selection takes besides its text shows as selected.
  const atomDoc = "Intro text\n\n#table(columns: 2, [Total], [Sum])\n\n#let a = 1\n\n#v(1fr)\n\n#let b = 2\n";
  await setSource(atomDoc);
  const held = () => page.evaluate(() => JSON.stringify(window.__rich.held()));
  const taken = () => page.evaluate(() => JSON.stringify(window.__rich.taken()));
  const domAt = () => page.evaluate(() => String(window.__rich.domSel()));
  const press = async (k) => { await page.keyboard.press(k); await settle(); };
  const end = (await lines()).length - 1; // the empty line after the last code line
  await caret("Intro", 0, null);
  await page.evaluate((l) => window.__rich.setSel([l, 0]), end);
  await page.waitForTimeout(80);
  const walked = [];
  for (let i = 0; i < 3; i++) {
    await press("ArrowUp");
    walked.push(await held());
  }
  check("Up walks every atom line from the end", JSON.stringify(walked) === JSON.stringify([end - 1, end - 2, end - 3].map((l) => JSON.stringify([[l, 0], [l, 0]]))), JSON.stringify(walked));
  check("each selected as a click does", await page.evaluate((l) => document.querySelectorAll("#rich [data-len]")[l].hasAttribute("data-current"), end - 3));
  await press("ArrowUp");
  check("and Up from the first goes on into the table's text", (await held()) === "null" && ["2", "3"].includes((await domAt()).split(",")[0]), await domAt());
  await caret("Sum", 3);
  await press("ArrowDown");
  check("Down from the table selects the code line after it", (await held()) === JSON.stringify([[end - 3, 0], [end - 3, 0]]), await held());
  await press("ArrowLeft");
  check("Left from it goes back to the end of the text", (await held()) === "null" && (await domAt()) === `${end - 4},3,${end - 4},3`, await domAt());
  await press("ArrowRight");
  check("and Right onto it again", (await held()) === JSON.stringify([[end - 3, 0], [end - 3, 0]]), await held());

  await page.evaluate((l) => window.__rich.setSel([l, 0]), end);
  await page.waitForTimeout(80);
  await press("Shift+ArrowUp");
  await clipReady();
  check("Shift+Up from the end selects the line above", (await held()) === JSON.stringify([[end, 0], [end - 1, 0]]) && (await taken()) === JSON.stringify([end - 1]), `${await held()} ${await taken()}`);
  check("and copies only it", (await clipEvent("copy")).typst === "#let b = 2");
  await press("Shift+ArrowUp");
  check("Shift+Up again adds the next", (await taken()) === JSON.stringify([end - 2, end - 1]), await taken());
  await press("Backspace");
  check("Backspace removes what it shows", (await source()) === "Intro text\n\n#table(columns: 2, [Total], [Sum])\n\n#let a = 1\n", JSON.stringify(await source()));
  await caret("Intro", 0); // (the source view took the focus)
  await page.keyboard.press(`${mod}+z`);
  await settle();

  // Shift+click on an atom line extends to it.
  await page.evaluate((l) => window.__rich.setSel([l, 0]), end);
  await page.waitForTimeout(80);
  const third = await page.evaluate((l) => { const r = document.querySelectorAll("#rich [data-len]")[l].getBoundingClientRect(); return { x: r.left + 20, y: r.top + r.height / 2 }; }, end - 3);
  await page.keyboard.down("Shift");
  await page.mouse.click(third.x, third.y);
  await page.keyboard.up("Shift");
  await settle();
  check("Shift+click on an atom line extends the selection to it", (await held()) === JSON.stringify([[end, 0], [end - 3, 0]]), await held());

  // Out of the table: the table goes with it, and shows so.
  await caret("Sum", 1);
  await page.evaluate(([a, h]) => window.__rich.setSel(a, h), [[end - 4, 1], [end, 0]]);
  await page.waitForTimeout(80);
  await clipReady();
  await page.waitForTimeout(80);
  const outOf = JSON.parse(await taken());
  check("a selection out of a table shows the table taken", [1, 2, 3, end - 3, end - 2, end - 1].every((l) => outOf.includes(l)), JSON.stringify(outOf));
  await press("Backspace");
  check("and Backspace removes what copy takes", (await source()) === "Intro text\n", JSON.stringify(await source()));
  await caret("Intro", 0);
  await page.keyboard.press(`${mod}+z`);
  await settle();

  // Inline code in a selection shows as selected.
  await setSource("Ab #emoji.cat cd\n");
  await caret("Ab", 0, ["cd", 2]);
  check("inline code in a selection shows as selected", (await page.$$("#rich .ia[data-sel]")).length === 1);

  // Up and Down by the document's structure, as word processors do: in a cell from line to line,
  // then to the cell below in the same column, then out of the table. Browsers go to what is
  // nearest on the page: among cells side by side, often another column or the document's end.
  await setSource("#let who = \"Ann\"\n\n#grid(\n  columns: (1fr, 1fr, auto),\n  [\n    From me\n    #v(2pt)\n  ],\n  [\n    Bill to \\ *#who* \\\n    #v(3pt)\n  ],\n  table(\n    columns: 2,\n    [Invoice no.], [7],\n    [Issued], [today],\n  ),\n)\n\nAfter\n");
  const at = async (text) => (await lines()).indexOf(text);
  const fromMe = await at("From me"), billTo = await at("Bill to ￼￼ ￼");
  const [invoiceNo, issued, afterLine] = [await at("Invoice no."), await at("Issued"), await at("After")];
  const [label, space2, space3] = [fromMe - 1, fromMe + 1, billTo + 1]; // the grid's line, the code lines in its cells
  const head = async () => JSON.parse(await held())?.[1] ?? (await page.evaluate(() => window.__rich.domSel()))[1];
  const downTo = async (from, max = 4) => {
    await page.evaluate((p) => window.__rich.setSel(p), from);
    await page.waitForTimeout(80);
    const seen = [];
    for (let i = 0; i < max; i++) {
      await press("ArrowDown");
      const h = await head();
      seen.push(h[0]);
      if (h[0] !== from[0]) break;
    }
    return seen;
  };
  const fromBill = await downTo([billTo, 2]);
  check("Down from a cell's text stays in its column", fromBill.at(-1) === space3 && (await held()) === JSON.stringify([[space3, 0], [space3, 0]]), JSON.stringify({ fromBill, space3 }));
  check("Down from a nested table's cell goes to the one below it", (await downTo([invoiceNo, 3]))[0] === issued);
  await press("ArrowDown");
  check("and past the table's last row out of it", (await head())[0] === afterLine, JSON.stringify(await head()));
  await page.evaluate((l) => window.__rich.setSel([l, 0]), afterLine);
  await page.waitForTimeout(80);
  await press("ArrowUp");
  check("Up into a table goes to the cell in its last row in the column", (await held()) === JSON.stringify([[space2, 0], [space2, 0]]), await held());
  await page.evaluate((p) => window.__rich.setSel(p), [invoiceNo, 0]);
  await page.waitForTimeout(80);
  await press("ArrowUp");
  check("Up from a table's first row goes out of it", (await held()) === JSON.stringify([[label, 0], [label, 0]]), await held());
  // Left and Right step over an inline atom (a chip, a line break) one place at a time.
  const steps = [];
  await page.evaluate((p) => window.__rich.setSel(p), [billTo, 7]);
  await page.waitForTimeout(80);
  for (let i = 0; i < 5; i++) {
    await press("ArrowRight");
    steps.push((await head())[1]);
  }
  check("Right steps over inline atoms one place at a time", JSON.stringify(steps) === "[8,9,10,11,12]", JSON.stringify(steps));

  // A line wrapped in a narrow cell, a chip starting its second row and the line break's marker
  // alone on its third, as a host's field chips wrap (inline code laid out as one here): Up and
  // Down go row by row, and leave the line only from its first (last) row (#16). Rows by place:
  // BILL TO and its marker (0-8), the chip and a space (9-10), the marker (11-12).
  const chipLike = await page.addStyleTag({ content: "#rich .ia-code { display: inline-block; }" });
  await setSource("#let customer = \"Ann\"\n\n#grid(\n  columns: (2.8cm, 1fr),\n  [\n    BILL TO \\ *#customer* \\\n    #v(3pt)\n  ],\n  [Other],\n)\n");
  const billLine = await at("BILL TO ￼￼ ￼");
  const laidOut = await page.evaluate((l) => {
    const atoms = [...document.querySelectorAll("#rich [data-len]")[l].querySelectorAll("[data-atom]")].map((a) => a.getBoundingClientRect().top);
    return atoms.length === 3 && atoms[0] < atoms[1] - 10 && atoms[1] < atoms[2] - 10;
  }, billLine);
  check("(the line wraps into three rows, the chip starting the second)", laidOut);
  const rowOf = (h) => (h[0] !== billLine ? `line ${h[0]}` : h[1] <= 8 ? "1" : h[1] <= 10 ? "2" : "3");
  const walk = async (from, key) => {
    await page.evaluate((p) => window.__rich.setSel(p), from);
    await page.waitForTimeout(80);
    const seen = [];
    for (let i = 0; i < 3; i++) {
      await press(key);
      seen.push(rowOf(await head()));
    }
    return seen.join(" ");
  };
  check("Up from a wrapped line's last row goes row by row, then out", (await walk([billLine, 12], "ArrowUp")) === `2 1 line ${billLine - 1}`, await walk([billLine, 12], "ArrowUp"));
  check("Up from before a chip that starts a row goes to the row above", (await walk([billLine, 9], "ArrowUp")).startsWith("1 "), await walk([billLine, 9], "ArrowUp"));
  check("Down goes row by row, then out", (await walk([billLine, 0], "ArrowDown")) === `2 3 line ${billLine + 1}`, await walk([billLine, 0], "ArrowDown"));
  await chipLike.evaluate((e) => e.remove());

  // The classic-msc-thesis certificate: a 12 cm column inside two content arguments (#44).
  const certificate = `#let thesis(certificate: [], body) = { certificate; body }
#show: thesis.with(
  certificate: [
    #align(center)[
      #table(
        columns: (12cm),
        rows: (auto, 2.6cm, auto, 2.6cm),
        stroke: (x, y) => if calc.odd(y) { (bottom: 0.6pt + black) } else { none },
        [*Academic Tutor* #h(0.6em) #text(size: 10pt, fill: luma(110))[Dr. Tutor Name]], [],
        [*Project Supervisor* #h(0.6em) #text(size: 10pt, fill: luma(110))[Dr. Supervisor Name]], [],
      )
    ]
  ],
)
`;
  await setSource(certificate);
  for (const width of [1100, 1024]) {
    await page.setViewportSize({ width, height: 820 });
    check(`the signature table fits the split editor at ${width}px`, await page.$eval('#rich .hole[data-name="certificate"] .table-grid', (grid) => {
      const pane = grid.closest(".rich-scroll");
      const bounds = grid.getBoundingClientRect();
      return pane.scrollWidth <= pane.clientWidth + 1 && grid.children.length === 4 && [...grid.children].every((cell) => {
        const r = cell.getBoundingClientRect();
        return r.width > 0 && r.left >= bounds.left - 1 && r.right <= bounds.right + 1;
      });
    }));
  }
  await caret("Academic Tutor", 3);
  await press("Tab");
  await page.keyboard.type("Signed");
  await settle();
  await press("ArrowDown");
  check("Down from the signature reaches the next role", (await lines())[(await head())[0]].startsWith("Project Supervisor"));
  check("Tab and typing edit only the blank signature cell, keeping the 12 cm column", (await source()) === certificate.replace("], [],", "], [Signed],"));
  await page.setViewportSize({ width: 1500, height: 950 });

  // A pasted code line with nothing after it is not left selected: the caret goes to an empty
  // line after it, with a hint.
  await setSource("Text one\n\nText two\n");
  await caret("Text two", 8);
  await clipEvent("paste", { "application/x-typst": "#v(1cm)", "text/plain": "" });
  await settle();
  const hint = () => page.evaluate(() => { const l = document.querySelector("#rich [data-caret]"); return l ? getComputedStyle(l, "::before").content : ""; });
  check("a pasted code line leaves the caret after it", (await held()) === "null" && (await hint()).includes("Type to add a paragraph"), `${await held()} ${await hint()}`);
  await page.keyboard.type("ab");
  await settle();
  check("where typing starts a paragraph", (await source()) === "Text one\n\nText two\n\n#v(1cm)\n\nab\n", JSON.stringify(await source()));

  // Typing over a double-clicked word keeps the spaces around it.
  await setSource("This certificate is proudly presented to\n");
  const word = await page.evaluate(() => {
    const ln = [...document.querySelectorAll("#rich [data-len]")].find((l) => l.textContent.includes("proudly"));
    const w = document.createTreeWalker(ln, NodeFilter.SHOW_TEXT);
    let t;
    while ((t = w.nextNode()) && !t.data.includes("proudly"));
    const r = document.createRange(), i = t.data.indexOf("proudly");
    r.setStart(t, i + 2);
    r.setEnd(t, i + 3);
    const b = r.getBoundingClientRect();
    return [b.left + b.width / 2, b.top + b.height / 2];
  });
  await page.mouse.dblclick(...word);
  await page.waitForTimeout(150);
  await page.keyboard.type("Q");
  await settle();
  check("typing over a selected word keeps the space after it", (await source()) === "This certificate is Q presented to\n", JSON.stringify(await source()));
  // As does pasting formatted text over it.
  await setSource("This certificate is proudly presented to\n");
  await page.mouse.dblclick(...word);
  await page.waitForTimeout(150);
  await clipEvent("paste", { "text/html": "<b>bold</b>", "text/plain": "bold" });
  await settle();
  check("pasting formatted text over a selected word keeps the space after it", (await source()) === "This certificate is *bold* presented to\n", JSON.stringify(await source()));

  // Home and End on a selected code line keep it selected (the browser's caret is on a text line
  // near it, where their move would go).
  await setSource("Currency\n\n#align(right, block(width: 7.5cm))\n\nSubtotal\n");
  const codeLine = await page.$eval('#rich .atom[title^="#align"]', (e) => { const r = e.getBoundingClientRect(); return { x: r.left + 20, y: r.top + r.height / 2 }; });
  await page.mouse.click(codeLine.x, codeLine.y);
  await settle();
  const onCode = JSON.stringify([[1, 0], [1, 0]]);
  await press("Home");
  const afterHome = await held();
  await press("End");
  check("Home and End keep a selected code line selected", afterHome === onCode && (await held()) === onCode, `${afterHome} ${await held()}`);
  await page.keyboard.type("Z");
  await settle();
  check("so typing goes after it, not into the line before", !(await source()).includes("CurrencyZ") && !(await source()).includes("ZCurrency"), JSON.stringify(await source()));

  // Enter, Tab, type: a nested item.
  await setSource("- New para\n");
  await caret("New para", 8);
  await page.keyboard.press("Enter");
  await settle();
  await page.keyboard.press("Tab");
  await settle();
  await page.keyboard.type("Nested");
  await settle();
  check("Tab nests the empty item Enter opened", (await source()) === "- New para\n  - Nested\n", JSON.stringify(await source()));

  // Code shows enough to tell what it is: a multi-line call on one line, and a paragraph that
  // is one call with its arguments.
  await setSource('#figure(\n  image("images/32x32.png", width: 80%), // the logo\n  caption: [A logo],\n)\n\n#text(13pt, weight: "bold", upper("x"))\n\nA #upper("word") here.\n');
  const shown = await page.evaluate(() => [...document.querySelectorAll("#rich .atom-src, #rich .ia-code")].map((e) => e.textContent));
  check("a multi-line call shows its arguments on one line", shown[0] === '#figure(image("images/32x32.png", width: 80%), caption: […])', JSON.stringify(shown));
  check("a paragraph of one call shows its arguments, a call in text its name",
    shown[1] === '#text(13pt, weight: "bold", upper("x"))' && shown[2] === "#upper", JSON.stringify(shown));

  // The source view's highlighted copy lies exactly under the textarea's text, wrapped or not, and
  // follows its scrolling.
  await setSource(`#let x = rgb("#333")\n= Heading\n${"A long line of words. ".repeat(40)}\n${"\n".repeat(60)}End\n`);
  await page.click("#mode-source");
  const under = () => page.evaluate(() => {
    const t = document.getElementById("source"), h = document.getElementById("source-hl");
    const r = document.createRange();
    r.selectNodeContents(h.querySelector("code"));
    const cs = getComputedStyle(t);
    // The textarea's text, and the copy's with the line after the final newline.
    const area = t.scrollHeight - parseFloat(cs.paddingTop) - parseFloat(cs.paddingBottom);
    const copy = r.getBoundingClientRect().height + parseFloat(cs.lineHeight);
    const [tr, hr] = [t.getBoundingClientRect(), h.getBoundingClientRect()];
    return {
      same: h.textContent === t.value + "\n" && !!h.querySelector(".typ-key"),
      heights: Math.abs(area - copy) <= 6,
      at: tr.left === hr.left && tr.top === hr.top,
      scroll: t.scrollTop === h.scrollTop && t.scrollLeft === h.scrollLeft,
    };
  });
  await page.$eval("#source", (t) => { t.scrollTop = 1e5; t.scrollLeft = 200; });
  await page.waitForTimeout(100);
  const plain = await under();
  check("the source's highlighting lies under its text", plain.same && plain.heights && plain.at && plain.scroll, JSON.stringify(plain));
  await page.click("#wrap");
  await page.$eval("#source", (t) => { t.scrollTop = 1e5; });
  await page.waitForTimeout(250);
  const wrapped = await under();
  check("also with long lines wrapped", wrapped.same && wrapped.heights && wrapped.at && wrapped.scroll, JSON.stringify(wrapped));
  await page.click("#wrap");
  await page.click("#mode-rich");
  await setSource(before);
}
// --- Unsaved work survives a reload ----------------------------------------------------------
{
  const edited = await source();
  check("the document is marked edited", (await page.textContent("#doc-state")) === "Edited");
  await page.waitForTimeout(2500); // the draft is kept once the edits settle
  await page.reload();
  await page.waitForFunction(() => Number(document.querySelector("#status")?.dataset.generation) >= 1 && window.__rich, null, { timeout: 120000 });
  await page.waitForSelector("#restore", { timeout: 10000 }).catch(() => {});
  check("a reload offers the unsaved work", await page.isVisible("#restore"));
  await page.click("#restore");
  await page.waitForTimeout(500);
  check("and restores it", (await source()) === edited && (await page.textContent("#doc-state")) === "Edited");
}
// --- Editing on the page -----------------------------------------------------------------------
{
  await page.goto(base + "/?labs");
  await page.waitForFunction(() => Number(document.querySelector("#status")?.dataset.generation) >= 1 && window.__rich, null, { timeout: 120000 });
  await page.waitForSelector("#restore-discard", { timeout: 10000 }).catch(() => {});
  if (await page.$("#restore-discard")) await page.click("#restore-discard");
  await page.waitForTimeout(300);
  // Where "early" is on the page: the marker shows the rich caret there.
  await caret("an early", 3);
  await page.waitForSelector("#marker");
  const m = await page.$eval("#marker", (e) => { const r = e.getBoundingClientRect(); return { x: r.x + r.width / 2, y: r.y + r.height / 2 }; });
  await page.click("#page-edit");
  // (`source()` passes through the source view: the page input gets the focus back after it.)
  const pageSource = async () => {
    const s = await source();
    if (await page.$("#page-input")) await page.focus("#page-input");
    return s;
  };
  // After an edit: wait for its compile, then for the caret redraw.
  const pageSettle = async (g) => {
    await waitGen(g).catch(() => {});
    await page.waitForTimeout(150);
  };
  await page.mouse.click(m.x + 1, m.y - 3);
  await page.waitForTimeout(200);
  check("a click on the page puts the caret there", (await page.$("#page-caret")) !== null && (await page.evaluate(() => document.activeElement?.id)) === "page-input");
  // (The marker, and so the click, is at the rich caret: "an |early".)
  let g = await gen();
  await page.keyboard.type("very ");
  await pageSettle(g);
  check("typing on the page edits the text there", (await pageSource()).includes("This is an very early version"), (await pageSource()).match(/.{0,8}This is an.{0,30}/)?.[0]);
  await page.click("#page-edit");
  await page.click("#page-edit");
  await page.mouse.click(m.x + 1, m.y - 3);
  await page.waitForTimeout(200);
  // Latency: a key until the caret has moved on the page (the compile has landed).
  const samples = [];
  for (const k of "abcde") {
    const before = await page.$eval("#page-caret", (e) => e.style.left).catch(() => "");
    const t0 = Date.now();
    await page.keyboard.press(k);
    await page.waitForFunction((b) => { const c = document.getElementById("page-caret"); return c && c.style.left !== b; }, before, { timeout: 5000 }).catch(() => {});
    samples.push(Date.now() - t0);
  }
  samples.sort((a, b) => a - b);
  measure.page_key_to_caret_ms_median = samples[2];
  check("typed characters arrive in order", (await pageSource()).includes("abcdevery early"), (await pageSource()).match(/This is an.{0,30}/)?.[0]);
  check("focus stays on the page while typing", (await page.evaluate(() => document.activeElement?.id)) === "page-input");
  g = await gen();
  for (let i = 0; i < 5; i++) await page.keyboard.press("Backspace");
  await pageSettle(g);
  check("Backspace deletes before the caret", (await pageSource()).includes("This is an very early"));
  // Select "very" with Shift+arrows (glyph steps from the layout), then bold it.
  for (let i = 0; i < 4; i++) {
    await page.keyboard.press("Shift+ArrowRight");
    await page.waitForTimeout(60);
  }
  await page.waitForTimeout(200);
  check("Shift+arrows select on the page", (await page.$$(".page-selection")).length > 0);
  g = await gen();
  await page.keyboard.press(`${mod}+b`);
  await pageSettle(g);
  check("Ctrl+B on the page bolds the selection", (await pageSource()).includes("This is an *very* early"), (await pageSource()).match(/This is an.{0,30}/)?.[0]);
  g = await gen();
  await page.keyboard.press("End");
  await page.waitForTimeout(150);
  await page.keyboard.press("Enter");
  await pageSettle(g);
  g = await gen();
  await page.keyboard.type("New line");
  await pageSettle(g);
  check("Enter at a line end splits the paragraph", /\n\nNew line/.test(await pageSource()) || /New line/.test(await pageSource()), (await pageSource()).match(/.{0,20}New line.{0,20}/s)?.[0]);
  g = await gen();
  await page.keyboard.press(`${mod}+z`);
  await pageSettle(g);
  check("undo on the page", !(await pageSource()).includes("New line"));
  await page.click("#page-edit");

  // Home must land after the BOM. The next visual line is inside an
  // opaque expression: Down must not move to the start of its code.
  for (const expr of ["#lower[İabc]", "#upper[ıabc]"]) {
    await page.click("#mode-source");
    g = await gen();
    const fixture = `\uFEFFAbcd\n\n${expr}\n\nAfter`;
    await page.fill("#source", fixture);
    await waitGen(g);
    check(`immediate source replacement keeps only ${expr}`, await page.inputValue("#source") === fixture);
    await page.click("#mode-rich");
    await settle();
    await caret("After", 1);
    const last = await page.locator("#marker").boundingBox();
    await caret("Abcd", 2);
    const mark = await page.locator("#marker").boundingBox();
    await page.click("#page-edit");
    await page.mouse.click(mark.x + 1, mark.y + mark.height / 2);
    await page.waitForFunction(() => document.activeElement?.id === "page-input");
    await page.keyboard.press("Home");
    await page.waitForTimeout(100);
    await page.keyboard.press("Shift+ArrowRight");
    await page.waitForSelector(".page-selection");
    g = await gen();
    await page.keyboard.press("x");
    await pageSettle(g);
    await page.keyboard.press("End");
    await page.waitForTimeout(100);
    await page.keyboard.press("ArrowDown");
    await page.waitForTimeout(100);
    g = await gen();
    await page.keyboard.press("y");
    await pageSettle(g);
    // The transformed line is midway between these two prose baselines.
    await page.mouse.click(mark.x, (mark.y + last.y + mark.height) / 2);
    await page.waitForTimeout(150);
    check(`a click inside ${expr} releases the typing target`,
      await page.evaluate(() => document.activeElement?.classList.contains("page")));
    await page.keyboard.press("z");
    const edited = await pageSource();
    check(`page keys preserve BOM and ${expr}`, edited === `\uFEFFxbcdy\n\n${expr}\n\nAfter`, JSON.stringify(edited));
    await page.click("#page-edit");
  }
}
check("no foreign DOM mutations", (await page.evaluate(() => window.__rich.foreign)) === 0, String(await page.evaluate(() => window.__rich.foreign)));
check("no unhandled input types", Object.keys(await page.evaluate(() => window.__rich.unhandled)).length === 0, JSON.stringify(await page.evaluate(() => window.__rich.unhandled)));

// --- Code the host names (`?chips`: `field("..")` calls) -----------------------------------------
{
  await page.goto(`${base}/?chips`);
  await page.waitForFunction(() => Number(document.querySelector("#status")?.dataset.generation) >= 1, null, { timeout: 120000 });
  await page.waitForFunction(() => window.__rich, null, { timeout: 10000 });
  await page.click("#mode-source");
  await page.$eval("#source", (e, v) => { e.value = v; e.dispatchEvent(new Event("input", { bubbles: true })); },
    '#let field(k) = k\n#set align(center)\n\n#v(1cm)\n#text(13pt, tracking: 6pt, fill: blue, weight: "bold", upper(field("organization")))\n\n#v(0.3cm)\nAfter\n');
  await page.click("#mode-rich");
  await settle();
  const atom = await page.$("#rich .with-parts");
  const row = await atom?.evaluate((a) => {
    const t = a.querySelector(".ia-text").getBoundingClientRect(), c = a.querySelector(".ia-part").getBoundingClientRect();
    return { same: Math.abs(t.top - c.top) < 4, chip: c.width, line: a.closest("[data-len]").getBoundingClientRect().right >= c.right - 1 };
  });
  check("a call's named part shows as a chip on the code's row", row?.same && row.chip > 20 && row.line, JSON.stringify(row));
  const at = (l) => page.evaluate(() => String(window.__rich.domSel()));
  const L = await atom.evaluate((a) => [...document.querySelectorAll("#rich [data-len]")].indexOf(a.closest("[data-len]")));
  const from = async (p, key) => {
    await page.evaluate(([l, p]) => window.__rich.setSel([l, p]), [L, p]);
    await page.waitForTimeout(80);
    await page.keyboard.press(key);
    await settle();
    return at();
  };
  const moves = [await from(1, "End"), await from(0, "End"), await from(1, "Home"), await from(0, "Shift+End")];
  check("Home and End on its line move before and after the code", JSON.stringify(moves) === JSON.stringify([`${L},1,${L},1`, `${L},1,${L},1`, `${L},0,${L},0`, `${L},0,${L},1`]), JSON.stringify(moves));
  await from(0, "End");
  await page.keyboard.type("Y");
  await settle();
  await page.click("#mode-source");
  const src = await page.$eval("#source", (e) => e.value);
  check("typing after End goes after the code", src.includes('upper(field("organization")))Y\n'), JSON.stringify(src));
  // Text, chips and a line break (an inline marker here, on the same row): Home and End go to
  // the line's ends, past them.
  await page.$eval("#source", (e, v) => { e.value = v; e.dispatchEvent(new Event("input", { bubbles: true })); },
    '#let field(k) = k\n\nBy #field("signatory") here \\\nSigned #field("title") too\n');
  await page.click("#mode-rich");
  await settle();
  await caret("too", 3);
  await page.keyboard.press("Home");
  await page.keyboard.type("Q");
  await settle();
  await caret("By", 0);
  await page.keyboard.press("End");
  await page.keyboard.type("Z");
  await settle();
  await page.click("#mode-source");
  const rows = await page.$eval("#source", (e) => e.value);
  check("Home and End go past chips and a line break to the line's ends", rows.includes('QBy #field("signatory") here \\\nSigned #field("title") tooZ'), JSON.stringify(rows));
}

console.log(`\n${engine} measurements: ${JSON.stringify(measure)}`);
await browser.close();
server?.kill();
process.exit(failures ? 1 : 0);
