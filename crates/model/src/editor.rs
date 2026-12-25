//! The rich-text editing surface over a Typst source file.
//!
//! [`Editor`] shows a file as a flat list of [`Line`]s: paragraphs, headings and list items are
//! editable text; everything else (code, raw blocks, display math, figures, ...) is an atom line
//! shown but not edited here. Inside a line, text is a sequence of characters with [`Marks`];
//! inline code, math, references and the like are atoms that count as one character.
//!
//! Every [`Command`] edits the projected [`Document`], emits it back (untouched nodes keep their
//! exact bytes, see [`crate::emit()`]) and returns the minimal [`TextEdit`] of the source. The
//! source is then projected again, so it stays the only truth: undo, the source view and
//! outside changes need no reconciliation.
//!
//! Two things Typst cannot represent are handled here:
//! - whitespace Typst would collapse (a leading space, a second space) is not inserted, and a
//!   same-line trailing space is kept by the projection, so the caret never jumps;
//! - an empty paragraph has no source. Enter at the end of a line opens a *phantom* line that
//!   lives in the view only, until text is typed into it or the caret leaves it.

use std::collections::HashMap;
use std::ops::{Range, RangeInclusive};

use unicode_segmentation::UnicodeSegmentation;
use web_time::{Duration, Instant};

use crate::edit::{child_docs, fix_separators, hole_mut};
use crate::emit::{Mode, emit_with_report};
use crate::model::*;
use crate::project::project;

mod clip;
pub use crate::args::{CodeArg, CodeArgKind, LayoutCell, LayoutGrid, Piece};
pub use clip::{Clip, RichBlock, Run, typst_of};

// --- Public types ---------------------------------------------------------------------------

/// Formatting of a piece of text, as bits.
pub type Marks = u16;
pub const STRONG: Marks = 1;
pub const EMPH: Marks = 1 << 1;
pub const UNDERLINE: Marks = 1 << 2;
pub const OVERLINE: Marks = 1 << 3;
pub const STRIKE: Marks = 1 << 4;
pub const HIGHLIGHT: Marks = 1 << 5;
pub const SUB: Marks = 1 << 6;
pub const SUPER: Marks = 1 << 7;
pub const SMALLCAPS: Marks = 1 << 8;
pub const FOOTNOTE: Marks = 1 << 9;
/// `#text(..)[..]`: direct formatting the editor shows but doesn't change.
pub const STYLED: Marks = 1 << 10;
pub const LINK: Marks = 1 << 11;
/// The marks [`Command::ToggleMark`] can add and remove.
pub const TOGGLEABLE: Marks =
    STRONG | EMPH | UNDERLINE | STRIKE | HIGHLIGHT | SUB | SUPER | SMALLCAPS;

/// A caret position: a line and a character offset in it (atoms count as one).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Pos {
    pub line: usize,
    pub offset: usize,
}

impl Pos {
    pub fn new(line: usize, offset: usize) -> Self {
        Self { line, offset }
    }
}

/// An editable destination for a click in the preview.
#[derive(Debug, PartialEq, Eq)]
pub enum PageTarget {
    Text(Pos),
    Field { line: usize, name: String },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Selection {
    pub anchor: Pos,
    pub head: Pos,
}

impl Selection {
    pub fn caret(p: Pos) -> Self {
        Self { anchor: p, head: p }
    }
    pub fn new(anchor: Pos, head: Pos) -> Self {
        Self { anchor, head }
    }
    pub fn is_collapsed(&self) -> bool {
        self.anchor == self.head
    }
    /// (start, end) in document order.
    pub fn ordered(&self) -> (Pos, Pos) {
        if self.anchor <= self.head {
            (self.anchor, self.head)
        } else {
            (self.head, self.anchor)
        }
    }
}

/// One line of the editor view.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    /// Stable identity across edits, for keyed rendering.
    pub key: u64,
    pub kind: LineKind,
    /// Nesting depth: list levels and content holes.
    pub depth: usize,
    pub spans: Vec<Span>,
    /// Length in characters, atoms counting one.
    pub len: usize,
    target: Target,
}

