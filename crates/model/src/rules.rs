//! Reading and editing the named arguments of a set rule's source (`#set page(paper: "a4")`)
//! without touching the rest of it: spacing, comments and other arguments stay as they are.

use std::ops::Range;

use typst_syntax::{LinkedNode, SyntaxKind};

/// A parsed `set` rule.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SetRule {
    /// The target (`page`, `text`, `par`, `table.cell`, ..).
    pub func: String,
    /// Named arguments in order: name and value source.
    pub args: Vec<(String, String)>,
    /// A `set .. if ..` rule.
    pub conditional: bool,
}

struct Parsed {
    rule: SetRule,
    /// Per named argument: the whole argument's and the value's range.
    ranges: Vec<(Range<usize>, Range<usize>)>,
    /// The end of the last argument of any kind (named, positional, spread).
    last_end: Option<usize>,
    /// The ends of all arguments.
    ends: Vec<usize>,
    /// The `(` and `)` of the arguments.
    open: usize,
    close: usize,
}

/// Parse a set rule from its source (with or without the leading `#`).
pub(crate) fn parse_set(text: &str) -> Option<SetRule> {
    parse(text).map(|p| p.rule)
}

fn parse(text: &str) -> Option<Parsed> {
    let root = typst_syntax::parse(text);
    if root.diagnosis().errors {
        return None;
    }
    let linked = LinkedNode::new(&root);
    let rule = find(&linked, SyntaxKind::SetRule)?;
    let mut func = None;
    let mut args = None;
    let mut conditional = false;
    for c in rule.children() {
        match c.kind() {
            SyntaxKind::Ident | SyntaxKind::FieldAccess if func.is_none() => {
                func = Some(c.get().full_text().to_string());
            }
            SyntaxKind::Args => args = Some(c),
            SyntaxKind::If => conditional = true,
            _ => {}
        }
    }
    let func = func?;
    let args = args?;
    let mut named = Vec::new();
    let mut ranges = Vec::new();
    let mut last_end = None;
    let mut ends = Vec::new();
    let (mut open, mut close) = (None, None);
    for c in args.children() {
        match c.kind() {
            SyntaxKind::LeftParen if open.is_none() => open = Some(c.offset()),
            SyntaxKind::RightParen => close = Some(c.offset()),
            SyntaxKind::Named => {
                let name = c.children().find(|n| n.kind() == SyntaxKind::Ident)?;
                let value = c
                    .children()
                    .rfind(|n| n.get().cast::<typst_syntax::ast::Expr>().is_some())?;
                named.push((
                    name.get().full_text().to_string(),
                    value.get().full_text().to_string(),
                ));
                ranges.push((c.range(), value.range()));
                last_end = Some(c.range().end);
                ends.push(c.range().end);
            }
            SyntaxKind::Comma
            | SyntaxKind::Space
            | SyntaxKind::LineComment
            | SyntaxKind::BlockComment
            | SyntaxKind::LeftParen => {}
            _ if close.is_none() => {
                last_end = Some(c.range().end);
                ends.push(c.range().end);
            }
            _ => {}
        }
    }
    Some(Parsed {
        rule: SetRule {
            func,
            args: named,
            conditional,
        },
        ranges,
        last_end,
        ends,
        open: open?,
        close: close?,
    })
}

fn find<'a>(node: &LinkedNode<'a>, kind: SyntaxKind) -> Option<LinkedNode<'a>> {
    if node.kind() == kind {
        return Some(node.clone());
    }
    node.children().find_map(|c| find(&c, kind))
}

/// Whether `value` is a single Typst expression (what an argument's value may be).
pub(crate) fn is_expression(value: &str) -> bool {
    let root = typst_syntax::parse_code(value);
    !root.diagnosis().errors
        && root
            .children()
            .filter(|c| c.cast::<typst_syntax::ast::Expr>().is_some())
            .count()
            == 1
}

/// The rule's source with the argument `name` set to `value` (Typst source), or removed. None if
/// the text is not a set rule or the value is not an expression.
pub(crate) fn set_arg(text: &str, name: &str, value: Option<&str>) -> Option<String> {
    let p = parse(text)?;
    if value.is_some_and(|v| !is_expression(v)) {
        return None;
    }
    let existing = p.rule.args.iter().position(|(n, _)| n == name);
    let mut out = text.to_owned();
    match (existing, value) {
        (Some(i), Some(v)) => out.replace_range(p.ranges[i].1.clone(), v),
        (Some(i), None) => out.replace_range(removal(text, &p, i), ""),
        (None, None) => {}
        (None, Some(v)) => {
            let arg = format!("{name}: {v}");
            match p.last_end {
                None => out.replace_range(p.open + 1..p.close, &arg),
                Some(end) => {
                    let between = &text[end..p.close];
                    if text[p.open..p.close].contains('\n') {
                        let indent = indent_at(text, end);
                        match between.find(',') {
                            Some(comma) => {
                                out.insert_str(end + comma + 1, &format!("\n{indent}{arg},"))
                            }
                            None => out.insert_str(end, &format!(",\n{indent}{arg}")),
                        }
                    } else {
                        out.insert_str(end, &format!(", {arg}"));
                    }
                }
            }
        }
    }
    // The result must still be the same rule.
    let check = parse_set(&out)?;
    (check.func == p.rule.func).then_some(out)
}

