//! Literal data in code (`("a", "b")`, `((name: "A", email: "a@b"),)`), read as a tree and
//! edited in place in its source: a literal set, a row added, renamed or removed. The rest of the
//! source (layout, comments, other items) stays as it is.

use std::ops::Range;

use time::Date;
use typst_syntax::ast::{self, AstNode};
use typst_syntax::{LinkedNode, SyntaxKind, SyntaxNode};

use crate::editor::quote_string;

/// A value as the form shows it.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Str(String),
    Bool(bool),
    Int(i64),
    Float(f64),
    Date(Date),
    Array(Vec<Value>),
    /// String keys, in order.
    Dict(Vec<(String, Value)>),
    /// Anything else (lengths, content, calls, spreads): its source.
    Other(String),
}

/// One step down into a value.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Step {
    Index(usize),
    Key(String),
}

/// An edit of the value at a path.
#[derive(Clone, Debug, PartialEq)]
pub enum ValueEdit {
    /// Replace the value at the path with a string.
    SetStr(Vec<Step>, String),
    /// Replace the value at the path with a boolean.
    SetBool(Vec<Step>, bool),
    SetInt(Vec<Step>, i64),
    SetFloat(Vec<Step>, f64),
    /// Edit a literal datetime, or supply the missing date in a date array.
    SetDate(Vec<Step>, Date),
    /// Append a key and a literal scalar to a dictionary.
    AddKey(Vec<Step>, String, Value),
    /// Rename the dictionary entry at the path.
    Rename(Vec<Step>, String),
    /// Add an item to the array at the path, shaped like its last item, with empty strings.
    Push(Vec<Step>),
    /// Remove the array item or dictionary entry at the path.
    Remove(Vec<Step>),
}

/// A parsed value with source ranges.
struct Node<'a> {
    value: Value,
    range: Range<usize>,
    syntax: LinkedNode<'a>,
    children: Vec<(Step, Node<'a>)>,
    /// An array: whether a comma follows the last item.
    trailing_comma: bool,
}

/// Read a value from its source.
pub fn parse(src: &str) -> Value {
    parse_node(&typst_syntax::parse_code(src))
        .map_or_else(|| Value::Other(src.trim().to_owned()), |n| n.value)
}

/// The byte range of a nested value, relative to the argument's source.
pub(crate) fn range_at(src: &str, path: &[Step]) -> Option<Range<usize>> {
    Some(
        parse_node(&typst_syntax::parse_code(src))?
            .at(path)?
            .range
            .clone(),
    )
}

fn parse_node(root: &SyntaxNode) -> Option<Node<'_>> {
    if root.diagnosis().errors {
        return None;
    }
    let linked = LinkedNode::new(root);
    let mut exprs = linked
        .children()
        .filter(|c| c.cast::<ast::Expr>().is_some());
    let expr = exprs.next()?;
    if exprs.next().is_some() {
        return None;
    }
    Some(node(&expr))
}

fn dict_key(pair: &LinkedNode) -> Option<String> {
    match pair.cast::<ast::DictItem>()? {
        ast::DictItem::Named(n) => Some(n.name().get().to_string()),
        ast::DictItem::Keyed(k) => match k.key() {
            ast::Expr::Str(s) => Some(s.get().to_string()),
            _ => None,
        },
        ast::DictItem::Spread(_) => None,
    }
}

/// A literal, optionally signed. Never evaluate an expression or swallow a comment
/// between an operator and its operand.
fn number(n: &LinkedNode) -> Option<Value> {
    let (expr, negative) = match n.cast::<ast::Expr>()? {
        ast::Expr::Unary(u)
            if u.op() != ast::UnOp::Not
                && !n.children().any(|c| {
                    matches!(c.kind(), SyntaxKind::BlockComment | SyntaxKind::LineComment)
                }) =>
        {
            (u.expr(), u.op() == ast::UnOp::Neg)
        }
        e => (e, false),
    };
    match expr {
        ast::Expr::Int(i) => Some(Value::Int(if negative { -i.get() } else { i.get() })),
        ast::Expr::Float(f) if f.get().is_finite() => {
            Some(Value::Float(if negative { -f.get() } else { f.get() }))
        }
        _ => None,
    }
}

