// Rich-text editing shim. Loaded once per editor through `document::eval`, after
// `const ROOT_ID = "..."` (its root element's id); runs on web and desktop alike.
//
// Rust owns the document: the model's lines, rendered as the children of #rich. This script:
//  1. cancels `beforeinput` for the input types Rust handles and forwards them with model
//     positions ([line, offset]; an atom counts as one character, an atom line as none);
//  2. leaves IME composition to the browser (see the IME session below);
//  3. mirrors `selectionchange` into the model;
//  4. after each Rust render (the root's `data-ver` changes) restores the DOM selection from
//     the root's `data-sel`;
//  5. reports DOM mutations it did not expect, so Rust rebuilds those lines;
//  6. copies, cuts and pastes formatted text (see Clipboard below).

const root = document.getElementById(ROOT_ID);
if (!root) return;

const HANDLED = new Set([
  "insertText", "insertReplacementText", "insertParagraph", "insertLineBreak",
  "insertFromPaste", "insertFromDrop", "insertFromYank",
  "deleteContentBackward", "deleteContentForward", "deleteWordBackward", "deleteWordForward",
  "deleteSoftLineBackward", "deleteSoftLineForward", "deleteHardLineBackward", "deleteHardLineForward",
  "deleteByCut", "deleteByDrag", "deleteContent",
  "historyUndo", "historyRedo", "formatBold", "formatItalic", "formatUnderline",
]);

let seq = Number(root.dataset.seq); // resume at the editor's last render after remount
let ack = seq;
let composing = null; // {from, to} while an IME composition runs
let lastSel = ""; // last selection sent to / restored from Rust, as "l,o,l,o"
const state = { foreign: 0, unhandled: {} };
// Test hooks, by root id (`window.__rich`: the editor whose root is `#rich`).
(window.__richEditors ??= {})[ROOT_ID] = state;
if (ROOT_ID === "rich") window.__rich = state;

// The webview can deliver an old buffer's input after a file/project switch.
const send = (msg) => dioxus.send([Number(root.dataset.loaded), msg]);
const cpLen = (s) => { let n = 0; for (const _ of s) n++; return n; };
const isAtom = (n) => n.nodeType === 1 && n.hasAttribute("data-atom");
const isAtomLine = (line) => line.getAttribute("contenteditable") === "false";
const pending = () => ack < seq;

// The line elements, in order: a table's cells nest theirs in grid wrappers.
const lines = () => root.querySelectorAll("[data-len]");
const indexOf = (line) => Array.prototype.indexOf.call(lines(), line);

function lineOf(node) {
  const el = node && (node.nodeType === 1 ? node : node.parentElement);
  const line = el && el.closest("[data-len]");
  return line && root.contains(line) ? line : null;
}

function atomAround(node, line) {
  for (let n = node; n && n !== line; n = n.parentNode) if (isAtom(n)) return n;
  return null;
}

// Characters from the start of `line` up to the DOM point (node, off).
function countTo(line, node, off) {
  if (isAtomLine(line)) return 0;
  const r = document.createRange();
  r.setStart(line, 0);
  const atom = atomAround(node, line);
  if (atom) r.setEndAfter(atom); // inside an atom: after it
  else r.setEnd(node, off);
  let n = 0;
  const walk = (el) => {
    for (const c of el.childNodes) {
      if (c.nodeType === 3) n += cpLen(c.data);
      else if (c.nodeType === 1) isAtom(c) ? (n += 1) : walk(c);
    }
  };
  walk(r.cloneContents());
  return n;
}

// DOM (node, offset) -> [line, offset]
function toModel(node, off) {
  if (!root.contains(node)) return null;
  const all = lines();
  if (!all.length) return [0, 0];
  const line = lineOf(node);
  if (line) return [indexOf(line), countTo(line, node, off)];
  // Between lines (the root, a grid or a cell): the start of the next line, or the end of the last.
  // (WebKit can leave the selection at an offset past the children a render removed.)
  const at = document.createRange();
  at.setStart(node, Math.min(off, node.nodeType === Node.TEXT_NODE ? node.length : node.childNodes.length));
  for (let i = 0; i < all.length; i++) if (at.comparePoint(all[i], 0) >= 0) return [i, 0];
  return [all.length - 1, Number(all[all.length - 1].dataset.len || 0)];
}

// [line, offset] -> DOM (node, offset)
function toDom([l, o]) {
  const all = lines();
  const line = all[Math.min(l, all.length - 1)];
  if (!line) return [root, 0];
  if (isAtomLine(line)) return [line.parentNode, Array.prototype.indexOf.call(line.parentNode.childNodes, line)];
  let found = null;
  const walk = (el) => {
    for (let i = 0; i < el.childNodes.length; i++) {
      const c = el.childNodes[i];
      if (c.nodeType === 3) {
        const n = cpLen(c.data);
        if (o <= n) {
          let u = 0; // code points -> UTF-16 units
          for (const ch of c.data) { if (o-- <= 0) break; u += ch.length; }
          found = [c, u];
          return true;
        }
        o -= n;
      } else if (c.nodeType === 1) {
        if (isAtom(c)) {
          if (o === 0) { found = [el, i]; return true; }
          o -= 1;
        } else if (walk(c)) return true;
      }
    }
    return false;
  };
  if (walk(line)) return found;
  const n = line.childNodes.length;
  return [line, line.lastChild && line.lastChild.nodeName === "BR" ? n - 1 : n];
}

function domSel() {
  const s = document.getSelection();
  if (!s.rangeCount || !root.contains(s.anchorNode)) return null;
  const a = toModel(s.anchorNode, s.anchorOffset);
  const h = toModel(s.focusNode, s.focusOffset);
  return a && h ? [a, h] : null;
}

function setDomSel(a, h) {
  const [an, ao] = toDom(a);
  const [hn, ho] = toDom(h);
  const s = document.getSelection();
  if (!(s.anchorNode === an && s.anchorOffset === ao && s.focusNode === hn && s.focusOffset === ho)) {
    s.setBaseAndExtent(an, ao, hn, ho);
  }
}

function restoreSelection() {
  if (held) return placeHeld();
  const sel = root.dataset.sel.split(",").map(Number);
  setDomSel([sel[0], sel[1]], [sel[2], sel[3]]);
}

