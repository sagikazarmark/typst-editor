//! Editing directly on the rendered pages. A click places the rich model's caret at the
//! glyph under the pointer, a hidden textarea takes the keys, and every edit is a model command
//! (the same syntax-aware edits as the rich view). The caret and selection are drawn from the
//! live session's glyph index once the compile of the edit lands.

use dioxus::prelude::*;
use typst_editor_engine::{FileId, Generation, GlyphIndex, Rect};
use typst_editor_model::editor::{Command, EMPH, PageTarget, Pos, STRONG, UNDERLINE, Unit};

use crate::{Editor, Rich};

/// Where the caret and selection are drawn, in page points.
#[derive(Clone, Debug, PartialEq)]
pub struct PageCaret {
    pub page: usize,
    pub x: f64,
    pub top: f64,
    pub bottom: f64,
    pub rects: Vec<Rect>,
}

/// The source byte range of the rich selection (anchor, head).
fn sel_bytes(editor: Editor) -> Option<(usize, usize)> {
    let rich = editor.rich.peek();
    let s = rich.sel;
    Some((
        rich.model.byte_at_pos(s.anchor)?,
        rich.model.byte_at_pos(s.head)?,
    ))
}

// A glyph can be inside an opaque expression (e.g. #lower[İabc]). Don't
// redirect a page command to the start of that atom or the next text line.
fn page_pos(rich: &Rich, byte: usize) -> Option<Pos> {
    let PageTarget::Text(pos) = rich.model.page_target(byte)? else {
        return None;
    };
    // At a mark boundary the next character can follow closing markup.
    // A position *before* the hit would instead snap back into an atom.
    (rich.model.byte_at_pos(pos)? >= byte).then_some(pos)
}

fn select(editor: Editor, byte: usize, extend: bool) -> bool {
    let mut rich = editor.rich;
    let Some(head) = page_pos(&rich.peek(), byte) else {
        return false;
    };
    let anchor = if extend { rich.peek().sel.anchor } else { head };
    rich.write().select_positions(anchor, head);
    editor.caret_moved(false);
    true
}

fn focus_input(editor: Editor) {
    document::eval(&format!(
        "requestAnimationFrame(() => document.getElementById({:?})?.focus({{ preventScroll: true }}))",
        editor.id("page-input")
    ));
}

/// A click on a page: the caret goes to the glyph boundary nearest the point (Shift extends the
/// selection).
pub async fn click(
    editor: Editor,
    generation: Generation,
    page: usize,
    x: f64,
    y: f64,
    extend: bool,
) {
    let path = editor.open.peek().clone();
    let target = editor.edit_target();
    let Some(hit) = editor
        .query_page(generation, move |s| {
            let (file, offset) = s.glyphs().offset_at(page, x, y)?;
            (s.path_of(file)? == path).then_some(offset)
        })
        .await
    else {
        return;
    };
    let Some(offset) = hit else {
        return;
    };
    if editor.edit_target() == target && select(editor, offset, extend) {
        focus_input(editor);
    }
}

/// A caret movement computed from the page layout.
#[derive(Clone, Copy)]
enum Move {
    Char(bool),
    Line(bool),
    Home,
    End,
}

fn vertical(g: &GlyphIndex, file: FileId, head: usize, down: bool) -> Option<usize> {
    let x = g.caret(file, head)?.x;
    let (target, byte) = g.vertical(file, head, x, down)?;
    (target == file).then_some(byte)
}

async fn move_caret(editor: Editor, how: Move, extend: bool) {
    let Some((anchor, head)) = sel_bytes(editor) else {
        return;
    };
    let path = editor.open.peek().clone();
    let Some(generation) = editor.generation() else {
        return;
    };
    let target = editor
        .query_page(generation, move |s| {
            let file = s.file_id(&path)?;
            let g = s.glyphs();
            match how {
                Move::Char(forward) => g.step(file, head, forward),
                Move::Line(down) => vertical(&g, file, head, down),
                Move::Home => g.line_bounds(file, head).map(|(a, _)| a),
                Move::End => g.line_bounds(file, head).map(|(_, b)| b),
            }
        })
        .await
        .flatten();
    if let Some(t) = target
        && sel_bytes(editor) == Some((anchor, head))
    {
        select(editor, t, extend);
    }
}

/// Redraw the caret from the glyph index, unless edits are still compiling (then the index
/// describes older source and the next snapshot brings the redraw).
pub async fn update_caret(editor: Editor) {
    let Some((anchor, head)) = sel_bytes(editor) else {
        return;
    };
    let path = editor.open.peek().clone();
    let Some(generation) = editor.generation() else {
        return;
    };
    let caret = editor
        .query_page(generation, move |s| {
            let file = s.file_id(&path)?;
            let g = s.glyphs();
            let c = g.caret(file, head)?;
            let rects = if anchor == head {
                Vec::new()
            } else {
                g.selection(file, anchor.min(head)..anchor.max(head))
            };
            Some(PageCaret {
                page: c.page,
                x: c.x,
                top: c.top,
                bottom: c.bottom,
                rects,
            })
        })
        .await
        .flatten();
    if let Some(c) = caret
        && sel_bytes(editor) == Some((anchor, head))
    {
        let mut page_caret = editor.page_caret;
        if *page_caret.peek() != Some(c.clone()) {
            page_caret.set(Some(c));
        }
    }
}

