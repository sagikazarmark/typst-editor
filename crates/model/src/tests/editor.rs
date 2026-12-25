//! The rich-text editing surface: commands on real Typst sources.

use crate::editor::*;

/// A tiny driver: applies commands at a caret, checking every step's invariants.
struct T {
    e: Editor,
    sel: Selection,
}

impl T {
    fn new(src: &str) -> Self {
        Self {
            e: Editor::new(src),
            sel: Selection::default(),
        }
    }

    /// Put the caret `delta` chars after the start of `needle` (searched in line texts).
    fn at(mut self, needle: &str, delta: isize) -> Self {
        self.sel = Selection::caret(self.pos(needle, delta));
        self
    }

    fn pos(&self, needle: &str, delta: isize) -> Pos {
        for (i, l) in self.e.lines().iter().enumerate() {
            let text = l.plain();
            if let Some(b) = text.find(needle) {
                let off = text[..b].chars().count() as isize + delta;
                return Pos::new(i, off as usize);
            }
        }
        panic!("{needle:?} not in {:?}", self.texts());
    }

    fn select(mut self, from: &str, from_delta: isize, to: &str, to_delta: isize) -> Self {
        self.sel = Selection::new(self.pos(from, from_delta), self.pos(to, to_delta));
        self
    }

    fn cmd(&mut self, c: Command) -> &mut Self {
        let old = self.e.text().to_owned();
        let applied = self
            .e
            .apply(self.sel, c.clone())
            .unwrap_or_else(|e| panic!("{c:?}: {e}"));
        let mut rebuilt = old.clone();
        if let Some(edit) = &applied.edit {
            rebuilt.replace_range(edit.range.clone(), &edit.replacement);
        }
        assert_eq!(
            rebuilt,
            self.e.text(),
            "the text edit reproduces the new source"
        );
        assert_eq!(
            self.e.mismatches,
            0,
            "edited model == re-projected source after {c:?}\n{}",
            self.e.text()
        );
        self.sel = applied.selection;
        self
    }

    fn typ(&mut self, s: &str) -> &mut Self {
        for c in s.chars() {
            self.cmd(Command::insert(c.to_string()));
        }
        self
    }

    fn texts(&self) -> Vec<String> {
        self.e.lines().iter().map(Line::text).collect()
    }

    fn src(&self) -> &str {
        self.e.text()
    }

    fn caret(&self) -> Pos {
        self.sel.head
    }
}

#[test]
fn typing_keeps_the_trailing_space_and_writes_minimal_edits() {
    let mut t = T::new("= Title\n\nHello\n\nOther paragraph.\n").at("Hello", 5);
    t.typ(" world");
    assert_eq!(t.src(), "= Title\n\nHello world\n\nOther paragraph.\n");
    assert_eq!(t.texts()[1], "Hello world");
    assert_eq!(t.caret(), Pos::new(1, 11));
    // The space typed at the end of a line stays (the next word goes after it).
    t.typ(" ");
    assert_eq!(t.texts()[1], "Hello world ");
    assert_eq!(t.caret(), Pos::new(1, 12));
    t.typ("again");
    assert_eq!(
        t.src(),
        "= Title\n\nHello world again\n\nOther paragraph.\n"
    );
}

#[test]
fn whitespace_typst_would_collapse_is_not_inserted() {
    let mut t = T::new("one two\n").at("two", 0);
    t.typ(" ");
    assert_eq!(t.src(), "one two\n", "a second space");
    let mut t = T::new("one two\n").at("one", 0);
    t.typ(" ");
    assert_eq!(t.src(), "one two\n", "a leading space");
    // Deleting a word leaves one space, not two.
    let mut t = T::new("one two three\n").select("two", 0, "two", 3);
    t.cmd(Command::DeleteBackward(Unit::Char));
    assert_eq!(t.src(), "one three\n");
}

#[test]
fn markup_characters_are_escaped() {
    let mut t = T::new("Price\n").at("Price", 5);
    t.typ(" *5* #x $ - _a_ @b <c>");
    assert_eq!(t.texts()[0], "Price *5* #x $ - _a_ @b <c>");
    assert!(!t.src().contains(" *5* "), "escaped: {}", t.src());
    // Typed at a line start, markers that would start a list or heading are escaped too.
    let mut t = T::new("x\n").at("x", 0);
    t.typ("- = ");
    assert_eq!(t.texts()[0], "- = x");
    assert_eq!(t.e.lines().len(), 1);
}

#[test]
fn bold_and_italic_toggle_over_a_selection() {
    let mut t = T::new("Some plain words here.\n").select("plain", 0, "plain", 5);
    t.cmd(Command::ToggleMark(STRONG));
    assert_eq!(t.src(), "Some *plain* words here.\n");
    assert!(t.e.has_mark(t.sel, STRONG));
    t.cmd(Command::ToggleMark(EMPH));
    assert!(
        t.src().contains("_plain_") || t.src().contains("emph"),
        "{}",
        t.src()
    );
    t.cmd(Command::ToggleMark(EMPH));
    t.cmd(Command::ToggleMark(STRONG));
    assert_eq!(t.src(), "Some plain words here.\n");
    // Inside a word: the function form.
    let mut t = T::new("unbelievable\n").select("believ", 0, "believ", 6);
    t.cmd(Command::ToggleMark(STRONG));
    assert_eq!(t.texts()[0], "unbelievable");
    assert!(t.e.has_mark(t.sel, STRONG));
    let src = t.src().to_owned();
    assert!(src.contains("#strong[believ]"), "{src}");
}

#[test]
fn typing_with_stored_marks_and_inside_marks() {
    let mut t = T::new("Start\n").at("Start", 5);
    t.cmd(Command::Insert {
        text: " ".into(),
        marks: Some(0),
    });
    t.cmd(Command::Insert {
        text: "b".into(),
        marks: Some(STRONG),
    });
    t.cmd(Command::Insert {
        text: "o".into(),
        marks: Some(STRONG),
    });
    assert_eq!(t.src(), "Start *bo*\n");
    // Typing at the end of a bold run continues it.
    t.typ("ld");
    assert_eq!(t.src(), "Start *bold*\n");
    // Explicitly not bold.
    t.cmd(Command::Insert {
        text: "!".into(),
        marks: Some(0),
    });
    assert_eq!(t.texts()[0], "Start bold!");
    assert!(!t.e.has_mark(Selection::caret(t.caret()), STRONG));
}

#[test]
fn enter_splits_and_opens_phantom_lines() {
    let mut t = T::new("First second\n\nNext\n").at("second", 0);
    t.cmd(Command::Split);
    assert_eq!(t.src(), "First\n\nsecond\n\nNext\n");
    assert_eq!(t.caret(), Pos::new(1, 0));
    // At the end of a line: an empty line that exists only in the view.
    let mut t = T::new("First\n\nNext\n").at("First", 5);
    t.cmd(Command::Split);
    assert_eq!(t.src(), "First\n\nNext\n", "no source change yet");
    assert_eq!(t.texts(), vec!["First", "", "Next"]);
    assert!(t.e.lines()[1].is_phantom());
    assert_eq!(t.caret(), Pos::new(1, 0));
    t.typ("Middle");
    assert_eq!(t.src(), "First\n\nMiddle\n\nNext\n");
    assert!(!t.e.lines()[1].is_phantom());
    // Leaving a phantom line removes it.
    let mut t = T::new("First\n\nNext\n").at("First", 5);
    t.cmd(Command::Split);
    let (sel, changed) = t.e.select(Selection::caret(Pos::new(2, 2)));
    assert!(changed);
    assert_eq!(sel.head, Pos::new(1, 2), "renumbered");
    assert_eq!(t.texts(), vec!["First", "Next"]);
}

#[test]
fn enter_on_a_heading_continues_with_a_paragraph() {
    let mut t = T::new("= Heading\nText\n").at("Heading", 7);
    t.cmd(Command::Split).typ("New");
    assert_eq!(t.e.lines()[1].kind, LineKind::Paragraph);
    assert!(t.src().starts_with("= Heading\n"), "{}", t.src());
    assert!(t.src().contains("New"));
    assert_eq!(t.texts(), vec!["Heading", "New", "Text"]);
}