/// The calendar dates shared by Typst and an HTML date control.
pub fn parse_date(input: &str) -> Option<Date> {
    let format = time::macros::format_description!("[year]-[month]-[day]");
    let date = Date::parse(input, format).ok()?;
    ((1..=9999).contains(&date.year()) && date.to_string() == input).then_some(date)
}

/// Only a bare `datetime` with exactly three named integer literals. Keep their
/// token ranges so editing the date doesn't rewrite the surrounding call.
fn date_parts<'a>(n: &LinkedNode<'a>) -> Option<[LinkedNode<'a>; 3]> {
    let call = n.cast::<ast::FuncCall>()?;
    if !matches!(call.callee(), ast::Expr::Ident(id) if id.get() == "datetime") {
        return None;
    }
    let args = n.children().find(|c| c.kind() == SyntaxKind::Args)?;
    let mut parts = [None, None, None];
    for arg in args.children().filter(|c| c.cast::<ast::Arg>().is_some()) {
        let named = arg.cast::<ast::Named>()?;
        let i = match named.name().get().as_str() {
            "year" => 0,
            "month" => 1,
            "day" => 2,
            _ => return None,
        };
        let value = arg.children().next_back()?;
        if value.kind() != SyntaxKind::Int || parts[i].replace(value).is_some() {
            return None;
        }
    }
    let [year, month, day] = parts;
    Some([year?, month?, day?])
}

fn literal_date(n: &LinkedNode) -> Option<Date> {
    let [year, month, day] = date_parts(n)?;
    let year = year.leaf_text().parse().ok()?;
    let month = month.leaf_text().parse::<u8>().ok()?.try_into().ok()?;
    let day = day.leaf_text().parse().ok()?;
    (1..=9999).contains(&year).then_some(())?;
    Date::from_calendar_date(year, month, day).ok()
}

fn node<'a>(n: &LinkedNode<'a>) -> Node<'a> {
    let mut children = Vec::new();
    let mut trailing_comma = false;
    let value = match n.kind() {
        SyntaxKind::Str => match n.cast::<ast::Str>() {
            Some(s) => Value::Str(s.get().to_string()),
            None => other(n),
        },
        SyntaxKind::Bool => Value::Bool(n.get().full_text() == "true"),
        SyntaxKind::Int | SyntaxKind::Float | SyntaxKind::Unary => {
            number(n).unwrap_or_else(|| other(n))
        }
        SyntaxKind::FuncCall => literal_date(n).map(Value::Date).unwrap_or_else(|| other(n)),
        SyntaxKind::Array => {
            let mut items = Vec::new();
            let mut spread = false;
            for c in n.children() {
                match c.kind() {
                    SyntaxKind::Spread => spread = true,
                    SyntaxKind::Comma => trailing_comma = true,
                    _ if c.cast::<ast::Expr>().is_some() => {
                        trailing_comma = false;
                        let child = node(&c);
                        items.push(child.value.clone());
                        children.push((Step::Index(items.len() - 1), child));
                    }
                    _ => {}
                }
            }
            if spread {
                children.clear();
                other(n)
            } else {
                Value::Array(items)
            }
        }
        SyntaxKind::Dict => {
            let mut pairs = Vec::new();
            let mut plain = true;
            for c in n.children() {
                match c.kind() {
                    SyntaxKind::Named | SyntaxKind::Keyed => {
                        let value = c.children().rfind(|v| v.cast::<ast::Expr>().is_some());
                        match (dict_key(&c), value) {
                            (Some(key), Some(v)) => {
                                let child = node(&v);
                                pairs.push((key.clone(), child.value.clone()));
                                children.push((Step::Key(key), child));
                            }
                            _ => plain = false,
                        }
                    }
                    SyntaxKind::Spread => plain = false,
                    _ => {}
                }
            }
            if plain {
                Value::Dict(pairs)
            } else {
                children.clear();
                other(n)
            }
        }
        SyntaxKind::Parenthesized => {
            // `("a")` is a string; edits go to the inner expression.
            match n.children().find(|c| c.cast::<ast::Expr>().is_some()) {
                Some(inner) => return node(&inner),
                None => other(n),
            }
        }
        _ => other(n),
    };
    Node {
        value,
        range: n.range(),
        syntax: n.clone(),
        children,
        trailing_comma,
    }
}

