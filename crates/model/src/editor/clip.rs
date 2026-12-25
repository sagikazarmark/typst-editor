//! Copy and paste.
//!
//! Copying makes the selection a Typst fragment: exact (formatting, lists, tables, math, code),
//! for pasting into an editor again. HTML and plain text of it go to other apps. Pasting parses a
//! fragment and inserts its blocks as one edit: its first paragraph joins the text before the
//! caret and its last the text after. Formatted text from other apps is made a fragment first
//! ([`typst_of`]).

use std::collections::HashSet;

use super::*;
use crate::emit::normalize;

/// The selection, for the clipboard.
#[derive(Clone, Debug, PartialEq)]
pub struct Clip {
    /// Typst source, including selected spaces at the edges of the fragment.
    pub typst: String,
    /// For apps that paste formatted text.
    pub html: String,
    pub text: String,
}

/// A block of formatted text from another app (its HTML, simplified by the page).
#[derive(Clone, Debug, PartialEq)]
pub enum RichBlock {
    Paragraph(Vec<Run>),
    Heading(usize, Vec<Run>),
    /// A list item; `depth` 0 is the outermost list.
    Item {
        ordered: bool,
        depth: usize,
        runs: Vec<Run>,
    },
    /// Rows of cells; the first row is a header row if `header`.
    Table {
        rows: Vec<Vec<Vec<Run>>>,
        header: bool,
    },
    /// Preformatted text.
    Code(String),
}

/// Text with one set of formatting. A newline in it is a line break.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Run {
    pub text: String,
    /// Of [`TOGGLEABLE`]; others are ignored.
    pub marks: Marks,
    pub link: Option<String>,
}

impl Editor {
    /// The selection for the clipboard; None if it is empty.
    /// The caret on an atom line (a selected figure, table or code) copies its block.
    pub fn copy(&self, selection: Selection) -> Option<Clip> {
        let (a, b) = self.clamp_selection(selection).ordered();
        let blocks = if a == b {
            let Target::Atom(path) = &self.lines.get(a.line)?.target else {
                return None;
            };
            let block = block_ref(&self.doc, path)?.clone();
            // A nested block loses its indentation: its source can't be copied as is.
            vec![if path.len() > 1 {
                detached(block)
            } else {
                block
            }]
        } else {
            self.slice_doc(&self.doc, &[], a, b, &mut Vec::new())
        };
        if blocks.is_empty() {
            return None;
        }
        let doc = assemble(blocks);
        // Untouched blocks keep their source bytes; cut paragraphs are written anew.
        let (typst, _) = emit_with_report(&doc, &self.text, Mode::Preserve);
        Some(Clip {
            typst,
            html: html(&doc),
            text: plain(&doc),
        })
    }

    /// The lines of the blocks a selection takes whole that are not text (code, a figure, a
    /// container with its content), as (first, last) line spans: what a view shows as selected
    /// besides the selected text, so it shows what copy, cut and Delete take.
    pub fn taken(&self, selection: Selection) -> Vec<(usize, usize)> {
        let (a, b) = self.clamp_selection(selection).ordered();
        let mut whole = Vec::new();
        if a == b {
            if let Some(Target::Atom(path)) = self.lines.get(a.line).map(|l| &l.target) {
                whole.push(path.clone());
            }
        } else {
            self.slice_doc(&self.doc, &[], a, b, &mut whole);
        }
        let mut out = Vec::new();
        for path in whole {
            self.untexted(&path, &mut out);
        }
        out
    }

    /// The spans of the block at `path`, or of the blocks in it, that are not text.
    fn untexted(&self, path: &[usize], out: &mut Vec<(usize, usize)>) {
        let Some(block) = block_ref(&self.doc, path) else {
            return;
        };
        match &block.kind {
            BlockKind::Paragraph(_) | BlockKind::Heading { .. } => {}
            BlockKind::Item { body, .. } => {
                for i in 0..body.blocks.len() {
                    self.untexted(&[path, &[0, i]].concat(), out);
                }
            }
            _ => out.extend(self.spans.get(path).copied()),
        }
    }

