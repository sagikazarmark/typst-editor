//! The rich-text pane: the model's lines rendered into one contenteditable root, edited through
//! the input shim (`rich.js`). Every command goes to the model, which answers with the minimal
//! source edit; the app sends that edit to the engine.

use std::collections::HashSet;
use std::rc::Rc;

use dioxus::prelude::*;
use serde::Deserialize;
use typst_editor_model::editor::{
    AtomKind, AtomLine, BlockType, Clip, CodeArg, CodeArgKind, ColumnWidth, Command, EMPH,
    Editor as Model, FOOTNOTE, FieldValue, HIGHLIGHT, InlineAtomKind, ItemStyle, LINK, LayoutGrid,
    Line, LineKind, Marks, OVERLINE, Piece, Pos, RichBlock, Run, SMALLCAPS, STRIKE, STRONG, STYLED,
    SUB, SUPER, Selection, Span, TableShape, TextEdit, UNDERLINE, Unit, typst_of,
};
use typst_editor_model::value::{Step, Value, ValueEdit, parse_date};

use crate::{CodeLabel, Editor};

const SHIM: &str = include_str!("rich.js");

/// The rich pane's state.
pub struct Rich {
    pub model: Model,
    pub sel: Selection,
    /// Last shim input this render reflects (the shim matches renders to its inputs).
    ack: u64,
    /// Bumped on every render after which the shim must restore the selection.
    ver: u64,
    /// Bumped to focus the editor at the selection (reveal from the pages or diagnostics).
    focus: u64,
    /// The line an IME session owns: rendered from this snapshot until the session ends, so
    /// Dioxus never patches DOM the browser is composing in.
    frozen: Option<Line>,
    /// What a running IME composition replaces.
    composition: Option<Selection>,
    /// Marks for the next typed text: a mark toggled at a caret.
    stored: Option<Marks>,
}

impl Rich {
    pub fn new(text: &str) -> Self {
        let model = Model::new(text);
        let first = model.lines().iter().position(Line::is_text).unwrap_or(0);
        Self {
            model,
            sel: Selection::caret(Pos::new(first, 0)),
            ack: 0,
            ver: 0,
            focus: 0,
            frozen: None,
            composition: None,
            stored: None,
        }
    }

    /// Show another text (another file, a new session): a fresh model and history. The shim
    /// outlives the file, so keep its input and focus counters and signal a new render.
    pub fn load(&mut self, text: &str) {
        *self = Self {
            ack: self.ack,
            ver: self.ver + 1,
            focus: self.focus,
            ..Self::new(text)
        };
    }

    /// Take over a text edited elsewhere (the source view), as one undo step.
    pub fn set_text(&mut self, text: &str) {
        if self.model.text() != text {
            self.thaw();
            self.model.set_text(text, self.sel);
            self.sel = Selection::caret(self.model.clamp(self.sel.head));
            self.stored = None;
            self.ver += 1;
        }
    }

    /// Run a command at `sel`; returns the source edit it made.
    pub fn run(&mut self, sel: Selection, command: Command) -> Option<TextEdit> {
        self.ver += 1;
        match self.model.apply(sel, command.clone()) {
            Ok(applied) => {
                self.sel = applied.selection;
                applied.edit
            }
            // Not editable here (an atom line, a failed write-back): the text stays as it was.
            Err(_) => {
                self.sel = sel;
                None
            }
        }
    }

    /// Apply a toolbar or shortcut command at the current selection. Marks toggled at a caret
    /// are stored for the next typed text.
    pub fn command(&mut self, command: Command) -> Option<TextEdit> {
        self.thaw();
        if let Command::ToggleMark(mark) = command
            && self.sel.is_collapsed()
        {
            let marks = self
                .stored
                .unwrap_or_else(|| self.model.marks_at(self.sel.head));
            self.stored = Some(marks ^ mark);
            self.ver += 1;
            return None;
        }
        self.run(self.sel, command)
    }

    /// Whether a mark is on at the selection (or stored for the next text).
    pub fn has_mark(&self, mark: Marks) -> bool {
        match self.stored {
            Some(m) if self.sel.is_collapsed() => m & mark != 0,
            _ => self.model.has_mark(self.sel, mark),
        }
    }

    pub fn line_type(&self) -> Option<BlockType> {
        self.model.line_type(self.sel.head.line)
    }

    /// Give the focus back to the editor (after a toolbar popover took it).
    pub fn refocus(&mut self) {
        self.ver += 1;
        self.focus += 1;
    }

    /// Rebase a selection after a host edit.
    pub fn select_bytes(&mut self, anchor: usize, head: usize) {
        let (Some(a), Some(h)) = (self.model.pos_at_byte(anchor), self.model.pos_at_byte(head))
        else {
            return;
        };
        self.select_positions(a, h);
    }

    /// Update the model selection without focusing the rich pane.
    pub fn select_positions(&mut self, a: Pos, h: Pos) {
        self.thaw();
        let (sel, _) = self.model.select(Selection::new(a, h));
        self.sel = sel;
        self.stored = None;
        self.ver += 1;
    }

    /// Place the caret and focus the editor.
    pub fn reveal(&mut self, p: Pos) {
        self.thaw();
        let (sel, _) = self.model.select(Selection::caret(p));
        self.sel = sel;
        self.stored = None;
        self.refocus();
    }

    /// End browser ownership of the IME line: rebuild it from the model.
    fn thaw(&mut self) {
        if let Some(f) = self.frozen.take()
            && let Some(i) = self.model.lines().iter().position(|l| l.key == f.key)
        {
            self.model.rekey(i);
        }
        self.composition = None;
    }

    /// What copying the selection gives, for the shim to have ready when the browser copies
    /// (its copy event can't wait for Rust): the selection's ends in order, the version of the
    /// lines it was made from, the clip, and the spans of lines it takes that are not text
    /// (for the shim to show as selected). None at a caret.
    fn clip(&self) -> Option<(Pos, Pos, u64, Clip, Vec<P>)> {
        let (a, b) = self.sel.ordered();
        let clip = self.model.copy(self.sel)?;
        Some((a, b, self.ver, clip, self.model.taken(self.sel)))
    }

    fn insert(&mut self, sel: Selection, text: String) -> Option<TextEdit> {
        let marks = self.stored.take();
        self.run(sel, Command::Insert { text, marks })
    }
}

type P = (usize, usize);

fn pos(p: P) -> Pos {
    Pos::new(p.0, p.1)
}

/// Messages from the shim.
#[derive(Deserialize, Debug)]
#[serde(tag = "t", rename_all = "lowercase")]
enum Msg {
    Ready,
    /// `native`: the browser inserted the text itself (IME session); mirror it into the model.
    Input {
        seq: u64,
        it: String,
        data: Option<String>,
        from: Option<P>,
        to: Option<P>,
        #[serde(default)]
        native: bool,
    },
    /// A shortcut: bold, italic, underline, undo, redo.
    Key {
        seq: u64,
        k: String,
    },
    /// The browser began an IME composition over from..to (null: the model selection).
    CompStart {
        from: Option<P>,
        to: Option<P>,
    },
    Compose {
        seq: u64,
        data: String,
        from: Option<P>,
        to: Option<P>,
    },
    /// The IME session ended: rebuild the line the browser owned.
    ImeIdle,
    Select {
        a: P,
        h: P,
    },
    /// A paste: Typst copied in an editor, or another app's formatted text.
    Paste {
        seq: u64,
        typst: Option<String>,
        blocks: Option<Vec<PastedBlock>>,
        from: Option<P>,
        to: Option<P>,
    },
    /// Send the selection's clip (the page re-rendered under a selection).
    Clip,
    /// The DOM of these lines changed behind Rust's back: rebuild them.
    Resync {
        lines: Vec<usize>,
    },
}

/// A block of another app's formatted text, as the shim reads it from the pasted HTML.
#[derive(Deserialize, Debug)]
#[serde(tag = "t", rename_all = "lowercase")]
enum PastedBlock {
    P {
        runs: Vec<PastedRun>,
    },
    H {
        level: usize,
        runs: Vec<PastedRun>,
    },
    Li {
        ordered: bool,
        depth: usize,
        runs: Vec<PastedRun>,
    },
    Table {
        rows: Vec<Vec<Vec<PastedRun>>>,
        header: bool,
    },
    Code {
        text: String,
    },
}

#[derive(Deserialize, Debug)]
struct PastedRun {
    text: String,
    /// Marks, as the model numbers them.
    #[serde(default)]
    m: Marks,
    #[serde(default)]
    href: Option<String>,
}

