// Browser checks of the editor app (web release bundle). Run from e2e/: node app.mjs [baseUrl]
// Prints PASS/FAIL per check and exits non-zero on any failure.
import { chromium } from "@playwright/test";
import { spawn } from "node:child_process";
import fs from "node:fs";

// The bundle `just build` makes (or another one, in BUNDLE).
const root = process.env.BUNDLE ?? "../target/dx/typst-editor/release/web/public";
let server;
let base = process.argv[2];
if (!base) {
  server = spawn("node", ["serve.mjs", root, "4201"], { stdio: "ignore" });
  base = "http://127.0.0.1:4201";
  await new Promise((r) => setTimeout(r, 500));
  // A server left on the port would be tested instead of this bundle.
  if (server.exitCode !== null) throw new Error("port 4201 is taken: is an old serve.mjs still running?");
}

let failures = 0;
const check = (name, ok, detail = "") => {
  if (!ok) failures++;
  console.log(`${ok ? "PASS" : "FAIL"} ${name}${detail ? ` — ${detail}` : ""}`);
};
const measure = {};

const browser = await chromium.launch();
const context = await browser.newContext({ viewport: { width: 1500, height: 950 }, acceptDownloads: true });
const page = await context.newPage();
page.on("pageerror", (e) => console.log("pageerror:", e.message));
// Leaving with unsaved changes asks first: go.
page.on("dialog", (d) => d.accept());

const gen = () => page.$eval("#status", (e) => Number(e.dataset.generation));
const statusData = () => page.$eval("#status", (e) => ({ ...e.dataset, text: e.textContent }));
const source = () => page.$eval("#source", (e) => e.value);
const waitGen = (after, timeout = 20000) =>
  page.waitForFunction((g) => Number(document.querySelector("#status")?.dataset.generation) > g, after, { timeout });
async function setCursor(needle, delta = 0) {
  await page.click("#source");
  await page.evaluate(([n, d]) => {
    const t = document.querySelector("#source");
    const i = t.value.indexOf(n) + d;
    t.setSelectionRange(i, i);
  }, [needle, delta]);
}

// --- Startup -----------------------------------------------------------------------------------
const t0 = Date.now();
await page.goto(base);
await page.waitForFunction(() => Number(document.querySelector("#status")?.dataset.generation) >= 1, null, { timeout: 120000 });
measure.startup_ms = Date.now() - t0;
// These checks drive the source view; e2e/rich.mjs covers the rich editor.
await page.click("#mode-source");
let st = await statusData();
check("welcome document compiles", st.errors === "0" && Number(st.pages) >= 1, JSON.stringify(st));
check("pages render as images", (await page.$$(".page > img")).length === Number(st.pages));

// --- Typing in the source updates the pages ----------------------------------------------------
await setCursor("This is an early version");
const typing = [];
for (const key of ["N", "o", "w", ":", "Space"]) {
  const g = await gen();
  const start = await page.evaluate(() => performance.now());
  await page.keyboard.press(key);
  await waitGen(g);
  typing.push(await page.evaluate((s) => new Promise((r) => requestAnimationFrame(() => r(performance.now() - s))), start));
}
typing.sort((a, b) => a - b);
measure.keystroke_ms_median = +typing[2].toFixed(1);
check("typed text reaches the engine", (await source()).includes("Now: This is an early version"));

// Fast typing is coalesced: 30 characters, far fewer compilations.
await setCursor("Inline math");
const g0 = await gen();
await page.keyboard.type("quick brown fox jumps over it ", { delay: 0 });
await page.waitForTimeout(1500);
const compilations = (await gen()) - g0;
check("fast typing is coalesced", compilations >= 1 && compilations < 30, `${compilations} compilations for 30 keys`);
check("fast typing arrives intact", (await source()).includes("quick brown fox jumps over it Inline math"));