#[test]
fn lists_continue_and_end_with_enter() {
    let mut t = T::new("- one\n- two\n\nAfter\n").at("two", 3);
    t.cmd(Command::Split);
    assert!(matches!(
        t.e.lines()[2].kind,
        LineKind::Item(ItemStyle::Bullet)
    ));
    t.typ("three");
    assert_eq!(t.src(), "- one\n- two\n- three\n\nAfter\n");
    // Enter on the empty new item ends the list.
    t.cmd(Command::Split).cmd(Command::Split);
    assert_eq!(t.e.lines()[3].kind, LineKind::Paragraph);
    t.typ("Out");
    assert_eq!(t.texts(), vec!["one", "two", "three", "Out", "After"]);
    assert!(t.src().contains("- three\n\nOut"), "{}", t.src());
    // Numbered lists count on.
    let mut t = T::new("1. a\n2. b\n").at("b", 1);
    t.cmd(Command::Split).typ("c");
    assert_eq!(t.src(), "1. a\n2. b\n3. c\n");
    // Splitting an item in the middle makes two items.
    let mut t = T::new("+ alpha beta\n").at("beta", 0);
    t.cmd(Command::Split);
    assert_eq!(t.src(), "+ alpha\n+ beta\n");
}

#[test]
fn nested_list_items_outdent_with_enter() {
    let mut t = T::new("- a\n  - b\n").at("b", 1);
    t.cmd(Command::Split);
    assert_eq!(t.e.lines()[2].depth, 1);
    t.cmd(Command::Split);
    assert_eq!(t.e.lines()[2].depth, 0, "out one level");
    t.typ("c");
    assert_eq!(t.src(), "- a\n  - b\n- c\n");
}

#[test]
fn backspace_at_the_start_joins_or_unwraps() {
    let mut t = T::new("One\n\nTwo\n").at("Two", 0);
    t.cmd(Command::DeleteBackward(Unit::Char));
    assert_eq!(t.src(), "OneTwo\n");
    assert_eq!(t.caret(), Pos::new(0, 3));
    let mut t = T::new("= Head\n\nText\n").at("Head", 0);
    t.cmd(Command::DeleteBackward(Unit::Char));
    assert_eq!(t.src(), "Head\n\nText\n");
    assert_eq!(t.e.lines()[0].kind, LineKind::Paragraph);
    let mut t = T::new("Intro\n\n- item\n").at("item", 0);
    t.cmd(Command::DeleteBackward(Unit::Char));
    assert_eq!(t.e.lines()[1].kind, LineKind::Paragraph);
    assert_eq!(t.src(), "Intro\n\nitem\n");
    // Joining keeps both sides' formatting and source.
    let mut t = T::new("A *bold*\n\nand _emph_ text\n").at("and", 0);
    t.cmd(Command::DeleteBackward(Unit::Char));
    // `*bold*and` would not be strong: the function form, and `_emph_` untouched.
    assert_eq!(t.src(), "A #strong[bold]and _emph_ text\n");
}

#[test]
fn delete_forward_at_the_end_joins_the_next_line() {
    let mut t = T::new("One \n\nTwo\n").at("One", 4);
    t.cmd(Command::DeleteForward(Unit::Char));
    assert_eq!(t.src(), "One Two\n");
    let mut t = T::new("Para\n- item\n").at("Para", 4);
    t.cmd(Command::DeleteForward(Unit::Char));
    assert_eq!(t.src(), "Paraitem\n");
}

#[test]
fn deleting_by_character_and_word() {
    let mut t = T::new("héllo wörld 👍🏽\n").at("👍", 2);
    t.cmd(Command::DeleteBackward(Unit::Char));
    assert_eq!(t.src(), "héllo wörld \n", "the emoji with its modifier");
    t.cmd(Command::DeleteBackward(Unit::Word));
    assert_eq!(t.src(), "héllo \n");
    let mut t = T::new("one two three\n").at("two", 0);
    t.cmd(Command::DeleteForward(Unit::Word));
    assert_eq!(t.src(), "one three\n");
}

#[test]
fn selections_across_lines_are_deleted_and_joined() {
    let mut t = T::new("= Head\n\nFirst para.\n\n#set text(red)\n\nSecond para.\n")
        .select("para.", 0, "para.", 0);
    // Both "para." matches are on different lines; select from the first to the second.
    t.sel = Selection::new(t.pos("First", 6), Pos::new(3, 7));
    t.cmd(Command::DeleteBackward(Unit::Char));
    assert_eq!(t.src(), "= Head\n\nFirst para.\n");
    // Typing over a cross-line selection.
    let mut t = T::new("Alpha one\n\n- item two\n- item three\n").select("one", 0, "three", 0);
    t.typ("X");
    assert_eq!(t.src(), "Alpha Xthree\n");
}

#[test]
fn block_types_change_both_ways() {
    let mut t = T::new("Title\n\nBody text.\n").at("Title", 2);
    t.cmd(Command::SetType(BlockType::Heading(2)));
    assert_eq!(t.src(), "== Title\n\nBody text.\n");
    t.cmd(Command::SetType(BlockType::Paragraph));
    assert_eq!(t.src(), "Title\n\nBody text.\n");
    let mut t = T::new("One\n\nTwo\n").select("One", 0, "Two", 1);
    t.cmd(Command::SetType(BlockType::Bullet));
    assert_eq!(t.texts(), vec!["One", "Two"]);
    assert!(
        t.e.lines()
            .iter()
            .all(|l| matches!(l.kind, LineKind::Item(ItemStyle::Bullet)))
    );
    assert!(
        t.src().contains("- One") && t.src().contains("- Two"),
        "{}",
        t.src()
    );
    t.cmd(Command::SetType(BlockType::Numbered));
    assert!(
        t.src().contains("+ One") && t.src().contains("+ Two"),
        "{}",
        t.src()
    );
    t.cmd(Command::SetType(BlockType::Paragraph));
    assert!(t.e.lines().iter().all(|l| l.kind == LineKind::Paragraph));
    // A soft-wrapped paragraph becomes an indented item.
    let mut t = T::new("first line\nsecond line\n").at("first", 0);
    t.cmd(Command::SetType(BlockType::Bullet));
    assert_eq!(t.src(), "- first line\n  second line\n");
}

#[test]
fn undo_and_redo_restore_text_and_caret() {
    let mut t = T::new("Hello\n").at("Hello", 5);
    t.typ(" there");
    t.cmd(Command::Split).typ("Next");
    let full = t.src().to_owned();
    t.cmd(Command::Undo);
    assert_eq!(t.src(), "Hello there\n");
    t.cmd(Command::Undo);
    assert_eq!(t.src(), "Hello\n");
    assert_eq!(t.caret(), Pos::new(0, 5));
    t.cmd(Command::Redo).cmd(Command::Redo);
    assert_eq!(t.src(), full);
    assert!(t.e.apply(t.sel, Command::Redo).is_err());
}

#[test]
fn undo_groups_typing_only_where_the_previous_edit_left_the_caret() {
    let src = "#table(columns: 2, [A], [B])\n";
    let mut t = T::new(src).at("A", 1);
    t.typ("bc");
    t = t.at("B", 1);
    t.typ("de");
    t = t.at("B", 0);
    t.typ("xy");
    t.cmd(Command::Undo);
    assert_eq!(t.src(), "#table(columns: 2, [Abc], [Bde])\n");
    t.cmd(Command::Undo);
    assert_eq!(t.src(), "#table(columns: 2, [Abc], [B])\n");
    assert_eq!(t.caret(), t.pos("B", 1));
    t.cmd(Command::Undo);
    assert_eq!(t.src(), src);
}

#[test]
fn undo_separates_body_typing_and_text_fields_across_templates() {
    let src = "#show: t.with(title: \"A\", author: \"X\")\n#show: t.with(title: \"B\")\n\nBody\n";
    let mut t = T::new(src).at("Body", 4);
    let templates = t.e.templates();
    let field = |i: usize, name: &str, text: &str| Command::SetField {
        line: templates[i].line,
        name: name.into(),
        value: FieldValue::Text(text.into()),
    };
    t.typ("!");
    let body = t.src().to_owned();
    t.cmd(field(0, "author", "Y"))
        .cmd(field(0, "title", "C"))
        .cmd(field(0, "title", "CD"))
        .cmd(field(1, "title", "E"));
    t.cmd(Command::Undo);
    assert_eq!(t.src(), body.replace('X', "Y").replace('A', "CD"));
    t.cmd(Command::Undo);
    assert_eq!(t.src(), body.replace('X', "Y"));
    t.cmd(Command::Undo);
    assert_eq!(t.src(), body);
    t.cmd(Command::Undo);
    assert_eq!(t.src(), src);
}

#[test]
fn undo_groups_invoice_typing_by_argument_and_nested_path() {
    use crate::value::{Step::Key, ValueEdit::SetInt};
    let src = r#"#show: invar.invoice.with(due: 14, taxes: ("VAT": 10, "Other": 5))"#;
    let mut t = T::new(src);
    let line = t.e.templates()[0].line;
    let edit = |name: &str, path, value| Command::EditField {
        line,
        name: name.into(),
        edit: SetInt(path, value),
    };
    let vat = |value| edit("taxes", vec![Key("VAT".into())], value);
    t.cmd(edit("due", vec![], 30)).cmd(vat(2)).cmd(vat(20));
    t.cmd(Command::Undo);
    assert_eq!(t.src(), src.replace("14", "30"));
    t.cmd(Command::Undo);
    assert_eq!(t.src(), src);
    t.cmd(Command::Redo).cmd(Command::Redo);
    let updated = src.replace("14", "30").replace("10", "20");
    assert_eq!(t.src(), updated);

    t.cmd(vat(25))
        .cmd(edit("taxes", vec![Key("Other".into())], 6));
    t.cmd(Command::Undo);
    assert_eq!(t.src(), updated.replace("20", "25"));
}