// IME session: from compositionstart until the IME has been quiet for IME_IDLE_MS after the
// last compositionend. Some IMEs commit outside composition events (Firefox + ibus-hangul
// commits each finished syllable as a plain insertText and immediately starts the next
// composition); if Rust re-rendered or moved the selection in between, the IME would drop its
// next preedit. So during a session the browser owns the composing line's DOM: plain
// insertText is applied natively and mirrored into the model, Rust keeps that line frozen, and
// rebuilds it once at idle.
const IME_IDLE_MS = 400;
let imeSession = false, imeIdleTimer = null, imeLine = null;
function touchImeSession() {
  imeSession = true;
  clearTimeout(imeIdleTimer);
  if (!composing) imeIdleTimer = setTimeout(endImeSession, IME_IDLE_MS);
}
function endImeSession() {
  clearTimeout(imeIdleTimer);
  if (!imeSession || composing) return; // never while the IME is composing
  imeSession = false;
  imeLine = null;
  observer.takeRecords();
  send({ t: "imeidle" });
}
// The browser owns the IME line only while Rust renders it frozen (`data-ime`).
const imeOwned = () => imeSession && root.dataset.ime === "true";

// Atom lines (a figure, a code block) have no text for the browser's caret or selection: it
// skips them, and normalizes a caret or selection end placed on one into the nearest text. So a
// model selection with an end on an atom line is the shim's to keep (`held`); the DOM shows what
// it can of it (its text, or a hidden caret beside it), and the shim ignores the DOM selection
// until the next input, click or navigation key it leaves to the browser. A collapsed one is a
// selected atom line: a click on it, or an arrow key onto it, selects it (typing then starts a
// paragraph after it). On an atom line, [i, 0] is the place before it and [i + 1, 0] the place
// after it: a selection from one to the other takes it.
let held = null, current = null; // {a, h}: [line, offset] each
let renderedVer = root.dataset.ver; // the lines version of the last render
const samePos = (p, q) => p[0] === q[0] && p[1] === q[1];
const before = (p, q) => p[0] < q[0] || (p[0] === q[0] && p[1] < q[1]);
const ordered = (a, h) => (before(h, a) ? [h, a] : [a, h]);
const atomAt = (l) => { const el = lines()[l]; return !!el && isAtomLine(el); };
const onAtom = (p) => atomAt(p[0]);
const lineLen = (l) => Number(lines()[l]?.dataset.len || 0);
const visible = (el) => el.getClientRects().length > 0;
function setHeld(sel) {
  held = sel;
  const line = sel && samePos(sel.a, sel.h) ? lines()[sel.a[0]] : null;
  if (sel) root.setAttribute("data-held", "");
  else root.removeAttribute("data-held");
  if (line === current) return;
  current?.removeAttribute("data-current");
  line?.setAttribute("data-current", "");
  current = line;
}

// The next (or previous) visible line after line `l`, in the document's order.
function neighbor(l, back) {
  const all = lines();
  for (let k = back ? l - 1 : l + 1; k >= 0 && k < all.length; k += back ? -1 : 1) {
    if (visible(all[k])) return k;
  }
  return null;
}
// The nearest visible text line from line `l` on (back: before it), not past `limit`.
function textLine(l, back, limit) {
  const all = lines();
  for (let k = l; k >= 0 && k < all.length; k += back ? -1 : 1) {
    if (back ? k < limit : k > limit) return null;
    if (!isAtomLine(all[k]) && visible(all[k])) return k;
  }
  return null;
}

// Show a held selection: its text selected, or a caret beside its head line (hidden: the line
// is what is selected). Keys the shim leaves to the browser then start from there.
function placeHeld() {
  const [a, b] = ordered(held.a, held.h);
  const first = onAtom(a) ? textLine(a[0] + 1, false, b[0]) : a[0];
  const last = onAtom(b) ? textLine(b[0] - 1, true, a[0]) : b[0];
  if (first != null && last != null && (first < last || (first === last && !samePos(a, b)))) {
    const from = first === a[0] ? a : [first, 0];
    const to = last === b[0] ? b : [last, lineLen(last)];
    if (before(from, to)) {
      if (before(held.h, held.a)) setDomSel(to, from);
      else setDomSel(from, to);
      return;
    }
  }
  const h = held.h[0];
  const k = textLine(h - 1, true, 0) ?? textLine(h + 1, false, Infinity);
  if (k == null) return;
  const at = k < h ? [k, lineLen(k)] : [k, 0];
  setDomSel(at, at);
}

// The empty line the caret is on, marked for its hint (what typing there does).
let caretLine = null;
function markCaret() {
  const s = held || document.activeElement !== root ? null : domSel();
  const line = s && samePos(s[0], s[1]) ? lines()[s[0][0]] : null;
  const marked = line?.hasAttribute("data-hint") ? line : null;
  if (marked === caretLine) return;
  caretLine?.removeAttribute("data-caret");
  marked?.setAttribute("data-caret", "");
  caretLine = marked;
}

// Make `sel` the selection: in the DOM if it can show it, else held.
function select(sel) {
  root.focus({ preventScroll: true });
  if (onAtom(sel.a) || onAtom(sel.h)) {
    setHeld(sel);
    placeHeld();
  } else {
    setHeld(null);
    setDomSel(sel.a, sel.h);
  }
  lines()[sel.h[0]]?.scrollIntoView({ block: "nearest" });
  const key = [...sel.a, ...sel.h].join(",");
  lastSel = key;
  send({ t: "select", a: sel.a, h: sel.h });
  paintInline();
  // Rust sends a clip when its selection moves: if it was there already, ask for one.
  if (!currentClip()) send({ t: "clip" });
}

