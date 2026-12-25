//! Model → source emission.
//!
//! In [`Mode::Preserve`] every node that still has a `src` range is copied
//! byte-for-byte from the original text (including the whitespace gaps between
//! blocks); only nodes without `src` are emitted from the model, idiomatically
//! (`*bold*`, `_emph_`, minimal escaping). [`Mode::Normalize`] ignores `src`
//! everywhere and re-emits the whole document from the model.
//!
//! Every re-emitted top-level block is verified by re-parsing it on its own
//! and comparing the canonical model; if that fails it is re-emitted in a
//! conservative style (function forms, escape everything), and if that fails
//! too the failure is reported.

use std::ops::Range;

use typst_syntax::{is_id_continue, link_prefix};

use crate::model::*;
use crate::project::project;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Preserve,
    Normalize,
}

#[derive(Debug, Clone, Default)]
pub struct EmitReport {
    /// Top-level blocks that were (re-)emitted from the model.
    pub dirty_blocks: usize,
    /// Blocks whose idiomatic emission did not re-parse to the same model and
    /// whose edited nodes were re-emitted conservatively (untouched nodes still
    /// copied).
    pub fallbacks: usize,
    /// Blocks where that also failed and the whole block was re-emitted
    /// conservatively, ignoring all source ranges.
    pub full_fallbacks: usize,
    /// Blocks where even the conservative emission failed verification.
    pub failures: Vec<String>,
    /// Output byte ranges of the re-emitted top-level blocks.
    pub dirty_ranges: Vec<Range<usize>>,
}

/// Emit with byte preservation of untouched nodes. Use the exact source
/// passed to [`crate::project()`]; invalid byte ranges may panic.
pub fn emit(doc: &Document, orig: &str) -> String {
    emit_with_report(doc, orig, Mode::Preserve).0
}

/// Re-emit the whole document from the model.
pub fn normalize(doc: &Document) -> String {
    emit_with_report(doc, "", Mode::Normalize).0
}

/// Reparse rewritten blocks and report verification failures. Preserve
/// mode requires the exact original source; normalize mode ignores it.
pub fn emit_with_report(doc: &Document, orig: &str, mode: Mode) -> (String, EmitReport) {
    let e = Emitter { orig, mode };
    let mut out = String::with_capacity(orig.len() + 64);
    let mut report = EmitReport::default();
    let ctx = Ctx::default();
    e.doc(doc, &mut out, &ctx, Some(&mut report));
    (out, report)
}

#[derive(Clone, Default)]
struct Ctx {
    /// Indentation for new lines inside the current document.
    indent: String,
    /// Indentation of the enclosing document (for trailing whitespace).
    outer: String,
    /// Escape everything and use function forms for edited nodes.
    conservative: bool,
    /// Ignore all `src` ranges (re-emit untouched nodes too).
    ignore_src: bool,
    /// Inside a term list term (escape `:`).
    term: bool,
    /// Output offset where the current block started (counts as line start).
    block_start: usize,
}

struct Emitter<'a> {
    orig: &'a str,
    mode: Mode,
}

fn wordy(c: Option<char>) -> bool {
    c.is_some_and(|c| c.is_alphanumeric())
}

fn last_char(s: &str) -> Option<char> {
    s.chars().next_back()
}