// --- Page → source ---------------------------------------------------------------------------
const firstPage = page.locator(".page").first();
const box = await firstPage.boundingBox();
// Find the heading "Welcome" on the page via the cursor marker, then click there.
await setCursor("Welcome to Typst Editor", 3);
await page.keyboard.press("ArrowRight");
await page.waitForSelector("#marker", { timeout: 5000 }).catch(() => {});
const marker = await page.$("#marker");
check("source cursor marks the page", marker !== null);
if (marker) {
  await page.evaluate(() => document.getAnimations().forEach((a) => a.finish()));
  const m = await marker.boundingBox();
  // Move the cursor away, then click on the page where the marker was.
  await setCursor("A little of everything");
  // The caret runs from just below the baseline (78% down) to cap height; click just above the baseline.
  await page.mouse.click(m.x + m.width / 2 + 2, m.y + m.height * 0.78 - 5);
  await page.waitForTimeout(300);
  const sel = await page.$eval("#source", (e) => ({ i: e.selectionStart, v: e.value }));
  const around = sel.v.substring(sel.i - 12, sel.i + 12);
  check("clicking the page moves the source cursor there", around.includes("Welcome"), JSON.stringify(around));
}

// --- Errors ---------------------------------------------------------------------------------
await setCursor("== What works today");
let g = await gen();
await page.keyboard.type("#nope()\n");
await waitGen(g);
await page.waitForTimeout(300);
st = await statusData();
check("an error marks the pages out of date", Number(st.errors) >= 1 && (await page.$(".pages.stale")) !== null, st.text);
check("the last good pages stay visible with a stale notice", (await page.$$(".page img")).length > 0 && await page.isVisible(".stale-note"));
const diag = await page.$("#diagnostics li.error");
check("the error is listed with its location", diag !== null && /main\.typ:\d+:\d+/.test(await diag.textContent()), diag ? await diag.textContent() : "");
await setCursor("A little of everything");
await diag?.click();
await page.waitForTimeout(300);
const atError = await page.$eval("#source", (e) => e.value.substring(e.selectionStart, e.selectionStart + 6));
check("clicking the error jumps to it", atError.startsWith("nope") || atError.startsWith("#nope"), JSON.stringify(atError));
// In the same turn as a correction, the old buttons can still be mounted.
// Neither the status nor the diagnostic should act on the obsolete offsets.
const v = await source();
await page.$eval("#source", (e, v) => {
  const diag = document.querySelector("#diagnostics li.error .diag");
  const status = document.querySelector("#status");
  e.value = v;
  e.setSelectionRange(2, 2);
  e.dispatchEvent(new Event("input", { bubbles: true }));
  diag.click();
  status.click();
}, v.replace("#nope()\n", ""));
await page.waitForFunction(() => document.querySelector("#status")?.dataset.errors === "0", null, { timeout: 20000 });
check("stale diagnostic and status clicks leave the corrected selection alone",
  await page.$eval("#source", (e) => e.selectionStart === 2 && e.selectionEnd === 2));
check("fixing the error clears it", (await page.$(".pages.stale")) === null);
await page.screenshot({ path: "test-results/app-welcome.png" });

// --- Packages ----------------------------------------------------------------------------------
// From Typst Universe: the registry's own archive, served from a fixture so this runs offline.
// The browser still fetches it cross-origin and the editor unpacks it.
let fetched = 0;
await page.route("https://packages.typst.org/preview/example-0.1.0.tar.gz", async (route) => {
  fetched++;
  await new Promise((r) => setTimeout(r, 800));
  await route.fulfill({
    status: 200,
    contentType: "application/gzip",
    headers: { "access-control-allow-origin": "*" },
    body: fs.readFileSync("fixtures/example-0.1.0.tar.gz"),
  });
});
const withoutImport = await source();
await page.$eval("#source", (e) => {
  e.value = e.value.replace("== What works today", '#import "@preview/example:0.1.0": add\nSum: #add(40, 2)\n\n== What works today');
  e.dispatchEvent(new Event("input", { bubbles: true }));
});
const downloading = await page
  .waitForFunction(() => document.querySelector("#status")?.dataset.fetching === "1", null, { timeout: 10000 })
  .then(async () => {
    await page.locator(".preview-bar").screenshot({ path: "test-results/app-downloading.png" });
    return statusData();
  })
  .catch(() => null);
check("an imported package downloads, and the status says so", downloading?.text === "Downloading @preview/example:0.1.0…", JSON.stringify(downloading));
await page.waitForFunction(() => document.querySelector("#status")?.dataset.errors === "0", null, { timeout: 20000 }).catch(() => {});
st = await statusData();
check("then the document lays out with it", st.errors === "0" && fetched === 1, `${st.text}, ${fetched} fetch(es)`);
await page.$eval("#source", (e, v) => { e.value = v; e.dispatchEvent(new Event("input", { bubbles: true })); }, withoutImport);
await page.waitForFunction(() => document.querySelector("#status")?.dataset.errors === "0", null, { timeout: 20000 });

