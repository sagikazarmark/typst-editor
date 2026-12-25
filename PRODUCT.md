# Product

<!-- impeccable:product-schema 1 -->

## Platform

web

The same Dioxus UI ships as a web app (WASM) and as a desktop app (a native webview); it does not adapt its design language per OS. No mobile.

## Users

Two roles, often different people working on the same document:

- **Template authors** know Typst. They write a document's setup: imports, `#set` rules, a template (`#show: report.with(..)`) and its arguments. They drop into the source view whenever they need to.
- **Writers** do not need to know Typst. They open a document, often one built from a template, and edit it in the rich editor: text, headings, lists, tables, links, and the template's fields as a form. For them the source view is an escape hatch.

## Product Purpose

A WYSIWYG editor for real Typst documents. Writers get Word-like editing; template authors keep full Typst. Success means a writer can do everyday document work without seeing code, while the `.typ` source stays clean enough for a template author to keep maintaining by hand.

## Positioning

All four of these are commitments. Together they are what no neighbouring Typst editor (Texpile, Typbase, Typforge, Scholium, ortic/typst-wysiwyg) offers:

- **Never mangles the source.** Any real `.typ` file opens and round-trips byte for byte. An edit changes only what was touched, and code the editor does not understand stays as it is.
- **Word-like editing.** Toolbars, tables, page setup, a ruler, and template fields as forms. Everyday work needs no Typst knowledge.
- **One Rust app, web and desktop.** Pure Rust and Dioxus, the same editor in the browser and on the desktop. `.typk` packs carry a project's fonts and packages, so layout is identical everywhere.
- **Exact Typst output.** The preview is Typst's own layout, not an approximation.

## Operating Context

- Documents are Typst projects: `.typ` files, or `.typk` packs (typst-pack) that bundle files, packages and fonts. Open and save use these formats.
- The window shows the rich editor next to a live preview of the rendered pages. A click on a page finds that text in the editor; the preview can be hidden.
- The source view shows the same file as Typst text, for template authors and for anything the rich editor shows as an opaque block (code, math, unsupported calls).
- Typical documents: reports and papers built from templates, represented by the pinned sample in `corpus/`.

## Capabilities and Constraints

- **Rich editing:** paragraphs, headings, nested lists, bold/italic/underline and other marks, links, line breaks; tables edited cell by cell, with rows and columns added and removed; captions and other labelled content; undo and redo.
- **Insert:** tables (with a size picker), images and figures from the project or an upload, page breaks.
- **Document settings:** page, text and paragraph settings, edited as the document's top-level `#set` rules. A ruler sets the left and right margins.
- **Template fields:** a template's arguments as a form, including lists and records such as authors.
- **Opaque blocks:** code the editor does not understand stays editable in the source view.
- **Pure Rust editing layer.** The user prefers no JavaScript editor; a small JS shim for browser input is accepted.
- **Out of scope for now:** mobile, and tab stops.
- **Open decisions:** the product name ("Typst Editor" is a working name) and how it is distributed.
- **Experimental:** editing directly on the rendered pages. It is offered only with `?labs` (web) or `--labs` (desktop) and is not part of the default product.
- **Pending:** a manual check of real IMEs on macOS and Windows.

## Evidence on Hand

- A demo document (`crates/app/src/sample.rs`, opened with `?demo` or `--demo`) and a welcome document.
- The template corpus in `corpus/`. The editor runs every command over it, and every edit must round-trip.
- [Research on existing Typst editors](docs/research/wysiwyg-landscape.md).
- No users, testimonials, adoption figures or customers yet. Future work must not invent any.

## Product Principles

1. **The source is the truth.** The rich view is a projection of the `.typ` text, so every edit has to come out as clean, minimal Typst that a template author would accept.
2. **Writers never need code; authors never lose it.** Anything the rich editor can't express stays intact and reachable in the source view, and is never flattened or dropped.
3. **Show Typst's real layout.** The preview is Typst's rendering, and the editor's own styling follows the document's settings where it can.
4. **Opt into experiments.** Half-finished features stay out of the default UI, behind labs.
5. **One product everywhere.** Web and desktop behave the same, and `.typk` packs make documents lay out identically on every machine.