impl PastedBlock {
    fn into_model(self) -> RichBlock {
        let runs = |v: Vec<PastedRun>| -> Vec<Run> {
            v.into_iter()
                .map(|r| Run {
                    text: r.text,
                    marks: r.m,
                    link: r.href,
                })
                .collect()
        };
        match self {
            Self::P { runs: r } => RichBlock::Paragraph(runs(r)),
            Self::H { level, runs: r } => RichBlock::Heading(level, runs(r)),
            Self::Li {
                ordered,
                depth,
                runs: r,
            } => RichBlock::Item {
                ordered,
                depth,
                runs: runs(r),
            },
            Self::Table { rows, header } => RichBlock::Table {
                rows: rows
                    .into_iter()
                    .map(|row| row.into_iter().map(runs).collect())
                    .collect(),
                header,
            },
            Self::Code { text } => RichBlock::Code(text),
        }
    }
}

/// What a message changed.
#[derive(Default)]
struct Outcome {
    edit: Option<TextEdit>,
    /// The lines or the selection to restore changed.
    render: bool,
    /// The caret moved (update the page marker).
    moved: bool,
}

fn handle(rich: &mut Rich, msg: Msg) -> Outcome {
    let selection = |rich: &Rich, from: Option<P>, to: Option<P>| match (from, to) {
        (Some(a), Some(b)) => Selection::new(pos(a), pos(b)),
        _ => rich.sel,
    };
    let edit = match msg {
        Msg::Ready => return Outcome::default(),
        Msg::Input {
            seq,
            it,
            data,
            from,
            to,
            native,
        } => {
            let sel = selection(rich, from, to);
            if native && rich.frozen.is_none() {
                // The browser inserted into a line it no longer owns: rebuild it.
                rich.model.rekey(sel.head.line);
            }
            rich.ack = seq;
            let data = data.unwrap_or_default();
            let line_start = Pos::new(sel.head.line, 0);
            let line_end = Pos::new(
                sel.head.line,
                rich.model.lines().get(sel.head.line).map_or(0, |l| l.len),
            );
            match it.as_str() {
                "insertText"
                | "insertReplacementText"
                | "insertFromPaste"
                | "insertFromDrop"
                | "insertFromYank" => rich.insert(sel, data),
                "insertParagraph" => rich.run(sel, Command::Split),
                "insertLineBreak" => rich.run(sel, Command::LineBreak),
                "deleteContentBackward" => rich.run(sel, Command::DeleteBackward(Unit::Char)),
                "deleteContentForward" | "deleteContent" | "deleteByCut" | "deleteByDrag" => {
                    rich.run(sel, Command::DeleteForward(Unit::Char))
                }
                "deleteWordBackward" => rich.run(sel, Command::DeleteBackward(Unit::Word)),
                "deleteWordForward" => rich.run(sel, Command::DeleteForward(Unit::Word)),
                "deleteSoftLineBackward" | "deleteHardLineBackward" if sel.is_collapsed() => rich
                    .run(
                        Selection::new(line_start, sel.head),
                        Command::DeleteBackward(Unit::Char),
                    ),
                "deleteSoftLineForward" | "deleteHardLineForward" if sel.is_collapsed() => rich
                    .run(
                        Selection::new(sel.head, line_end),
                        Command::DeleteForward(Unit::Char),
                    ),
                "deleteSoftLineBackward"
                | "deleteHardLineBackward"
                | "deleteSoftLineForward"
                | "deleteHardLineForward" => rich.run(sel, Command::DeleteBackward(Unit::Char)),
                "historyUndo" => rich.run(sel, Command::Undo),
                "historyRedo" => rich.run(sel, Command::Redo),
                "formatBold" | "formatItalic" | "formatUnderline" => {
                    rich.sel = sel;
                    let mark = match it.as_str() {
                        "formatBold" => STRONG,
                        "formatItalic" => EMPH,
                        _ => UNDERLINE,
                    };
                    rich.command(Command::ToggleMark(mark))
                }
                _ => {
                    rich.ver += 1;
                    None
                }
            }
        }
        Msg::Key { seq, k } => {
            rich.ack = seq;
            let command = match k.as_str() {
                "bold" => Command::ToggleMark(STRONG),
                "italic" => Command::ToggleMark(EMPH),
                "underline" => Command::ToggleMark(UNDERLINE),
                "undo" => Command::Undo,
                "indent" => Command::Indent,
                "outdent" => Command::Outdent,
                "bullet" => Command::SetType(BlockType::Bullet),
                "numbered" => Command::SetType(BlockType::Numbered),
                "redo" => Command::Redo,
                // Ctrl+Alt+0..6: a paragraph or a heading.
                k => match k
                    .strip_prefix("style")
                    .and_then(|l| l.parse::<usize>().ok())
                {
                    Some(0) => Command::SetType(BlockType::Paragraph),
                    Some(level) => Command::SetType(BlockType::Heading(level.min(6))),
                    None => return Outcome::default(),
                },
            };
            rich.command(command)
        }
        Msg::CompStart { from, to } => {
            let sel = selection(rich, from, to);
            // Chained compositions (Korean) need the original snapshot, but only on
            // the same line. Rebuild the previous line when ownership moves.
            let line = rich.model.lines().get(sel.head.line);
            if rich.frozen.as_ref().map(|l| l.key) != line.map(|l| l.key) {
                let snapshot = line.cloned();
                rich.thaw();
                rich.frozen = snapshot;
            }
            rich.composition = Some(sel);
            return Outcome::default();
        }
        Msg::Compose {
            seq,
            data,
            from,
            to,
        } => {
            // The line stays frozen (browser-owned) until the IME session ends.
            let sel = rich
                .composition
                .take()
                .unwrap_or_else(|| selection(rich, from, to));
            rich.ack = seq;
            if data.is_empty() && sel.is_collapsed() {
                rich.ver += 1;
                None
            } else {
                rich.insert(sel, data)
            }
        }
        Msg::ImeIdle => {
            rich.thaw();
            rich.ver += 1;
            None
        }
        Msg::Select { a, h } => {
            let (sel, changed) = rich.model.select(Selection::new(pos(a), pos(h)));
            let moved = sel != rich.sel;
            rich.sel = sel;
            if moved {
                rich.stored = None;
            }
            if changed {
                rich.ver += 1;
            }
            return Outcome {
                edit: None,
                render: changed,
                moved,
            };
        }
        Msg::Paste {
            seq,
            typst,
            blocks,
            from,
            to,
        } => {
            let sel = selection(rich, from, to);
            rich.ack = seq;
            rich.thaw();
            rich.stored = None;
            let typst = match (typst, blocks) {
                (Some(t), _) => t,
                (None, Some(b)) => typst_of(
                    &b.into_iter()
                        .map(PastedBlock::into_model)
                        .collect::<Vec<_>>(),
                ),
                (None, None) => String::new(),
            };
            rich.run(sel, Command::Paste { typst })
        }
        // Answered by the loop: nothing changes.
        Msg::Clip => return Outcome::default(),
        Msg::Resync { lines } => {
            for l in lines {
                rich.model.rekey(l);
            }
            rich.ver += 1;
            None
        }
    };
    Outcome {
        edit,
        render: true,
        moved: true,
    }
}

/// Receive the shim's messages for as long as the pane lives.
async fn shim_loop(editor: Editor) {
    let mut eval = document::eval(&format!("const ROOT_ID = {:?};\n{SHIM}", editor.id("rich")));
    // The last clip sent: its selection and lines version.
    let mut sent: Option<(Pos, Pos, u64)> = None;
    loop {
        let (loaded, msg) = match eval.recv::<(u64, Msg)>().await {
            Ok(m) => m,
            Err(_) => break, // the webview went away
        };
        if loaded != *editor.loaded.peek() || *editor.mode.peek() != crate::Mode::Rich {
            // The shim survives buffer switches. Acknowledge discarded input
            // so it doesn't wait forever to restore the new selection.
            if let Msg::Input { seq, .. }
            | Msg::Key { seq, .. }
            | Msg::Compose { seq, .. }
            | Msg::Paste { seq, .. } = msg
            {
                let mut rich = editor.rich;
                rich.write().ack = seq;
            }
            continue;
        }
        #[cfg(not(target_arch = "wasm32"))]
        if std::env::var_os("TYPST_EDITOR_TRACE").is_some() {
            eprintln!("rich: {msg:?}");
        }
        let ask = matches!(msg, Msg::Clip);
        // Repairing the DOM or releasing an IME line isn't a new caret movement.
        let follow = !matches!(msg, Msg::Resync { .. } | Msg::ImeIdle);
        // Ctrl+K: the link popover.
        if let Msg::Key { k, seq } = &msg
            && k == "link"
        {
            {
                let mut rich = editor.rich;
                let mut rich = rich.write();
                rich.ack = *seq;
                rich.ver += 1;
            }
            let mut open = editor.popover;
            open.set(Some(crate::Popover::Link));
            continue;
        }
        let mut rich = editor.rich;
        // Selection-only changes don't re-render the pane (only the toolbar's state).
        #[allow(deprecated)]
        let outcome = handle(&mut rich.write_silent(), msg);
        if outcome.render {
            rich.write();
        }
        if let Some(edit) = outcome.edit {
            editor.rich_edited(edit);
        }
        if outcome.moved {
            editor.caret_moved(follow);
        }
        // Have the selection's clip ready in the shim for the browser's next copy.
        if ask || outcome.moved || outcome.render {
            let clip = rich.peek().clip();
            if let Some((a, b, ver, c, taken)) = clip
                && (ask || sent != Some((a, b, ver)))
            {
                sent = Some((a, b, ver));
                // As JSON text: on the web a sent value goes through serde_wasm_bindgen, which
                // turns its numbers into objects when a host's build enables serde_json's
                // `arbitrary_precision`.
                let msg = serde_json::json!({
                    "t": "clip",
                    "from": [a.line, a.offset],
                    "to": [b.line, b.offset],
                    "ver": ver,
                    "typst": c.typst,
                    "html": c.html,
                    "text": c.text,
                    "taken": taken,
                });
                let _ = eval.send(msg.to_string());
            }
        }
    }
}