fn other(n: &LinkedNode) -> Value {
    Value::Other(n.get().full_text().to_string())
}

impl<'a> Node<'a> {
    fn at(&self, path: &[Step]) -> Option<&Self> {
        match path.split_first() {
            None => Some(self),
            Some((step, rest)) => self
                .children
                .iter()
                .find(|(s, _)| s == step)
                .and_then(|(_, c)| c.at(rest)),
        }
    }

    fn entry_at(&self, path: &[Step]) -> Option<(&Self, LinkedNode<'a>)> {
        let (Step::Key(key), parent) = path.split_last()? else {
            return None;
        };
        let dict = self.at(parent)?;
        matches!(dict.value, Value::Dict(_)).then_some(())?;
        let pair = dict
            .syntax
            .children()
            .find(|c| dict_key(c).as_ref() == Some(key))?;
        Some((dict, pair))
    }
}

/// The source with the edit applied. None if the path does not name an editable value.
#[cfg(test)]
pub(crate) fn edit(src: &str, edit: &ValueEdit) -> Option<String> {
    edit_with_blanks(src, edit, &mut Vec::new())
}

/// Blank items for arrays emptied in one field. A nonempty array supplies its own example.
pub(crate) type Blanks = Vec<(Vec<Step>, String)>;

pub(crate) fn edit_with_blanks(src: &str, edit: &ValueEdit, blanks: &mut Blanks) -> Option<String> {
    let syntax = typst_syntax::parse_code(src);
    let root = parse_node(&syntax)?;
    let mut out = src.to_owned();
    match edit {
        ValueEdit::SetStr(path, s) => {
            let n = root.at(path)?;
            matches!(n.value, Value::Str(_)).then_some(())?;
            out.replace_range(n.range.clone(), &quote_string(s));
        }
        ValueEdit::SetBool(path, b) => {
            let n = root.at(path)?;
            matches!(n.value, Value::Bool(_)).then_some(())?;
            out.replace_range(n.range.clone(), if *b { "true" } else { "false" });
        }
        ValueEdit::SetInt(path, i) => {
            let n = root.at(path)?;
            // In Typst the magnitude of i64::MIN already parses as a float.
            (matches!(n.value, Value::Int(_)) && *i != i64::MIN).then_some(())?;
            out.replace_range(n.range.clone(), &i.to_string());
        }
        ValueEdit::SetFloat(path, f) => {
            let n = root.at(path)?;
            (matches!(n.value, Value::Float(_)) && f.is_finite()).then_some(())?;
            // Debug keeps the decimal point even for whole-valued floats.
            out.replace_range(n.range.clone(), &format!("{f:?}"));
        }
        ValueEdit::SetDate(path, date) => {
            let n = root.at(path)?;
            (1..=9999).contains(&date.year()).then_some(())?;
            let (year, month, day) = date.to_calendar_date();
            let month = u8::from(month);
            match &n.value {
                Value::Date(_) => {
                    let [y, m, d] = date_parts(&n.syntax)?;
                    let mut parts = [(y, year), (m, month.into()), (d, day.into())];
                    parts.sort_by_key(|(part, _)| part.offset());
                    for (part, value) in parts.into_iter().rev() {
                        let text = part.leaf_text();
                        let width = if text.starts_with('0') { text.len() } else { 0 };
                        out.replace_range(part.range(), &format!("{value:0width$}"));
                    }
                }
                Value::Array(items) => {
                    let literal = format!("datetime(year: {year}, month: {month}, day: {day})");
                    match items.as_slice() {
                        [] => out.insert_str(n.range.start + 1, &format!("{literal},")),
                        [Value::Str(_)] => append_entry(&mut out, n, &literal)?,
                        // Older forms could have appended a blank string instead.
                        [Value::Str(a), Value::Str(b)] if a.is_empty() || b.is_empty() => {
                            let blank = usize::from(b.is_empty());
                            out.replace_range(n.children[blank].1.range.clone(), &literal);
                        }
                        _ => return None,
                    }
                }
                _ => return None,
            }
        }
        ValueEdit::AddKey(path, key, value) => {
            let dict = root.at(path)?;
            matches!(dict.value, Value::Dict(_)).then_some(())?;
            let literal = match value {
                Value::Str(s) => quote_string(s),
                Value::Bool(b) => b.to_string(),
                Value::Int(i) if *i != i64::MIN => i.to_string(),
                Value::Float(f) if f.is_finite() => format!("{f:?}"),
                _ => return None,
            };
            append_entry(&mut out, dict, &format!("{}: {literal}", quote_string(key)))?;
        }
        ValueEdit::Rename(path, new) => {
            let (_, pair) = root.entry_at(path)?;
            let key = pair.children().next()?;
            // Keep the author's key style where possible, quoting spaces, keywords, etc.
            let replacement = if key.kind() == SyntaxKind::Ident
                && typst_syntax::is_ident(new)
                && typst_syntax::parse_code(new)
                    .children()
                    .any(|c| c.kind() == SyntaxKind::Ident)
            {
                new.clone()
            } else {
                quote_string(new)
            };
            out.replace_range(key.range(), &replacement);
            for (p, _) in blanks.iter_mut().filter(|(p, _)| p.starts_with(path)) {
                p[path.len() - 1] = Step::Key(new.clone());
            }
        }
        ValueEdit::Remove(path) if matches!(path.last(), Some(Step::Key(_))) => {
            let (dict, pair) = root.entry_at(path)?;
            remove_entry(&mut out, dict, &pair)?;
            blanks.retain(|(p, _)| !p.starts_with(path));
        }
        ValueEdit::Push(path) => {
            let n = root.at(path)?;
            let Value::Array(items) = &n.value else {
                return None;
            };
            let close = n.range.end - 1;
            match n.children.last() {
                None => {
                    let item = blanks
                        .iter()
                        .position(|(p, _)| p == path)
                        .map(|i| blanks.swap_remove(i).1)
                        .unwrap_or_else(|| "\"\"".into());
                    out.replace_range(n.range.start + 1..close, &format!("{item},"));
                }
                Some((_, last)) => {
                    let item = blank(&src[last.range.clone()])?;
                    let multiline = src[n.range.clone()].contains('\n');
                    let after = last.range.end;
                    if multiline {
                        let indent = indent_at(src, last.range.start);
                        if n.trailing_comma {
                            let comma = after + src[after..close].find(',')? + 1;
                            out.insert_str(comma, &format!("\n{indent}{item},"));
                        } else {
                            out.insert_str(after, &format!(",\n{indent}{item}"));
                        }
                    } else if n.trailing_comma && items.len() > 1 {
                        let comma = after + src[after..close].find(',')? + 1;
                        out.insert_str(comma, &format!(" {item},"));
                    } else {
                        // `(a,)`: the comma after the one item stays where it is.
                        let at = if n.trailing_comma {
                            after + src[after..close].find(',')? + 1
                        } else {
                            after
                        };
                        let sep = if n.trailing_comma { " " } else { ", " };
                        out.insert_str(at, &format!("{sep}{item}"));
                    }
                }
            }
        }
        ValueEdit::Remove(path) => {
            let (last, parent_path) = path.split_last()?;
            let parent = root.at(parent_path)?;
            let Step::Index(i) = last else {
                return None;
            };
            let Value::Array(items) = &parent.value else {
                return None;
            };
            let item = &parent.children.get(*i)?.1;
            // Forget lists inside the removed item and follow later siblings as they shift.
            blanks.retain_mut(|(p, _)| {
                if p.starts_with(parent_path)
                    && let Some(Step::Index(j)) = p.get_mut(parent_path.len())
                {
                    if *j == *i {
                        return false;
                    }
                    if *j > *i {
                        *j -= 1;
                    }
                }
                true
            });
            let close = parent.range.end - 1;
            let before = out.len();
            if items.len() == 1 {
                blanks.push((parent_path.to_vec(), blank(&src[item.range.clone()])?));
                out.replace_range(parent.range.start + 1..close, "");
            } else if *i + 1 < items.len() {
                // Through the start of the next item (keeping a line break before it).
                let next = &parent.children[i + 1].1;
                let gap = &src[item.range.end..next.range.start];
                let line_start = src[..item.range.start].rfind('\n').map_or(0, |n| n + 1);
                if gap.contains('\n') && src[line_start..item.range.start].trim().is_empty() {
                    let next_line = src[..next.range.start].rfind('\n').map_or(0, |n| n + 1);
                    out.replace_range(line_start..next_line, "");
                } else {
                    out.replace_range(item.range.start..next.range.start, "");
                }
            } else {
                // The last item: from the end of the one before it.
                let prev = &parent.children[i - 1].1;
                let end = if parent.trailing_comma {
                    item.range.end + src[item.range.end..close].find(',')? + 1
                } else {
                    item.range.end
                };
                let start = if parent.trailing_comma {
                    prev.range.end + src[prev.range.end..item.range.start].find(',')? + 1
                } else {
                    prev.range.end
                };
                out.replace_range(start..end, "");
            }
            // One item left needs a comma to stay an array: `(a,)`.
            if items.len() == 2 && !parent.trailing_comma {
                let other = &parent.children[1 - i].1;
                let end = if *i == 0 {
                    other.range.end - (before - out.len())
                } else {
                    other.range.end
                };
                out.insert(end, ',');
            }
        }
    }
    // The result must still parse to a value.
    parse_node(&typst_syntax::parse_code(&out)).map(|_| out)
}