#[test]
fn untouched_source_stays_byte_identical() {
    let src = "#import \"@preview/x:0.1.0\": *\n#show: x.with(title: [My  Title],   author: \"me\")\n\n= Intro   <intro>\n\nSome  text with   odd // comment\nspacing and *strong*.\n\n#figure(image(\"a.png\"), caption: [A cap])\n\nLast paragraph.\n";
    let mut t = T::new(src).at("Last", 5);
    t.typ("one ");
    let edit = diff(src, t.src()).unwrap();
    assert_eq!(edit.replacement, "one ");
    assert_eq!(&src[..edit.range.start], &t.src()[..edit.range.start]);
    assert_eq!(t.src(), src.replace("Last paragraph", "Last one paragraph"));
}

#[test]
fn atoms_count_as_one_character() {
    let mut t = T::new("Area $pi r^2$ and `code` here.\n").at("and", 0);
    let line = &t.e.lines()[0];
    assert_eq!(line.plain(), "Area \u{FFFC} and \u{FFFC} here.");
    assert_eq!(line.spans.iter().filter(|s| s.atom.is_some()).count(), 2);
    t.typ("x ");
    assert_eq!(t.src(), "Area $pi r^2$ x and `code` here.\n");
    // Deleting backwards over an atom removes it whole.
    let mut t = T::new("Area $pi$ end\n").at("end", -1);
    t.cmd(Command::DeleteBackward(Unit::Char));
    assert_eq!(t.src(), "Area end\n");
}

#[test]
fn content_holes_are_editable_in_place() {
    let src = "#align(center)[Centered text]\n\nAfter.\n";
    let mut t = T::new(src).at("text", 4);
    assert!(matches!(&t.e.lines()[0].kind, LineKind::Atom(a) if a.kind == AtomKind::Container));
    assert_eq!(t.e.lines()[1].depth, 1);
    t.typ(" here");
    assert_eq!(t.src(), "#align(center)[Centered text here]\n\nAfter.\n");
}

#[test]
fn code_only_documents_get_a_place_to_type() {
    let mut t = T::new("#set page(width: 10cm)\n");
    assert_eq!(t.e.lines().len(), 2);
    assert!(t.e.lines()[1].is_phantom());
    t.sel = Selection::caret(Pos::new(1, 0));
    t.typ("Hi");
    assert_eq!(t.src(), "#set page(width: 10cm)\n\nHi\n");
    let mut t = T::new("");
    t.sel = Selection::caret(Pos::new(0, 0));
    t.typ("First words");
    assert_eq!(t.src(), "First words");
}

#[test]
fn bytes_and_positions_map_both_ways() {
    let src = "= Head\n\nSome *bold* text.\n";
    let e = Editor::new(src);
    let byte = src.find("bold").unwrap();
    let p = e.pos_at_byte(byte).unwrap();
    assert_eq!(p, Pos::new(1, 5));
    assert_eq!(e.byte_at_pos(p), Some(byte));
    assert_eq!(
        e.pos_at_byte(src.find("Head").unwrap() + 2),
        Some(Pos::new(0, 2))
    );
}

#[test]
fn preview_targets_only_the_argument_or_text_under_the_click() {
    let src = "#let report(title: \"\", abstract: [], body) = { upper(title); abstract; body }\n#show: report.with(title: \"Title\", abstract: [Summary])\n\n= Heading\n";
    let e = Editor::new(src);
    assert_eq!(e.page_target(src.find("upper").unwrap()), None);
    assert_eq!(e.page_target(src.find("report.with").unwrap()), None);
    assert_eq!(
        e.page_target(src.find("\"Title\"").unwrap()),
        Some(PageTarget::Field {
            line: 1,
            name: "title".into()
        })
    );
    for text in ["Summary", "Heading"] {
        let byte = src.find(text).unwrap() + 2;
        let Some(PageTarget::Text(p)) = e.page_target(byte) else {
            panic!("no text target for {text}");
        };
        assert_eq!(e.byte_at_pos(p), Some(byte));
    }
}

#[test]
fn line_keys_survive_edits_elsewhere() {
    let mut t = T::new("A\n\nB\n\nC\n").at("B", 1);
    let keys: Vec<u64> = t.e.lines().iter().map(|l| l.key).collect();
    t.typ("b");
    let after: Vec<u64> = t.e.lines().iter().map(|l| l.key).collect();
    assert_eq!(keys, after, "the edited line keeps its key too");
    t.cmd(Command::Split).typ("new");
    let split: Vec<u64> = t.e.lines().iter().map(|l| l.key).collect();
    assert_eq!(split[0], keys[0]);
    assert_eq!(split[3], keys[2]);
}

#[test]
fn typing_a_word_before_a_space() {
    let mut t = T::new("Last paragraph.\n").at("Last", 4);
    t.typ(" one");
    assert_eq!(t.src(), "Last one paragraph.\n");
    assert_eq!(t.texts()[0], "Last one paragraph.");
}

#[test]
fn emptying_a_paragraph_leaves_an_empty_line() {
    let mut t = T::new("One\n\nword\n\nThree\n").at("word", 4);
    t.cmd(Command::DeleteBackward(Unit::Word));
    assert_eq!(t.src(), "One\n\nThree\n");
    assert_eq!(t.texts(), vec!["One", "", "Three"]);
    assert!(t.e.lines()[1].is_phantom());
    t.typ("Two");
    assert_eq!(t.src(), "One\n\nTwo\n\nThree\n");
    // A list item's only text: the item stays, empty.
    let mut t = T::new("- a\n- b\n").at("b", 1);
    t.cmd(Command::DeleteBackward(Unit::Char));
    assert_eq!(t.e.lines().len(), 2);
    t.typ("c");
    assert_eq!(t.src(), "- a\n- c\n");
}

#[test]
fn typing_on_an_atom_line_starts_a_paragraph_after_it() {
    let mut t = T::new("#set text(red)\n\n= Head\n");
    t.sel = Selection::caret(Pos::new(0, 0));
    t.typ("Intro");
    assert_eq!(t.src(), "#set text(red)\n\nIntro\n\n= Head\n");
    assert_eq!(t.caret(), Pos::new(1, 5));
    let mut t = T::new("#figure(image(\"a.png\"))\n\nText\n");
    t.sel = Selection::caret(Pos::new(0, 0));
    t.cmd(Command::Split);
    assert_eq!(t.texts(), vec!["", "", "Text"]);
    assert!(t.e.lines()[1].is_phantom());
}

#[test]
fn backspace_next_to_an_atom_line_selects_it_then_removes_it() {
    let on_atom = |t: &T| matches!(t.e.lines()[t.caret().line].kind, LineKind::Atom(_));
    // After a table (its cells are lines of their own): selected, then removed.
    let src = "Intro\n\n#table(columns: 2, [a], [b])\n\nAfter table\n";
    let mut t = T::new(src).at("After", 0);
    t.cmd(Command::DeleteBackward(Unit::Char));
    assert_eq!(t.src(), src, "selecting it changes nothing");
    assert!(on_atom(&t), "{:?}", t.caret());
    t.cmd(Command::DeleteBackward(Unit::Char));
    assert_eq!(t.src(), "Intro\n\nAfter table\n");
    assert_eq!(t.caret(), Pos::new(0, 5), "at the end of the line before");
    // Delete at the end of the line before one, then again: the caret goes to the line after.
    let mut t = T::new("Before\n\n#figure(image(\"a.png\"))\n\nAfter\n").at("Before", 6);
    t.cmd(Command::DeleteForward(Unit::Char));
    assert!(on_atom(&t), "{:?}", t.caret());
    t.cmd(Command::DeleteForward(Unit::Char));
    assert_eq!(t.src(), "Before\n\nAfter\n");
    assert_eq!(t.caret(), Pos::new(1, 0));
    // Code a host shows as a chip line, removed the same way.
    let mut t = T::new("Dear\n\n#field(data, \"name\")\n\nThanks\n").at("Thanks", 0);
    t.cmd(Command::DeleteBackward(Unit::Char));
    t.cmd(Command::DeleteBackward(Unit::Char));
    assert_eq!(t.src(), "Dear\n\nThanks\n");
    // The only block: an empty line takes its place.
    let mut t = T::new("#figure(image(\"a.png\"))\n");
    t.sel = Selection::caret(Pos::new(0, 0));
    t.cmd(Command::DeleteBackward(Unit::Char));
    assert!(!t.src().contains("figure"), "{}", t.src());
    // The setup (folded away) is not selected.
    let src = "#set text(red)\n\nBody\n";
    let mut t = T::new(src).at("Body", 0);
    t.cmd(Command::DeleteBackward(Unit::Char));
    assert_eq!(t.src(), src);
    assert!(!on_atom(&t));
}