    /// The part of line `l` from `a` to `b`, if the selection takes anything of it. Lines
    /// without text (code, a table's own line) are taken when the selection starts before them.
    fn covered(&self, l: usize, a: Pos, b: Pos) -> Option<Range<usize>> {
        if l < a.line || l > b.line {
            return None;
        }
        let len = self.lines[l].len;
        let s = if l == a.line { a.offset.min(len) } else { 0 };
        let e = if l == b.line { b.offset.min(len) } else { len };
        let taken = if a.line == b.line {
            s < e
        } else if l == b.line {
            e > 0
        } else {
            s < len || len == 0
        };
        taken.then_some(s..e)
    }

    fn whole(&self, l: usize, a: Pos, b: Pos) -> bool {
        self.covered(l, a, b)
            .is_some_and(|r| r.start == 0 && r.end == self.lines[l].len)
    }

    /// The selected part of the blocks of `doc` (at `prefix`). The paths of the blocks taken
    /// whole go into `whole`.
    fn slice_doc(
        &self,
        doc: &Document,
        prefix: &[usize],
        a: Pos,
        b: Pos,
        whole: &mut Vec<Path>,
    ) -> Vec<Block> {
        let mut out = Vec::new();
        for (i, block) in doc.blocks.iter().enumerate() {
            let path = [prefix, &[i]].concat();
            let Some(&(first, last)) = self.spans.get(&path) else {
                continue;
            };
            if !(first..=last).any(|l| self.covered(l, a, b).is_some()) {
                continue;
            }
            // A nested block loses its indentation: its source can't be copied as is.
            let copy = |b: &Block| {
                if prefix.is_empty() {
                    b.clone()
                } else {
                    detached(b.clone())
                }
            };
            if (first..=last).all(|l| self.whole(l, a, b)) {
                whole.push(path);
                out.push(copy(block));
                continue;
            }
            match &block.kind {
                BlockKind::Paragraph(v) | BlockKind::Heading { body: v, .. } => {
                    let Some(r) = self.covered(first, a, b) else {
                        continue;
                    };
                    let mut f = Flat::of(v);
                    f.split_off(r.end);
                    let part = f.split_off(r.start).rebuild();
                    out.push(Block::new(match &block.kind {
                        BlockKind::Heading { level, .. } => BlockKind::Heading {
                            level: *level,
                            body: part,
                        },
                        _ => BlockKind::Paragraph(part),
                    }));
                }
                BlockKind::Item { marker, body } => {
                    let at = [path.as_slice(), &[0]].concat();
                    let mut inner = self.slice_doc(body, &at, a, b, whole);
                    // A word or an interior range is inline. Keep the marker for
                    // a multi-word prefix, a whole item or a selection across lines.
                    let inline = a.line == b.line
                        && !self.whole(first, a, b)
                        && (a.offset > 0
                            || !self.lines[first]
                                .plain()
                                .chars()
                                .take(b.offset)
                                .any(char::is_whitespace));
                    if self.covered(first, a, b).is_none() || inline {
                        out.extend(inner);
                    } else if !inner.is_empty() {
                        inner[0].lead = Gap::default();
                        out.push(Block::new(BlockKind::Item {
                            marker: marker.clone(),
                            body: Document {
                                blocks: inner,
                                trailing: Gap::default(),
                            },
                        }));
                    }
                }
                _ => {
                    // Within its content documents (table cells, a caption): what is selected
                    // in each, in order. Otherwise (the selection goes on outside the block, or
                    // starts on its own line) the whole block.
                    let hole = |p: Pos| {
                        let t = self.lines[p.line].target.path()?;
                        (t.len() > path.len() && t.starts_with(&path)).then(|| t[path.len()])
                    };
                    match (hole(a), hole(b)) {
                        (Some(h), Some(k)) => {
                            let docs = child_docs(block);
                            for (i, d) in docs.iter().enumerate().take(k + 1).skip(h) {
                                let at = [path.as_slice(), &[i]].concat();
                                out.extend(self.slice_doc(d, &at, a, b, whole));
                            }
                        }
                        _ => {
                            whole.push(path);
                            out.push(copy(block));
                        }
                    }
                }
            }
        }
        out
    }