/// Visual editing surface, visible in rich mode after the entrypoint loads.
/// Owns the DOM input bridge, clipboard and IME handling while mounted.
#[component]
pub fn RichEditor() -> Element {
    let editor = use_context::<Editor>();
    rsx! {
        if editor.is_open() {
            OpenRichEditor { editor }
        }
    }
}

// Keep the DOM shim's lifetime aligned with the editable buffer, including
// while the host replaces a project and its first FIFO read is pending.
#[component]
fn OpenRichEditor(editor: Editor) -> Element {
    let hidden = (editor.mode)() != crate::Mode::Rich;
    let show_setup = use_signal(|| false);
    let id = editor.id("rich");
    use_drop(move || {
        document::eval(&format!("window.__richEditors?.[{id:?}]?.dispose();"));
    });
    let rich = editor.rich.read();
    let s = rich.sel;
    let sel = format!(
        "{},{},{},{}",
        s.anchor.line, s.anchor.offset, s.head.line, s.head.offset
    );
    let lines = rich.model.lines();
    let heading_pattern = rich
        .model
        .rule("heading")
        .and_then(|args| args.into_iter().find(|(n, _)| n == "numbering"))
        .and_then(|(_, v)| typst_editor_model::editor::parse_string(&v));
    let markers = list_markers(lines, heading_pattern.as_deref());
    // The document's own typeface, when it names one the page can show.
    let font = rich
        .model
        .rule("text")
        .and_then(|args| args.into_iter().find(|(n, _)| n == "font"))
        .and_then(|(_, v)| first_font(&v));
    let font_style = font.map_or(String::new(), |f| {
        format!("font-family: \"{f}\", var(--doc-font)")
    });
    let setup = rich.model.setup_lines();
    // The setup lines are hidden (but kept: the shim counts lines) unless the code is shown.
    let hide: Vec<usize> = if show_setup() {
        Vec::new()
    } else {
        setup.clone()
    };
    rsx! {
        div { class: "rich-scroll", hidden,
            crate::settings::SettingsDialog {}
            if !setup.is_empty() {
                Setup { lines: setup.clone(), show: show_setup }
            }
            Fields {}
            div {
                id: editor.id("rich"),
                onmounted: move |_| { spawn(shim_loop(editor)); },
                class: "rich",
                contenteditable: "true",
                role: "textbox",
                style: "{font_style}",
                "aria-multiline": "true",
                "aria-label": "Document",
                "data-ver": "{rich.ver}",
                "data-loaded": "{editor.loaded}",
                "data-focus": "{rich.focus}",
                "data-seq": "{rich.ack}",
                "data-sel": "{sel}",
                // The shim lets the browser insert text natively only while this is true.
                "data-ime": "{rich.frozen.is_some()}",
                {render(&tree(lines, 0..lines.len()), lines, &markers, rich.frozen.as_ref(), 0, &hide)}
            }
        }
    }
}

/// The lines as rendered: a table's cell lines go into a grid after the table's line, and the
/// lines of a block's content arguments (a caption, a template's `title: [..]`) into labelled
/// sections.
enum Node<'a> {
    Line(usize),
    Grid {
        line: usize,
        shape: &'a TableShape,
        cells: Vec<Vec<Node<'a>>>,
    },
    Hole {
        line: usize,
        index: usize,
        name: Option<&'a str>,
        nodes: Vec<Node<'a>>,
    },
    /// A container's code argument, in its place among the holes.
    Arg {
        line: usize,
        index: usize,
        arg: &'a CodeArg,
    },
    /// A grid in a container (`grid(..)`, `table(..)`): its cells in its columns.
    Layout {
        line: usize,
        index: usize,
        grid: &'a LayoutGrid,
        /// In a cell of another grid.
        nested: bool,
        cells: Vec<Vec<Node<'a>>>,
    },
}

/// The nodes of a container's laid-out `pieces`, taking each hole's nodes from `holes`. In a
/// cell, a hole's lines go in as they are (the cell frames them).
fn layout_nodes<'a>(
    pieces: &'a [Piece],
    line: usize,
    atom: &'a AtomLine,
    holes: &mut Vec<Option<Vec<Node<'a>>>>,
    in_cell: bool,
    grids: &mut usize,
) -> Vec<Node<'a>> {
    let mut out = Vec::new();
    for p in pieces {
        match p {
            Piece::Hole(h) => {
                let nodes = holes.get_mut(*h).and_then(Option::take).unwrap_or_default();
                if in_cell {
                    out.extend(nodes);
                } else {
                    out.push(Node::Hole {
                        line,
                        index: *h,
                        name: atom.holes.get(*h).and_then(|h| h.name.as_deref()),
                        nodes,
                    });
                }
            }
            Piece::Arg(k) => {
                if let Some(arg) = atom.args.get(*k) {
                    out.push(Node::Arg {
                        line,
                        index: *k,
                        arg,
                    });
                }
            }
            Piece::Grid(grid) => {
                *grids += 1;
                let index = *grids;
                let cells = grid
                    .cells
                    .iter()
                    .map(|c| layout_nodes(&c.pieces, line, atom, holes, true, grids))
                    .collect();
                out.push(Node::Layout {
                    line,
                    index,
                    grid,
                    nested: in_cell,
                    cells,
                });
            }
        }
    }
    out
}

fn tree(lines: &[Line], range: std::ops::Range<usize>) -> Vec<Node<'_>> {
    let mut out = Vec::new();
    let mut i = range.start;
    while i < range.end {
        out.push(Node::Line(i));
        let LineKind::Atom(a) = &lines[i].kind else {
            i += 1;
            continue;
        };
        let mut j = i + 1;
        let take = |n: usize, j: &mut usize| {
            let end = (*j + n).min(range.end);
            let nodes = tree(lines, *j..end);
            *j = end;
            nodes
        };
        if let Some(shape) = &a.table {
            let cells = shape.cells.iter().map(|c| take(c.lines, &mut j)).collect();
            out.push(Node::Grid {
                line: i,
                shape,
                cells,
            });
        }
        if !a.layout.is_empty() {
            let mut holes: Vec<_> = a
                .holes
                .iter()
                .map(|h| Some(take(h.lines, &mut j)))
                .collect();
            out.extend(layout_nodes(&a.layout, i, a, &mut holes, false, &mut 0));
            i = j;
            continue;
        }
        let mut args = a.args.iter().enumerate().peekable();
        for (index, h) in a.holes.iter().enumerate() {
            while let Some((k, arg)) = args.next_if(|(_, arg)| arg.before <= index) {
                out.push(Node::Arg {
                    line: i,
                    index: k,
                    arg,
                });
            }
            let nodes = take(h.lines, &mut j);
            out.push(Node::Hole {
                line: i,
                index,
                name: h.name.as_deref(),
                nodes,
            });
        }
        for (k, arg) in args {
            out.push(Node::Arg {
                line: i,
                index: k,
                arg,
            });
        }
        i = j;
    }
    out
}