// Geometry. A text line's places on the page: the box of each unit in it (a character, an inline
// atom), in the order of the model's offsets (as countTo counts them), and the row of each place.
// Rows go by where the units are, not by the line's boxes: a chip's box (padded) reaches into the
// row above, and would merge the two. A place is on the row of the unit after it (at a wrap, the
// next row's start, as browsers show the caret), and the line's end on its last unit's.
function layout(line) {
  const boxes = [];
  const walk = (el) => {
    for (const c of el.childNodes) {
      if (c.nodeType === 3) {
        let i = 0;
        for (const ch of c.data) {
          const r = document.createRange();
          r.setStart(c, i);
          r.setEnd(c, i + ch.length);
          boxes.push([...r.getClientRects()].find((b) => b.height) ?? r.getBoundingClientRect());
          i += ch.length;
        }
      } else if (c.nodeType === 1) {
        if (isAtom(c)) boxes.push(c.getBoundingClientRect());
        else walk(c);
      }
    }
  };
  walk(line);
  const unitRow = [];
  let row = -1, bottom = -Infinity;
  for (const b of boxes) {
    if (b.height) {
      // Rows run down the page in the text's order: a unit whose middle is below the row so far
      // starts the next.
      if ((b.top + b.bottom) / 2 > bottom) {
        row++;
        bottom = b.bottom;
      } else bottom = Math.max(bottom, b.bottom);
    }
    unitRow.push(Math.max(row, 0));
  }
  const n = boxes.length;
  const left = line.getBoundingClientRect().left;
  return {
    rows: n ? unitRow[n - 1] + 1 : 1,
    rowOf: (p) => (n ? unitRow[Math.min(p, n - 1)] : 0),
    xOf: (p) => (!n ? left : p < n ? boxes[p].left : boxes[n - 1].right),
    // The place in row `r` nearest column x.
    near(r, x) {
      let best = 0, d = Infinity;
      for (let p = 0; p <= n; p++) {
        if (this.rowOf(p) !== r) continue;
        const e = Math.abs(this.xOf(p) - x);
        if (e < d) [best, d] = [p, e];
      }
      return best;
    },
  };
}
// Up and Down go by the document's structure, as in word processors: within a table cell (or a
// container's content) from line to line; at its edge, to the cell below (or above) in the same
// column; past a table's last (first) row, out of it; into a table, to the cell of its first
// (last) row in the column. Browsers go to what is nearest on the page, which among cells side
// by side is often another column, or the document's end.
const WRAP = ".cell, .hole";
// The cell (or container's content) an element is in, or null.
function wrapperOf(el) {
  const w = el.parentElement?.closest(WRAP);
  return w && root.contains(w) ? w : null;
}
const linesIn = (el) => [...el.querySelectorAll("[data-len]")].filter(visible);
// The visible line after (or before) `el`: a line, or a table's element (after its last line).
function lineBeside(el, down) {
  let line = el;
  if (!el.hasAttribute("data-len")) {
    const ls = el.querySelectorAll("[data-len]");
    if (!ls.length) return null;
    line = down ? ls[ls.length - 1] : ls[0];
  }
  const k = neighbor(indexOf(line), !down);
  return k == null ? null : lines()[k];
}
// Of cells ({c, r}), those of the row nearest down (up), the one nearest column x.
function nearestCell(found, down, x) {
  if (!found.length) return null;
  const edge = down ? Math.min(...found.map((f) => f.r.top)) : Math.max(...found.map((f) => f.r.bottom));
  const row = found.filter((f) => Math.abs((down ? f.r.top : f.r.bottom) - edge) <= 2);
  const dx = (r) => Math.max(0, r.left - x, x - r.right);
  return row.reduce((a, b) => (dx(b.r) < dx(a.r) ? b : a)).c;
}
const cellsBeside = (wrap) => [...wrap.parentElement.children]
  .filter((c) => c !== wrap && c.matches(WRAP) && linesIn(c).length)
  .map((c) => ({ c, r: c.getBoundingClientRect() }));
// Line `l`, reached in the document's order from outside the cells it is in (within `scope`):
// the first (last) line of the cell in the first (last) row nearest column x instead.
function into(l, scope, down, x) {
  let outer = null;
  for (let w = wrapperOf(l); w && w !== scope; w = wrapperOf(w)) outer = w;
  if (!outer) return l;
  const cell = nearestCell([{ c: outer, r: outer.getBoundingClientRect() }, ...cellsBeside(outer)], down, x);
  const ls = linesIn(cell);
  return into(down ? ls[0] : ls[ls.length - 1], cell, down, x);
}
// The line Down (Up) goes to from line `line`, in column x, or null.
function lineBelow(line, down, x) {
  let edge = line, wrap = wrapperOf(line);
  for (;;) {
    const next = lineBeside(edge, down);
    if (!wrap) return next && into(next, null, down, x);
    if (next && wrap.contains(next)) return into(next, wrap, down, x);
    // At the cell's edge: the cell below (above) it.
    const r = wrap.getBoundingClientRect();
    const cell = nearestCell(cellsBeside(wrap).filter((f) => (down ? f.r.top >= r.bottom - 2 : f.r.bottom <= r.top + 2)), down, x);
    if (cell) {
      const ls = linesIn(cell);
      return into(down ? ls[0] : ls[ls.length - 1], cell, down, x);
    }
    // Its table's last (first) row: out of the table.
    edge = wrap.parentElement;
    wrap = wrapperOf(edge);
  }
}
// The place in text line `line` nearest column x, in its last row (up) or first one.
function placeIn(line, x, up) {
  line.scrollIntoView({ block: "nearest" });
  const lay = layout(line);
  return [indexOf(line), lay.near(up ? lay.rows - 1 : 0, x)];
}
// The place in text line `line` nearest (x, y), or null.
function placeAt(line, x, y) {
  const lr = line.getBoundingClientRect();
  x = Math.min(Math.max(x, lr.left + 1), lr.right - 1);
  let node = null, off = 0;
  if (document.caretPositionFromPoint) {
    const p = document.caretPositionFromPoint(x, y);
    if (p) [node, off] = [p.offsetNode, p.offset];
  } else if (document.caretRangeFromPoint) {
    const r = document.caretRangeFromPoint(x, y);
    if (r) [node, off] = [r.startContainer, r.startOffset];
  }
  if (!node || lineOf(node) !== line) return null;
  // On an inline atom: beside it, on the nearer side.
  const atom = atomAround(node, line);
  if (atom) {
    const end = countTo(line, atom, 0);
    const r = atom.getBoundingClientRect();
    return [indexOf(line), x < r.left + r.width / 2 ? end - 1 : end];
  }
  return toModel(node, off);
}