    /// Paste a Typst fragment at `at`. Returns the caret after it.
    pub(super) fn paste(&mut self, at: Loc, typst: &str) -> Result<Loc, EditError> {
        let mut blocks: Vec<Block> = project(typst).blocks.into_iter().map(foreign).collect();
        // Projection treats leading space as indentation. Inside a line it is selected
        // text instead; paste_inlines will collapse it if it meets another space.
        if matches!(at, Loc::Text(_, 1..)) && typst.starts_with(' ') {
            let space = Inline::text(" ");
            match blocks.first_mut().map(|b| &mut b.kind) {
                Some(BlockKind::Paragraph(v)) => v.insert(0, space),
                None => return self.paste_inlines(at, &[space]),
                _ => {}
            }
        }
        // Text alone goes into the line at the caret.
        if let [
            Block {
                kind: BlockKind::Paragraph(v),
                ..
            },
        ] = blocks.as_slice()
        {
            return self.paste_inlines(at, v);
        }
        if blocks.is_empty() {
            return Ok(at);
        }
        let mut at = self.after_atom(at);
        if let BlockKind::Paragraph(v) = &blocks[0].kind {
            at = self.paste_inlines(at, &v.clone())?;
            blocks.remove(0);
        }
        // The rest goes after the caret's line: split it there.
        let mut tail: Option<Path> = None;
        // The line the caret was at the start of: it stays after what is pasted.
        let mut rest: Option<Path> = None;
        let mut list: Option<ItemMarker> = None;
        let (parent, mut index) = match at {
            Loc::Text(path, off) => {
                if let Some(item) = self.item_of_first_para(&path)
                    && let Some(BlockKind::Item { marker, .. }) =
                        block_ref(&self.doc, &item).map(|b| &b.kind)
                {
                    list = Some(next_marker(marker));
                }
                let block = self
                    .item_of_first_para(&path)
                    .unwrap_or_else(|| path.clone());
                match self.split(Loc::Text(path.clone(), off))? {
                    Loc::Text(new, _) => {
                        // The text after the caret went to a new block (or item).
                        let block = self.item_of_first_para(&new).unwrap_or_else(|| new.clone());
                        tail = Some(new);
                        split_path(&block)
                    }
                    _ => {
                        let at = self.take_phantom()?;
                        // An empty line before the line's block: the caret was at its start.
                        if at == split_path(&block) {
                            rest = Some(path);
                        }
                        at
                    }
                }
            }
            Loc::Phantom => self.take_phantom()?,
            Loc::EmptyItem(item) => {
                let (parent, index) = split_path(&item);
                (parent, index + 1)
            }
            Loc::EmptyDoc(doc) => (doc, 0),
            Loc::Atom(_) => return Err(EditError::NotEditable),
        };
        let n = blocks.len();
        let mut caret = None;
        for (k, mut block) in blocks.into_iter().enumerate() {
            if k + 1 == n
                && let (Some(t), BlockKind::Paragraph(v)) = (&tail, &block.kind)
            {
                // The last paragraph takes the text after the caret.
                let piece = Flat::of(v);
                let end = self.with_flat(t, |f| {
                    let right = std::mem::replace(f, piece);
                    let end = f.segs.len();
                    f.append(right);
                    f.clean_space(end);
                    end
                })?;
                return Ok(Loc::Text(t.clone(), end));
            }
            // Paragraphs pasted into a list become items of it.
            if let (Some(marker), BlockKind::Paragraph(_)) = (&list, &block.kind) {
                block = Block::new(BlockKind::Item {
                    marker: marker.clone(),
                    body: Document {
                        blocks: vec![Block {
                            lead: Gap::default(),
                            ..block
                        }],
                        trailing: Gap::default(),
                    },
                });
            }
            let path = self.insert_block(&parent, index, block)?;
            index += 1;
            for t in [&mut tail, &mut rest].into_iter().flatten() {
                t[parent.len()] += 1;
            }
            caret = Some(self.end_of(&path));
        }
        // The caret goes before the text after the caret (after a table, say), or to the end of
        // what was pasted. Not on an atom (a table, a figure), which would select it: before the
        // line it was pasted at the start of, or on an empty line after it, as Enter on a
        // selected one leaves it.
        let end = match (tail, caret) {
            (Some(t), _) => Loc::Text(t, 0),
            (None, Some(c)) => c,
            (None, None) => self.end_of(&[parent, vec![index.saturating_sub(1)]].concat()),
        };
        Ok(match (end, rest) {
            (Loc::Atom(_), Some(r)) => Loc::Text(r, 0),
            (end, _) => self.after_atom(end),
        })
    }