/// `base`: the depth the enclosing section's lines start at.
fn render(
    nodes: &[Node],
    lines: &[Line],
    markers: &[Option<String>],
    frozen: Option<&Line>,
    base: usize,
    hide: &[usize],
) -> Element {
    rsx! {
        for node in nodes {
            match node {
                Node::Line(i) => {
                    let line = &lines[*i];
                    rsx! {
                        LineView {
                            key: "{line.key}",
                            line: match frozen {
                                Some(f) if f.key == line.key => f.clone(),
                                _ => line.clone(),
                            },
                            marker: markers[*i].clone(),
                            hidden: hide.contains(i),
                        }
                    }
                }
                Node::Grid { line, shape, cells } => {
                    let depth = lines[*line].depth;
                    rsx! {
                        div {
                            key: "g{lines[*line].key}",
                            class: if fills(shape) { "table-grid fill" } else { "table-grid" },
                            style: "grid-template-columns: {tracks(shape)}; --depth: {depth}",
                            for (c, (cell, nodes)) in shape.cells.iter().zip(cells).enumerate() {
                                div {
                                    key: "{c}",
                                    class: if cell.header { "cell header" } else { "cell" },
                                    style: cell_style(cell, depth),
                                    {render(nodes, lines, markers, frozen, depth + 1, hide)}
                                }
                            }
                        }
                    }
                }
                Node::Arg { line, index, arg } => {
                    let depth = lines[*line].depth + 1;
                    rsx! {
                        ArgView {
                            key: "a{lines[*line].key}-{index}",
                            arg: (*arg).clone(),
                            indent: depth.saturating_sub(base) as f64 * 1.6,
                            hidden: hide.contains(line),
                        }
                    }
                }
                Node::Layout { line, index, grid, nested, cells } => {
                    let depth = lines[*line].depth + 1;
                    let class = match (grid.table, fills_widths(&grid.widths)) {
                        (true, true) => "table-grid layout fill",
                        (true, false) => "table-grid layout",
                        (false, true) => "table-grid layout plain fill",
                        (false, false) => "table-grid layout plain",
                    };
                    rsx! {
                        div {
                            key: "l{lines[*line].key}-{index}",
                            class,
                            hidden: hide.contains(line),
                            style: "grid-template-columns: {layout_tracks(&grid.widths, *nested)}; --depth: {depth}; --base: {base}",
                            for (c, (cell, nodes)) in grid.cells.iter().zip(cells).enumerate() {
                                div {
                                    key: "{c}",
                                    class: if cell.header { "cell header" } else { "cell" },
                                    style: if cell.colspan == 0 { format!("--base: {depth}; grid-column: 1 / -1") } else { format!("--base: {depth}; grid-column: span {}", cell.colspan) },
                                    {render(nodes, lines, markers, frozen, depth, hide)}
                                }
                            }
                        }
                    }
                }
                Node::Hole { line, index, name, nodes } => {
                    let depth = lines[*line].depth + 1;
                    let indent = depth.saturating_sub(base) as f64 * 1.6;
                    rsx! {
                        div {
                            key: "h{lines[*line].key}-{index}",
                            class: "hole",
                            "data-name": name.unwrap_or_default(),
                            style: "--base: {depth}; margin-left: {indent}em",
                            {render(nodes, lines, markers, frozen, depth, hide)}
                        }
                    }
                }
            }
        }
    }
}

/// A cell's place in its grid; its lines indent from the table's depth.
/// The grid's column tracks, after the table's `columns`: shares of the width for `fr`, fixed
/// widths for lengths, the content's width for `auto` (with room to click into an empty cell).
fn tracks(shape: &TableShape) -> String {
    let tracks = tracks_of(&shape.widths);
    // A lone fixed column can wrap to fit the editor without changing other columns' shares.
    if matches!(shape.widths.as_slice(), [ColumnWidth::Pt(_)]) {
        format!("minmax(0, {tracks})")
    } else {
        tracks
    }
}

