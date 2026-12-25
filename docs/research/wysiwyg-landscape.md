# Typst WYSIWYG editor: landscape, architecture options, effort

Research snapshot: 2026-12-08. Typst latest = 0.15.1; Dioxus latest stable = 0.7.x (0.8 in alpha).
Claims marked *(unverified)* came from a single secondary source.

## TL;DR

- **Nothing that exists fits.** No Rust + Dioxus WYSIWYG Typst editor exists, and nothing runs on both web and desktop from Rust. No existing editor has a ruler, tab stops or a per-paragraph spacing UI.
- **There are three ways to build one:**
  1. **Live preview**: Typst source is the truth, and the parts the cursor isn't in are shown rendered.
  2. **Projection**: Typst syntax tree ↔ structured editing model, with unsupported code kept as opaque islands.
  3. **Edit on the rendered page**: hit-test glyphs in compiled frames and splice the source.
- **Recommendation: (2) projection, with (3) as a later layer.** It is the only approach that gives Word-like editing *and* clean `.typ` output *and* arbitrary input documents, without forking Typst. Texpile proves the design works (in JS). Typbase (Apache-2.0, Rust) has reusable engine pieces.
- **Rough effort for a solid v1 of (2):** about 4–6 person-months full-time. A useful MVP (source + live preview + click sync + typst-pack) takes about 1 month.

## 1. Existing editors

### WYSIWYG or visual ones (the relevant ones)

