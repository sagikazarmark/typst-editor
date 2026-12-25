//! The structured editing model a Typst source is projected into.
//!
//! Every node carries `src: Option<Range<usize>>`: the byte range of the
//! original source it was projected from. `None` means "new or edited": the
//! emitter re-creates such nodes from the model, while nodes that still have a
//! `src` are written back byte-for-byte.

use std::ops::Range;

/// Byte range in the original source (`None` = new or edited node).
pub type Src = Option<Range<usize>>;

/// A sequence of blocks: the whole file, a list item body, or the content of a
/// `[..]` argument ("hole") of a function call.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Document {
    pub blocks: Vec<Block>,
    /// Whitespace after the last block, up to the end of the container.
    pub trailing: Gap,
}

/// Whitespace between blocks. Its semantic part is the number of line breaks:
/// 0 = same line, 1 = newline (tight), 2 = blank line (paragraph break).
/// The exact bytes (indentation, trailing spaces, CRLF) live only in `src`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Gap {
    pub breaks: u8,
    pub src: Src,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Block {
    /// The whitespace before this block.
    pub lead: Gap,
    pub kind: BlockKind,
    /// A trailing `<label>` on the same line (headings, figures, equations, ...).
    pub label: Option<String>,
    /// Covers the block including its trailing label (and the `#` of code).
    pub src: Src,
}

#[derive(Debug, Clone, PartialEq)]
pub enum BlockKind {
    Paragraph(Vec<Inline>),
    Heading {
        level: usize,
        body: Vec<Inline>,
    },
    /// `- ..`, `+ ..` / `1. ..`, `/ term: ..`. The body may contain nested
    /// blocks (paragraphs, nested items).
    Item {
        marker: ItemMarker,
        body: Document,
    },
    /// ```` ```lang ... ``` ```` on its own line. Kept as source text.
    RawBlock {
        source: String,
    },
    /// Display math `$ ... $` on its own line: known but opaque.
    Equation {
        source: String,
    },
    /// `#image(..)`.
    Image(Call),
    /// `#figure(body, caption: [..], ..)`.
    Figure(Call),
    /// `#table(..)` where every cell is plain content.
    Table(Call),
    /// `#pagebreak(..)`; `args` is the source between the parentheses.
    PageBreak {
        args: String,
    },
    /// `#show: template.with(..)`: named args are editable fields.
    TemplateApply(Call),
    /// Any other call with `[..]` content arguments, e.g. `#align(center)[..]`:
    /// an island whose content arguments are editable "holes".
    Container(Call),
    Island(Island),
}