#[test]
fn splitting_a_list_item_keeps_its_nested_content_in_order() {
    let mut t = T::new("- alpha beta\n  - nested\n- next\n").at("beta", 0);
    t.cmd(Command::Split);
    assert_eq!(t.src(), "- alpha\n- beta\n  - nested\n- next\n");
    assert_eq!(t.texts(), vec!["alpha", "beta", "nested", "next"]);
}

#[test]
fn line_breaks_keep_their_source() {
    let mut t = T::new("one\\\ntwo \\ #x three\n").at("three", 5);
    t.typ("!");
    assert_eq!(t.src(), "one\\\ntwo \\ #x three!\n");
}

#[test]
fn typing_after_a_line_break_at_a_lines_end_changes_only_that() {
    // The `\` takes a space before the text, which it would escape. Not the whole grid written
    // anew (#17): the other cell, `*..*` and the indentation as they were.
    let cell = |who: &str, end: &str| {
        format!(
            "  [\n    #text(8pt)[{who}] \\\n    *#field(x, \"{who}\")* \\{end}\n    #lines(a)\n  ],\n"
        )
    };
    let grid = |end: &str| {
        format!(
            "#grid(\n  columns: (1fr, 1fr),\n{}{})\n",
            cell("FROM", ""),
            cell("BILL TO", end)
        )
    };
    let mut t = T::new(&grid("")).at("BILL TO", 12);
    t.typ("W");
    t.typ("e");
    assert_eq!(t.src(), grid(" We"));
    // Deleted again, the space goes too: it shows nothing and the caret cannot reach it.
    t.cmd(Command::DeleteBackward(Unit::Char));
    t.cmd(Command::DeleteBackward(Unit::Char));
    assert_eq!(t.src(), grid(""));
    let mut t = T::new("Text \\\n#f(x)\n").at("Text", 6);
    t.typ("W");
    assert_eq!(t.src(), "Text \\ W\n#f(x)\n");
    // Before a `]` it stays: `\]` would escape the bracket.
    let mut t = T::new("#grid([a \\ W])\n").at("W", 1);
    t.cmd(Command::DeleteBackward(Unit::Char));
    assert_eq!(t.src(), "#grid([a \\ ])\n");
}

#[test]
fn typing_over_a_word_between_spaces_keeps_both() {
    // Deleting the word merges its spaces; the text takes its own space after it (#18).
    for (src, out) in [
        (
            "This is proudly presented to\n",
            "This is Qu presented to\n",
        ),
        (
            "#text(red)[is proudly presented]\n",
            "#text(red)[is Qu presented]\n",
        ),
        ("is proudly *presented* to\n", "is Qu *presented* to\n"),
    ] {
        let mut t = T::new(src).select("proudly", 0, "proudly", 7);
        t.typ("Qu");
        assert_eq!(t.src(), out);
    }
    // Not at a line's end, nor with the space selected too.
    let mut t = T::new("a proudly\n").select("proudly", 0, "proudly", 7);
    t.typ("Q");
    assert_eq!(t.src(), "a Q\n");
    let mut t = T::new("a proudly b\n").select("proudly", 0, "proudly", 8);
    t.typ("Q");
    assert_eq!(t.src(), "a Qb\n");
}

#[test]
fn replacing_the_first_word_keeps_the_space_after_it() {
    // At the start of a line, deleting the word alone drops the leading space (#29).
    let mut t = T::new("Lorem ipsum dolor sit amet.\n").select("Lorem", 0, "Lorem", 5);
    t.typ("Today");
    assert_eq!(t.src(), "Today ipsum dolor sit amet.\n");
    assert_eq!(t.caret(), Pos::new(0, 5));

    let src = "#show: report.with(title: [Chemistry Department])\n\nBody.\n";
    let mut t = T::new(src).select("Chemistry", 0, "Chemistry", 9);
    t.typ("Physics");
    assert_eq!(
        t.src(),
        "#show: report.with(title: [Physics Department])\n\nBody.\n"
    );

    let mut t = T::new("Lorem ipsum\n").select("Lorem", 0, "Lorem", 5);
    t.cmd(Command::Paste {
        typst: "*Today*".into(),
    });
    assert_eq!(t.src(), "*Today* ipsum\n");
    assert_eq!(t.caret(), Pos::new(0, 5));

    // Selecting the separator too removes it.
    let mut t = T::new("Lorem ipsum\n").select("Lorem", 0, "Lorem", 6);
    t.typ("Today");
    assert_eq!(t.src(), "Todayipsum\n");
}

#[test]
fn pasting_text_with_blank_lines_splits_once_per_break() {
    // Blank lines are one paragraph break (#27): the rest of the line joins the last part.
    for text in [
        "one\n\ntwo",
        "one\ntwo",
        "one\n\n\n  \ntwo",
        "one\r\n\r\ntwo",
    ] {
        let mut t = T::new("is proudly presented\n").at("proudly", 0);
        t.cmd(Command::insert(text));
        assert_eq!(t.src(), "is one\n\ntwoproudly presented\n", "{text:?}");
        t.typ("Q");
        assert_eq!(t.src(), "is one\n\ntwoQproudly presented\n", "{text:?}");
    }
    let mut t = T::new("#text(red)[is proudly presented]\n").at("proudly", 0);
    t.cmd(Command::insert("one\n\ntwo"));
    assert_eq!(
        t.src(),
        "#text(red)[is one]\n\n#text(red)[twoproudly presented]\n"
    );
}

#[test]
fn pasting_over_a_word_between_spaces_keeps_both() {
    // As typing (#18), for a pasted fragment (#23): the space after the word stays.
    for (src, paste, out) in [
        ("is proudly presented\n", "*bold*", "is *bold* presented\n"),
        ("is proudly presented\n", " *bold*", "is *bold* presented\n"),
        ("is proudly presented\n", "plain", "is plain presented\n"),
        (
            "#text(red)[is proudly presented]\n",
            "*bold*",
            "#text(red)[is ]*bold*#text(red)[ presented]\n",
        ),
    ] {
        let mut t = T::new(src).select("proudly", 0, "proudly", 7);
        t.cmd(Command::Paste {
            typst: paste.into(),
        });
        assert_eq!(t.src(), out, "{paste}");
        // The caret is after the paste, before the space.
        t.typ("Q");
        assert!(
            t.src().contains("boldQ*") || t.src().contains("plainQ presented"),
            "{}",
            t.src()
        );
    }
}

#[test]
fn tab_nests_the_empty_item_enter_opened() {
    // Enter, Tab, type (#19): the new item nests before it has text, tightly under the one
    // above, with the marker of the items already nested there; Shift+Tab lifts it back.
    for (src, keys, out) in [
        ("- New para\n", "T", "- New para\n  - N\n"),
        ("+ New para\n", "T", "+ New para\n  + N\n"),
        ("- a\n  + b\n", "T", "- a\n  + b\n    + N\n"),
        ("- a\n  + b\n- c\n", "T", "- a\n  + b\n- c\n  - N\n"),
        ("- a\n", "TT", "- a\n  - N\n"),
        ("- a\n", "TS", "- a\n- N\n"),
        ("- a\n  - b\n", "S", "- a\n  - b\n- N\n"),
        ("- a\n  - b\n- c\n", "S", "- a\n  - b\n- c\n- N\n"),
    ] {
        let last = src.trim_end().rsplit(' ').next().unwrap();
        let mut t = T::new(src).at(last, last.chars().count() as isize);
        t.cmd(Command::Split);
        for k in keys.chars() {
            t.cmd(if k == 'T' {
                Command::Indent
            } else {
                Command::Outdent
            });
        }
        t.typ("N");
        assert_eq!(t.src(), out, "{src:?} {keys}");
    }
}

#[test]
fn tab_nests_list_items_and_shift_tab_lifts_them() {
    let mut t = T::new("- a\n- b\n  - c\n- d\n").at("b", 0);
    t.cmd(Command::Indent);
    assert_eq!(t.src(), "- a\n  - b\n    - c\n- d\n");
    t.cmd(Command::Outdent);
    assert_eq!(t.src(), "- a\n- b\n  - c\n- d\n");
    // The first item of a list has nothing to nest under.
    let mut t = T::new("- a\n- b\n").at("a", 0);
    t.cmd(Command::Indent);
    assert_eq!(t.src(), "- a\n- b\n");
}