/// The source to remove with argument `i`: through the separator after it, or, for the last
/// one, from the separator before it.
fn removal(text: &str, p: &Parsed, i: usize) -> Range<usize> {
    let r = p.ranges[i].0.clone();
    let after = &text[r.end..p.close];
    let is_last = p.last_end == Some(r.end);
    if !is_last {
        // Up to the next argument: the comma and the whitespace after it.
        let comma = after.find(',').map_or(0, |c| c + 1);
        let ws = after[comma..].len() - after[comma..].trim_start_matches([' ', '\t']).len();
        let mut end = r.end + comma + ws;
        // A whole line goes: also its line break.
        let line_start = text[..r.start].rfind('\n').map_or(0, |n| n + 1);
        if text[line_start..r.start].trim().is_empty() && text[end..].starts_with('\n') {
            return line_start..end + 1;
        }
        if text[end..].starts_with('\n') {
            end += 1;
        }
        return r.start..end;
    }
    // The last argument: from the end of the previous one (with its comma), or from `(`.
    let prev_end = p.ends.iter().copied().filter(|&e| e < r.start).max();
    let trailing_comma = after.find(',').map(|c| r.end + c + 1);
    let multiline = text[p.open..p.close].contains('\n');
    match prev_end {
        Some(e) if multiline => {
            // Keep the previous line's comma style: remove the whole line.
            let line_start = text[..r.start].rfind('\n').unwrap_or(e);
            let end = trailing_comma.unwrap_or(r.end);
            if trailing_comma.is_some() {
                line_start..end
            } else {
                let comma = text[e..r.start].find(',').map_or(e, |c| e + c);
                comma..end
            }
        }
        Some(e) => e..trailing_comma.unwrap_or(r.end),
        None => p.open + 1..p.close,
    }
}

fn indent_at(text: &str, at: usize) -> String {
    let line_start = text[..at].rfind('\n').map_or(0, |n| n + 1);
    text[line_start..]
        .chars()
        .take_while(|c| *c == ' ' || *c == '\t')
        .collect()
}

/// A page's four margins as written, each a Typst value (None: not given).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Margins {
    pub top: Option<String>,
    pub right: Option<String>,
    pub bottom: Option<String>,
    pub left: Option<String>,
}

impl Margins {
    /// Read `margin: 2cm`, `(x: .., y: ..)` or `(top: .., left: .., rest: ..)`. None for forms
    /// with no fixed sides (`inside`/`outside`) or that are not literal.
    pub fn parse(value: &str) -> Option<Self> {
        let value = value.trim();
        if !value.starts_with('(') {
            if value == "auto" {
                return Some(Self::default());
            }
            let v = Some(value.to_owned());
            return Some(Self {
                top: v.clone(),
                right: v.clone(),
                bottom: v.clone(),
                left: v,
            });
        }
        // (The dictionary parses as the arguments of a set rule.)
        if !value.ends_with(')') {
            return None;
        }
        let dict = parse_set(&format!("#set f{value}"))?;
        let mut m = Self::default();
        let get = |n: &str| {
            dict.args
                .iter()
                .find(|(k, _)| k == n)
                .map(|(_, v)| v.clone())
        };
        if get("inside").is_some() || get("outside").is_some() {
            return None;
        }
        let rest = get("rest");
        let x = get("x").or(rest.clone());
        let y = get("y").or(rest);
        m.top = get("top").or(y.clone());
        m.bottom = get("bottom").or(y);
        m.left = get("left").or(x.clone());
        m.right = get("right").or(x);
        Some(m)
    }

    /// The source for these margins as an edit of `old`, the value written now: when that is a
    /// dictionary, only the keys for the sides that changed are replaced (or added), and the rest
    /// stays as written. Otherwise, or if that wouldn't give these margins, [`Self::source`].
    pub fn edit_of(&self, old: Option<&str>) -> Option<String> {
        old.and_then(|o| self.edit_dict(o.trim()))
            .or_else(|| self.source())
    }