impl Line {
    /// Whether the caret can be placed in this line.
    pub fn is_text(&self) -> bool {
        !matches!(self.kind, LineKind::Atom(_))
    }
    /// Whether this line exists only in the view (an empty line not yet typed into).
    pub fn is_phantom(&self) -> bool {
        matches!(self.target, Target::Phantom)
    }
    /// The visible text; atoms show their display text.
    pub fn text(&self) -> String {
        self.spans.iter().map(|s| s.text.as_str()).collect()
    }
    /// The text with every atom as U+FFFC, one char per offset.
    pub fn plain(&self) -> String {
        self.spans
            .iter()
            .map(|s| {
                if s.atom.is_some() {
                    "\u{FFFC}".into()
                } else {
                    s.text.clone()
                }
            })
            .collect()
    }
    fn same_content(&self, other: &Line) -> bool {
        self.kind == other.kind && self.depth == other.depth && self.spans == other.spans
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum LineKind {
    Paragraph,
    Heading(usize),
    /// The first line of a list item.
    Item(ItemStyle),
    /// A block shown but not edited here.
    Atom(AtomLine),
}

#[derive(Clone, Debug, PartialEq)]
pub enum ItemStyle {
    Bullet,
    /// `+` (None) or an explicit number.
    Numbered(Option<u64>),
    /// A term list item; the term's text.
    Term(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct AtomLine {
    pub kind: AtomKind,
    /// A short label (`grid`, `set text`, `figure`).
    pub label: String,
    /// The block's source (or what is known of it).
    pub source: String,
    /// For a table (or a figure of one) whose cells are editable: its grid. The cells' lines
    /// follow this line, cell by cell.
    pub table: Option<TableShape>,
    /// The block's other content arguments (a caption, a template's `title: [..]`, a
    /// container's body), whose lines follow the table's cells or this line.
    pub holes: Vec<HoleShape>,
    /// A container's code arguments that make content (an image, a value, rows from an array),
    /// shown in their place among its holes. They are not lines: the view shows them.
    pub args: Vec<CodeArg>,
    /// When a grid (`grid(..)`, `table(..)`) is in the container: how its holes and code
    /// arguments are laid out, in columns. Empty otherwise: one after the other.
    pub layout: Vec<Piece>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HoleShape {
    /// The argument's name (None for a positional one).
    pub name: Option<String>,
    /// How many lines are this argument's (at least one).
    pub lines: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TableShape {
    pub columns: usize,
    /// Each column's width, as the table gives it.
    pub widths: Vec<ColumnWidth>,
    pub cells: Vec<CellShape>,
}

/// A table column's width.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ColumnWidth {
    /// As wide as its content.
    Auto,
    /// A share of the remaining width (`1fr`).
    Fr(f64),
    /// A fixed width, in points.
    Pt(f64),
    /// A share of the available width (`30%` is 0.3).
    Ratio(f64),
}

// (Widths are parsed from literals, never NaN.)
impl Eq for ColumnWidth {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CellShape {
    /// How many of the lines after the table line are this cell's (at least one).
    pub lines: usize,
    pub colspan: usize,
    pub rowspan: usize,
    /// An explicit column and row (`table.cell(x: .., y: ..)`), from 0.
    pub x: Option<usize>,
    pub y: Option<usize>,
    /// In `table.header(..)`.
    pub header: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AtomKind {
    Code,
    Raw,
    Equation,
    Image,
    Figure,
    Table,
    PageBreak,
    Template,
    /// A call with content arguments; the content follows as deeper lines.
    Container,
    Comment,
    Error,
}

/// A run of text with the same marks, or one atom.
#[derive(Clone, Debug, PartialEq)]
pub struct Span {
    /// Text, or an atom's display text.
    pub text: String,
    pub marks: Marks,
    pub atom: Option<InlineAtom>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct InlineAtom {
    pub kind: InlineAtomKind,
    /// The atom's Typst source.
    pub source: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InlineAtomKind {
    Raw,
    Math,
    Link,
    Ref,
    Label,
    Comment,
    Code,
    Linebreak,
}

/// The block types a line can be switched to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockType {
    Paragraph,
    Heading(usize),
    Bullet,
    Numbered,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    Char,
    Word,
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Command {
    /// Type or paste text over the selection; newlines split lines. `marks`, when given, is the
    /// full set of toggleable marks the text gets (marks stored by toggling at a caret).
    Insert {
        text: String,
        marks: Option<Marks>,
    },
    /// Paste a Typst fragment over the selection (copied in an editor, or made from another
    /// app's formatted text by [`typst_of`]): one edit, joined into the text around the caret.
    Paste {
        typst: String,
    },
    DeleteBackward(Unit),
    DeleteForward(Unit),
    /// Enter.
    Split,
    /// Shift+Enter: a forced line break (`\`).
    LineBreak,
    ToggleMark(Marks),
    SetType(BlockType),
    /// Tab: list items in the selection nest one level deeper (under the item before them).
    /// In a table cell (not in a list), Tab moves to the next cell (adding a row after the last).
    Indent,
    /// Shift+Tab: nested list items in the selection move up one level; in a table cell, the
    /// caret moves to the previous cell.
    Outdent,
    /// Add or remove a row or column of the table the caret is in.
    Table(TableOp),
    /// Set a named argument of the document's `#set func(..)` rule (None: remove it), adding
    /// the rule to the preamble if there is none. `value` is Typst source.
    SetRuleArg {
        func: String,
        name: String,
        value: Option<String>,
    },
    /// Insert a new block after the caret's line (or in place of an empty line).
    InsertBlock(NewBlock),
    /// Make the selected text a link to a URL (None: remove links from it). At a caret, insert
    /// the link itself (`#link("..")`).
    SetLink(Option<String>),
    /// Set a template argument (`#show: t.with(name: ..)`) of the template on `line` to a
    /// string or a boolean.
    SetField {
        line: usize,
        name: String,
        value: FieldValue,
    },
    /// Edit a numeric, list or record argument of the template on `line`.
    EditField {
        line: usize,
        name: String,
        edit: crate::value::ValueEdit,
    },
    Undo,
    Redo,
}

impl Command {
    pub fn insert(text: impl Into<String>) -> Self {
        Self::Insert {
            text: text.into(),
            marks: None,
        }
    }
}

/// A template (`#show: name.with(..)`) and its arguments, for a fields panel.
#[derive(Clone, Debug, PartialEq)]
pub struct Template {
    /// Its line.
    pub line: usize,
    pub name: String,
    pub fields: Vec<Field>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    pub name: String,
    pub value: FieldValue,
}

#[derive(Clone, Debug, PartialEq)]
pub enum FieldValue {
    /// A string literal (its value).
    Text(String),
    Bool(bool),
    /// Content: its lines follow the template's line.
    Content,
    /// A number, date, array or dictionary of literal data.
    Data(crate::value::Value),
    /// Anything else, as source.
    Other(String),
}

/// A block the editor can insert.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NewBlock {
    /// Empty cells; with a header row (`table.header`) if `header`.
    Table {
        columns: usize,
        rows: usize,
        header: bool,
    },
    /// `#image(path)`, or in a `#figure` with an (empty) caption.
    Image {
        path: String,
        figure: bool,
    },
    PageBreak,
}

impl NewBlock {
    fn source(&self) -> String {
        match self {
            NewBlock::Table {
                columns,
                rows,
                header,
            } => {
                let row = vec!["[]"; *columns].join(", ");
                // Equal columns across the width, as a word processor makes them.
                let mut s = format!("#table(\n  columns: (1fr,) * {columns},\n");
                if *header {
                    s.push_str(&format!("  table.header({row}),\n"));
                }
                for _ in 0..*rows {
                    s.push_str(&format!("  {row},\n"));
                }
                s.push(')');
                s
            }
            NewBlock::Image {
                path,
                figure: false,
            } => format!("#image({})", quote_string(path)),
            NewBlock::Image { path, figure: true } => format!(
                "#figure(\n  image({}, width: 80%),\n  caption: [],\n)",
                quote_string(path)
            ),
            NewBlock::PageBreak => "#pagebreak()".into(),
        }
    }
}

/// A row or column edit of a table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TableOp {
    AddRow { above: bool },
    AddColumn { left: bool },
    DeleteRow,
    DeleteColumn,
}

/// A replacement of a half-open UTF-8 byte range in the **prior** source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextEdit {
    pub range: Range<usize>,
    pub replacement: String,
}

/// The outcome of a command.
#[derive(Clone, Debug, PartialEq)]
pub struct Applied {
    /// The source change, if any (a phantom line or a mark stored at a caret changes none).
    pub edit: Option<TextEdit>,
    pub selection: Selection,
}

#[derive(Clone, Debug, PartialEq, thiserror::Error)]
#[non_exhaustive]
pub enum EditError {
    #[error("the position is not in editable text")]
    NotEditable,
    #[error("no such line")]
    NoSuchLine,
    #[error("the edit could not be written back as Typst: {0}")]
    Emit(String),
    #[error("nothing to undo or redo")]
    NoHistory,
}

// --- Editor ---------------------------------------------------------------------------------

/// The editing state of one source file.
pub struct Editor {
    text: String,
    doc: Document,
    lines: Vec<Line>,
    phantom: Option<Phantom>,
    /// A replacement that reached the end of a link keeps typing inside until the caret moves.
    link_end: Option<Pos>,
    /// Block path → first and last line of the block.
    spans: HashMap<Path, (usize, usize)>,
    next_key: u64,
    blanks: FieldBlanks,
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    group: Option<(Group, Selection, Instant)>,
    /// Commands after which the edited model's lines differed from the re-projected source's
    /// (a bug if ever non-zero; the source still wins), and the first difference seen.
    #[cfg(test)]
    pub(crate) mismatches: usize,
    #[cfg(test)]
    pub(crate) last_mismatch: Option<String>,
}

/// Indices from the root document: block, hole, block, hole, ..., block.
type Path = Vec<usize>;

/// Keyed by the source start of the named argument, unique even for repeated templates.
type FieldBlanks = HashMap<usize, crate::value::Blanks>;

#[derive(Clone, Debug, PartialEq)]
enum Target {
    /// A paragraph or heading (also an item's first paragraph): editable inlines.
    Block(Path),
    /// A list item without a paragraph of its own.
    EmptyItem(Path),
    /// An empty table cell (`[]`): the path of its document.
    EmptyDoc(Path),
    Atom(Path),
    Phantom,
}

#[derive(Clone, Debug, PartialEq)]
struct Phantom {
    /// The document it would be inserted into (an even-length path: block, hole, ...).
    parent: Path,
    index: usize,
    kind: NewKind,
    key: u64,
}

#[derive(Clone, Debug, PartialEq)]
enum NewKind {
    Paragraph,
    Heading(usize),
    Item(ItemMarker),
}

/// Where a deletion ends.
#[derive(Clone, Copy, Debug)]
enum End {
    /// At a position (excluded).
    At(Pos),
    /// After a line, with all of it.
    Through(usize),
}

impl End {
    fn line(self) -> usize {
        match self {
            End::At(p) => p.line,
            End::Through(l) => l,
        }
    }
}

/// Where an operation leaves the caret, in model terms.
#[derive(Clone, Debug, PartialEq)]
enum Loc {
    Text(Path, usize),
    EmptyItem(Path),
    EmptyDoc(Path),
    Phantom,
    Atom(Path),
}

#[derive(Clone, Debug)]
struct Snapshot {
    text: String,
    blanks: FieldBlanks,
    selection: Selection,
}

#[derive(Debug, PartialEq, Eq)]
enum Group {
    Typing,
    Deleting,
    Field {
        line: usize,
        name: String,
        path: Vec<crate::value::Step>,
    },
    Other,
}

const GROUP_WINDOW: Duration = Duration::from_millis(1000);

impl Editor {
    pub fn new(text: impl Into<String>) -> Self {
        let text = text.into();
        let doc = project(&text);
        let mut editor = Self {
            text,
            doc,
            lines: Vec::new(),
            phantom: None,
            link_end: None,
            spans: HashMap::new(),
            next_key: 1,
            blanks: FieldBlanks::new(),
            undo: Vec::new(),
            redo: Vec::new(),
            group: None,
            #[cfg(test)]
            mismatches: 0,
            #[cfg(test)]
            last_mismatch: None,
        };
        editor.relines();
        editor
    }

    /// The current source text.
    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn lines(&self) -> &[Line] {
        &self.lines
    }

    pub fn document(&self) -> &Document {
        &self.doc
    }

    /// Replace the source from outside (the source view, another tool). Undoable.
    pub fn set_text(&mut self, text: impl Into<String>, selection: Selection) {
        let text = text.into();
        if text == self.text {
            return;
        }
        self.record(Group::Other, selection, selection);
        self.blanks.clear();
        self.text = text;
        self.doc = project(&self.text);
        self.phantom = None;
        self.relines();
    }

    /// A position moved into the nearest valid place.
    pub fn clamp(&self, p: Pos) -> Pos {
        if self.lines.is_empty() {
            return Pos::default();
        }
        let line = p.line.min(self.lines.len() - 1);
        Pos::new(line, p.offset.min(self.lines[line].len))
    }

    /// The selection the editor is in now. Moving the caret out of a phantom line removes it;
    /// returns the (renumbered) selection and whether the lines changed.
    pub fn select(&mut self, selection: Selection) -> (Selection, bool) {
        if self.link_end.map(Selection::caret) != Some(selection) {
            self.link_end = None;
        }
        let Some(at) = self.phantom_line() else {
            return (self.clamp_selection(selection), false);
        };
        if (selection.anchor.line == at && selection.head.line == at) || self.is_tail_phantom() {
            return (self.clamp_selection(selection), false);
        }
        self.phantom = None;
        self.relines();
        let shift = |p: Pos| {
            if p.line > at {
                Pos::new(p.line - 1, p.offset)
            } else {
                p
            }
        };
        (
            self.clamp_selection(Selection::new(
                shift(selection.anchor),
                shift(selection.head),
            )),
            true,
        )
    }

    fn clamp_selection(&self, s: Selection) -> Selection {
        Selection::new(self.clamp(s.anchor), self.clamp(s.head))
    }

    fn phantom_line(&self) -> Option<usize> {
        self.phantom.as_ref()?;
        self.lines.iter().position(Line::is_phantom)
    }

    /// The marks of the text a caret at `p` continues (the character before it).
    pub fn marks_at(&self, p: Pos) -> Marks {
        let Some(flat) = self.flat_of_line(p.line) else {
            return 0;
        };
        if flat.segs.is_empty() {
            return 0;
        }
        let k = if p.offset > 0 { p.offset - 1 } else { 0 };
        flat.marks(k.min(flat.segs.len() - 1))
    }

    /// Whether every character in the selection has `mark` (at a caret: the marks there).
    pub fn has_mark(&self, s: Selection, mark: Marks) -> bool {
        if s.is_collapsed() {
            return self.marks_at(s.head) & mark != 0;
        }
        let ranges = self.line_ranges(s);
        let mut any = false;
        for (line, r) in &ranges {
            let Some(flat) = self.flat_of_line(*line) else {
                continue;
            };
            for k in r.clone() {
                any = true;
                if flat.marks(k) & mark == 0 {
                    return false;
                }
            }
        }
        any
    }

    /// The block type of a line, if it is text.
    pub fn line_type(&self, line: usize) -> Option<BlockType> {
        Some(match &self.lines.get(line)?.kind {
            LineKind::Paragraph => BlockType::Paragraph,
            LineKind::Heading(l) => BlockType::Heading(*l),
            LineKind::Item(ItemStyle::Numbered(_)) => BlockType::Numbered,
            LineKind::Item(_) => BlockType::Bullet,
            LineKind::Atom(_) => return None,
        })
    }

    /// The line and offset of a source byte (e.g. from a click on the rendered page).
    pub fn pos_at_byte(&self, byte: usize) -> Option<Pos> {
        let p = self.direct_pos_at_byte(byte)?;
        // A position in an atom line (or a nested one): the next text line.
        if self.lines[p.line].is_text() {
            Some(p)
        } else {
            Some(self.next_text(p.line).unwrap_or(p))
        }
    }

    /// Preview clicks must not redirect generated output to unrelated text after its code.
    pub fn page_target(&self, byte: usize) -> Option<PageTarget> {
        let p = self.direct_pos_at_byte(byte)?;
        let line = &self.lines[p.line];
        if line.is_text() {
            return Some(PageTarget::Text(p));
        }
        let call = template_at(&self.doc, line)?;
        let arg = call
            .args()
            .find(|a| a.src.as_ref().is_some_and(|r| r.contains(&byte)))?;
        let ArgValue::Code(code) = &arg.value else {
            return None;
        };
        if byte < arg.head.as_ref()?.end || parse_string(code).is_none() {
            return None;
        }
        Some(PageTarget::Field {
            line: p.line,
            name: arg.name.clone()?,
        })
    }

    fn direct_pos_at_byte(&self, byte: usize) -> Option<Pos> {
        let mut atom = None;
        for (i, line) in self.lines.iter().enumerate() {
            let path = match &line.target {
                Target::Block(p) => p,
                Target::Atom(p) => {
                    let src = block_ref(&self.doc, p).and_then(|b| b.src.clone());
                    if src.is_some_and(|r| r.contains(&byte)) {
                        atom = Some(Pos::new(i, 0));
                    }
                    continue;
                }
                _ => continue,
            };
            let Some(block) = block_ref(&self.doc, path) else {
                continue;
            };
            let Some(src) = &block.src else { continue };
            if byte < src.start || byte > src.end {
                continue;
            }
            let flat = Flat::of(inlines_ref(block).map_or(&[][..], Vec::as_slice));
            for (k, seg) in flat.segs.iter().enumerate() {
                if let Some(r) = seg.byte_range()
                    && r.end > byte
                {
                    return Some(Pos::new(i, k));
                }
            }
            return Some(Pos::new(i, line.len));
        }
        atom
    }

    fn next_text(&self, from: usize) -> Option<Pos> {
        (from..self.lines.len())
            .find(|&l| self.lines[l].is_text())
            .map(|l| Pos::new(l, 0))
    }

    /// The source byte of a position (to show where the caret lands on the page).
    pub fn byte_at_pos(&self, p: Pos) -> Option<usize> {
        let line = self.lines.get(p.line)?;
        match &line.target {
            Target::Block(path) => {
                let block = block_ref(&self.doc, path)?;
                let flat = Flat::of(inlines_ref(block)?);
                if let Some(r) = flat.segs.get(p.offset).and_then(Seg::byte_range) {
                    return Some(r.start);
                }
                flat.segs
                    .iter()
                    .rev()
                    .find_map(Seg::byte_range)
                    .map(|r| r.end)
                    .or(block.src.as_ref().map(|r| r.end))
            }
            Target::Atom(path) | Target::EmptyItem(path) => {
                block_ref(&self.doc, path)?.src.as_ref().map(|r| r.start)
            }
            Target::EmptyDoc(path) => block_ref(&self.doc, &path[..path.len() - 1])?
                .src
                .as_ref()
                .map(|r| r.start),
            Target::Phantom => None,
        }
    }

    /// Give a line a fresh key, so a keyed view rebuilds its element (after the browser
    /// changed it, e.g. during IME composition).
    pub fn rekey(&mut self, line: usize) {
        let key = self.fresh_key();
        if let Some(l) = self.lines.get_mut(line) {
            l.key = key;
            if l.is_phantom()
                && let Some(p) = &mut self.phantom
            {
                p.key = key;
            }
        }
    }

    // --- Commands -----------------------------------------------------------------------------

    /// Clamp the selection and run one command. Use the returned selection
    /// even if there is no text edit. Errors leave source and history intact.
    pub fn apply(&mut self, selection: Selection, command: Command) -> Result<Applied, EditError> {
        let selection = self.clamp_selection(selection);
        match command {
            Command::Undo => return self.restore(true, selection),
            Command::Redo => return self.restore(false, selection),
            _ => {}
        }
        let doc_before = self.doc.clone();
        let phantom_before = self.phantom.clone();
        let group = match &command {
            Command::Insert { text, .. } if !text.contains('\n') && text.chars().count() <= 2 => {
                Group::Typing
            }
            Command::DeleteBackward(Unit::Char) | Command::DeleteForward(Unit::Char) => {
                Group::Deleting
            }
            Command::SetField {
                line,
                name,
                value: FieldValue::Text(_),
            } => Group::Field {
                line: *line,
                name: name.clone(),
                path: vec![],
            },
            Command::EditField {
                line,
                name,
                edit:
                    crate::value::ValueEdit::SetStr(path, _)
                    | crate::value::ValueEdit::SetInt(path, _)
                    | crate::value::ValueEdit::SetFloat(path, _),
            } => Group::Field {
                line: *line,
                name: name.clone(),
                path: path.clone(),
            },
            _ => Group::Other,
        };
        let mut blanks = self.blanks.clone();
        let result = self.run(selection, command, &mut blanks);
        let caret = match result {
            Ok(c) => c,
            Err(e) => {
                self.doc = doc_before;
                self.phantom = phantom_before;
                return Err(e);
            }
        };
        self.commit(selection, caret, group, doc_before, phantom_before, blanks)
    }

    fn run(
        &mut self,
        sel: Selection,
        command: Command,
        blanks: &mut FieldBlanks,
    ) -> Result<Caret, EditError> {
        let (start, end) = sel.ordered();
        let collapsed = sel.is_collapsed();
        Ok(match command {
            Command::Insert { text, marks } => {
                if start.line == end.line
                    && (!collapsed || self.link_end == Some(start))
                    && !text.is_empty()
                    && !text.contains(['\n', '\r', '\u{2028}', '\u{2029}'])
                    && let Some(caret) = self.replace_in_link(start, end, &text, marks)?
                {
                    return Ok(caret);
                }
                if collapsed {
                    let at = self.loc(start)?;
                    return Ok(Caret::Loc(self.insert(at, &text, marks)?));
                }
                // Deleting a word can drop the space after it. Give the replacement that
                // space and leave the caret before it.
                let spaced = self.needs_space_after(start, end, &text);
                let at = self.delete_range(start, end)?;
                if !spaced {
                    return Ok(Caret::Loc(self.insert(at, &text, marks)?));
                }
                match self.insert(at, &format!("{text} "), marks)? {
                    Loc::Text(path, off) if off > 0 => Caret::Loc(Loc::Text(path, off - 1)),
                    loc => Caret::Loc(loc),
                }
            }
            Command::Paste { typst } => {
                if collapsed {
                    let at = self.loc(start)?;
                    return Ok(Caret::Loc(self.paste(at, &typst)?));
                }
                // A leading space collapses against the space before the selected word.
                // Keep the space after the word unless the fragment supplies it.
                let spaced = self.needs_space_after(start, end, typst.trim_start_matches(' '));
                let at = self.delete_range(start, end)?;
                let at = self.paste(at, &typst)?;
                if let (true, Loc::Text(path, off)) = (spaced, &at) {
                    self.with_flat(path, |f| f.insert_space_before(*off))?;
                }
                Caret::Loc(at)
            }
            Command::DeleteBackward(unit) => {
                let at = if collapsed {
                    self.delete_backward(start, unit)?
                } else {
                    self.delete_range(start, end)?
                };
                Caret::Loc(self.drop_if_empty(at)?)
            }
            Command::DeleteForward(unit) => {
                let at = if collapsed {
                    self.delete_forward(start, unit)?
                } else {
                    self.delete_range(start, end)?
                };
                Caret::Loc(self.drop_if_empty(at)?)
            }
            Command::Split => {
                let at = if collapsed {
                    self.loc(start)?
                } else {
                    self.delete_range(start, end)
                        .and_then(|l| self.drop_if_empty(l))?
                };
                Caret::Loc(self.split(at)?)
            }
            Command::LineBreak => {
                let at = if collapsed {
                    self.loc(start)?
                } else {
                    self.delete_range(start, end)?
                };
                Caret::Loc(self.line_break(at)?)
            }
            Command::ToggleMark(mark) => {
                if !collapsed {
                    self.toggle_mark(sel, mark)?;
                }
                Caret::Keep
            }
            Command::SetType(ty) => {
                self.set_type(sel, ty)?;
                Caret::Keep
            }
            Command::Indent | Command::Outdent => {
                let back = matches!(command, Command::Outdent);
                let in_list = (start.line..=end.line)
                    .any(|l| matches!(self.lines[l].kind, LineKind::Item(_)));
                match self.cell_tab(start, back, in_list)? {
                    Some(loc) => Caret::Loc(loc),
                    // The empty item Enter opened: it nests (or lifts) before it has text.
                    None if collapsed && self.lines[start.line].is_phantom() => {
                        self.nest_phantom(!back);
                        Caret::Loc(Loc::Phantom)
                    }
                    None => {
                        self.nest(sel, !back)?;
                        Caret::Keep
                    }
                }
            }
            Command::Table(op) => Caret::Loc(self.table_op(start, op)?),
            Command::SetRuleArg { func, name, value } => {
                self.set_rule_arg(start, &func, &name, value.as_deref())?
            }
            Command::InsertBlock(new) => Caret::Loc(self.insert_new_block(start, new)?),
            Command::SetLink(url) => {
                if collapsed {
                    Caret::Loc(self.insert_link(start, url.ok_or(EditError::NotEditable)?)?)
                } else {
                    self.set_link(sel, url)?;
                    Caret::Keep
                }
            }
            Command::EditField { line, name, edit } => {
                self.edit_field(line, &name, &edit, blanks)?;
                Caret::Keep
            }
            Command::SetField { line, name, value } => {
                self.set_field(line, &name, value)?;
                Caret::Keep
            }
            Command::Undo | Command::Redo => unreachable!(),
        })
    }

    fn commit(
        &mut self,
        before: Selection,
        caret: Caret,
        group: Group,
        doc_before: Document,
        phantom_before: Option<Phantom>,
        blanks: FieldBlanks,
    ) -> Result<Applied, EditError> {
        lift_code_paragraphs(&mut self.doc);
        let (new_text, report) = emit_with_report(&self.doc, &self.text, Mode::Preserve);
        if !report.failures.is_empty() {
            self.doc = doc_before;
            self.phantom = phantom_before;
            return Err(EditError::Emit(report.failures.join("; ")));
        }
        // The lines of the edited model, to resolve the caret and check the round trip.
        let edited = flatten(&self.doc, self.phantom.as_ref());
        let edit = diff(&self.text, &new_text);
        // Re-project even without a text change: the edited model lost its source ranges.
        let projected = project(&new_text);
        let blanks = rebase_blanks(blanks, &edited, &self.doc, &projected);
        self.doc = projected;
        self.relines();
        #[cfg(test)]
        {
            let real = |l: &&Line| !l.is_phantom();
            let (a, b): (Vec<&Line>, Vec<&Line>) = (
                edited.iter().filter(real).collect(),
                self.lines.iter().filter(real).collect(),
            );
            let same = a.len() == b.len()
                && a.iter()
                    .zip(&b)
                    .all(|(x, y)| x.plain() == y.plain() && same_kind(&x.kind, &y.kind));
            if !same {
                self.mismatches += 1;
                let i = a
                    .iter()
                    .zip(&b)
                    .position(|(x, y)| x.plain() != y.plain() || !same_kind(&x.kind, &y.kind));
                self.last_mismatch = Some(match i {
                    Some(i) => format!(
                        "line {i}: edited {:?} {:?} vs source {:?} {:?}",
                        a[i].kind,
                        a[i].plain(),
                        b[i].kind,
                        b[i].plain()
                    ),
                    None => format!("{} lines edited vs {} from the source", a.len(), b.len()),
                });
            }
        }
        let selection = match caret {
            Caret::Keep => self.clamp_selection(before),
            Caret::Loc(loc) => Selection::caret(self.resolve(&loc, &edited)),
            Caret::LinkEnd(loc) => {
                let pos = self.resolve(&loc, &edited);
                self.link_end = Some(pos);
                Selection::caret(pos)
            }
        };
        if edit.is_some() {
            self.record(group, before, selection);
            self.text = new_text;
        } else if group == Group::Other {
            // Enter on an empty line, a mark stored at the caret: typing after it is a new step.
            self.group = None;
        }
        self.blanks = blanks;
        Ok(Applied { edit, selection })
    }

    fn resolve(&self, loc: &Loc, edited: &[Line]) -> Pos {
        let found = match loc {
            Loc::Text(path, off) => edited
                .iter()
                .position(
                    |l| matches!(&l.target, Target::Block(p) | Target::EmptyItem(p) if p == path),
                )
                .map(|i| Pos::new(i, *off)),
            Loc::EmptyItem(path) | Loc::Atom(path) => edited
                .iter()
                .position(
                    |l| matches!(&l.target, Target::EmptyItem(p) | Target::Atom(p) if p == path),
                )
                .map(|i| Pos::new(i, 0)),
            Loc::Phantom => edited
                .iter()
                .position(Line::is_phantom)
                .map(|i| Pos::new(i, 0)),
            Loc::EmptyDoc(path) => edited
                .iter()
                .position(|l| matches!(&l.target, Target::EmptyDoc(p) if p == path))
                .map(|i| Pos::new(i, 0)),
        };
        self.clamp(found.unwrap_or_default())
    }

    fn record(&mut self, group: Group, before: Selection, after: Selection) {
        let now = Instant::now();
        let merge = self.group.as_ref().is_some_and(|(previous, caret, at)| {
            // Field inputs have their own caret; the rich selection belongs to the body.
            *previous == group
                && (matches!(group, Group::Field { .. }) || *caret == before)
                && now.duration_since(*at) < GROUP_WINDOW
        });
        if !merge {
            self.undo.push(Snapshot {
                text: self.text.clone(),
                blanks: self.blanks.clone(),
                selection: before,
            });
            if self.undo.len() > 500 {
                self.undo.remove(0);
            }
        }
        self.group = (group != Group::Other).then_some((group, after, now));
        self.redo.clear();
    }

    fn restore(&mut self, undo: bool, selection: Selection) -> Result<Applied, EditError> {
        let snapshot = if undo {
            self.undo.pop()
        } else {
            self.redo.pop()
        }
        .ok_or(EditError::NoHistory)?;
        let current = Snapshot {
            text: self.text.clone(),
            blanks: std::mem::take(&mut self.blanks),
            selection,
        };
        if undo {
            self.redo.push(current)
        } else {
            self.undo.push(current)
        }
        self.group = None;
        let edit = diff(&self.text, &snapshot.text);
        self.text = snapshot.text;
        self.blanks = snapshot.blanks;
        self.doc = project(&self.text);
        self.phantom = None;
        self.relines();
        Ok(Applied {
            edit,
            selection: self.clamp_selection(snapshot.selection),
        })
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    // --- Lines --------------------------------------------------------------------------------

    fn relines(&mut self) {
        self.link_end = None;
        if self.phantom.is_none() && !self.ends_with_text() {
            // Somewhere to type after trailing code, or in an empty file.
            let key = self.fresh_key();
            self.phantom = Some(Phantom {
                parent: Vec::new(),
                index: self.doc.blocks.len(),
                kind: NewKind::Paragraph,
                key,
            });
        }
        let mut lines = flatten(&self.doc, self.phantom.as_ref());
        // Keys: unchanged lines at both ends keep theirs, changed ones in between reuse keys in
        // order, so an edited line keeps its element.
        let old = &self.lines;
        let mut p = 0;
        while p < old.len() && p < lines.len() && old[p].same_content(&lines[p]) {
            lines[p].key = old[p].key;
            p += 1;
        }
        let mut s = 0;
        while s < old.len() - p
            && s < lines.len() - p
            && old[old.len() - 1 - s].same_content(&lines[lines.len() - 1 - s])
        {
            let n = lines.len();
            lines[n - 1 - s].key = old[old.len() - 1 - s].key;
            s += 1;
        }
        let old_mid: Vec<u64> = old[p..old.len() - s].iter().map(|l| l.key).collect();
        let n = lines.len();
        for (i, line) in lines[p..n - s].iter_mut().enumerate() {
            line.key = match old_mid.get(i) {
                Some(&k) => k,
                None => {
                    self.next_key += 1;
                    self.next_key
                }
            };
        }
        if let Some(ph) = &mut self.phantom
            && let Some(line) = lines.iter_mut().find(|l| l.is_phantom())
        {
            // A phantom keeps its own key while it lives.
            line.key = ph.key;
        }
        let mut spans: HashMap<Path, (usize, usize)> = HashMap::new();
        for (i, line) in lines.iter().enumerate() {
            let path = match &line.target {
                Target::Block(p) | Target::EmptyItem(p) | Target::Atom(p) | Target::EmptyDoc(p) => {
                    p
                }
                Target::Phantom => continue,
            };
            for len in (1..=path.len()).step_by(2) {
                spans
                    .entry(path[..len].to_vec())
                    .and_modify(|s| s.1 = i)
                    .or_insert((i, i));
            }
        }
        self.spans = spans;
        self.lines = lines;
    }

    /// Whether the document's last top-level line is text (not code or another atom).
    fn ends_with_text(&self) -> bool {
        matches!(
            self.doc.blocks.last().map(|b| &b.kind),
            Some(BlockKind::Paragraph(_) | BlockKind::Heading { .. } | BlockKind::Item { .. })
        )
    }

    /// The phantom that keeps a place to type at the end of the document.
    fn is_tail_phantom(&self) -> bool {
        self.phantom.as_ref().is_some_and(|p| {
            p.parent.is_empty() && p.index == self.doc.blocks.len() && !self.ends_with_text()
        })
    }

    fn fresh_key(&mut self) -> u64 {
        self.next_key += 1;
        self.next_key
    }

    fn loc(&self, p: Pos) -> Result<Loc, EditError> {
        let line = self.lines.get(p.line).ok_or(EditError::NoSuchLine)?;
        Ok(match &line.target {
            Target::Block(path) => Loc::Text(path.clone(), p.offset.min(line.len)),
            Target::EmptyItem(path) => Loc::EmptyItem(path.clone()),
            Target::EmptyDoc(path) => Loc::EmptyDoc(path.clone()),
            Target::Atom(path) => Loc::Atom(path.clone()),
            Target::Phantom => Loc::Phantom,
        })
    }

    fn flat_of_line(&self, line: usize) -> Option<Flat> {
        match &self.lines.get(line)?.target {
            Target::Block(path) => Some(Flat::of(inlines_ref(block_ref(&self.doc, path)?)?)),
            _ => None,
        }
    }

    /// The character range of each text line a selection covers.
    fn line_ranges(&self, s: Selection) -> Vec<(usize, Range<usize>)> {
        let (a, b) = s.ordered();
        (a.line..=b.line)
            .filter(|&l| self.lines[l].is_text())
            .map(|l| {
                let start = if l == a.line { a.offset } else { 0 };
                let end = if l == b.line {
                    b.offset
                } else {
                    self.lines[l].len
                };
                (l, start..end.max(start))
            })
            .collect()
    }

    // --- Operations on the model ----------------------------------------------------------------

    fn with_flat<R>(
        &mut self,
        path: &[usize],
        f: impl FnOnce(&mut Flat) -> R,
    ) -> Result<R, EditError> {
        let mut flat = self.take_flat(path)?;
        let r = f(&mut flat);
        self.put_flat(path, flat)?;
        Ok(r)
    }

    fn take_flat(&self, path: &[usize]) -> Result<Flat, EditError> {
        Ok(Flat::of(
            inlines_ref(block_ref(&self.doc, path).ok_or(EditError::NotEditable)?)
                .ok_or(EditError::NotEditable)?,
        ))
    }

    fn put_flat(&mut self, path: &[usize], flat: Flat) -> Result<(), EditError> {
        let block = block_mut(&mut self.doc, path).ok_or(EditError::NotEditable)?;
        block.src = None;
        *inlines_mut(block).ok_or(EditError::NotEditable)? = flat.rebuild();
        normalize_heading(block);
        Ok(())
    }

    /// Replace within one label before deletion can lose its link. A collapsed selection here
    /// continues a replacement at the label's end, taking the preceding character's wrappers.
    fn replace_in_link(
        &mut self,
        start: Pos,
        end: Pos,
        text: &str,
        marks: Option<Marks>,
    ) -> Result<Option<Caret>, EditError> {
        let Loc::Text(path, off) = self.loc(start)? else {
            return Ok(None);
        };
        let mut flat = self.take_flat(&path)?;
        let Some(last) = flat.segs[..end.offset].last() else {
            return Ok(None);
        };
        let mut wrap = last.wrap.clone();
        if start != end {
            // Each wrapper is contiguous, so the two ends determine the shared wrappers.
            wrap.retain(|w| flat.segs[off].wrap.contains(w));
        }
        let Some(link) = wrap
            .iter()
            .find(|&&w| matches!(flat.wrappers[w].kind, InlineKind::Link { .. }))
        else {
            return Ok(None);
        };
        let at_end = !flat
            .segs
            .get(end.offset)
            .is_some_and(|s| s.wrap.contains(link));
        // Insert first so space cleanup sees the replacement, not a gap between words.
        let n = flat.insert_wrapped(off, text, marks, wrap);
        flat.delete(off + n..end.offset + n);
        self.put_flat(&path, flat)?;
        let loc = Loc::Text(path, off + n);
        Ok(Some(if at_end && n > 0 {
            Caret::LinkEnd(loc)
        } else {
            Caret::Loc(loc)
        }))
    }

    fn insert(&mut self, at: Loc, text: &str, marks: Option<Marks>) -> Result<Loc, EditError> {
        let text = text
            .replace("\r\n", "\n")
            .replace(['\r', '\u{2028}', '\u{2029}'], "\n")
            .replace('\t', " ");
        // Typing on an atom line (a figure, a code block) starts a paragraph after it.
        let at = self.after_atom(at);
        let mut loc = at;
        // A line break is a paragraph break; blank lines after it add nothing (one\n\ntwo is two
        // paragraphs, as one\ntwo: splitting again would leave the rest on its own).
        let mut blank = false;
        for (i, chunk) in text.split('\n').enumerate() {
            if i > 0 && !blank {
                loc = self.split(loc)?;
            }
            blank = i > 0 && chunk.trim().is_empty();
            if !chunk.is_empty() {
                loc = self.insert_chunk(loc, chunk, marks)?;
            }
        }
        Ok(loc)
    }

    fn insert_chunk(
        &mut self,
        at: Loc,
        text: &str,
        marks: Option<Marks>,
    ) -> Result<Loc, EditError> {
        match at {
            Loc::Text(path, off) => {
                let n = self.with_flat(&path, |f| f.insert_text(off, text, marks))?;
                Ok(Loc::Text(path, off + n))
            }
            at @ (Loc::Phantom | Loc::EmptyItem(_)) => {
                let mut flat = Flat::default();
                if flat.insert_text(0, text, marks) == 0 {
                    return Ok(at);
                }
                self.new_text_block(at, flat)
            }
            Loc::Atom(_) | Loc::EmptyDoc(_) => Err(EditError::NotEditable),
        }
    }

    /// Make text the content of an empty line (a phantom, or an item without text of its
    /// own). Returns the caret after the text.
    fn new_text_block(&mut self, at: Loc, flat: Flat) -> Result<Loc, EditError> {
        let n = flat.segs.len();
        match at {
            Loc::Phantom => {
                let ph = self.phantom.clone().ok_or(EditError::NotEditable)?;
                self.phantom = None;
                let para = |inlines| Block {
                    lead: Gap {
                        breaks: 0,
                        src: None,
                    },
                    ..Block::new(BlockKind::Paragraph(inlines))
                };
                let (kind, inner) = match ph.kind {
                    NewKind::Paragraph => (BlockKind::Paragraph(flat.rebuild()), vec![]),
                    NewKind::Heading(level) => (
                        BlockKind::Heading {
                            level,
                            body: flat.rebuild(),
                        },
                        vec![],
                    ),
                    NewKind::Item(marker) => (
                        BlockKind::Item {
                            marker,
                            body: Document {
                                blocks: vec![para(flat.rebuild())],
                                trailing: Gap::default(),
                            },
                        },
                        vec![0, 0],
                    ),
                };
                let path = self.insert_block(&ph.parent, ph.index, Block::new(kind))?;
                Ok(Loc::Text([path, inner].concat(), n))
            }
            Loc::EmptyItem(item) => {
                let block = block_mut(&mut self.doc, &item).ok_or(EditError::NotEditable)?;
                block.src = None;
                let BlockKind::Item { body, .. } = &mut block.kind else {
                    return Err(EditError::NotEditable);
                };
                body.blocks.insert(
                    0,
                    Block {
                        lead: Gap {
                            breaks: 0,
                            src: None,
                        },
                        ..Block::new(BlockKind::Paragraph(flat.rebuild()))
                    },
                );
                if let Some(next) = body.blocks.get_mut(1) {
                    next.lead = Gap {
                        breaks: 1,
                        src: None,
                    };
                }
                Ok(Loc::Text([item, vec![0, 0]].concat(), n))
            }
            _ => Err(EditError::NotEditable),
        }
    }

    /// Insert a block into the document at `parent`, separated suitably. Returns its path.
    fn insert_block(
        &mut self,
        parent: &[usize],
        index: usize,
        mut block: Block,
    ) -> Result<Path, EditError> {
        // An item's body: an item right after the item's text nests tightly under it.
        let in_item = parent.split_last().is_some_and(|(hole, item)| {
            *hole == 0
                && matches!(
                    block_ref(&self.doc, item).map(|b| &b.kind),
                    Some(BlockKind::Item { .. })
                )
        });
        let doc = doc_mut(&mut self.doc, parent).ok_or(EditError::NotEditable)?;
        let index = index.min(doc.blocks.len());
        let prev_item = index > 0 && matches!(doc.blocks[index - 1].kind, BlockKind::Item { .. });
        let is_item = matches!(block.kind, BlockKind::Item { .. });
        let after_text =
            in_item && index == 1 && matches!(doc.blocks[0].kind, BlockKind::Paragraph(_));
        block.lead = Gap {
            breaks: if is_item && (prev_item || after_text) {
                1
            } else {
                2
            },
            src: None,
        };
        if index == 0 && !doc.blocks.is_empty() {
            // The new block takes the place (and the leading whitespace) of the old first one.
            block.lead = doc.blocks[0].lead.clone();
            doc.blocks[0].lead = Gap {
                breaks: 2,
                src: None,
            };
        } else if index == 0 {
            block.lead = Gap {
                breaks: 0,
                src: None,
            };
            // Whitespace in an empty document (`[ ]`) would trail the new text.
            doc.trailing = Gap::default();
        }
        // A list goes on after a new block that is not an item: a blank line between them.
        if !is_item
            && let Some(next) = doc.blocks.get_mut(index)
            && matches!(next.kind, BlockKind::Item { .. })
            && next.lead.breaks < 2
        {
            next.lead = Gap {
                breaks: 2,
                src: None,
            };
        }
        doc.blocks.insert(index, block);
        fix_separators(doc);
        Ok([parent, &[index]].concat())
    }

    /// Remove a block; the next one takes over its leading whitespace.
    fn remove_block(&mut self, path: &[usize]) -> Result<Block, EditError> {
        let (&index, parent) = path.split_last().ok_or(EditError::NotEditable)?;
        let doc = doc_mut(&mut self.doc, parent).ok_or(EditError::NotEditable)?;
        if index >= doc.blocks.len() {
            return Err(EditError::NotEditable);
        }
        let removed = doc.blocks.remove(index);
        if let Some(next) = doc.blocks.get_mut(index) {
            next.lead = removed.lead.clone();
        }
        fix_separators(doc);
        Ok(removed)
    }

    /// Deleting a word at the start of a line or after a space makes the following space
    /// leading or doubled, so `clean_space` drops it. A replacement needs it back.
    fn needs_space_after(&self, start: Pos, end: Pos, text: &str) -> bool {
        if start.line != end.line
            || text.is_empty()
            || text.starts_with(char::is_whitespace)
            || text.ends_with(char::is_whitespace)
        {
            return false;
        }
        let plain: Vec<char> = self.lines[start.line].plain().chars().collect();
        (start.offset == 0 || plain.get(start.offset - 1) == Some(&' '))
            && plain.get(end.offset) == Some(&' ')
            && plain.get(start.offset) != Some(&' ')
            && plain.get(end.offset - 1) != Some(&' ')
    }

    /// Delete what copying the selection takes (see `copy`): its text, the blocks it covers,
    /// a block it goes into or out of (a container, a table) whole, and in the cells of one
    /// block, the part selected in each.
    fn delete_range(&mut self, start: Pos, end: Pos) -> Result<Loc, EditError> {
        self.delete_span(start, End::At(end))
    }

    fn delete_span(&mut self, start: Pos, end: End) -> Result<Loc, EditError> {
        let scope = |l: usize| self.line_scope(l).unwrap_or_default();
        let (sa, sb) = (scope(start.line), scope(end.line()));
        if sa == sb {
            return self.delete_within(start, end);
        }
        // The document both ends are in, and the block in it each end is inside (if deeper):
        // the outermost one that is not a list item (an item's text is not its content).
        let mut common = sa.iter().zip(&sb).take_while(|(x, y)| x == y).count();
        common -= common % 2;
        let outer = |s: &Path| {
            (common + 1..s.len()).step_by(2).find_map(|n| {
                let block = block_ref(&self.doc, &s[..n])?;
                (!matches!(block.kind, BlockKind::Item { .. })).then(|| s[..n].to_vec())
            })
        };
        let (ca, cb) = (outer(&sa), outer(&sb));
        // The setup (a template's `#show` line) is never deleted along with the text.
        let setup = |c: &Option<Path>| {
            c.as_ref()
                .is_some_and(|c| c.len() == 1 && c[0] < self.preamble_len())
        };
        if setup(&ca) || setup(&cb) {
            return Err(EditError::NotEditable);
        }
        if let (Some(c), Some(d)) = (&ca, &cb)
            && c == d
        {
            // In different cells of one block: the selected part of each, the last first (the
            // paths in the cells before stay valid).
            let (ha, hb) = (sa[c.len()], sb[c.len()]);
            let mut at = None;
            for h in (ha..=hb).rev() {
                let hole = [c.as_slice(), &[h]].concat();
                let Some((first, last)) = self.doc_lines(&hole) else {
                    continue;
                };
                let from = if h == ha { start } else { Pos::new(first, 0) };
                let to = if h == hb { end } else { End::Through(last) };
                let loc = self.delete_span(from, to)?;
                // A cell emptied after the first one is an empty cell (Typst has no empty
                // paragraph); the first is where the caret goes.
                at = Some(if h == ha {
                    loc
                } else {
                    self.drop_if_empty(loc)?
                });
            }
            return at.ok_or(EditError::NotEditable);
        }
        // Into or out of a block: all of it.
        let start = match &ca {
            Some(c) => Pos::new(self.spans.get(c).ok_or(EditError::NotEditable)?.0, 0),
            None => start,
        };
        let end = match &cb {
            Some(c) => End::Through(self.spans.get(c).ok_or(EditError::NotEditable)?.1),
            None => end,
        };
        self.delete_within(start, end)
    }

    /// The first and last line of the content document at `doc` (a cell, a caption).
    fn doc_lines(&self, doc: &[usize]) -> Option<(usize, usize)> {
        let inside = |l: &Line| match &l.target {
            Target::Block(p) | Target::EmptyItem(p) | Target::Atom(p) | Target::EmptyDoc(p) => {
                p.starts_with(doc)
            }
            Target::Phantom => self
                .phantom
                .as_ref()
                .is_some_and(|ph| ph.parent.starts_with(doc)),
        };
        let first = self.lines.iter().position(inside)?;
        let last = self.lines.iter().rposition(inside)?;
        Some((first, last))
    }

    /// Delete from `start` to `end` in one content document.
    fn delete_within(&mut self, start: Pos, end: End) -> Result<Loc, EditError> {
        // A text line the deletion ends in: its start goes, its rest joins the first line.
        // Up to a line without text (code, an empty line), the blocks before that line go.
        let (tail, last) = match end {
            End::At(end) if start.line == end.line => {
                return match self.loc(start)? {
                    Loc::Text(path, a) => {
                        self.with_flat(&path, |f| f.delete(a..end.offset.max(a)))?;
                        Ok(Loc::Text(path, a))
                    }
                    other => Ok(other),
                };
            }
            End::At(end) => match &self.lines[end.line].target {
                Target::Block(p) => (Some((p.clone(), end.offset)), end.line),
                _ => (None, end.line - 1),
            },
            End::Through(l) => (None, l),
        };
        let phantom = self.phantom.take();
        match self.loc(start)? {
            Loc::Text(first, a) => {
                let tail = match tail {
                    Some((p, off)) => {
                        let mut f = self.take_flat(&p)?;
                        f.dirty_range(0..off.min(f.segs.len()));
                        Some(f.split_off(off.min(f.segs.len())))
                    }
                    None => None,
                };
                let removals = self.covered_blocks(start.line + 1..=last, &first);
                let a = self.with_flat(&first, |f| {
                    let n = f.segs.len();
                    f.delete(a..n);
                    match tail {
                        Some(t) => {
                            f.append(t);
                            f.clean_space(a);
                        }
                        // The line now ends here: no space at its end.
                        None => f.trim_end(),
                    }
                    a.min(f.segs.len())
                })?;
                for path in removals.iter().rev() {
                    self.remove_block(path)?;
                }
                Ok(Loc::Text(first, a))
            }
            at => {
                // The selection starts on a line without text: remove whole blocks up to the
                // last line, then the selected start of the last line.
                let (keep, off) = tail.unwrap_or_default();
                let upto = if keep.is_empty() { last } else { last - 1 };
                let removals = self.covered_blocks(start.line..=upto, &keep);
                let mut last_path = keep;
                for path in removals.iter().rev() {
                    self.remove_block(path)?;
                    shift_after_removal(&mut last_path, path);
                }
                if !last_path.is_empty() {
                    self.with_flat(&last_path, |f| f.delete(0..off))?;
                    return Ok(Loc::Text(last_path, 0));
                }
                // Only whole blocks: an empty line in their place.
                let Some(first) = removals.first() else {
                    self.phantom = phantom;
                    return Ok(at);
                };
                let (parent, index) = split_path(first);
                self.open_phantom(parent, index, NewKind::Paragraph);
                Ok(Loc::Phantom)
            }
        }
    }

    /// The outermost blocks whose lines all lie in `lines`, excluding `keep` and its ancestors,
    /// in document order.
    fn covered_blocks(&self, lines: RangeInclusive<usize>, keep: &[usize]) -> Vec<Path> {
        let mut out: Vec<Path> = Vec::new();
        for l in lines.clone() {
            let path = match &self.lines[l].target {
                Target::Block(p) | Target::EmptyItem(p) | Target::Atom(p) | Target::EmptyDoc(p) => {
                    p
                }
                Target::Phantom => continue,
            };
            for len in (1..=path.len()).step_by(2) {
                let anc = &path[..len];
                if keep.starts_with(anc) {
                    continue;
                }
                let Some(&(first, last)) = self.spans.get(anc) else {
                    continue;
                };
                if first >= *lines.start() && last <= *lines.end() {
                    if !out.iter().any(|o| o.as_slice() == anc) {
                        out.push(anc.to_vec());
                    }
                    break;
                }
            }
        }
        out.sort();
        out
    }

    fn delete_backward(&mut self, at: Pos, unit: Unit) -> Result<Loc, EditError> {
        match self.loc(at)? {
            Loc::Text(path, off) if off > 0 => {
                let plain = self.lines[at.line].plain();
                let start = boundary_before(&plain, off, unit);
                self.with_flat(&path, |f| f.delete(start..off))?;
                Ok(Loc::Text(path, start))
            }
            Loc::Text(path, _) => self.backspace_at_start(at.line, path),
            Loc::Phantom => {
                // An empty line after an atom line: the atom line is selected.
                let atom = at
                    .line
                    .checked_sub(1)
                    .and_then(|l| self.selectable_atom(l, at.line));
                self.phantom = None;
                Ok(match atom {
                    Some(atom) => Loc::Atom(atom),
                    None => self
                        .line_end_loc(at.line.checked_sub(1))
                        .unwrap_or(Loc::Phantom),
                })
            }
            Loc::EmptyItem(item) => self.lift_item(&item),
            Loc::Atom(path) => self.remove_atom(&path, true),
            other => Ok(other),
        }
    }

    /// The atom line `atom`, if Backspace or Delete on line `from` next to it selects it: one
    /// in the same content block, and not of the setup (folded away).
    fn selectable_atom(&self, atom: usize, from: usize) -> Option<Path> {
        let Target::Atom(path) = &self.lines.get(atom)?.target else {
            return None;
        };
        (self.line_scope(atom) == self.line_scope(from) && !self.setup_lines().contains(&atom))
            .then(|| path.clone())
    }

    /// The atom block that the text block at `path` follows (or, `after`, precedes) in its
    /// content block: what Backspace at its start (Delete at its end) selects.
    fn atom_beside(&self, path: &[usize], after: bool) -> Option<Path> {
        let (parent, index) = split_path(path);
        let index = if after {
            index + 1
        } else {
            index.checked_sub(1)?
        };
        let sibling = [parent.as_slice(), &[index]].concat();
        let &(first, _) = self.spans.get(&sibling)?;
        let from = self.spans.get(path)?.0;
        self.selectable_atom(first, from)
    }

    /// Remove a selected atom line's block (a figure, a table, code). The caret goes to the
    /// end of the line before it (`back`) or the start of the line after it, in the same
    /// content block, or else to an empty line in its place.
    fn remove_atom(&mut self, path: &Path, back: bool) -> Result<Loc, EditError> {
        let &(first, last) = self.spans.get(path).ok_or(EditError::NotEditable)?;
        let near = |l: Option<usize>| {
            l.filter(|&l| {
                l < self.lines.len()
                    && !self.lines[l].is_phantom()
                    && self.line_scope(l) == self.line_scope(first)
                    && self.line_cell(l) == self.line_cell(first)
            })
        };
        let line_loc = |l: usize, end: bool| match &self.lines[l].target {
            Target::Block(p) => Loc::Text(p.clone(), if end { self.lines[l].len } else { 0 }),
            Target::EmptyItem(p) => Loc::EmptyItem(p.clone()),
            Target::EmptyDoc(p) => Loc::EmptyDoc(p.clone()),
            Target::Atom(p) => Loc::Atom(p.clone()),
            Target::Phantom => Loc::Phantom,
        };
        let before = near(first.checked_sub(1)).map(|l| line_loc(l, true));
        let after = near(Some(last + 1)).map(|l| line_loc(l, false));
        let to = if back {
            before.or(after)
        } else {
            after.or(before)
        };
        self.phantom = None;
        self.remove_block(path)?;
        // The blocks after it moved up one.
        let shift = |mut p: Path| {
            shift_after_removal(&mut p, path);
            p
        };
        Ok(match to {
            Some(Loc::Text(p, off)) => Loc::Text(shift(p), off),
            Some(Loc::EmptyItem(p)) => Loc::EmptyItem(shift(p)),
            Some(Loc::EmptyDoc(p)) => Loc::EmptyDoc(shift(p)),
            Some(Loc::Atom(p)) => Loc::Atom(shift(p)),
            Some(Loc::Phantom) | None => {
                let (parent, index) = split_path(path);
                self.open_phantom(parent, index, NewKind::Paragraph);
                Loc::Phantom
            }
        })
    }

    fn line_end_loc(&self, line: Option<usize>) -> Option<Loc> {
        let line = line?;
        match &self.lines.get(line)?.target {
            Target::Block(p) => Some(Loc::Text(p.clone(), self.lines[line].len)),
            Target::EmptyItem(p) => Some(Loc::EmptyItem(p.clone())),
            _ => None,
        }
    }

    fn backspace_at_start(&mut self, line: usize, path: Path) -> Result<Loc, EditError> {
        let block = block_ref(&self.doc, &path).ok_or(EditError::NotEditable)?;
        if matches!(block.kind, BlockKind::Heading { .. }) {
            let empty = self.lines[line].len == 0;
            self.set_block_type(&path, BlockType::Paragraph)?;
            return Ok(if empty {
                Loc::Phantom
            } else {
                Loc::Text(path, 0)
            });
        }
        if let Some(item) = self.item_of_first_para(&path) {
            return self.lift_item(&item);
        }
        if let Some(atom) = self.atom_beside(&path, false) {
            return Ok(Loc::Atom(atom));
        }
        let Some(prev) = line.checked_sub(1) else {
            return Ok(Loc::Text(path, 0));
        };
        if self.line_cell(prev) != self.line_cell(line) {
            return Ok(Loc::Text(path, 0));
        }
        match self.lines[prev].target.clone() {
            Target::Block(prev_path) => {
                let prev_len = self.lines[prev].len;
                let moved = self.take_flat(&path)?;
                self.remove_block(&path)?;
                self.with_flat(&prev_path, |f| {
                    f.append(moved);
                    f.clean_space(prev_len);
                })?;
                Ok(Loc::Text(prev_path, prev_len))
            }
            Target::Phantom => {
                self.phantom = None;
                Ok(Loc::Text(path, 0))
            }
            Target::EmptyItem(item) => {
                let mut moved = self.remove_block(&path)?;
                moved.lead = Gap {
                    breaks: 0,
                    src: None,
                };
                moved.src = None;
                let block = block_mut(&mut self.doc, &item).ok_or(EditError::NotEditable)?;
                block.src = None;
                let BlockKind::Item { body, .. } = &mut block.kind else {
                    return Err(EditError::NotEditable);
                };
                body.blocks.insert(0, moved);
                if let Some(next) = body.blocks.get_mut(1) {
                    next.lead = Gap {
                        breaks: 1,
                        src: None,
                    };
                }
                Ok(Loc::Text([item, vec![0, 0]].concat(), 0))
            }
            Target::Atom(_) | Target::EmptyDoc(_) => Ok(Loc::Text(path, 0)),
        }
    }

    fn delete_forward(&mut self, at: Pos, unit: Unit) -> Result<Loc, EditError> {
        let len = self.lines[at.line].len;
        match self.loc(at)? {
            Loc::Text(path, off) if off < len => {
                let plain = self.lines[at.line].plain();
                let end = boundary_after(&plain, off, unit);
                self.with_flat(&path, |f| f.delete(off..end))?;
                Ok(Loc::Text(path, off))
            }
            Loc::Text(path, off) => {
                if let Some(atom) = self.atom_beside(&path, true) {
                    return Ok(Loc::Atom(atom));
                }
                let next = at.line + 1;
                let Some(next_line) = self.lines.get(next) else {
                    return Ok(Loc::Text(path, off));
                };
                if self.line_cell(next) != self.line_cell(at.line) {
                    return Ok(Loc::Text(path, off));
                }
                match next_line.target.clone() {
                    Target::Block(next_path) => {
                        let moved = self.take_flat(&next_path)?;
                        let item = self.item_of_first_para(&next_path);
                        let whole_item = item
                            .as_ref()
                            .filter(|i| self.spans.get(*i).is_some_and(|s| s.0 == s.1));
                        match whole_item {
                            Some(i) => self.remove_block(&i.clone())?,
                            None => self.remove_block(&next_path)?,
                        };
                        self.with_flat(&path, |f| {
                            f.append(moved);
                            f.clean_space(off);
                        })?;
                        Ok(Loc::Text(path, off))
                    }
                    Target::Phantom => {
                        self.phantom = None;
                        Ok(Loc::Text(path, off))
                    }
                    Target::EmptyItem(item)
                        if self.spans.get(&item).is_some_and(|s| s.0 == s.1) =>
                    {
                        self.remove_block(&item)?;
                        Ok(Loc::Text(path, off))
                    }
                    _ => Ok(Loc::Text(path, off)),
                }
            }
            Loc::Phantom => {
                // An empty line before an atom line: the atom line is selected.
                let atom = self.selectable_atom(at.line + 1, at.line);
                self.phantom = None;
                if let Some(atom) = atom {
                    return Ok(Loc::Atom(atom));
                }
                Ok(match self.lines.get(at.line + 1).map(|l| &l.target) {
                    Some(Target::Block(p)) => Loc::Text(p.clone(), 0),
                    _ => self
                        .line_end_loc(at.line.checked_sub(1))
                        .unwrap_or(Loc::Phantom),
                })
            }
            Loc::Atom(path) => self.remove_atom(&path, false),
            other => Ok(other),
        }
    }

    fn split(&mut self, at: Loc) -> Result<Loc, EditError> {
        match at {
            Loc::Text(path, off) => {
                let (parent, index) = split_path(&path);
                // Only spaces on one side: nothing to split off there (an empty paragraph has
                // no source), so an empty line opens instead.
                let flat = self.take_flat(&path)?;
                let cut = off.min(flat.segs.len());
                let left_empty = flat.segs[..cut].iter().all(Seg::is_plain_space);
                let right_empty = flat.segs[cut..].iter().all(Seg::is_plain_space);
                if let Some(item) = self.item_of_first_para(&path) {
                    let (item_parent, item_index) = split_path(&item);
                    let marker = match &block_ref(&self.doc, &item).map(|b| &b.kind) {
                        Some(BlockKind::Item { marker, .. }) => next_marker(marker),
                        _ => ItemMarker::Bullet,
                    };
                    if left_empty || right_empty {
                        let index = if right_empty {
                            item_index + 1
                        } else {
                            item_index
                        };
                        self.open_phantom(item_parent, index, NewKind::Item(marker));
                        return Ok(Loc::Phantom);
                    }
                    let right = self.with_flat(&path, |f| {
                        let right = f.split_off(off);
                        f.trim_end();
                        right
                    })?;
                    // The new item takes the rest of the text and what followed it in the item
                    // (nested lists, blocks), so nothing changes order.
                    let rest: Vec<Block> = match block_mut(&mut self.doc, &item) {
                        Some(Block {
                            kind: BlockKind::Item { body, .. },
                            src,
                            ..
                        }) => {
                            *src = None;
                            body.blocks.drain(1..).collect()
                        }
                        _ => Vec::new(),
                    };
                    let mut blocks = vec![Block {
                        lead: Gap {
                            breaks: 0,
                            src: None,
                        },
                        ..Block::new(BlockKind::Paragraph(right.trimmed_start().rebuild()))
                    }];
                    blocks.extend(rest);
                    let body = Document {
                        blocks,
                        trailing: Gap::default(),
                    };
                    let new = self.insert_block(
                        &item_parent,
                        item_index + 1,
                        Block::new(BlockKind::Item { marker, body }),
                    )?;
                    return Ok(Loc::Text([new, vec![0, 0]].concat(), 0));
                }
                if left_empty || right_empty {
                    let index = if right_empty { index + 1 } else { index };
                    self.open_phantom(parent, index, NewKind::Paragraph);
                    return Ok(Loc::Phantom);
                }
                let right = self.with_flat(&path, |f| {
                    let right = f.split_off(off);
                    f.trim_end();
                    right
                })?;
                let new = self.insert_block(
                    &parent,
                    index + 1,
                    Block::new(BlockKind::Paragraph(right.trimmed_start().rebuild())),
                )?;
                Ok(Loc::Text(new, 0))
            }
            Loc::Phantom => {
                let Some(ph) = self.phantom.clone() else {
                    return Ok(Loc::Phantom);
                };
                if let NewKind::Item(marker) = &ph.kind {
                    // An empty item: Enter moves it out one level, or out of the list.
                    let outer = self.item_containing_doc(&ph.parent);
                    let (parent, index, kind) = match outer {
                        Some(item) => {
                            let (p, i) = split_path(&item);
                            (p, i + 1, NewKind::Item(marker.clone()))
                        }
                        None => (ph.parent.clone(), ph.index, NewKind::Paragraph),
                    };
                    self.phantom = Some(Phantom {
                        parent,
                        index,
                        kind,
                        key: ph.key,
                    });
                }
                Ok(Loc::Phantom)
            }
            Loc::EmptyItem(item) => {
                if self.spans.get(&item).is_some_and(|s| s.0 == s.1) {
                    let marker = match &block_ref(&self.doc, &item).map(|b| &b.kind) {
                        Some(BlockKind::Item { marker, .. }) => marker.clone(),
                        _ => ItemMarker::Bullet,
                    };
                    let (parent, index) = split_path(&item);
                    self.remove_block(&item)?;
                    // Then like Enter on an empty new item: out one level, or out of the list.
                    self.open_phantom(parent, index, NewKind::Item(marker));
                    return self.split(Loc::Phantom).map(|_| Loc::Phantom);
                }
                Ok(Loc::EmptyItem(item))
            }
            Loc::Atom(path) => Ok(self.after_atom(Loc::Atom(path))),
            // Enter in an empty table cell: nothing to split.
            Loc::EmptyDoc(doc) => Ok(Loc::EmptyDoc(doc)),
        }
    }

    /// Where text typed at `at` goes when there is no text there: an empty line after an atom
    /// line, or the first line of an empty table cell.
    fn after_atom(&mut self, at: Loc) -> Loc {
        match at {
            Loc::Atom(path) => {
                let (parent, index) = split_path(&path);
                self.open_phantom(parent, index + 1, NewKind::Paragraph);
                Loc::Phantom
            }
            Loc::EmptyDoc(doc) => {
                self.open_phantom(doc, 0, NewKind::Paragraph);
                Loc::Phantom
            }
            at => at,
        }
    }

    /// Typst has no empty paragraph: one emptied by a deletion becomes an empty line of the
    /// view (or, for a list item's text, an empty item).
    fn drop_if_empty(&mut self, at: Loc) -> Result<Loc, EditError> {
        let Loc::Text(path, _) = &at else {
            return Ok(at);
        };
        let Some(block) = block_ref(&self.doc, path) else {
            return Ok(at);
        };
        let BlockKind::Paragraph(v) = &block.kind else {
            return Ok(at);
        };
        if !Flat::of(v).segs.iter().all(Seg::is_plain_space) || block.label.is_some() {
            return Ok(at);
        }
        let path = path.clone();
        if let Some(item) = self.item_of_first_para(&path) {
            let only = matches!(block_ref(&self.doc, &item).map(|b| &b.kind), Some(BlockKind::Item { body, .. }) if body.blocks.len() == 1);
            if !only {
                return Ok(at);
            }
            self.remove_block(&path)?;
            return Ok(Loc::EmptyItem(item));
        }
        let (parent, index) = split_path(&path);
        self.remove_block(&path)?;
        self.open_phantom(parent, index, NewKind::Paragraph);
        Ok(Loc::Phantom)
    }

    fn open_phantom(&mut self, parent: Path, index: usize, kind: NewKind) {
        let key = self.fresh_key();
        self.phantom = Some(Phantom {
            parent,
            index,
            kind,
            key,
        });
    }

    fn line_break(&mut self, at: Loc) -> Result<Loc, EditError> {
        match at {
            Loc::Text(path, off) => {
                self.with_flat(&path, |f| {
                    f.insert_node(off, Inline::new(InlineKind::Linebreak))
                })?;
                Ok(Loc::Text(path, off + 1))
            }
            other => Ok(other),
        }
    }

    fn toggle_mark(&mut self, sel: Selection, mark: Marks) -> Result<(), EditError> {
        if mark & TOGGLEABLE == 0 || mark.count_ones() != 1 {
            return Err(EditError::NotEditable);
        }
        let remove = self.has_mark(sel, mark);
        for (line, range) in self.line_ranges(sel) {
            if range.is_empty() {
                continue;
            }
            let Target::Block(path) = self.lines[line].target.clone() else {
                continue;
            };
            self.with_flat(&path, |f| {
                if remove {
                    f.unmark(range, mark)
                } else {
                    // Spaces at either end stay outside (`*a *` would not even parse as strong).
                    let mut r = range;
                    while r.start < r.end && f.segs[r.start].is_plain_space() {
                        r.start += 1;
                    }
                    while r.end > r.start && f.segs[r.end - 1].is_plain_space() {
                        r.end -= 1;
                    }
                    if !r.is_empty() {
                        f.mark(r, mark)
                    }
                }
            })?;
        }
        Ok(())
    }

    fn set_type(&mut self, sel: Selection, ty: BlockType) -> Result<(), EditError> {
        let (a, b) = sel.ordered();
        for line in (a.line..=b.line).rev() {
            match self.lines[line].target.clone() {
                Target::Block(path) => self.set_block_type(&path, ty)?,
                Target::EmptyItem(item) => match ty {
                    BlockType::Bullet | BlockType::Numbered => self.set_marker(&item, ty)?,
                    _ if self.spans.get(&item).is_some_and(|s| s.0 == s.1) => {
                        let (parent, index) = split_path(&item);
                        self.remove_block(&item)?;
                        let kind = match ty {
                            BlockType::Heading(l) => NewKind::Heading(l),
                            _ => NewKind::Paragraph,
                        };
                        self.open_phantom(parent, index, kind);
                    }
                    _ => {
                        self.lift_item(&item)?;
                    }
                },
                Target::Phantom => {
                    if let Some(ph) = &mut self.phantom {
                        ph.kind = match ty {
                            BlockType::Paragraph => NewKind::Paragraph,
                            BlockType::Heading(l) => NewKind::Heading(l),
                            BlockType::Bullet => NewKind::Item(ItemMarker::Bullet),
                            BlockType::Numbered => NewKind::Item(ItemMarker::Numbered(None)),
                        };
                    }
                }
                Target::EmptyDoc(doc) => {
                    let kind = match ty {
                        BlockType::Paragraph => continue,
                        BlockType::Heading(l) => NewKind::Heading(l),
                        BlockType::Bullet => NewKind::Item(ItemMarker::Bullet),
                        BlockType::Numbered => NewKind::Item(ItemMarker::Numbered(None)),
                    };
                    self.open_phantom(doc, 0, kind);
                }
                Target::Atom(_) => {}
            }
        }
        Ok(())
    }

    /// The named arguments of the document's `#set func(..)` rule (name and value source), or
    /// None if the preamble has no such rule.
    pub fn rule(&self, func: &str) -> Option<Vec<(String, String)>> {
        let i = self.rule_index(func)?;
        let BlockKind::Island(island) = &self.doc.blocks[i].kind else {
            return None;
        };
        Some(crate::rules::parse_set(&island.text)?.args)
    }

    /// Whether the document applies a template (`#show: t.with(..)`) in its preamble.
    pub fn has_template(&self) -> bool {
        self.doc.blocks[..self.preamble_len()]
            .iter()
            .any(|b| matches!(b.kind, BlockKind::TemplateApply(_)))
    }

    /// The lines of the document's setup: the preamble's own lines (not the lines of a
    /// template's content arguments, which follow the template's line).
    pub fn setup_lines(&self) -> Vec<usize> {
        let n = self.preamble_len();
        self.lines
            .iter()
            .enumerate()
            .filter(|(_, l)| matches!(&l.target, Target::Atom(p) if p.len() == 1 && p[0] < n))
            .map(|(i, _)| i)
            .collect()
    }

    /// The leading top-level blocks that set the document up: imports, definitions, set and
    /// show rules, comments.
    fn preamble_len(&self) -> usize {
        self.doc
            .blocks
            .iter()
            .take_while(|b| match &b.kind {
                BlockKind::Island(i) => matches!(
                    i.kind,
                    IslandKind::SetRule
                        | IslandKind::ShowRule
                        | IslandKind::Let
                        | IslandKind::Import
                        | IslandKind::Comment
                ),
                BlockKind::TemplateApply(_) => true,
                BlockKind::Container(c) => matches!(
                    c.parts.first(),
                    Some(CallPart::Verbatim(v)) if v.starts_with("#let")
                ),
                _ => false,
            })
            .count()
    }

    /// The last unconditional `#set func(..)` rule of the preamble.
    fn rule_index(&self, func: &str) -> Option<usize> {
        let target = format!("set {func}");
        self.doc.blocks[..self.preamble_len()]
            .iter()
            .rposition(|b| {
                matches!(&b.kind, BlockKind::Island(i)
                    if i.kind == IslandKind::SetRule
                        && i.func.as_deref() == Some(&target)
                        && crate::rules::parse_set(&i.text).is_some_and(|r| !r.conditional))
            })
    }

    fn set_rule_arg(
        &mut self,
        at: Pos,
        func: &str,
        name: &str,
        value: Option<&str>,
    ) -> Result<Caret, EditError> {
        if let Some(i) = self.rule_index(func) {
            let block = &mut self.doc.blocks[i];
            let BlockKind::Island(island) = &mut block.kind else {
                return Err(EditError::NotEditable);
            };
            island.text =
                crate::rules::set_arg(&island.text, name, value).ok_or(EditError::NotEditable)?;
            block.src = None;
            // A rule left without arguments goes.
            if island.text.trim() != format!("#set {func}()") {
                return Ok(Caret::Keep);
            }
            let loc = self.loc(at).ok();
            let removed = self.doc.blocks.remove(i);
            if i == 0
                && let Some(next) = self.doc.blocks.first_mut()
            {
                next.lead = removed.lead;
            }
            return Ok(shift_loc(loc, i + 1, -1));
        }
        let Some(value) = value else {
            return Ok(Caret::Keep);
        };
        if !crate::rules::is_expression(value) {
            return Err(EditError::NotEditable);
        }
        // The caret stays where it is, in the blocks that move down one.
        let loc = self.loc(at).ok();
        let preamble = self.preamble_len();
        let index = if func == "page" {
            self.doc.blocks[..preamble]
                .iter()
                .position(|b| matches!(b.kind, BlockKind::TemplateApply(_)))
                .unwrap_or(preamble)
        } else {
            preamble
        };
        let mut block = Block::new(BlockKind::Island(Island {
            kind: IslandKind::SetRule,
            text: format!("#set {func}({name}: {value})"),
            func: Some(format!("set {func}")),
        }));
        block.lead = Gap::default();
        let next_lead = self.doc.blocks.get(index).map(|b| b.lead.clone());
        let path = self.insert_block(&[], index, block)?;
        // Preamble lines go one under the other. Inserted before one, the rule takes its place
        // (and the blank line or none before it).
        let line = Gap {
            breaks: 1,
            src: None,
        };
        let blocks = &mut self.doc.blocks;
        if index < preamble {
            if index > 0
                && let Some(lead) = next_lead
            {
                blocks[index].lead = lead;
            }
            blocks[index + 1].lead = line;
        } else if index > 0 {
            blocks[index].lead = line;
        }
        Ok(shift_loc(loc, path[0], 1))
    }

    /// The URL of the link at a position (the character before a caret, or the selection's
    /// start), if any.
    pub fn link_at(&self, s: Selection) -> Option<String> {
        let (a, b) = s.ordered();
        let flat = self.flat_of_line(a.line)?;
        let k = if a == b {
            a.offset.checked_sub(1)?
        } else {
            a.offset
        };
        flat.segs
            .get(k)?
            .wrap
            .iter()
            .find_map(|w| match &flat.wrappers[*w].kind {
                InlineKind::Link { url, .. } => Some(url.clone()),
                _ => None,
            })
    }

    /// Put a new block after the caret's line (after the list item it begins), or where an empty
    /// line or an empty table cell is. The caret goes into it: a table's first cell, a figure's
    /// caption, or the block's line.
    fn insert_new_block(&mut self, at: Pos, new: NewBlock) -> Result<Loc, EditError> {
        let projected = project(&new.source());
        let first = projected
            .blocks
            .into_iter()
            .next()
            .ok_or(EditError::NotEditable)?;
        let block = Block::new(canonical_kind(&first.kind));
        let (parent, index) = match self.loc(at)? {
            Loc::Phantom => {
                let ph = self.phantom.take().ok_or(EditError::NotEditable)?;
                (ph.parent, ph.index)
            }
            Loc::EmptyDoc(doc) => (doc, 0),
            Loc::Text(path, _) => {
                let (parent, i) = split_path(&self.item_of_first_para(&path).unwrap_or(path));
                (parent, i + 1)
            }
            Loc::EmptyItem(path) | Loc::Atom(path) => {
                let (parent, i) = split_path(&path);
                (parent, i + 1)
            }
        };
        // Not among the setup lines (imports, set rules, a template): after them.
        let index = if parent.is_empty() {
            index.max(self.preamble_len())
        } else {
            index
        };
        let path = self.insert_block(&parent, index, block)?;
        let inserted = block_ref(&self.doc, &path).ok_or(EditError::NotEditable)?;
        let (grid, others) = grid_of(inserted);
        let hole = match (&new, grid) {
            (NewBlock::Table { .. }, Some(g)) => g.cells.first().map(|c| c.hole),
            (NewBlock::Image { figure: true, .. }, _) => others.first().copied(),
            _ => None,
        };
        Ok(match hole {
            Some(h) => self.first_loc([path, vec![h]].concat()),
            None => Loc::Atom(path),
        })
    }

    /// Insert a link (shown as its URL) at a caret.
    fn insert_link(&mut self, at: Pos, url: String) -> Result<Loc, EditError> {
        if url.trim().is_empty() {
            return Err(EditError::NotEditable);
        }
        let at = self.after_atom(self.loc(at)?);
        let at = match at {
            Loc::Phantom | Loc::EmptyItem(_) => self.insert(at, "\u{a0}", None)?,
            at => at,
        };
        let Loc::Text(path, off) = at else {
            return Err(EditError::NotEditable);
        };
        let link = Inline::new(InlineKind::Link {
            url: url.trim().to_owned(),
            body: None,
        });
        self.with_flat(&path, |f| {
            // (The placeholder that made the paragraph is replaced.)
            if f.segs.len() == 1 && matches!(f.segs[0].leaf, Leaf::Char('\u{a0}', _)) {
                f.delete(0..1);
                f.insert_node(0, link);
            } else {
                f.insert_node(off, link);
            }
        })?;
        let len = block_ref(&self.doc, &path)
            .and_then(inlines_ref)
            .map_or(0, |v| Flat::of(v).segs.len());
        Ok(Loc::Text(path, (off + 1).min(len)))
    }

    /// Link the selected text to `url`, or remove its links.
    fn set_link(&mut self, sel: Selection, url: Option<String>) -> Result<(), EditError> {
        for (line, range) in self.line_ranges(sel) {
            if range.is_empty() {
                continue;
            }
            let Target::Block(path) = self.lines[line].target.clone() else {
                continue;
            };
            let url = url.clone();
            self.with_flat(&path, |f| {
                f.unmark(range.clone(), LINK);
                // A link's body may start or end with a space, now next to another one.
                for k in (range.start..=range.end).rev() {
                    f.clean_space(k);
                }
                if let Some(url) = url.filter(|u| !u.trim().is_empty()) {
                    f.wrap(
                        range,
                        InlineKind::Link {
                            url: url.trim().to_owned(),
                            body: Some(Vec::new()),
                        },
                    );
                }
            })?;
        }
        Ok(())
    }

    /// The templates applied in the document, with their named arguments.
    pub fn templates(&self) -> Vec<Template> {
        self.lines
            .iter()
            .enumerate()
            .filter_map(|(i, l)| {
                let c = template_at(&self.doc, l)?;
                let fields = c
                    .args()
                    .filter_map(|a| {
                        let value = match &a.value {
                            ArgValue::Content(_) => FieldValue::Content,
                            ArgValue::Code(s) => match (s.trim(), parse_string(s)) {
                                (_, Some(t)) => FieldValue::Text(t),
                                ("true", _) => FieldValue::Bool(true),
                                ("false", _) => FieldValue::Bool(false),
                                (s, _) => match crate::value::parse(s) {
                                    v @ (crate::value::Value::Int(_)
                                    | crate::value::Value::Float(_)
                                    | crate::value::Value::Date(_)
                                    | crate::value::Value::Array(_)
                                    | crate::value::Value::Dict(_)) => FieldValue::Data(v),
                                    _ => FieldValue::Other(s.to_owned()),
                                },
                            },
                            ArgValue::Call(c) => FieldValue::Other(call_source(c)),
                        };
                        Some(Field {
                            name: a.name.clone()?,
                            value,
                        })
                    })
                    .collect();
                Some(Template {
                    line: i,
                    name: c.callee.clone(),
                    fields,
                })
            })
            .collect()
    }

    /// Current source bytes for a template field's value. If a nested path no longer
    /// resolves, reveal the named argument's value instead.
    pub fn field_range(
        &self,
        line: usize,
        name: &str,
        path: &[crate::value::Step],
    ) -> Option<Range<usize>> {
        let arg = template_at(&self.doc, self.lines.get(line)?)?.named(name)?;
        let start = arg.head.as_ref()?.end;
        if !path.is_empty()
            && let ArgValue::Code(code) = &arg.value
            && let Some(range) = crate::value::range_at(code, path)
        {
            return Some(start + range.start..start + range.end);
        }
        Some(start..arg.src.as_ref()?.end)
    }

    fn set_field(&mut self, line: usize, name: &str, value: FieldValue) -> Result<(), EditError> {
        let code = match value {
            FieldValue::Text(t) => quote_string(&t),
            FieldValue::Bool(b) => b.to_string(),
            _ => return Err(EditError::NotEditable),
        };
        let Some(Target::Atom(path)) = self.lines.get(line).map(|l| l.target.clone()) else {
            return Err(EditError::NotEditable);
        };
        let block = block_mut(&mut self.doc, &path).ok_or(EditError::NotEditable)?;
        block.src = None;
        let BlockKind::TemplateApply(c) = &mut block.kind else {
            return Err(EditError::NotEditable);
        };
        let arg = c
            .args_mut()
            .find(|a| a.name.as_deref() == Some(name))
            .ok_or(EditError::NotEditable)?;
        // Only a string or a boolean is replaced (content is edited in its lines).
        match &arg.value {
            ArgValue::Code(s)
                if parse_string(s).is_some() || matches!(s.trim(), "true" | "false") => {}
            _ => return Err(EditError::NotEditable),
        }
        arg.value = ArgValue::Code(code);
        arg.src = None;
        Ok(())
    }

    /// Does Add know what kind of item to put in this empty list?
    pub fn has_blank_item(&self, line: usize, name: &str, path: &[crate::value::Step]) -> bool {
        self.lines
            .get(line)
            .and_then(|l| template_at(&self.doc, l))
            .and_then(|call| call.args().find(|a| a.name.as_deref() == Some(name)))
            .and_then(|a| a.head.as_ref())
            .and_then(|head| self.blanks.get(&head.start))
            .is_some_and(|items| items.iter().any(|(p, _)| p == path))
    }

    fn edit_field(
        &mut self,
        line: usize,
        name: &str,
        edit: &crate::value::ValueEdit,
        blanks: &mut FieldBlanks,
    ) -> Result<(), EditError> {
        let Some(Target::Atom(path)) = self.lines.get(line).map(|l| l.target.clone()) else {
            return Err(EditError::NotEditable);
        };
        let block = block_mut(&mut self.doc, &path).ok_or(EditError::NotEditable)?;
        block.src = None;
        let BlockKind::TemplateApply(c) = &mut block.kind else {
            return Err(EditError::NotEditable);
        };
        let arg = c
            .args_mut()
            .find(|a| a.name.as_deref() == Some(name))
            .ok_or(EditError::NotEditable)?;
        let ArgValue::Code(s) = &arg.value else {
            return Err(EditError::NotEditable);
        };
        let field = arg.head.as_ref().ok_or(EditError::NotEditable)?.start;
        let code = crate::value::edit_with_blanks(s, edit, blanks.entry(field).or_default())
            .ok_or(EditError::NotEditable)?;
        arg.value = ArgValue::Code(code);
        arg.src = None;
        Ok(())
    }

    /// Whether the rows and columns of the table at `p` can be added and removed.
    pub fn can_edit_table(&self, p: Pos) -> bool {
        self.table_at(p.line).is_some()
    }

    /// The table a line is in, if its rows and columns can be edited: its block's path and the
    /// cell's index (header cells first), with the table's layout.
    fn table_at(&self, line: usize) -> Option<(Path, usize, crate::table::Layout)> {
        let cell = self.line_cell(line)?;
        let (path, hole) = split_path(&cell);
        let block = block_ref(&self.doc, &path)?;
        let grid = grid_of(block).0?;
        let i = grid.cells.iter().position(|c| c.hole == hole)?;
        let layout = crate::table::Layout::of(table_call(block)?.0, grid.columns)?;
        Some((path, i, layout))
    }

    fn table_op(&mut self, at: Pos, op: TableOp) -> Result<Loc, EditError> {
        use crate::table::{self, Row};
        let (path, i, layout) = self.table_at(at.line).ok_or(EditError::NotEditable)?;
        let (row, col) = layout.cell(i);
        let (columns, rows) = (layout.columns, layout.rows());
        let block = block_mut(&mut self.doc, &path).ok_or(EditError::NotEditable)?;
        block.src = None;
        let (t, offset) = table_call_mut(block).ok_or(EditError::NotEditable)?;
        let (done, target, columns) = match op {
            TableOp::AddRow { above } => {
                let after = match (row, above) {
                    (Row::Header, true) => return Err(EditError::NotEditable),
                    (Row::Header, false) => None,
                    (Row::Body(r), true) => r.checked_sub(1),
                    (Row::Body(r), false) => Some(r),
                };
                let new = after.map_or(0, |r| r + 1);
                (
                    table::add_row(t, &layout, after),
                    (Row::Body(new), col),
                    columns,
                )
            }
            TableOp::DeleteRow => {
                let target = match row {
                    Row::Header => Row::Body(0),
                    Row::Body(r) if rows > 1 => Row::Body(r.min(rows - 2)),
                    Row::Body(_) => Row::Header,
                };
                (table::delete_row(t, &layout, row), (target, col), columns)
            }
            TableOp::AddColumn { left } => {
                let at = if left { col } else { col + 1 };
                (table::add_column(t, &layout, at), (row, at), columns + 1)
            }
            TableOp::DeleteColumn => (
                table::delete_column(t, &layout, col),
                (row, col.min(columns.saturating_sub(2))),
                columns - 1,
            ),
        };
        if !done {
            return Err(EditError::NotEditable);
        }
        let after = table::Layout::of(t, columns).ok_or(EditError::NotEditable)?;
        let hole = offset + table::cell_hole(t, &after, target.0, target.1);
        Ok(self.first_loc([path, vec![hole]].concat()))
    }

    /// Tab (or Shift+Tab, `back`) in a table cell outside a list: the caret goes to the next (or
    /// previous) cell; Tab in the last cell adds a row. None when not in a table cell.
    fn cell_tab(&mut self, at: Pos, back: bool, in_list: bool) -> Result<Option<Loc>, EditError> {
        if in_list {
            return Ok(None);
        }
        let Some(cell) = self.line_cell(at.line) else {
            return Ok(None);
        };
        let (path, hole) = split_path(&cell);
        let Some(grid) = block_ref(&self.doc, &path).and_then(|b| grid_of(b).0) else {
            return Ok(None);
        };
        let i = grid.cells.iter().position(|c| c.hole == hole).unwrap_or(0);
        let next = if back { i.checked_sub(1) } else { Some(i + 1) };
        match next.and_then(|j| grid.cells.get(j)) {
            Some(c) => Ok(Some(self.first_loc([path, vec![c.hole]].concat()))),
            None if !back && self.table_at(at.line).is_some() => {
                // The new row's first cell: the one after this.
                self.table_op(at, TableOp::AddRow { above: false })?;
                let hole = block_ref(&self.doc, &path)
                    .and_then(|b| grid_of(b).0)
                    .and_then(|g| g.cells.get(i + 1).map(|c| c.hole))
                    .ok_or(EditError::NotEditable)?;
                Ok(Some(self.first_loc([path, vec![hole]].concat())))
            }
            // The first cell, or a table without rows to add: the caret stays.
            None => Ok(Some(self.loc(at)?)),
        }
    }

    /// The start of a document's first line.
    fn first_loc(&self, doc: Path) -> Loc {
        let Some(first) = doc_ref(&self.doc, &doc).and_then(|d| d.blocks.first()) else {
            return Loc::EmptyDoc(doc);
        };
        let p = [doc, vec![0]].concat();
        match &first.kind {
            BlockKind::Paragraph(_) | BlockKind::Heading { .. } => Loc::Text(p, 0),
            BlockKind::Item { body, .. } => match body.blocks.first().map(|b| &b.kind) {
                Some(BlockKind::Paragraph(_)) => Loc::Text([p, vec![0, 0]].concat(), 0),
                _ => Loc::EmptyItem(p),
            },
            _ => Loc::Atom(p),
        }
    }

    /// Indent (`deeper`) or outdent the list items in the selection. An item's nested content
    /// moves with it; an item that cannot move (the first of its list, a top-level item) stays.
    fn nest(&mut self, sel: Selection, deeper: bool) -> Result<(), EditError> {
        let (a, b) = sel.ordered();
        let items: Vec<Path> = (a.line..=b.line)
            .filter_map(|l| match &self.lines[l].target {
                Target::Block(p) => self.item_of_first_para(p),
                Target::EmptyItem(p) => Some(p.clone()),
                _ => None,
            })
            .collect();
        // Items inside another selected item move with it.
        let tops: Vec<&Path> = items
            .iter()
            .filter(|p| !items.iter().any(|q| q.len() < p.len() && p.starts_with(q)))
            .collect();
        // Runs of consecutive siblings: (parent document, first index, last index).
        let mut runs: Vec<(Path, usize, usize)> = Vec::new();
        for p in tops {
            let (parent, i) = split_path(p);
            match runs.last_mut() {
                Some((q, _, end)) if *q == parent && *end + 1 == i => *end = i,
                _ => runs.push((parent, i, i)),
            }
        }
        // Later runs first: moving one never shifts the path of an earlier one.
        for (parent, first, last) in runs.into_iter().rev() {
            if deeper {
                self.indent_run(&parent, first, last)?;
            } else {
                self.outdent_run(&parent, first, last)?;
            }
        }
        Ok(())
    }

    /// Nest the phantom item at the end of the item before it (taking the marker of the items
    /// already nested there), or lift it out of the item it ends, after that item.
    fn nest_phantom(&mut self, deeper: bool) {
        let Some(ph) = self.phantom.as_mut() else {
            return;
        };
        if !matches!(ph.kind, NewKind::Item(_)) {
            return;
        }
        if deeper {
            let Some(prev) = ph.index.checked_sub(1) else {
                return;
            };
            let Some(doc) = doc_ref(&self.doc, &ph.parent) else {
                return;
            };
            let Some(BlockKind::Item { body, .. }) = doc.blocks.get(prev).map(|b| &b.kind) else {
                return;
            };
            if let Some(BlockKind::Item { marker, .. }) = body.blocks.last().map(|b| &b.kind) {
                ph.kind = NewKind::Item(marker.clone());
            }
            ph.index = body.blocks.len();
            ph.parent.extend([prev, 0]);
        } else {
            // The body of an item, and the phantom at its end.
            let n = ph.parent.len();
            if n < 2 || ph.parent[n - 1] != 0 {
                return;
            }
            let item = &ph.parent[..n - 1];
            let ends = matches!(block_ref(&self.doc, item).map(|b| &b.kind),
                Some(BlockKind::Item { body, .. }) if body.blocks.len() == ph.index);
            if !ends {
                return;
            }
            if let Some(BlockKind::Item { marker, .. }) =
                block_ref(&self.doc, item).map(|b| &b.kind)
            {
                ph.kind = NewKind::Item(marker.clone());
            }
            ph.index = ph.parent[n - 2] + 1;
            ph.parent.truncate(n - 2);
        }
    }

    /// Move items `first..=last` of `parent` to the end of the item before them.
    fn indent_run(&mut self, parent: &[usize], first: usize, last: usize) -> Result<(), EditError> {
        if first == 0 {
            return Ok(());
        }
        let doc = doc_mut(&mut self.doc, parent).ok_or(EditError::NotEditable)?;
        if !matches!(doc.blocks[first - 1].kind, BlockKind::Item { .. }) {
            return Ok(());
        }
        let moved: Vec<Block> = doc.blocks.drain(first..=last).map(detached).collect();
        if let Some(next) = doc.blocks.get_mut(first) {
            next.lead.src = None;
        }
        let prev = &mut doc.blocks[first - 1];
        prev.src = None;
        let BlockKind::Item { body, .. } = &mut prev.kind else {
            unreachable!()
        };
        body.trailing = Gap::default();
        body.blocks.extend(moved);
        fix_separators(body);
        Ok(())
    }

    /// Move items `first..=last` of an item's body out, after that item. What followed them in
    /// the body nests under the last of them, so nothing changes order.
    fn outdent_run(
        &mut self,
        parent: &[usize],
        first: usize,
        last: usize,
    ) -> Result<(), EditError> {
        let Some(owner) = self.item_containing_doc(parent) else {
            return Ok(());
        };
        let doc = doc_mut(&mut self.doc, parent).ok_or(EditError::NotEditable)?;
        let rest: Vec<Block> = doc.blocks.drain(last + 1..).map(detached).collect();
        let mut moved: Vec<Block> = doc.blocks.drain(first..).map(detached).collect();
        doc.trailing = Gap::default();
        if !rest.is_empty()
            && let Some(BlockKind::Item { body, .. }) = moved.last_mut().map(|b| &mut b.kind)
        {
            body.trailing = Gap::default();
            body.blocks.extend(rest);
            fix_separators(body);
        }
        let (outer, index) = split_path(&owner);
        let doc = doc_mut(&mut self.doc, &outer).ok_or(EditError::NotEditable)?;
        doc.blocks[index].src = None;
        if let Some(next) = doc.blocks.get_mut(index + 1) {
            next.lead.src = None;
        }
        for (k, b) in moved.into_iter().enumerate() {
            doc.blocks.insert(index + 1 + k, b);
        }
        fix_separators(doc);
        Ok(())
    }

    fn set_block_type(&mut self, path: &[usize], ty: BlockType) -> Result<(), EditError> {
        // A label ends a heading: one inside the text cannot become a heading's.
        if let BlockType::Heading(_) = ty
            && let Some(v) = block_ref(&self.doc, path).and_then(inlines_ref)
        {
            let end = v
                .iter()
                .rposition(|i| !matches!(i.kind, InlineKind::Space { .. } | InlineKind::Label(_)))
                .unwrap_or(0);
            if v[..end]
                .iter()
                .any(|i| matches!(i.kind, InlineKind::Label(_)))
            {
                return Err(EditError::NotEditable);
            }
        }
        // An empty heading (`= `) can stay a heading, but there is no empty paragraph.
        let empty = block_ref(&self.doc, path)
            .and_then(inlines_ref)
            .is_some_and(|v| Flat::of(v).segs.iter().all(Seg::is_plain_space));
        if empty && self.item_of_first_para(path).is_none() {
            match ty {
                BlockType::Heading(_) => {}
                BlockType::Paragraph => {
                    let (parent, index) = split_path(path);
                    self.remove_block(path)?;
                    self.open_phantom(parent, index, NewKind::Paragraph);
                    return Ok(());
                }
                BlockType::Bullet | BlockType::Numbered => {
                    let marker = if ty == BlockType::Bullet {
                        ItemMarker::Bullet
                    } else {
                        ItemMarker::Numbered(None)
                    };
                    return self.retype(path, |_| BlockKind::Item {
                        marker,
                        body: Document::default(),
                    });
                }
            }
        }
        if let Some(item) = self.item_of_first_para(path) {
            return match ty {
                BlockType::Bullet | BlockType::Numbered => self.set_marker(&item, ty),
                BlockType::Paragraph => self.lift_item(&item).map(|_| ()),
                BlockType::Heading(level) => {
                    self.lift_item(&item)?;
                    self.retype(&item, |k| match k {
                        BlockKind::Paragraph(body) => BlockKind::Heading { level, body },
                        k => k,
                    })
                }
            };
        }
        match ty {
            BlockType::Paragraph => self.retype(path, |k| match k {
                BlockKind::Heading { body, .. } => BlockKind::Paragraph(body),
                k => k,
            }),
            BlockType::Heading(level) => self.retype(path, |k| match k {
                BlockKind::Paragraph(body) | BlockKind::Heading { body, .. } => {
                    BlockKind::Heading { level, body }
                }
                k => k,
            }),
            BlockType::Bullet | BlockType::Numbered => {
                let marker = if ty == BlockType::Bullet {
                    ItemMarker::Bullet
                } else {
                    ItemMarker::Numbered(None)
                };
                self.retype(path, |k| match k {
                    BlockKind::Paragraph(body) | BlockKind::Heading { body, .. } => {
                        BlockKind::Item {
                            marker,
                            body: Document {
                                blocks: vec![Block {
                                    lead: Gap {
                                        breaks: 0,
                                        src: None,
                                    },
                                    ..Block::new(BlockKind::Paragraph(body))
                                }],
                                trailing: Gap::default(),
                            },
                        }
                    }
                    k => k,
                })?;
                // Join a list right before it.
                let (parent, index) = split_path(path);
                let doc = doc_mut(&mut self.doc, &parent).ok_or(EditError::NotEditable)?;
                if index > 0
                    && matches!(doc.blocks[index - 1].kind, BlockKind::Item { .. })
                    && doc.blocks[index].lead.breaks > 1
                {
                    doc.blocks[index].lead = Gap {
                        breaks: 1,
                        src: None,
                    };
                }
                Ok(())
            }
        }
    }

    fn retype(
        &mut self,
        path: &[usize],
        f: impl FnOnce(BlockKind) -> BlockKind,
    ) -> Result<(), EditError> {
        let block = block_mut(&mut self.doc, path).ok_or(EditError::NotEditable)?;
        block.src = None;
        let kind = std::mem::replace(&mut block.kind, BlockKind::Paragraph(Vec::new()));
        block.kind = f(kind);
        // Labels: a heading's is block-level (`= A <l>`), a paragraph's is inline.
        match &mut block.kind {
            BlockKind::Heading { .. } => normalize_heading(block),
            BlockKind::Paragraph(body) => move_label_inline(&mut block.label, body),
            BlockKind::Item { body, .. } => {
                if let Some(BlockKind::Paragraph(v)) = body.blocks.first_mut().map(|b| &mut b.kind)
                {
                    move_label_inline(&mut block.label, v);
                }
            }
            _ => {}
        }
        let (parent, _) = split_path(path);
        if let Some(doc) = doc_mut(&mut self.doc, &parent) {
            fix_separators(doc);
        }
        Ok(())
    }

    fn set_marker(&mut self, item: &[usize], ty: BlockType) -> Result<(), EditError> {
        let block = block_mut(&mut self.doc, item).ok_or(EditError::NotEditable)?;
        let BlockKind::Item { marker, .. } = &mut block.kind else {
            return Err(EditError::NotEditable);
        };
        let new = if ty == BlockType::Bullet {
            ItemMarker::Bullet
        } else {
            ItemMarker::Numbered(None)
        };
        let same = matches!(
            (&*marker, &new),
            (ItemMarker::Bullet, ItemMarker::Bullet)
                | (ItemMarker::Numbered(_), ItemMarker::Numbered(_))
        );
        if !same {
            *marker = new;
            block.src = None;
        }
        Ok(())
    }

    /// Replace a list item by its content. Returns where its first line went.
    fn lift_item(&mut self, item: &[usize]) -> Result<Loc, EditError> {
        let (parent, index) = split_path(item);
        let removed = block_ref(&self.doc, item)
            .cloned()
            .ok_or(EditError::NotEditable)?;
        let BlockKind::Item { body, .. } = removed.kind else {
            return Err(EditError::NotEditable);
        };
        let doc = doc_mut(&mut self.doc, &parent).ok_or(EditError::NotEditable)?;
        doc.blocks.remove(index);
        if body.blocks.is_empty() {
            if let Some(next) = doc.blocks.get_mut(index) {
                next.lead = removed.lead.clone();
            }
            fix_separators(doc);
            self.open_phantom(parent, index, NewKind::Paragraph);
            return Ok(Loc::Phantom);
        }
        for (j, mut b) in body.blocks.into_iter().enumerate() {
            // Moved blocks are re-emitted at their new depth.
            b.src = None;
            b.lead = if j == 0 {
                removed.lead.clone()
            } else {
                Gap {
                    breaks: b.lead.breaks.max(1),
                    src: None,
                }
            };
            doc.blocks.insert(index + j, b);
        }
        fix_separators(doc);
        let first = [parent, vec![index]].concat();
        Ok(match block_ref(&self.doc, &first).map(|b| &b.kind) {
            Some(BlockKind::Paragraph(_) | BlockKind::Heading { .. }) => Loc::Text(first, 0),
            Some(BlockKind::Item { .. }) => Loc::EmptyItem(first),
            _ => Loc::Atom(first),
        })
    }

    /// The item whose first paragraph is at `path`.
    fn item_of_first_para(&self, path: &[usize]) -> Option<Path> {
        if path.len() < 3 || path[path.len() - 1] != 0 || path[path.len() - 2] != 0 {
            return None;
        }
        let item = &path[..path.len() - 2];
        matches!(block_ref(&self.doc, item)?.kind, BlockKind::Item { .. }).then(|| item.to_vec())
    }

    /// The item whose body is the document at `doc_path`.
    /// The innermost table cell (its document's path) a block or document path lies in.
    fn cell_of(&self, path: &[usize]) -> Option<Path> {
        (1..=path.len() / 2).rev().map(|n| n * 2).find_map(|len| {
            let block = block_ref(&self.doc, &path[..len - 1])?;
            let hole = path[len - 1];
            grid_of(block)
                .0?
                .cells
                .iter()
                .any(|c| c.hole == hole)
                .then(|| path[..len].to_vec())
        })
    }

    /// The innermost content argument (not a list item's body) a line is in.
    fn line_scope(&self, line: usize) -> Option<Path> {
        let path = match &self.lines.get(line)?.target {
            Target::Block(p) | Target::EmptyItem(p) | Target::Atom(p) => split_path(p).0,
            Target::EmptyDoc(p) => p.clone(),
            Target::Phantom => self.phantom.as_ref()?.parent.clone(),
        };
        (1..=path.len() / 2).rev().map(|n| n * 2).find_map(|len| {
            let block = block_ref(&self.doc, &path[..len - 1])?;
            (!matches!(block.kind, BlockKind::Item { .. })).then(|| path[..len].to_vec())
        })
    }

    /// The table cell a line is in.
    fn line_cell(&self, line: usize) -> Option<Path> {
        match &self.lines.get(line)?.target {
            Target::Block(p) | Target::EmptyItem(p) | Target::Atom(p) | Target::EmptyDoc(p) => {
                self.cell_of(p)
            }
            Target::Phantom => self.cell_of(&self.phantom.as_ref()?.parent),
        }
    }

    fn item_containing_doc(&self, doc_path: &[usize]) -> Option<Path> {
        if doc_path.len() < 2 {
            return None;
        }
        let item = &doc_path[..doc_path.len() - 1];
        matches!(block_ref(&self.doc, item)?.kind, BlockKind::Item { .. }).then(|| item.to_vec())
    }
}

enum Caret {
    Keep,
    Loc(Loc),
    LinkEnd(Loc),
}

fn next_marker(m: &ItemMarker) -> ItemMarker {
    match m {
        ItemMarker::Numbered(Some(n)) => ItemMarker::Numbered(Some(n + 1)),
        ItemMarker::Term(_) => ItemMarker::Bullet,
        m => m.clone(),
    }
}

/// A location in the top-level blocks from `from` on, after `delta` blocks were inserted or
/// removed before them.
fn shift_loc(loc: Option<Loc>, from: usize, delta: isize) -> Caret {
    let shift = |mut p: Path| {
        if p.first().is_some_and(|&f| f >= from) {
            p[0] = p[0].saturating_add_signed(delta);
        }
        p
    };
    match loc {
        Some(Loc::Text(p, off)) => Caret::Loc(Loc::Text(shift(p), off)),
        Some(Loc::Atom(p)) => Caret::Loc(Loc::Atom(shift(p))),
        Some(Loc::EmptyItem(p)) => Caret::Loc(Loc::EmptyItem(shift(p))),
        Some(Loc::EmptyDoc(p)) if !p.is_empty() => Caret::Loc(Loc::EmptyDoc(shift(p))),
        _ => Caret::Keep,
    }
}

fn split_path(path: &[usize]) -> (Path, usize) {
    let (&last, parent) = path.split_last().expect("a block path");
    (parent.to_vec(), last)
}

/// After removing the block at `removed`, a later sibling (or something inside it) moved up.
fn shift_after_removal(path: &mut Path, removed: &[usize]) {
    let n = removed.len();
    if path.len() >= n && path[..n - 1] == removed[..n - 1] && path[n - 1] > removed[n - 1] {
        path[n - 1] -= 1;
    }
}

// --- Navigating the document ------------------------------------------------------------------

fn doc_ref<'a>(doc: &'a Document, path: &[usize]) -> Option<&'a Document> {
    let mut d = doc;
    for pair in path.chunks(2) {
        let block = d.blocks.get(pair[0])?;
        d = child_docs(block).into_iter().nth(*pair.get(1)?)?;
    }
    Some(d)
}

/// The document at `path`; every block on the way is marked as edited.
fn doc_mut<'a>(doc: &'a mut Document, path: &[usize]) -> Option<&'a mut Document> {
    let mut d = doc;
    for pair in path.chunks(2) {
        let block = d.blocks.get_mut(pair[0])?;
        block.src = None;
        d = hole_mut(block, *pair.get(1)?)?;
    }
    Some(d)
}

fn block_ref<'a>(doc: &'a Document, path: &[usize]) -> Option<&'a Block> {
    let (last, parent) = path.split_last()?;
    doc_ref(doc, parent)?.blocks.get(*last)
}

fn template_at<'a>(doc: &'a Document, line: &Line) -> Option<&'a Call> {
    let Target::Atom(path) = &line.target else {
        return None;
    };
    match &block_ref(doc, path)?.kind {
        BlockKind::TemplateApply(call) => Some(call),
        _ => None,
    }
}