impl Emitter<'_> {
    fn copyable(&self, src: &Src, ctx: &Ctx) -> Option<Range<usize>> {
        match (self.mode, src) {
            (Mode::Preserve, Some(r)) if !ctx.ignore_src => Some(r.clone()),
            _ => None,
        }
    }

    fn doc(&self, doc: &Document, out: &mut String, ctx: &Ctx, mut top: Option<&mut EmitReport>) {
        // The indentation a block has in the source (from its preserved lead gap).
        let indent_of = |b: &Block| {
            let r = self.copyable(&b.lead.src, ctx)?;
            let gap = &self.orig[r];
            let tail = &gap[gap.rfind('\n')? + 1..];
            tail.chars()
                .all(|c| c == ' ' || c == '\t')
                .then(|| tail.to_owned())
        };
        let observed: Vec<Option<String>> = doc.blocks.iter().map(indent_of).collect();
        let outer = ctx;
        let mut prev_start = out.len();
        let n = doc.blocks.len();
        for (i, b) in doc.blocks.iter().enumerate() {
            // A block keeps its indentation; a new one follows its nearest preserved sibling.
            let adjusted;
            let indent = observed[i].clone().or_else(|| {
                (0..i)
                    .rev()
                    .chain(i + 1..n)
                    .find_map(|j| observed[j].clone())
            });
            let ctx = match indent {
                Some(indent) if indent != outer.indent => {
                    adjusted = Ctx {
                        indent,
                        ..outer.clone()
                    };
                    &adjusted
                }
                _ => outer,
            };
            let gap_start = out.len();
            self.gap(&b.lead, i == 0, false, out, ctx);
            // A preserved gap may no longer separate its (new) neighbours.
            let min = if i == 0 {
                0
            } else {
                min_breaks(&doc.blocks[i - 1], b)
            };
            if out[gap_start..].matches('\n').count() < min {
                out.truncate(gap_start);
                self.gap(
                    &Gap {
                        breaks: min as u8,
                        src: None,
                    },
                    false,
                    false,
                    out,
                    ctx,
                );
            }
            // After a list item, a line indented deeper than its marker would continue the item:
            // a sibling starts at the marker's column.
            if i > 0
                && matches!(doc.blocks[i - 1].kind, BlockKind::Item { .. })
                && let Some(nl) = out[gap_start..].rfind('\n')
            {
                let line = out[..prev_start].rfind('\n').map_or(0, |k| k + 1);
                // The marker's column (it may follow an outer marker: `- - a`).
                let marker: String = out[line..prev_start]
                    .chars()
                    .map(|c| if c == '\t' { c } else { ' ' })
                    .collect();
                if out[gap_start + nl + 1..].chars().count() > marker.chars().count() {
                    out.truncate(gap_start + nl + 1);
                    out.push_str(&marker);
                }
            }
            let start = out.len();
            prev_start = start;
            let dirty = self.copyable(&b.src, ctx).is_none();
            // A paragraph ending in a line break, then a newline: spaces after its `\` show
            // nothing and the caret cannot reach them (text typed after the break and deleted
            // again leaves one). Before a `]` they stay: `\]` would escape it.
            let after = doc.blocks.get(i + 1).map_or(&doc.trailing, |n| &n.lead);
            let trim = after.breaks > 0
                && matches!(&b.kind, BlockKind::Paragraph(v)
                    if v.last().is_some_and(|l| l.kind == InlineKind::Linebreak));
            let block = |out: &mut String, ctx: &Ctx| {
                self.block(b, out, ctx);
                if trim {
                    out.truncate(out.trim_end_matches(' ').len().max(start));
                }
            };
            block(out, ctx);
            if let Some(rep) = top.as_deref_mut()
                && dirty
            {
                rep.dirty_blocks += 1;
                if !verify(b, &out[start..]) {
                    rep.fallbacks += 1;
                    out.truncate(start);
                    let c = Ctx {
                        conservative: true,
                        ..ctx.clone()
                    };
                    block(out, &c);
                    if !verify(b, &out[start..]) {
                        rep.full_fallbacks += 1;
                        out.truncate(start);
                        let c = Ctx {
                            conservative: true,
                            ignore_src: true,
                            ..ctx.clone()
                        };
                        block(out, &c);
                    }
                    if !verify(b, &out[start..]) {
                        rep.failures.push(format!(
                            "{}: {:?}",
                            b.kind_name(),
                            truncate(&out[start..], 120)
                        ));
                    }
                }
                rep.dirty_ranges.push(start..out.len());
            }
        }
        self.gap(&doc.trailing, n == 0, true, out, ctx);
    }

    fn gap(&self, g: &Gap, first: bool, last: bool, out: &mut String, ctx: &Ctx) {
        if let Some(r) = self.copyable(&g.src, ctx) {
            out.push_str(&self.orig[r]);
            return;
        }
        let indent = if last { &ctx.outer } else { &ctx.indent };
        match g.breaks {
            0 if first || last => {}
            0 => out.push(' '),
            1 => {
                out.push('\n');
                out.push_str(indent);
            }
            _ => {
                out.push_str("\n\n");
                out.push_str(indent);
            }
        }
    }

    fn block(&self, b: &Block, out: &mut String, ctx: &Ctx) {
        if let Some(r) = self.copyable(&b.src, ctx) {
            out.push_str(&self.orig[r]);
            return;
        }
        let ctx = &Ctx {
            block_start: out.len(),
            ..ctx.clone()
        };
        match &b.kind {
            BlockKind::Paragraph(v) => self.inlines(v, out, ctx),
            BlockKind::Heading { level, body } => {
                out.push_str(&"=".repeat(*level));
                out.push(' ');
                self.inlines(body, out, ctx);
            }
            BlockKind::Item { marker, body } => {
                let m = match marker {
                    ItemMarker::Bullet => "-".to_string(),
                    ItemMarker::Numbered(None) => "+".to_string(),
                    ItemMarker::Numbered(Some(n)) => format!("{n}."),
                    ItemMarker::Term(term) => {
                        out.push_str("/ ");
                        let c = Ctx {
                            term: true,
                            ..ctx.clone()
                        };
                        self.inlines(term, out, &c);
                        ":".to_string()
                    }
                };
                out.push_str(&m);
                let width = if matches!(marker, ItemMarker::Term(_)) {
                    2
                } else {
                    m.len() + 1
                };
                if !body.blocks.is_empty() {
                    out.push(' ');
                }
                // Continuation lines go past the marker, wherever the item starts (`[- a`).
                let head = &out[..ctx.block_start];
                let line = &head[head.rfind('\n').map_or(0, |i| i + 1)..];
                let base = if line.chars().all(char::is_whitespace) {
                    line.to_owned()
                } else {
                    " ".repeat(line.chars().count())
                };
                let c = Ctx {
                    indent: format!("{base}{}", " ".repeat(width)),
                    outer: ctx.indent.clone(),
                    term: false,
                    ..ctx.clone()
                };
                self.doc(body, out, &c, None);
            }
            BlockKind::RawBlock { source } | BlockKind::Equation { source } => out.push_str(source),
            BlockKind::Image(c)
            | BlockKind::Figure(c)
            | BlockKind::Table(c)
            | BlockKind::TemplateApply(c)
            | BlockKind::Container(c) => self.call(c, out, ctx),
            BlockKind::PageBreak { args } => {
                out.push_str("#pagebreak(");
                out.push_str(args);
                out.push(')');
            }
            BlockKind::Island(i) => out.push_str(&i.text),
        }
        if let Some(l) = &b.label {
            out.push_str(" <");
            out.push_str(l);
            out.push('>');
        }
    }

    fn call(&self, c: &Call, out: &mut String, ctx: &Ctx) {
        for p in &c.parts {
            match p {
                CallPart::Verbatim(s) => out.push_str(s),
                CallPart::Arg(a) => {
                    if let Some(r) = self.copyable(&a.src, ctx) {
                        out.push_str(&self.orig[r]);
                        continue;
                    }
                    if let Some(r) = self.copyable(&a.head, ctx) {
                        out.push_str(&self.orig[r]);
                    } else if let Some(n) = &a.name {
                        out.push_str(n);
                        out.push_str(": ");
                    }
                    match &a.value {
                        ArgValue::Content(d) => {
                            out.push('[');
                            let c = Ctx {
                                indent: format!("{}  ", ctx.indent),
                                outer: ctx.indent.clone(),
                                term: false,
                                ..ctx.clone()
                            };
                            self.doc(d, out, &c, None);
                            out.push(']');
                        }
                        ArgValue::Call(c) => self.call(c, out, ctx),
                        ArgValue::Code(s) => out.push_str(s),
                    }
                }
            }
        }
    }

    // ---------------------------------------------------------------- inlines

    /// Up to two characters the inline will (most likely) start with.
    fn lookahead(&self, inl: &Inline, ctx: &Ctx) -> String {
        if let Some(r) = self.copyable(&inl.src, ctx) {
            return self.orig[r].chars().take(2).collect();
        }
        let s: String = match &inl.kind {
            InlineKind::Text(s) => s.chars().take(2).collect(),
            InlineKind::Space { .. } => " ".into(),
            InlineKind::Linebreak | InlineKind::Escape(_) => "\\".into(),
            InlineKind::Shorthand(s) => s.chars().take(2).collect(),
            InlineKind::SmartQuote { double: true } => "\"".into(),
            InlineKind::SmartQuote { double: false } => "'".into(),
            InlineKind::Strong(_) => "*".into(),
            InlineKind::Emph(_) => "_".into(),
            InlineKind::Raw { source } | InlineKind::Math { source } => {
                source.chars().take(2).collect()
            }
            InlineKind::Link { url, body: None } => url.chars().take(2).collect(),
            InlineKind::Link { .. } => "#l".into(),
            InlineKind::Ref { .. } => "@".into(),
            InlineKind::Label(_) => "<".into(),
            InlineKind::Mark { .. } | InlineKind::Styled { .. } | InlineKind::Island { .. } => {
                "#".into()
            }
            InlineKind::Comment(c) => c.chars().take(2).collect(),
        };
        s
    }

    fn inlines(&self, v: &[Inline], out: &mut String, ctx: &Ctx) {
        let unmatched = unmatched_brackets(v);
        for (i, inl) in v.iter().enumerate() {
            let next = v
                .get(i + 1)
                .map(|n| self.lookahead(n, ctx))
                .unwrap_or_default();
            let start = out.len();
            match &inl.kind {
                // Text is copied only if none of its brackets became unmatched
                // in this sequence (moved into or out of a mark).
                InlineKind::Text(s) => {
                    let esc: Vec<usize> = unmatched
                        .iter()
                        .filter(|(j, _)| *j == i)
                        .map(|(_, c)| *c)
                        .collect();
                    match self.copyable(&inl.src, ctx) {
                        Some(r) if esc.is_empty() => out.push_str(&self.orig[r]),
                        _ => self.text(s, &next, &esc, out, ctx),
                    }
                }
                _ => self.inline(inl, &next, out, ctx),
            }
            // An embedded expression must not swallow what follows.
            let piece = &out[start..];
            if piece.starts_with('#') && !piece.ends_with(';') {
                let mut nc = next.chars();
                let (n1, n2) = (nc.next(), nc.next());
                let needs = match n1 {
                    // `#f[x];` swallows the `;`: a doubled one keeps it.
                    Some('[' | '(' | ';') => true,
                    Some('.') => n2.is_some_and(|c| c.is_alphabetic() || c == '_'),
                    Some(c) => is_id_continue(c) && last_char(piece).is_some_and(is_id_continue),
                    None => false,
                };
                if needs {
                    out.push(';');
                }
            }
        }
    }

    fn inline(&self, inl: &Inline, next: &str, out: &mut String, ctx: &Ctx) {
        if let Some(r) = self.copyable(&inl.src, ctx)
            // A soft break copied into a deeper block (a paragraph made a list item) would
            // end it: re-indent unless the source already has the indentation.
            && (inl.kind != InlineKind::Space { newline: true } || self.orig[r.clone()].rsplit('\n').next().is_some_and(|t| t.starts_with(ctx.indent.as_str())))
        {
            out.push_str(&self.orig[r.clone()]);
            // A line break before text typed after it: right before the text, its `\` would
            // escape the text's first character (`\W`), and the whole block would fall back to
            // being written anew.
            if inl.kind == InlineKind::Linebreak
                && self.orig[r].ends_with('\\')
                && next.chars().next().is_some_and(|c| !c.is_whitespace())
            {
                out.push(' ');
            }
            return;
        }
        let next1 = next.chars().next();
        match &inl.kind {
            InlineKind::Text(s) => self.text(s, next, &[], out, ctx),
            InlineKind::Space { newline: true } => {
                out.push('\n');
                out.push_str(&ctx.indent);
            }
            InlineKind::Space { newline: false } => out.push(' '),
            InlineKind::Linebreak => {
                out.push('\\');
                // Also at the end of a sequence: a `]` right after it would be escaped.
                if next1.is_none_or(|c| !c.is_whitespace()) {
                    out.push(' ');
                }
            }
            InlineKind::Escape(c) => {
                if c.is_whitespace() || c.is_control() {
                    out.push_str(&format!("\\u{{{:x}}}", *c as u32));
                } else {
                    out.push('\\');
                    out.push(*c);
                }
            }
            InlineKind::Shorthand(s) => out.push_str(s),
            InlineKind::SmartQuote { double } => out.push(if *double { '"' } else { '\'' }),
            InlineKind::Strong(body) => self.delimited(body, '*', "strong", next1, out, ctx),
            InlineKind::Emph(body) => self.delimited(body, '_', "emph", next1, out, ctx),
            InlineKind::Raw { source } | InlineKind::Math { source } => out.push_str(source),
            InlineKind::Link { url, body } => {
                let auto = !ctx.conservative
                    && body.is_none()
                    && (url.starts_with("http://") || url.starts_with("https://"))
                    && link_prefix(url) == (url.as_str(), true)
                    && next1.is_none_or(char::is_whitespace);
                if auto {
                    out.push_str(url);
                } else {
                    out.push_str("#link(");
                    out.push_str(&string_lit(url));
                    out.push(')');
                    if let Some(b) = body {
                        self.bracketed(b, out, ctx);
                    }
                }
            }
            InlineKind::Ref { target, supplement } => {
                let mut nc = next.chars();
                let (n1, n2) = (nc.next(), nc.next());
                let label_char = |c: char| is_id_continue(c) || c == '.' || c == ':';
                let swallows = match n1 {
                    Some('.' | ':') => n2.is_some_and(label_char),
                    Some('[') => supplement.is_none(),
                    Some(c) => is_id_continue(c),
                    None => false,
                };
                let valid = !target.is_empty()
                    && target.chars().all(label_char)
                    && !target.ends_with(['.', ':']);
                if supplement.is_none() && (ctx.conservative || swallows || !valid) {
                    out.push_str("#ref(<");
                    out.push_str(target);
                    out.push_str(">)");
                } else {
                    out.push('@');
                    out.push_str(target);
                    if let Some(s) = supplement {
                        self.bracketed(s, out, ctx);
                    }
                }
            }
            InlineKind::Label(l) => {
                out.push('<');
                out.push_str(l);
                out.push('>');
            }
            InlineKind::Mark { mark, args, body } => {
                out.push('#');
                out.push_str(mark.name());
                if !args.is_empty() {
                    out.push('(');
                    out.push_str(args);
                    out.push(')');
                }
                self.bracketed(body, out, ctx);
            }
            InlineKind::Styled { args, body } => {
                out.push_str("#text");
                if !args.is_empty() {
                    out.push('(');
                    out.push_str(args);
                    out.push(')');
                }
                self.bracketed(body, out, ctx);
            }
            InlineKind::Comment(c) => out.push_str(c),
            InlineKind::Island { text, .. } => out.push_str(text),
        }
    }

    fn bracketed(&self, body: &[Inline], out: &mut String, ctx: &Ctx) {
        out.push('[');
        self.inlines(body, out, ctx);
        out.push(']');
    }

    /// `*body*` / `_body_` when the delimiters are unambiguous in context,
    /// otherwise `#strong[body]` / `#emph[body]`.
    fn delimited(
        &self,
        body: &[Inline],
        delim: char,
        func: &str,
        next: Option<char>,
        out: &mut String,
        ctx: &Ctx,
    ) {
        let pos = out.len();
        let prev = last_char(out);
        let nested_same = body.iter().any(|i| {
            matches!(
                (&i.kind, delim),
                (InlineKind::Strong(_), '*') | (InlineKind::Emph(_), '_')
            )
        });
        if !ctx.conservative && !body.is_empty() && !nested_same {
            out.push(delim);
            self.inlines(body, out, ctx);
            let inner = &out[pos + delim.len_utf8()..];
            let first = inner.chars().next();
            let last = last_char(inner);
            let ok = !inner.is_empty()
                // `/*` and `*/` are comment delimiters.
                && !(delim == '*' && (prev == Some('/') || first == Some('/')))
                // An auto link would swallow the closing delimiter.
                && !matches!(body.last(), Some(Inline { kind: InlineKind::Link { body: None, .. }, .. }))
                && !(wordy(prev) && wordy(first))
                && !(wordy(last) && wordy(next))
                && last != Some('\\')
                && next != Some('/');
            if ok {
                out.push(delim);
                return;
            }
            out.truncate(pos);
        }
        out.push('#');
        out.push_str(func);
        self.bracketed(body, out, ctx);
    }

    /// Escape text minimally for its position.
    fn text(&self, s: &str, next: &str, unmatched: &[usize], out: &mut String, ctx: &Ctx) {
        let line_start = {
            let tail = out[ctx.block_start..].trim_end_matches([' ', '\t']);
            tail.is_empty() || tail.ends_with('\n')
        };
        let chars: Vec<char> = s.chars().chain(next.chars()).collect();
        let len = s.chars().count();
        let mut prev = last_char(out);
        let ws_or_end = |c: Option<&char>| c.is_none_or(|c| c.is_whitespace());
        for i in 0..len {
            let c = chars[i];
            let n = chars.get(i + 1).copied();
            let at_start = i == 0 && line_start;
            let esc = if ctx.conservative {
                matches!(
                    c,
                    '\\' | '*'
                        | '_'
                        | '`'
                        | '$'
                        | '#'
                        | '~'
                        | '@'
                        | '<'
                        | '>'
                        | '['
                        | ']'
                        | '/'
                        | '-'
                        | '.'
                        | '+'
                        | '='
                        | ':'
                        | '\''
                        | '"'
                )
            } else {
                match c {
                    '\\' | '`' | '$' | '#' | '~' => true,
                    '*' => n == Some('/') || !(wordy(prev) && wordy(n)),
                    '_' => !(wordy(prev) && wordy(n)),
                    '@' | '<' => n.is_some_and(is_id_continue),
                    '[' | ']' => unmatched.contains(&i),
                    '/' => {
                        matches!(n, Some('/' | '*')) || (at_start && ws_or_end(chars.get(i + 1)))
                    }
                    '-' => {
                        matches!(n, Some('-' | '?'))
                            || n.is_some_and(char::is_numeric)
                            || (at_start && ws_or_end(chars.get(i + 1)))
                    }
                    '.' => {
                        (n == Some('.') && chars.get(i + 2) == Some(&'.'))
                            || (line_start
                                && i > 0
                                && chars[..i].iter().all(char::is_ascii_digit)
                                && ws_or_end(chars.get(i + 1)))
                    }
                    '+' => at_start && ws_or_end(chars.get(i + 1)),
                    '=' => {
                        at_start && {
                            let mut j = i;
                            while chars.get(j) == Some(&'=') {
                                j += 1;
                            }
                            ws_or_end(chars.get(j))
                        }
                    }
                    ':' => ctx.term,
                    _ => false,
                }
            };
            if esc {
                out.push('\\');
            }
            out.push(c);
            prev = Some(c);
        }
    }
}

