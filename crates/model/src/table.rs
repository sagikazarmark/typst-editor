//! Row and column edits of a `table(..)` call that keep the source's layout: new cells are
//! separated the way the table's cells already are, and every other argument keeps its bytes.
//!
//! Only plain tables are edited: a known column count, cells written as `[..]` (one header row
//! of `table.header` allowed), full rows. Spans, positioned cells and footers are left alone.

use crate::model::*;

/// Where an argument is in a call's parts.
type Part = usize;

/// The cells of a plain table, by part index.
pub(crate) struct Layout {
    pub columns: usize,
    columns_arg: Part,
    /// The `table.header(..)` argument and its cells' parts (in the header call).
    header: Option<(Part, Vec<Part>)>,
    /// Body cells, row by row.
    body: Vec<Part>,
}

/// A row: the header or a body row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Row {
    Header,
    Body(usize),
}

impl Layout {
    pub fn of(t: &Call, columns: usize) -> Option<Layout> {
        // Check the projected call's end, not the trivia before the first cell: comments
        // can contain `)`, and even one trailing cell (`table(.., [a])[b]`) lacks a comma.
        if !matches!(
            t.parts.last(),
            Some(CallPart::Verbatim(s)) if s.ends_with(')') || s.ends_with(");")
        ) {
            return None;
        }
        let (mut columns_arg, mut header, mut body) = (None, None, Vec::new());
        for (i, p) in t.parts.iter().enumerate() {
            let CallPart::Arg(a) = p else { continue };
            if a.name.as_deref() == Some("columns") {
                columns_arg = Some(i);
                continue;
            }
            if a.name.is_some() {
                continue;
            }
            match &a.value {
                ArgValue::Content(_) => body.push(i),
                ArgValue::Call(c)
                    if c.callee == "table.header" && header.is_none() && body.is_empty() =>
                {
                    let mut cells = Vec::new();
                    for (j, p) in c.parts.iter().enumerate() {
                        match p {
                            CallPart::Arg(Arg {
                                name: None,
                                value: ArgValue::Content(_),
                                ..
                            }) => cells.push(j),
                            CallPart::Arg(Arg { name: Some(_), .. }) | CallPart::Verbatim(_) => {}
                            CallPart::Arg(_) => return None,
                        }
                    }
                    header = Some((i, cells));
                }
                // Lines between rows stay where they are.
                ArgValue::Code(_) => {}
                ArgValue::Call(c) if c.callee == "table.hline" || c.callee == "table.vline" => {}
                ArgValue::Call(_) => return None,
            }
        }
        let layout = Layout {
            columns,
            columns_arg: columns_arg?,
            header,
            body,
        };
        let full_header = layout
            .header
            .as_ref()
            .is_none_or(|(_, h)| h.len() == columns);
        (columns > 0 && full_header && layout.body.len().is_multiple_of(columns)).then_some(layout)
    }

    pub fn rows(&self) -> usize {
        self.body.len() / self.columns
    }

    /// The row and column of the `i`-th cell (header cells first).
    pub fn cell(&self, i: usize) -> (Row, usize) {
        let h = self.header.as_ref().map_or(0, |(_, c)| c.len());
        if i < h {
            (Row::Header, i)
        } else {
            (Row::Body((i - h) / self.columns), (i - h) % self.columns)
        }
    }
}

fn empty_cell() -> CallPart {
    CallPart::Arg(Arg {
        name: None,
        value: ArgValue::Content(Document::default()),
        head: None,
        src: None,
    })
}

/// The verbatim text between parts `a` and `b`.
fn verbatim_between(parts: &[CallPart], a: Part, b: Part) -> String {
    parts[a.min(b)..a.max(b)]
        .iter()
        .filter_map(|p| match p {
            CallPart::Verbatim(s) => Some(s.as_str()),
            _ => None,
        })
        .collect()
}

/// A separator like `s` without its comments: `, `, `,\n  ` (same indentation) or nothing.
fn clean(s: &str) -> String {
    if let Some(k) = s.rfind('\n') {
        let indent: String = s[k + 1..]
            .chars()
            .take_while(|c| *c == ' ' || *c == '\t')
            .collect();
        format!(",\n{indent}")
    } else if s.contains(',') {
        ", ".into()
    } else {
        String::new()
    }
}

fn is_separator(p: Option<&CallPart>) -> bool {
    matches!(p, Some(CallPart::Verbatim(s)) if s.contains(',') && !s.contains(['(', ')']))
}

/// Remove parts `s..=e` and one separator next to them.
fn remove_run(parts: &mut Vec<CallPart>, s: Part, e: Part) {
    if s > 0 && is_separator(parts.get(s - 1)) {
        parts.drain(s - 1..=e);
    } else if is_separator(parts.get(e + 1)) {
        parts.drain(s..=e + 1);
    } else {
        parts.drain(s..=e);
    }
}