// Arrow keys. The browser moves through text within a line; the shim moves from line to line
// (lineBelow), onto, off and over atom lines and inline atoms, and any selection it holds. `goalX`: the column vertical moves keep.
let goalX = null;
const after = (l) => [Math.min(l + 1, lines().length - 1), 0];
// Left (Right) from `p` over an inline atom (code, a chip, a line break): one step, which the
// shim takes, as browsers skip the places beside one or leave its line (Firefox).
function atomStep(p, back) {
  const line = lines()[p[0]];
  if (!line || isAtomLine(line)) return null;
  for (const a of line.querySelectorAll("[data-atom]")) {
    if (a.parentElement.closest("[data-atom]")) continue;
    const end = countTo(line, a, 0); // the place after it
    if (back ? end === p[1] : end - 1 === p[1]) return [p[0], back ? end - 1 : end];
  }
  return null;
}
// One step of Shift+Left/Right from `p`: a character, or over a line break and an atom line.
function step(p, back) {
  const [l, o] = p;
  if (back) {
    if (o > 0) return [l, o - 1];
    const k = neighbor(l, true);
    if (k == null) return null;
    return atomAt(k) ? [k, 0] : [k, lineLen(k)];
  }
  if (atomAt(l)) return after(l);
  if (o < lineLen(l)) return [l, o + 1];
  const k = neighbor(l, false);
  if (k == null) return null;
  return atomAt(k) ? after(k) : [k, 0];
}
// Home and End on a line with inline atoms (code, chips): to its row's start or end, by the
// line's layout. (Browsers' line-boundary moves can skip a non-editable box, or leave the line.)
function edge(key, shift) {
  if (held) return null;
  const s = domSel();
  if (!s) return null;
  const [a, h] = s;
  const line = lines()[h[0]];
  if (!line || !line.querySelector("[data-atom]")) return null;
  const lay = layout(line);
  const n = lineLen(h[0]);
  const row = lay.rowOf(h[1]);
  let p;
  if (key === "Home") {
    p = 0;
    while (p < n && lay.rowOf(p) < row) p++;
  } else if (row >= lay.rows - 1) {
    p = n;
  } else {
    // Before the last unit of the row (the space it wraps at): its end, not the next row's start.
    p = h[1];
    while (p < n && lay.rowOf(p + 1) === row) p++;
  }
  const at = [h[0], p];
  return { a: shift ? a : at, h: at };
}

// The selection after an arrow key, or null to leave the key to the browser.
function arrow(key, shift) {
  const back = key === "ArrowUp" || key === "ArrowLeft";
  const vertical = key === "ArrowUp" || key === "ArrowDown";
  let cur = held;
  if (!cur) {
    const s = domSel();
    if (!s) return null;
    cur = { a: s[0], h: s[1] };
  }
  const collapsed = samePos(cur.a, cur.h);
  const atomCaret = held && collapsed ? held.a[0] : null;
  const all = lines();
  if (!shift && !collapsed) {
    if (!held) return null; // the browser collapses it
    const [s, t] = ordered(cur.a, cur.h);
    const p = back ? s : t;
    return { a: p, h: p };
  }
  if (!vertical) {
    goalX = null;
    if (atomCaret != null) {
      // Off a selected atom line: onto the line before or after it.
      const k = neighbor(atomCaret, back);
      if (k == null) return cur;
      const p = atomAt(k) ? [k, 0] : back ? [k, lineLen(k)] : [k, 0];
      if (!shift) return { a: p, h: p };
      return back
        ? { a: after(atomCaret), h: atomAt(k) ? [k, 0] : p }
        : { a: [atomCaret, 0], h: atomAt(k) ? after(k) : p };
    }
    const p = cur.h;
    const over = held ? null : atomStep(p, back);
    if (over) return { a: shift ? cur.a : over, h: over };
    if (!shift) {
      // At a line's edge, onto the atom line beside it.
      if (back ? p[1] > 0 : p[1] < lineLen(p[0])) return null;
      const k = neighbor(p[0], back);
      return k != null && atomAt(k) ? { a: [k, 0], h: [k, 0] } : null;
    }
    const n = step(p, back);
    if (!n) return held ? cur : null;
    if (!held && n[0] === p[0]) return null; // within the line: the browser's (graphemes)
    return { a: cur.a, h: n };
  }
  // Up and Down: by the document's structure (lineBelow), keeping the column.
  let from, x;
  if (atomCaret != null) {
    from = all[atomCaret];
    x = goalX ?? from.getBoundingClientRect().left + 1;
  } else if (onAtom(cur.h)) {
    // Before an atom line: Down goes over it, Up to what is before it.
    if (!back) return { a: cur.a, h: after(cur.h[0]) };
    from = all[cur.h[0]];
    x = goalX ?? from.getBoundingClientRect().left + 1;
  } else {
    const line = all[cur.h[0]];
    const lay = layout(line);
    x = goalX ?? lay.xOf(cur.h[1]);
    const row = lay.rowOf(cur.h[1]);
    // To the row above (below) in the line; out of it only from its first (last) row. (Browsers
    // can leave the line instead, when the row has only inline atoms where the caret would go.)
    if (back ? row > 0 : row < lay.rows - 1) {
      goalX = x;
      const p = [cur.h[0], lay.near(back ? row - 1 : row + 1, x)];
      return { a: shift ? cur.a : p, h: p };
    }
    from = line;
  }
  const target = lineBelow(from, !back, x);
  if (!target) return atomCaret != null || held ? cur : null;
  const k = indexOf(target);
  if (!isAtomLine(target)) {
    goalX = x;
    const p = placeIn(target, x, back);
    if (!shift) return { a: p, h: p };
    return { a: atomCaret != null ? (back ? after(atomCaret) : [atomCaret, 0]) : cur.a, h: p };
  }
  goalX = x;
  if (!shift) return { a: [k, 0], h: [k, 0] };
  const anchor = atomCaret != null ? (back ? after(atomCaret) : [atomCaret, 0]) : cur.a;
  return { a: anchor, h: back ? [k, 0] : after(k) };
}