/// The edited arguments still have their original `name:` ranges. Follow surviving fields
/// to their new offsets, even if a template moved or was deleted.
fn rebase_blanks(
    mut blanks: FieldBlanks,
    lines: &[Line],
    edited: &Document,
    projected: &Document,
) -> FieldBlanks {
    let mut result = FieldBlanks::new();
    for line in lines {
        if blanks.is_empty() {
            break;
        }
        let (Some(old), Some(new)) = (template_at(edited, line), template_at(projected, line))
        else {
            continue;
        };
        for (a, b) in old.args().zip(new.args()) {
            if let (Some(from), Some(to)) = (&a.head, &b.head)
                && let Some(items) = blanks.remove(&from.start)
                && !items.is_empty()
                && old.callee == new.callee
                && a.name == b.name
                && a.value == b.value
            {
                result.insert(to.start, items);
            }
        }
    }
    result
}

fn block_mut<'a>(doc: &'a mut Document, path: &[usize]) -> Option<&'a mut Block> {
    let (last, parent) = path.split_last()?;
    doc_mut(doc, parent)?.blocks.get_mut(*last)
}

fn inlines_ref(b: &Block) -> Option<&Vec<Inline>> {
    match &b.kind {
        BlockKind::Paragraph(v) | BlockKind::Heading { body: v, .. } => Some(v),
        _ => None,
    }
}

