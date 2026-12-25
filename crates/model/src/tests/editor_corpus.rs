//! Every editor command on sampled lines of every corpus file.

use super::common;

use crate::editor::*;

/// One command on a fresh editor; returns an error description if an invariant broke.
fn check(text: &str, sel: Selection, cmd: Command) -> Result<bool, String> {
    let mut e = Editor::new(text);
    let applied = match e.apply(sel, cmd.clone()) {
        Ok(a) => a,
        Err(EditError::Emit(m)) => return Err(format!("{cmd:?} at {sel:?}: emit failed: {m}")),
        Err(_) => return Ok(false),
    };
    let mut rebuilt = text.to_owned();
    if let Some(edit) = &applied.edit {
        rebuilt.replace_range(edit.range.clone(), &edit.replacement);
    }
    if rebuilt != e.text() {
        return Err(format!(
            "{cmd:?} at {sel:?}: the text edit doesn't reproduce the source"
        ));
    }
    if e.mismatches > 0 {
        return Err(format!(
            "{cmd:?} at {sel:?}: {}",
            e.last_mismatch.as_deref().unwrap_or_default()
        ));
    }
    let s = applied.selection;
    if s.head.line >= e.lines().len() || s.head.offset > e.lines()[s.head.line].len {
        return Err(format!("{cmd:?} at {sel:?}: selection out of range: {s:?}"));
    }
    Ok(applied.edit.is_some())
}

