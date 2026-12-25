//! Shared operations on the projected tree.

use crate::model::*;

/// Plain text of an inline sequence (atomic nodes are U+FFFC).
pub fn plain_text(v: &[Inline]) -> String {
    let mut s = String::new();
    for i in v {
        match &i.kind {
            InlineKind::Text(t) => s.push_str(t),
            InlineKind::Space { .. } => s.push(' '),
            InlineKind::Escape(c) => s.push(*c),
            InlineKind::SmartQuote { double } => s.push(if *double { '"' } else { '\'' }),
            InlineKind::Strong(b)
            | InlineKind::Emph(b)
            | InlineKind::Mark { body: b, .. }
            | InlineKind::Styled { body: b, .. }
            | InlineKind::Link { body: Some(b), .. } => s.push_str(&plain_text(b)),
            _ => s.push('\u{FFFC}'),
        }
    }
    s
}

/// After structural edits a preserved gap may no longer separate its new
/// neighbours (e.g. a paragraph inserted before a paragraph that followed a
/// heading with a single newline). Raise such gaps to the minimum and mark
/// them as edited.
pub fn fix_separators(doc: &mut Document) {
    for i in 1..doc.blocks.len() {
        let min = crate::emit::min_breaks(&doc.blocks[i - 1], &doc.blocks[i]) as u8;
        let lead = &mut doc.blocks[i].lead;
        if lead.breaks < min {
            *lead = Gap {
                breaks: min,
                src: None,
            };
        }
    }
}

// ---------------------------------------------------------------------------
// Nested edits: paragraphs inside list items and `[..]` holes.
// ---------------------------------------------------------------------------

/// The documents nested directly in a block (item body, content holes).
pub fn child_docs(b: &Block) -> Vec<&Document> {
    fn call<'a>(c: &'a Call, out: &mut Vec<&'a Document>) {
        for a in c.args() {
            match &a.value {
                ArgValue::Content(d) => out.push(d),
                ArgValue::Call(c) => call(c, out),
                ArgValue::Code(_) => {}
            }
        }
    }
    let mut out = Vec::new();
    match &b.kind {
        BlockKind::Item { body, .. } => out.push(body),
        BlockKind::Image(c)
        | BlockKind::Figure(c)
        | BlockKind::Table(c)
        | BlockKind::TemplateApply(c)
        | BlockKind::Container(c) => call(c, &mut out),
        _ => {}
    }
    out
}

/// The `n`-th nested document of a block (same order as [`child_docs`]),
/// clearing `src` only on the arguments that lead to it: every other argument
/// keeps being copied byte-for-byte.
pub(crate) fn hole_mut(b: &mut Block, n: usize) -> Option<&mut Document> {
    fn count(c: &Call) -> usize {
        c.args()
            .map(|a| match &a.value {
                ArgValue::Content(_) => 1,
                ArgValue::Call(c) => count(c),
                ArgValue::Code(_) => 0,
            })
            .sum()
    }
    fn call(c: &mut Call, mut n: usize) -> Option<&mut Document> {
        for a in c.args_mut() {
            let k = match &a.value {
                ArgValue::Content(_) => 1,
                ArgValue::Call(c) => count(c),
                ArgValue::Code(_) => 0,
            };
            if n >= k {
                n -= k;
                continue;
            }
            a.src = None;
            return match &mut a.value {
                ArgValue::Content(d) => Some(d),
                ArgValue::Call(c) => call(c, n),
                ArgValue::Code(_) => None,
            };
        }
        None
    }
    match &mut b.kind {
        BlockKind::Item { body, .. } if n == 0 => Some(body),
        BlockKind::Image(c)
        | BlockKind::Figure(c)
        | BlockKind::Table(c)
        | BlockKind::TemplateApply(c)
        | BlockKind::Container(c) => call(c, n),
        _ => None,
    }
}
