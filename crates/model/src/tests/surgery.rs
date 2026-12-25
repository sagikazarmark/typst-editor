//! A few model operations, enough to show that edits produce minimal diffs.
//!
//! Every operation clears `src` on the nodes it changes *and on all their
//! ancestors* (so the emitter descends into them), while untouched siblings
//! keep their `src` and are copied byte-for-byte.

use std::ops::Range;

use crate::edit::fix_separators;
use crate::model::*;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditError {
    NoSuchBlock,
    WrongKind(&'static str),
    BadRange,
    NoSuchCell,
}

pub type EditResult = Result<(), EditError>;

/// Length of an inline in the "plain text" view an editor would show.
pub fn plain_len(i: &Inline) -> usize {
    match &i.kind {
        InlineKind::Text(s) => s.chars().count(),
        InlineKind::Strong(b)
        | InlineKind::Emph(b)
        | InlineKind::Mark { body: b, .. }
        | InlineKind::Styled { body: b, .. }
        | InlineKind::Link { body: Some(b), .. } => b.iter().map(plain_len).sum(),
        _ => 1,
    }
}

/// Make sure there is an inline boundary at plain-text offset `pos`, splitting
/// a Text node if needed. Returns the index of the inline starting at `pos`.
fn split_at(v: &mut Vec<Inline>, pos: usize) -> Result<usize, EditError> {
    let mut acc = 0;
    for idx in 0..v.len() {
        let len = plain_len(&v[idx]);
        if pos == acc {
            return Ok(idx);
        }
        if pos < acc + len {
            let InlineKind::Text(s) = &v[idx].kind else {
                return Err(EditError::BadRange);
            };
            let k = s.char_indices().nth(pos - acc).unwrap().0;
            let (l, r) = (s[..k].to_string(), s[k..].to_string());
            // Text bytes equal their source bytes, so the halves keep
            // sub-ranges of the original source and stay byte-preserved.
            let (ls, rs) = match &v[idx].src {
                Some(src) => (Some(src.start..src.start + k), Some(src.start + k..src.end)),
                None => (None, None),
            };
            v[idx] = Inline {
                kind: InlineKind::Text(l),
                src: ls,
            };
            v.insert(
                idx + 1,
                Inline {
                    kind: InlineKind::Text(r),
                    src: rs,
                },
            );
            return Ok(idx + 1);
        }
        acc += len;
    }
    if pos == acc {
        Ok(v.len())
    } else {
        Err(EditError::BadRange)
    }
}

fn block_mut(doc: &mut Document, idx: usize) -> Result<&mut Block, EditError> {
    doc.blocks.get_mut(idx).ok_or(EditError::NoSuchBlock)
}

/// Toggle bold over a plain-text char range of paragraph `idx`. If the range
/// lies inside an existing strong span, that span is removed; otherwise the
/// range is wrapped in a new strong span.
pub fn toggle_bold(doc: &mut Document, idx: usize, chars: Range<usize>) -> EditResult {
    let b = block_mut(doc, idx)?;
    let BlockKind::Paragraph(v) = &mut b.kind else {
        return Err(EditError::WrongKind("paragraph"));
    };
    if chars.start >= chars.end {
        return Err(EditError::BadRange);
    }
    // Toggle off?
    let mut acc = 0;
    for i in 0..v.len() {
        let len = plain_len(&v[i]);
        if let InlineKind::Strong(body) = &v[i].kind
            && chars.start >= acc
            && chars.end <= acc + len
        {
            let body = body.clone();
            v.splice(i..=i, body);
            b.src = None;
            return Ok(());
        }
        acc += len;
    }
    let a = split_at(v, chars.start)?;
    let e = split_at(v, chars.end)?;
    let body: Vec<Inline> = v.drain(a..e).collect();
    v.insert(a, Inline::new(InlineKind::Strong(body)));
    b.src = None;
    Ok(())
}

pub fn set_heading_level(doc: &mut Document, idx: usize, new_level: usize) -> EditResult {
    let b = block_mut(doc, idx)?;
    let BlockKind::Heading { level, .. } = &mut b.kind else {
        return Err(EditError::WrongKind("heading"));
    };
    *level = new_level;
    b.src = None;
    Ok(())
}

/// Insert a new paragraph (separated by a blank line) after block `idx`.
pub fn insert_paragraph_after(doc: &mut Document, idx: usize, text: &str) -> EditResult {
    if idx >= doc.blocks.len() {
        return Err(EditError::NoSuchBlock);
    }
    doc.blocks.insert(
        idx + 1,
        Block::new(BlockKind::Paragraph(Inline::plain(text))),
    );
    fix_separators(doc);
    Ok(())
}

/// Replace the content of the `cell`-th content cell (header cells first, in
/// source order) of table `idx` with plain text.
pub fn edit_table_cell(doc: &mut Document, idx: usize, cell: usize, text: &str) -> EditResult {
    let b = block_mut(doc, idx)?;
    let call = match &mut b.kind {
        BlockKind::Table(c) => c,
        BlockKind::Figure(c) => {
            // A table inside a figure.
            let Some(a) = c
                .args_mut()
                .find(|a| matches!(&a.value, ArgValue::Call(t) if t.callee == "table"))
            else {
                return Err(EditError::WrongKind("table"));
            };
            a.src = None;
            match &mut a.value {
                ArgValue::Call(t) => t,
                _ => unreachable!(),
            }
        }
        _ => return Err(EditError::WrongKind("table")),
    };
    let mut n = cell;
    if set_nth_cell(call, &mut n, text) {
        b.src = None;
        Ok(())
    } else {
        Err(EditError::NoSuchCell)
    }
}

fn set_nth_cell(call: &mut Call, n: &mut usize, text: &str) -> bool {
    for a in call.args_mut() {
        if a.name.is_some() {
            continue;
        }
        match &mut a.value {
            ArgValue::Content(d) => {
                if *n == 0 {
                    *d = Document {
                        blocks: vec![Block {
                            lead: Gap::default(),
                            ..Block::new(BlockKind::Paragraph(Inline::plain(text)))
                        }],
                        trailing: Gap::default(),
                    };
                    a.src = None;
                    return true;
                }
                *n -= 1;
            }
            ArgValue::Call(c) => {
                if set_nth_cell(c, n, text) {
                    a.src = None;
                    return true;
                }
            }
            ArgValue::Code(_) => {}
        }
    }
    false
}

pub enum FieldValue {
    /// Rich text → `[..]`.
    Content(String),
    /// A code expression, e.g. `"string"` or `true`.
    Code(String),
}

/// Set a named argument of a `#show: template.with(..)` block; appends the
/// argument if it does not exist yet.
pub fn set_template_field(
    doc: &mut Document,
    idx: usize,
    name: &str,
    value: FieldValue,
) -> EditResult {
    let b = block_mut(doc, idx)?;
    let BlockKind::TemplateApply(call) = &mut b.kind else {
        return Err(EditError::WrongKind("template"));
    };
    let value = match value {
        FieldValue::Content(t) => ArgValue::Content(Document {
            blocks: vec![Block {
                lead: Gap::default(),
                ..Block::new(BlockKind::Paragraph(Inline::plain(&t)))
            }],
            trailing: Gap::default(),
        }),
        FieldValue::Code(c) => ArgValue::Code(c),
    };
    b.src = None;
    if let Some(a) = call.args_mut().find(|a| a.name.as_deref() == Some(name)) {
        a.value = value;
        a.src = None;
        return Ok(());
    }
    // Append after the last argument, following the call's layout.
    let multiline = call
        .parts
        .iter()
        .any(|p| matches!(p, CallPart::Verbatim(s) if s.contains('\n')));
    let sep = if multiline { ",\n  " } else { ", " };
    let new = CallPart::Arg(Arg {
        name: Some(name.to_string()),
        value,
        head: None,
        src: None,
    });
    match call
        .parts
        .iter()
        .rposition(|p| matches!(p, CallPart::Arg(_)))
    {
        Some(i) => {
            call.parts.insert(i + 1, new);
            call.parts
                .insert(i + 1, CallPart::Verbatim(sep.to_string()));
        }
        None => {
            // `foo.with()`: insert before the closing paren.
            let Some(CallPart::Verbatim(last)) = call.parts.last_mut() else {
                return Err(EditError::WrongKind("template call"));
            };
            let Some(p) = last.rfind(')') else {
                return Err(EditError::WrongKind("template call"));
            };
            let tail = last.split_off(p);
            call.parts.push(new);
            call.parts.push(CallPart::Verbatim(tail));
        }
    }
    Ok(())
}