fn inlines_mut(b: &mut Block) -> Option<&mut Vec<Inline>> {
    match &mut b.kind {
        BlockKind::Paragraph(v) | BlockKind::Heading { body: v, .. } => Some(v),
        _ => None,
    }
}

// --- Flattening into lines ---------------------------------------------------------------------

fn flatten(doc: &Document, phantom: Option<&Phantom>) -> Vec<Line> {
    let mut out = Vec::new();
    flatten_doc(doc, &[], 0, phantom, 0, &mut out);
    out
}

fn flatten_doc(
    doc: &Document,
    prefix: &[usize],
    depth: usize,
    phantom: Option<&Phantom>,
    skip: usize,
    out: &mut Vec<Line>,
) {
    let here = |i: usize| phantom.filter(|p| p.parent == prefix && p.index == i);
    for (i, block) in doc.blocks.iter().enumerate().skip(skip) {
        if let Some(p) = here(i) {
            out.push(phantom_line(p, depth));
        }
        let path = [prefix, &[i]].concat();
        flatten_block(block, path, depth, phantom, out);
    }
    if let Some(p) = here(doc.blocks.len()) {
        out.push(phantom_line(p, depth));
    }
}

fn flatten_block(
    block: &Block,
    path: Path,
    depth: usize,
    phantom: Option<&Phantom>,
    out: &mut Vec<Line>,
) {
    let text_line = |kind, inlines: &[Inline], target| {
        let flat = Flat::of(inlines);
        let spans = flat.spans();
        Line {
            key: 0,
            kind,
            depth,
            len: flat.segs.len(),
            spans,
            target,
        }
    };
    match &block.kind {
        BlockKind::Paragraph(v) => out.push(text_line(LineKind::Paragraph, v, Target::Block(path))),
        BlockKind::Heading { level, body } => out.push(text_line(
            LineKind::Heading(*level),
            body,
            Target::Block(path),
        )),
        BlockKind::Item { marker, body } => {
            let style = match marker {
                ItemMarker::Bullet => ItemStyle::Bullet,
                ItemMarker::Numbered(n) => ItemStyle::Numbered(*n),
                ItemMarker::Term(t) => ItemStyle::Term(crate::edit::plain_text(t)),
            };
            let body_path = [path.as_slice(), &[0]].concat();
            match body.blocks.first().map(|b| &b.kind) {
                Some(BlockKind::Paragraph(v)) => {
                    out.push(text_line(
                        LineKind::Item(style),
                        v,
                        Target::Block([body_path.clone(), vec![0]].concat()),
                    ));
                    flatten_doc(body, &body_path, depth + 1, phantom, 1, out);
                }
                _ => {
                    out.push(Line {
                        key: 0,
                        kind: LineKind::Item(style),
                        depth,
                        spans: Vec::new(),
                        len: 0,
                        target: Target::EmptyItem(path),
                    });
                    flatten_doc(body, &body_path, depth + 1, phantom, 0, out);
                }
            }
        }
        BlockKind::Container(call) | BlockKind::TemplateApply(call) => {
            let (kind, label) = match block.kind {
                BlockKind::Container(_) => (AtomKind::Container, call_label(call)),
                _ => (AtomKind::Template, format!("{}.with", call.callee)),
            };
            let at = out.len();
            out.push(atom_line(
                kind,
                label,
                call_source(call),
                depth,
                path.clone(),
            ));
            let all: Vec<usize> = (0..child_docs(block).len()).collect();
            let shapes = flatten_holes(block, &path, &all, depth, phantom, out);
            if let LineKind::Atom(a) = &mut out[at].kind {
                a.holes = shapes;
                if matches!(block.kind, BlockKind::Container(_)) {
                    let (args, layout) = crate::args::layout(call);
                    a.args = args;
                    if layout.iter().any(|p| matches!(p, Piece::Grid(_))) {
                        a.layout = layout;
                    }
                }
            }
        }
        BlockKind::Table(c) | BlockKind::Figure(c) => {
            let kind = if matches!(block.kind, BlockKind::Table(_)) {
                AtomKind::Table
            } else {
                AtomKind::Figure
            };
            let at = out.len();
            out.push(atom_line(
                kind,
                call_label(c),
                call_source(c),
                depth,
                path.clone(),
            ));
            let holes = child_docs(block);
            let (grid, others) = grid_of(block);
            let doc_path = |h: usize| [path.as_slice(), &[h]].concat();
            if let Some(g) = grid {
                let mut cells = Vec::with_capacity(g.cells.len());
                for c in g.cells {
                    let before = out.len();
                    let p = doc_path(c.hole);
                    let doc = holes[c.hole];
                    if doc.blocks.is_empty() && !phantom.is_some_and(|ph| ph.parent == p) {
                        out.push(Line {
                            key: 0,
                            kind: LineKind::Paragraph,
                            depth: depth + 1,
                            spans: Vec::new(),
                            len: 0,
                            target: Target::EmptyDoc(p),
                        });
                    } else {
                        flatten_doc(doc, &p, depth + 1, phantom, 0, out);
                    }
                    cells.push(CellShape {
                        lines: out.len() - before,
                        colspan: c.colspan,
                        rowspan: c.rowspan,
                        x: c.x,
                        y: c.y,
                        header: c.header,
                    });
                }
                if let LineKind::Atom(a) = &mut out[at].kind {
                    a.table = Some(TableShape {
                        columns: g.columns,
                        widths: g.widths.clone(),
                        cells,
                    });
                }
            }
            // A figure's caption (and content body) follow as lines of their own.
            let shapes = flatten_holes(block, &path, &others, depth, phantom, out);
            if let LineKind::Atom(a) = &mut out[at].kind {
                a.holes = shapes;
            }
        }
        kind => {
            let (k, label, source) = match kind {
                BlockKind::RawBlock { source } => (AtomKind::Raw, "raw".into(), source.clone()),
                BlockKind::Equation { source } => {
                    (AtomKind::Equation, "math".into(), source.clone())
                }
                BlockKind::Image(c) => (AtomKind::Image, call_label(c), call_source(c)),
                BlockKind::PageBreak { args } => (
                    AtomKind::PageBreak,
                    "pagebreak".into(),
                    format!("#pagebreak({args})"),
                ),
                BlockKind::Island(i) => (
                    match i.kind {
                        IslandKind::Comment => AtomKind::Comment,
                        IslandKind::Error => AtomKind::Error,
                        _ => AtomKind::Code,
                    },
                    i.func.clone().unwrap_or_default(),
                    i.text.clone(),
                ),
                _ => unreachable!(),
            };
            out.push(atom_line(k, label, source, depth, path));
        }
    }
}