// --- Save and reopen -------------------------------------------------------------------------
check("an edited document says so", (await page.textContent("#doc-state")) === "Edited", await page.textContent("#doc-state"));
let [download] = await Promise.all([page.waitForEvent("download"), page.click("#save")]);
await download.saveAs("test-results/saved.typ");
check("Save writes a .typ back as a .typ", download.suggestedFilename() === "welcome.typ" && fs.readFileSync("test-results/saved.typ", "utf8") === (await source()), download.suggestedFilename());
check("and then it is saved", /^Saved/.test(await page.textContent("#doc-state")), await page.textContent("#doc-state"));
await page.click("#save-menu");
[download] = await Promise.all([page.waitForEvent("download"), page.click("#save-typk")]);
const saved = "test-results/saved.typk";
await download.saveAs(saved);
check("Save as a pack downloads a .typk", download.suggestedFilename() === "welcome.typk" && fs.statSync(saved).size > 200, download.suggestedFilename());
await page.click("#save-menu");
[download] = await Promise.all([page.waitForEvent("download"), page.click("#export-pdf")]);
await download.saveAs("test-results/saved.pdf");
check("Export PDF downloads the document as a PDF", download.suggestedFilename() === "welcome.pdf" && fs.readFileSync("test-results/saved.pdf").subarray(0, 5).toString() === "%PDF-", download.suggestedFilename());
const before = await source();
await setCursor("Inline math");
await page.keyboard.type("x");
await page.click("#new");
check("New asks before it discards changes", await page.isVisible("#discard"));
await page.click("#keep");
check("Keep editing keeps them", !(await page.isVisible("#discard")) && (await source()).includes("xInline math"));
await page.click("#new");
await page.click("#discard");
await page.waitForFunction(() => document.querySelector("#source")?.value.includes("Untitled"));
check("new starts a blank document", (await source()).includes("= Untitled"));
await page.setInputFiles("#open-input", saved);
await page.waitForFunction((b) => document.querySelector("#source")?.value === b, before, { timeout: 30000 }).catch(() => {});
check("reopening the saved pack restores the text", (await source()) === before);

// Source displays LF even for a CRLF file. Compare the download, not the textarea (#60).
const crlf = "// 📚\r\n= Title\r\n\r\nAuthor Name\r\n\r\nBody text.\r\n";
await page.setInputFiles("#open-input", { name: "crlf.typ", mimeType: "text/plain", buffer: Buffer.from(crlf) });
await page.waitForFunction(() => document.querySelector("#source")?.value.includes("Author Name"));
await page.locator("#source").focus();
await page.$eval("#source", (e) => {
  const start = e.value.indexOf("Author Name");
  e.setSelectionRange(start, start + "Author Name".length);
});
await page.keyboard.type("New Author");
[download] = await Promise.all([page.waitForEvent("download"), page.click("#save")]);
const edited = fs.readFileSync(await download.path());
const expected = Buffer.from(crlf.replace("Author Name", "New Author"));
check("Source preserves CRLF outside the edited text", edited.equals(expected),
  `${edited.length} bytes, expected ${expected.length}`);

// --- A standalone import that failed on its very first layout -----------------------------------
// The saved welcome pack still carries example, even after its import was removed above.
const pin = "@preview/example:0.1.0";
const standalone = `#import "${pin}": add\nMy result: #add(5, 6)\n`;
let misses = 0;
await page.route("https://packages.typst.org/preview/example-0.1.0.tar.gz", async (route) => {
  misses++;
  await route.fulfill({ status: 404, headers: { "access-control-allow-origin": "*" } });
});
await page.setInputFiles("#open-input", { name: "result.typ", mimeType: "text/plain", buffer: Buffer.from(standalone) });
await page.waitForSelector(".preview-problem.empty .package-recovery");
st = await statusData();
check("first failure names the pin without claiming stale pages",
  st.pages === "0" && Number(st.errors) > 0 && (await page.textContent(".package-recovery code")) === pin &&
  !(await page.$(".pages.stale, .stale-note, .page")), st.text);
