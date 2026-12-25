//! Built-in documents.

/// Shown on startup.
pub const WELCOME: &str = r#"#set page(paper: "a4", margin: 2cm, numbering: "1")
#set par(justify: true)
#set heading(numbering: "1.")

= Welcome to Typst Editor

This is an early version of a *WYSIWYG editor* for Typst. Type right here, or in the source
view, and the pages update as you type. _Click anywhere on a page_ to put the cursor at the text
that produced it, and move the cursor to see where it lands on the page.

== What works today

- Rich-text editing: paragraphs, headings, lists, tables, *bold* and _italic_
- Live pages, re-rendered only where something changed
- Jumping between the pages and the source, both ways
- Errors and warnings with their location; click one to go there
- Opening and saving Typst packs (`.typk`) with their files, packages and fonts
- Packages from Typst Universe (`@preview/…`), downloaded the first time a document imports one

== A little of everything

Inline math like $a^2 + b^2 = c^2$ and display math:

$ integral_0^infinity e^(-x^2) dif x = sqrt(pi) / 2 $

#table(
  columns: 3,
  table.header[*Feature*][*Status*][*Notes*],
  [Engine], [Done], [Web and desktop],
  [Editing on the page], [Next], [Built on this engine],
)
"#;

/// A new, empty document.
pub const BLANK: &str = "#set page(paper: \"a4\", margin: 2cm)\n\n= Untitled\n\n";

/// A tour of what the rich editor edits: open the app with `?demo` (web).
pub const DEMO: &str = r#"#let report(title: "", authors: (), keywords: (), date: none, draft: false, abstract: [], body) = {
  set page(paper: "a4", margin: 2cm, numbering: "1", header: if draft [_Draft_])
  set par(justify: true)
  set heading(numbering: "1.")
  align(center, text(20pt, weight: "bold", title))
  grid(
    columns: (1fr,) * calc.max(1, authors.len()),
    align: center,
    ..authors.map(a => [#a.name \ #emph(a.affiliation)]),
  )
  if date != none { align(center, date.display()) }
  if keywords.len() > 0 { align(center, text(9pt)[_Keywords:_ #keywords.join(", ")]) }
  block(inset: (x: 2em), [*Abstract.* #abstract])
  body
}

#show: report.with(
  title: "Editing Typst Without Writing Typst",
  authors: (
    (name: "A. Writer", affiliation: "Typst Editor"),
    (name: "B. Reviewer", affiliation: "Somewhere Else"),
  ),
  keywords: ("typst", "editor"),
  date: datetime.today(),
  draft: true,
  abstract: [This document is a tour of the rich editor. Change the title, add or remove authors, toggle the
    draft flag in the form above, and edit this abstract right here.],
)

= Text

Type anywhere: paragraphs, *bold*, _italic_ and #underline[underlined] text. Select some words
and press Ctrl+B, Ctrl+I or Ctrl+U, or use the toolbar. Shift+Enter makes a line break,\
like this one.

== Lists

- Press Enter at the end of an item to add the next one.
- Press Tab to nest an item under the one above it:
  - like this one,
  - and this one.
- Shift+Tab lifts it back out.

+ Numbered lists work the same way.
+ Switch a line between a paragraph, a heading and a list with the toolbar.

= Tables

Click into a cell and type. Tab moves to the next cell; Tab in the last cell adds a row. The
toolbar adds and removes rows and columns while the caret is in a table.

#table(
  columns: (auto, 1fr, auto),
  table.header[*Item*][*Description*][*Price*],
  [Notebook], [A5, dotted pages], [€ 12],
  [Pen], [Fine, black], [€ 3],
  [], [Type into an empty cell, too], [],
)

#figure(
  table(
    columns: 2,
    [Engine], [Done],
    [Rich editor], [In progress],
  ),
  caption: [A table in a figure. Its caption is editable as well.],
)

= Everything else

Code, math and other blocks show as chips: they keep their source exactly, and you can edit
them in the source view. Inline math like $E = m c^2$ and `inline code` are kept as they are.

$ sum_(k=1)^n k = (n (n + 1)) / 2 $
"#;