fn atom_line(kind: AtomKind, label: String, source: String, depth: usize, path: Path) -> Line {
    Line {
        key: 0,
        kind: LineKind::Atom(AtomLine {
            kind,
            label,
            source,
            table: None,
            holes: Vec::new(),
            args: Vec::new(),
            layout: Vec::new(),
        }),
        depth,
        spans: Vec::new(),
        len: 0,
        target: Target::Atom(path),
    }
}

fn phantom_line(p: &Phantom, depth: usize) -> Line {
    let kind = match &p.kind {
        NewKind::Paragraph => LineKind::Paragraph,
        NewKind::Heading(l) => LineKind::Heading(*l),
        NewKind::Item(ItemMarker::Numbered(n)) => LineKind::Item(ItemStyle::Numbered(*n)),
        NewKind::Item(_) => LineKind::Item(ItemStyle::Bullet),
    };
    Line {
        key: p.key,
        kind,
        depth,
        spans: Vec::new(),
        len: 0,
        target: Target::Phantom,
    }
}

fn call_label(c: &Call) -> String {
    c.callee.clone()
}

fn call_source(c: &Call) -> String {
    // The skeleton with content holes elided: enough to recognize the block.
    let mut s = String::new();
    for p in &c.parts {
        match p {
            CallPart::Verbatim(v) => s.push_str(v),
            CallPart::Arg(a) => {
                if let Some(n) = &a.name {
                    s.push_str(n);
                    s.push_str(": ");
                }
                match &a.value {
                    ArgValue::Content(_) => s.push_str("[…]"),
                    ArgValue::Call(c) => s.push_str(&call_source(c)),
                    ArgValue::Code(code) => s.push_str(code),
                }
            }
        }
    }
    s
}

