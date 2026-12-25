use typst_editor_model::editor::{Command, EditError, Editor, Pos, Selection};

#[test]
fn external_replacement_and_rejection_preserve_the_history_boundary() {
    let mut editor = Editor::new("café");
    let end = Selection::caret(Pos::new(0, 4));
    let typed = editor.apply(end, Command::insert("🦀")).unwrap();
    assert_eq!(typed.edit.unwrap().range, 5..5);
    let original = editor.text().to_owned();
    editor.set_text("other", typed.selection);
    let undo = editor.apply(Selection::default(), Command::Undo).unwrap();
    assert_eq!(undo.selection, typed.selection);
    assert_eq!(editor.text(), original);
    editor.set_text(&original, undo.selection);
    let invalid = Command::SetRuleArg {
        func: "text".into(),
        name: "size".into(),
        value: Some("11pt)".into()),
    };
    assert!(editor.apply(undo.selection, invalid).is_err());
    assert_eq!(editor.text(), original);
    editor.apply(undo.selection, Command::Redo).unwrap();
    assert_eq!(editor.text(), "other");
    let undo = editor.apply(Selection::default(), Command::Undo).unwrap();
    editor.apply(undo.selection, Command::insert("!")).unwrap();
    assert_eq!(editor.apply(end, Command::Redo), Err(EditError::NoHistory));
}