fn append_entry(out: &mut String, container: &Node, entry: &str) -> Option<()> {
    let mut parts = container
        .syntax
        .children()
        .rev()
        .filter(|c| !c.kind().is_trivia());
    parts.next()?; // closing parenthesis
    let end = parts.next()?;
    if end.kind() == SyntaxKind::Colon {
        out.replace_range(end.range(), entry);
        return Some(());
    }
    let trailing = end.kind() == SyntaxKind::Comma;
    let last = if trailing { parts.next()? } else { end };
    let close = container.range.end - 1;
    // Insert after any comment on the previous row, before the closing line's whitespace.
    let at = out[..close].trim_end().len();
    let gap = if out[container.range.clone()].contains('\n') {
        format!("\n{}", indent_at(out, last.range().start))
    } else {
        " ".into()
    };
    let comma = if trailing { "," } else { "" };
    out.insert_str(at, &format!("{gap}{entry}{comma}"));
    if !trailing {
        out.insert(last.range().end, ',');
    }
    Some(())
}

fn remove_entry(out: &mut String, dict: &Node, pair: &LinkedNode) -> Option<()> {
    let before = pair.prev_sibling()?;
    let after = pair.next_sibling()?;
    // Keep a colon when removing the only pair: `(:)` is a dictionary, `()` is an array.
    let keep_colon = dict.children.len() == 1 && before.kind() != SyntaxKind::Colon;
    let mut cuts: Vec<_> = pair
        .children()
        .filter(|c| !c.kind().is_trivia())
        .map(|c| {
            let r = c.range();
            if keep_colon && c.kind() == SyntaxKind::Colon {
                r.end..r.end
            } else {
                r
            }
        })
        .collect();
    if after.kind() == SyntaxKind::Comma {
        cuts.push(after.range());
        if after.next_sibling_kind() != Some(SyntaxKind::RightParen) {
            let next = after.next_sibling()?.range().start;
            cuts.push(next..next);
        } else if !keep_colon && out[after.range().end..dict.range.end].contains('\n') {
            let prev = out[..pair.range().start].trim_end().len();
            cuts.insert(0, prev..prev);
        } else if !keep_colon {
            let prev = before.range().end;
            cuts.insert(0, prev..prev);
        }
    } else if before.kind() == SyntaxKind::Comma {
        cuts.insert(0, before.range());
    }
    // Delete whitespace between adjacent tokens, but no comments, including around the
    // colon and comma. Work backwards so all offsets refer to the original source.
    let mut end = cuts.last()?.end;
    for cut in cuts.into_iter().rev() {
        let to = if out[cut.end..end].trim().is_empty() {
            end
        } else {
            cut.end
        };
        out.replace_range(cut.start..to, "");
        end = cut.start;
    }
    Some(())
}