// --- Inline sequences as flat characters ---------------------------------------------------------

/// One character of a line: a text character (with its source byte, when it came from the
/// source), or a whole inline node that counts as one (space, escape, atom).
#[derive(Clone, Debug)]
enum Leaf {
    Char(char, Option<usize>),
    Node(Inline),
}

#[derive(Clone, Debug)]
struct Seg {
    leaf: Leaf,
    /// The formatting wrappers around it, outermost first (indices into `Flat::wrappers`).
    wrap: Vec<usize>,
}

impl Seg {
    fn is_space(&self) -> bool {
        match &self.leaf {
            Leaf::Char(c, _) => *c == ' ',
            Leaf::Node(n) => matches!(n.kind, InlineKind::Space { .. } | InlineKind::Linebreak),
        }
    }

    fn is_plain_space(&self) -> bool {
        match &self.leaf {
            Leaf::Char(c, _) => *c == ' ',
            Leaf::Node(n) => matches!(n.kind, InlineKind::Space { .. }),
        }
    }

    fn byte_range(&self) -> Option<Range<usize>> {
        match &self.leaf {
            Leaf::Char(c, Some(b)) => Some(*b..b + c.len_utf8()),
            Leaf::Char(_, None) => None,
            Leaf::Node(n) => n.src.clone(),
        }
    }
}

#[derive(Clone, Debug)]
struct Wrapper {
    /// The wrapper's kind with an empty body.
    kind: InlineKind,
    src: Src,
    dirty: bool,
}

#[derive(Clone, Debug, Default)]
struct Flat {
    segs: Vec<Seg>,
    wrappers: Vec<Wrapper>,
}

impl Flat {
    fn of(v: &[Inline]) -> Self {
        let mut flat = Self::default();
        flat.push_all(v, &[]);
        flat
    }

    fn push_all(&mut self, v: &[Inline], wrap: &[usize]) {
        for inline in v {
            // Whitespace right after a forced line break is not text: Typst ignores it (and
            // `\` needs it before a word, or it would escape the word's first letter).
            let after_break = matches!(
                self.segs.last(),
                Some(Seg {
                    leaf: Leaf::Node(Inline {
                        kind: InlineKind::Linebreak,
                        ..
                    }),
                    ..
                })
            );
            match &inline.kind {
                // So is whitespace at the start of a paragraph (after `[` and a line break).
                InlineKind::Space { .. } if after_break || self.segs.is_empty() => {}
                InlineKind::Text(s) => {
                    let skip = if after_break {
                        s.len() - s.trim_start().len()
                    } else {
                        0
                    };
                    for (k, c) in s.char_indices().skip_while(|(k, _)| *k < skip) {
                        let byte = inline.src.as_ref().map(|r| r.start + k);
                        self.segs.push(Seg {
                            leaf: Leaf::Char(c, byte),
                            wrap: wrap.to_vec(),
                        });
                    }
                }
                InlineKind::Strong(body)
                | InlineKind::Emph(body)
                | InlineKind::Mark { body, .. }
                | InlineKind::Styled { body, .. }
                | InlineKind::Link {
                    body: Some(body), ..
                } => {
                    let id = self.wrappers.len();
                    self.wrappers.push(Wrapper {
                        kind: with_body(&inline.kind, Vec::new()),
                        src: inline.src.clone(),
                        dirty: false,
                    });
                    let inner = [wrap, &[id]].concat();
                    self.push_all(body, &inner);
                }
                // Same-line whitespace is one character per space, so a caret can sit between two
                // (typing a word before an existing space passes through a double space).
                InlineKind::Space { newline: false }
                    if inline.src.as_ref().is_some_and(|r| r.len() > 1) =>
                {
                    for b in inline.src.clone().unwrap() {
                        self.segs.push(Seg {
                            leaf: Leaf::Char(' ', Some(b)),
                            wrap: wrap.to_vec(),
                        });
                    }
                }
                _ => self.segs.push(Seg {
                    leaf: Leaf::Node(inline.clone()),
                    wrap: wrap.to_vec(),
                }),
            }
        }
    }