// A failed fetch publishes progress without a new layout attempt.
g = await gen();
const retry = page.getByRole("button", { name: "Retry", exact: true });
await Promise.all([
  page.waitForResponse(r => r.url() === "https://packages.typst.org/preview/example-0.1.0.tar.gz" && r.status() === 404),
  retry.click(),
]);
await retry.waitFor();
check("retry asks for the exact version again without recompiling", misses === 2 && (await source()) === standalone && await gen() === g);
const picker = ".package-picker input";
await page.setInputFiles(picker, "fixtures/book.typk");
await page.waitForSelector(".package-error");
check("a pack without the pin leaves the source alone", (await page.textContent(".package-error")).includes(pin) && (await source()) === standalone);
await page.setInputFiles(picker, saved);
await page.waitForFunction(() => document.querySelector("#status")?.dataset.errors === "0");
check("supplying the package renders the original document and marks it edited",
  (await source()) === standalone && await page.isVisible(".page img") && await page.isVisible("#doc-state.edited"));
await page.click("#save");
await page.waitForSelector("#keep-packages");
check("Save offers to keep the package or save source only", await page.isVisible("#source-only"));
[download] = await Promise.all([page.waitForEvent("download"), page.click("#keep-packages")]);
await download.saveAs("test-results/result.typk");
await page.click("#new");
await page.waitForFunction(() => document.querySelector("#source")?.value.includes("Untitled"));
await page.setInputFiles("#open-input", "test-results/result.typk");
await page.waitForFunction((text) => document.querySelector("#source")?.value === text && document.querySelector("#status")?.dataset.errors === "0", standalone);
check("the recovered pack reopens offline with the same pin and name", download.suggestedFilename() === "result.typk" && misses === 2);

// --- Source highlighting must stop above diagnostics (#61) --------------------------------------
const longSource = "```+example```\n" + "// A highlighted comment below the fold\n".repeat(80);
await page.setInputFiles("#open-input", { name: "warnings.typ", mimeType: "text/plain", buffer: Buffer.from(longSource) });
await page.waitForSelector("#source-hl .typ-comment");
const warning = page.locator("#diagnostics li.warning").first();
await warning.locator(".hint").first().waitFor();
// The highlighted copy ignores pointer events, so hit testing alone misses painted text.
const visibleWarning = await warning.screenshot();
check("Source highlighting never paints over the warning or its hints",
  visibleWarning.equals(await warning.screenshot({ style: "#source-hl { visibility: hidden }" })));

// --- Nested template lists ---------------------------------------------------------------------
const report = '#let report(authors: (), abreviaciones: (), body) = body\n' +
  '#show: report.with(authors: ((name: "Ann", affiliations: (1,)),), ' +
  'abreviaciones: (("DNA", "Ácido desoxirribonucleico"), ("RNA", "Ácido ribonucleico")))\n\nBody';
await page.setInputFiles("#open-input", { name: "report.typ", mimeType: "text/plain", buffer: Buffer.from(report) });
await page.click("#mode-rich");
check("outer list controls name the author",
  await page.textContent("#field-authors-add") === "Add author" &&
  await page.getAttribute("#field-authors-0-remove", "aria-label") === "Remove author 1");
const affiliations = "#field-authors-0-affiliations";
check("nested list controls and input name the affiliation",
  await page.textContent(`${affiliations}-add`) === "Add affiliation" &&
  await page.getAttribute(`${affiliations}-0-remove`, "aria-label") === "Remove affiliation 1" &&
  await page.getAttribute(`${affiliations}-0`, "aria-label") === "Affiliation 1");
const rows = "#field-abreviaciones";
check("the outer list adds and removes whole rows",
  await page.textContent(`${rows}-add`) === "Add row" &&
  await page.getAttribute(`${rows}-0-remove`, "aria-label") === "Remove row 1");
check("tuple controls and inputs name positional values",
  await page.textContent(`${rows}-0-add`) === "Add value" &&
  await page.getAttribute(`${rows}-0-1-remove`, "aria-label") === "Remove value 2" &&
  await page.getAttribute(`${rows}-0-1`, "aria-label") === "Value 2");
await page.click("#mode-source");