/// A container grid's column tracks: as a table's, but an `auto` column grows toward its content
/// only as far as there is room: in a grid of its own, to 40% of the width (its code, shown in
/// full, is wider than what it makes); `nested` in a cell, sharing the cell's width.
fn layout_tracks(widths: &[ColumnWidth], nested: bool) -> String {
    widths
        .iter()
        .map(|w| match w {
            ColumnWidth::Auto if nested => "auto".to_owned(),
            ColumnWidth::Auto => "fit-content(40%)".to_owned(),
            w => tracks_of(std::slice::from_ref(w)),
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn tracks_of(widths: &[ColumnWidth]) -> String {
    widths
        .iter()
        .map(|w| match w {
            ColumnWidth::Auto => "minmax(4.5em, max-content)".to_owned(),
            ColumnWidth::Fr(f) => format!("minmax(4em, {f}fr)"),
            // (A CSS pixel is 0.75pt.)
            ColumnWidth::Pt(pt) => format!("{:.0}px", pt / 0.75),
            ColumnWidth::Ratio(r) => format!("{:.1}%", r * 100.0),
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Whether the table spans the line (some column takes a share of it).
fn fills(shape: &TableShape) -> bool {
    fills_widths(&shape.widths)
}

fn fills_widths(widths: &[ColumnWidth]) -> bool {
    widths
        .iter()
        .any(|w| matches!(w, ColumnWidth::Fr(_) | ColumnWidth::Ratio(_)))
}

fn cell_style(cell: &typst_editor_model::editor::CellShape, depth: usize) -> String {
    let at = |p: Option<usize>| p.map_or(String::new(), |p| format!("{} / ", p + 1));
    format!(
        "--base: {}; grid-column: {}span {}; grid-row: {}span {}",
        depth + 1,
        at(cell.x),
        cell.colspan,
        at(cell.y),
        cell.rowspan
    )
}

/// The literal arguments of the document's templates (`#show: t.with(..)`), as a
/// form. Their content arguments are edited in the document, after the template's line.
#[component]
fn Fields() -> Element {
    let editor = use_context::<Editor>();
    let templates: Vec<_> = editor
        .rich
        .read()
        .model
        .templates()
        .into_iter()
        .filter(|t| {
            t.fields.iter().any(|f| {
                matches!(
                    f.value,
                    FieldValue::Text(_) | FieldValue::Bool(_) | FieldValue::Data(_)
                )
            })
        })
        .collect();
    rsx! {
        for t in templates {
            details { key: "{t.line}", class: "fields", "data-line": "{t.line}", open: true,
                summary { "{humanize(&t.name)} template" }
                div { class: "field-grid",
                    for f in t.fields.into_iter().filter(|f| f.value != FieldValue::Content) {
                        {field(editor, t.line, f.name, f.value)}
                    }
                }
            }
        }
    }
}

fn field(editor: Editor, line: usize, name: String, value: FieldValue) -> Element {
    let set = move |name: String, value| {
        editor.command(Command::SetField { line, name, value });
    };
    let id = editor.id(&format!("field-{name}"));
    let n = name.clone();
    let input = match value {
        FieldValue::Text(v) if v.contains('\n') => rsx! {
            textarea {
                id: "{id}",
                rows: "{v.lines().count().min(6)}",
                value: "{v}",
                oninput: move |e| set(n.clone(), FieldValue::Text(e.value())),
            }
        },
        FieldValue::Text(v) => rsx! {
            input {
                id: "{id}",
                r#type: "text",
                value: "{v}",
                oninput: move |e| set(n.clone(), FieldValue::Text(e.value())),
            }
        },
        FieldValue::Bool(b) => rsx! {
            input {
                id: "{id}",
                r#type: "checkbox",
                checked: b,
                onchange: move |e| set(n.clone(), FieldValue::Bool(e.checked())),
            }
        },
        FieldValue::Other(code) => in_source(editor, line, n, Vec::new(), &id, &code),
        FieldValue::Data(v) => data(editor, line, n, Vec::new(), humanize(&name), v),
        FieldValue::Content => return rsx! {},
    };
    rsx! {
        div { key: "{name}", class: "field",
            label { r#for: "{id}", {humanize(&name)} }
            {input}
        }
    }
}

/// A container's code argument: a quiet atom in the holes' column, not a line (the caret
/// passes it by). The host's names apply, as to other code.
#[component]
fn ArgView(arg: CodeArg, indent: f64, hidden: bool) -> Element {
    let editor = use_context::<Editor>();
    let labels = (editor.code_labels)();
    let named = labels.as_ref().and_then(|l| l.label(&arg.source));
    let short = shorten(&arg.source);
    let (class, text) = match (&arg.kind, &named) {
        (CodeArgKind::Code, Some(chip)) => ("ia-chip", chip.text.clone()),
        (CodeArgKind::Code, None) => ("ia-code", short),
        (CodeArgKind::Image(path), _) => ("ia-note", format!("image {path}")),
        (CodeArgKind::Each { from, rows }, _) => {
            let from = match (&named, from) {
                (Some(chip), _) => chip.text.clone(),
                (None, Some(name)) => name.clone(),
                (None, None) => short,
            };
            (
                "ia-note",
                if *rows {
                    format!("rows from {from}")
                } else {
                    format!("each of {from}")
                },
            )
        }
        (CodeArgKind::Header, _) => ("ia-note", "header".to_owned()),
        (CodeArgKind::Footer, _) => ("ia-note", "footer".to_owned()),
    };
    let title = named
        .and_then(|c| c.hint)
        .unwrap_or_else(|| arg.source.clone());
    rsx! {
        div {
            class: "hole arg",
            hidden,
            contenteditable: "false",
            style: "margin-left: {indent}em",
            title,
            span { class: "ia {class}", "{text}" }
        }
    }
}

/// Code shortened to fit a line: its lines joined into one, cut at 60 characters.
fn shorten(code: &str) -> String {
    cut(&one_line(code), 60)
}

/// `s`, cut at `n` characters (with an ellipsis).
fn cut(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_owned()
    } else {
        format!("{}…", s.chars().take(n).collect::<String>().trim_end())
    }
}

/// The parts of code the host names, outermost first and not nested: an argument of a call
/// (`#text(13pt, upper(field("org")))` → `upper(field("org"))`, or `field("org")` if only that is
/// named), or code in content (`[#field("org")]`). Each with its range in `source`.
fn named_parts(
    source: &str,
    label: impl Fn(&str) -> Option<CodeLabel>,
) -> Vec<(std::ops::Range<usize>, CodeLabel)> {
    use typst_syntax::{LinkedNode, SyntaxKind, ast};
    let hash = usize::from(source.starts_with('#'));
    let root = typst_syntax::parse_code(&source[hash..]);
    if root.diagnosis().errors {
        return Vec::new();
    }
    fn walk(
        n: &LinkedNode,
        label: &dyn Fn(&str) -> Option<CodeLabel>,
        out: &mut Vec<(std::ops::Range<usize>, CodeLabel)>,
    ) {
        for (i, c) in n.children().enumerate() {
            let place = match n.kind() {
                SyntaxKind::Args | SyntaxKind::Markup => true,
                // A named argument's value, not its name.
                SyntaxKind::Named => i > 0,
                _ => false,
            };
            if place
                && c.get().cast::<ast::Expr>().is_some()
                && let Some(l) = label(&c.get().full_text())
            {
                out.push((c.range(), l));
                continue;
            }
            walk(&c, label, out);
        }
    }
    let mut out = Vec::new();
    walk(&LinkedNode::new(&root), &label, &mut out);
    for (r, _) in &mut out {
        *r = r.start + hash..r.end + hash;
    }
    out
}

/// Code on one line, to tell what it is: its lines joined (`#grid(\n  columns: 2,\n  […],\n)` →
/// `#grid(columns: 2, […])`), without line comments.
fn one_line(code: &str) -> String {
    let mut out = String::new();
    for line in code.trim().lines() {
        // A comment (`// ..` after a space or at the line's start; not `https://`).
        let line = match line.match_indices("//").find(|(i, _)| {
            line[..*i]
                .chars()
                .next_back()
                .is_none_or(char::is_whitespace)
        }) {
            Some((i, _)) => &line[..i],
            None => line,
        };
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        // Nothing between brackets and what they hold (but a space inside braces, `{ if .. }`); a
        // space between arguments. A trailing comma goes before the closing bracket.
        let open = out.ends_with(['(', '[']);
        let close = line.starts_with([')', ']']);
        if close && out.ends_with(',') {
            out.pop();
        }
        if !out.is_empty() && !open && !close {
            out.push(' ');
        }
        out.push_str(line);
    }
    out
}

/// One line. Props compare by value, so unchanged lines skip re-rendering.
#[component]
fn LineView(line: Line, marker: Option<String>, hidden: bool) -> Element {
    let editor = use_context::<Editor>();
    // The host's names for code (a chip instead of the code).
    let labels = (editor.code_labels)();
    let label = |kind: InlineAtomKind, source: &str| {
        let labels = labels.as_ref().filter(|_| kind == InlineAtomKind::Code)?;
        labels.label(source)
    };
    let style = format!("--depth: {}", line.depth);
    let len = line.len;
    // A paragraph that is one call (`#text(13pt, ..)`): more than its name, to tell it apart.
    // The parts of a call the host names show as chips after its code, with `…` in their place
    // in a lone call's.
    let lone = |s: &Span| match &s.atom {
        Some(a) if a.kind == InlineAtomKind::Code => {
            let named = match &labels {
                Some(l) => named_parts(&a.source, |c| l.label(c)),
                None => Vec::new(),
            };
            let text = if line.spans.len() == 1 {
                let mut code = a.source.clone();
                for (r, _) in named.iter().rev() {
                    code.replace_range(r.clone(), "…");
                }
                cut(&one_line(&code), 60)
            } else {
                s.text.clone()
            };
            (text, named.into_iter().map(|(_, l)| l).collect())
        }
        _ => (s.text.clone(), Vec::new()),
    };
    let spans = rsx! {
        for (i, s) in line.spans.iter().enumerate() {
            if let Some(atom) = &s.atom {
                if let Some(chip) = label(atom.kind, &atom.source) {
                    span {
                        key: "{i}",
                        class: "ia ia-chip {mark_classes(s.marks)}",
                        "data-atom": "1",
                        contenteditable: "false",
                        title: chip.hint.as_deref().unwrap_or(&atom.source),
                        "{chip.text}"
                    }
                } else {
                    for (text, chips) in [lone(s)] {
                        span {
                            key: "{i}",
                            class: "ia {inline_atom_class(atom.kind)} {mark_classes(s.marks)}",
                            class: if !chips.is_empty() { "with-parts" },
                            "data-atom": "1",
                            contenteditable: "false",
                            title: "{atom.source}",
                            if chips.is_empty() {
                                "{text}"
                            } else {
                                // The code gives way (cut short) so its chips stay on its row.
                                span { class: "ia-text", "{text}" }
                                for (j, chip) in chips.iter().enumerate() {
                                    span {
                                        key: "{j}",
                                        class: "ia-chip ia-part",
                                        title: chip.hint.clone().unwrap_or_else(|| atom.source.clone()),
                                        "{chip.text}"
                                    }
                                }
                            }
                        }
                    }
                }
            } else {
                span { key: "{i}", class: mark_classes(s.marks), "{s.text}" }
            }
        }
        if len == 0 {
            br {}
        }
    };
    // Code the host names, on a line of its own: the chip as the line's text.
    if let LineKind::Atom(atom) = &line.kind
        && atom.kind == AtomKind::Code
        && atom.holes.is_empty()
        && let Some(chip) = label(InlineAtomKind::Code, &atom.source)
    {
        return rsx! {
            div {
                class: "ln atom chip-line",
                style,
                hidden,
                contenteditable: "false",
                "data-len": "0",
                title: chip.hint.as_deref().unwrap_or(&atom.source),
                span { class: "ia ia-chip", "{chip.text}" }
            }
        };
    }
    // Spacing, rules and comments: quiet lines, not code boxes.
    if let LineKind::Atom(atom) = &line.kind
        && atom.holes.is_empty()
        && let Some((class, text)) = quiet_line(atom)
    {
        return rsx! {
            div {
                class: "ln atom quiet {class}",
                style,
                hidden,
                contenteditable: "false",
                "data-len": "0",
                title: "{atom.source}",
                span { class: "quiet-text", "{text}" }
            }
        };
    }
    let phantom = if line.is_phantom() { " phantom" } else { "" };
    match &line.kind {
        LineKind::Paragraph => {
            // What typing on a new empty line does, shown while the caret is on it.
            let hint = line.is_phantom().then_some("Type to add a paragraph");
            rsx! {
                p { class: "ln{phantom}", style, "data-len": "{len}", "data-hint": hint, {spans} }
            }
        }
        LineKind::Heading(level) => {
            let class = format!("ln{phantom}");
            // The number the heading rule gives it (drawn before the text, outside it).
            let number = marker.unwrap_or_default();
            match level {
                1 => {
                    rsx! { h1 { class, style, "data-len": "{len}", "data-number": number, {spans} } }
                }
                2 => {
                    rsx! { h2 { class, style, "data-len": "{len}", "data-number": number, {spans} } }
                }
                3 => {
                    rsx! { h3 { class, style, "data-len": "{len}", "data-number": number, {spans} } }
                }
                4 => {
                    rsx! { h4 { class, style, "data-len": "{len}", "data-number": number, {spans} } }
                }
                5 => {
                    rsx! { h5 { class, style, "data-len": "{len}", "data-number": number, {spans} } }
                }
                _ => {
                    rsx! { h6 { class, style, "data-len": "{len}", "data-number": number, {spans} } }
                }
            }
        }
        LineKind::Item(item) => {
            let kind = match item {
                ItemStyle::Bullet => "bullet",
                ItemStyle::Numbered(_) => "numbered",
                ItemStyle::Term(_) => "term",
            };
            rsx! {
                div {
                    class: "ln item {kind}{phantom}",
                    style,
                    "data-len": "{len}",
                    "data-marker": marker.unwrap_or_default(),
                    {spans}
                }
            }
        }
        LineKind::Atom(atom) => {
            let preview: String = match &atom.table {
                Some(t) => format!("{} columns", t.columns),
                None => cut(&one_line(&atom.source), 160),
            };
            rsx! {
                div {
                    class: if atom.table.is_some() { "ln atom table-tab" } else { "ln atom" },
                    style,
                    hidden,
                    contenteditable: "false",
                    "data-len": "0",
                    title: "{atom.source}",
                    span { class: "atom-kind", {if atom.label.is_empty() { atom_name(atom.kind) } else { atom.label.as_str() }} }
                    code { class: "atom-src", "{preview}" }
                }
            }
        }
    }
}

/// The marker each list item shows (numbers counted per level), and each top-level heading's
/// number when the document numbers its headings (`heading_pattern`).
fn list_markers(lines: &[Line], heading_pattern: Option<&str>) -> Vec<Option<String>> {
    let mut counters: Vec<u64> = Vec::new();
    let mut headings: Vec<u64> = Vec::new();
    lines
        .iter()
        .map(|l| match &l.kind {
            LineKind::Heading(level) if l.depth == 0 => {
                counters.clear();
                let pattern = heading_pattern?;
                headings.resize(*level, 0);
                headings[level - 1] += 1;
                Some(numbering(pattern, &headings))
            }
            LineKind::Item(item) => {
                counters.resize(l.depth + 1, 0);
                Some(match item {
                    ItemStyle::Bullet => {
                        counters[l.depth] = 0;
                        ["•", "‣", "–"][l.depth % 3].to_owned()
                    }
                    ItemStyle::Numbered(n) => {
                        let c = &mut counters[l.depth];
                        *c = n.unwrap_or(*c + 1);
                        format!("{c}.")
                    }
                    ItemStyle::Term(term) => format!("{term}:"),
                })
            }
            LineKind::Paragraph if l.is_phantom() => None,
            _ => {
                counters.truncate(l.depth);
                None
            }
        })
        .collect()
}

fn mark_classes(m: Marks) -> String {
    const CLASSES: [(Marks, &str); 12] = [
        (STRONG, "strong"),
        (EMPH, "emph"),
        (UNDERLINE, "underline"),
        (OVERLINE, "overline"),
        (STRIKE, "strike"),
        (HIGHLIGHT, "highlight"),
        (SUB, "sub"),
        (SUPER, "super"),
        (SMALLCAPS, "smallcaps"),
        (FOOTNOTE, "footnote"),
        (STYLED, "styled"),
        (LINK, "link-text"),
    ];
    let mut out = String::new();
    for (bit, class) in CLASSES {
        if m & bit != 0 {
            if !out.is_empty() {
                out.push(' ');
            }
            out.push_str(class);
        }
    }
    out
}

fn inline_atom_class(k: InlineAtomKind) -> &'static str {
    match k {
        InlineAtomKind::Raw => "ia-raw",
        InlineAtomKind::Math => "ia-math",
        InlineAtomKind::Link => "ia-link",
        InlineAtomKind::Ref => "ia-ref",
        InlineAtomKind::Label => "ia-label",
        InlineAtomKind::Comment => "ia-comment",
        InlineAtomKind::Code => "ia-code",
        InlineAtomKind::Linebreak => "ia-break",
    }
}

/// How a layout line shows quietly: its class and its text. Vertical space (`#v(..)`), a rule
/// (`#line(..)`), a column break and a comment are part of the layout, not of what a writer
/// edits, so they show as faint lines instead of code boxes.
fn quiet_line(atom: &AtomLine) -> Option<(&'static str, String)> {
    match atom.kind {
        AtomKind::Comment => {
            let first = atom.source.trim().lines().next().unwrap_or_default();
            let text = first.trim_start_matches("//").trim_start_matches("/*");
            Some(("comment", text.trim_end_matches("*/").trim().to_owned()))
        }
        AtomKind::Code => match atom.label.as_str() {
            "v" => Some(("space", format!("Space {}", call_args(&atom.source)?))),
            "line" => Some(("rule", "Line".to_owned())),
            "colbreak" => Some(("break", "Column break".to_owned())),
            _ => None,
        },
        _ => None,
    }
}

/// The arguments of a one-line call without content (`#v(1.2cm)` → `1.2cm`).
fn call_args(source: &str) -> Option<&str> {
    let source = source.trim();
    let (_, rest) = source.split_once('(')?;
    let args = rest.strip_suffix(')')?;
    (!args.contains(['(', ')', '\n'])).then_some(args.trim())
}

fn atom_name(k: AtomKind) -> &'static str {
    match k {
        AtomKind::Code => "code",
        AtomKind::Raw => "raw",
        AtomKind::Equation => "equation",
        AtomKind::Image => "image",
        AtomKind::Figure => "figure",
        AtomKind::Table => "table",
        AtomKind::PageBreak => "page break",
        AtomKind::Template => "template",
        AtomKind::Container => "block",
        AtomKind::Comment => "comment",
        AtomKind::Error => "error",
    }
}

/// Keep familiar ids for names, but never put arbitrary quoted keys (spaces, quotes,
/// newlines, etc.) directly into an HTML id.
fn key_id(k: &str) -> String {
    if typst_syntax::is_ident(k) && !k.starts_with("k_") {
        return k.to_owned();
    }
    use std::fmt::Write;
    let mut id = String::from("k_");
    for b in k.bytes() {
        write!(&mut id, "{b:02x}").unwrap();
    }
    id
}

/// A literal field or nested value. Only the individual expressions are shown read-only.
fn data(
    editor: Editor,
    line: usize,
    name: String,
    path: Vec<Step>,
    label: String,
    value: Value,
) -> Element {
    let edit = {
        let name = name.clone();
        move |edit: ValueEdit| {
            editor.command(Command::EditField {
                line,
                name: name.clone(),
                edit,
            });
        }
    };
    let id = std::iter::once(editor.id(&format!("field-{name}")))
        .chain(path.iter().map(|s| match s {
            Step::Index(i) => i.to_string(),
            Step::Key(k) => key_id(k),
        }))
        .collect::<Vec<_>>()
        .join("-");
    let child = |step: Step| {
        let mut p = path.clone();
        p.push(step);
        p
    };
    let date_input = |p: Vec<Step>, value: String| {
        let edit = edit.clone();
        rsx! {
            input {
                id: "{id}", r#type: "date", "aria-label": "{label}",
                min: "0001-01-01", max: "9999-12-31", required: !value.is_empty(),
                value: "{value}",
                oninput: move |e| {
                    if let Some(date) = parse_date(&e.value()) {
                        edit(ValueEdit::SetDate(p.clone(), date));
                    }
                },
            }
        }
    };
    match value {
        Value::Str(s) => {
            rsx! {
                input {
                    id: "{id}",
                    r#type: "text",
                    "aria-label": "{label}",
                    value: "{s}",
                    oninput: move |e| edit(ValueEdit::SetStr(path.clone(), e.value())),
                }
            }
        }
        Value::Int(i) => rsx! {
            input {
                id: "{id}", r#type: "number", "aria-label": "{label}", step: "1", required: true,
                value: "{i}",
                oninput: move |e| {
                    if let Ok(i) = e.value().parse() {
                        edit(ValueEdit::SetInt(path.clone(), i));
                    }
                },
            }
        },
        Value::Float(f) => rsx! {
            input {
                id: "{id}", r#type: "number", "aria-label": "{label}", step: "any", required: true,
                value: "{f}",
                oninput: move |e| {
                    if let Ok(f) = e.value().parse::<f64>() && f.is_finite() {
                        edit(ValueEdit::SetFloat(path.clone(), f));
                    }
                },
            }
        },
        Value::Date(date) => date_input(path, date.to_string()),
        Value::Bool(b) => {
            rsx! {
                input {
                    id: "{id}",
                    r#type: "checkbox",
                    "aria-label": "{label}",
                    checked: b,
                    onchange: move |e| edit(ValueEdit::SetBool(path.clone(), e.checked())),
                }
            }
        }
        Value::Array(items) => {
            // A date and its display pattern are two fields, not interchangeable list rows.
            // A lone string is ambiguous: only infer a missing date on a date field.
            let is_date = label.eq_ignore_ascii_case("date") || label.ends_with(" date");
            let pair = match items.as_slice() {
                [] if is_date => return date_input(path, String::new()),
                [Value::Date(d)] if is_date => {
                    return date_input(child(Step::Index(0)), d.to_string());
                }
                [Value::Date(d), Value::Str(s)] => Some((Some(d), s, 1)),
                [Value::Str(s), Value::Date(d)] => Some((Some(d), s, 0)),
                [Value::Str(s)] if is_date => Some((None, s, 0)),
                [Value::Str(s), Value::Str(b)] if is_date && b.is_empty() => Some((None, s, 0)),
                [Value::Str(b), Value::Str(s)] if is_date && b.is_empty() => Some((None, s, 1)),
                _ => None,
            };
            if let Some((date, pattern, index)) = pair {
                let p = match date {
                    Some(_) => child(Step::Index(1 - index)),
                    None => path.clone(),
                };
                let input = date_input(p, date.map(ToString::to_string).unwrap_or_default());
                let format_path = child(Step::Index(index));
                return rsx! {
                    div { class: if path.is_empty() { "field" } else { "list-field" },
                        {input}
                        label { r#for: "{id}-format", "{label} format" }
                        input {
                            id: "{id}-format", r#type: "text", value: "{pattern}",
                            oninput: move |e| edit(ValueEdit::SetStr(format_path.clone(), e.value())),
                        }
                    }
                };
            }
            // A list of tuples adds rows; each unnamed tuple adds positional values.
            let noun = if !items.is_empty() && items.iter().all(|v| matches!(v, Value::Array(_))) {
                "row".to_owned()
            } else if matches!(path.last(), Some(Step::Index(_))) {
                "value".to_owned()
            } else {
                singular(&label).unwrap_or_else(|| "item".into())
            };
            let item_label = sentence_case(&noun);
            let add_noun = if items.is_empty()
                && !editor.rich.peek().model.has_blank_item(line, &name, &path)
            {
                "text item"
            } else {
                &noun
            };
            let add = path.clone();
            rsx! {
                div { class: "list-field",
                    for (i, item) in items.into_iter().enumerate() {
                        div { key: "{i}", class: "list-entry",
                            {data(
                                editor, line, name.clone(), child(Step::Index(i)),
                                format!("{item_label} {}", i + 1), item,
                            )}
                            button {
                                r#type: "button",
                                class: "list-remove",
                                id: "{id}-{i}-remove",
                                title: "Remove {noun} {i + 1}",
                                "aria-label": "Remove {noun} {i + 1}",
                                onclick: {
                                    let p = child(Step::Index(i));
                                    let edit = edit.clone();
                                    move |_| edit(ValueEdit::Remove(p.clone()))
                                },
                                {crate::icons::close()}
                            }
                        }
                    }
                    button {
                        r#type: "button",
                        class: "list-add",
                        id: "{id}-add",
                        onclick: {
                            let edit = edit.clone();
                            move |_| edit(ValueEdit::Push(add.clone()))
                        },
                        {crate::icons::plus()}
                        span { "Add {add_noun}" }
                    }
                }
            }
        }
        Value::Dict(pairs) => {
            let keys = Rc::new(pairs.iter().map(|(k, _)| k.clone()).collect::<HashSet<_>>());
            let kind = pairs
                .iter()
                .find_map(|(_, v)| match v {
                    Value::Int(_) => Some("integer"),
                    Value::Float(_) => Some("decimal"),
                    Value::Bool(_) => Some("boolean"),
                    Value::Str(_) => Some("text"),
                    _ => None,
                })
                .unwrap_or("text");
            let add = path.clone();
            rsx! {
                div { class: "record",
                    for (i, (k, v)) in pairs.into_iter().enumerate() {
                        div { key: "{i}", class: "record-row",
                            RecordKey {
                                id: "{id}-key-{i}", name: k.clone(), keys: keys.clone(),
                                on_rename: {
                                    let p = child(Step::Key(k.clone()));
                                    let edit = edit.clone();
                                    move |new| edit(ValueEdit::Rename(p.clone(), new))
                                },
                            }
                            {data(editor, line, name.clone(), child(Step::Key(k.clone())), k.clone(), v)}
                            button {
                                r#type: "button", class: "list-remove", id: "{id}-key-{i}-remove",
                                title: "Remove {k}", "aria-label": "Remove {k}",
                                onclick: {
                                    let p = child(Step::Key(k.clone()));
                                    let edit = edit.clone();
                                    move |_| edit(ValueEdit::Remove(p.clone()))
                                },
                                {crate::icons::close()}
                            }
                        }
                    }
                    AddKey {
                        id: "{id}", keys, kind,
                        on_add: move |(k, v)| edit(ValueEdit::AddKey(add.clone(), k, v)),
                    }
                }
            }
        }
        Value::Other(code) => in_source(editor, line, name, path, &id, &code),
    }
}

#[component]
fn RecordKey(
    id: String,
    name: String,
    keys: Rc<HashSet<String>>,
    on_rename: EventHandler<String>,
) -> Element {
    // Keep the draft separate from the path used by the row's value. Commit the
    // whole name in one undo step; a duplicate can never redirect a value edit.
    let mut draft = use_signal(|| None::<String>);
    let shown = draft().unwrap_or_else(|| name.clone());
    let duplicate = shown != name && keys.contains(&shown);
    rsx! {
        input {
            id, class: "record-key", r#type: "text", value: "{shown}",
            title: "Rename {name}", "aria-label": "Rename {name}",
            "aria-invalid": "{duplicate}",
            oninput: move |e| draft.set(Some(e.value())),
            onchange: move |e| {
                if e.value() != name && !keys.contains(&e.value()) {
                    on_rename.call(e.value());
                }
            },
            onblur: move |_| draft.set(None),
        }
        if duplicate {
            span { class: "key-error", role: "alert", "Key already in use" }
        }
    }
}

#[component]
fn AddKey(
    id: String,
    keys: Rc<HashSet<String>>,
    kind: &'static str,
    on_add: EventHandler<(String, Value)>,
) -> Element {
    let mut adding = use_signal(|| false);
    let mut key = use_signal(String::new);
    let mut ty = use_signal(|| kind.to_owned());
    let duplicate = keys.contains(&key());
    rsx! {
        if adding() {
            div { class: "key-add",
                input {
                    r#type: "text", id: "{id}-new-key", placeholder: "Key", "aria-label": "New key",
                    value: "{key}", "aria-invalid": "{duplicate}",
                    oninput: move |e| key.set(e.value()),
                }
                select { id: "{id}-new-type", "aria-label": "Value type", onchange: move |e| ty.set(e.value()),
                    for (value, label) in [("text", "Text"), ("integer", "Integer"), ("decimal", "Decimal"), ("boolean", "Checkbox")] {
                        option { value, selected: ty() == value, "{label}" }
                    }
                }
                button {
                    r#type: "button", class: "list-add", id: "{id}-confirm-key", disabled: key().is_empty() || duplicate,
                    onclick: move |_| {
                        let value = match ty().as_str() {
                            "integer" => Value::Int(0),
                            "decimal" => Value::Float(0.0),
                            "boolean" => Value::Bool(false),
                            _ => Value::Str(String::new()),
                        };
                        on_add.call((key(), value));
                        adding.set(false);
                    },
                    "Add"
                }
                button {
                    r#type: "button", class: "list-remove", "aria-label": "Cancel", title: "Cancel",
                    onclick: move |_| adding.set(false),
                    {crate::icons::close()}
                }
                if duplicate {
                    span { class: "key-error", role: "alert", "Key already in use" }
                }
            }
        } else {
            button {
                r#type: "button", class: "list-add", id: "{id}-add-key",
                onclick: move |_| {
                    key.set(String::new());
                    ty.set(kind.to_owned());
                    adding.set(true);
                },
                {crate::icons::plus()}
                span { "Add key" }
            }
        }
    }
}

/// A number in a Typst numbering pattern: `numbering("1.1", 2, 3)` is "2.3", and `"1."` repeats
/// its last counting symbol, with the suffix as the separator: "2.3.".
fn numbering(pattern: &str, numbers: &[u64]) -> String {
    let mut pieces: Vec<(String, char)> = Vec::new();
    let mut prefix = String::new();
    for c in pattern.chars() {
        if matches!(c, '1' | 'a' | 'A' | 'i' | 'I') {
            pieces.push((std::mem::take(&mut prefix), c));
        } else {
            prefix.push(c);
        }
    }
    let suffix = prefix;
    let Some(last) = pieces.last().cloned() else {
        return pattern.to_owned();
    };
    let mut out = String::new();
    for (i, &n) in numbers.iter().enumerate() {
        match pieces.get(i) {
            Some((prefix, kind)) => {
                out.push_str(prefix);
                out.push_str(&count_as(*kind, n));
            }
            None => {
                out.push_str(if last.0.is_empty() { &suffix } else { &last.0 });
                out.push_str(&count_as(last.1, n));
            }
        }
    }
    out.push_str(&suffix);
    out
}

fn count_as(kind: char, n: u64) -> String {
    match kind {
        'a' | 'A' => {
            let mut s = String::new();
            let mut n = n;
            while n > 0 {
                n -= 1;
                s.insert(0, (b'a' + (n % 26) as u8) as char);
                n /= 26;
            }
            if kind == 'A' { s.to_uppercase() } else { s }
        }
        'i' | 'I' => {
            const ROMAN: [(u64, &str); 13] = [
                (1000, "m"),
                (900, "cm"),
                (500, "d"),
                (400, "cd"),
                (100, "c"),
                (90, "xc"),
                (50, "l"),
                (40, "xl"),
                (10, "x"),
                (9, "ix"),
                (5, "v"),
                (4, "iv"),
                (1, "i"),
            ];
            let mut s = String::new();
            let mut n = n;
            for (v, r) in ROMAN {
                while n >= v {
                    s.push_str(r);
                    n -= v;
                }
            }
            if kind == 'I' { s.to_uppercase() } else { s }
        }
        _ => n.to_string(),
    }
}

/// The first family of a `font:` value (`"Inria Serif"` or `("Inria Serif", "Noto Serif")`).
fn first_font(value: &str) -> Option<String> {
    match typst_editor_model::value::parse(value) {
        Value::Str(s) => Some(s),
        Value::Array(items) => items.into_iter().find_map(|v| match v {
            Value::Str(s) => Some(s),
            _ => None,
        }),
        _ => None,
    }
    .filter(|f| !f.contains(['"', '\\', ';']))
}

#[cfg(test)]
mod tests {

    #[test]
    fn code_on_one_line() {
        assert_eq!(
            one_line("#set page(\n  paper: \"a4\", // A4\n  margin: 2cm,\n)"),
            "#set page(paper: \"a4\", margin: 2cm)"
        );
        assert_eq!(
            one_line("#{\n  if x {\n    [a]\n  }\n}"),
            "#{ if x { [a] } }"
        );
    }

    #[test]
    fn named_parts_of_a_call() {
        let label = |c: &str| {
            (c == "field(\"org\")").then(|| CodeLabel {
                text: "Organization".into(),
                hint: None,
            })
        };
        let src = "#text(13pt, fill: accent, upper(field(\"org\")))";
        let parts = named_parts(src, label);
        assert_eq!(parts.len(), 1);
        assert_eq!(&src[parts[0].0.clone()], "field(\"org\")");
        assert_eq!(parts[0].1.text, "Organization");
        // In content, and as a named argument's value; never a name.
        let src = "#box(width: field(\"org\"))[#field(\"org\")]";
        assert_eq!(named_parts(src, label).len(), 2);
        assert!(named_parts("#field", label).is_empty());
    }

    #[test]
    fn heading_numbers_follow_the_pattern() {
        assert_eq!(numbering("1.", &[1]), "1.");
        assert_eq!(numbering("1.", &[2, 3]), "2.3.");
        assert_eq!(numbering("1.1", &[2, 3]), "2.3");
        assert_eq!(numbering("1.a)", &[1, 2]), "1.b)");
        assert_eq!(numbering("I.", &[4]), "IV.");
        assert_eq!(numbering("A.1", &[28, 1]), "AB.1");
    }

    #[test]
    fn fonts_and_labels() {
        assert_eq!(
            first_font("\"Inria Serif\"").as_deref(),
            Some("Inria Serif")
        );
        assert_eq!(first_font("(\"A\", \"B\")").as_deref(), Some("A"));
        assert_eq!(first_font("fonts.main"), None);
        assert_eq!(humanize("first-line-indent"), "First line indent");
        assert_eq!(humanize("affiliation"), "Affiliation");
        assert_eq!(humanize("dateFormat"), "Date format");
        assert_eq!(singular("authors").as_deref(), Some("author"));
        assert_eq!(singular("addresses").as_deref(), Some("address"));
        assert_eq!(singular("categories").as_deref(), Some("category"));
        assert_eq!(singular("data"), None);
    }
    use super::*;

    #[test]
    fn numbered_items_count_per_level() {
        let model = Model::new("+ a\n+ b\n  + c\n  + d\n+ e\n\nText\n\n+ f\n");
        let markers = list_markers(model.lines(), None);
        let shown: Vec<&str> = markers
            .iter()
            .map(|m| m.as_deref().unwrap_or("-"))
            .collect();
        assert_eq!(
            shown,
            ["1.", "2.", "1.", "2.", "3.", "-", "1.", "-"][..shown.len()]
        );
    }

    #[test]
    fn typing_and_enter_through_messages() {
        let mut rich = Rich::new("Hello\n");
        let input = |seq, it: &str, data: Option<&str>, at: P| Msg::Input {
            seq,
            it: it.into(),
            data: data.map(Into::into),
            from: Some(at),
            to: Some(at),
            native: false,
        };
        let out = handle(&mut rich, input(1, "insertText", Some("!"), (0, 5)));
        assert_eq!(out.edit.map(|e| e.replacement).as_deref(), Some("!"));
        handle(&mut rich, input(2, "insertParagraph", None, (0, 6)));
        assert_eq!(rich.model.lines().len(), 2);
        assert_eq!(rich.sel, Selection::caret(Pos::new(1, 0)));
        handle(&mut rich, input(3, "insertText", Some("W"), (1, 0)));
        assert_eq!(rich.model.text(), "Hello!\n\nW\n");
        assert_eq!(rich.ack, 3);
        // Bold at a caret is stored for the next text.
        handle(
            &mut rich,
            Msg::Key {
                seq: 4,
                k: "bold".into(),
            },
        );
        assert!(rich.has_mark(STRONG));
        handle(
            &mut rich,
            Msg::Input {
                seq: 5,
                it: "insertText".into(),
                data: Some("b".into()),
                from: None,
                to: None,
                native: false,
            },
        );
        // Mid-word, `*b*` would not be strong: the function form.
        assert_eq!(rich.model.text(), "Hello!\n\nW#strong[b]\n");
    }
}

/// What a writer sees of the document's setup code: one quiet row that names what it sets,
/// with the settings and the code a click away. The code's own lines stay in the editor,
/// hidden until asked for.
#[component]
fn Setup(lines: Vec<usize>, show: Signal<bool>) -> Element {
    let editor = use_context::<Editor>();
    let rich = editor.rich.read();
    let mut parts: Vec<String> = Vec::new();
    for &i in &lines {
        let LineKind::Atom(a) = &rich.model.lines()[i].kind else {
            continue;
        };
        let part = match a.label.as_str() {
            l if l.starts_with("set ") => {
                let what = match &l[4..] {
                    "par" => "paragraph",
                    "list" | "enum" => "list",
                    other => other,
                };
                format!("{what} settings")
            }
            l if l.ends_with(".with") || a.kind == AtomKind::Template => {
                format!("the {} template", l.trim_end_matches(".with"))
            }
            "let" => "definitions".to_owned(),
            "import" => "imports".to_owned(),
            "show" => "styles".to_owned(),
            _ if a.kind == AtomKind::Comment => continue,
            _ => "code".to_owned(),
        };
        if !parts.contains(&part) {
            parts.push(part);
        }
    }
    drop(rich);
    // "page settings, text settings": "page and text settings".
    let settings: Vec<&str> = parts
        .iter()
        .filter_map(|p| p.strip_suffix(" settings"))
        .collect();
    let mut items: Vec<String> = Vec::new();
    if !settings.is_empty() {
        items.push(format!("{} settings", join(&settings)));
    }
    items.extend(parts.iter().filter(|p| !p.ends_with(" settings")).cloned());
    let summary = sentence_case(&join(&items.iter().map(String::as_str).collect::<Vec<_>>()));
    let shown = show();
    rsx! {
        div { id: editor.id("setup"), class: "setup",
            div { class: "setup-text",
                span { class: "setup-title", "Document setup" }
                span { class: "setup-summary", "{summary}" }
            }
            button {
                r#type: "button",
                id: editor.id("setup-settings"),
                onclick: move |_| editor.toggle(crate::Popover::Settings),
                "Settings…"
            }
            button {
                r#type: "button",
                id: editor.id("setup-code"),
                "aria-pressed": "{shown}",
                onclick: move |_| show.set(!shown),
                if shown { "Hide code" } else { "Show code" }
            }
        }
    }
}

/// "a", "a and b", "a, b and c".
fn join(items: &[&str]) -> String {
    match items {
        [] => String::new(),
        [one] => (*one).to_owned(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

fn sentence_case(s: &str) -> String {
    let mut chars = s.chars();
    chars
        .next()
        .map_or_else(String::new, |c| c.to_uppercase().chain(chars).collect())
}

/// A field's name as a label: `first-line-indent` is "First line indent".
pub fn humanize(name: &str) -> String {
    let mut words = String::new();
    let mut prev_lower = false;
    for c in name.chars() {
        if c == '-' || c == '_' {
            words.push(' ');
            prev_lower = false;
        } else if c.is_uppercase() && prev_lower {
            words.push(' ');
            words.extend(c.to_lowercase());
            prev_lower = false;
        } else {
            words.push(c);
            prev_lower = c.is_lowercase();
        }
    }
    sentence_case(words.trim())
}

/// The singular of a list's name, for its add button: `authors` adds an "author".
fn singular(name: &str) -> Option<String> {
    let name = humanize(name).to_lowercase();
    if let Some(stem) = name.strip_suffix("ies") {
        Some(format!("{stem}y"))
    } else if ["sses", "xes", "ches", "shes", "zes"]
        .iter()
        .any(|s| name.ends_with(s))
    {
        Some(name[..name.len() - 2].to_owned())
    } else {
        name.strip_suffix('s')
            .filter(|s| !s.ends_with('s'))
            .map(str::to_owned)
    }
}

/// A value the form cannot edit (an expression): shown as code, with the way to its source.
fn in_source(
    editor: Editor,
    line: usize,
    name: String,
    path: Vec<Step>,
    id: &str,
    code: &str,
) -> Element {
    let reveal = move |_| {
        let byte = {
            let rich = editor.rich.peek();
            rich.model
                .field_range(line, &name, &path)
                .map(|r| r.start)
                .or_else(|| rich.model.byte_at_pos(Pos::new(line, 0)))
        };
        editor.set_mode(crate::Mode::Source);
        if let Some(byte) = byte {
            let path = editor.open.peek().clone();
            spawn(editor.reveal(path, byte));
        }
    };
    rsx! {
        span { class: "in-source",
            code { id: "{id}", class: "field-code", title: "{code}", "{code}" }
            button { r#type: "button", class: "link-button", title: "This value is code: edit it in the source", onclick: reveal, "Edit in source" }
        }
    }
}