#[test]
fn outdenting_keeps_the_following_siblings_after_the_item() {
    let mut t = T::new("+ one\n  + a\n  + b\n  + c\n+ two\n").at("b", 0);
    t.cmd(Command::Outdent);
    assert_eq!(t.src(), "+ one\n  + a\n+ b\n  + c\n+ two\n");
}

#[test]
fn tab_on_a_selection_nests_every_item_in_it() {
    let mut t = T::new("- a\n- b\n- c\n").select("b", 0, "c", 1);
    t.cmd(Command::Indent);
    assert_eq!(t.src(), "- a\n  - b\n  - c\n");
    t.cmd(Command::Outdent);
    assert_eq!(t.src(), "- a\n- b\n- c\n");
}

#[test]
fn table_cells_are_editable_lines() {
    let src = "#table(\n  columns: 2,\n  table.header[*A*][B],\n  [one], [],\n)\n";
    let mut t = T::new(src);
    let lines = t.e.lines();
    let LineKind::Atom(a) = &lines[0].kind else {
        panic!("{:?}", lines[0].kind)
    };
    let shape = a.table.as_ref().expect("a grid");
    assert_eq!(shape.columns, 2);
    assert_eq!(shape.cells.len(), 4);
    assert!(shape.cells[0].header && !shape.cells[2].header);
    assert_eq!(t.texts()[1..5], ["A", "B", "one", ""]);
    // Typing in a cell edits only that cell.
    t = t.at("one", 3);
    t.typ("!");
    assert_eq!(
        t.src(),
        "#table(\n  columns: 2,\n  table.header[*A*][B],\n  [one!], [],\n)\n"
    );
    // An empty cell takes typing too.
    t.sel = Selection::caret(Pos::new(4, 0));
    t.typ("two");
    assert_eq!(
        t.src(),
        "#table(\n  columns: 2,\n  table.header[*A*][B],\n  [one!], [two],\n)\n"
    );
    // Backspace at the start of a cell does not join it with the cell before.
    let before = t.src().to_owned();
    t = t.at("two", 0);
    t.cmd(Command::DeleteBackward(Unit::Char));
    assert_eq!(t.src(), before);
    // Emptying a cell leaves `[]`.
    t = t.select("two", 0, "two", 3);
    t.cmd(Command::DeleteBackward(Unit::Char));
    assert!(t.src().contains("[one!], [],"), "{}", t.src());
}

#[test]
fn figure_tables_and_captions_are_editable() {
    let src = "#figure(\n  table(columns: (1fr, auto), [a], [b]),\n  caption: [The caption],\n)\n";
    let mut t = T::new(src).at("caption", 7);
    assert_eq!(t.texts()[1..4], ["a", "b", "The caption"]);
    t.typ("!");
    assert!(t.src().contains("caption: [The caption!]"), "{}", t.src());
    t = t.at("b", 1);
    t.typ("c");
    assert!(t.src().contains("[a], [bc]"), "{}", t.src());
}

const TABLE: &str = "#table(\n  columns: (1fr, auto),\n  table.header[*A*][*B*],\n  [a1], [b1],\n  [a2], [b2],\n)\n";

#[test]
fn rows_are_added_and_removed_in_the_table_layout() {
    let mut t = T::new(TABLE).at("a1", 1);
    t.cmd(Command::Table(TableOp::AddRow { above: false }));
    assert_eq!(
        t.src(),
        "#table(\n  columns: (1fr, auto),\n  table.header[*A*][*B*],\n  [a1], [b1],\n  [], [],\n  [a2], [b2],\n)\n"
    );
    // The caret is in the new row's cell, ready for typing.
    t.typ("new");
    assert!(
        t.src().contains("  [a1], [b1],\n  [new], [],\n"),
        "{}",
        t.src()
    );
    t.cmd(Command::Table(TableOp::DeleteRow));
    assert_eq!(t.src(), TABLE);
    t = t.at("a2", 0);
    t.cmd(Command::Table(TableOp::AddRow { above: true }));
    assert!(
        t.src().contains("[a1], [b1],\n  [], [],\n  [a2], [b2],\n)"),
        "{}",
        t.src()
    );
    // Below the header: a first body row.
    let mut t = T::new(TABLE).at("A", 0);
    t.cmd(Command::Table(TableOp::AddRow { above: false }));
    assert!(
        t.src()
            .contains("table.header[*A*][*B*],\n  [], [],\n  [a1]"),
        "{}",
        t.src()
    );
    t.cmd(Command::Undo);
    t = t.at("A", 0);
    t.cmd(Command::Table(TableOp::DeleteRow));
    assert_eq!(
        t.src(),
        "#table(\n  columns: (1fr, auto),\n  [a1], [b1],\n  [a2], [b2],\n)\n"
    );
}

#[test]
fn columns_are_added_and_removed_in_every_row() {
    let mut t = T::new(TABLE).at("b1", 0);
    t.cmd(Command::Table(TableOp::AddColumn { left: false }));
    assert_eq!(
        t.src(),
        "#table(\n  columns: (1fr, auto, auto),\n  table.header[*A*][*B*][],\n  [a1], [b1], [],\n  [a2], [b2], [],\n)\n"
    );
    t.typ("c1");
    assert!(t.src().contains("[a1], [b1], [c1],"), "{}", t.src());
    t = t.at("a2", 0);
    t.cmd(Command::Table(TableOp::DeleteColumn));
    assert_eq!(
        t.src(),
        "#table(\n  columns: (auto, auto),\n  table.header[*B*][],\n  [b1], [c1],\n  [b2], [],\n)\n"
    );
    t = t.at("b2", 0);
    t.cmd(Command::Table(TableOp::AddColumn { left: true }));
    assert!(
        t.src().contains(
            "columns: (auto, auto, auto),\n  table.header[][*B*][],\n  [], [b1], [c1],\n"
        ),
        "{}",
        t.src()
    );
    // A plain count and a repeated size.
    let mut t = T::new("#table(columns: 2, [a], [b])\n").at("a", 0);
    t.cmd(Command::Table(TableOp::AddColumn { left: true }));
    assert_eq!(t.src(), "#table(columns: 3, [], [a], [b])\n");
    let mut t = T::new("#table(columns: (auto,) * 2, [a], [b])\n").at("b", 0);
    t.cmd(Command::Table(TableOp::DeleteColumn));
    assert_eq!(t.src(), "#table(columns: (auto,) * 1, [a])\n");
}

#[test]
fn table_edits_preserve_comments_with_parentheses() {
    let src = "#table(
  columns: (12cm),
  // signature line on the tall (odd-indexed) rows
  stroke: (x, y) => if calc.odd(y) { (bottom: 0.6pt) },
  /* ) */ [Tutor], [Author],
);\n";
    let mut t = T::new(src).at("Tutor", 0);
    assert!(t.e.can_edit_table(t.caret()));
    t.cmd(Command::Table(TableOp::AddRow { above: false }));
    assert_eq!(t.src(), src.replace("[Tutor]", "[Tutor], []"));
    t.cmd(Command::Table(TableOp::DeleteRow));
    assert_eq!(t.src(), src);
    t.cmd(Command::Table(TableOp::AddColumn { left: false }));
    assert_eq!(
        t.src(),
        src.replace("(12cm)", "(12cm, auto)")
            .replace("[Tutor], [Author]", "[Tutor], [], [Author], []")
    );
}

#[test]
fn table_edits_exclude_cells_after_the_closing_parenthesis() {
    for src in [
        "#table(columns: 2 /* ) */)[one][two]\n",
        "#table(columns: 2, [one])[two];\n",
    ] {
        let mut t = T::new(src).at("one", 0);
        assert!(!t.e.can_edit_table(t.caret()), "{src}");
        assert!(matches!(
            t.e.apply(t.sel, Command::Table(TableOp::AddColumn { left: false })),
            Err(EditError::NotEditable)
        ));
        assert_eq!(t.src(), src);
    }
}

#[test]
fn tab_moves_between_cells_and_adds_a_row_at_the_end() {
    let mut t = T::new(TABLE).at("a1", 0);
    t.cmd(Command::Indent);
    t.typ("!");
    assert!(t.src().contains("[a1], [!b1],"), "{}", t.src());
    t.cmd(Command::Outdent);
    t.typ("?");
    assert!(t.src().contains("[?a1], [!b1],"), "{}", t.src());
    t = t.at("b2", 2);
    t.cmd(Command::Indent);
    t.typ("c");
    assert!(
        t.src().contains("[a2], [b2],\n  [c], [],\n)"),
        "{}",
        t.src()
    );
}