#[test]
fn every_command_on_corpus_lines() {
    let files = common::load();
    let mut failures = Vec::new();
    let (mut runs, mut edits) = (0, 0);
    for f in &files {
        let e = Editor::new(&f.text);
        let lines = e.lines();
        let text_lines: Vec<usize> = (0..lines.len())
            .filter(|&l| lines[l].is_text() && !lines[l].is_phantom())
            .collect();
        // Every string and boolean argument of the file's templates.
        for t in e.templates() {
            for field in &t.fields {
                if let FieldValue::Data(v) = &field.value {
                    for edit in value_edits(v, &mut Vec::new()) {
                        let cmd = Command::EditField {
                            line: t.line,
                            name: field.name.clone(),
                            edit: edit.clone(),
                        };
                        runs += 1;
                        match check(&f.text, Selection::default(), cmd) {
                            Ok(true) => edits += 1,
                            Ok(false) => failures.push(format!(
                                "{}/{}: field {} not edited: {edit:?}",
                                f.package, f.rel, field.name
                            )),
                            Err(m) => failures.push(format!("{}/{}: {m}", f.package, f.rel)),
                        }
                    }
                    continue;
                }
                let value = match &field.value {
                    FieldValue::Text(s) => FieldValue::Text(format!("{s} \"new\" \\ text")),
                    FieldValue::Bool(b) => FieldValue::Bool(!b),
                    _ => continue,
                };
                let cmd = Command::SetField {
                    line: t.line,
                    name: field.name.clone(),
                    value,
                };
                runs += 1;
                match check(&f.text, Selection::default(), cmd) {
                    Ok(true) => edits += 1,
                    Ok(false) => failures.push(format!(
                        "{}/{}: field {} not set",
                        f.package, f.rel, field.name
                    )),
                    Err(m) => failures.push(format!("{}/{}: {m}", f.package, f.rel)),
                }
            }
        }
        // Up to 12 lines per file, spread out.
        let step = (text_lines.len() / 12).max(1);
        for (n, &l) in text_lines.iter().step_by(step).enumerate() {
            let len = lines[l].len;
            let mid = len / 2;
            let caret = |o: usize| Selection::caret(Pos::new(l, o));
            let mut cmds: Vec<(Selection, Command)> = vec![
                (caret(mid), Command::insert("x")),
                (caret(mid), Command::insert(" ")),
                (caret(len), Command::insert(" word")),
                (caret(0), Command::insert("Start ")),
                (caret(mid), Command::insert("*#$_[]@<-\\")),
                (caret(mid), Command::Split),
                (caret(len), Command::Split),
                (caret(0), Command::DeleteBackward(Unit::Char)),
                (caret(len), Command::DeleteForward(Unit::Char)),
                (caret(mid), Command::DeleteBackward(Unit::Word)),
                (caret(mid), Command::LineBreak),
                (
                    Selection::new(Pos::new(l, 0), Pos::new(l, len)),
                    Command::ToggleMark(STRONG),
                ),
                (
                    Selection::new(Pos::new(l, mid / 2), Pos::new(l, mid)),
                    Command::ToggleMark(EMPH),
                ),
                (caret(mid), Command::SetType(BlockType::Heading(2))),
                (caret(mid), Command::SetType(BlockType::Bullet)),
                (caret(mid), Command::SetType(BlockType::Paragraph)),
                (caret(mid), Command::insert("two\nlines")),
                (
                    caret(mid),
                    Command::InsertBlock(NewBlock::Table {
                        columns: 2,
                        rows: 1,
                        header: true,
                    }),
                ),
                (
                    caret(0),
                    Command::InsertBlock(NewBlock::Image {
                        path: "x.png".into(),
                        figure: true,
                    }),
                ),
                (caret(len), Command::InsertBlock(NewBlock::PageBreak)),
                (
                    caret(mid),
                    Command::SetRuleArg {
                        func: "page".into(),
                        name: "margin".into(),
                        value: Some("(x: 2cm, y: 3cm)".into()),
                    },
                ),
                (
                    caret(0),
                    Command::SetRuleArg {
                        func: "text".into(),
                        name: "size".into(),
                        value: Some("11pt".into()),
                    },
                ),
                (
                    caret(len),
                    Command::SetRuleArg {
                        func: "par".into(),
                        name: "justify".into(),
                        value: None,
                    },
                ),
                (
                    caret(mid),
                    Command::SetRuleArg {
                        func: "text".into(),
                        name: "font".into(),
                        value: None,
                    },
                ),
                (
                    caret(mid),
                    Command::SetLink(Some("https://example.com/a?b=c".into())),
                ),
                (
                    Selection::new(Pos::new(l, mid / 2), Pos::new(l, mid)),
                    Command::SetLink(Some("mailto:a@b.c".into())),
                ),
                (
                    Selection::new(Pos::new(l, 0), Pos::new(l, len)),
                    Command::SetLink(None),
                ),
            ];
            // A selection from this line into a later one.
            if let Some(&l2) =
                text_lines.get(text_lines.iter().position(|&x| x == l).unwrap() + 1 + n % 3)
            {
                let sel = Selection::new(Pos::new(l, mid), Pos::new(l2, lines[l2].len / 2));
                cmds.push((sel, Command::DeleteBackward(Unit::Char)));
                cmds.push((sel, Command::insert("y")));
            }
            // Indent and outdent on list items (those near this line, so every list gets some).
            for il in (l..lines.len().min(l + step))
                .filter(|&i| matches!(lines[i].kind, LineKind::Item(_)))
                .take(3)
            {
                let c = Selection::caret(Pos::new(il, 0));
                cmds.push((c, Command::Indent));
                cmds.push((c, Command::Outdent));
                if il + 2 < lines.len() {
                    let s = Selection::new(Pos::new(il, 0), Pos::new(il + 2, 0));
                    cmds.push((s, Command::Indent));
                    cmds.push((s, Command::Outdent));
                }
            }
            // Table cells (the first few of tables near this line), empty ones included.
            for tl in l..lines.len().min(l + step) {
                let LineKind::Atom(AtomLine { table: Some(t), .. }) = &lines[tl].kind else {
                    continue;
                };
                let mut cl = tl + 1;
                for cell in t.cells.iter().take(4) {
                    let len = lines[cl].len;
                    let c = |o| Selection::caret(Pos::new(cl, o));
                    cmds.push((c(len / 2), Command::insert("x")));
                    cmds.push((c(len), Command::insert("two\nlines")));
                    cmds.push((c(len), Command::Split));
                    cmds.push((c(0), Command::DeleteBackward(Unit::Char)));
                    cmds.push((c(len), Command::DeleteForward(Unit::Char)));
                    cmds.push((c(0), Command::SetType(BlockType::Bullet)));
                    let all = Selection::new(Pos::new(cl, 0), Pos::new(cl, len));
                    cmds.push((all, Command::DeleteBackward(Unit::Char)));
                    cmds.push((all, Command::ToggleMark(STRONG)));
                    cmds.push((c(0), Command::Indent));
                    cmds.push((c(0), Command::Outdent));
                    for op in [
                        TableOp::AddRow { above: false },
                        TableOp::AddRow { above: true },
                        TableOp::AddColumn { left: false },
                        TableOp::AddColumn { left: true },
                        TableOp::DeleteRow,
                        TableOp::DeleteColumn,
                    ] {
                        cmds.push((c(0), Command::Table(op)));
                        runs += 1;
                        if let Err(m) = check_table(&f.text, tl, cl, op) {
                            failures.push(format!("{}/{} line {tl}: {m}", f.package, f.rel));
                        }
                    }
                    cl += cell.lines;
                }
            }
            for (sel, cmd) in cmds {
                runs += 1;
                match check(&f.text, sel, cmd) {
                    Ok(true) => edits += 1,
                    Ok(false) => {}
                    Err(m) => failures.push(format!("{}/{} line {l}: {m}", f.package, f.rel)),
                }
            }
        }
    }
    eprintln!(
        "editor corpus: {runs} commands on {} files, {edits} source edits, {} failures",
        files.len(),
        failures.len()
    );
    for f in failures.iter().take(30) {
        eprintln!("  {f}");
    }
    assert!(failures.is_empty(), "{} failures", failures.len());
}