/// Line breaks needed between two adjacent blocks so they stay separate:
/// two paragraphs need a blank line, and nothing may share a line with
/// preceding markup (it would become part of it).
pub fn min_breaks(prev: &Block, cur: &Block) -> usize {
    // A same-line comment after a heading or list item stays outside of it.
    let comment = matches!(&cur.kind, BlockKind::Island(i) if i.kind == IslandKind::Comment);
    match (&prev.kind, &cur.kind) {
        (BlockKind::Paragraph(_), BlockKind::Paragraph(_)) => 2,
        (BlockKind::Paragraph(_), _) => 1,
        (BlockKind::Heading { .. } | BlockKind::Item { .. }, _) if !comment => 1,
        _ => 0,
    }
}

/// Brackets in Text nodes of one inline sequence that have no partner there,
/// as (inline index, char index). Typst balances brackets per markup sequence.
fn unmatched_brackets(v: &[Inline]) -> Vec<(usize, usize)> {
    let mut open = Vec::new();
    let mut out = Vec::new();
    for (i, inl) in v.iter().enumerate() {
        if let InlineKind::Text(s) = &inl.kind {
            for (c, ch) in s.chars().enumerate() {
                match ch {
                    '[' => open.push((i, c)),
                    ']' if open.pop().is_none() => out.push((i, c)),
                    _ => {}
                }
            }
        }
    }
    out.extend(open);
    out
}

fn string_lit(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Does `emitted` re-parse (standalone) to the same block?
fn verify(b: &Block, emitted: &str) -> bool {
    let d = project(emitted);
    d.blocks.len() == 1
        && d.blocks[0].label == b.label
        && canonical_kind(&d.blocks[0].kind) == canonical_kind(&b.kind)
}

pub(crate) fn truncate(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        format!("{}…", s.chars().take(n).collect::<String>())
    }
}