root.addEventListener("mousedown", (e) => {
  goalX = null;
  // A container's code argument is no line: a click on it leaves the caret where it is.
  if (e.target.closest?.(".arg")) { e.preventDefault(); return; }
  // A click from outside the editor: drop the selection left in it. A render while it was not
  // focused can leave that on the editor's element itself, where Chromium keeps it instead of
  // placing the caret at the click.
  if (document.activeElement !== root && e.button === 0 && !e.shiftKey) document.getSelection().removeAllRanges();
  const line = lineOf(e.target);
  if (!line || !isAtomLine(line) || e.button !== 0) {
    // Shift+click with a held selection: from its anchor.
    if (held && line && e.button === 0 && e.shiftKey && !composing) {
      e.preventDefault();
      const h = placeAt(line, e.clientX, e.clientY);
      if (h) {
        select({ a: held.a, h });
        return;
      }
    }
    if (held) setHeld(null);
    // A click on an inline atom (code, a chip, a line break) puts the caret beside it: before it
    // on its left half, after it on its right. Browsers place no caret in it themselves, and
    // put one far away instead (the document's first text, or its start).
    const atom = line && e.button === 0 && !composing && atomAround(e.target, line);
    if (atom) {
      e.preventDefault();
      const r = atom.getBoundingClientRect();
      const end = countTo(line, atom, 0);
      const [n, o] = toDom([indexOf(line), e.clientX < r.left + r.width / 2 ? end - 1 : end]);
      root.focus({ preventScroll: true });
      const s = document.getSelection();
      if (e.shiftKey && s.rangeCount && root.contains(s.anchorNode)) s.setBaseAndExtent(s.anchorNode, s.anchorOffset, n, o);
      else s.setBaseAndExtent(n, o, n, o);
    }
    return;
  }
  e.preventDefault();
  const i = indexOf(line);
  // Shift+click: from the selection's anchor to (and with) this line.
  const anchor = e.shiftKey && (held ? held.a : (domSel() ?? [])[0]);
  if (anchor && !samePos(anchor, [i, 0])) {
    select({ a: anchor, h: before([i, 0], anchor) ? [i, 0] : after(i) });
    return;
  }
  select({ a: [i, 0], h: [i, 0] });
});
const NAVIGATION = new Set(["ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown", "Home", "End", "PageUp", "PageDown"]);
root.addEventListener("keydown", (e) => {
  if (composing || e.isComposing) return;
  if (e.key !== "ArrowUp" && e.key !== "ArrowDown") goalX = null;
  if (NAVIGATION.has(e.key)) {
    const plain = !e.ctrlKey && !e.metaKey && !e.altKey;
    const next = !plain || pending() ? null
      : e.key.startsWith("Arrow") ? arrow(e.key, e.shiftKey)
      : e.key === "Home" || e.key === "End" ? edge(e.key, e.shiftKey)
      : null;
    if (next) {
      e.preventDefault();
      select(next);
    } else if (held && plain && (e.key === "Home" || e.key === "End") && onAtom(held.h)) {
      // An atom line is one place: its start and its end are where the caret is. (The browser's
      // caret is on a text line near it, where its move would go.)
      e.preventDefault();
      if (!e.shiftKey && !samePos(held.a, held.h)) select({ a: held.h, h: held.h });
    } else if (held) {
      // The browser's move, from where the DOM shows the selection.
      setHeld(null);
    }
    return;
  }
  if (!held) return;
  // Select all: the browser's.
  if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "a") setHeld(null);
  // Backspace and Delete remove the held selection (a selected atom line). The browser's caret
  // is beside it, where it may see nothing to delete and send no input.
  else if (e.key === "Backspace" || e.key === "Delete") {
    e.preventDefault();
    if (imeSession) endImeSession();
    const { a, h } = held;
    setHeld(null);
    const it = e.key === "Backspace" ? "deleteContentBackward" : "deleteContentForward";
    send({ t: "input", seq: ++seq, it, data: null, from: a, to: h, native: false });
  }
}, true);

// What a selection shows besides its text. Inline atoms (code, chips) in it: the browser paints
// no selection on them (they are not selectable).
let inlinePainted = [];
function paintInline() {
  for (const el of inlinePainted) el.removeAttribute("data-sel");
  inlinePainted = [];
  const s = document.getSelection();
  if (!s.rangeCount || s.isCollapsed || !root.contains(s.anchorNode)) return;
  const r = s.getRangeAt(0);
  const all = lines();
  const a = lineOf(r.startContainer), b = lineOf(r.endContainer);
  const from = a ? indexOf(a) : 0, to = b ? indexOf(b) : all.length - 1;
  for (let l = from; l <= to; l++) {
    for (const el of all[l]?.querySelectorAll("[data-atom]") ?? []) {
      if (r.intersectsNode(el)) {
        el.setAttribute("data-sel", "");
        inlinePainted.push(el);
      }
    }
  }
}
// The lines a selection takes whole that are not text (atom lines, a container with its cells),
// from Rust with the clip: shown as selected, so the view shows what copy and cut take.
let takenPainted = [];
function paintTaken() {
  for (const el of takenPainted) el.removeAttribute("data-taken");
  takenPainted = [];
  const c = currentClip();
  if (!c || !c.taken || !c.taken.length) return;
  const all = [...lines()];
  const index = new Map(all.map((el, i) => [el, i]));
  for (const [f, l] of c.taken) {
    const first = all[f], next = all[l + 1];
    if (!first) continue;
    // Its lines, and the wrappers among them (a grid, its cells, a hole and its label).
    for (const el of root.querySelectorAll("[data-len], .table-grid, .hole, .cell")) {
      const i = index.get(el);
      const inside = i != null
        ? i >= f && i <= l
        : el !== first && !el.contains(first) && (first.compareDocumentPosition(el) & Node.DOCUMENT_POSITION_FOLLOWING)
          && (!next || (!el.contains(next) && (el.compareDocumentPosition(next) & Node.DOCUMENT_POSITION_FOLLOWING)));
      if (!inside || el.parentElement?.closest("[data-taken]")) continue;
      el.setAttribute("data-taken", "");
      takenPainted.push(el);
    }
  }
}

// Shortcuts Rust handles (the browser's own would edit the DOM).
const KEYS = { b: "bold", i: "italic", u: "underline", y: "redo" };
// Tab nests list items (Shift+Tab lifts them) or moves between table cells.
let tabSeq = null;
root.addEventListener("keydown", (e) => {
  if (e.key !== "Tab" || composing || e.isComposing || e.ctrlKey || e.metaKey || e.altKey) return;
  e.preventDefault();
  if (imeSession) endImeSession();
  tabSeq = ++seq;
  send({ t: "key", seq, k: e.shiftKey ? "outdent" : "indent" });
}, true);

// The shortcuts in KEYS, undo, and Ctrl+K for a link, Ctrl+Alt+0..6 for a paragraph or a
// heading, Ctrl+Shift+7/8 for lists.
root.addEventListener("keydown", (e) => {
  if (composing || e.isComposing || !(e.ctrlKey || e.metaKey)) return;
  const k = e.key.toLowerCase();
  let key = null;
  if (e.altKey) key = /^Digit[0-6]$/.test(e.code) ? "style" + e.code.slice(5) : null;
  else if (e.shiftKey && e.code === "Digit7") key = "numbered";
  else if (e.shiftKey && e.code === "Digit8") key = "bullet";
  else if (k === "z") key = e.shiftKey ? "redo" : "undo";
  else if (k === "k" && !e.shiftKey) key = "link";
  else key = KEYS[k];
  if (!key) return;
  e.preventDefault();
  if (imeSession) endImeSession();
  send({ t: "key", seq: ++seq, k: key });
}, true);