    fn edit_dict(&self, old: &str) -> Option<String> {
        let was = Self::parse(old)?;
        if !old.starts_with('(') || old == "()" {
            return None;
        }
        const PREFIX: &str = "#set f";
        let mut rule = format!("{PREFIX}{old}");
        let keys = parse_set(&rule)?.args;
        for (name, now, before) in [
            ("top", &self.top, &was.top),
            ("right", &self.right, &was.right),
            ("bottom", &self.bottom, &was.bottom),
            ("left", &self.left, &was.left),
        ] {
            if now == before {
                continue;
            }
            // A side that goes unset can only go if nothing else gives it.
            let has_own = keys.iter().any(|(k, _)| k == name);
            if now.is_none() && !has_own {
                return None;
            }
            rule = set_arg(&rule, name, now.as_deref())?;
        }
        let out = rule.strip_prefix(PREFIX)?.to_owned();
        (Self::parse(&out).as_ref() == Some(self)).then_some(out)
    }

    /// The shortest form: one value, `(x:, y:)` or all sides. None if no side is given.
    pub fn source(&self) -> Option<String> {
        let sides = [&self.top, &self.right, &self.bottom, &self.left];
        if sides.iter().all(|s| s.is_none()) {
            return None;
        }
        if sides.iter().all(|s| *s == sides[0]) {
            return sides[0].clone();
        }
        let mut parts = Vec::new();
        // Three sides alike: `(left: 3cm, rest: 2cm)`.
        let rest = sides
            .iter()
            .find(|s| s.is_some() && sides.iter().filter(|t| t == s).count() == 3)
            .and_then(|s| (*s).clone());
        if let Some(rest) = rest.filter(|_| sides.iter().all(|s| s.is_some())) {
            for (n, v) in [
                ("top", &self.top),
                ("right", &self.right),
                ("bottom", &self.bottom),
                ("left", &self.left),
            ] {
                if v.as_ref() != Some(&rest) {
                    parts.push(format!("{n}: {}", v.clone().unwrap_or_default()));
                }
            }
            parts.push(format!("rest: {rest}"));
        } else if self.left == self.right && self.top == self.bottom {
            if let Some(x) = &self.left {
                parts.push(format!("x: {x}"));
            }
            if let Some(y) = &self.top {
                parts.push(format!("y: {y}"));
            }
        } else {
            for (n, v) in [
                ("top", &self.top),
                ("right", &self.right),
                ("bottom", &self.bottom),
                ("left", &self.left),
            ] {
                if let Some(v) = v {
                    parts.push(format!("{n}: {v}"));
                }
            }
        }
        Some(format!("({})", parts.join(", ")))
    }
}

/// Whether `value` is a length or ratio literal: `2cm`, `11pt`, `1.2em`, `10%`.
pub fn is_length(value: &str) -> bool {
    let v = value.trim();
    let split = v.find(|c: char| c.is_ascii_alphabetic() || c == '%');
    split.is_some_and(|s| {
        v[..s].parse::<f64>().is_ok_and(f64::is_finite)
            && matches!(&v[s..], "pt" | "mm" | "cm" | "in" | "em" | "%")
    })
}