/// A session of commands on one editor, then undo back to the original text.
#[test]
fn edit_sessions_undo_to_the_original() {
    let files = common::load();
    let mut failures = Vec::new();
    for f in &files {
        let mut e = Editor::new(&f.text);
        let mut sel = Selection::caret(Pos::new(0, 0));
        let mut steps = 0;
        let text_lines: Vec<usize> = e
            .lines()
            .iter()
            .enumerate()
            .filter(|(_, l)| l.is_text() && !l.is_phantom())
            .map(|(i, _)| i)
            .collect();
        for &l in text_lines.iter().take(8) {
            let len = e.lines().get(l).map_or(0, |x| x.len);
            let at = Selection::caret(e.clamp(Pos::new(l.min(e.lines().len() - 1), len / 2)));
            let cmds = [
                Command::insert("new words "),
                Command::Split,
                Command::insert("line"),
                Command::DeleteBackward(Unit::Word),
                Command::ToggleMark(STRONG),
                Command::insert("b"),
                Command::DeleteBackward(Unit::Char),
            ];
            sel = at;
            for c in cmds {
                match e.apply(sel, c.clone()) {
                    Ok(a) => {
                        sel = a.selection;
                        steps += 1;
                    }
                    Err(EditError::Emit(m)) => {
                        failures.push(format!("{}/{}: {c:?}: {m}", f.package, f.rel))
                    }
                    Err(_) => {}
                }
                if e.mismatches > 0 {
                    failures.push(format!("{}/{}: {c:?}: model mismatch", f.package, f.rel));
                    break;
                }
            }
        }
        while e.can_undo() {
            sel = e.apply(sel, Command::Undo).expect("undo").selection;
        }
        if e.text() != f.text {
            failures.push(format!(
                "{}/{}: undo after {steps} steps did not restore the text",
                f.package, f.rel
            ));
        }
    }
    for f in failures.iter().take(20) {
        eprintln!("  {f}");
    }
    assert!(failures.is_empty(), "{} failures", failures.len());
}

/// A row or column edit leaves a table with one row or column more or fewer.
fn check_table(text: &str, table: usize, cell: usize, op: TableOp) -> Result<(), String> {
    let shape = |e: &Editor| match &e.lines()[table].kind {
        LineKind::Atom(AtomLine { table: Some(t), .. }) => Some((t.columns, t.cells.len())),
        _ => None,
    };
    let mut e = Editor::new(text);
    let at = Pos::new(cell, 0);
    if !e.can_edit_table(at) {
        return Ok(());
    }
    let (cols, cells) = shape(&e).expect("a table");
    let rows = cells / cols;
    if let Err(err) = e.apply(Selection::caret(at), Command::Table(op)) {
        // Only removing a table's last row or column is refused.
        let last = matches!(op, TableOp::DeleteRow) && rows <= 1
            || matches!(op, TableOp::DeleteColumn) && cols <= 1
            || matches!(op, TableOp::AddRow { above: true });
        return if last {
            Ok(())
        } else {
            Err(format!("{op:?} in cell line {cell}: {err:?}"))
        };
    }
    let want = match op {
        TableOp::AddRow { .. } => (cols, cells + cols),
        TableOp::DeleteRow => (cols, cells - cols),
        TableOp::AddColumn { .. } => (cols + 1, cells + rows),
        TableOp::DeleteColumn => (cols - 1, cells - rows),
    };
    match shape(&e) {
        Some(got) if got == want => Ok(()),
        got => Err(format!(
            "{op:?} in cell line {cell}: shape {got:?}, expected {want:?}"
        )),
    }
}