#[test]
fn template_fields_are_listed_and_set() {
    let src = "#show: report.with(\n  title: \"A \\\"quoted\\\" title\",\n  draft: true,\n  abstract: [Short.],\n  authors: (\"A\", \"B\"),\n)\n\nBody.\n";
    let mut t = T::new(src);
    let ts = t.e.templates();
    assert_eq!(ts.len(), 1);
    assert_eq!(ts[0].name, "report");
    let f = &ts[0].fields;
    assert_eq!(
        f[0],
        Field {
            name: "title".into(),
            value: FieldValue::Text("A \"quoted\" title".into())
        }
    );
    assert_eq!(f[1].value, FieldValue::Bool(true));
    assert_eq!(f[2].value, FieldValue::Content);
    use crate::value::Value;
    assert_eq!(
        f[3].value,
        FieldValue::Data(Value::Array(vec![
            Value::Str("A".into()),
            Value::Str("B".into())
        ]))
    );
    let line = ts[0].line;
    t.cmd(Command::SetField {
        line,
        name: "title".into(),
        value: FieldValue::Text("New \\ title".into()),
    });
    t.cmd(Command::SetField {
        line,
        name: "draft".into(),
        value: FieldValue::Bool(false),
    });
    assert_eq!(
        t.src(),
        "#show: report.with(\n  title: \"New \\\\ title\",\n  draft: false,\n  abstract: [Short.],\n  authors: (\"A\", \"B\"),\n)\n\nBody.\n"
    );
    // Content arguments are lines after the template's, labelled with their name.
    let LineKind::Atom(a) = &t.e.lines()[line].kind else {
        panic!()
    };
    assert_eq!(
        a.holes,
        vec![HoleShape {
            name: Some("abstract".into()),
            lines: 1
        }]
    );
    t = t.at("Short", 6);
    t.typ(" Longer.");
    assert!(
        t.src().contains("abstract: [Short. Longer.],"),
        "{}",
        t.src()
    );
}

#[test]
fn inserting_a_table_puts_the_caret_in_its_first_cell() {
    let mut t = T::new("Intro.\n\nOutro.\n").at("Intro", 2);
    t.cmd(Command::InsertBlock(NewBlock::Table {
        columns: 2,
        rows: 2,
        header: true,
    }));
    assert_eq!(
        t.src(),
        "Intro.\n\n#table(\n  columns: (1fr,) * 2,\n  table.header([], []),\n  [], [],\n  [], [],\n)\n\nOutro.\n"
    );
    t.typ("Name");
    t.cmd(Command::Indent);
    t.typ("Value");
    assert!(
        t.src().contains("table.header([Name], [Value]),"),
        "{}",
        t.src()
    );
    // The new table takes row and column edits.
    t.cmd(Command::Table(TableOp::AddColumn { left: false }));
    assert!(
        t.src()
            .contains("columns: (1fr,) * 3,\n  table.header([Name], [Value], []),\n  [], [], [],"),
        "{}",
        t.src()
    );
}

#[test]
fn inserting_blocks_in_an_empty_line_and_after_a_list() {
    // An empty line (Enter at the end) is where the block goes.
    let mut t = T::new("Intro.\n").at("Intro", 6);
    t.cmd(Command::Split);
    t.cmd(Command::InsertBlock(NewBlock::PageBreak));
    assert_eq!(t.src(), "Intro.\n\n#pagebreak()\n");
    // Typing on the page break's line starts a paragraph after it.
    t.typ("Next");
    assert_eq!(t.src(), "Intro.\n\n#pagebreak()\n\nNext\n");
    // In a list item: after the item, not inside it.
    let mut t = T::new("- a\n- b\n").at("a", 1);
    t.cmd(Command::InsertBlock(NewBlock::Image {
        path: "img/x.png".into(),
        figure: false,
    }));
    assert_eq!(t.src(), "- a\n\n#image(\"img/x.png\")\n\n- b\n");
}

#[test]
fn an_image_figure_takes_its_caption_next() {
    let mut t = T::new("Text.\n").at("Text", 0);
    t.cmd(Command::InsertBlock(NewBlock::Image {
        path: "a \"b\".png".into(),
        figure: true,
    }));
    t.typ("A picture");
    assert_eq!(
        t.src(),
        "Text.\n\n#figure(\n  image(\"a \\\"b\\\".png\", width: 80%),\n  caption: [A picture],\n)\n"
    );
}

#[test]
fn links_wrap_the_selection_or_go_in_at_the_caret() {
    let mut t = T::new("See the docs here.\n").select("docs", 0, "docs", 4);
    t.cmd(Command::SetLink(Some("https://typst.app/docs".into())));
    assert_eq!(
        t.src(),
        "See the #link(\"https://typst.app/docs\")[docs] here.\n"
    );
    assert_eq!(
        t.e.link_at(t.sel).as_deref(),
        Some("https://typst.app/docs")
    );
    t.cmd(Command::SetLink(None));
    assert_eq!(t.src(), "See the docs here.\n");
    let mut t = T::new("Site: \n").at("Site:", 6);
    t.cmd(Command::SetLink(Some("https://example.com".into())));
    assert_eq!(t.src(), "Site: https://example.com\n");
    t.typ(" ok");
    assert_eq!(t.src(), "Site: https://example.com ok\n");
}

#[test]
fn typing_over_the_start_of_a_link_keeps_the_destination() {
    let src = "Founder of Les Amateurs (#link(\"https://amateurs.team\")[amateurs.team]), based in Paris.\n";
    let mut t = T::new(src).select("amateurs", 0, "amateurs", 8);
    t.typ("experts");
    assert_eq!(
        t.src(),
        "Founder of Les Amateurs (#link(\"https://amateurs.team\")[experts.team]), based in Paris.\n"
    );
    assert_eq!(t.caret(), t.pos(".team", 0));

    let mut t = T::new("See #link(\"https://typst.app\")[old docs].\n").select("old", 0, "old", 3);
    t.typ("new");
    assert_eq!(t.src(), "See #link(\"https://typst.app\")[new docs].\n");
}

#[test]
fn replacing_a_link_label_keeps_typing_inside_until_the_caret_moves() {
    let mut t =
        T::new("See #link(\"https://typst.app\")[docs] here.\n").select("docs", 4, "docs", 0);
    t.typ("guide");
    assert_eq!(t.src(), "See #link(\"https://typst.app\")[guide] here.\n");

    t.e.select(Selection::caret(t.pos("guide", 0)));
    t = t.at("guide", 5);
    t.typ("!");
    assert_eq!(t.src(), "See #link(\"https://typst.app\")[guide]! here.\n");
}

#[test]
fn ordinary_typing_at_link_edges_and_across_them_stays_outside() {
    let src = "See #link(\"https://typst.app\")[docs] here.\n";
    let mut t = T::new(src).at("docs", 0);
    t.typ("(");
    t = t.at("docs", 4);
    t.typ(")");
    assert_eq!(t.src(), "See (#link(\"https://typst.app\")[docs]) here.\n");

    let mut t = T::new(src).select("docs", 2, "here", 4);
    t.typ("ne");
    assert_eq!(t.src(), "See #link(\"https://typst.app\")[do]ne.\n");
}

#[test]
fn linking_the_start_of_a_list_item() {
    let mut t =
        T::new("- Rich text\n- Live pages, re-rendered\n- Jumping\n").select("Live", 0, "Live", 4);
    t.cmd(Command::SetLink(Some("https://typst.app".into())));
    assert_eq!(
        t.src(),
        "- Rich text\n- #link(\"https://typst.app\")[Live] pages, re-rendered\n- Jumping\n"
    );
}

fn rule(func: &str, name: &str, value: Option<&str>) -> Command {
    Command::SetRuleArg {
        func: func.into(),
        name: name.into(),
        value: value.map(Into::into),
    }
}

#[test]
fn settings_edit_the_preamble_rule_in_place() {
    let mut t = T::new("#import \"x.typ\": y\n#set page(paper: \"a4\") // A4\n#set text(lang: \"en\")\n\n= Title\n\nBody.\n").at("Body", 2);
    assert_eq!(
        t.e.rule("page"),
        Some(vec![("paper".into(), "\"a4\"".into())])
    );
    assert_eq!(t.e.rule("par"), None);
    t.cmd(rule("page", "margin", Some("2cm")));
    t.cmd(rule("text", "size", Some("11pt")));
    assert_eq!(
        t.src(),
        "#import \"x.typ\": y\n#set page(paper: \"a4\", margin: 2cm) // A4\n#set text(lang: \"en\", size: 11pt)\n\n= Title\n\nBody.\n"
    );
    // A rule the document lacks goes after the others; the caret stays in its paragraph.
    t.cmd(rule("par", "justify", Some("true")));
    assert_eq!(
        t.src(),
        "#import \"x.typ\": y\n#set page(paper: \"a4\", margin: 2cm) // A4\n#set text(lang: \"en\", size: 11pt)\n#set par(justify: true)\n\n= Title\n\nBody.\n"
    );
    t.typ("X");
    assert!(t.src().ends_with("BoXdy.\n"), "{}", t.src());
    t.cmd(rule("page", "paper", None));
    assert!(
        t.src().contains("#set page(margin: 2cm) // A4\n"),
        "{}",
        t.src()
    );
    // Not an expression: refused.
    assert!(
        t.e.apply(t.sel, rule("text", "size", Some("11pt)")))
            .is_err()
    );
    t.cmd(Command::Undo);
    assert!(
        t.src().contains("#set page(paper: \"a4\", margin: 2cm)"),
        "{}",
        t.src()
    );
}