/// Insert `n` empty cells at `pos`, separated by `sep`, with `before`/`after` around them.
fn insert_cells(
    parts: &mut Vec<CallPart>,
    pos: Part,
    n: usize,
    sep: &str,
    before: &str,
    after: &str,
) {
    let mut new = Vec::new();
    let verbatim = |s: &str, v: &mut Vec<CallPart>| {
        if !s.is_empty() {
            v.push(CallPart::Verbatim(s.to_owned()));
        }
    };
    verbatim(before, &mut new);
    for k in 0..n {
        if k > 0 {
            verbatim(sep, &mut new);
        }
        new.push(empty_cell());
    }
    verbatim(after, &mut new);
    parts.splice(pos..pos, new);
}

impl Layout {
    fn cell_sep(&self, t: &Call) -> String {
        match self.body.get(..2) {
            Some(&[a, b]) if self.columns > 1 => clean(&verbatim_between(&t.parts, a, b)),
            _ => ", ".into(),
        }
    }

    fn row_sep(&self, t: &Call) -> String {
        let c = self.columns;
        if self.body.len() >= 2 * c {
            return clean(&verbatim_between(&t.parts, self.body[c - 1], self.body[c]));
        }
        // One row (or none): a new line with the indentation of the first row or the header.
        let first = self.body.first().or(self.header.as_ref().map(|(h, _)| h));
        match first {
            Some(&f) => match clean(&verbatim_between(&t.parts, 0, f)) {
                s if s.contains('\n') => s,
                _ => ", ".into(),
            },
            None => ",\n  ".into(),
        }
    }

    fn header_sep(header: &Call, cells: &[Part]) -> String {
        match cells.get(..2) {
            Some(&[a, b]) => clean(&verbatim_between(&header.parts, a, b)),
            // `table.header([a])` takes commas; `table.header[a]` takes none.
            _ => match cells.first() {
                Some(&a)
                    if verbatim_between(&header.parts, 0, a)
                        .trim_end()
                        .ends_with('(') =>
                {
                    ", ".into()
                }
                _ => String::new(),
            },
        }
    }
}

fn header_call(t: &mut Call, part: Part) -> &mut Call {
    match &mut t.parts[part] {
        CallPart::Arg(Arg {
            value: ArgValue::Call(c),
            src,
            ..
        }) => {
            *src = None;
            c
        }
        _ => unreachable!("the header is a call"),
    }
}

/// Add an empty row after `after` (None: before the first body row). Returns false if the table
/// has nowhere to put it.
pub(crate) fn add_row(t: &mut Call, l: &Layout, after: Option<usize>) -> bool {
    let (c, cell_sep, row_sep) = (l.columns, l.cell_sep(t), l.row_sep(t));
    match after {
        Some(r) => insert_cells(
            &mut t.parts,
            l.body[(r + 1) * c - 1] + 1,
            c,
            &cell_sep,
            &row_sep,
            "",
        ),
        None => match (l.body.first(), &l.header) {
            (Some(&first), _) => insert_cells(&mut t.parts, first, c, &cell_sep, "", &row_sep),
            (None, Some((h, _))) => insert_cells(&mut t.parts, h + 1, c, &cell_sep, &row_sep, ""),
            (None, None) => {
                insert_cells(&mut t.parts, l.columns_arg + 1, c, &cell_sep, &row_sep, "")
            }
        },
    }
    true
}

/// Remove a row. Returns false for the table's only row.
pub(crate) fn delete_row(t: &mut Call, l: &Layout, row: Row) -> bool {
    let rows = l.rows() + usize::from(l.header.is_some());
    if rows <= 1 {
        return false;
    }
    match row {
        Row::Header => {
            let (h, _) = l.header.as_ref().expect("a header row");
            remove_run(&mut t.parts, *h, *h);
        }
        Row::Body(r) => {
            let c = l.columns;
            remove_run(&mut t.parts, l.body[r * c], l.body[r * c + c - 1]);
        }
    }
    true
}

/// Add an empty column before column `at` (`at == columns`: after the last).
pub(crate) fn add_column(t: &mut Call, l: &Layout, at: usize) -> bool {
    let Some(columns) = edit_columns(t, l, |items| items.insert(at, "auto".into()), 1) else {
        return false;
    };
    let c = l.columns;
    let sep = l.cell_sep(t);
    // Body rows from the last, so earlier part indices stay valid.
    for r in (0..l.rows()).rev() {
        let row = &l.body[r * c..r * c + c];
        if at < c {
            insert_cells(&mut t.parts, row[at], 1, "", "", &sep);
        } else {
            insert_cells(&mut t.parts, row[c - 1] + 1, 1, "", &sep, "");
        }
    }
    if let Some((h, cells)) = &l.header {
        let header = header_call(t, *h);
        let sep = Layout::header_sep(header, cells);
        if at < c {
            insert_cells(&mut header.parts, cells[at], 1, "", "", &sep);
        } else {
            insert_cells(&mut header.parts, cells[c - 1] + 1, 1, "", &sep, "");
        }
    }
    set_columns(t, l, columns);
    true
}

