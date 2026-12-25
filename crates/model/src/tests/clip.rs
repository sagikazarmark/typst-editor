//! Copy and paste: the selection as a Typst fragment (and HTML and plain text), and pasting a
//! fragment as one edit.

use crate::editor::*;

fn pos(e: &Editor, needle: &str, delta: isize) -> Pos {
    for (i, l) in e.lines().iter().enumerate() {
        let t = l.plain();
        if let Some(b) = t.find(needle) {
            return Pos::new(i, (t[..b].chars().count() as isize + delta) as usize);
        }
    }
    panic!("{needle:?} not in the lines");
}

fn copy(src: &str, from: (&str, isize), to: (&str, isize)) -> Clip {
    let e = Editor::new(src);
    let sel = Selection::new(pos(&e, from.0, from.1), pos(&e, to.0, to.1));
    e.copy(sel).expect("a selection")
}

/// Paste at a caret (or over a selection), checking the edit and the model.
fn paste(e: &mut Editor, sel: Selection, typst: &str) -> Selection {
    let old = e.text().to_owned();
    let applied = e
        .apply(
            sel,
            Command::Paste {
                typst: typst.into(),
            },
        )
        .unwrap_or_else(|err| panic!("paste {typst:?}: {err}"));
    let mut rebuilt = old;
    if let Some(edit) = &applied.edit {
        rebuilt.replace_range(edit.range.clone(), &edit.replacement);
    }
    assert_eq!(rebuilt, e.text(), "the text edit reproduces the new source");
    assert_eq!(e.mismatches, 0, "{:?}\n{}", e.last_mismatch, e.text());
    applied.selection
}

fn paste_at(src: &str, at: (&str, isize), typst: &str) -> (Editor, Pos) {
    let mut e = Editor::new(src);
    let p = pos(&e, at.0, at.1);
    let sel = paste(&mut e, Selection::caret(p), typst);
    (e, sel.head)
}

fn run(text: &str, marks: Marks) -> Run {
    Run {
        text: text.into(),
        marks,
        link: None,
    }
}

#[test]
fn copying_part_of_a_line_keeps_its_marks() {
    let c = copy("Some *bold text* here.\n", ("bold", 2), ("here", 2));
    assert_eq!(c.typst, "*ld text* he");
    assert_eq!(c.html, "<p><strong>ld text</strong> he</p>");
    assert_eq!(c.text, "ld text he");
}

#[test]
fn copying_a_word_from_a_list_item_omits_the_marker() {
    let src = "- *Played* God\n- Next\n";
    let item = copy(src, ("Played", 0), ("God", 3));
    assert_eq!(item.typst, "- *Played* God");
    assert_eq!(item.html, "<ul><li><strong>Played</strong> God</li></ul>");
    assert_eq!(item.text, "- Played God");

    let word = copy(src, ("Played", 0), ("Played", 6));
    assert_eq!(word.typst, "*Played*");
    assert_eq!(word.html, "<p><strong>Played</strong></p>");
    assert_eq!(word.text, "Played");

    // A multi-word excerpt from the start is a list fragment (Basic Resume).
    let src = "- *Founder* of _a team_, since 2023\n";
    let excerpt = copy(src, ("Founder", 0), ("team", 4));
    assert_eq!(excerpt.typst, "- *Founder* of _a team_");
    let middle = copy(src, ("of", 0), ("team", 4));
    assert_eq!(middle.typst, "of _a team_");
}

#[test]
fn pasting_a_formatted_word_back_into_a_list_item_keeps_it_inline() {
    let mut e = Editor::new("- Played God with tiny molecules.\n- Next\n");
    let word = sel((0, 0), (0, 6));
    let bold = e
        .apply(word, Command::ToggleMark(STRONG))
        .unwrap()
        .selection;
    let clip = e.copy(bold).unwrap();
    let restored = e.apply(bold, Command::Undo).unwrap().selection;
    let caret = paste(&mut e, restored, &clip.typst);
    assert_eq!(e.text(), "- *Played* God with tiny molecules.\n- Next\n");
    assert_eq!(caret, Selection::caret(Pos::new(0, 6)));
}