    fn take_phantom(&mut self) -> Result<(Path, usize), EditError> {
        let ph = self.phantom.take().ok_or(EditError::NotEditable)?;
        Ok((ph.parent, ph.index))
    }

    /// Formatted text into the line at `at`. Returns the caret after it.
    fn paste_inlines(&mut self, at: Loc, v: &[Inline]) -> Result<Loc, EditError> {
        let piece = Flat::of(v);
        if piece.segs.is_empty() {
            return Ok(at);
        }
        match self.after_atom(at) {
            Loc::Text(path, off) => {
                let end = self.with_flat(&path, |f| {
                    let off = off.min(f.segs.len());
                    let right = f.split_off(off);
                    f.append(piece);
                    // Spaces Typst would collapse where the pieces meet.
                    f.clean_space(off);
                    let end = f.segs.len();
                    f.append(right);
                    f.clean_space(end);
                    end
                })?;
                Ok(Loc::Text(path, end))
            }
            at => self.new_text_block(at, piece),
        }
    }

    /// The end of the block at `path`: of its last text, or the block itself.
    fn end_of(&self, path: &[usize]) -> Loc {
        match block_ref(&self.doc, path).map(|b| &b.kind) {
            Some(BlockKind::Paragraph(v) | BlockKind::Heading { body: v, .. }) => {
                Loc::Text(path.to_vec(), Flat::of(v).segs.len())
            }
            Some(BlockKind::Item { body, .. }) => match body.blocks.len() {
                0 => Loc::EmptyItem(path.to_vec()),
                n => self.end_of(&[path, &[0, n - 1]].concat()),
            },
            _ => Loc::Atom(path.to_vec()),
        }
    }
}

impl Target {
    fn path(&self) -> Option<&Path> {
        match self {
            Target::Block(p) | Target::EmptyItem(p) | Target::Atom(p) | Target::EmptyDoc(p) => {
                Some(p)
            }
            Target::Phantom => None,
        }
    }
}

/// Blocks as a fragment: separated as Typst needs, the first at its start.
fn assemble(mut blocks: Vec<Block>) -> Document {
    let mut prev_item = false;
    for (i, b) in blocks.iter_mut().enumerate() {
        let item = matches!(b.kind, BlockKind::Item { .. });
        b.lead = Gap {
            breaks: match i {
                0 => 0,
                _ if item && prev_item => 1,
                _ => 2,
            },
            src: None,
        };
        prev_item = item;
    }
    let mut doc = Document {
        blocks,
        trailing: Gap::default(),
    };
    fix_separators(&mut doc);
    doc
}

/// A block of another source: nothing of it can be copied from this one.
fn foreign(b: Block) -> Block {
    fn call(c: &mut Call) {
        for p in &mut c.parts {
            if let CallPart::Arg(a) = p {
                a.head = None;
                a.src = None;
                if let ArgValue::Call(c) = &mut a.value {
                    call(c);
                }
            }
        }
    }
    fn block(b: &mut Block) {
        match &mut b.kind {
            BlockKind::Image(c)
            | BlockKind::Figure(c)
            | BlockKind::Table(c)
            | BlockKind::TemplateApply(c)
            | BlockKind::Container(c) => call(c),
            BlockKind::Item { body, .. } => body.blocks.iter_mut().for_each(block),
            _ => {}
        }
        let mut n = 0;
        while let Some(d) = hole_mut(b, n) {
            d.blocks.iter_mut().for_each(block);
            n += 1;
        }
    }
    let mut b = detached(b);
    block(&mut b);
    b
}

// --- Formatted text from other apps ---------------------------------------------------------------