#[test]
fn settings_without_a_preamble() {
    let mut t = T::new("= Title\n\nBody.\n").at("Body", 0);
    t.cmd(rule("text", "font", Some("\"Libertinus Serif\"")));
    t.cmd(rule("page", "numbering", Some("\"1\"")));
    assert_eq!(
        t.src(),
        "#set text(font: \"Libertinus Serif\")\n#set page(numbering: \"1\")\n\n= Title\n\nBody.\n"
    );
    // A page rule goes before a template, text and paragraph rules after it.
    let mut t = T::new("#show: report.with(title: \"T\")\n\nBody.\n").at("Body", 0);
    t.cmd(rule("page", "margin", Some("2cm")));
    t.cmd(rule("par", "leading", Some("0.8em")));
    assert_eq!(
        t.src(),
        "#set page(margin: 2cm)\n#show: report.with(title: \"T\")\n#set par(leading: 0.8em)\n\nBody.\n"
    );
    assert!(t.e.has_template());
}

#[test]
fn a_rule_left_empty_goes() {
    let mut t = T::new("#set page(margin: 2cm)\n#set par(justify: true)\n\nBody.\n").at("Body", 2);
    t.cmd(rule("par", "justify", None));
    assert_eq!(t.src(), "#set page(margin: 2cm)\n\nBody.\n");
    t.typ("X");
    assert_eq!(t.src(), "#set page(margin: 2cm)\n\nBoXdy.\n");
    t.cmd(rule("page", "margin", None));
    assert_eq!(t.src(), "BoXdy.\n");
    // Not one with other arguments.
    let mut t = T::new("#set text(red)\n\nBody.\n").at("Body", 0);
    t.cmd(rule("text", "size", Some("12pt")));
    t.cmd(rule("text", "size", None));
    assert_eq!(t.src(), "#set text(red)\n\nBody.\n");
}

#[test]
fn template_field_ranges_skip_names_and_comments() {
    let src = r#"// 🧾
#show: invar.invoice.with(
  title: "Café",
  taxes: /* rates */ (
    "VAT": 20%,
  ),
  logo: image("印.png"),
)
"#;
    let e = Editor::new(src);
    let line = e.templates()[0].line;
    let taxes = e.field_range(line, "taxes", &[]).unwrap();
    assert_eq!(&src[taxes], "(\n    \"VAT\": 20%,\n  )");
    let logo = e.field_range(line, "logo", &[]).unwrap();
    assert_eq!(&src[logo], "image(\"印.png\")");
    assert_eq!(e.field_range(line, "missing", &[]), None);
}

#[test]
fn nested_template_field_ranges_follow_edits() {
    use crate::value::{Step::*, ValueEdit};
    let mut t = T::new(
        r#"#show: invoice.with(
  rows: (
    (name: "A", rates: (vat(),)),
    (name: "B", rates: (vat(), /* 税 */ vat())),
  ),
)
"#,
    );
    let line = t.e.templates()[0].line;
    let path = [Index(1), Key("rates".into()), Index(1)];
    let check = |t: &T| {
        let start = t.src().rfind("vat()").unwrap();
        assert_eq!(
            t.e.field_range(line, "rows", &path),
            Some(start..start + "vat()".len())
        );
    };
    check(&t);
    t.cmd(Command::EditField {
        line,
        name: "rows".into(),
        edit: ValueEdit::SetStr(vec![Index(0), Key("name".into())], "Café 🧾".into()),
    });
    check(&t);
    assert_eq!(
        t.e.field_range(line, "rows", &[Index(2)]),
        t.e.field_range(line, "rows", &[])
    );
}

#[test]
fn template_dates_edit_only_their_literals() {
    use crate::value::{Step::Index, Value, ValueEdit::*, parse_date};
    let src = r#"#show: invoice.with(
  date: datetime(year: 2026, month: 09, day: 01),
  issued: (
    datetime(
      day: 1, // day first
      year: /* 🧾 */ 2026,
      month: 9,
    ),
    "[day] [month repr:long] [year]",
  ),
  reversed: ("[year]", /* keep */ datetime(month: 9, day: 1, year: 2026)),
  computed: (datetime(year: 2025 + 1, month: 9, day: 1), "[day]"),
  today: datetime.today(),
)"#;
    let mut t = T::new(src);
    let tpl = t.e.templates().remove(0);
    let old = Value::Date(parse_date("2026-09-01").unwrap());
    assert_eq!(tpl.fields[0].value, FieldValue::Data(old));
    assert!(matches!(&tpl.fields[4].value, FieldValue::Other(_)));
    let edit = |name: &str, edit| Command::EditField {
        line: tpl.line,
        name: name.into(),
        edit,
    };
    let date = parse_date("2028-02-29").unwrap();
    t.cmd(edit("date", SetDate(vec![], date)));
    t.cmd(edit("issued", SetDate(vec![Index(0)], date)));
    t.cmd(edit("reversed", SetDate(vec![Index(1)], date)));
    t.cmd(edit("reversed", SetStr(vec![Index(0)], "[month]".into())));
    assert_eq!(
        t.src(),
        src.replace("2026, month: 09, day: 01", "2028, month: 02, day: 29")
            .replace("day: 1, //", "day: 29, //")
            .replace("*/ 2026,\n      month: 9", "*/ 2028,\n      month: 2")
            .replace(
                "month: 9, day: 1, year: 2026",
                "month: 2, day: 29, year: 2028"
            )
            .replace("(\"[year]\",", "(\"[month]\",")
    );
    let path = vec![Index(0)];
    let range = t.e.field_range(tpl.line, "computed", &path).unwrap();
    assert_eq!(
        &t.src()[range],
        "datetime(year: 2025 + 1, month: 9, day: 1)"
    );
    assert!(
        t.e.apply(t.sel, edit("computed", SetDate(path, date)))
            .is_err()
    );
}

#[test]
fn a_format_only_date_can_be_restored_and_undone() {
    use crate::value::{ValueEdit::SetDate, parse_date};
    let src = r#"#show: invar.invoice.with(date: ("[day] [month repr:long] [year]",), due: 14)"#;
    let mut t = T::new(src);
    let line = t.e.templates()[0].line;
    t.cmd(Command::EditField {
        line,
        name: "date".into(),
        edit: SetDate(vec![], parse_date("2026-09-01").unwrap()),
    });
    assert_eq!(
        t.src(),
        src.replace(",)", ", datetime(year: 2026, month: 9, day: 1),)")
    );
    t.cmd(Command::Undo);
    assert_eq!(t.src(), src);
}

#[test]
fn list_fields_of_a_template() {
    use crate::value::{Step, Value, ValueEdit};
    let src = "#show: paper.with(\n  title: \"T\",\n  authors: (\n    (name: \"A\", email: \"a@x\"),\n  ),\n  keywords: (\"x\", \"y\"),\n)\n\nBody.\n";
    let mut t = T::new(src).at("Body", 0);
    let tpl = t.e.templates().remove(0);
    let authors = tpl.fields.iter().find(|f| f.name == "authors").unwrap();
    assert_eq!(
        authors.value,
        FieldValue::Data(Value::Array(vec![Value::Dict(vec![
            ("name".into(), Value::Str("A".into())),
            ("email".into(), Value::Str("a@x".into())),
        ])]))
    );
    let edit = |name: &str, edit| Command::EditField {
        line: tpl.line,
        name: name.into(),
        edit,
    };
    t.cmd(edit("authors", ValueEdit::Push(vec![])));
    t.cmd(edit(
        "authors",
        ValueEdit::SetStr(vec![Step::Index(1), Step::Key("name".into())], "B".into()),
    ));
    t.cmd(edit("keywords", ValueEdit::Remove(vec![Step::Index(0)])));
    assert_eq!(
        t.src(),
        "#show: paper.with(\n  title: \"T\",\n  authors: (\n    (name: \"A\", email: \"a@x\"),\n    (name: \"B\", email: \"\"),\n  ),\n  keywords: (\"y\",),\n)\n\nBody.\n"
    );
    // Typing a name is one undo step.
    t.cmd(edit(
        "authors",
        ValueEdit::SetStr(vec![Step::Index(1), Step::Key("email".into())], "b".into()),
    ));
    t.cmd(edit(
        "authors",
        ValueEdit::SetStr(vec![Step::Index(1), Step::Key("email".into())], "b@".into()),
    ));
    t.cmd(Command::Undo);
    assert!(
        t.src().contains("(name: \"B\", email: \"\")"),
        "{}",
        t.src()
    );
}