#[test]
fn copying_across_blocks_keeps_headings_and_lists() {
    let src = "= Title\n\nFirst para.\n\n- one\n- two\n  - nested\n\nLast.\n";
    let c = copy(src, ("Title", 2), ("nested", 6));
    assert_eq!(c.typst, "= tle\n\nFirst para.\n\n- one\n- two\n  - nested");
    assert_eq!(
        c.html,
        "<h1>tle</h1><p>First para.</p><ul><li>one</li><li>two<ul><li>nested</li></ul></li></ul>"
    );
    assert_eq!(c.text, "tle\nFirst para.\n- one\n- two\n  - nested");
    // Starting inside a nested item: it moves up a level.
    let c = copy(src, ("nested", 2), ("Last", 2));
    assert_eq!(c.typst, "- sted\n\nLa");
}

#[test]
fn copying_a_table_takes_its_source() {
    let src = "Intro.\n\n#table(\n  columns: 2,\n  table.header[*A*][B],\n  [one], [two _x_],\n)\n\nAfter.\n";
    let c = copy(src, ("Intro", 0), ("After", 3));
    assert_eq!(
        c.typst,
        "Intro.\n\n#table(\n  columns: 2,\n  table.header[*A*][B],\n  [one], [two _x_],\n)\n\nAft"
    );
    assert!(c.html.contains(
        "<table><tbody><tr><th><strong>A</strong></th><th>B</th></tr><tr><td>one</td><td>two <em>x</em></td></tr></tbody></table>"
    ));
    assert_eq!(c.text, "Intro.\nA\tB\none\ttwo x\nAft");
    // Within a cell: only what is selected there.
    let c = copy(src, ("two", 1), ("two", 6));
    assert_eq!(c.typst, "wo _x_");
}

#[test]
fn copying_math_and_code_keeps_their_source() {
    let c = copy(
        "Eq $x^2$ and `code` here.\n\n$ a + b $\n\nEnd.\n",
        ("Eq", 0),
        ("End", 0),
    );
    assert_eq!(c.typst, "Eq $x^2$ and `code` here.\n\n$ a + b $");
    assert_eq!(c.text, "Eq $x^2$ and code here.\n$ a + b $");
    assert!(c.html.contains("<code>code</code>"));
}

#[test]
fn a_collapsed_selection_copies_nothing() {
    let e = Editor::new("Text.\n");
    assert_eq!(e.copy(Selection::caret(Pos::new(0, 2))), None);
}

#[test]
fn pasting_text_joins_the_line() {
    let (e, caret) = paste_at("Hello world.\n", ("world", 0), "*bold* and ");
    assert_eq!(e.text(), "Hello *bold* and world.\n");
    assert_eq!(caret, Pos::new(0, 15));
}

#[test]
fn pasting_an_inline_selection_keeps_its_boundary_spaces() {
    let fragment =
        r#" *JavaScript* and _Python_ at #link("https://amateurs.team")[amateurs.team] "#;
    let src = format!("Focus:{fragment}today.\n\nTools: Git available.\n");
    let c = copy(&src, ("Focus:", 6), ("today", 0));
    assert_eq!(c.text, " JavaScript and Python at amateurs.team ");
    assert_eq!(c.typst, fragment);

    let mut e = Editor::new(&src);
    let caret = paste(&mut e, sel((1, 6), (1, 11)), &c.typst);
    assert_eq!(e.text(), src.replace(" Git ", fragment));
    assert_eq!(caret, Selection::caret(Pos::new(1, 6 + c.text.len())));
}