/// Typst source for formatted text from another app.
pub fn typst_of(blocks: &[RichBlock]) -> String {
    let mut doc = Document::default();
    for b in blocks {
        let block = match b {
            RichBlock::Paragraph(runs) => {
                let v = inlines_of(runs);
                if v.is_empty() {
                    continue;
                }
                BlockKind::Paragraph(v)
            }
            RichBlock::Heading(level, runs) => {
                let v = inlines_of(runs);
                if v.is_empty() {
                    continue;
                }
                BlockKind::Heading {
                    level: (*level).clamp(1, 6),
                    body: v,
                }
            }
            RichBlock::Item {
                ordered,
                depth,
                runs,
            } => {
                let marker = if *ordered {
                    ItemMarker::Numbered(None)
                } else {
                    ItemMarker::Bullet
                };
                let mut body = Vec::new();
                let v = inlines_of(runs);
                if !v.is_empty() {
                    body.push(Block::new(BlockKind::Paragraph(v)));
                }
                // Into the last item `depth` levels down (as deep as there are items).
                push_nested(
                    &mut doc,
                    *depth,
                    Block::new(BlockKind::Item {
                        marker,
                        body: Document {
                            blocks: body,
                            trailing: Gap::default(),
                        },
                    }),
                );
                continue;
            }
            RichBlock::Table { rows, header } => {
                let Some(b) = table_of(rows, *header) else {
                    continue;
                };
                doc.blocks.push(b);
                continue;
            }
            RichBlock::Code(text) => {
                let text = text.trim_end_matches('\n');
                // A fence longer than any run of backticks in the code.
                let longest = text.split(|c| c != '`').map(str::len).max().unwrap_or(0);
                let fence = "`".repeat(longest.max(2) + 1);
                BlockKind::RawBlock {
                    source: format!("{fence}\n{text}\n{fence}"),
                }
            }
        };
        doc.blocks.push(Block::new(block));
    }
    separate(&mut doc, false);
    normalize(&doc).trim().to_owned()
}

/// Leading breaks for built blocks: none first, a line between items, a blank line otherwise.
fn separate(doc: &mut Document, in_item: bool) {
    let mut prev_item = false;
    for (i, b) in doc.blocks.iter_mut().enumerate() {
        let item = matches!(b.kind, BlockKind::Item { .. });
        let breaks = match i {
            0 => 0,
            _ if item && (prev_item || in_item) => 1,
            _ => 2,
        };
        b.lead = Gap { breaks, src: None };
        if let BlockKind::Item { body, .. } = &mut b.kind {
            separate(body, true);
        }
        prev_item = item;
    }
    fix_separators(doc);
}

fn inlines_of(runs: &[Run]) -> Vec<Inline> {
    let mut f = Flat::default();
    for r in runs {
        for (i, part) in r.text.split('\n').enumerate() {
            if i > 0 {
                let k = f.segs.len();
                f.insert_node(k, Inline::new(InlineKind::Linebreak));
            }
            let start = f.segs.len();
            f.insert_text(start, part, Some(r.marks & TOGGLEABLE));
            if let Some(url) = r.link.as_ref().filter(|u| !u.trim().is_empty())
                && f.segs.len() > start
            {
                // Spaces at its edges stay outside the link.
                let mut a = start;
                let mut end = f.segs.len();
                while a < end && f.segs[a].is_plain_space() {
                    a += 1;
                }
                while end > a && f.segs[end - 1].is_plain_space() {
                    end -= 1;
                }
                f.wrap(
                    a..end,
                    InlineKind::Link {
                        url: url.trim().to_owned(),
                        body: Some(Vec::new()),
                    },
                );
            }
        }
    }
    // A break at the end shows nothing; neither does a trailing space.
    while f.segs.last().is_some_and(Seg::is_space) {
        f.segs.pop();
    }
    f.rebuild()
}

fn table_of(rows: &[Vec<Vec<Run>>], header: bool) -> Option<Block> {
    let columns = rows.iter().map(Vec::len).max().filter(|&n| n > 0)?;
    let cell = |runs: &Vec<Run>| {
        let doc = Document {
            blocks: vec![Block {
                lead: Gap::default(),
                ..Block::new(BlockKind::Paragraph(inlines_of(runs)))
            }],
            trailing: Gap::default(),
        };
        format!("[{}]", normalize(&doc).trim())
    };
    let row = |r: &Vec<Vec<Run>>| {
        let mut cells: Vec<String> = r.iter().map(cell).collect();
        cells.resize(columns, "[]".into());
        cells.join(", ")
    };
    let mut s = format!("#table(\n  columns: (1fr,) * {columns},\n");
    for (i, r) in rows.iter().enumerate() {
        if i == 0 && header {
            s.push_str(&format!("  table.header({}),\n", row(r)));
        } else {
            s.push_str(&format!("  {},\n", row(r)));
        }
    }
    s.push(')');
    project(&s).blocks.into_iter().next().map(foreign)
}