/// Read the syntax rather than the form value so keys keep their spelling and escapes.
fn blank(src: &str) -> Option<String> {
    let root = typst_syntax::parse_code(src);
    Some(blank_expr(root.children().find_map(|c| c.cast())?))
}

fn blank_expr(expr: ast::Expr) -> String {
    use ast::{DictItem, Expr};
    match expr {
        Expr::Str(_) => "\"\"".into(),
        Expr::Bool(_) => "false".into(),
        Expr::Array(_) => "()".into(),
        Expr::ContentBlock(_) => "[]".into(),
        Expr::Parenthesized(p) => blank_expr(p.expr()),
        Expr::Dict(dict) => {
            let fields: Vec<_> = dict
                .items()
                .map(|item| {
                    let (key, value) = match item {
                        DictItem::Named(n) => (n.name().to_untyped(), n.expr()),
                        DictItem::Keyed(k) => (k.key().to_untyped(), k.expr()),
                        DictItem::Spread(s) => return s.to_untyped().full_text().to_string(),
                    };
                    format!("{}: {}", key.full_text(), blank_expr(value))
                })
                .collect();
            if fields.is_empty() {
                "(:)".into()
            } else {
                format!("({})", fields.join(", "))
            }
        }
        _ => expr.to_untyped().full_text().to_string(),
    }
}