    fn marks(&self, k: usize) -> Marks {
        self.segs[k]
            .wrap
            .iter()
            .fold(0, |m, &w| m | wrapper_mark(&self.wrappers[w].kind))
    }

    fn dirty_range(&mut self, r: Range<usize>) {
        for k in r {
            for &w in &self.segs[k].wrap {
                self.wrappers[w].dirty = true;
            }
        }
    }

    fn delete(&mut self, r: Range<usize>) {
        let r = r.start.min(self.segs.len())..r.end.min(self.segs.len());
        if r.is_empty() {
            return;
        }
        self.dirty_range(r.clone());
        // The neighbours' wrappers change too (an emptied `*..*` disappears).
        self.segs.drain(r.clone());
        self.clean_space(r.start);
    }

    /// Remove a space at `k` that Typst would collapse (at the line start or after a space).
    fn clean_space(&mut self, k: usize) {
        if k < self.segs.len()
            && self.segs[k].is_plain_space()
            && (k == 0 || self.segs[k - 1].is_space())
        {
            self.dirty_range(k..k + 1);
            self.segs.remove(k);
        }
    }

    /// The wrappers text typed at `k` gets: those of the character before (at the start, of
    /// the one after), except links and footnotes, which don't grow at their edges.
    fn insert_wrap(&self, k: usize) -> Vec<usize> {
        let prev = k
            .checked_sub(1)
            .and_then(|p| self.segs.get(p))
            .map(|s| s.wrap.clone());
        let next = self.segs.get(k).map(|s| s.wrap.clone());
        let mut wrap = prev.clone().or(next.clone()).unwrap_or_default();
        let inside = |w: &usize| {
            prev.as_ref().is_some_and(|p| p.contains(w))
                && next.as_ref().is_some_and(|n| n.contains(w))
        };
        if let Some(cut) = wrap
            .iter()
            .position(|w| non_inclusive(&self.wrappers[*w].kind) && !inside(w))
        {
            wrap.truncate(cut);
        }
        wrap
    }

    fn with_marks(&mut self, mut wrap: Vec<usize>, marks: Option<Marks>) -> Vec<usize> {
        if let Some(marks) = marks {
            wrap.retain(|w| {
                let m = wrapper_mark(&self.wrappers[*w].kind);
                m & TOGGLEABLE == 0 || marks & m != 0
            });
            for bit in (0..16)
                .map(|i| 1 << i)
                .filter(|b| marks & b & TOGGLEABLE != 0)
            {
                if !wrap
                    .iter()
                    .any(|w| wrapper_mark(&self.wrappers[*w].kind) == bit)
                {
                    wrap.push(self.new_wrapper(bit));
                }
            }
        }
        wrap
    }

    fn new_wrapper(&mut self, mark: Marks) -> usize {
        self.wrappers.push(Wrapper {
            kind: new_wrapper_kind(mark),
            src: None,
            dirty: true,
        });
        self.wrappers.len() - 1
    }

    /// Insert text at `k`, skipping whitespace Typst would collapse. Returns the characters
    /// inserted.
    fn insert_text(&mut self, k: usize, text: &str, marks: Option<Marks>) -> usize {
        self.insert_wrapped(k, text, marks, self.insert_wrap(k))
    }

    fn insert_wrapped(
        &mut self,
        k: usize,
        text: &str,
        marks: Option<Marks>,
        wrap: Vec<usize>,
    ) -> usize {
        let wrap = self.with_marks(wrap, marks);
        let start = k.min(self.segs.len());
        let mut at = start;
        for mut c in text.chars() {
            if c.is_whitespace() && c != '\u{a0}' {
                if at == 0 || self.segs[at - 1].is_space() {
                    continue;
                }
                c = ' ';
            }
            self.segs.insert(
                at,
                Seg {
                    leaf: Leaf::Char(c, None),
                    wrap: wrap.clone(),
                },
            );
            at += 1;
        }
        for &w in &wrap {
            self.wrappers[w].dirty = true;
        }
        at - start
    }

    /// Insert a space at `k` that belongs with what follows it (in its wrappers), unless there
    /// is a space on either side. How many places were inserted.
    fn insert_space_before(&mut self, k: usize) -> usize {
        let Some(next) = self.segs.get(k) else {
            return 0;
        };
        if next.is_space() || k.checked_sub(1).is_some_and(|p| self.segs[p].is_space()) {
            return 0;
        }
        let wrap = next.wrap.clone();
        for &w in &wrap {
            self.wrappers[w].dirty = true;
        }
        self.segs.insert(
            k,
            Seg {
                leaf: Leaf::Char(' ', None),
                wrap,
            },
        );
        1
    }

    fn insert_node(&mut self, k: usize, node: Inline) {
        let wrap = self.insert_wrap(k);
        for &w in &wrap {
            self.wrappers[w].dirty = true;
        }
        self.segs.insert(
            k.min(self.segs.len()),
            Seg {
                leaf: Leaf::Node(node),
                wrap,
            },
        );
    }

    /// Split off everything from `k`. Wrappers spanning the cut are edited on both sides.
    fn split_off(&mut self, k: usize) -> Flat {
        let k = k.min(self.segs.len());
        if k > 0 && k < self.segs.len() {
            let left: Vec<usize> = self.segs[k - 1].wrap.clone();
            for w in left {
                if self.segs[k].wrap.contains(&w) {
                    self.wrappers[w].dirty = true;
                }
            }
        }
        let segs = self.segs.split_off(k);
        Flat {
            segs,
            wrappers: self.wrappers.clone(),
        }
    }

    /// Drop trailing spaces (a line split after a space).
    fn trim_end(&mut self) {
        while self.segs.last().is_some_and(Seg::is_plain_space) {
            let n = self.segs.len();
            self.dirty_range(n - 1..n);
            self.segs.pop();
        }
    }

    fn trimmed_start(mut self) -> Flat {
        while self.segs.first().is_some_and(Seg::is_plain_space) {
            self.dirty_range(0..1);
            self.segs.remove(0);
        }
        self
    }

    fn append(&mut self, other: Flat) {
        // The marks meeting at the junction may need another form (`*a*b` is not strong).
        let n = self.segs.len();
        if n > 0 {
            self.dirty_range(n - 1..n);
        }
        let base = self.wrappers.len();
        self.wrappers.extend(other.wrappers);
        for mut seg in other.segs {
            for w in &mut seg.wrap {
                *w += base;
            }
            self.segs.push(seg);
        }
        if n < self.segs.len() {
            self.dirty_range(n..n + 1);
        }
    }

    fn mark(&mut self, r: Range<usize>, mark: Marks) {
        self.unmark(r.clone(), mark);
        self.wrap(r, new_wrapper_kind(mark));
    }

    /// Wrap characters in a new wrapper of `kind` (its body empty).
    fn wrap(&mut self, r: Range<usize>, kind: InlineKind) {
        let r = r.start.min(self.segs.len())..r.end.min(self.segs.len());
        if r.is_empty() {
            return;
        }
        // The new wrapper goes as deep as all selected characters share wrappers, so it nests
        // properly inside them.
        let first = self.segs[r.start].wrap.clone();
        let depth = self.segs[r.clone()]
            .iter()
            .map(|s| {
                s.wrap
                    .iter()
                    .zip(&first)
                    .take_while(|(a, b)| a == b)
                    .count()
            })
            .min()
            .unwrap_or(0);
        self.wrappers.push(Wrapper {
            kind,
            src: None,
            dirty: true,
        });
        let id = self.wrappers.len() - 1;
        self.dirty_range(r.clone());
        for seg in &mut self.segs[r] {
            seg.wrap.insert(depth, id);
        }
    }

    fn unmark(&mut self, r: Range<usize>, mark: Marks) {
        let r = r.start.min(self.segs.len())..r.end.min(self.segs.len());
        self.dirty_range(r.clone());
        let wrappers = &self.wrappers;
        for seg in &mut self.segs[r] {
            seg.wrap
                .retain(|w| wrapper_mark(&wrappers[*w].kind) != mark);
        }
    }

    /// Merge wrappers that meet with the same formatting into one (typing on after `*a*`, then
    /// pasting bold text: `*a b*`, not `*a **b*`). Only where an edit touched one of them, so
    /// untouched source keeps its own spans.
    fn merge_adjacent(&mut self) {
        for k in 1..self.segs.len() {
            let mut d = 0;
            loop {
                let (prev, cur) = (&self.segs[k - 1].wrap, &self.segs[k].wrap);
                let (Some(&a), Some(&b)) = (prev.get(d), cur.get(d)) else {
                    break;
                };
                if a != b {
                    let (wa, wb) = (&self.wrappers[a], &self.wrappers[b]);
                    let footnote = matches!(
                        wa.kind,
                        InlineKind::Mark {
                            mark: Mark::Footnote,
                            ..
                        }
                    );
                    if footnote || wa.kind != wb.kind || !(wa.dirty || wb.dirty) {
                        break;
                    }
                    for seg in &mut self.segs {
                        for w in &mut seg.wrap {
                            if *w == b {
                                *w = a;
                            }
                        }
                    }
                    self.wrappers[a].dirty = true;
                }
                d += 1;
            }
        }
    }

    fn rebuild(mut self) -> Vec<Inline> {
        self.merge_adjacent();
        // A wrapper that ended up in more than one place no longer matches its source.
        let mut groups = vec![0usize; self.wrappers.len()];
        let mut prev: &[usize] = &[];
        for seg in &self.segs {
            let common = seg
                .wrap
                .iter()
                .zip(prev)
                .take_while(|(a, b)| a == b)
                .count();
            for &w in &seg.wrap[common..] {
                groups[w] += 1;
            }
            prev = &seg.wrap;
        }
        self.build(&self.segs, 0, &groups)
    }

    fn build(&self, segs: &[Seg], depth: usize, groups: &[usize]) -> Vec<Inline> {
        let mut out = Vec::new();
        let mut i = 0;
        while i < segs.len() {
            if let Some(&w) = segs[i].wrap.get(depth) {
                let j = i + segs[i..]
                    .iter()
                    .take_while(|s| s.wrap.get(depth) == Some(&w))
                    .count();
                let body = self.build(&segs[i..j], depth + 1, groups);
                let wrapper = &self.wrappers[w];
                let src = if wrapper.dirty || groups[w] > 1 {
                    None
                } else {
                    wrapper.src.clone()
                };
                out.push(Inline {
                    kind: with_body(&wrapper.kind, body),
                    src,
                });
                i = j;
                continue;
            }
            match &segs[i].leaf {
                Leaf::Node(n) => {
                    out.push(n.clone());
                    i += 1;
                }
                Leaf::Char(..) => {
                    let j = i + segs[i..]
                        .iter()
                        .take_while(|s| s.wrap.len() == depth && matches!(s.leaf, Leaf::Char(..)))
                        .count();
                    text_runs(&segs[i..j], &mut out);
                    i = j;
                }
            }
        }
        out
    }

    fn spans(&self) -> Vec<Span> {
        let mut spans: Vec<Span> = Vec::new();
        for (k, seg) in self.segs.iter().enumerate() {
            let marks = self.marks(k);
            let (text, atom) = match &seg.leaf {
                Leaf::Char(c, _) => (c.to_string(), None),
                Leaf::Node(n) => match &n.kind {
                    InlineKind::Space { .. } => (" ".into(), None),
                    InlineKind::Escape(c) => (c.to_string(), None),
                    InlineKind::SmartQuote { double } => {
                        ((if *double { "\"" } else { "'" }).into(), None)
                    }
                    InlineKind::Shorthand(s) => (shorthand(s).to_string(), None),
                    kind => {
                        let (k, display, source) = atom_of(kind);
                        spans.push(Span {
                            text: display,
                            marks,
                            atom: Some(InlineAtom { kind: k, source }),
                        });
                        continue;
                    }
                },
            };
            match spans.last_mut() {
                Some(last) if last.atom.is_none() && last.marks == marks => {
                    last.text.push_str(&text)
                }
                _ => spans.push(Span { text, marks, atom }),
            }
        }
        spans
    }
}

fn text_runs(segs: &[Seg], out: &mut Vec<Inline>) {
    let mut run = String::new();
    let mut src: Option<Range<usize>> = None;
    let mut copied = false;
    for seg in segs {
        let Leaf::Char(c, byte) = seg.leaf else {
            continue;
        };
        let continues = !run.is_empty()
            && match (byte, &src) {
                (Some(b), Some(r)) => copied && b == r.end,
                (None, _) => !copied,
                _ => false,
            };
        if !continues {
            if !run.is_empty() {
                out.push(Inline {
                    kind: InlineKind::Text(std::mem::take(&mut run)),
                    src: src.take().filter(|_| copied),
                });
            }
            copied = byte.is_some();
            src = byte.map(|b| b..b);
        }
        run.push(c);
        if let (Some(b), Some(r)) = (byte, &mut src) {
            r.end = b + c.len_utf8();
        }
    }
    if !run.is_empty() {
        out.push(Inline {
            kind: InlineKind::Text(run),
            src: src.filter(|_| copied),
        });
    }
}

fn atom_of(kind: &InlineKind) -> (InlineAtomKind, String, String) {
    match kind {
        InlineKind::Raw { source } => (
            InlineAtomKind::Raw,
            source.trim_matches('`').to_string(),
            source.clone(),
        ),
        InlineKind::Math { source } => (
            InlineAtomKind::Math,
            source.trim_matches('$').trim().to_string(),
            source.clone(),
        ),
        InlineKind::Link { url, .. } => (InlineAtomKind::Link, url.clone(), url.clone()),
        InlineKind::Ref { target, .. } => (
            InlineAtomKind::Ref,
            format!("@{target}"),
            format!("@{target}"),
        ),
        InlineKind::Label(l) => (InlineAtomKind::Label, format!("<{l}>"), format!("<{l}>")),
        InlineKind::Comment(c) => (InlineAtomKind::Comment, c.clone(), c.clone()),
        InlineKind::Linebreak => (InlineAtomKind::Linebreak, "↵".into(), "\\".into()),
        InlineKind::Island { text, func } => {
            let display = func
                .clone()
                .map(|f| format!("#{f}"))
                .unwrap_or_else(|| short(text, 40));
            (InlineAtomKind::Code, display, text.clone())
        }
        other => (InlineAtomKind::Code, String::new(), format!("{other:?}")),
    }
}

fn short(s: &str, n: usize) -> String {
    let s = s.split('\n').next().unwrap_or("");
    if s.chars().count() <= n {
        s.to_string()
    } else {
        format!("{}…", s.chars().take(n).collect::<String>())
    }
}

fn shorthand(s: &str) -> char {
    match s {
        "~" => '\u{a0}',
        "--" => '–',
        "---" => '—',
        "..." => '…',
        "-?" => '\u{ad}',
        "-" => '−',
        _ => s.chars().next().unwrap_or('\u{FFFC}'),
    }
}

fn wrapper_mark(kind: &InlineKind) -> Marks {
    match kind {
        InlineKind::Strong(_) => STRONG,
        InlineKind::Emph(_) => EMPH,
        InlineKind::Mark { mark, .. } => match mark {
            Mark::Underline => UNDERLINE,
            Mark::Overline => OVERLINE,
            Mark::Strike => STRIKE,
            Mark::Highlight => HIGHLIGHT,
            Mark::Sub => SUB,
            Mark::Super => SUPER,
            Mark::Smallcaps => SMALLCAPS,
            Mark::Footnote => FOOTNOTE,
        },
        InlineKind::Styled { .. } => STYLED,
        InlineKind::Link { .. } => LINK,
        _ => 0,
    }
}

fn new_wrapper_kind(mark: Marks) -> InlineKind {
    let m = |mark| InlineKind::Mark {
        mark,
        args: String::new(),
        body: Vec::new(),
    };
    match mark {
        STRONG => InlineKind::Strong(Vec::new()),
        EMPH => InlineKind::Emph(Vec::new()),
        UNDERLINE => m(Mark::Underline),
        STRIKE => m(Mark::Strike),
        HIGHLIGHT => m(Mark::Highlight),
        SUB => m(Mark::Sub),
        SUPER => m(Mark::Super),
        SMALLCAPS => m(Mark::Smallcaps),
        _ => InlineKind::Strong(Vec::new()),
    }
}

fn non_inclusive(kind: &InlineKind) -> bool {
    matches!(
        kind,
        InlineKind::Link { .. }
            | InlineKind::Mark {
                mark: Mark::Footnote,
                ..
            }
    )
}

fn with_body(kind: &InlineKind, body: Vec<Inline>) -> InlineKind {
    match kind {
        InlineKind::Strong(_) => InlineKind::Strong(body),
        InlineKind::Emph(_) => InlineKind::Emph(body),
        InlineKind::Mark { mark, args, .. } => InlineKind::Mark {
            mark: *mark,
            args: args.clone(),
            body,
        },
        InlineKind::Styled { args, .. } => InlineKind::Styled {
            args: args.clone(),
            body,
        },
        InlineKind::Link { url, .. } => InlineKind::Link {
            url: url.clone(),
            body: Some(body),
        },
        other => other.clone(),
    }
}

// --- Text helpers ------------------------------------------------------------------------------

/// The start of the grapheme or word before char offset `off` of `plain`.
fn boundary_before(plain: &str, off: usize, unit: Unit) -> usize {
    let prefix: String = plain.chars().take(off).collect();
    match unit {
        Unit::Char => prefix
            .graphemes(true)
            .next_back()
            .map_or(0, |g| off - g.chars().count()),
        Unit::Word => {
            // Spaces before the caret, then one word.
            let mut start = off;
            for w in prefix.split_word_bounds().rev() {
                start -= w.chars().count();
                if !w.chars().all(char::is_whitespace) {
                    break;
                }
            }
            start
        }
    }
}

/// The end of the grapheme or word after char offset `off` of `plain`.
fn boundary_after(plain: &str, off: usize, unit: Unit) -> usize {
    let suffix: String = plain.chars().skip(off).collect();
    match unit {
        Unit::Char => suffix
            .graphemes(true)
            .next()
            .map_or(off, |g| off + g.chars().count()),
        Unit::Word => {
            let mut end = off;
            for w in suffix.split_word_bounds() {
                end += w.chars().count();
                if !w.chars().all(char::is_whitespace) {
                    break;
                }
            }
            end
        }
    }
}

/// The smallest single replacement turning `old` into `new`, if they differ.
pub fn diff(old: &str, new: &str) -> Option<TextEdit> {
    if old == new {
        return None;
    }
    let mut prefix = old
        .bytes()
        .zip(new.bytes())
        .take_while(|(a, b)| a == b)
        .count();
    while !old.is_char_boundary(prefix) || !new.is_char_boundary(prefix) {
        prefix -= 1;
    }
    let max = (old.len() - prefix).min(new.len() - prefix);
    let mut suffix = old
        .bytes()
        .rev()
        .zip(new.bytes().rev())
        .take(max)
        .take_while(|(a, b)| a == b)
        .count();
    while !old.is_char_boundary(old.len() - suffix) || !new.is_char_boundary(new.len() - suffix) {
        suffix -= 1;
    }
    Some(TextEdit {
        range: prefix..old.len() - suffix,
        replacement: new[prefix..new.len() - suffix].to_string(),
    })
}

/// A heading is one line: its soft line breaks become spaces. Returns whether anything changed
/// (then the enclosing nodes lose their source too).
fn single_line(v: &mut [Inline]) -> bool {
    let mut changed = false;
    for inline in v {
        let inner = match &mut inline.kind {
            InlineKind::Space { newline } if *newline => {
                *newline = false;
                true
            }
            InlineKind::Strong(b)
            | InlineKind::Emph(b)
            | InlineKind::Mark { body: b, .. }
            | InlineKind::Styled { body: b, .. }
            | InlineKind::Link { body: Some(b), .. } => single_line(b),
            _ => false,
        };
        if inner {
            inline.src = None;
            changed = true;
        }
    }
    changed
}