// --- Missing fonts -----------------------------------------------------------------------------
// Withhold one of the bundled families in a separate tab, then supply it from the same
// offline assets. The name on the file deliberately disagrees with the font inside.
const fonts = await context.newPage();
const fontDir = "../crates/dioxus/assets/fonts";
const serif = `${fontDir}/LibertinusSerif-Regular.otf`;
// The SPA fallback also returns 200. Follow the actual hashed links and check bytes.
for (const [title, file] of [
  ["Editor font licenses", "Font-Licenses.txt"],
  ["NewCM10-Regular source", "NewCM10-Regular.sfd.xz"],
  ["Noto Emoji", "NotoEmoji-OFL.txt"],
]) {
  const url = await page.locator(`head link[title^="${title}"]`).first().evaluate((link) => link.href);
  const local = new URL(url).origin === new URL(base).origin;
  check(`local ${file} is available`, local && (await (await context.request.get(url)).body()).equals(fs.readFileSync(`${fontDir}/${file}`)));
}
await fonts.route("**/NewCM10-Regular*.otf", (route) => route.fulfill({ status: 404 }));
await fonts.goto(base);
await fonts.locator('[role="alert"]').filter({ hasText: /NewCM10-Regular.*404/ }).waitFor();
check("a missing required font identifies its URL and stops opening", !(await fonts.locator("#status[data-pages]").count()));
await fonts.unroute("**/NewCM10-Regular*.otf");
await fonts.route("**/DejaVuSansMono*.ttf", (route) =>
  route.request().resourceType() === "fetch" ? route.fulfill({ path: serif }) : route.continue());
await fonts.route("**/NotoEmoji*.ttf", (route) => route.abort());
await fonts.goto(base);
await fonts.waitForSelector("#status[data-pages]", { timeout: 120000 });
const title = '#let report(title: "", body) = body\n#show: report.with(title: "Title")\n\n' +
  '#text(font: "DejaVu Sans Mono")[Title]\n#text(font: "DEJAVU SANS MONO")[Subtitle]\n#text(font: "Adwaita Mono")[Body]';
await fonts.setInputFiles("#open-input", { name: "title.typ", mimeType: "text/plain", buffer: Buffer.from(title) });
const mono = fonts.getByLabel("Add font for dejavu sans mono");
const image = () => fonts.locator(".page > img").getAttribute("src");
// The browser already knows DejaVu Sans Mono by name. Check the project's private face
// and its position in each editing stack, including the text actually painted in Source.
const editingFallback = () => fonts.evaluate(async () => {
  const faces = [...document.fonts].filter((f) => f.family.startsWith("te-project-"));
  if (faces.length !== 1) return false;
  const face = await faces[0].loaded;
  const stack = (selector) => getComputedStyle(document.querySelector(selector)).fontFamily;
  const uses = (selector, first) => {
    const [primary, fallback] = stack(selector).replaceAll('"', "").split(", ");
    return primary === first && fallback === face.family;
  };
  return uses("#rich", "Libertinus Serif") && uses("#field-title", "Geist") &&
    uses("#source", "DejaVu Sans Mono") && stack("#source") === stack("#source-hl code");
});
await mono.waitFor();
const fallback = await image();
check("repeated missing families offer one picker each",
  await fonts.locator("#diagnostics li.warning").count() === 3 && await fonts.locator(".font-picker").count() === 2);
await mono.setInputFiles({ name: "DejaVuSansMono.ttf", mimeType: "font/ttf", buffer: fs.readFileSync(serif) });
await fonts.waitForSelector(".font-error");
check("a misleading filename cannot change the layout or mark it edited",
  /dejavu sans mono/i.test(await fonts.textContent(".font-error")) && await image() === fallback && !(await fonts.isVisible("#doc-state.edited")));
await mono.setInputFiles({ name: "local.ttf", mimeType: "font/ttf", buffer: fs.readFileSync(`${fontDir}/DejaVuSansMono.ttf`) });
await mono.waitFor({ state: "detached" });
const restored = await image();
check("adding a font updates the page, keeps the source and leaves unrelated warnings",
  restored !== fallback && await fonts.inputValue("#source") === title && await fonts.isVisible("#doc-state.edited") &&
  await fonts.locator("#diagnostics li").count() === 1 && /adwaita mono/i.test(await fonts.textContent("#diagnostics")));