#[derive(Debug, Clone, PartialEq)]
pub enum ItemMarker {
    Bullet,
    /// `+` (None) or `3.` (Some(3)).
    Numbered(Option<u64>),
    Term(Vec<Inline>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Island {
    pub kind: IslandKind,
    /// Exact source text.
    pub text: String,
    /// Callee / target name for statistics and island chips (`grid`, `set text`, ...).
    pub func: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum IslandKind {
    SetRule,
    ShowRule,
    Let,
    Import,
    Include,
    Code,
    Comment,
    Error,
    Unknown,
}

/// A function call as a verbatim skeleton (callee, parens, commas, comments,
/// spacing) interleaved with typed arguments. Concatenating the parts
/// reproduces the source; editing one argument rewrites only that argument.
#[derive(Debug, Clone, PartialEq)]
pub struct Call {
    pub callee: String,
    pub parts: Vec<CallPart>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum CallPart {
    Verbatim(String),
    Arg(Arg),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Arg {
    pub name: Option<String>,
    pub value: ArgValue,
    /// For named args: the `name:   ` prefix (with its original spacing), so a
    /// re-emitted value keeps the alignment of its name.
    pub head: Src,
    /// Covers `name: value` (or just the value for positional args).
    pub src: Src,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ArgValue {
    /// `[..]`: rich content.
    Content(Document),
    /// A nested call we understand (e.g. `image(..)` in a figure, `table.cell`).
    Call(Call),
    /// Any other expression, as source text.
    Code(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Inline {
    pub kind: InlineKind,
    pub src: Src,
}

#[derive(Debug, Clone, PartialEq)]
pub enum InlineKind {
    /// Literal text (no escapes; for projected nodes equals the source bytes).
    Text(String),
    /// Whitespace inside a paragraph; `newline` = a soft line break in source.
    Space {
        newline: bool,
    },
    /// `\` forced line break.
    Linebreak,
    Escape(char),
    /// `--`, `~`, `...` etc. (source form).
    Shorthand(String),
    SmartQuote {
        double: bool,
    },
    Strong(Vec<Inline>),
    Emph(Vec<Inline>),
    /// Inline raw, kept as source text.
    Raw {
        source: String,
    },
    /// Inline math, kept as source text.
    Math {
        source: String,
    },
    /// Auto link (`https://..`, body None) or `#link("url")[body]`.
    Link {
        url: String,
        body: Option<Vec<Inline>>,
    },
    /// `@target` / `@target[supplement]`.
    Ref {
        target: String,
        supplement: Option<Vec<Inline>>,
    },
    Label(String),
    /// `#underline[..]`, `#sub[..]`, `#footnote[..]`, ...; `args` is the
    /// verbatim source between the parentheses (usually empty).
    Mark {
        mark: Mark,
        args: String,
        body: Vec<Inline>,
    },
    /// `#text(args)[body]`: direct formatting.
    Styled {
        args: String,
        body: Vec<Inline>,
    },
    Comment(String),
    /// Any other embedded code, as source text.
    Island {
        text: String,
        func: Option<String>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Mark {
    Underline,
    Overline,
    Strike,
    Highlight,
    Sub,
    Super,
    Smallcaps,
    Footnote,
}

impl Mark {
    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "underline" => Self::Underline,
            "overline" => Self::Overline,
            "strike" => Self::Strike,
            "highlight" => Self::Highlight,
            "sub" => Self::Sub,
            "super" => Self::Super,
            "smallcaps" => Self::Smallcaps,
            "footnote" => Self::Footnote,
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Underline => "underline",
            Self::Overline => "overline",
            Self::Strike => "strike",
            Self::Highlight => "highlight",
            Self::Sub => "sub",
            Self::Super => "super",
            Self::Smallcaps => "smallcaps",
            Self::Footnote => "footnote",
        }
    }
}

impl Inline {
    pub fn new(kind: InlineKind) -> Self {
        Self { kind, src: None }
    }

    pub fn text(s: impl Into<String>) -> Self {
        Self::new(InlineKind::Text(s.into()))
    }

    pub fn space() -> Self {
        Self::new(InlineKind::Space { newline: false })
    }

    /// Plain text → Text/Space inlines.
    pub fn plain(s: &str) -> Vec<Inline> {
        let mut out = Vec::new();
        for (i, word) in s.split_whitespace().enumerate() {
            if i > 0 {
                out.push(Inline::space());
            }
            out.push(Inline::text(word));
        }
        out
    }

    pub fn kind_name(&self) -> &'static str {
        match &self.kind {
            InlineKind::Text(_) => "Text",
            InlineKind::Space { .. } => "Space",
            InlineKind::Linebreak => "Linebreak",
            InlineKind::Escape(_) => "Escape",
            InlineKind::Shorthand(_) => "Shorthand",
            InlineKind::SmartQuote { .. } => "SmartQuote",
            InlineKind::Strong(_) => "Strong",
            InlineKind::Emph(_) => "Emph",
            InlineKind::Raw { .. } => "Raw",
            InlineKind::Math { .. } => "InlineMath",
            InlineKind::Link { .. } => "Link",
            InlineKind::Ref { .. } => "Ref",
            InlineKind::Label(_) => "Label",
            InlineKind::Mark { mark, .. } => match mark {
                Mark::Underline => "Mark:underline",
                Mark::Overline => "Mark:overline",
                Mark::Strike => "Mark:strike",
                Mark::Highlight => "Mark:highlight",
                Mark::Sub => "Mark:sub",
                Mark::Super => "Mark:super",
                Mark::Smallcaps => "Mark:smallcaps",
                Mark::Footnote => "Mark:footnote",
            },
            InlineKind::Styled { .. } => "Styled",
            InlineKind::Comment(_) => "InlineComment",
            InlineKind::Island { .. } => "InlineIsland",
        }
    }
}

impl Block {
    pub fn new(kind: BlockKind) -> Self {
        Self {
            lead: Gap {
                breaks: 2,
                src: None,
            },
            kind,
            label: None,
            src: None,
        }
    }

    pub fn kind_name(&self) -> String {
        match &self.kind {
            BlockKind::Paragraph(_) => "Paragraph".into(),
            BlockKind::Heading { .. } => "Heading".into(),
            BlockKind::Item { marker, .. } => match marker {
                ItemMarker::Bullet => "ListItem".into(),
                ItemMarker::Numbered(_) => "EnumItem".into(),
                ItemMarker::Term(_) => "TermItem".into(),
            },
            BlockKind::RawBlock { .. } => "RawBlock".into(),
            BlockKind::Equation { .. } => "Equation".into(),
            BlockKind::Image(_) => "Image".into(),
            BlockKind::Figure(_) => "Figure".into(),
            BlockKind::Table(_) => "Table".into(),
            BlockKind::PageBreak { .. } => "PageBreak".into(),
            BlockKind::TemplateApply(_) => "TemplateApply".into(),
            BlockKind::Container(_) => "Container".into(),
            BlockKind::Island(i) => format!("Island:{:?}", i.kind),
        }
    }
}

impl Call {
    /// Iterate over the typed arguments.
    pub fn args(&self) -> impl Iterator<Item = &Arg> {
        self.parts.iter().filter_map(|p| match p {
            CallPart::Arg(a) => Some(a),
            CallPart::Verbatim(_) => None,
        })
    }

    pub(crate) fn args_mut(&mut self) -> impl Iterator<Item = &mut Arg> {
        self.parts.iter_mut().filter_map(|p| match p {
            CallPart::Arg(a) => Some(a),
            CallPart::Verbatim(_) => None,
        })
    }

    pub fn named(&self, name: &str) -> Option<&Arg> {
        self.args().find(|a| a.name.as_deref() == Some(name))
    }
}

// ---------------------------------------------------------------------------
// Canonical form: the model modulo source ranges and text-run splitting.
// ---------------------------------------------------------------------------

/// Strip all source ranges and normalize text runs so that two models that
/// mean the same thing compare equal. Used by the structural round-trip tests
/// and by the emitter's re-parse verification.
pub(crate) fn canonical(doc: &Document) -> Document {
    Document {
        blocks: doc.blocks.iter().map(canonical_block).collect(),
        trailing: Gap {
            breaks: doc.trailing.breaks,
            src: None,
        },
    }
}

pub(crate) fn canonical_block(b: &Block) -> Block {
    Block {
        lead: Gap {
            breaks: b.lead.breaks,
            src: None,
        },
        kind: canonical_kind(&b.kind),
        label: b.label.clone(),
        src: None,
    }
}

pub(crate) fn canonical_kind(k: &BlockKind) -> BlockKind {
    match k {
        BlockKind::Paragraph(v) => BlockKind::Paragraph(trim(canonical_inlines(v))),
        BlockKind::Heading { level, body } => BlockKind::Heading {
            level: *level,
            body: trim(canonical_inlines(body)),
        },
        BlockKind::Item { marker, body } => BlockKind::Item {
            marker: match marker {
                ItemMarker::Term(t) => ItemMarker::Term(trim(canonical_inlines(t))),
                m => m.clone(),
            },
            body: canonical(body),
        },
        BlockKind::Image(c) => BlockKind::Image(canonical_call(c)),
        BlockKind::Figure(c) => BlockKind::Figure(canonical_call(c)),
        BlockKind::Table(c) => BlockKind::Table(canonical_call(c)),
        BlockKind::TemplateApply(c) => BlockKind::TemplateApply(canonical_call(c)),
        BlockKind::Container(c) => BlockKind::Container(canonical_call(c)),
        other => other.clone(),
    }
}

fn canonical_call(c: &Call) -> Call {
    Call {
        callee: c.callee.clone(),
        parts: c
            .parts
            .iter()
            .map(|p| match p {
                CallPart::Verbatim(s) => CallPart::Verbatim(s.clone()),
                CallPart::Arg(a) => CallPart::Arg(Arg {
                    head: None,
                    name: a.name.clone(),
                    value: match &a.value {
                        ArgValue::Content(d) => ArgValue::Content(canonical(d)),
                        ArgValue::Call(c) => ArgValue::Call(canonical_call(c)),
                        ArgValue::Code(s) => ArgValue::Code(s.clone()),
                    },
                    src: None,
                }),
            })
            .collect(),
    }
}

/// Fold escapes, smart quotes and spaces into text, merge adjacent text and
/// collapse whitespace runs (Typst collapses them too).
pub(crate) fn canonical_inlines(v: &[Inline]) -> Vec<Inline> {
    let mut out: Vec<Inline> = Vec::new();
    let push_text = |out: &mut Vec<Inline>, s: &str| {
        if let Some(Inline {
            kind: InlineKind::Text(t),
            ..
        }) = out.last_mut()
        {
            t.push_str(s);
        } else {
            out.push(Inline::text(s));
        }
    };
    for inl in v {
        let k = match &inl.kind {
            InlineKind::Text(s) => {
                // Like a space node, leading whitespace right after a forced line break is
                // insignificant.
                let after_break = matches!(
                    out.last(),
                    Some(Inline {
                        kind: InlineKind::Linebreak,
                        ..
                    })
                );
                push_text(&mut out, if after_break { s.trim_start() } else { s });
                continue;
            }
            InlineKind::Space { .. } => {
                // A space directly after a forced line break is insignificant.
                if !matches!(
                    out.last(),
                    Some(Inline {
                        kind: InlineKind::Linebreak,
                        ..
                    })
                ) {
                    push_text(&mut out, " ");
                }
                continue;
            }
            InlineKind::Escape(c) => {
                push_text(&mut out, &c.to_string());
                continue;
            }
            InlineKind::SmartQuote { double } => {
                push_text(&mut out, if *double { "\"" } else { "'" });
                continue;
            }
            // `#x;` and `#x` are the same expression (the `;` only ends it).
            InlineKind::Island { text, func } => InlineKind::Island {
                text: text.strip_suffix(';').unwrap_or(text).to_owned(),
                func: func.clone(),
            },
            InlineKind::Strong(b) => InlineKind::Strong(canonical_inlines(b)),
            InlineKind::Emph(b) => InlineKind::Emph(canonical_inlines(b)),
            InlineKind::Link { url, body } => InlineKind::Link {
                url: url.clone(),
                body: body.as_ref().map(|b| canonical_inlines(b)),
            },
            InlineKind::Ref { target, supplement } => InlineKind::Ref {
                target: target.clone(),
                supplement: supplement.as_ref().map(|b| canonical_inlines(b)),
            },
            InlineKind::Mark { mark, args, body } => InlineKind::Mark {
                mark: *mark,
                args: args.clone(),
                body: canonical_inlines(body),
            },
            InlineKind::Styled { args, body } => InlineKind::Styled {
                args: args.clone(),
                body: canonical_inlines(body),
            },
            other => other.clone(),
        };
        out.push(Inline::new(k));
    }
    for inl in &mut out {
        if let InlineKind::Text(t) = &mut inl.kind {
            *t = collapse_ws(t);
        }
    }
    // Drop text that became empty, then collapse spaces across text boundaries.
    out.retain(|i| !matches!(&i.kind, InlineKind::Text(t) if t.is_empty()));
    out
}

fn collapse_ws(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut prev_ws = false;
    for c in s.chars() {
        if c.is_whitespace() && c != '\u{a0}' {
            if !prev_ws {
                out.push(' ');
            }
            prev_ws = true;
        } else {
            out.push(c);
            prev_ws = false;
        }
    }
    out
}

/// Trim leading/trailing whitespace of a block-level inline sequence.
fn trim(mut v: Vec<Inline>) -> Vec<Inline> {
    if let Some(Inline {
        kind: InlineKind::Text(t),
        ..
    }) = v.first_mut()
    {
        *t = t.trim_start().to_string();
    }
    if let Some(Inline {
        kind: InlineKind::Text(t),
        ..
    }) = v.last_mut()
    {
        *t = t.trim_end().to_string();
    }
    v.retain(|i| !matches!(&i.kind, InlineKind::Text(t) if t.is_empty()));
    v
}