#[test]
fn pasting_blocks_splits_the_line_around_them() {
    let (e, caret) = paste_at("Start end.\n", ("end", 0), "one\n\n= Two\n\nthree ");
    assert_eq!(e.text(), "Start one\n\n= Two\n\nthree end.\n");
    assert_eq!(caret, Pos::new(2, 6));
    // After a table, the caret goes before the rest of the line.
    let (e, caret) = paste_at(
        "Before after.\n",
        ("after", 0),
        "#table(\n  columns: 2,\n  [a], [b],\n)",
    );
    assert_eq!(
        e.text(),
        "Before\n\n#table(\n  columns: 2,\n  [a], [b],\n)\n\nafter.\n"
    );
    assert_eq!(e.lines()[caret.line].plain(), "after.");
    assert_eq!(caret.offset, 0);
}

#[test]
fn pasting_at_a_line_end_or_start_adds_blocks() {
    let (e, _) = paste_at("Para.\n", ("Para.", 5), "= Head\n\nbody");
    assert_eq!(e.text(), "Para.\n\n= Head\n\nbody\n");
    let (e, caret) = paste_at("Para.\n", ("Para", 0), "= Head\n\n- a\n- b");
    assert_eq!(e.text(), "= Head\n\n- a\n- b\n\nPara.\n");
    // The caret ends after what was pasted.
    assert_eq!(
        (e.lines()[caret.line].plain().as_str(), caret.offset),
        ("b", 1)
    );
}

#[test]
fn paragraphs_pasted_into_a_list_become_items() {
    let (e, _) = paste_at("- foo bar\n- next\n", ("bar", 0), "A\n\nM\n\nB ");
    assert_eq!(e.text(), "- foo A\n- M\n- B bar\n- next\n");
    let (e, _) = paste_at("- foo bar\n- next\n", ("bar", 0), "- x\n- y");
    assert_eq!(e.text(), "- foo\n- x\n- y\n- bar\n- next\n");
}

#[test]
fn pasting_into_a_table_cell_stays_in_it() {
    let src = "#table(\n  columns: 2,\n  [one], [],\n)\n";
    let (e, _) = paste_at(src, ("one", 3), "x\n\ny");
    assert_eq!(
        e.text(),
        "#table(\n  columns: 2,\n  [onex\n\n  y], [],\n)\n"
    );
}

#[test]
fn pasting_over_a_selection_replaces_it_in_one_undo_step() {
    let mut e = Editor::new("Keep this part.\n");
    let sel = Selection::new(pos(&e, "this", 0), pos(&e, "part", 4));
    paste(&mut e, sel, "= Big\n\nsmall");
    assert_eq!(e.text(), "Keep\n\n= Big\n\nsmall.\n");
    let caret = Selection::caret(Pos::new(0, 0));
    e.apply(caret, Command::Undo).unwrap();
    assert_eq!(e.text(), "Keep this part.\n");
}

#[test]
fn copy_then_paste_reproduces_the_fragment() {
    let src = "= Notes\n\nSome *bold* and _emph_ text with $x$.\n\n- a\n  - b\n\n#table(\n  columns: 2,\n  [1], [*2*],\n)\n\nEnd.\n";
    let c = copy(src, ("Notes", 0), ("End", 4));
    let mut e = Editor::new("");
    let sel = Selection::caret(Pos::new(0, 0));
    paste(&mut e, sel, &c.typst);
    assert_eq!(e.text().trim(), src.trim());
}