fn indent_at(text: &str, at: usize) -> String {
    let line_start = text[..at].rfind('\n').map_or(0, |n| n + 1);
    text[line_start..]
        .chars()
        .take_while(|c| *c == ' ' || *c == '\t')
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use Step::*;

    fn s(v: &str) -> Value {
        Value::Str(v.into())
    }

    #[test]
    fn parses_data() {
        assert_eq!(parse("(\"a\", \"b\")"), Value::Array(vec![s("a"), s("b")]));
        assert_eq!(parse("(\"a\",)"), Value::Array(vec![s("a")]));
        assert_eq!(parse("(\"a\")"), s("a"));
        assert_eq!(
            parse("((name: \"A\", email: \"a@b\"),)"),
            Value::Array(vec![Value::Dict(vec![
                ("name".into(), s("A")),
                ("email".into(), s("a@b"))
            ])])
        );
        assert_eq!(parse("(..xs, \"a\")"), Value::Other("(..xs, \"a\")".into()));
        assert_eq!(parse("1cm"), Value::Other("1cm".into()));
    }

    #[test]
    fn dates_must_be_calendar_literals() {
        for invalid in ["", "0000-01-01", "2026-02-29", "2026-13-01", "2026-04-31"] {
            assert_eq!(parse_date(invalid), None);
        }
        let set = ValueEdit::SetDate(vec![], parse_date("2028-02-29").unwrap());
        for src in [
            "datetime.today()",
            "other.datetime(year: 2026, month: 9, day: 1)",
            "datetime(year: 2025 + 1, month: 9, day: 1)",
            "datetime(year: 2026, month: m, day: 1)",
            "datetime(year: 2026, month: 2, day: 29)",
            "datetime(year: 2026, month: 9, day: 1, ..args)",
            "datetime(year: 2026, month: 9, day: 1, hour: 10, minute: 0, second: 0)",
            "datetime(year: 2026, month: 9)",
        ] {
            assert_eq!(parse(src), Value::Other(src.into()));
            assert_eq!(edit(src, &set), None);
        }
    }

    #[test]
    fn restore_a_date_without_rewriting_the_format() {
        let set = ValueEdit::SetDate(vec![], parse_date("2028-02-29").unwrap());
        let date = "datetime(year: 2028, month: 2, day: 29)";
        assert_eq!(edit("()", &set).unwrap(), format!("({date},)"));
        let src = "(\n  \"[day] [month repr:long] [year]\", // retain, too\n)";
        assert_eq!(
            edit(src, &set).unwrap(),
            src.replace("\n)", &format!("\n  {date},\n)"))
        );
        for src in [r#"("[year]", /* keep */ "")"#, r#"("", "[year]")"#] {
            assert_eq!(edit(src, &set).unwrap(), src.replace("\"\"", date));
        }
        assert_eq!(edit(r#"(datetime.today(), "[year]")"#, &set), None);
    }

    #[test]
    fn dictionary_keys_and_numbers_are_literal_and_local() {
        use ValueEdit::*;
        let src = r#"(
  name: "Ann", // leave this
  "VAT \"A\" \\ \u{20ac}" /* , */ : ( -1.5e1 ), // price
  due: 14, "cost": total(2), size: 2pt,
)"#;
        let key = Key("VAT \"A\" \\ €".into());
        assert_eq!(
            parse(src),
            Value::Dict(vec![
                ("name".into(), s("Ann")),
                ("VAT \"A\" \\ €".into(), Value::Float(-15.0)),
                ("due".into(), Value::Int(14)),
                ("cost".into(), Value::Other("total(2)".into())),
                ("size".into(), Value::Other("2pt".into())),
            ])
        );
        assert_eq!(
            edit(src, &SetFloat(vec![key.clone()], 42.0)),
            Some(src.replace("-1.5e1", "42.0"))
        );
        assert_eq!(
            edit(src, &SetInt(vec![Key("due".into())], -12)),
            Some(src.replace("14", "-12"))
        );
        assert_eq!(
            edit(src, &Rename(vec![key.clone()], "A \"B\" \\".into())),
            Some(src.replace(r#""VAT \"A\" \\ \u{20ac}""#, r#""A \"B\" \\""#)),
        );
        assert_eq!(edit(src, &Rename(vec![key.clone()], "due".into())), None);
        assert_eq!(edit(src, &AddKey(vec![], "name".into(), s(""))), None);
        assert_eq!(edit(src, &SetInt(vec![key.clone()], 1)), None);
        assert_eq!(edit(src, &SetFloat(vec![key], f64::NAN)), None);
        assert_eq!(edit(src, &SetInt(vec![Key("cost".into())], 1)), None);
        assert_eq!(edit(src, &SetInt(vec![Key("size".into())], 1)), None);
        assert_eq!(
            edit("(foo(): 1)", &SetInt(vec![Key("foo".into())], 2)),
            None
        );
        assert_eq!(
            edit("(a: 1)", &Rename(vec![Key("a".into())], "if".into())).unwrap(),
            r#"("if": 1)"#
        );
    }

    #[test]
    fn add_and_remove_keep_dictionary_order_comments_and_shape() {
        use ValueEdit::*;
        let add = AddKey(vec![], "New \"item\"".into(), Value::Int(0));
        let remove = Remove(vec![Key("New \"item\"".into())]);
        for src in [
            "(:)",
            "(a: 1)",
            "(a: 1, b: (2),)",
            "(\n  a: 1, // old, price\n)",
        ] {
            let added = edit(src, &add).unwrap();
            assert!(added.contains(r#""New \"item\"": 0"#));
            assert_eq!(edit(&added, &remove).as_deref(), Some(src));
        }
        let src =
            "(\n  a: 1, // keep, this\n  b /* key */ : /* v */ 2 /* , */, // and this\n  c: 3,\n)";
        let out = edit(src, &Remove(vec![Key("b".into())])).unwrap();
        assert_eq!(
            out,
            "(\n  a: 1, // keep, this\n   /* key */  /* v */  /* , */ // and this\n  c: 3,\n)"
        );
        assert_eq!(parse(&out), parse("(a: 1, c: 3)"));
        assert_eq!(
            edit("(a: 1, b: 2)", &Remove(vec![Key("a".into())])).unwrap(),
            "(b: 2)"
        );
        assert_eq!(
            edit("(a: 1,)", &Remove(vec![Key("a".into())])).unwrap(),
            "(:)"
        );
    }

    #[test]
    fn edits_in_place() {
        let src = "(\"a\", /* b */ \"b\")";
        assert_eq!(
            edit(src, &ValueEdit::SetStr(vec![Index(1)], "B \"q\"".into())).unwrap(),
            "(\"a\", /* b */ \"B \\\"q\\\"\")"
        );
        assert_eq!(
            edit(src, &ValueEdit::Push(vec![])).unwrap(),
            "(\"a\", /* b */ \"b\", \"\")"
        );
        assert_eq!(
            edit(src, &ValueEdit::Remove(vec![Index(1)])).unwrap(),
            "(\"a\",)"
        );
        assert_eq!(
            edit(src, &ValueEdit::Remove(vec![Index(0)])).unwrap(),
            "(\"b\",)"
        );
        assert_eq!(
            edit("(\"a\",)", &ValueEdit::Push(vec![])).unwrap(),
            "(\"a\", \"\")"
        );
        assert_eq!(
            edit("(\"a\",)", &ValueEdit::Remove(vec![Index(0)])).unwrap(),
            "()"
        );
        assert_eq!(edit("()", &ValueEdit::Push(vec![])).unwrap(), "(\"\",)");
        assert_eq!(
            edit("(\"a\", \"b\",)", &ValueEdit::Push(vec![])).unwrap(),
            "(\"a\", \"b\", \"\",)"
        );
        assert_eq!(
            edit("(\"a\", \"b\", \"c\")", &ValueEdit::Remove(vec![Index(2)])).unwrap(),
            "(\"a\", \"b\")"
        );
        assert_eq!(edit("1cm", &ValueEdit::Push(vec![])), None);
    }

    #[test]
    fn records_in_lines() {
        let src = "(\n  (name: \"A\", mail: \"a@x\", corresponding: true, aff: [X]),\n  (name: \"B\", mail: \"b@x\", corresponding: false, aff: [Y]),\n)";
        assert_eq!(
            edit(src, &ValueEdit::Push(vec![])).unwrap(),
            "(\n  (name: \"A\", mail: \"a@x\", corresponding: true, aff: [X]),\n  (name: \"B\", mail: \"b@x\", corresponding: false, aff: [Y]),\n  (name: \"\", mail: \"\", corresponding: false, aff: []),\n)"
        );
        assert_eq!(
            edit(src, &ValueEdit::Remove(vec![Index(0)])).unwrap(),
            "(\n  (name: \"B\", mail: \"b@x\", corresponding: false, aff: [Y]),\n)"
        );
        assert_eq!(
            edit(src, &ValueEdit::Remove(vec![Index(1)])).unwrap(),
            "(\n  (name: \"A\", mail: \"a@x\", corresponding: true, aff: [X]),\n)"
        );
        assert_eq!(
            edit(
                src,
                &ValueEdit::SetStr(vec![Index(1), Key("mail".into())], "c@x".into())
            )
            .unwrap(),
            src.replace("b@x", "c@x")
        );
        assert_eq!(
            edit(
                src,
                &ValueEdit::SetBool(vec![Index(1), Key("corresponding".into())], true)
            )
            .unwrap(),
            src.replace("false", "true")
        );
        assert_eq!(
            edit(
                src,
                &ValueEdit::SetStr(vec![Index(1), Key("aff".into())], "c".into())
            ),
            None
        );
    }
}
