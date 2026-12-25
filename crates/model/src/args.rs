//! The code arguments a container shows: those that make content (a call, a variable, an image,
//! rows from an array), in their place among its content holes. Settings (named arguments, and
//! positional ones such as `26pt`, `right` or `rgb("#333")`) stay out of the view.

use typst_syntax::{SyntaxKind, SyntaxNode, parse_code};

use crate::editor::{ColumnWidth, column_items, column_width, parse_string};
use crate::model::{Arg, ArgValue, Call, CallPart};

/// A code argument of a container, as the visual editor shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodeArg {
    /// Its place among the container's content holes: before the hole with this index (the
    /// number of holes: after them all).
    pub before: usize,
    /// The argument's code (without a `#`); for a spread (`..items.map(..)`), the code after
    /// the `..`.
    pub source: String,
    pub kind: CodeArgKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CodeArgKind {
    /// Code that makes content: a call, a variable, a string.
    Code,
    /// `image("path", ..)`: the image's path.
    Image(String),
    /// `..items.map(..)`: content from the array `from` (its leading name, if the code starts
    /// with one); `rows`: in a table or a grid, whose cells it makes.
    Each { from: Option<String>, rows: bool },
    /// A table's (or a grid's) header made by code, `table.header(..)`.
    Header,
    /// Its footer, `table.footer(..)`.
    Footer,
}