#[test]
fn formatted_text_from_other_apps_becomes_typst() {
    let blocks = vec![
        RichBlock::Heading(2, vec![run("Title", 0)]),
        RichBlock::Paragraph(vec![
            run("plain ", 0),
            run("bold", STRONG),
            run(" both", STRONG | EMPH),
            Run {
                text: " link ".into(),
                marks: 0,
                link: Some("https://example.org".into()),
            },
            run("* # $ [x]", 0),
        ]),
        RichBlock::Item {
            ordered: false,
            depth: 0,
            runs: vec![run("one", 0)],
        },
        RichBlock::Item {
            ordered: false,
            depth: 1,
            runs: vec![run("nested", 0)],
        },
        RichBlock::Item {
            ordered: true,
            depth: 0,
            runs: vec![run("first", 0)],
        },
        RichBlock::Table {
            rows: vec![
                vec![vec![run("A", STRONG)], vec![run("B]", 0)]],
                vec![vec![run("1", 0)]],
            ],
            header: true,
        },
        RichBlock::Code("let x = `y`;\n".into()),
        RichBlock::Paragraph(vec![run("  ", 0)]),
    ];
    let typst = typst_of(&blocks);
    assert!(typst.starts_with("== Title\n\nplain *bold"), "{typst}");
    assert!(
        typst.contains("#link(\"https://example.org\")[link]"),
        "{typst}"
    );
    assert!(typst.contains("\\* \\# \\$ [x]"), "{typst}");
    assert!(typst.contains("- one\n  - nested\n+ first"), "{typst}");
    assert!(
        typst.contains("table.header([*A*], [B\\]]),\n  [1], [],"),
        "{typst}"
    );
    assert!(typst.ends_with("```\nlet x = `y`;\n```"), "{typst}");
    // It pastes as it reads.
    let mut e = Editor::new("");
    paste(&mut e, Selection::caret(Pos::new(0, 0)), &typst);
    let kinds: Vec<String> = e.lines().iter().map(|l| format!("{:?}", l.kind)).collect();
    assert!(kinds[0].starts_with("Heading(2)"), "{kinds:?}");
    let para = &e.lines()[1];
    assert_eq!(para.plain(), "plain bold both link * # $ [x]");
    let marks = |needle: &str| e.marks_at(pos(&e, needle, 1));
    assert_eq!(marks("bold") & (STRONG | EMPH), STRONG);
    assert_eq!(marks("both") & (STRONG | EMPH), STRONG | EMPH);
    assert_ne!(marks("link") & LINK, 0);
}

#[test]
fn pasted_text_with_the_marks_around_it_joins_their_run() {
    // Typed at the end of a bold word (bold too), then bold text pasted after it: one run.
    let mut e = Editor::new("Thanks *again*\n");
    let end = pos(&e, "again", 5);
    let mut sel = Selection::caret(end);
    for c in " and ".chars() {
        sel = e
            .apply(sel, Command::insert(c.to_string()))
            .expect("typing")
            .selection;
    }
    assert_eq!(e.text(), "Thanks *again and *\n");
    paste(&mut e, sel, "*again*");
    assert_eq!(e.text(), "Thanks *again and again*\n");
    // Two runs nothing touched keep their own source.
    let (e, _) = paste_at("#strong[a]#strong[b] c\n", ("c", 1), "d");
    assert_eq!(e.text(), "#strong[a]#strong[b] cd\n");
}

#[test]
fn a_selected_atom_line_copies_its_block() {
    let src = "Dear\n\n#field(data, \"name\")\n\nThanks\n";
    let mut e = Editor::new(src);
    let line = e
        .lines()
        .iter()
        .position(|l| matches!(l.kind, LineKind::Atom(_)))
        .expect("an atom line");
    let c = e
        .copy(Selection::caret(Pos::new(line, 0)))
        .expect("the atom line's clip");
    assert_eq!(c.typst, "#field(data, \"name\")");
    // Pasted after the last line: the same code again.
    let end = pos(&e, "Thanks", 6);
    paste(&mut e, Selection::caret(end), &c.typst);
    assert_eq!(e.text(), format!("{src}\n#field(data, \"name\")\n"));
    // A table's line copies the whole table; a caret in text copies nothing.
    let e = Editor::new("#table(columns: 2, [a], [b])\n\nText\n");
    let c = e.copy(Selection::caret(Pos::new(0, 0))).expect("the table");
    assert_eq!(c.typst, "#table(columns: 2, [a], [b])");
    assert!(e.copy(Selection::caret(pos(&e, "Text", 1))).is_none());
}