root.addEventListener("beforeinput", (e) => {
  if (composing || e.isComposing || e.inputType.includes("Composition")) return; // the browser owns IME
  let from = null, to = null;
  goalX = null;
  if (held) {
    ({ a: from, h: to } = held);
    setHeld(null);
  } else if (!pending()) {
    // (While a previous input is unrendered, the DOM selection is stale: Rust uses its own.)
    // A deletion at a caret goes as the caret: Rust knows what one character (a word, an atom,
    // the atom line before it) is. The browser's own range for it can reach into a table's
    // cells, or past an atom.
    const s = domSel();
    const caretDelete = e.inputType.startsWith("delete") && e.inputType !== "deleteByCut"
      && e.inputType !== "deleteByDrag" && s && s[0][0] === s[1][0] && s[0][1] === s[1][1];
    const ranges = !caretDelete && e.getTargetRanges ? e.getTargetRanges() : [];
    if (ranges.length) {
      from = toModel(ranges[0].startContainer, ranges[0].startOffset);
      to = toModel(ranges[0].endContainer, ranges[0].endOffset);
    } else if (s) {
      [from, to] = s;
    }
  }
  let data = e.data;
  if (data == null && e.dataTransfer) data = e.dataTransfer.getData("text/plain");
  const collapsed = !from || (from[0] === to[0] && from[1] === to[1]);
  // A click or navigation can move the caret off the frozen line before idle.
  const native = !!(imeOwned() && imeLine && lineOf(document.getSelection().focusNode) === imeLine
    && e.inputType === "insertText" && collapsed && data && !data.includes("\n"));
  if (native) {
    touchImeSession(); // the browser inserts; Rust mirrors it into the model
  } else {
    if (imeSession) endImeSession(); // structural input: hand the line back to Rust first
    e.preventDefault();
  }
  if (!HANDLED.has(e.inputType)) {
    state.unhandled[e.inputType] = (state.unhandled[e.inputType] || 0) + 1;
    return;
  }
  send({ t: "input", seq: ++seq, it: e.inputType, data: data ?? null, from, to, native });
});

root.addEventListener("compositionstart", () => {
  const s = held ? [held.a, held.h] : pending() ? null : domSel();
  imeLine = lineOf(document.getSelection().focusNode);
  setHeld(null);
  composing = s ? { from: s[0], to: s[1] } : { from: null, to: null };
  touchImeSession(); // after `composing` is set, so no idle timer runs during composition
  send({ t: "compstart", from: composing.from, to: composing.to });
});

root.addEventListener("compositionend", (e) => {
  const c = composing || { from: null, to: null };
  observer.takeRecords(); // the composition's own DOM changes are expected
  composing = null;
  touchImeSession();
  send({ t: "compose", seq: ++seq, data: e.data || "", from: c.from, to: c.to });
});

function selectionChanged() {
  if (composing || pending()) return;
  // Only the editor's own selection: another input (editing on the page) may have the focus.
  if (document.activeElement !== root) return;
  const s = domSel();
  if (!s) return;
  paintInline();
  markCaret();
  if (held) {
    // The shim holds the selection: the DOM shows what it can of it. A range over a selected
    // atom line's caret (select all, say) is the browser's.
    if (!samePos(held.a, held.h) || samePos(s[0], s[1])) return;
    setHeld(null);
  }
  // A caret: nothing is taken any more.
  if (samePos(s[0], s[1])) paintTaken();
  const key = s.flat().join(",");
  if (key === lastSel) return;
  lastSel = key;
  send({ t: "select", a: s[0], h: s[1] });
}
document.addEventListener("selectionchange", selectionChanged);

const observer = new MutationObserver((records) => {
  if (records.some((r) => r.target === root && r.type === "attributes")) {
    // A Rust render: everything in this batch is Dioxus's.
    const nextAck = Number(root.dataset.seq);
    const answered = nextAck !== ack || root.dataset.ver !== renderedVer;
    const tabFrom = nextAck !== ack && nextAck === tabSeq ? lastSel : null;
    ack = nextAck;
    renderedVer = root.dataset.ver;
    lastSel = root.dataset.sel;
    const [al, ao, hl, ho] = lastSel.split(",").map(Number);
    // An input's answer (or new lines) with an end of the selection on an atom line (Backspace
    // after one selects it, undo puts one back) holds it here too; with the selection elsewhere,
    // it ends such a selection. (Other renders may carry the selection from before a click on
    // an atom line.)
    if (answered) {
      const sel = { a: [al, ao], h: [hl, ho] };
      setHeld(onAtom(sel.a) || onAtom(sel.h) ? sel : null);
    } else if (current && !current.isConnected) {
      setHeld(held); // the selected atom line's element was replaced
    }
    if (records.some((r) => r.attributeName === "data-focus")) {
      // Reveal: focus the editor at the model selection and scroll its line into view.
      root.focus({ preventScroll: true });
      const line = lines()[hl];
      if (line) line.scrollIntoView({ block: "center" });
    }
    // Never move the selection under an active IME.
    if (document.activeElement === root && !composing && !imeOwned()) {
      restoreSelection();
      // Only Tab's own answer, and only if it moved from the selection's first cell to another.
      if (tabFrom && al === hl && ao === ho) {
        const [a, , h] = tabFrom.split(",");
        const all = lines();
        const from = all[Math.min(a, h)]?.closest(".cell");
        const to = all[hl]?.closest(".cell");
        if (from && to && from !== to) to.scrollIntoView({ block: "nearest", inline: "nearest" });
      }
    }
    // Lines changed under a selection (a toolbar command) or a selected atom line: its clip is
    // out of date.
    if ((al !== hl || ao !== ho || held) && (!clip || String(clip.ver) !== root.dataset.ver)) send({ t: "clip" });
    paintInline();
    paintTaken();
    markCaret();
    return;
  }
  if (composing || imeOwned()) return; // the browser owns the IME line; rebuilt at idle
  const changed = new Set();
  for (const r of records) {
    const l = lineOf(r.target);
    if (l) changed.add(indexOf(l));
  }
  state.foreign += records.length;
  if (changed.size) send({ t: "resync", lines: [...changed].filter((l) => l >= 0) });
});
observer.observe(root, { subtree: true, childList: true, characterData: true, attributes: true, attributeFilter: ["data-ver", "data-focus"] });


