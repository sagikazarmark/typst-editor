//! Source → model projection.
//!
//! The lossless CST from `typst-syntax` is walked once. Top-level (and nested
//! markup) children are grouped into *units* (an embedded `#expr;` becomes one
//! unit), units are segmented into blocks, and everything that is not part of
//! a block is whitespace that ends up in [`Gap`]s. Anything outside the schema
//! becomes an island that keeps its exact text.

use std::ops::Range;

use typst_syntax::ast;
use typst_syntax::{LinkedNode, SyntaxKind};

use crate::model::*;

/// Project a source text into a [`Document`]. Works on any input; syntax
/// errors become islands.
pub fn project(text: &str) -> Document {
    let root = typst_syntax::parse(text);
    let node = LinkedNode::new(&root);
    Projector { text }.doc(&node)
}

/// Layout calls, whose positional arguments are the content they lay out.
const LAYOUT_FUNCS: &[&str] = &[
    "table", "grid", "stack", "block", "align", "pad", "place", "columns", "rotate", "scale",
    "move",
];

/// Calls that stay inline even when they sit alone on a line.
const INLINE_FUNCS: &[&str] = &[
    "strong",
    "emph",
    "underline",
    "overline",
    "strike",
    "highlight",
    "sub",
    "super",
    "smallcaps",
    "footnote",
    "text",
    "link",
    "ref",
    "cite",
    "box",
    "h",
    "linebreak",
    "sym",
    "emoji",
    "lower",
    "upper",
    "math.equation",
];

#[derive(Clone)]
enum UnitKind<'a> {
    Space {
        newline: bool,
    },
    Parbreak,
    Node(LinkedNode<'a>),
    /// `#expr` (+ `;`). `expr` is None for a dangling `#`.
    Embed(Option<LinkedNode<'a>>),
}

#[derive(Clone)]
struct Unit<'a> {
    range: Range<usize>,
    kind: UnitKind<'a>,
}

impl Unit<'_> {
    fn is_trivia(&self) -> bool {
        matches!(self.kind, UnitKind::Space { .. } | UnitKind::Parbreak)
    }
    fn is_newline(&self) -> bool {
        matches!(
            self.kind,
            UnitKind::Space { newline: true } | UnitKind::Parbreak
        )
    }
    fn node_kind(&self) -> Option<SyntaxKind> {
        match &self.kind {
            UnitKind::Node(n) => Some(n.kind()),
            _ => None,
        }
    }
    fn is_comment(&self) -> bool {
        matches!(
            self.node_kind(),
            Some(SyntaxKind::LineComment | SyntaxKind::BlockComment)
        )
    }
    fn erroneous(&self) -> bool {
        match &self.kind {
            UnitKind::Node(n) => n.diagnosis().errors,
            UnitKind::Embed(Some(e)) => e.diagnosis().errors,
            UnitKind::Embed(None) => true,
            _ => false,
        }
    }
}

fn units<'a>(node: &LinkedNode<'a>) -> Vec<Unit<'a>> {
    let children: Vec<LinkedNode<'a>> = node.children().collect();
    let mut out = Vec::with_capacity(children.len());
    let mut i = 0;
    while i < children.len() {
        let c = &children[i];
        let range = c.range();
        match c.kind() {
            SyntaxKind::Space => out.push(Unit {
                kind: UnitKind::Space {
                    newline: c.leaf_text().contains('\n'),
                },
                range,
            }),
            SyntaxKind::Parbreak => out.push(Unit {
                range,
                kind: UnitKind::Parbreak,
            }),
            SyntaxKind::Hash => {
                let start = range.start;
                let mut end = range.end;
                let mut expr = None;
                if let Some(n) = children.get(i + 1)
                    && n.offset() == end
                    && !n.kind().is_trivia()
                {
                    expr = Some(n.clone());
                    end = n.range().end;
                    i += 1;
                    if let Some(s) = children.get(i + 1)
                        && s.kind() == SyntaxKind::Semicolon
                        && s.offset() == end
                    {
                        end = s.range().end;
                        i += 1;
                    }
                }
                out.push(Unit {
                    range: start..end,
                    kind: UnitKind::Embed(expr),
                });
            }
            _ => out.push(Unit {
                range,
                kind: UnitKind::Node(c.clone()),
            }),
        }
        i += 1;
    }
    out
}