check("the supplied font backs up Visual, fields and both Source layers", await editingFallback());
await fonts.click("#save");
await fonts.waitForSelector("#keep-packages");
check("Save offers to keep local fonts or save source only",
  /local fonts/.test(await fonts.textContent(".notice.ask")) && await fonts.isVisible("#source-only"));
[download] = await Promise.all([fonts.waitForEvent("download"), fonts.click("#keep-packages")]);
await download.saveAs("test-results/title.typk");
await fonts.click("#new");
await fonts.waitForFunction(() => document.querySelector("#source")?.value.includes("Untitled"));
check("switching projects releases the editing font",
  await fonts.evaluate(() => ![...document.fonts].some((f) => f.family.startsWith("te-project-")) &&
    !getComputedStyle(document.querySelector("#rich")).fontFamily.includes("te-project-")));
await fonts.setInputFiles("#open-input", "test-results/title.typk");
await fonts.getByLabel("Add font for adwaita mono").waitFor();
check("the pack reproduces the layout without the local file",
  await fonts.inputValue("#source") === title && await image() === restored && !(await mono.count()));
check("reopening the pack restores the editing fallback offline", await editingFallback());

// MinimalBC uses generated emoji. With the optional asset unavailable, the same
// source should render identically once a supporting font is supplied (#40).
const symbols = "#emoji.phone #emoji.email #emoji.globe.meridian";
for (const tab of [page, fonts]) {
  await tab.setInputFiles("#open-input", { name: "contact.typ", mimeType: "text/plain", buffer: Buffer.from(symbols) });
  await tab.waitForFunction((text) => document.querySelector("#source")?.value === text &&
    document.querySelector("#status")?.dataset.pages === "1", symbols);
}
const contact = await page.locator(".page > img").getAttribute("src");
const phone = fonts.getByLabel("Add font for 📱 (U+1F4F1)");
await phone.waitFor();
check("without the fallback each missing symbol has an actionable warning",
  await fonts.locator(".font-picker").count() === 3 && await image() !== contact);
await phone.setInputFiles(`${fontDir}/NotoEmoji.ttf`);
await phone.waitFor({ state: "detached" });
check("the supplied font and default fallback render identical symbols",
  await image() === contact && !(await fonts.locator(".font-picker").count()) && !(await page.locator(".font-picker").count()));
await fonts.close();

// --- A multi-file pack ----------------------------------------------------------------------
await page.setInputFiles("#open-input", "fixtures/book.typk");
await page.waitForFunction(() => document.querySelector("#source")?.value.includes("The Book"), null, { timeout: 30000 });
await page.waitForFunction(() => document.querySelector("#status")?.dataset.errors === "0");
const files = await page.$$eval("#file option", (o) => o.map((x) => x.value));
check("the pack's files are listed", files.includes("chapter.typ") && files.includes("main.typ"), files.join(","));
check("the switcher shows the entrypoint even when a chapter sorts first", await page.inputValue("#file") === "main.typ");
// Click on the chapter text on the page: the editor switches to chapter.typ.
await page.selectOption("#file", "chapter.typ");
await page.waitForFunction(() => document.querySelector("#source")?.value.includes("Chapter One"));
check("the switcher shows the open chapter", await page.inputValue("#file") === "chapter.typ");
await setCursor("body text", 2);
await page.keyboard.press("ArrowRight");
await page.waitForSelector("#marker");
await page.evaluate(() => document.getAnimations().forEach((a) => a.finish()));
const cm = await (await page.$("#marker")).boundingBox();
await page.selectOption("#file", "main.typ");
await page.waitForFunction(() => document.querySelector("#source")?.value.includes("The Book"));
check("the switcher follows the return to main", await page.inputValue("#file") === "main.typ");
await page.mouse.click(cm.x + cm.width / 2 + 2, cm.y + cm.height * 0.78 - 5);
await page.waitForFunction(() => document.querySelector("#source")?.value.includes("Chapter One"), null, { timeout: 5000 }).catch(() => {});
check("clicking included content opens its file", await page.inputValue("#file") === "chapter.typ" && (await source()).includes("Chapter One"));
g = await gen();
await setCursor("Chapter body");
await page.keyboard.type("The ");
await waitGen(g);
check("editing the included file updates the pages", (await source()).includes("The Chapter body"));
await page.screenshot({ path: "test-results/app-book.png" });