/// A block label becomes a trailing inline label (`text <l>`).
fn move_label_inline(label: &mut Option<String>, body: &mut Vec<Inline>) {
    if let Some(l) = label.take() {
        body.push(Inline::new(InlineKind::Space { newline: false }));
        body.push(Inline::new(InlineKind::Label(l)));
    }
}

/// A paragraph left holding a single embedded call (`#lorem(10)`) is, on its own, a block: the
/// projection makes it an island or a container. Turn edited ones into that block.
fn lift_code_paragraphs(doc: &mut Document) {
    let mut i = 0;
    while i < doc.blocks.len() {
        let b = &mut doc.blocks[i];
        i += 1;
        if b.src.is_some() {
            continue; // untouched: nothing inside was edited either
        }
        // Comments ending a heading are not part of it: they follow it, as blocks.
        let moved = trailing_comments(b);
        let labelled = b.label.is_some();
        if let BlockKind::Paragraph(v) = &mut b.kind {
            break_lone_lines(v);
        }
        if let BlockKind::Paragraph(v) | BlockKind::Heading { body: v, .. } = &mut b.kind {
            close_line_comments(v, labelled);
        }
        if let BlockKind::Paragraph(v) = &b.kind
            && b.label.is_none()
        {
            let mut rest = v
                .iter()
                .filter(|i| !matches!(i.kind, InlineKind::Space { .. }));
            if let (
                Some(Inline {
                    kind: InlineKind::Island { text, .. },
                    ..
                }),
                None,
            ) = (rest.next(), rest.next())
            {
                let d = project(text);
                if let [only] = d.blocks.as_slice()
                    && !matches!(only.kind, BlockKind::Paragraph(_))
                {
                    b.kind = canonical_kind(&only.kind);
                    b.label = only.label.clone();
                }
            }
        }
        match &mut b.kind {
            BlockKind::Item { body, .. } => lift_code_paragraphs(body),
            BlockKind::Image(c)
            | BlockKind::Figure(c)
            | BlockKind::Table(c)
            | BlockKind::TemplateApply(c)
            | BlockKind::Container(c) => lift_in_call(c),
            _ => {}
        }
        for text in moved {
            let block = Block {
                lead: Gap {
                    breaks: 1,
                    src: None,
                },
                ..Block::new(BlockKind::Island(Island {
                    kind: IslandKind::Comment,
                    text,
                    func: None,
                }))
            };
            doc.blocks.insert(i, block);
            i += 1;
        }
    }
}

fn lift_in_call(c: &mut Call) {
    for p in &mut c.parts {
        if let CallPart::Arg(a) = p {
            match &mut a.value {
                ArgValue::Content(d) => lift_code_paragraphs(d),
                ArgValue::Call(c) => lift_in_call(c),
                ArgValue::Code(_) => {}
            }
        }
    }
}

/// A heading is one line, and a label at its end is the heading's (`= A <l>`), as the
/// projection reads it back.
fn normalize_heading(block: &mut Block) {
    let BlockKind::Heading { body, .. } = &mut block.kind else {
        return;
    };
    single_line(body);
    if block.label.is_none() {
        let mut end = body.len();
        while end > 0 && matches!(body[end - 1].kind, InlineKind::Space { .. }) {
            end -= 1;
        }
        if let Some(Inline {
            kind: InlineKind::Label(l),
            ..
        }) = end.checked_sub(1).map(|i| &body[i])
        {
            block.label = Some(l.clone());
            body.truncate(end - 1);
            while body
                .last()
                .is_some_and(|i| matches!(i.kind, InlineKind::Space { .. }))
            {
                body.pop();
            }
        }
    }
}

/// A `// comment` runs to the end of the line: one that text (or a closing delimiter, or the
/// block's label) now follows on the same line becomes a `/* block comment */`.
fn close_line_comments(v: &mut [Inline], closed: bool) {
    for i in 0..v.len() {
        let next_ok = match v.get(i + 1) {
            Some(n) => matches!(n.kind, InlineKind::Space { newline: true }),
            None => !closed,
        };
        let inline = &mut v[i];
        match &mut inline.kind {
            InlineKind::Comment(c) if c.starts_with("//") && !next_ok && !c.contains("*/") => {
                *c = format!("/* {} */", c[2..].trim());
                inline.src = None;
            }
            InlineKind::Strong(b)
            | InlineKind::Emph(b)
            | InlineKind::Mark { body: b, .. }
            | InlineKind::Styled { body: b, .. }
            | InlineKind::Link { body: Some(b), .. } => {
                let before: Vec<Option<std::ops::Range<usize>>> =
                    b.iter().map(|i| i.src.clone()).collect();
                close_line_comments(b, true);
                if b.iter().map(|i| &i.src).ne(before.iter()) {
                    inline.src = None;
                }
            }
            _ => {}
        }
    }
}

/// Remove the comments a heading or a list item ends with (`= A // note`), returning their
/// source.
fn trailing_comments(b: &mut Block) -> Vec<String> {
    let body = match &mut b.kind {
        BlockKind::Heading { body, .. } => body,
        BlockKind::Item { body, .. } => match body.blocks.last_mut() {
            Some(
                p @ Block {
                    kind: BlockKind::Paragraph(_),
                    ..
                },
            ) => {
                let BlockKind::Paragraph(v) = &mut p.kind else {
                    unreachable!()
                };
                let has = v
                    .iter()
                    .rev()
                    .find(|i| !matches!(i.kind, InlineKind::Space { .. }));
                let text_before = v
                    .iter()
                    .any(|i| !matches!(i.kind, InlineKind::Space { .. } | InlineKind::Comment(_)));
                if !(text_before && has.is_some_and(|i| matches!(i.kind, InlineKind::Comment(_)))) {
                    return Vec::new();
                }
                p.src = None;
                v
            }
            _ => return Vec::new(),
        },
        _ => return Vec::new(),
    };
    // The trailing run of comments and spaces, if it has a comment (else spaces stay).
    let keep = body
        .iter()
        .rposition(|i| !matches!(i.kind, InlineKind::Space { .. } | InlineKind::Comment(_)))
        .map_or(0, |i| i + 1);
    if !body[keep..]
        .iter()
        .any(|i| matches!(i.kind, InlineKind::Comment(_)))
    {
        return Vec::new();
    }
    body.drain(keep..)
        .filter_map(|i| match i.kind {
            InlineKind::Comment(c) => Some(c),
            _ => None,
        })
        .collect()
}

/// Whether an inline node, alone on its line, would be read back as a block of its own
/// (`#grid(..)`, a comment, display math, block raw).
fn block_when_alone(i: &Inline) -> bool {
    let text = match &i.kind {
        InlineKind::Island { text, .. } | InlineKind::Comment(text) => text,
        InlineKind::Raw { source } | InlineKind::Math { source } => source,
        _ => return false,
    };
    !matches!(
        project(text).blocks.as_slice(),
        [Block {
            kind: BlockKind::Paragraph(_),
            ..
        }]
    )
}

/// No line of an edited paragraph may hold just such a node (it would split the paragraph):
/// the soft break before it becomes a space (after it, for the first line).
fn break_lone_lines(v: &mut [Inline]) {
    let breaks: Vec<usize> = (0..v.len())
        .filter(|&i| v[i].kind == InlineKind::Space { newline: true })
        .collect();
    if breaks.is_empty() {
        return;
    }
    let mut bounds = Vec::with_capacity(breaks.len() + 1);
    let mut start = 0;
    for &b in &breaks {
        bounds.push(start..b);
        start = b + 1;
    }
    bounds.push(start..v.len());
    let mut flip = Vec::new();
    for (k, r) in bounds.iter().enumerate() {
        let mut nodes = r
            .clone()
            .filter(|&i| !matches!(v[i].kind, InlineKind::Space { .. }));
        let (Some(only), None) = (nodes.next(), nodes.next()) else {
            continue;
        };
        if !block_when_alone(&v[only]) {
            continue;
        }
        if k > 0 {
            flip.push(breaks[k - 1]);
        } else {
            // The first line: join the next one, closing a line comment first.
            if let InlineKind::Comment(c) = &mut v[only].kind
                && c.starts_with("//")
            {
                if c.contains("*/") {
                    continue;
                }
                *c = format!("/* {} */", c[2..].trim());
                v[only].src = None;
            }
            flip.push(breaks[0]);
        }
    }
    for i in flip {
        v[i] = Inline::new(InlineKind::Space { newline: false });
    }
}

/// A block moved to another nesting level: its indentation changes, so none of its source
/// (nested items, continuation lines) can be copied as is.
fn detached(mut b: Block) -> Block {
    fn inlines(v: &mut [Inline]) {
        for i in v {
            i.src = None;
            match &mut i.kind {
                InlineKind::Strong(b)
                | InlineKind::Emph(b)
                | InlineKind::Mark { body: b, .. }
                | InlineKind::Styled { body: b, .. }
                | InlineKind::Link { body: Some(b), .. }
                | InlineKind::Ref {
                    supplement: Some(b),
                    ..
                } => inlines(b),
                _ => {}
            }
        }
    }
    fn doc(d: &mut Document) {
        d.trailing.src = None;
        for b in &mut d.blocks {
            block(b);
        }
    }
    fn block(b: &mut Block) {
        b.src = None;
        b.lead.src = None;
        match &mut b.kind {
            BlockKind::Paragraph(v) | BlockKind::Heading { body: v, .. } => inlines(v),
            BlockKind::Item { marker, body } => {
                if let ItemMarker::Term(t) = marker {
                    inlines(t);
                }
                doc(body);
            }
            // Calls and code keep their own text; only their content holes are markup.
            _ => {
                let mut n = 0;
                while let Some(d) = hole_mut(b, n) {
                    doc(d);
                    n += 1;
                }
            }
        }
    }
    block(&mut b);
    b
}

// --- Tables ---------------------------------------------------------------------------------------

struct Grid {
    columns: usize,
    widths: Vec<ColumnWidth>,
    cells: Vec<GridCell>,
}

struct GridCell {
    /// The cell's content document, numbered as [`child_docs`] numbers them.
    hole: usize,
    colspan: usize,
    rowspan: usize,
    x: Option<usize>,
    y: Option<usize>,
    header: bool,
}

/// The editable grid of a table (or of the table in a figure), and the block's other content
/// documents (a figure's caption). A table whose cells or columns are computed has no grid.
fn grid_of(block: &Block) -> (Option<Grid>, Vec<usize>) {
    fn holes(c: &Call) -> usize {
        c.args()
            .map(|a| match &a.value {
                ArgValue::Content(_) => 1,
                ArgValue::Call(c) => holes(c),
                ArgValue::Code(_) => 0,
            })
            .sum()
    }
    let named = |c: &Call, name: &str| {
        c.args()
            .find(|a| a.name.as_deref() == Some(name))
            .map(|a| match &a.value {
                ArgValue::Code(s) => s.trim().parse::<usize>().ok(),
                _ => None,
            })
    };
    // Cells of a table call whose first content document is `*hole`. None if one is not plain.
    fn cells(
        t: &Call,
        hole: &mut usize,
        header: bool,
        out: &mut Vec<GridCell>,
        named: &dyn Fn(&Call, &str) -> Option<Option<usize>>,
    ) -> Option<()> {
        for a in t.args() {
            match (&a.value, a.name.is_some()) {
                (ArgValue::Content(_), false) => {
                    out.push(GridCell {
                        hole: *hole,
                        colspan: 1,
                        rowspan: 1,
                        x: None,
                        y: None,
                        header,
                    });
                    *hole += 1;
                }
                (ArgValue::Call(c), false)
                    if c.callee == "table.header" || c.callee == "table.footer" =>
                {
                    cells(c, hole, c.callee == "table.header", out, named)?
                }
                (ArgValue::Call(c), false) if c.callee == "table.cell" => {
                    if holes(c) != 1 {
                        return None;
                    }
                    // A span or position that is not a plain number: no grid.
                    let get = |k| named(c, k).map_or(Some(None), |v| v.map(Some));
                    out.push(GridCell {
                        hole: *hole,
                        colspan: get("colspan")?.unwrap_or(1).max(1),
                        rowspan: get("rowspan")?.unwrap_or(1).max(1),
                        x: get("x")?,
                        y: get("y")?,
                        header,
                    });
                    *hole += 1;
                }
                (ArgValue::Call(c), _) => *hole += holes(c),
                (ArgValue::Content(_), true) => *hole += 1,
                (ArgValue::Code(_), _) => {}
            }
        }
        Some(())
    }
    let table = |t: &Call, hole: &mut usize| -> Option<Grid> {
        let columns = match t.args().find(|a| a.name.as_deref() == Some("columns")) {
            None => Vec::new(),
            Some(Arg {
                value: ArgValue::Code(s),
                ..
            }) => column_items(s)?,
            Some(_) => return None,
        };
        let widths: Vec<ColumnWidth> = match t.args().find(|a| a.name.as_deref() == Some("columns"))
        {
            None => vec![ColumnWidth::Auto],
            Some(_) => columns.iter().map(|c| column_width(c)).collect(),
        };
        let columns = widths.len();
        if columns == 0 || !crate::project::is_grid(t) {
            return None;
        }
        let mut out = Vec::new();
        cells(t, hole, false, &mut out, &named)?;
        Some(Grid {
            columns,
            widths,
            cells: out,
        })
    };
    match &block.kind {
        BlockKind::Table(t) => {
            let mut hole = 0;
            (table(t, &mut hole), Vec::new())
        }
        BlockKind::Figure(f) => {
            let (mut grid, mut others, mut hole, mut seen) = (None, Vec::new(), 0, false);
            for a in f.args() {
                match &a.value {
                    ArgValue::Content(_) => {
                        others.push(hole);
                        hole += 1;
                    }
                    // The first table (as [`table_call`] finds it).
                    ArgValue::Call(c) if c.callee == "table" && !seen => {
                        seen = true;
                        let start = hole;
                        grid = table(c, &mut hole);
                        hole = start + holes(c);
                    }
                    ArgValue::Call(c) => {
                        // Content inside other calls (an image's alt text is not content) stays.
                        hole += holes(c);
                    }
                    ArgValue::Code(_) => {}
                }
            }
            (grid, others)
        }
        _ => (None, Vec::new()),
    }
}

/// The columns `columns: ..` gives, as written: `3` (three `auto`), `(1fr, auto)`,
/// `(auto,) * 3`.
pub(crate) fn column_items(s: &str) -> Option<Vec<String>> {
    let s = s.trim();
    if let Ok(n) = s.parse::<usize>() {
        return Some(vec!["auto".into(); n]);
    }
    if let Some((a, b)) = s.split_once('*') {
        let (a, b) = (a.trim(), b.trim());
        let (n, items) = match (a.parse::<usize>(), b.parse::<usize>()) {
            (Ok(n), _) => (n, column_items(b)?),
            (_, Ok(n)) => (n, column_items(a)?),
            _ => return None,
        };
        return Some(std::iter::repeat_n(items, n).flatten().collect());
    }
    let inner = s.strip_prefix('(')?.strip_suffix(')')?;
    let (mut depth, mut quoted) = (0i32, false);
    let mut items = Vec::new();
    let mut item = String::new();
    for ch in inner.chars() {
        match ch {
            '"' => quoted = !quoted,
            _ if quoted => {}
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            ',' if depth == 0 => {
                if !item.trim().is_empty() {
                    items.push(item.trim().to_owned());
                }
                item.clear();
                continue;
            }
            _ => {}
        }
        item.push(ch);
    }
    if !item.trim().is_empty() {
        items.push(item.trim().to_owned());
    }
    Some(items)
}

/// How wide a column is, read from its `columns: ..` entry.
pub(crate) fn column_width(s: &str) -> ColumnWidth {
    let s = s.trim();
    if let Some(n) = s
        .strip_suffix("fr")
        .and_then(|n| n.trim().parse::<f64>().ok())
    {
        return ColumnWidth::Fr(n);
    }
    if let Some(n) = s
        .strip_suffix('%')
        .and_then(|n| n.trim().parse::<f64>().ok())
    {
        return ColumnWidth::Ratio(n / 100.0);
    }
    match crate::rules::length_pt(s) {
        Some(pt) => ColumnWidth::Pt(pt),
        None => ColumnWidth::Auto,
    }
}

/// Line kinds compared without the line counts of table cells (which count phantom lines).
#[cfg(test)]
fn same_kind(a: &LineKind, b: &LineKind) -> bool {
    let strip = |k: &LineKind| {
        let mut k = k.clone();
        if let LineKind::Atom(AtomLine { table: Some(t), .. }) = &mut k {
            t.cells.iter_mut().for_each(|c| c.lines = 0);
        }
        k
    };
    strip(a) == strip(b)
}

/// The table call of a table block, or the first table in a figure, and the number of content
/// documents before its first one.
fn table_call(block: &Block) -> Option<(&Call, usize)> {
    match &block.kind {
        BlockKind::Table(t) => Some((t, 0)),
        BlockKind::Figure(f) => f.parts.iter().enumerate().find_map(|(i, p)| match p {
            CallPart::Arg(Arg {
                value: ArgValue::Call(c),
                ..
            }) if c.callee == "table" => Some((c, crate::table::holes_before(&f.parts, i))),
            _ => None,
        }),
        _ => None,
    }
}

/// [`table_call`] for editing: the figure's argument holding the table is re-emitted.
fn table_call_mut(block: &mut Block) -> Option<(&mut Call, usize)> {
    match &mut block.kind {
        BlockKind::Table(t) => Some((t, 0)),
        BlockKind::Figure(f) => {
            let i = f.parts.iter().position(|p| {
                matches!(p, CallPart::Arg(Arg { value: ArgValue::Call(c), .. }) if c.callee == "table")
            })?;
            let offset = crate::table::holes_before(&f.parts, i);
            match &mut f.parts[i] {
                CallPart::Arg(Arg {
                    value: ArgValue::Call(c),
                    src,
                    ..
                }) => {
                    *src = None;
                    Some((c, offset))
                }
                _ => None,
            }
        }
        _ => None,
    }
}

/// Flatten content documents `holes` (numbered as [`child_docs`] numbers them) of a block; an
/// empty one gets a line of its own to type into. Returns their shapes.
fn flatten_holes(
    block: &Block,
    path: &[usize],
    holes: &[usize],
    depth: usize,
    phantom: Option<&Phantom>,
    out: &mut Vec<Line>,
) -> Vec<HoleShape> {
    let docs = child_docs(block);
    let names = match &block.kind {
        BlockKind::Image(c)
        | BlockKind::Figure(c)
        | BlockKind::Table(c)
        | BlockKind::TemplateApply(c)
        | BlockKind::Container(c) => hole_names(c),
        _ => Vec::new(),
    };
    holes
        .iter()
        .map(|&h| {
            let before = out.len();
            let p = [path, &[h]].concat();
            if docs[h].blocks.is_empty() && !phantom.is_some_and(|ph| ph.parent == p) {
                out.push(Line {
                    key: 0,
                    kind: LineKind::Paragraph,
                    depth: depth + 1,
                    spans: Vec::new(),
                    len: 0,
                    target: Target::EmptyDoc(p),
                });
            } else {
                flatten_doc(docs[h], &p, depth + 1, phantom, 0, out);
            }
            HoleShape {
                name: names.get(h).cloned().flatten(),
                lines: out.len() - before,
            }
        })
        .collect()
}

/// The name of the argument each content document of a call is (or is inside of), in
/// [`child_docs`] order.
fn hole_names(c: &Call) -> Vec<Option<String>> {
    fn walk(c: &Call, outer: Option<&String>, out: &mut Vec<Option<String>>) {
        for a in c.args() {
            let name = a.name.as_ref().or(outer);
            match &a.value {
                ArgValue::Content(_) => out.push(name.cloned()),
                ArgValue::Call(inner) => walk(inner, name, out),
                ArgValue::Code(_) => {}
            }
        }
    }
    let mut out = Vec::new();
    walk(c, None, &mut out);
    out
}

/// The value of a Typst string literal (`"a\nb"`); None if `s` is anything else.
pub fn parse_string(s: &str) -> Option<String> {
    let inner = s.trim().strip_prefix('"')?.strip_suffix('"')?;
    let mut out = String::new();
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => return None, // two strings, or more code
            '\\' => out.push(match chars.next()? {
                'n' => '\n',
                'r' => '\r',
                't' => '\t',
                '\\' => '\\',
                '"' => '"',
                'u' => {
                    let hex: String = chars.by_ref().skip(1).take_while(|c| *c != '}').collect();
                    char::from_u32(u32::from_str_radix(&hex, 16).ok()?)?
                }
                _ => return None,
            }),
            c => out.push(c),
        }
    }
    Some(out)
}

/// A Typst string literal of `s`.
pub fn quote_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}