// --- For other apps -------------------------------------------------------------------------------

fn esc(s: &str, out: &mut String) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c => out.push(c),
        }
    }
}

/// The text of raw source: without its backticks (and a block's language tag).
fn raw_text(source: &str) -> String {
    let n = source.chars().take_while(|&c| c == '`').count();
    if source.len() < 2 * n {
        return source.to_owned();
    }
    let inner = &source[n..source.len() - n];
    if n < 3 {
        return inner.to_owned();
    }
    let inner = match inner.split_once('\n') {
        Some((tag, rest)) if !tag.contains(char::is_whitespace) => rest,
        _ => inner.trim_start_matches(|c: char| !c.is_whitespace()),
    };
    inner.trim_end_matches(['\n', ' ']).to_owned()
}

fn html(doc: &Document) -> String {
    let mut out = String::new();
    html_doc(doc, &mut out);
    out
}

fn html_doc(doc: &Document, out: &mut String) {
    let mut list: Option<&'static str> = None;
    for b in &doc.blocks {
        let tag = match &b.kind {
            BlockKind::Item {
                marker: ItemMarker::Numbered(_),
                ..
            } => Some("ol"),
            BlockKind::Item { .. } => Some("ul"),
            _ => None,
        };
        if list != tag {
            if let Some(t) = list {
                out.push_str(&format!("</{t}>"));
            }
            if let Some(t) = tag {
                let start = match &b.kind {
                    BlockKind::Item {
                        marker: ItemMarker::Numbered(Some(n)),
                        ..
                    } if *n != 1 => format!(" start=\"{n}\""),
                    _ => String::new(),
                };
                out.push_str(&format!("<{t}{start}>"));
            }
            list = tag;
        }
        html_block(b, out);
    }
    if let Some(t) = list {
        out.push_str(&format!("</{t}>"));
    }
}

fn html_block(b: &Block, out: &mut String) {
    match &b.kind {
        BlockKind::Paragraph(v) => {
            out.push_str("<p>");
            html_inlines(v, out);
            out.push_str("</p>");
        }
        BlockKind::Heading { level, body } => {
            let h = (*level).min(6);
            out.push_str(&format!("<h{h}>"));
            html_inlines(body, out);
            out.push_str(&format!("</h{h}>"));
        }
        BlockKind::Item { marker, body } => {
            out.push_str("<li>");
            if let ItemMarker::Term(t) = marker {
                out.push_str("<strong>");
                html_inlines(t, out);
                out.push_str("</strong> ");
            }
            // The item's own text without a paragraph around it.
            let mut rest = body.blocks.as_slice();
            if let Some(BlockKind::Paragraph(v)) = rest.first().map(|b| &b.kind) {
                html_inlines(v, out);
                rest = &rest[1..];
            }
            html_doc(
                &Document {
                    blocks: rest.to_vec(),
                    trailing: Gap::default(),
                },
                out,
            );
            out.push_str("</li>");
        }
        BlockKind::Table(_) | BlockKind::Figure(_) => {
            if let Some(rows) = table_rows(b) {
                out.push_str("<table><tbody>");
                for row in rows {
                    out.push_str("<tr>");
                    for c in row {
                        let t = if c.header { "th" } else { "td" };
                        out.push_str(&format!("<{t}"));
                        if c.colspan > 1 {
                            out.push_str(&format!(" colspan=\"{}\"", c.colspan));
                        }
                        if c.rowspan > 1 {
                            out.push_str(&format!(" rowspan=\"{}\"", c.rowspan));
                        }
                        out.push('>');
                        match c.doc.blocks.as_slice() {
                            [
                                Block {
                                    kind: BlockKind::Paragraph(v),
                                    ..
                                },
                            ] => html_inlines(v, out),
                            _ => html_doc(c.doc, out),
                        }
                        out.push_str(&format!("</{t}>"));
                    }
                    out.push_str("</tr>");
                }
                out.push_str("</tbody></table>");
            }
            // A figure's caption.
            let (_, others) = grid_of(b);
            let docs = child_docs(b);
            for h in others {
                if let Some(d) = docs.get(h) {
                    html_doc(d, out);
                }
            }
        }
        BlockKind::Container(_) => {
            for d in child_docs(b) {
                html_doc(d, out);
            }
        }
        BlockKind::RawBlock { source } => {
            out.push_str("<pre><code>");
            esc(&raw_text(source), out);
            out.push_str("</code></pre>");
        }
        BlockKind::Equation { source } => {
            out.push_str("<p>");
            esc(source, out);
            out.push_str("</p>");
        }
        // Rules, code and images mean nothing outside Typst.
        _ => {}
    }
}

