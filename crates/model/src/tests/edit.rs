//! Edits produce minimal diffs: only the edited node's bytes change.

use super::surgery::*;
use crate::model::*;
use crate::{Mode, emit, emit_with_report, project};

const SRC: &str = r#"#import "@preview/foo:0.1.0": *

#show: foo.with(
  title: [Old Title], // the title
  authors: ("A", "B"),
  draft: true,
)

= Introduction <intro>
This is a paragraph with *bold* text,
spread over two lines.

#table(
  columns: 2,
  table.header([*Name*], [*Value*]),
  [a],   [1],
  [b],   [2],
)

== Details
Final words.
"#;

/// (old changed range, new changed text) between two strings.
fn diff(a: &str, b: &str) -> (std::ops::Range<usize>, String) {
    let p = a.bytes().zip(b.bytes()).take_while(|(x, y)| x == y).count();
    let s = a[p..]
        .bytes()
        .rev()
        .zip(b[p..].bytes().rev())
        .take_while(|(x, y)| x == y)
        .count();
    (p..a.len() - s, b[p..b.len() - s].to_string())
}

fn find(doc: &Document, pred: impl Fn(&Block) -> bool) -> usize {
    doc.blocks.iter().position(pred).unwrap()
}

/// Apply `f`, emit, and check the diff lies within block `idx`'s source and
/// the result re-parses to the edited model.
fn check(f: impl Fn(&mut Document) -> usize) -> (String, String) {
    let mut doc = project(SRC);
    let idx = f(&mut doc);
    let (out, rep) = emit_with_report(&doc, SRC, Mode::Preserve);
    assert!(rep.failures.is_empty() && rep.fallbacks == 0, "{rep:?}");
    let (range, new) = diff(SRC, &out);
    let orig_doc = project(SRC);
    let block = orig_doc
        .blocks
        .get(idx)
        .and_then(|b| b.src.clone())
        .unwrap_or(SRC.len()..SRC.len());
    // Inserted blocks change the bytes right after the previous block.
    assert!(
        range.start >= block.start && range.end <= block.end.max(range.start),
        "diff {range:?} {new:?} escapes block {block:?}"
    );
    assert_eq!(canonical(&project(&out)), canonical(&doc));
    (SRC[range].to_string(), new)
}

#[test]
fn untouched_is_identical() {
    assert_eq!(emit(&project(SRC), SRC), SRC);
}

#[test]
fn toggle_bold_keeps_soft_linebreaks() {
    let (old, new) = check(|d| {
        let i = find(
            d,
            |b| matches!(&b.kind, BlockKind::Paragraph(v) if v.len() > 5),
        );
        toggle_bold(d, i, 10..19).unwrap(); // "paragraph"
        i
    });
    assert_eq!((old.as_str(), new.as_str()), ("paragraph", "*paragraph*"));
    // Toggle the existing *bold* off again.
    let (old, new) = check(|d| {
        let i = find(
            d,
            |b| matches!(&b.kind, BlockKind::Paragraph(v) if v.len() > 5),
        );
        toggle_bold(d, i, 26..28).unwrap();
        i
    });
    assert_eq!((old.as_str(), new.as_str()), ("*bold*", "bold"));
}

#[test]
fn partial_word_bold_uses_function_form() {
    let mut doc = project(SRC);
    let i = find(
        &doc,
        |b| matches!(&b.kind, BlockKind::Paragraph(v) if v.len() > 5),
    );
    toggle_bold(&mut doc, i, 12..16).unwrap(); // "ragr"
    let out = emit(&doc, SRC);
    assert!(
        out.contains("This is a pa#strong[ragr]aph with *bold* text,\nspread"),
        "{out}"
    );
}

#[test]
fn heading_level() {
    let (old, new) = check(|d| {
        let i = find(d, |b| {
            matches!(&b.kind, BlockKind::Heading { level: 2, .. })
        });
        set_heading_level(d, i, 3).unwrap();
        i
    });
    assert_eq!((old.as_str(), new.as_str()), ("", "="));
    // The label survives a level change.
    let mut d = project(SRC);
    let i = find(&d, |b| {
        matches!(&b.kind, BlockKind::Heading { level: 1, .. })
    });
    set_heading_level(&mut d, i, 2).unwrap();
    assert!(emit(&d, SRC).contains("\n== Introduction <intro>\n"));
}

#[test]
fn insert_paragraph() {
    let mut doc = project(SRC);
    let i = find(&doc, |b| {
        matches!(&b.kind, BlockKind::Heading { level: 1, .. })
    }) + 1;
    insert_paragraph_after(&mut doc, i, "A *new* paragraph.").unwrap();
    let out = emit(&doc, SRC);
    let inserted = "\n\nA \\*new\\* paragraph.";
    assert!(
        out.contains(&format!("two lines.{inserted}\n\n#table(")),
        "{out}"
    );
    assert_eq!(out.len(), SRC.len() + inserted.len());
    assert_eq!(canonical(&project(&out)), canonical(&doc));
}

#[test]
fn table_cell() {
    let (old, new) = check(|d| {
        let i = find(d, |b| matches!(&b.kind, BlockKind::Table(_)));
        edit_table_cell(d, i, 2, "alpha").unwrap(); // [a]
        i
    });
    assert_eq!((old.as_str(), new.as_str()), ("", "lpha"));
    // A header cell: only that cell changes, the header's other cell is kept.
    let mut d = project(SRC);
    let i = find(&d, |b| matches!(&b.kind, BlockKind::Table(_)));
    edit_table_cell(&mut d, i, 1, "Amount").unwrap();
    assert!(emit(&d, SRC).contains("table.header([*Name*], [Amount]),\n  [a],   [1],"));
}

#[test]
fn template_field() {
    let (old, new) = check(|d| {
        let i = find(d, |b| matches!(&b.kind, BlockKind::TemplateApply(_)));
        set_template_field(d, i, "title", FieldValue::Content("New Title".into())).unwrap();
        i
    });
    assert_eq!((old.as_str(), new.as_str()), ("Old", "New"));
    let mut d = project(SRC);
    let i = find(&d, |b| matches!(&b.kind, BlockKind::TemplateApply(_)));
    set_template_field(
        &mut d,
        i,
        "date",
        FieldValue::Code("datetime.today()".into()),
    )
    .unwrap();
    let out = emit(&d, SRC);
    assert!(
        out.contains("  draft: true,\n  date: datetime.today(),\n)"),
        "{out}"
    );
    assert!(out.contains("title: [Old Title], // the title"));
}