| Editor | Stack | Source of truth | How editing works | License / maturity |
|---|---|---|---|---|
| [Texpile](https://github.com/texpile/texpile) | Electron, Svelte, ProseMirror, typst-syntax→WASM, Yjs, MathLive | `.typ` text | Typst syntax tree → ProseMirror projection. Every node records its source span, and untouched blocks are written back byte-for-byte. Code mode (`#let/#show/#import`/calls) becomes raw "chips". | AGPL-3.0, 472★, 6 contributors, very active. **Closest to what we want.** |
| [ortic/typst-wysiwyg](https://github.com/ortic/typst-wysiwyg) | Vite/TS, TipTap, typst.ts (WASM, in a worker), thin Tauri shell | Its own JSON model, compiled one way to Typst | Edits HTML on a fake-paginated canvas, with an SVG preview beside it. A hand-written regex parser imports `.typ`; anything unknown becomes a raw block. Its own files round-trip through a base64 state comment. | MIT, AI-built prototype. Output is noisy (`#strong[]`, over-escaping). |
| [Penwright](https://github.com/renejes/penwright) | Electron, Svelte 5, TipTap 3, bundled Typst CLI → PDF.js | `.typ` files | 2.4k-line hand-written block parser. Rule: *"only unwrap what you can give back"*, everything else stays a verbatim raw block. Styles live in `style.json` and generate `style.typ`. Round-trip tests compare pixels across a real corpus. | **PolyForm Strict: ideas only, no code reuse.** |
| [Typbase](https://github.com/lemueldls/typbase) | Nuxt/Vue, CodeMirror 6, **Rust engine → WASM** (typst, typst-syntax, typst-ide, typst-svg 0.15.1), Tauri, Loro | `.typ` text | Obsidian-style live preview. Top-level nodes are split into blocks, each wrapped and compiled, and the frames are sliced per block. A block not under the cursor is shown as rendered SVG. Has a bidirectional `SourceMap`, delimiter repair, per-block error recovery and hash-cached frames. | **Apache-2.0**, ~20k LOC Rust engine, very active. **Engine reusable.** |
| [Typforge](https://github.com/Flint6872/typforge) | Pure Rust, GPUI (Zed), typst 0.15 native | `.typ` text | Paints `PagedDocument` frames itself and builds a per-glyph `HitMap` (bounds + span → byte offset). You type directly on the rendered page; keystrokes become source splices, followed by a full recompile. Formatting is done by syntax-tree rewrites (`#set page`, `#text(...)`). | MIT/Apache, v0.0.7 alpha, 1 author, LLM-assisted. |
| [Scholium](https://github.com/scholium-app/scholium) | Rust, egui, **patched Typst 0.15.1 fork** (~450 LOC) | Its own model → Typst `Content` (no markup) | True on-page editing. The fork emits per-cluster caret geometry and element "origins". Supports IME and structured math. | Apache/MIT, pre-alpha. |
| [TyX](https://github.com/tyx-editor/TyX) | TipTap + MathLive | TipTap JSON → Typst | LyX-style. Its author added Typst output to MathLive. | MIT, early alpha. |
| [InkyCap](https://codeberg.org/InkyCap/app) | Tauri v2, Solid, CM6, typst + tinymist | `.typ` text | Source, Visual and Reading modes; Visual is a layer over the source. | Early, active. |
| [Ejemplar](https://codeberg.org/culturoscope/ejemplar) | Rust, GTK (fork of Typesetter) | `.typ` text | An Inspector edits function-call arguments, driven by annotations in the template. | v0.2, very early. |

### Source editors with a preview only (not WYSIWYG)

These are useful for UX ideas but not for architecture:

- [Edist](https://edist.app/): macOS, closed source, paid.
- [Typesetter](https://codeberg.org/haydn/typesetter): Rust/GTK. Its `.typz` container overlaps conceptually with typst-pack.
- Others: Typstwriter, Typwriter, Typstudio, Katvan, InkPond, hilbert-editor, Glyph.
- Tracker: <https://days-since-last-typst-editor.samake.se/> lists about 36 editors.

### Official Typst and the ecosystem

- **typst.app** has click-to-jump from preview to source. Its roadmap lists "GUI inspector for editing function calls" and "cursor in preview" as not done. There is no announced WYSIWYG plan.
- **tinymist** preview: incremental SVG with two-way jump. No editing.
- **typst#9031** (upstreaming WYSIWYG caret hooks) was closed by laurmaedje, saying they are not comfortable maintaining WYSIWYG infrastructure in core and suggesting a fork. ⇒ **Precise on-page carets mean maintaining a Typst fork.**
- **Converters:**
  - Pandoc has a Typst writer and an alpha reader (typst-hs, roughly 0.13 syntax) *(unverified)*. This is the practical docx → typst route.
  - typlite converts Typst → md/docx.
  - tylax converts LaTeX ↔ Typst (Rust, uses typst-syntax).

## 2. Our own building blocks

Both crates are pinned to **typst =0.15.1**, so they compose directly.

### typst-pack (v0.8)

- What it provides:
  - The `.typk` ZIP format, which holds the project files, packages and fonts. Packages and fonts can be embedded or external (by digest).
  - `PackBuilder`
  - `create()`, a resumable discovery compile
  - `compile()`, a one-shot compile
  - It is WASM-clean with no features enabled.
- Role in the editor: the **open/save and interchange format**. Embedded fonts are a real WYSIWYG advantage: layout is identical across machines and between web and desktop.
- Limit: `compile()` builds a fresh world every call and returns only bytes, so it is not an editor engine.

### diotypst (v0.2, Dioxus 0.7)

- What it provides:
  - `ProjectWorld` (a `World` implementation)
  - `replace_project`, which reuses the `FileStore` so Typst reparses incrementally
  - Package sources and policy
  - `FontSet`
  - `RenderState` (keeps the last good render)
  - Diagnostics with ranges
  - `ProjectPack::from_bytes`/`to_bytes`, a bridge to `.typk`
- Views: HTML, PDF iframe, PNG pages.
- What an editor needs and diotypst lacks:
  1. Keep the `PagedDocument` instead of exporting and dropping it.
  2. typst-svg per-page output, or custom frame painting, with hashing and diffing (PNG data URLs are too slow).
  3. `typst-ide` support: `jump_from_click`, `jump_from_cursor`, autocomplete and tooltips.
  4. Compile off the UI thread: a web worker on WASM, a thread on desktop.
  5. Periodic `comemo::evict`.
  6. A per-file edit API: `Source::edit(range, text)` rather than replacing the whole project.
  7. System font scanning on desktop (or typst-pack's `fs::Host`).

## 3. Relevant Typst APIs (0.15)

- **`typst-syntax`**:
  - Lossless syntax tree.
  - `Source::edit(range, text)` reparses incrementally and returns the reparsed range.
  - `LinkedNode` for navigation.
  - **Spans are not stable identities across edits**: they are renumbered inside the reparsed region. Map by byte range and re-resolve after each edit.
- **`typst-ide`**:
  - `jump_from_click` (`PagedDocument` *and* `HtmlDocument`), `jump_from_click_in_frame`, `jump_from_cursor`, `autocomplete`, `tooltip`.
  - Precision is per glyph (span + offset).
  - Text produced by show rules, `#let` or counters has detached or foreign spans, so it can't be edited.
- **`typst-html`**: still behind a feature flag. Every node carries a `Span`. Interesting future option: walk `HtmlDocument` → a Dioxus DOM with `data-span`.
- **`typst-svg`**: minified, and the `typst-text` etc. classes were removed in 0.15. Do hit-testing on `Frame` data in Rust, not on SVG DOM classes.
- **`typstyle-core`** (0.15.x): a maintained formatter library. It can format a whole source or only a range (`format_source_range`). Use it to normalize generated or edited regions.
- **API churn:** every 0.x minor release breaks things (the shape of `Jump` has changed several times). Budget about 1–3 days per Typst upgrade.

## 4. Architecture options

### A. Source-first live preview (Typbase / Obsidian / Typora style)

- How it works: Typst text is the only model. Blocks the cursor isn't in are replaced by rendered widgets. Formatting commands are text transforms. Two-way jump sync with the page preview.
- ➕ Supports any Typst, perfect round-trip, smallest effort, lots of Rust to borrow from (Typbase).
- ➖ Not Word-like. Users still see markup when editing. A ruler or paragraph spacing UI is only a thin layer of property editors.

### B. Projection editor (Texpile style), **recommended**

- **Parse** the source with `typst-syntax`.
- **Project** the syntax tree into a structured model with a fixed schema: paragraph, heading, list/enum, marks (strong, emph, link, raw, sub/super), image/figure, table, math (as a node), footnote, label/ref, page break. Everything else becomes an **opaque island** that keeps its exact source bytes. Islands are shown as rendered snippets or chips, with an inline source editor on demand.
- **Every model node carries its source byte range.** On save:
  - Untouched nodes → their original bytes.
  - Touched nodes → an idiomatic emitter (`*b*`, not `#strong[b]`; minimal escaping), then `typstyle` on just that range.
- **Document styling** (`#set`/`#show` rules) is a separate "logic" layer edited through panels: page setup, text, paragraph, heading styles. These are typed views over specific `#set` calls; unknown arguments are kept verbatim (an idea from ortic). Show rules with closures stay opaque.
- **The real Typst render** sits beside the editor or replaces it per page, with two-way jump sync. The editing surface is styled from the *resolved* set rules (font, size, spacing, indents), so it looks close to the output.
- ➕ Word-like editing, clean output (bytes we don't touch don't change), works on foreign documents, no Typst fork.
- ➖ The editing surface is an approximation of Typst layout: line breaks and pagination won't match exactly. You need an editing engine (see §5).

### C. Edit directly on the rendered page (Typforge / Scholium)

- How it works: paint the frames yourself (or overlay transparent hit regions on SVG), build a glyph index (span + offset → bounds), place the caret on it, and turn keystrokes into `Source::edit` calls followed by a recompile.
- ➕ True WYSIWYG: line breaks, pagination and spacing are exact. This is where a ruler with real indents makes the most sense.
- ➖ Without a fork, caret precision is per glyph (ligatures, kerning, bidi are approximate). Generated content can't be edited. You must build selection, IME, clipboard and undo from scratch with no DOM help. Every keystroke recompiles; Typst is incremental, but you need roughly 16 ms on large documents, which is hard on WASM. Scholium-level quality means maintaining a Typst fork.
- Best used as a **later mode on top of B**: the same model and the same source mapping, with the page as the editing surface for plain text runs, falling back to B's surface for structure.

## 5. Editing engine in Dioxus (the biggest risk for B)

Dioxus desktop runs in a wry webview, so DOM/contenteditable/JS editors behave the same on web and desktop. This rules out Dioxus Native (Blitz), which has no JS and *(unverified)* no contenteditable.

| Option | Effort | Notes |
|---|---|---|
| **B1. ProseMirror/TipTap as the view, Rust owns everything else** | Low–medium | JS bundle loaded as an asset, bridged with `document::eval` `send`/`recv`. The schema is defined in JS and mirrored in Rust. Selection, IME, clipboard, undo and tables (prosemirror-tables) are mature and free. Downside: two languages, and the editing model lives in JS. |
| **B2. Rust model + transactions, thin contenteditable input layer** | High | Lexical/Slate style: capture `beforeinput`, call `preventDefault`, apply to the Rust model, re-render with Dioxus. Model could be the `prosemirror` crate (model/transform port, works in WASM) or our own. IME/composition and selection mapping are the notorious hard parts: 1–2 months on their own to get right. |
| **B3. taino-edit (`taino-edit-dioxus`)** | Unknown | Rust ProseMirror-like core with a Dioxus contenteditable view. v0.7, single maintainer, ~700 downloads. Worth a 1-day evaluation; don't bet on it blindly. |

**Suggestion:** start with B1 to validate the projection and round-trip quickly. Define the model and transaction format in Rust so the view can later be swapped for B2 (or C) without touching conversion, styles or persistence.

## 6. Nice-to-have features: feasibility in Typst terms

- **Ruler: indents.** First-line indent → `par(first-line-indent)`, hanging indent → `par(hanging-indent)`. Left/right paragraph indents have no `par` argument; they need `#pad`/`#block(inset)` wrappers or a styled custom element. Margins → `#set page(margin)`. Feasible.
- **Ruler: tab stops.** As far as I know **Typst has no tab-stop primitive**. Options:
  - Map "tabbed lines" to a `#grid` (cleanest output).
  - A small helper function in a project-local `editor.typ` that emulates tab stops via `#h` / measured boxes.
  - Needs a design decision; this is not a mechanical mapping.
- **Space before/after paragraph.** Global → `#set par(spacing)` / `#set block(above, below)`. Per paragraph → `#block(above:, below:)[…]` wrappers, which make output messy.
  - **Better: Word-style named paragraph styles.** Each style is defined once in a style file (penwright: `style.json` → `style.typ`; for us it could live in the pack) as a function or show-set rule, and each paragraph references the style. Direct formatting stays available but discouraged. This is also the main lever for clean output.
- **Clean output**, through several pieces together:
  - Byte-preserving writeback.
  - Idiomatic emitters.
  - Styles instead of direct formatting.
  - Merge or remove redundant wrappers (e.g. adjacent `#text(fill: red)[a]#text(fill: red)[b]`).
  - `typstyle` on touched ranges.
  - Round-trip test gates: parse→emit→parse equal, plus a compile-and-compare-pixels corpus (penwright's idea).
- **Tables.** Grid model (rows, cols, `table.cell(colspan/rowspan)`, column widths, header/footer, per-cell content as nested editable docs). Structural ops: insert/delete row/col, merge/split, resize columns. Emit `table(columns: (…), table.header(…), …)` and let typstyle align it. Tables whose cells are generated by code (`..data.map(...)`) stay opaque islands. Efficient editing = in-place cell editing in the editor surface, not round-tripping the whole table on every keystroke.
- **Math.** Phase 1: a math island with an inline source field + rendered preview. Later: MathLive (JS, has Typst output) or a structured editor like Scholium's.
- **Other useful features:**
  - Outline / navigator
  - Find & replace
  - Spellcheck (harper is Rust)
  - Comments (as `//` comments, or a sidecar file in the pack)
  - Track changes (hard)
  - Collaboration via Loro/yrs on the *source text* (the projection makes this tractable)
  - Templates = packs
  - docx import via pandoc
  - Autocomplete in islands via typst-ide

## 7. Effort estimate (one experienced Rust dev, full-time; ±50%)

| Phase | Scope | Estimate |
|---|---|---|
| 0. Engine | Fork or extend diotypst: keep `PagedDocument`, SVG per page with hash diffing, worker/thread compile, `comemo::evict`, per-file `Source::edit`, typst-ide jumps, `.typk` open/save | 2–3 wk |
| 1. MVP (option A) | Source editor (dioxus CodeMirror wrapper) + live page preview + two-way click sync + diagnostics + typst-pack projects, web and desktop | +2 wk (≈1 month total) |
| 2. Projection core | Syntax tree → model for the core schema, opaque islands, span-preserving writeback, idiomatic emitter, typstyle, round-trip corpus tests | 4–6 wk |
| 3. Editing surface | B1 ProseMirror bridge (2–3 wk) **or** B2 Rust contenteditable engine (6–10 wk) | 2–10 wk |
| 4. Styles & page setup | Typed panels over `#set` rules, named paragraph styles, spacing, page setup | 3–4 wk |
| 5. Tables | Grid model, merge/split, column widths, header rows | 3–5 wk |
| 6. Ruler | Indents (1–2 wk) + tab stops (design-dependent, 1–3 wk) | 2–5 wk |
| 7. Polish | Undo across model/source, clipboard (paste from Word/HTML), images, footnotes, refs, find/replace, packaging | 4–6 wk |
| Later: option C | On-page caret editing for text runs; Typst fork if glyph-level precision isn't enough | +2–4 months |

**v1 total (phases 0–7, using B1): about 4–6 months.** Using B2 adds about 1.5–2 months. Largest risks:

- The contenteditable/IME engine (if B2).
- How the editing surface diverges from Typst layout.
- Typst API churn.
- Show-rule-heavy templates that leave most of a document as islands.

## 8. Reuse map

| Source | What | License |
|---|---|---|
| diotypst, typst-pack | World, packages, fonts, `.typk`, render state | ours |
| Typbase `packages/engine` | Block partitioning, bidirectional SourceMap, delimiter repair, error recovery, frame slicing + hash cache | Apache-2.0 ✅ |
| Typforge `typst-gpui` / `typastry` | Glyph HitMap from spans, caret geometry, syntax-tree edit actions (`inject_or_update_parameter`) | MIT/Apache ✅ |
| Scholium patches | Caret geometry hooks for a Typst fork (option C) | Apache/MIT ✅ |
| `prosemirror` crate, taino-edit | Rust document model / transforms | check |
| typstyle-core | Formatting | Apache-2.0 ✅ |
| Texpile | Converter design, source-span roundtrip | AGPL: ideas only unless we go AGPL |
| Penwright | Raw-block rule, pixel round-trip tests, style tokens | PolyForm Strict: ideas only |
| ortic | Logic/content split, verbatim `extra` args for `#set` | MIT ✅ |