fn html_inlines(v: &[Inline], out: &mut String) {
    let wrapped = |tag: &str, body: &[Inline], out: &mut String| {
        out.push_str(&format!("<{tag}>"));
        html_inlines(body, out);
        let close = tag.split(' ').next().unwrap_or(tag);
        out.push_str(&format!("</{close}>"));
    };
    for i in v {
        match &i.kind {
            InlineKind::Text(t) => esc(t, out),
            InlineKind::Space { .. } => out.push(' '),
            InlineKind::Linebreak => out.push_str("<br>"),
            InlineKind::Escape(c) => esc(&c.to_string(), out),
            InlineKind::Shorthand(s) => esc(&shorthand(s).to_string(), out),
            InlineKind::SmartQuote { double } => out.push(if *double { '"' } else { '\'' }),
            InlineKind::Strong(b) => wrapped("strong", b, out),
            InlineKind::Emph(b) => wrapped("em", b, out),
            InlineKind::Raw { source } => {
                out.push_str("<code>");
                esc(&raw_text(source), out);
                out.push_str("</code>");
            }
            InlineKind::Math { source } => esc(source, out),
            InlineKind::Link { url, body } => {
                out.push_str("<a href=\"");
                esc(url, out);
                out.push_str("\">");
                match body {
                    Some(b) => html_inlines(b, out),
                    None => esc(url, out),
                }
                out.push_str("</a>");
            }
            InlineKind::Ref { target, supplement } => match supplement {
                Some(b) => html_inlines(b, out),
                None => esc(&format!("@{target}"), out),
            },
            InlineKind::Mark { mark, body, .. } => match mark {
                Mark::Underline => wrapped("u", body, out),
                Mark::Strike => wrapped("s", body, out),
                Mark::Highlight => wrapped("mark", body, out),
                Mark::Sub => wrapped("sub", body, out),
                Mark::Super => wrapped("sup", body, out),
                Mark::Overline => wrapped("span style=\"text-decoration: overline\"", body, out),
                Mark::Smallcaps => wrapped("span style=\"font-variant: small-caps\"", body, out),
                Mark::Footnote => {}
            },
            InlineKind::Styled { body, .. } => html_inlines(body, out),
            InlineKind::Label(_) | InlineKind::Comment(_) | InlineKind::Island { .. } => {}
        }
    }
}

fn plain(doc: &Document) -> String {
    let mut lines = Vec::new();
    plain_doc(doc, &mut lines);
    lines.join("\n")
}

fn plain_doc(doc: &Document, out: &mut Vec<String>) {
    let mut number = 0;
    for b in &doc.blocks {
        match &b.kind {
            BlockKind::Paragraph(v) | BlockKind::Heading { body: v, .. } => {
                out.push(plain_inlines(v))
            }
            BlockKind::Item { marker, body } => {
                let marker = match marker {
                    ItemMarker::Bullet => "- ".to_owned(),
                    ItemMarker::Numbered(n) => {
                        number = n.unwrap_or(number + 1);
                        format!("{number}. ")
                    }
                    ItemMarker::Term(t) => format!("{}: ", plain_inlines(t)),
                };
                let mut inner = Vec::new();
                plain_doc(body, &mut inner);
                let mut inner = inner.into_iter();
                out.push(format!("{marker}{}", inner.next().unwrap_or_default()));
                out.extend(inner.map(|l| format!("  {l}")));
                continue;
            }
            BlockKind::Table(_) | BlockKind::Figure(_) => {
                for row in table_rows(b).unwrap_or_default() {
                    let cells: Vec<String> = row
                        .iter()
                        .map(|c| {
                            let mut v = Vec::new();
                            plain_doc(c.doc, &mut v);
                            v.join(" ")
                        })
                        .collect();
                    out.push(cells.join("\t"));
                }
                let (_, others) = grid_of(b);
                let docs = child_docs(b);
                for h in others {
                    if let Some(d) = docs.get(h) {
                        plain_doc(d, out);
                    }
                }
            }
            BlockKind::Container(_) => {
                for d in child_docs(b) {
                    plain_doc(d, out);
                }
            }
            BlockKind::RawBlock { source } => out.push(raw_text(source)),
            BlockKind::Equation { source } => out.push(source.clone()),
            _ => {}
        }
        number = 0;
    }
}