/// Delete a selection, checking the edit and the model; returns the caret.
fn delete(e: &mut Editor, sel: Selection) -> Selection {
    let old = e.text().to_owned();
    let applied = e
        .apply(sel, Command::DeleteBackward(Unit::Char))
        .unwrap_or_else(|err| panic!("delete {sel:?}: {err}"));
    let mut rebuilt = old;
    if let Some(edit) = &applied.edit {
        rebuilt.replace_range(edit.range.clone(), &edit.replacement);
    }
    assert_eq!(rebuilt, e.text(), "the text edit reproduces the new source");
    assert_eq!(e.mismatches, 0, "{:?}\n{}", e.last_mismatch, e.text());
    applied.selection
}

fn sel(a: (usize, usize), h: (usize, usize)) -> Selection {
    Selection::new(Pos::new(a.0, a.1), Pos::new(h.0, h.1))
}

#[test]
fn a_selection_of_atom_lines_copies_and_deletes_them() {
    // Lines: Text, two code lines, the empty last line.
    let src = "Text\n\n#let a = 1\n\n#let b = 2\n";
    // Shift+Up from the empty last line: the code line above it.
    let up = sel((3, 0), (2, 0));
    let mut e = Editor::new(src);
    assert_eq!(e.copy(up).unwrap().typst, "#let b = 2");
    assert_eq!(e.taken(up), vec![(2, 2)]);
    let caret = delete(&mut e, up);
    assert_eq!(e.text(), "Text\n\n#let a = 1\n");
    assert!(
        e.lines()[caret.head.line].is_phantom(),
        "the caret is on the empty last line"
    );
    // From one code line to the next: the first.
    let mut e = Editor::new(src);
    let one = sel((1, 0), (2, 0));
    assert_eq!(e.copy(one).unwrap().typst, "#let a = 1");
    assert_eq!(e.taken(one), vec![(1, 1)]);
    delete(&mut e, one);
    assert_eq!(e.text(), "Text\n\n#let b = 2\n");
    // From text to a code line: the code line before it, not the one it ends at.
    let mut e = Editor::new(src);
    let part = sel((0, 2), (2, 0));
    assert_eq!(e.copy(part).unwrap().typst, "xt\n\n#let a = 1");
    assert_eq!(e.taken(part), vec![(1, 1)]);
    let caret = delete(&mut e, part);
    assert_eq!(e.text(), "Te\n\n#let b = 2\n");
    assert_eq!(caret.head, Pos::new(0, 2));
    // A selected atom line shows as taken too.
    assert_eq!(e.taken(Selection::caret(Pos::new(1, 0))), vec![(1, 1)]);
}

#[test]
fn a_selection_into_or_out_of_a_block_takes_all_of_it() {
    // Out of a container: all of it, and the text after it up to the end.
    let src = "#block[Inside text]\n\nAfter text.\n";
    let mut e = Editor::new(src);
    let out = sel((1, 3), (2, 5));
    assert_eq!(e.copy(out).unwrap().typst, "#block[Inside text]\n\nAfter");
    assert_eq!(e.taken(out), vec![(0, 1)]);
    delete(&mut e, out);
    assert_eq!(e.text(), "text.\n");
    // Into one: the text before it and all of it.
    let mut e = Editor::new("Before.\n\n#block[Inside text]\n");
    let into = sel((0, 3), (2, 3));
    assert_eq!(e.copy(into).unwrap().typst, "ore.\n\n#block[Inside text]");
    assert_eq!(e.taken(into), vec![(1, 2)]);
    let caret = delete(&mut e, into);
    assert_eq!(e.text(), "Bef\n");
    assert_eq!(caret.head, Pos::new(0, 3));
    // Out of a table: the table.
    let mut e = Editor::new("#table(columns: 2, [one], [two], [three], [four])\n\nEnd\n");
    let out = sel((2, 1), (5, 2));
    assert_eq!(e.taken(out), vec![(0, 4)]);
    delete(&mut e, out);
    assert_eq!(e.text(), "d\n");
}