/// How a container lays out its content when a grid is in it: its holes and code arguments in
/// order, with each `grid(..)` or `table(..)` (with more than one column) as cells in columns.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Piece {
    /// A content hole (its index in depth-first source order).
    Hole(usize),
    /// A code argument (its index among the container's visible code arguments).
    Arg(usize),
    Grid(LayoutGrid),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LayoutGrid {
    /// Each column's width, as the call's `columns` gives it.
    pub widths: Vec<ColumnWidth>,
    /// A table (rules between its cells), not a grid.
    pub table: bool,
    pub cells: Vec<LayoutCell>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LayoutCell {
    pub pieces: Vec<Piece>,
    /// How many columns it spans; 0: a whole row (rows made by code, a named argument).
    pub colspan: usize,
    /// In a header (`table.header(..)`).
    pub header: bool,
}

/// The code arguments `call` shows, in source order. Named arguments are settings; so are the
/// positional ones that only configure (see [`is_setting`]). A nested call with content is
/// looked into: its own code arguments show in their place.
pub fn code_args(call: &Call) -> Vec<CodeArg> {
    layout(call).0
}

/// The code arguments `call` shows (as [`code_args`]), and how its content is laid out: its
/// pieces in order.
pub fn layout(call: &Call) -> (Vec<CodeArg>, Vec<Piece>) {
    let mut walk = Walk::default();
    let pieces = walk.call(call);
    (walk.args, pieces)
}

#[derive(Default)]
struct Walk {
    holes: usize,
    args: Vec<CodeArg>,
}

impl Walk {
    fn hole(&mut self) -> Piece {
        self.holes += 1;
        Piece::Hole(self.holes - 1)
    }

    fn code(&mut self, source: &str, kind: CodeArgKind) -> Piece {
        self.args.push(CodeArg {
            before: self.holes,
            source: source.to_owned(),
            kind,
        });
        Piece::Arg(self.args.len() - 1)
    }

    /// The pieces of a call's arguments; a grid's, as one grid piece.
    fn call(&mut self, c: &Call) -> Vec<Piece> {
        let grid = matches!(c.callee.as_str(), "table" | "grid");
        let mut cells = Vec::new();
        for a in c.args() {
            cells.extend(self.arg(a, grid));
        }
        match grid.then(|| columns(c)).flatten() {
            Some(widths) if widths.len() > 1 => vec![Piece::Grid(LayoutGrid {
                widths,
                table: c.callee == "table",
                cells,
            })],
            _ => cells.into_iter().flat_map(|c| c.pieces).collect(),
        }
    }

    /// The cells an argument makes (in a grid; elsewhere only their pieces count).
    fn arg(&mut self, a: &Arg, grid: bool) -> Vec<LayoutCell> {
        let one = |pieces: Vec<Piece>, colspan: usize| {
            if pieces.is_empty() {
                Vec::new()
            } else {
                vec![LayoutCell {
                    pieces,
                    colspan,
                    header: false,
                }]
            }
        };
        if a.name.is_some() {
            // A setting, or a named content argument: its content in a row of its own.
            let pieces = match &a.value {
                ArgValue::Content(_) => vec![self.hole()],
                ArgValue::Call(c) => self.call(c),
                ArgValue::Code(_) => Vec::new(),
            };
            return one(pieces, 0);
        }
        match &a.value {
            ArgValue::Content(_) => {
                let hole = self.hole();
                one(vec![hole], 1)
            }
            ArgValue::Call(c) if content_count(c) > 0 => match c.callee.as_str() {
                "table.header" | "grid.header" | "table.footer" | "grid.footer" => {
                    let header = c.callee.ends_with("header");
                    let mut cells = Vec::new();
                    for a in c.args() {
                        for mut cell in self.arg(a, true) {
                            cell.header = header;
                            cells.push(cell);
                        }
                    }
                    cells
                }
                "table.cell" | "grid.cell" => {
                    let colspan = c
                        .args()
                        .find(|a| a.name.as_deref() == Some("colspan"))
                        .and_then(|a| match &a.value {
                            ArgValue::Code(s) => s.trim().parse().ok(),
                            _ => None,
                        })
                        .unwrap_or(1usize);
                    let pieces = self.call(c);
                    one(pieces, colspan.max(1))
                }
                _ => {
                    let pieces = self.call(c);
                    one(pieces, 1)
                }
            },
            ArgValue::Call(c) => {
                let kind = match c.callee.as_str() {
                    "image" => CodeArgKind::Image(
                        c.args()
                            .find(|a| a.name.is_none())
                            .and_then(|a| match &a.value {
                                ArgValue::Code(s) => parse_string(s),
                                _ => None,
                            })
                            .unwrap_or_default(),
                    ),
                    "table.hline" | "table.vline" | "grid.hline" | "grid.vline" => {
                        return Vec::new();
                    }
                    "table.header" | "grid.header" => CodeArgKind::Header,
                    "table.footer" | "grid.footer" => CodeArgKind::Footer,
                    _ => CodeArgKind::Code,
                };
                let row = matches!(kind, CodeArgKind::Header | CodeArgKind::Footer);
                let header = kind == CodeArgKind::Header;
                let piece = self.code(&source_of(c), kind);
                let mut cells = one(vec![piece], if row { 0 } else { 1 });
                cells.iter_mut().for_each(|cell| cell.header = header);
                cells
            }
            ArgValue::Code(code) => match code.strip_prefix("..") {
                Some(rest) => {
                    let rest = rest.trim();
                    let from = leading_name(rest);
                    let piece = self.code(rest, CodeArgKind::Each { from, rows: grid });
                    one(vec![piece], 0)
                }
                None if is_setting(code) => Vec::new(),
                None => {
                    let piece = self.code(code.trim(), CodeArgKind::Code);
                    one(vec![piece], 1)
                }
            },
        }
    }
}

/// A grid's column widths, from its `columns` (None if it has none, or they are computed).
fn columns(c: &Call) -> Option<Vec<ColumnWidth>> {
    let a = c.args().find(|a| a.name.as_deref() == Some("columns"))?;
    let ArgValue::Code(s) = &a.value else {
        return None;
    };
    Some(column_items(s)?.iter().map(|w| column_width(w)).collect())
}

/// How many content holes a call holds (as [`crate::edit::child_docs`] counts them).
fn content_count(c: &Call) -> usize {
    c.args()
        .map(|a| match &a.value {
            ArgValue::Content(_) => 1,
            ArgValue::Call(c) => content_count(c),
            ArgValue::Code(_) => 0,
        })
        .sum()
}

/// A call's source, from its skeleton (it has no content holes).
fn source_of(c: &Call) -> String {
    fn push(c: &Call, out: &mut String) {
        for p in &c.parts {
            match p {
                CallPart::Verbatim(v) => out.push_str(v),
                CallPart::Arg(a) => {
                    if let Some(n) = &a.name {
                        out.push_str(n);
                        out.push_str(": ");
                    }
                    match &a.value {
                        ArgValue::Content(_) => out.push_str("[…]"),
                        ArgValue::Call(c) => push(c, out),
                        ArgValue::Code(code) => out.push_str(code),
                    }
                }
            }
        }
    }
    let mut out = String::new();
    push(c, &mut out);
    out.trim().to_owned()
}

/// The name an expression starts with, if it is a plain variable (`items` of
/// `items.enumerate().map(..)`), not a call.
fn leading_name(code: &str) -> Option<String> {
    let end = code
        .find(|c: char| !(c.is_alphanumeric() || c == '_' || c == '-'))
        .unwrap_or(code.len());
    let name = &code[..end];
    let first = name.chars().next()?;
    let called = code[end..].starts_with('(');
    (!called && (first.is_alphabetic() || first == '_')).then(|| name.to_owned())
}

/// Names that configure: alignments, directions and colors.
const SETTING_NAMES: &[&str] = &[
    "left", "right", "center", "top", "bottom", "horizon", "start", "end", "ltr", "rtl", "ttb",
    "btt", "black", "gray", "silver", "white", "navy", "blue", "aqua", "teal", "eastern", "purple",
    "fuchsia", "maroon", "red", "orange", "yellow", "olive", "green", "lime",
];

/// Calls that make a setting (a color, a stroke, a gradient), not content.
const SETTING_CALLS: &[&str] = &["rgb", "luma", "cmyk", "oklab", "oklch", "stroke"];

/// Whether `code` only configures (a length, an alignment, a color, a number, `none`, ...), so
/// a container does not show it.
pub fn is_setting(code: &str) -> bool {
    let root = parse_code(code.trim());
    if root.diagnosis().errors {
        return false;
    }
    let mut exprs = root.children().filter(|c| !c.kind().is_trivia());
    match (exprs.next(), exprs.next()) {
        (Some(e), None) => setting(e),
        _ => false,
    }
}

fn setting(n: &SyntaxNode) -> bool {
    use SyntaxKind as K;
    match n.kind() {
        K::Int | K::Float | K::Numeric | K::Bool | K::None | K::Auto => true,
        K::Ident => SETTING_NAMES.contains(&n.leaf_text().as_str()),
        K::FieldAccess => {
            let text = n.full_text();
            text.starts_with("color.") || text.starts_with("gradient.")
        }
        K::FuncCall => {
            let callee = n
                .children()
                .next()
                .map(|c| c.full_text())
                .unwrap_or_default();
            SETTING_CALLS.contains(&callee.as_str())
                || callee.starts_with("color.")
                || callee.starts_with("gradient.")
        }
        // Made of settings: `left + horizon`, `2pt + red`, `(1fr, auto)`, `(x: 0pt, y: 3pt)`.
        K::Binary | K::Unary | K::Parenthesized | K::Array | K::Dict | K::Named => n
            .children()
            .filter(|c| is_value(c.kind()))
            .skip(usize::from(n.kind() == K::Named))
            .all(setting),
        _ => false,
    }
}

/// Whether a child of a compound expression is an operand (not an operator or punctuation).
fn is_value(k: SyntaxKind) -> bool {
    use SyntaxKind as K;
    matches!(
        k,
        K::Int
            | K::Float
            | K::Numeric
            | K::Bool
            | K::None
            | K::Auto
            | K::Str
            | K::Ident
            | K::FieldAccess
            | K::FuncCall
            | K::Binary
            | K::Unary
            | K::Parenthesized
            | K::Array
            | K::Dict
            | K::Named
            | K::Closure
            | K::ContentBlock
            | K::CodeBlock
    )
}