/// A length literal in points (`2cm`, `11pt`, `1in`, `20mm`), if it is absolute.
pub fn length_pt(value: &str) -> Option<f64> {
    let v = value.trim();
    let split = v.find(|c: char| c.is_ascii_alphabetic())?;
    let n: f64 = v[..split].parse().ok()?;
    let unit = match &v[split..] {
        "pt" => 1.0,
        "mm" => 72.0 / 25.4,
        "cm" => 72.0 / 2.54,
        "in" => 72.0,
        _ => return None,
    };
    Some(n * unit)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_named_args() {
        let r = parse_set("#set page(paper: \"a4\", margin: (x: 2cm, y: 3cm), numbering: \"1\")")
            .unwrap();
        assert_eq!(r.func, "page");
        assert_eq!(
            r.args,
            [
                ("paper".into(), "\"a4\"".into()),
                ("margin".into(), "(x: 2cm, y: 3cm)".into()),
                ("numbering".into(), "\"1\"".into())
            ]
        );
        assert!(parse_set("#set text(red) if x").unwrap().conditional);
        assert_eq!(
            parse_set("#set table.cell(inset: 2pt)").unwrap().func,
            "table.cell"
        );
    }

    #[test]
    fn edits_one_arg_in_place() {
        let s = "#set page(paper: \"a4\", /* hi */ margin: 2cm)";
        assert_eq!(
            set_arg(s, "margin", Some("3cm")).unwrap(),
            "#set page(paper: \"a4\", /* hi */ margin: 3cm)"
        );
        assert_eq!(
            set_arg(s, "flipped", Some("true")).unwrap(),
            "#set page(paper: \"a4\", /* hi */ margin: 2cm, flipped: true)"
        );
        assert_eq!(
            set_arg(s, "paper", None).unwrap(),
            "#set page(/* hi */ margin: 2cm)"
        );
        assert_eq!(
            set_arg(s, "margin", None).unwrap(),
            "#set page(paper: \"a4\")"
        );
        assert_eq!(
            set_arg("#set par()", "justify", Some("true")).unwrap(),
            "#set par(justify: true)"
        );
        assert_eq!(
            set_arg("#set par(justify: true)", "justify", None).unwrap(),
            "#set par()"
        );
        assert_eq!(
            set_arg("#set text(red)", "size", Some("12pt")).unwrap(),
            "#set text(red, size: 12pt)"
        );
        assert_eq!(set_arg("#set text(red)", "size", Some("12pt +")), None);
    }

    #[test]
    fn keeps_multiline_layout() {
        let s = "#set page(\n  paper: \"a4\",\n  margin: 2cm,\n)";
        assert_eq!(
            set_arg(s, "numbering", Some("\"1\"")).unwrap(),
            "#set page(\n  paper: \"a4\",\n  margin: 2cm,\n  numbering: \"1\",\n)"
        );
        assert_eq!(
            set_arg(s, "paper", None).unwrap(),
            "#set page(\n  margin: 2cm,\n)"
        );
        assert_eq!(
            set_arg(s, "margin", None).unwrap(),
            "#set page(\n  paper: \"a4\",\n)"
        );
        let s = "#set page(\n  paper: \"a4\",\n  margin: 2cm\n)";
        assert_eq!(
            set_arg(s, "numbering", Some("\"1\"")).unwrap(),
            "#set page(\n  paper: \"a4\",\n  margin: 2cm,\n  numbering: \"1\"\n)"
        );
        assert_eq!(
            set_arg(s, "margin", None).unwrap(),
            "#set page(\n  paper: \"a4\"\n)"
        );
    }

    #[test]
    fn margins() {
        let m = Margins::parse("(x: 2cm, top: 1cm, rest: 3cm)").unwrap();
        assert_eq!(m.left.as_deref(), Some("2cm"));
        assert_eq!(m.top.as_deref(), Some("1cm"));
        assert_eq!(m.bottom.as_deref(), Some("3cm"));
        assert_eq!(
            Margins::parse("2.5cm").unwrap().source().as_deref(),
            Some("2.5cm")
        );
        assert_eq!(
            Margins::parse("(x: 2cm, y: 3cm)")
                .unwrap()
                .source()
                .as_deref(),
            Some("(x: 2cm, y: 3cm)")
        );
        let mut m = Margins::parse("2cm").unwrap();
        m.left = Some("3cm".into());
        assert_eq!(m.source().as_deref(), Some("(left: 3cm, rest: 2cm)"));
        assert_eq!(
            Margins::parse("(left: 3cm, rest: 2cm)")
                .unwrap()
                .left
                .as_deref(),
            Some("3cm")
        );
        assert!(
            is_length("1.5cm")
                && is_length("10%")
                && is_length(" 11pt")
                && !is_length("cm")
                && !is_length("2xm")
                && !is_length("2")
        );
        assert_eq!(Margins::parse("(inside: 2cm)"), None);
        // An edit of a dictionary changes only the sides that changed, in place.
        let old = "(left: 2.5cm, right: 2cm, top: 2cm, bottom: 2.5cm)";
        let mut m = Margins::parse(old).unwrap();
        m.top = Some("3cm".into());
        assert_eq!(
            m.edit_of(Some(old)).as_deref(),
            Some("(left: 2.5cm, right: 2cm, top: 3cm, bottom: 2.5cm)")
        );
        // A side given by `x`/`y`/`rest` gets its own key.
        let old = "(x: 2cm, y: 3cm)";
        let mut m = Margins::parse(old).unwrap();
        m.left = Some("4cm".into());
        assert_eq!(
            m.edit_of(Some(old)).as_deref(),
            Some("(x: 2cm, y: 3cm, left: 4cm)")
        );
        // Not a dictionary: the shortest form.
        let mut m = Margins::parse("2cm").unwrap();
        m.left = Some("3cm".into());
        assert_eq!(
            m.edit_of(Some("2cm")).as_deref(),
            Some("(left: 3cm, rest: 2cm)")
        );
        // No margin yet: the shortest form.
        let m = Margins {
            left: Some("3cm".into()),
            ..Margins::default()
        };
        assert_eq!(m.edit_of(None).as_deref(), Some("(left: 3cm)"));
        // Clearing a side that only `rest` gives can't be an edit.
        let old = "(top: 1cm, rest: 2cm)";
        let mut m = Margins::parse(old).unwrap();
        m.left = None;
        assert_eq!(
            m.edit_of(Some(old)).as_deref(),
            Some("(top: 1cm, right: 2cm, bottom: 2cm)")
        );
        assert_eq!(length_pt("2.54cm").map(|v| v.round()), Some(72.0));
        assert_eq!(length_pt("1em"), None);
    }
}