// --- Switching views keeps the editing position (#63) -------------------------------------------
const long = "Café paragraph.\n\n".repeat(60) + "Earlier passage.\n\n" +
  "Another paragraph.\n\n".repeat(60) + "Later passage.";
await page.setInputFiles("#open-input", { name: "passages.typ", mimeType: "text/plain", buffer: Buffer.from(long) });
await page.waitForFunction((text) => document.querySelector("#source")?.value === text, long);
await page.click("#mode-rich");
await page.locator("#rich .ln").filter({ hasText: "Later passage." }).click();
await page.keyboard.press("End");
await page.waitForSelector("#marker");
await page.click("#mode-source");
const inSource = await page.waitForFunction(() => {
  const t = document.querySelector("#source");
  return document.activeElement === t && t.selectionStart === t.value.length && t.scrollTop > 0;
}, null, { timeout: 3000 }).catch(() => null);
check("Source focuses and scrolls to the Visual caret", !!inSource && await source() === long);

await setCursor("Earlier passage.");
await page.keyboard.press("ArrowRight");
await page.click("#mode-rich");
const inVisual = await page.waitForFunction(() => {
  const root = document.querySelector("#rich");
  const s = getSelection();
  if (document.activeElement !== root || s.focusNode?.textContent !== "Earlier passage." || s.focusOffset !== 1) return false;
  const caret = s.getRangeAt(0).getBoundingClientRect();
  const pane = root.closest(".rich-scroll").getBoundingClientRect();
  return caret.top >= pane.top && caret.bottom <= pane.bottom;
}, null, { timeout: 3000 }).catch(() => null);
check("Visual focuses and scrolls to the new Source caret", !!inVisual);
await page.click("#mode-source");

// --- Large document responsiveness -------------------------------------------------------------
const big = fs.readFileSync("fixtures/big.typ", "utf8");
fs.writeFileSync("test-results/big.typ", big);
await page.setInputFiles("#open-input", "test-results/big.typ");
await page.waitForFunction(() => Number(document.querySelector("#status")?.dataset.pages) > 20, null, { timeout: 60000 });
await setCursor("MIDDLEMARK");
const bigTimes = [];
for (const key of ["a", "b", "c", "d", "e"]) {
  const g = await gen();
  const start = await page.evaluate(() => performance.now());
  await page.keyboard.press(key);
  await waitGen(g);
  bigTimes.push(await page.evaluate((s) => new Promise((r) => requestAnimationFrame(() => r(performance.now() - s))), start));
}
bigTimes.sort((a, b) => a - b);
measure.big_doc_pages = Number((await statusData()).pages);
measure.big_doc_keystroke_ms_median = +bigTimes[2].toFixed(1);
measure.big_doc_compile_ms = Number((await statusData()).compileMs);

// --- Ruler labels at fit width (#59) -----------------------------------------------------------
await page.setViewportSize({ width: 1024, height: 820 });
for (const size of ["width: 41cm, height: 23cm", '"a4"']) {
  await page.click("#mode-source");
  const g = await gen();
  await page.fill("#source", `#set page(${size})\nRuler`);
  await waitGen(g);
  await page.click("#mode-rich");
  // Fit follows the pane resize asynchronously.
  await page.waitForFunction(() => {
    const pane = document.querySelector("#pages").clientWidth;
    const width = document.querySelector("#ruler")?.offsetWidth;
    return width > pane * 0.8 && width <= pane;
  });
  const labels = await page.locator("#ruler").evaluate((ruler) => {
    const bounds = ruler.getBoundingClientRect();
    const nums = [...ruler.querySelectorAll(".ruler-num")].map((n) => n.getBoundingClientRect());
    return {
      count: nums.length,
      gap: Math.min(...nums.slice(1).map((n, i) => n.left - nums[i].right)),
      inset: Math.min(...nums.map((n) => Math.min(n.left - bounds.left, bounds.right - n.right))),
    };
  });
  check(`ruler labels are separated and inside the strip (${size}, ${await page.textContent(".zoom")})`,
    labels.count >= 2 && labels.gap >= 2 && labels.inset >= 0, JSON.stringify(labels));
}

console.log("\nmeasurements:", JSON.stringify(measure));
fs.writeFileSync("test-results/app-measurements.json", JSON.stringify(measure, null, 2));
await browser.close();
server?.kill();
process.exit(failures ? 1 : 0);