/// Remove column `at`. Returns false for the only column.
pub(crate) fn delete_column(t: &mut Call, l: &Layout, at: usize) -> bool {
    let c = l.columns;
    if c <= 1 {
        return false;
    }
    let Some(columns) = edit_columns(t, l, |items| drop(items.remove(at)), -1) else {
        return false;
    };
    // A row's first cell takes the separator after it; others the one before.
    let remove = |parts: &mut Vec<CallPart>, row: &[Part]| {
        let i = row[at];
        if at == 0 {
            let n = usize::from(
                matches!(parts.get(i + 1), Some(CallPart::Verbatim(_))) && i + 1 < row[1],
            );
            parts.drain(i..=i + n);
        } else {
            let n = usize::from(
                matches!(parts.get(i - 1), Some(CallPart::Verbatim(_))) && i - 1 > row[at - 1],
            );
            parts.drain(i - n..=i);
        }
    };
    for r in (0..l.rows()).rev() {
        remove(&mut t.parts, &l.body[r * c..r * c + c]);
    }
    if let Some((h, cells)) = &l.header {
        remove(&mut header_call(t, *h).parts, cells);
    }
    set_columns(t, l, columns);
    true
}

/// The `columns` argument with one column more (`delta` 1) or fewer (-1); `edit` changes the
/// list of column sizes when it is one.
fn edit_columns(
    t: &Call,
    l: &Layout,
    edit: impl FnOnce(&mut Vec<String>),
    delta: isize,
) -> Option<String> {
    let CallPart::Arg(Arg {
        value: ArgValue::Code(code),
        ..
    }) = &t.parts[l.columns_arg]
    else {
        return None;
    };
    let code = code.trim();
    let next = l.columns.checked_add_signed(delta)?;
    if code.parse::<usize>().is_ok() {
        return Some(next.to_string());
    }
    if let Some((a, b)) = code.split_once('*') {
        // `(auto,) * 3`: one size repeated.
        let (a, b) = (a.trim(), b.trim());
        let (tuple, n) = if a.parse::<usize>().is_ok() {
            (b, a)
        } else {
            (a, b)
        };
        let item = items(tuple)?;
        let per = item.len();
        let n: usize = n.parse().ok()?;
        if per != 1 || n * per != l.columns {
            return None;
        }
        return Some(format!("({},) * {next}", item[0]));
    }
    let mut list = items(code)?;
    if list.len() != l.columns {
        return None;
    }
    edit(&mut list);
    Some(match list.len() {
        1 => format!("({},)", list[0]),
        _ => format!("({})", list.join(", ")),
    })
}

fn set_columns(t: &mut Call, l: &Layout, code: String) {
    if let CallPart::Arg(a) = &mut t.parts[l.columns_arg] {
        a.value = ArgValue::Code(code);
        a.src = None;
    }
}

/// The items of a parenthesized list: `(1fr, auto)`.
fn items(s: &str) -> Option<Vec<String>> {
    let inner = s.trim().strip_prefix('(')?.strip_suffix(')')?;
    let (mut out, mut cur, mut depth, mut quoted) = (Vec::new(), String::new(), 0i32, false);
    for ch in inner.chars() {
        match ch {
            '"' => quoted = !quoted,
            '(' | '[' | '{' if !quoted => depth += 1,
            ')' | ']' | '}' if !quoted => depth -= 1,
            ',' if depth == 0 && !quoted => {
                out.push(std::mem::take(&mut cur).trim().to_owned());
                continue;
            }
            _ => {}
        }
        cur.push(ch);
    }
    if !cur.trim().is_empty() {
        out.push(cur.trim().to_owned());
    }
    Some(out)
}

/// How many content documents (as [`crate::edit::child_docs`] counts them) come before part `p`.
pub(crate) fn holes_before(parts: &[CallPart], p: Part) -> usize {
    fn holes(c: &Call) -> usize {
        c.parts.iter().map(holes_in).sum()
    }
    fn holes_in(p: &CallPart) -> usize {
        match p {
            CallPart::Arg(a) => match &a.value {
                ArgValue::Content(_) => 1,
                ArgValue::Call(c) => holes(c),
                ArgValue::Code(_) => 0,
            },
            CallPart::Verbatim(_) => 0,
        }
    }
    parts[..p].iter().map(holes_in).sum()
}

/// The content-document number of a cell, counted from the table call's first one.
pub(crate) fn cell_hole(t: &Call, l: &Layout, row: Row, col: usize) -> usize {
    match row {
        Row::Header => {
            let (h, cells) = l.header.as_ref().expect("a header row");
            let CallPart::Arg(Arg {
                value: ArgValue::Call(header),
                ..
            }) = &t.parts[*h]
            else {
                unreachable!()
            };
            holes_before(&t.parts, *h) + holes_before(&header.parts, cells[col])
        }
        Row::Body(r) => holes_before(&t.parts, l.body[r * l.columns + col]),
    }
}