/// The hidden textarea that receives keys while editing on the page.
#[component]
pub fn PageInput() -> Element {
    let editor = use_context::<Editor>();
    let run = move |c: Command| editor.command(c);
    let onkeydown = move |e: KeyboardEvent| {
        let m = e.modifiers();
        let ctrl = m.ctrl() || m.meta();
        let shift = m.shift();
        let mut handled = true;
        match e.key() {
            Key::Character(c) if ctrl => match c.to_lowercase().as_str() {
                "b" => run(Command::ToggleMark(STRONG)),
                "i" => run(Command::ToggleMark(EMPH)),
                "u" => run(Command::ToggleMark(UNDERLINE)),
                "z" if shift => run(Command::Redo),
                "z" => run(Command::Undo),
                "y" => run(Command::Redo),
                _ => handled = false,
            },
            Key::Character(c) => {
                if e.is_composing() {
                    handled = false;
                } else {
                    run(Command::insert(c));
                }
            }
            Key::Enter if shift => run(Command::LineBreak),
            Key::Enter => run(Command::Split),
            Key::Backspace => run(Command::DeleteBackward(Unit::Char)),
            Key::Delete => run(Command::DeleteForward(Unit::Char)),
            Key::Tab if shift => run(Command::Outdent),
            Key::Tab => run(Command::Indent),
            Key::ArrowLeft => {
                spawn(move_caret(editor, Move::Char(false), shift));
            }
            Key::ArrowRight => {
                spawn(move_caret(editor, Move::Char(true), shift));
            }
            Key::ArrowUp => {
                spawn(move_caret(editor, Move::Line(false), shift));
            }
            Key::ArrowDown => {
                spawn(move_caret(editor, Move::Line(true), shift));
            }
            Key::Home => {
                spawn(move_caret(editor, Move::Home, shift));
            }
            Key::End => {
                spawn(move_caret(editor, Move::End, shift));
            }
            _ => handled = false,
        }
        if handled {
            e.prevent_default();
        }
    };
    rsx! {
        textarea {
            id: editor.id("page-input"),
            class: "page-input",
            autocomplete: "off",
            spellcheck: false,
            onkeydown,
            // What keydown did not take (an IME's composed text, a paste): insert, then clear.
            oninput: move |e| {
                let v = e.value();
                if !v.is_empty() {
                    run(Command::insert(v));
                    document::eval(&format!("const t = document.getElementById({:?}); if (t) t.value = '';", editor.id("page-input")));
                }
            },
            onblur: move |_| {
                let mut c = editor.page_caret;
                c.set(None);
            },
            onfocus: move |_| {
                spawn(update_caret(editor));
            },
        }
    }
}

/// The caret and selection on one page.
#[component]
pub fn CaretOverlay(caret: PageCaret, page: diotypst::PreviewPage) -> Element {
    let editor = use_context::<Editor>();
    rsx! {
        for (i, r) in caret.rects.iter().filter(|r| r.page == page.index).enumerate() {
            div {
                key: "{i}",
                class: "page-selection",
                style: page.overlay_style(r.x, r.y, Some(r.w), Some(r.h)),
            }
        }
        if caret.page == page.index && caret.rects.is_empty() {
            div {
                id: editor.id("page-caret"),
                class: "page-caret",
                style: page.overlay_style(caret.x, caret.top, None, Some(caret.bottom - caret.top)),
            }
        }
    }
}

#[test]
fn transformed_glyphs_inside_code_are_not_page_edit_targets() {
    for expr in ["#lower[İabc]", "#upper[ıabc]"] {
        let text = format!("Before {expr} After");
        let rich = Rich::new(&text);
        let mut session = crate::Session::from_source(
            text.clone(),
            crate::FontOptions {
                files: vec![include_bytes!("../assets/fonts/LibertinusSerif-Regular.otf").to_vec()],
                ..Default::default()
            },
        );
        assert_eq!(session.compile().errors, 0);
        let g = session.glyphs();
        let file = session.file_id("main.typ").unwrap();
        let inner = text.find('[').unwrap() + 1..text.find(']').unwrap();
        let step = g.step(file, "Before".len(), true).unwrap();
        assert!(inner.contains(&step));
        assert_eq!(page_pos(&rich, step), None);
        for stop in g.stops().iter().filter(|s| inner.contains(&s.src.start)) {
            assert_eq!(page_pos(&rich, stop.src.start), None);
            assert_eq!(page_pos(&rich, stop.src.end), None);
        }
        let gap = inner.end + 1;
        assert!(!g.caret(file, gap).unwrap().exact);
        assert_eq!(g.line_bounds(file, gap), None);
        assert_eq!(vertical(&g, file, gap, true), None);
        assert!(page_pos(&rich, g.step(file, gap, true).unwrap()).is_some());
    }
}

#[test]
fn vertical_movement_stays_in_the_open_file() {
    let mut session = crate::Session::from_source(
        "First\n\nNext\n\n#include \"chapter.typ\"",
        crate::FontOptions {
            files: vec![include_bytes!("../assets/fonts/LibertinusSerif-Regular.otf").to_vec()],
            ..Default::default()
        },
    );
    session.set_text("chapter.typ", "Chapter").unwrap();
    assert_eq!(session.compile().errors, 0);
    let g = session.glyphs();
    let main = session.file_id("main.typ").unwrap();
    let chapter = session.file_id("chapter.typ").unwrap();
    assert_eq!(vertical(&g, main, 0, true), Some(7));
    let x = g.caret(main, 7).unwrap().x;
    assert_eq!(g.vertical(main, 7, x, true), Some((chapter, 0)));
    assert_eq!(vertical(&g, main, 7, true), None);
    assert_eq!(vertical(&g, chapter, 0, false), None);
}