#[test]
fn list_fields_rebuild_blank_records_after_the_last_removal() {
    use crate::value::{Step::Index, Value, ValueEdit::*};
    let mut t = T::new(
        r#"#show: invoice.with(payment: (("FIELD": "ENTRY",),),)
#show: stagehand.with(chapter-settings: ((title: auto, numbering: "I", pagebreak: true), (title: auto, numbering: "1", pagebreak: true)),)"#,
    );
    let templates = t.e.templates();
    let payment = |edit| Command::EditField {
        line: templates[0].line,
        name: "payment".into(),
        edit,
    };
    let chapters = |edit| Command::EditField {
        line: templates[1].line,
        name: "chapter-settings".into(),
        edit,
    };
    t.cmd(chapters(Remove(vec![Index(0)])));
    t.cmd(chapters(Remove(vec![Index(0)])));
    t.cmd(payment(Remove(vec![Index(0)])));
    assert!(t.src().contains("payment: ()"));
    t.cmd(Command::Undo).cmd(Command::Redo);
    t.cmd(payment(Push(vec![]))).cmd(payment(Push(vec![])));
    assert!(
        t.src()
            .contains(r#"payment: (("FIELD": ""), ("FIELD": ""))"#)
    );
    assert!(!t.src().contains("ENTRY"));
    assert!(matches!(
        &t.e.templates()[0].fields[0].value,
        FieldValue::Data(Value::Array(v)) if matches!(v[0], Value::Dict(_))
    ));
    t.cmd(chapters(Push(vec![])));
    t.cmd(Command::Undo);
    t.cmd(chapters(Push(vec![]))).cmd(chapters(Push(vec![])));
    let blank = r#"(title: auto, numbering: "", pagebreak: false)"#;
    assert!(
        t.src()
            .contains(&format!("chapter-settings: ({blank}, {blank})"))
    );
}

#[test]
fn invoice_fields_reveal_code_and_remember_empty_lists_after_a_rename() {
    use crate::value::{Step::*, Value, ValueEdit::*};
    let src = r#"#show: invoice.with(
  due: 14, // days
  sender: (name: "A", "Phone": "555", "VAT \"A\"": vat(2), rows: (("Item 1": 10,),)),
)

Body."#;
    let mut t = T::new(src);
    let tpl = t.e.templates().remove(0);
    assert_eq!(tpl.fields[0].value, FieldValue::Data(Value::Int(14)));
    let sender = |edit| Command::EditField {
        line: tpl.line,
        name: "sender".into(),
        edit,
    };
    t.cmd(Command::EditField {
        line: tpl.line,
        name: "due".into(),
        edit: SetInt(vec![], 30),
    });
    t.cmd(sender(SetStr(vec![Key("Phone".into())], "☎️ 555".into())));
    t.cmd(sender(Remove(vec![Key("rows".into()), Index(0)])));
    t.cmd(sender(Rename(vec![Key("rows".into())], "New rows".into())));
    let rows = Key("New rows".into());
    assert!(t.e.has_blank_item(tpl.line, "sender", std::slice::from_ref(&rows)));
    t.cmd(sender(Push(vec![rows.clone()])));
    t.cmd(sender(SetInt(
        vec![rows, Index(0), Key("Item 1".into())],
        360,
    )));
    assert_eq!(
        t.src(),
        src.replace("14", "30")
            .replace("555", "☎️ 555")
            .replace("rows:", r#""New rows":"#)
            .replace("10,", "360")
    );
    let range =
        t.e.field_range(tpl.line, "sender", &[Key("VAT \"A\"".into())])
            .unwrap();
    assert_eq!(&t.src()[range], "vat(2)");
}

#[test]
fn nested_list_fields_follow_their_record_when_a_sibling_is_removed() {
    use crate::value::{Step::*, ValueEdit::*};
    let mut t = T::new(
        r#"#show: demo.with(groups: ((rows: ((id: "a"),)), (rows: ((name: "b", note: [secret], tags: ("x",)),))))"#,
    );
    let line = t.e.templates()[0].line;
    let groups = |edit| Command::EditField {
        line,
        name: "groups".into(),
        edit,
    };
    let rows = Key("rows".into());
    for i in [0, 1] {
        t.cmd(groups(Remove(vec![Index(i), rows.clone(), Index(0)])));
    }
    t.cmd(groups(Remove(vec![Index(0)])));
    t.cmd(groups(Push(vec![Index(0), rows])));
    assert_eq!(
        t.src(),
        r#"#show: demo.with(groups: ((rows: ((name: "", note: [], tags: ()),)),))"#
    );
}

#[test]
fn empty_list_fields_are_local_to_the_template_and_source_version() {
    use crate::value::{Step::Index, ValueEdit::*};
    let mut t = T::new(
        "#show: demo.with(entries: ((name: \"A\"),), tags: (\"t\",))\n#show: demo.with(entries: ())",
    );
    let templates = t.e.templates();
    let edit = |line, name: &str, edit| Command::EditField {
        line,
        name: name.into(),
        edit,
    };
    let first = templates[0].line;
    let second = templates[1].line;
    t.cmd(edit(first, "entries", Remove(vec![Index(0)])));
    t.cmd(edit(first, "tags", Remove(vec![Index(0)])));
    assert!(t.e.has_blank_item(first, "entries", &[]));
    assert!(!t.e.has_blank_item(second, "entries", &[]));
    assert!(!Editor::new(t.src()).has_blank_item(first, "entries", &[]));
    t.cmd(edit(first, "tags", Push(vec![])));
    t.cmd(edit(second, "entries", Push(vec![])));
    assert!(t.src().contains("tags: (\"\",)"));
    assert!(t.src().ends_with("entries: (\"\",))"));
    t.e.set_text("#show: demo.with(entries: ())", t.sel);
    assert!(!t.e.has_blank_item(first, "entries", &[]));
    t.cmd(Command::Undo);
    t.cmd(edit(first, "entries", Push(vec![])));
    assert!(t.src().contains("entries: ((name: \"\"),)"));
}

#[test]
fn table_column_widths() {
    use crate::editor::ColumnWidth::*;
    let widths = |src: &str| {
        let t = T::new(src);
        t.e.lines()
            .iter()
            .find_map(|l| match &l.kind {
                LineKind::Atom(a) => a.table.as_ref().map(|t| t.widths.clone()),
                _ => None,
            })
            .unwrap()
    };
    assert_eq!(widths("#table(columns: 2, [a], [b])\n"), [Auto, Auto]);
    assert_eq!(
        widths("#table(columns: (1fr,) * 3, [a], [b], [c])\n"),
        [Fr(1.0), Fr(1.0), Fr(1.0)]
    );
    assert_eq!(
        widths("#table(columns: (2cm, 30%, auto, 2fr), [a], [b], [c], [d])\n"),
        [Pt(72.0 / 2.54 * 2.0), Ratio(0.3), Auto, Fr(2.0)]
    );
    assert_eq!(widths("#table([a], [b])\n"), [Auto]);
}

#[test]
fn inserted_blocks_go_after_the_setup_lines() {
    let src = "#let t(body) = body\n#show: t\n#set par(justify: true)\n\nText.\n";
    let mut t = T::new(src);
    // The caret on the `#let` line.
    t.sel = Selection::caret(Pos::new(0, 0));
    t.cmd(Command::InsertBlock(NewBlock::PageBreak));
    assert_eq!(
        t.src(),
        "#let t(body) = body\n#show: t\n#set par(justify: true)\n\n#pagebreak()\n\nText.\n"
    );
}

#[test]
fn setup_lines_are_the_preamble_without_template_content() {
    let e = Editor::new(
        "#set page(paper: \"a4\")\n#let t(title: \"\", body) = body\n#show: t.with(\n  title: \"T\",\n  abstract: [An abstract.],\n)\n\n= Heading\n\nBody.\n",
    );
    let setup = e.setup_lines();
    assert_eq!(setup.len(), 3, "{:?}", e.lines());
    for i in &setup {
        assert!(matches!(e.lines()[*i].kind, LineKind::Atom(_)));
    }
    // The abstract's line is not setup: it is edited in the document.
    let abstract_line = e
        .lines()
        .iter()
        .position(|l| l.text() == "An abstract.")
        .unwrap();
    assert!(!setup.contains(&abstract_line));
    assert!(Editor::new("= Just a heading\n").setup_lines().is_empty());
}