#[test]
fn a_selection_across_cells_takes_what_is_selected_in_each() {
    let src = "#table(columns: 2, [one], [two], [three], [four])\n";
    let mut e = Editor::new(src);
    let across = sel((1, 1), (3, 2));
    assert_eq!(e.copy(across).unwrap().typst, "ne\n\ntwo\n\nth");
    assert!(e.taken(across).is_empty(), "only text: the view shows it");
    let caret = delete(&mut e, across);
    assert_eq!(e.text(), "#table(columns: 2, [o], [], [ree], [four])\n");
    assert_eq!(caret.head, Pos::new(1, 1));
    // Typing over it replaces the selected text of the first cell.
    let mut e = Editor::new(src);
    e.apply(across, Command::insert("x")).unwrap();
    assert_eq!(e.text(), "#table(columns: 2, [ox], [], [ree], [four])\n");
}

/// Type at a caret; returns the new source.
fn type_at(e: &mut Editor, at: Pos, text: &str) -> String {
    e.apply(Selection::caret(at), Command::insert(text))
        .unwrap_or_else(|err| panic!("type {text:?}: {err}"));
    assert_eq!(e.mismatches, 0, "{:?}\n{}", e.last_mismatch, e.text());
    e.text().to_owned()
}

#[test]
fn a_pasted_atom_leaves_the_caret_on_an_empty_line_after_it() {
    // Not on the atom, which would select it: on the empty line typing starts a paragraph on.
    let cases = [
        // After the last line.
        ("Text\n", ("Text", 4), "#v(1cm)", "Text\n\n#v(1cm)\n\nx\n"),
        // At the end of a line with more after it.
        ("A\n\nB\n", ("A", 1), "#v(1cm)", "A\n\n#v(1cm)\n\nx\n\nB\n"),
        // Text, then an atom.
        (
            "A\n\nB\n",
            ("A", 1),
            "one\n\n#v(1cm)",
            "Aone\n\n#v(1cm)\n\nx\n\nB\n",
        ),
        // At the end of a table cell's text.
        (
            "#table(columns: 2, [a], [b])\n",
            ("a", 1),
            "#v(1cm)",
            "#table(columns: 2, [a\n\n  #v(1cm)\n\n  x], [b])\n",
        ),
    ];
    for (src, at, typst, typed) in cases {
        let (mut e, caret) = paste_at(src, at, typst);
        let line = &e.lines()[caret.line];
        assert!(
            line.is_phantom(),
            "{src:?} + {typst:?}: the caret on {line:?}"
        );
        assert_eq!(type_at(&mut e, caret, "x"), typed, "{src:?} + {typst:?}");
    }
    // At the start of a line: before its text, as in the middle of one.
    for (src, at, typed) in [
        ("A\n\nB\n", ("B", 0), "A\n\n#v(1cm)\n\nxB\n"),
        (
            "#table(columns: 2, [a], [b])\n",
            ("b", 0),
            "#table(columns: 2, [a], [#v(1cm)\n\n  xb])\n",
        ),
        ("- a\n- b\n", ("b", 0), "- a\n\n#v(1cm)\n\n- xb\n"),
    ] {
        let (mut e, caret) = paste_at(src, at, "#v(1cm)");
        assert_eq!(caret.offset, 0, "{src:?}");
        assert_eq!(type_at(&mut e, caret, "x"), typed, "{src:?}");
    }
    // Onto a selected atom line: after it.
    let mut e = Editor::new("A\n\n#v(1cm)\n");
    let caret = paste(&mut e, Selection::caret(Pos::new(1, 0)), "#v(2cm)").head;
    assert!(e.lines()[caret.line].is_phantom());
    assert_eq!(
        type_at(&mut e, caret, "x"),
        "A\n\n#v(1cm)\n\n#v(2cm)\n\nx\n"
    );
}