// Clipboard. Rust sends the clip of each settled selection (Typst source, HTML, plain text),
// because a copy event must write its data before it returns. Copy and cut write it: Typst under
// its own type and inside the HTML, so editors paste it exactly; other apps take the HTML or the
// text. A paste sends Rust that Typst, or the formatted text of another app's HTML (read here);
// plain text goes the browser's way (insertFromPaste). Ctrl+Shift+V pastes plain text.
const TYPST = "application/x-typst";
let clip = null; // {from, to, ver, typst, html, text}
let plainNext = false;

// The clip, if it is of the selection now on the page.
function currentClip() {
  if (!clip || pending() || String(clip.ver) !== root.dataset.ver) return null;
  // A held selection (a selected atom line) copies what it holds (the DOM shows less).
  const s = held ? [held.a, held.h] : domSel();
  if (!s) return null;
  const [a, b] = s[0][0] < s[1][0] || (s[0][0] === s[1][0] && s[0][1] <= s[1][1]) ? s : [s[1], s[0]];
  const same = (p, q) => p[0] === q[0] && p[1] === q[1];
  return same(a, clip.from) && same(b, clip.to) ? clip : null;
}

function writeClip(e) {
  const c = currentClip();
  if (!c || !e.clipboardData) return false;
  e.preventDefault();
  e.clipboardData.setData("text/plain", c.text);
  e.clipboardData.setData("text/html",
    `<meta charset="utf-8"><div data-typst="${encodeURIComponent(c.typst)}">${c.html}</div>`);
  // Keep the standalone Typst trimmed; the HTML tag carries the exact selection.
  try { e.clipboardData.setData(TYPST, c.typst.trim()); } catch { /* the HTML carries it too */ }
  return true;
}

// Where an edit applies: the atom line selected, the DOM selection, or (while an input is
// unrendered) Rust's own.
function editRange() {
  if (held) {
    const { a, h } = held;
    setHeld(null);
    return [a, h];
  }
  return (!pending() && domSel()) || [null, null];
}

root.addEventListener("copy", (e) => { writeClip(e); });
root.addEventListener("cut", (e) => {
  // Without a clip, the browser cuts: its deleteByCut input reaches Rust.
  if (composing || !writeClip(e)) return;
  if (imeSession) endImeSession();
  const [from, to] = editRange();
  send({ t: "input", seq: ++seq, it: "deleteByCut", data: null, from, to, native: false });
});

root.addEventListener("keydown", (e) => {
  plainNext = (e.ctrlKey || e.metaKey) && e.shiftKey && e.key.toLowerCase() === "v";
}, true);

root.addEventListener("paste", (e) => {
  const plain = plainNext;
  plainNext = false;
  const cd = e.clipboardData;
  if (composing || !cd || plain) return;
  const html = cd.getData("text/html");
  let typst = "", blocks = null;
  try { typst = cd.getData(TYPST); } catch { /* not offered */ }
  if (html) {
    const doc = new DOMParser().parseFromString(html, "text/html");
    const tagged = doc.querySelector("[data-typst]");
    if (tagged) {
      try {
        const exact = decodeURIComponent(tagged.getAttribute("data-typst"));
        if (!typst || exact.trim() === typst) typst = exact;
      } catch { /* ignore malformed metadata */ }
    } else if (!typst) blocks = fromHtml(doc.body);
  }
  if (!typst && !blocks) return;
  e.preventDefault();
  if (imeSession) endImeSession();
  const [from, to] = editRange();
  send({ t: "paste", seq: ++seq, typst: typst || null, blocks, from, to });
});

// Formatted text from another app's HTML: paragraphs, headings, list items, tables and
// preformatted text, with bold, italic, underline, strikethrough, highlight, sub/superscript and
// links. Fonts, sizes and colours are the document's own business.
const M = { strong: 1, emph: 2, underline: 4, strike: 16, highlight: 32, sub: 64, super: 128 };
const SKIP = new Set(["SCRIPT", "STYLE", "HEAD", "TITLE", "META", "LINK", "TEMPLATE", "NOSCRIPT", "IMG", "SVG", "BUTTON", "INPUT", "SELECT", "TEXTAREA"]);
const BLOCK = new Set(["P", "DIV", "SECTION", "ARTICLE", "HEADER", "FOOTER", "MAIN", "ASIDE", "NAV", "BLOCKQUOTE", "FIGURE", "FIGCAPTION", "ADDRESS", "DL", "DT", "DD", "CENTER", "HR"]);

// The marks and link an element sets for its content, given those around it.
function styled(el, ctx) {
  let m = ctx.m, href = ctx.href;
  const on = (bit, yes) => { m = yes ? m | bit : m & ~bit; };
  switch (el.tagName) {
    case "B": case "STRONG": on(M.strong, true); break;
    case "I": case "EM": case "CITE": case "VAR": on(M.emph, true); break;
    case "U": case "INS": on(M.underline, true); break;
    case "S": case "STRIKE": case "DEL": on(M.strike, true); break;
    case "MARK": on(M.highlight, true); break;
    case "SUB": on(M.sub, true); break;
    case "SUP": on(M.super, true); break;
    case "A": if (el.getAttribute("href")) href = el.getAttribute("href"); break;
  }
  // Inline styles win (Google Docs wraps everything in <b style="font-weight:normal">).
  const s = el.style;
  if (s) {
    const w = s.fontWeight;
    if (w) on(M.strong, w === "bold" || w === "bolder" || Number(w) >= 600);
    if (s.fontStyle) on(M.emph, s.fontStyle === "italic" || s.fontStyle === "oblique");
    const d = s.textDecorationLine || s.textDecoration;
    if (d) {
      on(M.underline, d.includes("underline"));
      on(M.strike, d.includes("line-through"));
    }
    const v = s.verticalAlign;
    if (v === "super") on(M.super, true);
    if (v === "sub") on(M.sub, true);
  }
  return { ...ctx, m, href };
}