/// Name of a call's callee (`grid`, `table.cell`, `foo.with`).
pub(crate) fn callee_name(call: &LinkedNode) -> String {
    match call.children().next() {
        Some(c) if matches!(c.kind(), SyntaxKind::Ident | SyntaxKind::FieldAccess) => {
            c.get().full_text().to_string()
        }
        _ => "<expr>".into(),
    }
}

/// A short name for an arbitrary code expression (for island statistics).
fn expr_name(e: &LinkedNode) -> String {
    match e.kind() {
        SyntaxKind::FuncCall => callee_name(e),
        SyntaxKind::Ident | SyntaxKind::FieldAccess => e.get().full_text().to_string(),
        SyntaxKind::CodeBlock => "{code}".into(),
        SyntaxKind::ContentBlock => "[content]".into(),
        SyntaxKind::Conditional => "if".into(),
        SyntaxKind::ForLoop => "for".into(),
        SyntaxKind::WhileLoop => "while".into(),
        SyntaxKind::Contextual => "context".into(),
        k => format!("<{}>", k.name()),
    }
}

struct Projector<'t> {
    text: &'t str,
}

impl Projector<'_> {
    fn slice(&self, r: &Range<usize>) -> String {
        self.text[r.clone()].to_string()
    }

    /// Project a `Markup` node into a document.
    fn doc(&self, markup: &LinkedNode) -> Document {
        let us = units(markup);
        self.doc_from_units(&us, markup.range())
    }

    fn content_doc(&self, content_block: &LinkedNode) -> Document {
        match content_block
            .children()
            .find(|c| c.kind() == SyntaxKind::Markup)
        {
            Some(m) => self.doc(&m),
            None => Document::default(),
        }
    }

    fn doc_from_units(&self, us: &[Unit], range: Range<usize>) -> Document {
        let n = us.len();
        let mut blocks: Vec<Block> = Vec::new();
        let mut para: Vec<usize> = Vec::new();
        let mut last_was_block = false;
        let mut i = 0;

        // Does the line end after unit j (allowing a trailing comment, which
        // then becomes its own block)?
        let ends_line_strict = |j: usize| -> bool {
            j + 1 == n
                || us[j + 1].is_newline()
                || (matches!(us[j + 1].kind, UnitKind::Space { newline: false }) && j + 2 == n)
        };
        let ends_line = |j: usize| -> bool {
            ends_line_strict(j)
                || (us[j + 1].is_comment() && ends_line_strict(j + 1))
                || (matches!(us[j + 1].kind, UnitKind::Space { newline: false })
                    && j + 2 < n
                    && us[j + 2].is_comment()
                    && ends_line_strict(j + 2))
        };

        while i < n {
            let u = &us[i];
            match u.kind {
                UnitKind::Space { .. } => {
                    if !para.is_empty() {
                        para.push(i);
                    }
                    i += 1;
                    continue;
                }
                UnitKind::Parbreak => {
                    self.flush_para(us, &mut para, &mut blocks);
                    last_was_block = false;
                    i += 1;
                    continue;
                }
                _ => {}
            }
            let line_start = i == 0 || us[i - 1].is_newline();
            let after_block = para.is_empty() && last_was_block;
            let candidate = line_start || (after_block && u.is_comment());

            // Block-structural nodes and line-isolated block candidates.
            let mut block: Option<BlockKind> = None;
            if let UnitKind::Node(node) = &u.kind {
                match node.kind() {
                    SyntaxKind::Heading
                    | SyntaxKind::ListItem
                    | SyntaxKind::EnumItem
                    | SyntaxKind::TermItem => block = Some(self.structural(node)),
                    _ => {}
                }
            }
            let mut end_idx = i;
            let mut label = None;
            if block.is_none() && candidate {
                // Optional same-line label after the candidate.
                let (li, lbl) = self.trailing_label(us, i);
                if ends_line(li) {
                    let b = match &u.kind {
                        UnitKind::Node(node) => self.isolated_node(node, &u.range),
                        UnitKind::Embed(expr) => self.isolated_embed(expr.as_ref(), &u.range),
                        _ => None,
                    };
                    if let Some(b) = b {
                        block = Some(b);
                        end_idx = li;
                        label = lbl;
                    }
                }
            } else if block.is_some() {
                let (li, lbl) = self.trailing_label(us, i);
                if lbl.is_some() && ends_line(li) {
                    end_idx = li;
                    label = lbl;
                }
            }

            if let Some(mut kind) = block {
                self.flush_para(us, &mut para, &mut blocks);
                let src = us[i].range.start..us[end_idx].range.end;
                if us[i..=end_idx].iter().any(Unit::erroneous) {
                    kind = BlockKind::Island(Island {
                        kind: IslandKind::Error,
                        text: self.slice(&src),
                        func: None,
                    });
                    label = None;
                }
                blocks.push(Block {
                    lead: Gap::default(),
                    kind,
                    label,
                    src: Some(src),
                });
                last_was_block = true;
                i = end_idx + 1;
                continue;
            }

            para.push(i);
            last_was_block = false;
            i += 1;
        }
        self.flush_para(us, &mut para, &mut blocks);

        // Same-line whitespace after a paragraph, heading or item joins it as a trailing space.
        // Typst ignores it, but an editor must not: it is the space just typed before the next
        // word, and it has to survive the round trip through the source.
        for i in 0..blocks.len() {
            let end = blocks[i].src.as_ref().unwrap().end;
            let limit = blocks
                .get(i + 1)
                .map_or(range.end, |b| b.src.as_ref().unwrap().start);
            let ws = self.text[end..limit]
                .bytes()
                .take_while(|b| matches!(b, b' ' | b'\t'))
                .count();
            if ws > 0 {
                absorb_trailing_space(&mut blocks[i], end..end + ws);
            }
        }

        // Gaps: everything between blocks is whitespace.
        let mut prev_end = range.start;
        for b in &mut blocks {
            let r = b.src.clone().unwrap();
            b.lead = self.gap(prev_end..r.start);
            prev_end = r.end;
        }
        Document {
            blocks,
            trailing: self.gap(prev_end..range.end),
        }
    }

    fn gap(&self, r: Range<usize>) -> Gap {
        let s = &self.text[r.clone()];
        debug_assert!(
            s.chars().all(char::is_whitespace),
            "non-whitespace gap {s:?}"
        );
        Gap {
            breaks: s.matches('\n').count().min(2) as u8,
            src: Some(r),
        }
    }

    /// If unit i is followed (on the same line) by a label, return the label's
    /// index and name; otherwise (i, None).
    fn trailing_label(&self, us: &[Unit], i: usize) -> (usize, Option<String>) {
        let mut j = i + 1;
        if matches!(
            us.get(j).map(|u| &u.kind),
            Some(UnitKind::Space { newline: false })
        ) {
            j += 1;
        }
        if let Some(u) = us.get(j)
            && u.node_kind() == Some(SyntaxKind::Label)
        {
            let t = &self.text[u.range.clone()];
            return (j, Some(t[1..t.len() - 1].to_string()));
        }
        (i, None)
    }

    fn flush_para(&self, us: &[Unit], para: &mut Vec<usize>, blocks: &mut Vec<Block>) {
        while para.last().is_some_and(|&j| us[j].is_trivia()) {
            para.pop();
        }
        if para.is_empty() {
            return;
        }
        let first = para[0];
        let last = *para.last().unwrap();
        para.clear();
        let src = us[first].range.start..us[last].range.end;
        let slice = &us[first..=last];
        let kind = if slice.iter().any(Unit::erroneous) {
            BlockKind::Island(Island {
                kind: IslandKind::Error,
                text: self.slice(&src),
                func: None,
            })
        } else {
            match self.inlines(slice) {
                Some(v) => BlockKind::Paragraph(v),
                None => BlockKind::Island(Island {
                    kind: IslandKind::Unknown,
                    text: self.slice(&src),
                    func: None,
                }),
            }
        };
        blocks.push(Block {
            lead: Gap::default(),
            kind,
            label: None,
            src: Some(src),
        });
    }

    /// Headings and list/enum/term items.
    fn structural(&self, node: &LinkedNode) -> BlockKind {
        let markups: Vec<LinkedNode> = node
            .children()
            .filter(|c| c.kind() == SyntaxKind::Markup)
            .collect();
        let inl = |m: Option<&LinkedNode>| -> Option<Vec<Inline>> {
            match m {
                Some(m) => self.inlines(&units(m)),
                None => Some(Vec::new()),
            }
        };
        let body_doc = |m: Option<&LinkedNode>| m.map(|m| self.doc(m)).unwrap_or_default();
        let marker_text = node.children().next().map(|c| c.leaf_text().to_string());
        let kind = match node.kind() {
            SyntaxKind::Heading => {
                let level = marker_text.as_deref().map_or(1, str::len);
                inl(markups.first()).map(|body| BlockKind::Heading { level, body })
            }
            SyntaxKind::ListItem => Some(BlockKind::Item {
                marker: ItemMarker::Bullet,
                body: body_doc(markups.first()),
            }),
            SyntaxKind::EnumItem => {
                let m = marker_text.unwrap_or_default();
                let num = m.strip_suffix('.').and_then(|d| d.parse().ok());
                Some(BlockKind::Item {
                    marker: ItemMarker::Numbered(num),
                    body: body_doc(markups.first()),
                })
            }
            SyntaxKind::TermItem => inl(markups.first()).map(|term| BlockKind::Item {
                marker: ItemMarker::Term(term),
                body: body_doc(markups.get(1)),
            }),
            _ => None,
        };
        kind.unwrap_or_else(|| {
            BlockKind::Island(Island {
                kind: IslandKind::Unknown,
                text: self.slice(&node.range()),
                func: None,
            })
        })
    }

    /// A non-code node alone on its line: block raw, display math, comments.
    fn isolated_node(&self, node: &LinkedNode, range: &Range<usize>) -> Option<BlockKind> {
        let island = |kind| {
            Some(BlockKind::Island(Island {
                kind,
                text: self.slice(range),
                func: None,
            }))
        };
        match node.kind() {
            SyntaxKind::Raw if node.cast::<ast::Raw>().is_some_and(|r| r.block()) => {
                Some(BlockKind::RawBlock {
                    source: self.slice(range),
                })
            }
            SyntaxKind::Equation if node.cast::<ast::Equation>().is_some_and(|e| e.block()) => {
                Some(BlockKind::Equation {
                    source: self.slice(range),
                })
            }
            SyntaxKind::LineComment | SyntaxKind::BlockComment => island(IslandKind::Comment),
            SyntaxKind::Shebang => island(IslandKind::Unknown),
            SyntaxKind::Error => island(IslandKind::Error),
            _ => None,
        }
    }

    /// `#expr` alone on its line.
    fn isolated_embed(&self, expr: Option<&LinkedNode>, range: &Range<usize>) -> Option<BlockKind> {
        let text = self.slice(range);
        let island = |kind, func: Option<String>| {
            BlockKind::Island(Island {
                kind,
                text: text.clone(),
                func,
            })
        };
        let Some(e) = expr else {
            return Some(island(IslandKind::Error, None));
        };
        if e.diagnosis().errors {
            return Some(island(IslandKind::Error, None));
        }
        Some(match e.kind() {
            SyntaxKind::SetRule => {
                let target = e
                    .children()
                    .find(|c| matches!(c.kind(), SyntaxKind::Ident | SyntaxKind::FieldAccess))
                    .map(|c| format!("set {}", c.get().full_text()));
                island(IslandKind::SetRule, target)
            }
            SyntaxKind::ShowRule => match self.template_apply(e, range) {
                Some(call) => BlockKind::TemplateApply(call),
                None => island(IslandKind::ShowRule, Some("show".into())),
            },
            SyntaxKind::LetBinding => match self.let_content(e, range) {
                Some(call) => BlockKind::Container(call),
                None => island(IslandKind::Let, Some("let".into())),
            },
            SyntaxKind::ModuleImport => island(IslandKind::Import, Some("import".into())),
            SyntaxKind::ModuleInclude => island(IslandKind::Include, Some("include".into())),
            SyntaxKind::Ident | SyntaxKind::FieldAccess => return None,
            SyntaxKind::FuncCall => {
                let callee = callee_name(e);
                if INLINE_FUNCS.contains(&callee.as_str()) {
                    return None;
                }
                let call = self.call(e, range.clone());
                match callee.as_str() {
                    "pagebreak" if !has_content(&call) => {
                        let args = e
                            .children()
                            .find(|c| c.kind() == SyntaxKind::Args)
                            .map(|a| a.get().full_text().to_string())
                            .unwrap_or_default();
                        let inner = args
                            .strip_prefix('(')
                            .and_then(|a| a.strip_suffix(')'))
                            .unwrap_or("")
                            .to_string();
                        // Only the canonical `#pagebreak(..)` shape is typed.
                        if format!("#pagebreak({inner})") == text {
                            BlockKind::PageBreak { args: inner }
                        } else {
                            island(IslandKind::Code, Some(callee))
                        }
                    }
                    "image" => BlockKind::Image(call),
                    "figure" => BlockKind::Figure(call),
                    "table" if is_grid(&call) => BlockKind::Table(call),
                    _ if has_content(&call) => BlockKind::Container(call),
                    // A layout made only of code (`#table(..items.map(..))`): a container too, to
                    // show the code arguments that make its content.
                    _ if LAYOUT_FUNCS.contains(&callee.as_str())
                        && !crate::args::code_args(&call).is_empty() =>
                    {
                        BlockKind::Container(call)
                    }
                    _ => island(IslandKind::Code, Some(callee)),
                }
            }
            SyntaxKind::ContentBlock => {
                let arg = Arg {
                    head: None,
                    name: None,
                    value: ArgValue::Content(self.content_doc(e)),
                    src: Some(e.range()),
                };
                BlockKind::Container(self.skeleton("[content]".into(), range.clone(), vec![arg]))
            }
            _ => island(IslandKind::Code, Some(expr_name(e))),
        })
    }

    /// `#show: name.with(..)` → the call skeleton (callee = `name`).
    fn template_apply(&self, show: &LinkedNode, range: &Range<usize>) -> Option<Call> {
        let parts: Vec<LinkedNode> = show.children().filter(|c| !c.kind().is_trivia()).collect();
        // [Show, Colon, FuncCall] — no selector.
        if parts.len() != 3 || parts[1].kind() != SyntaxKind::Colon {
            return None;
        }
        let call = &parts[2];
        if call.kind() != SyntaxKind::FuncCall {
            return None;
        }
        let callee = call.children().next()?;
        if callee.kind() != SyntaxKind::FieldAccess {
            return None;
        }
        let field: Vec<LinkedNode> = callee.children().collect();
        if field.last()?.leaf_text() != "with" {
            return None;
        }
        let base = field.first()?.get().full_text().to_string();
        let mut c = self.call(call, range.clone());
        c.callee = base;
        Some(c)
    }

    /// Build a call skeleton for `call` covering `outer` (which may extend
    /// before the call, e.g. to include `#` or `#show: `).
    fn call(&self, call: &LinkedNode, outer: Range<usize>) -> Call {
        let mut args: Vec<Arg> = Vec::new();
        if let Some(args_node) = call.children().find(|c| c.kind() == SyntaxKind::Args) {
            for c in args_node.children() {
                match c.kind() {
                    SyntaxKind::LeftParen
                    | SyntaxKind::RightParen
                    | SyntaxKind::Comma
                    | SyntaxKind::Space
                    | SyntaxKind::Parbreak
                    | SyntaxKind::LineComment
                    | SyntaxKind::BlockComment => {}
                    SyntaxKind::Named => {
                        let name = c.children().next().map(|n| n.get().full_text().to_string());
                        let value = c
                            .children()
                            .skip_while(|x| x.kind() != SyntaxKind::Colon)
                            .skip(1)
                            .find(|x| !x.kind().is_trivia());
                        let head = value.as_ref().map(|v| c.offset()..v.offset());
                        let value = match value {
                            Some(v) => self.arg_value(&v),
                            None => ArgValue::Code(String::new()),
                        };
                        args.push(Arg {
                            name,
                            value,
                            head,
                            src: Some(c.range()),
                        });
                    }
                    _ => args.push(Arg {
                        name: None,
                        value: self.arg_value(&c),
                        head: None,
                        src: Some(c.range()),
                    }),
                }
            }
        }
        self.skeleton(callee_name(call), outer, args)
    }

    /// `#let name = [..]` / `#let name(..) = [..]`: the content is a hole.
    fn let_content(&self, binding: &LinkedNode, outer: &Range<usize>) -> Option<Call> {
        let mut value = binding.children().next_back()?;
        let mut name = binding.children().find(|c| c.kind() == SyntaxKind::Ident);
        if value.kind() == SyntaxKind::Closure {
            name = value.children().find(|c| c.kind() == SyntaxKind::Ident);
            value = value.children().next_back()?;
        }
        if value.kind() != SyntaxKind::ContentBlock {
            return None;
        }
        let name = name.map(|n| n.leaf_text().to_string()).unwrap_or_default();
        let arg = Arg {
            head: None,
            name: None,
            value: ArgValue::Content(self.content_doc(&value)),
            src: Some(value.range()),
        };
        Some(self.skeleton(format!("let {name}"), outer.clone(), vec![arg]))
    }

    /// Interleave `args` (in source order) with the verbatim text around them.
    fn skeleton(&self, callee: String, outer: Range<usize>, args: Vec<Arg>) -> Call {
        let mut parts = Vec::new();
        let mut cursor = outer.start;
        for a in args {
            let r = a.src.clone().unwrap();
            if cursor < r.start {
                parts.push(CallPart::Verbatim(self.text[cursor..r.start].to_string()));
            }
            cursor = r.end;
            parts.push(CallPart::Arg(a));
        }
        if cursor < outer.end {
            parts.push(CallPart::Verbatim(self.text[cursor..outer.end].to_string()));
        }
        Call { callee, parts }
    }

    fn arg_value(&self, v: &LinkedNode) -> ArgValue {
        match v.kind() {
            SyntaxKind::ContentBlock => ArgValue::Content(self.content_doc(v)),
            SyntaxKind::FuncCall => {
                let c = self.call(v, v.range());
                let known = matches!(c.callee.as_str(), "image" | "table")
                    || c.callee.starts_with("table.");
                if known || has_content(&c) {
                    ArgValue::Call(c)
                } else {
                    ArgValue::Code(self.slice(&v.range()))
                }
            }
            _ => ArgValue::Code(self.slice(&v.range())),
        }
    }

    // ---------------------------------------------------------------- inlines

    /// Project inline units; None if they contain block-level structure.
    fn inlines(&self, us: &[Unit]) -> Option<Vec<Inline>> {
        let mut out = Vec::with_capacity(us.len());
        for u in us {
            // Whitespace after a forced line break belongs to it: Typst ignores it, and `\`
            // needs it before a word (or it would escape the word's first letter).
            if let (
                UnitKind::Space { .. },
                Some(Inline {
                    kind: InlineKind::Linebreak,
                    src: Some(r),
                }),
            ) = (&u.kind, out.last_mut())
            {
                r.end = u.range.end;
                continue;
            }
            let src = Some(u.range.clone());
            let kind = match &u.kind {
                // Spaces before a line break are a space of their own (they were typed; one is
                // kept), then the break.
                UnitKind::Space { newline: true } => {
                    let t = self.slice(&u.range);
                    let k = t.len() - t.trim_start_matches([' ', '\t']).len();
                    if k > 0 {
                        let r = u.range.start..u.range.start + k;
                        out.push(Inline {
                            kind: InlineKind::Space { newline: false },
                            src: Some(r),
                        });
                    }
                    let r = u.range.start + k..u.range.end;
                    out.push(Inline {
                        kind: InlineKind::Space { newline: true },
                        src: Some(r),
                    });
                    continue;
                }
                UnitKind::Space { newline } => InlineKind::Space { newline: *newline },
                UnitKind::Parbreak => return None,
                UnitKind::Embed(expr) => {
                    out.push(self.inline_embed(expr.as_ref(), &u.range));
                    continue;
                }
                UnitKind::Node(n) => self.inline_node(n)?,
            };
            out.push(Inline { kind, src });
        }
        Some(out)
    }

    fn markup_inlines(&self, parent: &LinkedNode) -> Option<Vec<Inline>> {
        match parent.children().find(|c| c.kind() == SyntaxKind::Markup) {
            Some(m) => self.inlines(&units(&m)),
            None => Some(Vec::new()),
        }
    }

    fn inline_node(&self, n: &LinkedNode) -> Option<InlineKind> {
        let text = || self.slice(&n.range());
        Some(match n.kind() {
            SyntaxKind::Text => InlineKind::Text(text()),
            SyntaxKind::Linebreak => InlineKind::Linebreak,
            SyntaxKind::Escape => InlineKind::Escape(n.cast::<ast::Escape>().unwrap().get()),
            SyntaxKind::Shorthand => InlineKind::Shorthand(text()),
            SyntaxKind::SmartQuote => InlineKind::SmartQuote {
                double: n.leaf_text() == "\"",
            },
            SyntaxKind::Strong => InlineKind::Strong(self.markup_inlines(n)?),
            SyntaxKind::Emph => InlineKind::Emph(self.markup_inlines(n)?),
            SyntaxKind::Raw => InlineKind::Raw { source: text() },
            SyntaxKind::Equation => InlineKind::Math { source: text() },
            SyntaxKind::Link => InlineKind::Link {
                url: text(),
                body: None,
            },
            SyntaxKind::Label => {
                let t = text();
                InlineKind::Label(t[1..t.len() - 1].to_string())
            }
            SyntaxKind::Ref => {
                let marker = n
                    .children()
                    .next()
                    .map(|m| m.leaf_text().to_string())
                    .unwrap_or_default();
                let target = marker.trim_start_matches('@').to_string();
                let supplement = match n.children().find(|c| c.kind() == SyntaxKind::ContentBlock) {
                    Some(cb) => match self.markup_inlines(&cb) {
                        Some(v) => Some(v),
                        None => {
                            return Some(InlineKind::Island {
                                text: text(),
                                func: Some("ref".into()),
                            });
                        }
                    },
                    None => None,
                };
                InlineKind::Ref { target, supplement }
            }
            SyntaxKind::LineComment | SyntaxKind::BlockComment => InlineKind::Comment(text()),
            SyntaxKind::Heading
            | SyntaxKind::ListItem
            | SyntaxKind::EnumItem
            | SyntaxKind::TermItem => return None,
            _ => InlineKind::Island {
                text: text(),
                func: None,
            },
        })
    }

    fn inline_embed(&self, expr: Option<&LinkedNode>, range: &Range<usize>) -> Inline {
        let src = Some(range.clone());
        let island = |func: Option<String>| Inline {
            kind: InlineKind::Island {
                text: self.slice(range),
                func,
            },
            src: src.clone(),
        };
        let Some(e) = expr else { return island(None) };
        if e.kind() != SyntaxKind::FuncCall {
            return island(Some(expr_name(e)));
        }
        let callee = callee_name(e);
        let Some(args) = e.children().find(|c| c.kind() == SyntaxKind::Args) else {
            return island(Some(callee));
        };
        // Split args into the parenthesized part and trailing content blocks.
        let mut in_paren = false;
        let mut paren_inner: Option<Range<usize>> = None;
        let mut paren_items: Vec<LinkedNode> = Vec::new();
        let mut trailing: Vec<LinkedNode> = Vec::new();
        for c in args.children() {
            match c.kind() {
                SyntaxKind::LeftParen => {
                    in_paren = true;
                    paren_inner = Some(c.range().end..c.range().end);
                }
                SyntaxKind::RightParen => {
                    in_paren = false;
                    if let Some(r) = &mut paren_inner {
                        r.end = c.offset();
                    }
                }
                k if k.is_trivia() || k == SyntaxKind::Comma => {}
                _ if in_paren => paren_items.push(c),
                _ => trailing.push(c),
            }
        }
        let args_text = paren_inner.map(|r| self.slice(&r)).unwrap_or_default();
        let body = || -> Option<Vec<Inline>> {
            if trailing.len() != 1 || trailing[0].kind() != SyntaxKind::ContentBlock {
                return None;
            }
            self.markup_inlines(&trailing[0])
        };
        let all_named = paren_items.iter().all(|c| c.kind() == SyntaxKind::Named);
        let kind = match callee.as_str() {
            "strong" | "emph" if paren_items.is_empty() && args_text.trim().is_empty() => body()
                .map(|b| {
                    if callee == "strong" {
                        InlineKind::Strong(b)
                    } else {
                        InlineKind::Emph(b)
                    }
                }),
            "text" => body().map(|b| InlineKind::Styled {
                args: args_text.clone(),
                body: b,
            }),
            "link" if paren_items.len() == 1 && paren_items[0].kind() == SyntaxKind::Str => {
                let url = paren_items[0].cast::<ast::Str>().unwrap().get().to_string();
                if trailing.is_empty() {
                    Some(InlineKind::Link { url, body: None })
                } else {
                    body().map(|b| InlineKind::Link { url, body: Some(b) })
                }
            }
            "ref"
                if paren_items.len() == 1
                    && paren_items[0].kind() == SyntaxKind::Label
                    && trailing.is_empty() =>
            {
                let t = paren_items[0].leaf_text();
                Some(InlineKind::Ref {
                    target: t[1..t.len() - 1].to_string(),
                    supplement: None,
                })
            }
            name => match Mark::from_name(name) {
                Some(mark) if all_named => body().map(|b| InlineKind::Mark {
                    mark,
                    args: args_text.clone(),
                    body: b,
                }),
                _ => None,
            },
        };
        match kind {
            Some(kind) => Inline { kind, src },
            None => island(Some(callee)),
        }
    }
}