/// Every argument of every set rule in the corpus: replaced, removed, and a new one added. The
/// other arguments stay as they were.
#[test]
fn set_rule_arguments_on_corpus_rules() {
    use crate::rules::{parse_set, set_arg};
    let files = common::load();
    let (mut rules, mut failures) = (0, Vec::new());
    for f in &files {
        let root = typst_syntax::parse(&f.text);
        let mut stack = vec![typst_syntax::LinkedNode::new(&root)];
        while let Some(node) = stack.pop() {
            stack.extend(node.children());
            if node.kind() != typst_syntax::SyntaxKind::SetRule {
                continue;
            }
            let text = format!("#{}", node.get().full_text());
            let Some(rule) = parse_set(&text) else {
                failures.push(format!("{}/{}: does not parse: {text:?}", f.package, f.rel));
                continue;
            };
            rules += 1;
            let mut fail = |what: &str, got: Option<String>| {
                failures.push(format!(
                    "{}/{}: {what} in {text:?}: {got:?}",
                    f.package, f.rel
                ));
            };
            let names: Vec<&String> = rule.args.iter().map(|(n, _)| n).collect();
            for (i, (name, _)) in rule.args.iter().enumerate() {
                let replaced = set_arg(&text, name, Some("(1pt + 2em)"));
                let ok = replaced.as_deref().and_then(parse_set).is_some_and(|r| {
                    r.args.len() == rule.args.len()
                        && r.args[i] == (name.clone(), "(1pt + 2em)".into())
                });
                if !ok {
                    fail(&format!("replace {name}"), replaced);
                }
                let removed = set_arg(&text, name, None);
                let ok = removed.as_deref().and_then(parse_set).is_some_and(|r| {
                    let mut want = rule.args.clone();
                    want.remove(i);
                    r.args == want
                });
                if !ok {
                    fail(&format!("remove {name}"), removed);
                }
            }
            if !names.iter().any(|n| *n == "zz") {
                let added = set_arg(&text, "zz", Some("1"));
                let ok = added.as_deref().and_then(parse_set).is_some_and(|r| {
                    r.args.len() == rule.args.len() + 1
                        && r.args.last() == Some(&("zz".into(), "1".into()))
                });
                if !ok {
                    fail("add", added);
                }
            }
        }
    }
    eprintln!("set rules: {rules}, {} failures", failures.len());
    for f in failures.iter().take(15) {
        eprintln!("  {f}");
    }
    assert!(failures.is_empty(), "{} failures", failures.len());
}

/// Edits for every place in a value: each literal set, each array and dictionary grown
/// and its first item removed.
fn value_edits(
    v: &crate::value::Value,
    path: &mut Vec<crate::value::Step>,
) -> Vec<crate::value::ValueEdit> {
    use crate::value::{Step, Value, ValueEdit};
    let mut out = Vec::new();
    match v {
        Value::Str(s) => out.push(ValueEdit::SetStr(path.clone(), format!("{s} \"new\" \\"))),
        Value::Bool(b) => out.push(ValueEdit::SetBool(path.clone(), !b)),
        Value::Int(i) => out.push(ValueEdit::SetInt(path.clone(), i.wrapping_add(1))),
        Value::Float(f) => out.push(ValueEdit::SetFloat(
            path.clone(),
            if *f == 1.5 { 2.5 } else { 1.5 },
        )),
        Value::Date(d) => out.push(ValueEdit::SetDate(
            path.clone(),
            d.replace_day(if d.day() == 1 { 2 } else { 1 }).unwrap(),
        )),
        Value::Array(items) => {
            out.push(ValueEdit::Push(path.clone()));
            if !items.is_empty() {
                let mut first = path.clone();
                first.push(Step::Index(0));
                out.push(ValueEdit::Remove(first));
            }
            for (i, item) in items.iter().enumerate() {
                path.push(Step::Index(i));
                out.extend(value_edits(item, path));
                path.pop();
            }
        }
        Value::Dict(pairs) => {
            let key = "new \"key\"";
            out.push(ValueEdit::AddKey(path.clone(), key.into(), Value::Int(0)));
            if let Some((first, _)) = pairs.first() {
                path.push(Step::Key(first.clone()));
                out.push(ValueEdit::Rename(path.clone(), key.into()));
                out.push(ValueEdit::Remove(path.clone()));
                path.pop();
            }
            for (k, item) in pairs {
                path.push(Step::Key(k.clone()));
                out.extend(value_edits(item, path));
                path.pop();
            }
        }
        Value::Other(_) => {}
    }
    out
}