fn plain_inlines(v: &[Inline]) -> String {
    let mut s = String::new();
    for i in v {
        match &i.kind {
            InlineKind::Text(t) => s.push_str(t),
            InlineKind::Space { .. } => s.push(' '),
            InlineKind::Linebreak => s.push('\n'),
            InlineKind::Escape(c) => s.push(*c),
            InlineKind::Shorthand(t) => s.push(shorthand(t)),
            InlineKind::SmartQuote { double } => s.push(if *double { '"' } else { '\'' }),
            InlineKind::Raw { source } => s.push_str(&raw_text(source)),
            InlineKind::Math { source } => s.push_str(source),
            InlineKind::Link { url, body: None } => s.push_str(url),
            InlineKind::Ref {
                target,
                supplement: None,
            } => {
                s.push('@');
                s.push_str(target);
            }
            InlineKind::Mark {
                mark: Mark::Footnote,
                ..
            } => {}
            InlineKind::Strong(b)
            | InlineKind::Emph(b)
            | InlineKind::Mark { body: b, .. }
            | InlineKind::Styled { body: b, .. }
            | InlineKind::Link { body: Some(b), .. }
            | InlineKind::Ref {
                supplement: Some(b),
                ..
            } => s.push_str(&plain_inlines(b)),
            InlineKind::Label(_) | InlineKind::Comment(_) | InlineKind::Island { .. } => {}
        }
    }
    s
}

struct Placed<'a> {
    doc: &'a Document,
    header: bool,
    colspan: usize,
    rowspan: usize,
}

/// A table's cells by row, placed as Typst places them (explicit positions are honoured when
/// both are given).
fn table_rows(b: &Block) -> Option<Vec<Vec<Placed<'_>>>> {
    let (grid, _) = grid_of(b);
    let g = grid?;
    let docs = child_docs(b);
    let cols = g.columns.max(1);
    let mut taken: HashSet<(usize, usize)> = HashSet::new();
    let mut placed: Vec<(usize, usize, Placed)> = Vec::new();
    let (mut x, mut y) = (0, 0);
    for c in g.cells {
        let colspan = c.colspan.min(cols);
        let at = match (c.x, c.y) {
            (Some(cx), Some(cy)) if cx < cols => (cx, cy),
            _ => loop {
                if x + colspan > cols {
                    x = 0;
                    y += 1;
                }
                if (x..x + colspan).all(|i| !taken.contains(&(i, y))) {
                    break (x, y);
                }
                x += 1;
            },
        };
        for i in at.0..(at.0 + colspan).min(cols) {
            for j in at.1..at.1 + c.rowspan {
                taken.insert((i, j));
            }
        }
        if (c.x, c.y) == (None, None) {
            x = at.0 + colspan;
        }
        let doc = docs.get(c.hole)?;
        placed.push((
            at.1,
            at.0,
            Placed {
                doc,
                header: c.header,
                colspan,
                rowspan: c.rowspan,
            },
        ));
    }
    placed.sort_by_key(|p| (p.0, p.1));
    let mut rows: Vec<Vec<Placed>> = Vec::new();
    let mut row = None;
    for (y, _, p) in placed {
        if row != Some(y) {
            rows.push(Vec::new());
            row = Some(y);
        }
        rows.last_mut()?.push(p);
    }
    Some(rows)
}

fn push_nested(doc: &mut Document, depth: usize, block: Block) {
    let last_item = matches!(
        doc.blocks.last().map(|b| &b.kind),
        Some(BlockKind::Item { .. })
    );
    if depth > 0
        && last_item
        && let Some(Block {
            kind: BlockKind::Item { body, .. },
            ..
        }) = doc.blocks.last_mut()
    {
        return push_nested(body, depth - 1, block);
    }
    doc.blocks.push(block);
}