fn has_content(c: &Call) -> bool {
    c.args().any(|a| match &a.value {
        ArgValue::Content(_) => true,
        ArgValue::Call(c) => has_content(c),
        ArgValue::Code(_) => false,
    })
}

/// A table is a grid if every positional argument is a content cell (or a
/// `table.cell/header/footer/hline/vline` made of content cells).
pub(crate) fn is_grid(c: &Call) -> bool {
    fn cell_ok(a: &Arg, depth: usize) -> bool {
        if a.name.is_some() {
            return true;
        }
        match &a.value {
            ArgValue::Content(_) => true,
            ArgValue::Call(c) => match c.callee.as_str() {
                "table.hline" | "table.vline" => true,
                "table.cell" => c.args().all(|a| cell_ok(a, 2)),
                "table.header" | "table.footer" if depth == 0 => c.args().all(|a| cell_ok(a, 1)),
                _ => false,
            },
            ArgValue::Code(code) => {
                // `table.hline()` without content args is projected as code.
                code.starts_with("table.hline") || code.starts_with("table.vline")
            }
        }
    }
    c.args().all(|a| cell_ok(a, 0))
}

/// Make same-line whitespace `ws` (directly after `block`) the block's trailing space. Returns
/// whether the block took it.
fn absorb_trailing_space(block: &mut Block, ws: Range<usize>) -> bool {
    if block.label.is_some() {
        return false;
    }
    let taken = match &mut block.kind {
        // An empty heading (`= `) stays empty: its marker space already separates it.
        BlockKind::Paragraph(v) | BlockKind::Heading { body: v, .. } if !v.is_empty() => {
            v.push(Inline {
                kind: InlineKind::Space { newline: false },
                src: Some(ws.clone()),
            });
            true
        }
        // An item's trailing space belongs to the last block of its body, if that body ends
        // exactly where the item does.
        BlockKind::Item { body, .. } => {
            let ends_here = body.trailing.src.as_ref().is_none_or(|t| t.is_empty());
            let taken = ends_here
                && body
                    .blocks
                    .last_mut()
                    .is_some_and(|last| absorb_trailing_space(last, ws.clone()));
            if taken {
                body.trailing.src = Some(ws.end..ws.end);
            }
            taken
        }
        _ => false,
    };
    if taken && let Some(src) = &mut block.src {
        src.end = ws.end;
    }
    taken
}
