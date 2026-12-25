// An editor's page-wide listeners. Loaded once per editor through `document::eval`, after
// `const IDS = {pages, source, gutter, prefix}` (its element ids, and their prefix):
//  - closes its popovers on a click elsewhere and on Escape, and keeps them in the window;
//  - keeps a host form from submitting on Enter in one of its fields;
//  - scrolls the source's line numbers with the source;
//  - reports its pages pane's width (the pages fit to it).

const controller = new AbortController();
const { signal } = controller;
const capture = { capture: true, signal };

// A pointerdown outside this editor's menus closes its popover. A menu in another editor's root
// is outside; one in no editor's root (a host's own) is not.
document.addEventListener("pointerdown", (e) => {
  const menu = e.target instanceof Element ? e.target.closest(".menu-anchor") : null;
  const root = menu?.closest("[data-editor]");
  if (!menu || (root && root.dataset.editor !== IDS.prefix)) dioxus.send({ t: "outside" });
}, capture);

// Page mousedown prevents the browser's focus change. Release the old typing target
// immediately, before the asynchronous lookup can either focus a new one or miss.
document.addEventListener("mousedown", (e) => {
  const page = e.target instanceof Element ? e.target.closest(".page") : null;
  if (page?.parentElement?.id !== IDS.pages) return;
  page.focus({ preventScroll: true });
  const sel = document.getSelection();
  if (page.closest("[data-editor]")?.contains(sel.anchorNode)) sel.removeAllRanges();
}, capture);

document.addEventListener("keydown", (e) => {
  if (!e.isComposing && e.key === "Escape") dioxus.send({ t: "escape" });
  // Typing after a missed click shouldn't scroll the target out of sight.
  if (e.key === " " && e.target.parentElement?.id === IDS.pages && e.target.matches(".page")) e.preventDefault();
}, { signal });

// In a host's form, Enter in one of the editor's fields (a margin, a link) is not the host's
// submit: drop the submission it sets off before the form (or Dioxus) sees it. (A click on the
// host's submit button goes through: Safari does not focus buttons, so the focus cannot tell.)
let enterInField = false;
document.addEventListener("keydown", (e) => {
  if (e.key !== "Enter" || !(e.target instanceof HTMLInputElement)) return;
  if (e.target.closest("[data-editor]")?.dataset.editor !== IDS.prefix) return;
  enterInField = true;
  setTimeout(() => (enterInField = false));
}, capture);
document.addEventListener("submit", (e) => {
  if (enterInField) {
    e.preventDefault();
    e.stopImmediatePropagation();
  }
}, capture);

// A popover that would run past the right of what shows it (the window, or a host's panel that
// clips what overflows it) opens leftwards, from its button's right; one that fits neither way
// moves left until it fits, and one wider than that room narrows to it.
function shownX(el) {
  let [left, right] = [0, window.innerWidth];
  for (let a = el.parentElement; a && a !== document.documentElement; a = a.parentElement) {
    if (getComputedStyle(a).overflowX === "visible") continue;
    const r = a.getBoundingClientRect();
    [left, right] = [Math.max(left, r.left), Math.min(right, r.right)];
  }
  return [left + 8, right - 8];
}
const popovers = new MutationObserver((records) => {
  for (const r of records) for (const n of r.addedNodes) {
    if (!(n instanceof Element)) continue;
    for (const p of n.matches(".popover") ? [n] : n.querySelectorAll(".popover")) {
      if (p.matches(".dialog") || p.closest("[data-editor]")?.dataset.editor !== IDS.prefix) continue;
      const [left, right] = shownX(p);
      if (p.getBoundingClientRect().right <= right) continue;
      if (p.offsetWidth > right - left) p.style.maxWidth = `${right - left}px`;
      const anchor = p.parentElement.getBoundingClientRect(), width = p.getBoundingClientRect().width;
      if (anchor.left + width <= right) continue;
      if (anchor.right - width >= left) {
        p.style.left = "auto";
        p.style.right = "0";
      } else {
        p.style.left = `${Math.max(left, right - width) - anchor.left}px`;
        p.style.right = "auto";
      }
    }
  }
});
popovers.observe(document.body, { childList: true, subtree: true });

// The source's gutter and its highlighted copy follow the textarea. The copy keeps clear of the
// textarea's scrollbars, so that its lines wrap at the same width.
function followSource() {
  const t = document.getElementById(IDS.source);
  if (!t) return;
  const g = document.getElementById(IDS.gutter);
  if (g) g.scrollTop = t.scrollTop;
  const h = document.getElementById(IDS.sourceHl);
  if (!h) return;
  h.style.right = `${t.offsetWidth - t.clientWidth}px`;
  h.style.bottom = `${t.offsetHeight - t.clientHeight}px`;
  h.scrollTop = t.scrollTop;
  h.scrollLeft = t.scrollLeft;
}
document.addEventListener("scroll", (e) => {
  if (e.target instanceof Element && e.target.id === IDS.source) followSource();
  if (e.target instanceof Element && e.target.id === IDS.pages) cancelFitAnchor();
}, capture);
document.addEventListener("input", (e) => {
  if (e.target instanceof Element && e.target.id === IDS.source) followSource();
}, capture);
window.addEventListener("resize", followSource, { signal });

// Fitting changes the height of every page above the marker. Keep its place in this
// pane only if it was in view and the reader hasn't scrolled away in the meantime.
let fitAnchor;
function cancelFitAnchor() {
  fitAnchor?.disconnect();
  fitAnchor = null;
}
function anchorForFit(pages) {
  cancelFitAnchor();
  if (!pages?.dataset.fitZoom) return;
  const marker = pages.querySelector(".marker");
  if (!marker) return;
  const pane = pages.getBoundingClientRect(), before = marker.getBoundingClientRect();
  const top = pages.querySelector(".ruler")?.getBoundingClientRect().bottom ?? pane.top;
  if (before.bottom <= top || before.top >= pane.bottom) return;
  const y = Math.max(before.top, top) - pane.top;

  // The fitted zoom changes in the same render as the page sizes. Manual zoom removes it.
  fitAnchor = new MutationObserver(() => {
    cancelFitAnchor();
    if (!pages.dataset.fitZoom || !pages.contains(marker)) return;
    const after = marker.getBoundingClientRect();
    const target = Math.min(y, pages.clientHeight - after.height);
    pages.scrollTop += after.top - pages.getBoundingClientRect().top - target;
  });
  fitAnchor.observe(pages, { attributeFilter: ["data-fit-zoom"] });
}

let lastPane = -1;
const timer = setInterval(() => {
  // (Also what scrolls no scroll event reports: the source view shown again, a scrollbar that came
  // with new text.)
  followSource();
  const pages = document.getElementById(IDS.pages);
  const w = pages?.clientWidth ?? 0;
  if (w !== lastPane) {
    lastPane = w;
    anchorForFit(pages);
    dioxus.send({ t: "pane", w });
  }
}, 200);

// The workspace can outlive every editor. Release listeners as well as the channel.
const editors = window.__typstEditorUi ??= new Map();
editors.get(IDS.prefix)?.();
await new Promise((resolve) => {
  editors.set(IDS.prefix, () => {
    editors.delete(IDS.prefix);
    controller.abort();
    clearInterval(timer);
    cancelFitAnchor();
    popovers.disconnect();
    resolve();
  });
});
