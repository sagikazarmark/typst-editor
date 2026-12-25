// The app's page-wide keys and the window. Loaded once through `document::eval`, on the web and
// the desktop:
//  - Ctrl+S saves and Ctrl+O opens (the editor's own shortcuts are the editor's);
//  - warns before the page is closed with unsaved changes (`window.__dirty`, kept by Rust);
//  - reports the window's width (the splitter shares it out).

window.addEventListener("beforeunload", (e) => {
  if (window.__dirty) {
    e.preventDefault();
    e.returnValue = "";
  }
});

document.addEventListener("keydown", (e) => {
  if (e.isComposing || !(e.ctrlKey || e.metaKey) || e.altKey || e.shiftKey) return;
  const k = { s: "save", o: "open" }[e.key.toLowerCase()];
  if (!k) return;
  e.preventDefault();
  dioxus.send({ t: "key", k });
});

let lastView = -1;
setInterval(() => {
  if (window.innerWidth !== lastView) {
    lastView = window.innerWidth;
    dioxus.send({ t: "window", w: lastView });
  }
}, 200);

// Keep the eval (and its channel) alive.
await new Promise(() => {});