function fromHtml(body) {
  const blocks = [];
  let runs = []; // the open paragraph's
  let kind = { t: "p" }; // what the open runs become
  const push = (text, ctx) => {
    const last = runs[runs.length - 1];
    if (last && last.m === ctx.m && last.href === ctx.href) last.text += text;
    else runs.push({ text, m: ctx.m, href: ctx.href });
  };
  const flush = () => {
    // Whitespace at the edges of a block is the HTML's layout, not text.
    if (runs.length) {
      runs[0].text = runs[0].text.replace(/^[ \t\n\r\f]+/, "");
      const l = runs[runs.length - 1];
      l.text = l.text.replace(/[ \t\n\r\f]+$/, "");
    }
    runs = runs.filter((r) => r.text);
    if (runs.length || kind.t === "li") blocks.push({ ...kind, runs });
    runs = [];
    kind = { t: "p" };
  };
  const inline = (node, ctx) => {
    if (node.nodeType === 3) {
      push(node.data.replace(/[ \t\n\r\f]+/g, " "), ctx);
      return;
    }
    if (node.nodeType !== 1 || SKIP.has(node.tagName)) return;
    // Word's list bullets and numbers (the list is in the paragraph's style).
    if (/mso-list:\s*ignore/i.test(node.getAttribute("style") || "")) return;
    if (node.tagName === "BR") { push("\n", ctx); return; }
    const inner = styled(node, ctx);
    for (const c of node.childNodes) walk(c, inner);
  };
  const cellRuns = (cell, ctx) => {
    const saved = [runs, kind];
    runs = [];
    const walkCell = (n, c) => {
      if (n.nodeType === 1 && (BLOCK.has(n.tagName) || /^(H[1-6]|LI|UL|OL|PRE)$/.test(n.tagName))) {
        if (runs.length && !runs[runs.length - 1].text.endsWith("\n")) push("\n", c);
        const inner = styled(n, c);
        for (const k of n.childNodes) walkCell(k, inner);
      } else if (n.nodeType === 1 && !SKIP.has(n.tagName) && n.tagName !== "BR") {
        const inner = styled(n, c);
        for (const k of n.childNodes) walkCell(k, inner);
      } else inline(n, c);
    };
    for (const n of cell.childNodes) walkCell(n, styled(cell, ctx));
    let out = runs.filter((r) => r.text.trim() || r.text === "\n");
    if (out.length) {
      out[0].text = out[0].text.replace(/^\s+/, "");
      out[out.length - 1].text = out[out.length - 1].text.replace(/\s+$/, "");
      out = out.filter((r) => r.text);
    }
    [runs, kind] = saved;
    return out;
  };
  const walk = (node, ctx) => {
    if (node.nodeType !== 1) return inline(node, ctx);
    const tag = node.tagName;
    if (SKIP.has(tag)) return;
    const h = /^H([1-6])$/.exec(tag);
    if (h) {
      flush();
      kind = { t: "h", level: Number(h[1]) };
      for (const c of node.childNodes) walk(c, styled(node, ctx));
      flush();
    } else if (tag === "UL" || tag === "OL") {
      flush();
      const list = { ...ctx, ordered: tag === "OL", depth: ctx.list ? ctx.depth + 1 : 0, list: true };
      for (const c of node.childNodes) walk(c, list);
      flush();
    } else if (tag === "LI") {
      flush();
      kind = { t: "li", ordered: !!ctx.ordered, depth: ctx.depth || 0 };
      const inner = { ...styled(node, ctx), inItem: true };
      for (const c of node.childNodes) walk(c, inner);
      flush();
    } else if (tag === "TABLE") {
      flush();
      const rows = [];
      let header = false;
      node.querySelectorAll("tr").forEach((tr, i) => {
        if (tr.closest("table") !== node) return; // a nested table's
        const cells = [...tr.children].filter((c) => c.tagName === "TD" || c.tagName === "TH");
        if (i === 0) header = cells.length > 0 && (cells.every((c) => c.tagName === "TH") || tr.parentElement.tagName === "THEAD");
        rows.push(cells.map((c) => cellRuns(c, ctx)));
      });
      if (rows.length) blocks.push({ t: "table", rows, header });
    } else if (tag === "PRE") {
      flush();
      blocks.push({ t: "code", text: node.textContent });
    } else if (BLOCK.has(tag) || (tag === "P" && ctx.inItem)) {
      // Inside a list item, its paragraphs are its text.
      if (ctx.inItem) {
        if (runs.length) push(" ", ctx);
        for (const c of node.childNodes) walk(c, styled(node, ctx));
        return;
      }
      flush();
      // Word: a paragraph styled as a list item.
      const mso = /mso-list:\s*l\d+\s+level(\d+)/i.exec(node.getAttribute("style") || "");
      if (mso) {
        const marker = node.querySelector("[style*='mso-list']");
        const ordered = !!marker && /\d|[a-z]\./i.test(marker.textContent.trim());
        kind = { t: "li", ordered, depth: Number(mso[1]) - 1 };
      }
      for (const c of node.childNodes) walk(c, styled(node, ctx));
      flush();
    } else inline(node, ctx);
  };
  for (const c of body.childNodes) walk(c, { m: 0, href: null });
  flush();
  return blocks.length ? blocks : null;
}
// Test hooks.
state.idle = () => !pending() && !composing;
state.setSel = (a, h = a) => {
  root.focus();
  setHeld(null); // as a click would
  goalX = null;
  const [an, ao] = toDom(a);
  const [hn, ho] = toDom(h);
  document.getSelection().setBaseAndExtent(an, ao, hn, ho);
};
state.domSel = domSel;
// The selection the shim holds (an end on an atom line), and the lines shown as taken.
state.held = () => held && [held.a, held.h];
state.taken = () => [...lines()].flatMap((el, i) => (el.closest("[data-taken]") ? [i] : []));
state.clip = () => currentClip();
state.fromHtml = (html) => fromHtml(new DOMParser().parseFromString(html, "text/html").body);
state.lineTexts = () => [...lines()].map((l) => {
  if (isAtomLine(l)) return "\u{FFFC}";
  let s = "";
  const walk = (el) => { for (const c of el.childNodes) c.nodeType === 3 ? (s += c.data) : isAtom(c) ? (s += "\u{FFFC}") : walk(c); };
  walk(l);
  return s;
});

const disposed = new Promise((resolve) => {
  state.dispose = () => {
    document.removeEventListener("selectionchange", selectionChanged);
    observer.disconnect();
    clearTimeout(imeIdleTimer);
    delete window.__richEditors[ROOT_ID];
    if (window.__rich === state) delete window.__rich;
    resolve();
  };
});
send({ t: "ready" });
// Messages from Rust, as JSON text (the eval and its channel stay alive as long as this loop).
async function receive() {
  for (;;) {
    let m = await dioxus.recv();
    try { m = typeof m === "string" ? JSON.parse(m) : m; } catch { continue; }
    if (m && m.t === "clip") {
      clip = m;
      paintTaken();
    }
  }
}
await Promise.race([receive(), disposed]);