/// Every array and dictionary literal in the corpus, edited everywhere: the result parses to
/// the value with exactly that change.
#[test]
fn value_edits_on_corpus_literals() {
    use crate::value::{Step, Value, ValueEdit, edit, parse};
    fn at<'a>(v: &'a mut Value, path: &[Step]) -> Option<&'a mut Value> {
        let Some((step, rest)) = path.split_first() else {
            return Some(v);
        };
        match (v, step) {
            (Value::Array(items), Step::Index(i)) => at(items.get_mut(*i)?, rest),
            (Value::Dict(pairs), Step::Key(k)) => {
                at(&mut pairs.iter_mut().find(|(n, _)| n == k)?.1, rest)
            }
            _ => None,
        }
    }
    let files = common::load();
    let (mut literals, mut runs, mut failures) = (0, 0, Vec::new());
    for f in &files {
        let root = typst_syntax::parse(&f.text);
        let mut stack = vec![typst_syntax::LinkedNode::new(&root)];
        while let Some(node) = stack.pop() {
            stack.extend(node.children());
            if !matches!(
                node.kind(),
                typst_syntax::SyntaxKind::Array | typst_syntax::SyntaxKind::Dict
            ) {
                continue;
            }
            let src = node.get().full_text().to_string();
            let value = parse(&src);
            if matches!(value, Value::Other(_)) {
                continue;
            }
            literals += 1;
            for e in value_edits(&value, &mut Vec::new()) {
                runs += 1;
                let Some(out) = edit(&src, &e) else {
                    failures.push(format!("{}/{}: {e:?} refused on {src:?}", f.package, f.rel));
                    continue;
                };
                let mut want = value.clone();
                let ok = match &e {
                    ValueEdit::SetStr(p, s) => at(&mut want, p)
                        .map(|v| *v = Value::Str(s.clone()))
                        .is_some(),
                    ValueEdit::SetBool(p, b) => {
                        at(&mut want, p).map(|v| *v = Value::Bool(*b)).is_some()
                    }
                    ValueEdit::SetInt(p, i) => {
                        at(&mut want, p).map(|v| *v = Value::Int(*i)).is_some()
                    }
                    ValueEdit::SetFloat(p, f) => {
                        at(&mut want, p).map(|v| *v = Value::Float(*f)).is_some()
                    }
                    ValueEdit::SetDate(p, d) => {
                        at(&mut want, p).map(|v| *v = Value::Date(*d)).is_some()
                    }
                    ValueEdit::AddKey(p, k, v) => match at(&mut want, p) {
                        Some(Value::Dict(pairs)) => {
                            pairs.push((k.clone(), v.clone()));
                            true
                        }
                        _ => false,
                    },
                    ValueEdit::Rename(p, k) => match at(&mut want, &p[..p.len() - 1]) {
                        Some(Value::Dict(pairs)) => {
                            pairs[0].0 = k.clone();
                            true
                        }
                        _ => false,
                    },
                    ValueEdit::Push(p) => match at(&mut want, p) {
                        // (The new item's shape is checked only by its count.)
                        Some(Value::Array(items)) => {
                            let n = items.len() + 1;
                            matches!(parse(&out), Value::Array(ref got) if got.len() == n)
                                || matches!(at(&mut parse(&out), p), Some(Value::Array(got)) if got.len() == n)
                        }
                        _ => false,
                    },
                    ValueEdit::Remove(p) => match (p.last(), at(&mut want, &p[..p.len() - 1])) {
                        (Some(Step::Index(i)), Some(Value::Array(items))) => {
                            items.remove(*i);
                            true
                        }
                        (Some(Step::Key(k)), Some(Value::Dict(pairs))) => {
                            pairs.retain(|(key, _)| key != k);
                            true
                        }
                        _ => false,
                    },
                };
                let exact = !matches!(e, ValueEdit::Push(_));
                if !ok || (exact && parse(&out) != want) {
                    failures.push(format!(
                        "{}/{}: {e:?} on {src:?} gave {out:?}",
                        f.package, f.rel
                    ));
                }
            }
        }
    }
    eprintln!(
        "value literals: {literals}, {runs} edits, {} failures",
        failures.len()
    );
    for f in failures.iter().take(12) {
        eprintln!("  {}", f.chars().take(400).collect::<String>());
    }
    assert!(failures.is_empty(), "{} failures", failures.len());
}
