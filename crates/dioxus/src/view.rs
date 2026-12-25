//! The editor's components besides the visual editor itself: the source, the pages, the
//! formatting bar, zoom, the status and the problems list.

use diotypst::{LivePage, PageClick, PageZoom, PreviewPage, typst_session, use_live_preview};
use dioxus::prelude::*;
use typst_editor_engine::{PackageSpec, Recovery, SessionError, Severity, Snapshot};
use typst_editor_model::editor::{BlockType, Command, EMPH, STRONG, TableOp, UNDERLINE};

use crate::{Editor, Marker, Mode, Popover, icons, page_edit};

/// The block styles the Style menu offers.
const STYLES: [(&str, &str, BlockType, &str); 7] = [
    ("type-p", "Paragraph", BlockType::Paragraph, "Ctrl+Alt+0"),
    ("type-h1", "Heading 1", BlockType::Heading(1), "Ctrl+Alt+1"),
    ("type-h2", "Heading 2", BlockType::Heading(2), "Ctrl+Alt+2"),
    ("type-h3", "Heading 3", BlockType::Heading(3), "Ctrl+Alt+3"),
    ("type-h4", "Heading 4", BlockType::Heading(4), "Ctrl+Alt+4"),
    ("type-h5", "Heading 5", BlockType::Heading(5), "Ctrl+Alt+5"),
    ("type-h6", "Heading 6", BlockType::Heading(6), "Ctrl+Alt+6"),
];

/// Formatting for the visual editor: history, block style, text style, link, lists, insert, and
/// a table's rows and columns while the caret is in one. The buttons keep the focus in the
/// editor. In the source view the bar stays, disabled, so the layout does not jump.
///
/// A narrow bar (a form field, a side panel) keeps to one row: it folds undo and redo, then
/// indent and outdent, then the lists into a More menu, and shows Link and Insert as icons. A host
/// can also leave groups out.
#[component]
pub fn FormatBar(
    /// Offer editing on the pages (experimental).
    #[props(default)]
    page_editing: bool,
    /// Undo and redo.
    #[props(default = true)]
    history: bool,
    /// The paragraph and heading menu.
    #[props(default = true)]
    block_style: bool,
    /// The lists, with indent and outdent.
    #[props(default = true)]
    lists: bool,
    /// The link button.
    #[props(default = true)]
    link: bool,
    /// The insert menu (a table, an image, a page break).
    #[props(default = true)]
    insert: bool,
    /// Hide uploads for text-only fields while keeping tables and page breaks.
    #[props(default = true)]
    image_upload: bool,
) -> Element {
    let editor = use_context::<Editor>();
    let _ = (editor.caret)();
    let off = (editor.mode)() != Mode::Rich;
    let rich = editor.rich.read();
    let ty = rich.line_type();
    let (bold, italic, underline) = (
        rich.has_mark(STRONG),
        rich.has_mark(EMPH),
        rich.has_mark(UNDERLINE),
    );
    let (undo, redo) = (rich.model.can_undo(), rich.model.can_redo());
    let in_table = rich.model.can_edit_table(rich.sel.head) && !off;
    drop(rich);
    let in_list = matches!(ty, Some(BlockType::Bullet | BlockType::Numbered));
    let on = |b: bool| if b { "on" } else { "" };
    let style_open = (editor.popover)() == Some(Popover::Style);
    let more_open = (editor.popover)() == Some(Popover::More);
    let bullet = ty == Some(BlockType::Bullet);
    let numbered = ty == Some(BlockType::Numbered);
    let list_toggle = move |t: BlockType| {
        Command::SetType(if ty == Some(t) {
            BlockType::Paragraph
        } else {
            t
        })
    };
    let style = match ty {
        Some(BlockType::Bullet | BlockType::Numbered) => "List",
        Some(t) => STYLES
            .iter()
            .find(|s| s.2 == t)
            .map_or("Paragraph", |s| s.1),
        None => "Style",
    };
    // What a narrow bar shows instead.
    let short = match ty {
        Some(BlockType::Paragraph) => "Text".to_string(),
        Some(BlockType::Heading(n)) => format!("H{n}"),
        _ => style.to_string(),
    };
    let set_type = move |t: BlockType| {
        editor.command(Command::SetType(t));
        editor.close_popover(true);
    };
    rsx! {
        div { class: "format", onmousedown: |e| e.prevent_default(),
            if history {
                div { class: "segmented fmt-history", role: "group", "aria-label": "History",
                    button {
                        r#type: "button",
                        id: editor.id("undo"),
                        title: "Undo (Ctrl+Z)",
                        "aria-label": "Undo",
                        disabled: off || !undo,
                        onclick: move |_| editor.command(Command::Undo),
                        {icons::undo()}
                    }
                    button {
                        r#type: "button",
                        id: editor.id("redo"),
                        title: "Redo (Ctrl+Shift+Z)",
                        "aria-label": "Redo",
                        disabled: off || !redo,
                        onclick: move |_| editor.command(Command::Redo),
                        {icons::redo()}
                    }
                }
            }
            if block_style {
                div { class: "menu-anchor",
                    button {
                        r#type: "button",
                        id: editor.id("style"),
                        class: if style_open { "style-button on" } else { "style-button" },
                        disabled: off || ty.is_none(),
                        title: "Paragraph or heading",
                        "aria-haspopup": "menu",
                        "aria-expanded": "{style_open}",
                        onclick: move |_| editor.toggle(Popover::Style),
                        span { class: "style-long", "{style}" }
                        span { class: "style-short", "{short}" }
                        {icons::chevron()}
                    }
                    if style_open {
                        div { class: "popover style-menu", role: "menu",
                            for (id, label, t, keys) in STYLES {
                                button {
                                    r#type: "button",
                                    key: "{id}",
                                    id: editor.id(id),
                                    class: if ty == Some(t) { "menu-item style-item on" } else { "menu-item style-item" },
                                    "data-style": "{label}",
                                    role: "menuitemradio",
                                    "aria-checked": "{ty == Some(t)}",
                                    onclick: move |_| set_type(t),
                                    span { class: "style-sample", "{label}" }
                                    span { class: "keys", "{keys}" }
                                }
                            }
                        }
                    }
                }
            }
            div { class: "segmented", role: "group", "aria-label": "Text style",
                button {
                    r#type: "button",
                    id: editor.id("bold"),
                    title: "Bold (Ctrl+B)",
                    "aria-label": "Bold",
                    "aria-pressed": "{bold}",
                    class: on(bold),
                    disabled: off,
                    onclick: move |_| editor.command(Command::ToggleMark(STRONG)),
                    b { "B" }
                }
                button {
                    r#type: "button",
                    id: editor.id("italic"),
                    title: "Italic (Ctrl+I)",
                    "aria-label": "Italic",
                    "aria-pressed": "{italic}",
                    class: on(italic),
                    disabled: off,
                    onclick: move |_| editor.command(Command::ToggleMark(EMPH)),
                    i { "I" }
                }
                button {
                    r#type: "button",
                    id: editor.id("underline"),
                    title: "Underline (Ctrl+U)",
                    "aria-label": "Underline",
                    "aria-pressed": "{underline}",
                    class: if underline { "fmt-underline on" } else { "fmt-underline" },
                    disabled: off,
                    onclick: move |_| editor.command(Command::ToggleMark(UNDERLINE)),
                    u { "U" }
                }
            }
            if link {
                crate::insert::LinkMenu { disabled: off }
            }
            if lists {
                div { class: "segmented fmt-lists", role: "group", "aria-label": "Lists",
                    button {
                        r#type: "button",
                        id: editor.id("type-bullet"),
                        title: "Bulleted list (Ctrl+Shift+8)",
                        "aria-label": "Bulleted list",
                        "aria-pressed": "{bullet}",
                        class: on(bullet),
                        disabled: off || ty.is_none(),
                        onclick: move |_| editor.command(list_toggle(BlockType::Bullet)),
                        {icons::bullets()}
                    }
                    button {
                        r#type: "button",
                        id: editor.id("type-numbered"),
                        title: "Numbered list (Ctrl+Shift+7)",
                        "aria-label": "Numbered list",
                        "aria-pressed": "{numbered}",
                        class: on(numbered),
                        disabled: off || ty.is_none(),
                        onclick: move |_| editor.command(list_toggle(BlockType::Numbered)),
                        {icons::numbers()}
                    }
                    button {
                        r#type: "button",
                        class: "fmt-indent",
                        id: editor.id("outdent"),
                        title: "Decrease indent (Shift+Tab)",
                        "aria-label": "Decrease indent",
                        disabled: off || !in_list,
                        onclick: move |_| editor.command(Command::Outdent),
                        {icons::outdent()}
                    }
                    button {
                        r#type: "button",
                        class: "fmt-indent",
                        id: editor.id("indent"),
                        title: "Increase indent (Tab)",
                        "aria-label": "Increase indent",
                        disabled: off || !in_list,
                        onclick: move |_| editor.command(Command::Indent),
                        {icons::indent()}
                    }
                }
            }
            if insert {
                crate::insert::InsertMenu { disabled: off, image_upload }
            }
            // What a narrow bar folds away (the stylesheet shows the button and each group as their
            // controls in the bar fold): history first, then indent, the lists, Underline and Link.
                div { class: "menu-anchor fmt-more",
                    button {
                        r#type: "button",
                        id: editor.id("more"),
                        class: on(more_open),
                        disabled: off,
                        title: "More formatting",
                        "aria-label": "More formatting",
                        "aria-haspopup": "menu",
                        "aria-expanded": "{more_open}",
                        onclick: move |_| editor.toggle(Popover::More),
                        {icons::more()}
                    }
                    if more_open {
                        div { class: "popover more-menu", id: editor.id("more-menu"), role: "menu",
                            if history {
                                div { class: "more-group more-history", role: "group", "aria-label": "History",
                                    {more_item(editor, "more-undo", ("Undo", "Ctrl+Z"), undo, None, Command::Undo)}
                                    {more_item(editor, "more-redo", ("Redo", "Ctrl+Shift+Z"), redo, None, Command::Redo)}
                                }
                            }
                            if lists {
                                div { class: "more-group more-indent", role: "group", "aria-label": "Indent",
                                    {more_item(editor, "more-outdent", ("Decrease indent", "Shift+Tab"), in_list, None, Command::Outdent)}
                                    {more_item(editor, "more-indent", ("Increase indent", "Tab"), in_list, None, Command::Indent)}
                                }
                                div { class: "more-group more-lists", role: "group", "aria-label": "Lists",
                                    {more_item(editor, "more-bullet", ("Bulleted list", "Ctrl+Shift+8"), ty.is_some(), Some(bullet), list_toggle(BlockType::Bullet))}
                                    {more_item(editor, "more-numbered", ("Numbered list", "Ctrl+Shift+7"), ty.is_some(), Some(numbered), list_toggle(BlockType::Numbered))}
                                }
                            }
                            div { class: "more-group more-underline", role: "group", "aria-label": "Underline",
                                {more_item(editor, "more-underline", ("Underline", "Ctrl+U"), true, Some(underline), Command::ToggleMark(UNDERLINE))}
                            }
                            if link {
                                div { class: "more-group more-link", role: "group", "aria-label": "Link",
                                    // Its popover opens where the folded Link button is.
                                    button {
                                        r#type: "button",
                                        id: editor.id("more-link"),
                                        class: "menu-item style-item",
                                        role: "menuitem",
                                        "aria-haspopup": "dialog",
                                        onclick: move |_| editor.toggle(Popover::Link),
                                        span { "Link…" }
                                        span { class: "keys", "Ctrl+K" }
                                    }
                                }
                            }
                        }
                    }
                }
            if page_editing {
                button {
                    r#type: "button",
                    id: editor.id("page-edit"),
                    class: on((editor.page_edit)()),
                    "aria-pressed": "{(editor.page_edit)()}",
                    disabled: off,
                    title: "Experimental: type directly on the pages",
                    onclick: move |_| {
                        let on = !*editor.page_edit.peek();
                        editor.set_page_editing(on);
                    },
                    "Edit on page"
                }
            }
            if off {
                button {
                    r#type: "button",
                    id: editor.id("wrap"),
                    class: if (editor.wrap)() { "source-option on" } else { "source-option" },
                    "aria-pressed": "{(editor.wrap)()}",
                    title: "Wrap long lines in the source (hides the line numbers)",
                    onclick: move |_| { let mut w = editor.wrap; let v = !w(); w.set(v) },
                    "Wrap lines"
                }
            }
            // Table actions come last, so the controls before them stay where they are.
            if in_table {
                div { class: "segmented table-ops", role: "group", "aria-label": "Table",
                    span { class: "group-label", "Table" }
                    for (id, add, label, title, op) in [
                        ("row-add", true, "Row", "Add a row below", TableOp::AddRow { above: false }),
                        ("col-add", true, "Column", "Add a column to the right", TableOp::AddColumn { left: false }),
                        ("row-delete", false, "Row", "Delete this row", TableOp::DeleteRow),
                        ("col-delete", false, "Column", "Delete this column", TableOp::DeleteColumn),
                    ] {
                        button {
                            r#type: "button",
                            key: "{id}",
                            id: editor.id(id),
                            title,
                            "aria-label": title,
                            onclick: move |_| editor.command(Command::Table(op)),
                            if add { {icons::plus()} } else { {icons::minus()} }
                            span { "{label}" }
                        }
                    }
                }
            }
        }
    }
}

/// An item of the formatting bar's More menu: `(label, keys)`; `checked` for a toggle. It runs
/// the command, then gives the focus back to the editor.
fn more_item(
    editor: Editor,
    id: &'static str,
    (label, keys): (&str, &str),
    enabled: bool,
    checked: Option<bool>,
    command: Command,
) -> Element {
    rsx! {
        button {
            r#type: "button",
            id: editor.id(id),
            class: if checked == Some(true) { "menu-item style-item on" } else { "menu-item style-item" },
            role: if checked.is_some() { "menuitemcheckbox" } else { "menuitem" },
            "aria-checked": checked.map(|c| c.to_string()),
            disabled: !enabled,
            onclick: move |_| {
                editor.command(command.clone());
                editor.close_popover(true);
            },
            span { "{label}" }
            span { class: "keys", "{keys}" }
        }
    }
}

/// Switch between editing visually and editing the source.
#[component]
pub fn ViewSwitch() -> Element {
    let editor = use_context::<Editor>();
    let mode = (editor.mode)();
    rsx! {
        div { class: "segmented view-switch", role: "group", "aria-label": "View",
            button {
                r#type: "button",
                id: editor.id("mode-rich"),
                class: if mode == Mode::Rich { "on" } else { "" },
                "aria-pressed": "{mode == Mode::Rich}",
                title: "Edit the document as it reads",
                onclick: move |_| editor.switch_view(Mode::Rich),
                "Visual"
            }
            button {
                r#type: "button",
                id: editor.id("mode-source"),
                class: if mode == Mode::Source { "on" } else { "" },
                "aria-pressed": "{mode == Mode::Source}",
                title: "Edit the Typst source",
                onclick: move |_| editor.switch_view(Mode::Source),
                "Source"
            }
        }
    }
}

/// The project's text files, to switch between (nothing for a single file).
#[component]
pub fn FileSwitcher() -> Element {
    let editor = use_context::<Editor>();
    let open = (editor.open)();
    let main = (editor.main)();
    let texts: Vec<String> = (editor.paths)()
        .into_iter()
        .filter(|p| *p == main || typst_editor_engine::is_text_path(p))
        .collect();
    if texts.len() < 2 {
        return rsx! {};
    }
    rsx! {
        select {
            id: editor.id("file"),
            class: "file-switcher",
            "aria-label": "File",
            onchange: move |e| {
                spawn(editor.reveal(e.value(), 0));
            },
            for path in texts.iter() {
                option { key: "{path}", value: "{path}", selected: *path == open, "{path}" }
            }
        }
    }
}

/// Zoom for the pages: out, the scale, in, and fit to the width.
#[component]
pub fn ZoomControls() -> Element {
    let editor = use_context::<Editor>();
    rsx! {
        div { class: "segmented zoom-group", role: "group", "aria-label": "Zoom",
            button {
                r#type: "button",
                id: editor.id("zoom-out"),
                "aria-label": "Zoom out",
                title: "Zoom out",
                onclick: move |_| editor.zoom_by(-0.1),
                {icons::minus()}
            }
            span { class: "zoom", "aria-live": "polite", "{((editor.zoom)() * 100.0).round()}%" }
            button {
                r#type: "button",
                id: editor.id("zoom-in"),
                "aria-label": "Zoom in",
                title: "Zoom in",
                onclick: move |_| editor.zoom_by(0.1),
                {icons::plus()}
            }
            button {
                r#type: "button",
                id: editor.id("zoom-fit"),
                class: if (editor.fit)() { "on" } else { "" },
                "aria-pressed": "{(editor.fit)()}",
                title: "Fit the page to the width of the preview",
                onclick: move |_| editor.fit_width(),
                "Fit"
            }
        }
    }
}

/// "1 page", "3 pages".
fn count(n: usize, noun: &str) -> String {
    if n == 1 {
        format!("1 {noun}")
    } else {
        format!("{n} {noun}s")
    }
}

/// The layout's state: the pages, or that the preview waits for an error to be fixed (click to
/// go to it).
#[component]
pub fn Status() -> Element {
    let editor = use_context::<Editor>();
    let Some(s) = publication(editor) else {
        return rsx! { span { id: editor.id("status"), class: "layout-status", "data-generation": "0", role: "status", "Laying out…" } };
    };
    let r = &s.report;
    let token = r.generation;
    let attempt = r.generation.number();
    // While packages download, their imports fail: that is waiting, not an error to go to.
    let fetching = match &*s.fetching {
        [] => None,
        [one] => Some(format!("Downloading {one}…")),
        many => Some(format!("Downloading {} packages…", many.len())),
    };
    if let Some(text) = fetching {
        return rsx! {
            button {
                r#type: "button",
                id: editor.id("status"),
                class: "layout-status busy",
                role: "status",
                disabled: true,
                "data-generation": "{attempt}",
                "data-fetching": "{s.fetching.len()}",
                title: s.fetching.join(", "),
                "{text}"
            }
        };
    }
    let failed = r.errors > 0;
    // The first error, to go to from the status.
    let first = s
        .diagnostics
        .iter()
        .find(|d| d.severity == Severity::Error)
        .and_then(|d| d.path.clone().zip(d.range.clone()));
    rsx! {
        button {
            r#type: "button",
            id: editor.id("status"),
            class: if failed { "layout-status failed" } else { "layout-status" },
            role: "status",
            disabled: first.is_none() || editor.state.read().as_ref().is_some_and(|s| s.pending),
            "data-generation": "{attempt}",
            "data-pages": "{s.pages.len()}",
            "data-errors": "{r.errors}",
            "data-compile-ms": "{r.compile_ms:.1}",
            title: if failed { "Go to the first error" } else { "Laid out in {r.total_ms:.0} ms" },
            onclick: move |_| {
                if let Some((path, range)) = first.clone() {
                    spawn(async move { editor.reveal_diagnostic(token, path, range.start).await; });
                }
            },
            if failed {
                if s.is_stale() { "Preview paused" } else { "No preview" }
                " · {count(r.errors, \"error\")}"
            } else {
                "{count(s.pages.len(), \"page\")}"
            }
        }
    }
}

fn publication(editor: Editor) -> Option<Snapshot<typst_session::RenderedPage>> {
    let state = editor.state.read();
    let state = state.as_ref()?;
    Snapshot::from_state(state, editor.driver().as_ref())
}

/// The open file as Typst source, with line numbers and syntax highlighting. Shown while the
/// editor is in [`Mode::Source`].
///
/// The text is edited in a plain textarea, whose own text is transparent: under it, a copy of the
/// text highlighted by Typst's parser, laid out the same way, follows its scrolling.
#[component]
pub fn SourceEditor() -> Element {
    let editor = use_context::<Editor>();
    let hidden = (editor.mode)() != Mode::Source;
    let loaded = (editor.loaded)();
    let text = editor.text.peek().clone();
    let wrap = (editor.wrap)();
    let lines = use_memo(move || editor.text.read().matches('\n').count() + 1);
    let numbers = use_memo(move || {
        (1..=lines())
            .map(|n| n.to_string())
            .collect::<Vec<_>>()
            .join("\n")
    });
    let highlighted = use_memo(move || {
        let mut html = typst_syntax::highlight_html(&typst_syntax::parse(&editor.text.read()));
        // The line after a final newline, which the textarea shows.
        html.push('\n');
        html
    });
    if !editor.is_open() {
        return rsx! {};
    }
    // A one-item keyed list: Dioxus honours keys only in lists, and a new key replaces the
    // element, which is how new text reaches this uncontrolled textarea.
    rsx! {
        div { class: if wrap { "source wrap" } else { "source" }, hidden,
            if !wrap {
                pre { id: editor.id("gutter"), class: "gutter", "aria-hidden": "true", "{numbers}" }
            }
            div { class: "source-body",
                pre {
                    id: editor.id("source-hl"),
                    class: "source-hl",
                    "aria-hidden": "true",
                    dangerous_inner_html: "{highlighted}",
                }
                for id in std::iter::once(loaded) {
                    textarea {
                        key: "{id}",
                        id: editor.id("source"),
                        "data-loaded": "{id}",
                        class: "source-text",
                        "aria-label": "Typst source",
                        wrap: if wrap { "soft" } else { "off" },
                        spellcheck: false,
                        initial_value: "{text}",
                        oninput: move |e| {
                            if *editor.loaded.peek() != id || *editor.mode.peek() != Mode::Source { return; }
                            let source = crate::text::textarea_input(&editor.text.peek(), e.value());
                            editor.source_changed(source);
                            spawn(editor.sync_cursor());
                        },
                        onkeyup: move |_| { spawn(editor.sync_cursor()); },
                        onclick: move |_| { spawn(editor.sync_cursor()); },
                    }
                }
            }
        }
    }
}

/// The laid-out pages, fitted to the pane's width unless zoomed. A click finds the place in the
/// editor; the editor's caret shows on them. Over them in the visual view, a ruler for the
/// margins.
#[component]
pub fn Pages() -> Element {
    let editor = use_context::<Editor>();
    let Some(driver) = editor.live() else {
        return rsx! { div { id: editor.id("pages"), class: "pages" } };
    };
    rsx! { ProjectPages { driver } }
}

#[component]
fn ProjectPages(driver: typst_session::Driver) -> Element {
    let editor = use_context::<Editor>();
    let preview = use_live_preview(&driver);
    // Editing on the page: redraw the caret when it moves or a layout lands.
    use_effect(move || {
        let _ = editor.state.read();
        let _ = (editor.caret)();
        if (editor.page_edit)() {
            spawn(page_edit::update_caret(editor));
        }
    });
    // Fit the first page to the pane's width (less its padding and a scrollbar).
    use_effect(move || {
        let (fit, pane) = ((editor.fit)(), (editor.pane)());
        if fit
            && let Some(page) = preview.read().pages.first()
            && let PageZoom::Scale(scale) = PageZoom::fit_width(pane - 54.0, page.width_pt)
        {
            let z = scale.clamp(0.3, 2.25);
            let mut zoom = editor.zoom;
            if (*zoom.peek() - z).abs() > 0.004 {
                zoom.set(z);
            }
        }
    });
    let view = preview.read();
    let snapshot = Snapshot::from_state(&view.state, editor.driver().as_ref());
    let zoom = (editor.zoom)();
    let marker = (editor.marker)();
    let editing = (editor.page_edit)() && (editor.mode)() == Mode::Rich;
    let caret = (editor.page_caret)().filter(|_| editing);
    let Some(snapshot) = snapshot else {
        return rsx! { div { id: editor.id("pages"), class: "pages" } };
    };
    let rich = (editor.mode)() == Mode::Rich;
    let failed = snapshot.report.errors > 0 && snapshot.fetching.is_empty();
    let stale = view.state.snapshot.is_stale();
    let current = snapshot.current_generation.is_some()
        && snapshot.current_generation
            == editor
                .state
                .read()
                .as_ref()
                .and_then(|s| s.current_generation());
    rsx! {
        div { id: editor.id("pages"), class: if stale { "pages stale" } else { "pages" },
            "data-fit-zoom": if (editor.fit)() { "{zoom}" },
            if failed {
                div { class: if snapshot.is_stale() { "preview-problem" } else { "preview-problem empty" },
                    if snapshot.is_stale() {
                        p { class: "stale-note", role: "status",
                            "These pages are from before the error. They update once it is fixed."
                        }
                    } else {
                        strong { role: "status", "No preview yet" }
                        if snapshot.missing_packages.is_empty() {
                            span { "Fix the errors below to see the first page." }
                        }
                    }
                    if editor.driver().is_some() {
                        for spec in snapshot.missing_packages.iter() {
                            PackageRecovery {
                                key: "{spec}",
                                spec: spec.clone(),
                                retry: snapshot.can_retry_packages,
                            }
                        }
                    }
                }
            }
            if rich && let Some(first) = view.pages.first() {
                crate::settings::Ruler { width_pt: first.width_pt, height_pt: first.height_pt, zoom: zoom * 96.0 / 72.0 }
            }
            if editing {
                page_edit::PageInput {}
            }
            for page in view.pages.iter() {
                Page {
                    key: "{page.index}",
                    page: page.clone(),
                    zoom,
                    marker: marker.filter(|m| current && m.page == page.index && !editing),
                    editing,
                    caret: caret.clone().filter(|c| current && (c.page == page.index || c.rects.iter().any(|r| r.page == page.index))),
                }
            }
        }
    }
}

/// Add a local dependency to the project that requested it.
async fn supply_file(
    editor: Editor,
    mut error: Signal<Option<String>>,
    e: FormEvent,
    install: impl FnOnce(&mut Recovery<'_>, &[u8]) -> Result<(), SessionError> + Send + 'static,
    installed: impl FnOnce(&[u8]) + 'static,
) {
    let session = *editor.session_id.peek();
    let Some(file) = e.files().into_iter().next() else {
        return;
    };
    let Some(driver) = editor.driver() else {
        return;
    };
    let bytes = match file.read_bytes().await {
        _ if *editor.session_id.peek() != session => return,
        Ok(bytes) => bytes,
        Err(e) => {
            error.set(Some(format!("Could not read the file: {e}")));
            return;
        }
    };
    // A successful compilation removes the picker. Finish marking the project edited
    // even if that snapshot reaches the UI before the query's answer.
    dioxus::core::Runtime::current().spawn(editor.session_id.origin_scope(), async move {
        let result = driver
            .recover(move |s| install(s, &bytes).map(|()| bytes))
            .await;
        if *editor.session_id.peek() != session {
            return;
        }
        match result {
            Some(Ok(bytes)) => {
                installed(&bytes);
                editor.edited();
            }
            Some(Err(e)) => {
                if let Ok(mut message) = error.try_write() {
                    *message = Some(sentence(&e.to_string()));
                }
            }
            None => {}
        }
    });
}

/// Recover a single pinned import without opening the pack as a new document.
#[component]
fn PackageRecovery(spec: PackageSpec, retry: bool) -> Element {
    let editor = use_context::<Editor>();
    let error = use_signal(|| None::<String>);
    let pin = spec.clone();
    let supply = move |e| {
        let pin = pin.clone();
        supply_file(
            editor,
            error,
            e,
            move |s, bytes| s.add_package_from_pack(&pin, bytes),
            |_| {},
        )
    };
    rsx! {
        div { class: "package-recovery",
            span { "Missing package: " code { "{spec}" } }
            div { class: "package-actions",
                if retry {
                    button {
                        r#type: "button",
                        onclick: move |_| {
                            if let Some(driver) = editor.driver()
                                && let Err(e) = driver.live().retry_package(spec.clone())
                            {
                                editor.set_message(Some(e.to_string()));
                            }
                        },
                        "Retry"
                    }
                }
                label { class: "package-picker",
                    "Add package from .typk…"
                    input { r#type: "file", accept: ".typk", onchange: supply }
                }
            }
            if let Some(message) = error() {
                span { class: "package-error", role: "alert", "{message}" }
            }
        }
    }
}

#[component]
fn FontRecovery(target: String, glyph: Option<char>) -> Element {
    let editor = use_context::<Editor>();
    let error = use_signal(|| None::<String>);
    rsx! {
        label { class: "diag-fix font-picker",
            "Add font…"
            input {
                r#type: "file",
                accept: ".ttf,.otf,.ttc,.otc",
                "aria-label": "Add font for {target}",
                onchange: move |e| {
                    let target = target.clone();
                    supply_file(editor, error, e,
                        move |s, bytes| match glyph {
                            Some(c) => s.add_glyph_font(c, bytes.to_vec()),
                            None => s.add_missing_font(&target, bytes.to_vec()),
                        },
                        move |_bytes| {
                            #[cfg(target_arch = "wasm32")]
                            {
                                let mut fonts = editor.project_fonts;
                                fonts.write().add(_bytes);
                            }
                        },
                    )
                }
            }
        }
        if let Some(message) = error() {
            span { class: "font-error", role: "alert", "{message}" }
        }
    }
}

/// The click handler belongs to this publication, even for an unchanged image.
#[component]
fn Page(
    page: PreviewPage,
    zoom: f64,
    marker: Option<Marker>,
    editing: bool,
    caret: Option<page_edit::PageCaret>,
) -> Element {
    let editor = use_context::<Editor>();
    let onclick = move |hit: PageClick| async move {
        let p = hit.point;
        if editing {
            page_edit::click(
                editor,
                hit.generation,
                p.page,
                p.x,
                p.y,
                hit.modifiers.shift(),
            )
            .await;
        } else {
            editor.page_clicked(hit.generation, p.page, p.x, p.y).await;
        }
    };
    rsx! {
        LivePage {
            page: page.clone(),
            zoom: PageZoom::Scale(zoom),
            class: if editing { "page editing" } else { "page" },
            tabindex: "-1",
            title: if editing { "" } else { "Click to find this text in the editor" },
            // ui.js releases the previous typing target before a preview lookup.
            onmousedown: move |e: MouseEvent| e.prevent_default(),
            onclick,
            if let Some(m) = marker {
                // A caret at the cursor, the height of its line.
                div { id: editor.id("marker"), class: "marker", style: page.overlay_style(m.x, m.top, None, Some(m.bottom - m.top)) }
            }
            if let Some(c) = caret {
                page_edit::CaretOverlay { caret: c, page: page.clone() }
            }
        }
    }
}

/// Typst's message as a sentence: "Unclosed delimiter".
fn sentence(message: &str) -> String {
    let mut chars = message.chars();
    chars
        .next()
        .map_or_else(String::new, |c| c.to_uppercase().chain(chars).collect())
}

/// The last attempt's errors, warnings and hints. Located messages navigate
/// only while that attempt is settled, even if its preview failed.
#[component]
pub fn Diagnostics() -> Element {
    let editor = use_context::<Editor>();
    let Some(snapshot) = publication(editor) else {
        return rsx! {};
    };
    if snapshot.diagnostics.is_empty() {
        return rsx! {};
    }
    let source = (editor.mode)() == Mode::Source;
    let attempt = snapshot.report.generation;
    let busy = editor.state.read().as_ref().is_some_and(|s| s.is_busy());
    let open = (editor.open)();
    let text = (editor.text)();
    let mut families = std::collections::HashSet::new();
    rsx! {
        ul { id: editor.id("diagnostics"), class: "diagnostics", "aria-label": "Problems",
            for (i, d) in snapshot.diagnostics.iter().enumerate() {
                {
                    let target = d.path.clone().zip(d.range.clone()).filter(|_| !busy);
                    let disabled = target.is_none();
                    // The code the problem is in, for the visual view (which shows no line numbers).
                    let near: Option<String> = target
                        .as_ref()
                        .filter(|(path, _)| *path == open)
                        .and_then(|(_, range)| text.get(range.clone()))
                        .and_then(|s| s.lines().next())
                        .map(|s| s.chars().take(32).collect::<String>())
                        .filter(|s| !s.trim().is_empty());
                    let error = d.severity == Severity::Error;
                    // Keep every location navigable, but offer one file picker per family.
                    let family = d.missing_font().filter(|name| families.insert(*name));
                    let go = {
                        let target = target.clone();
                        move |_| {
                            if let Some((path, range)) = target.clone() {
                                spawn(async move { editor.reveal_diagnostic(attempt, path, range.start).await; });
                            }
                        }
                    };
                    let fix = move |_| {
                        if let Some((path, range)) = target.clone() {
                            spawn(async move {
                                editor.reveal_inner(path, range.start, crate::Reveal::Diagnostic { attempt, source: true }).await;
                            });
                        }
                    };
                    rsx! {
                        li { key: "{i}:{d.message}", class: if error { "error" } else { "warning" },
                            button { r#type: "button", class: "diag", disabled, onclick: go,
                                span { class: "kind", if error { "Error" } else { "Warning" } }
                                if source {
                                    if let (Some(path), Some((line, col))) = (&d.path, d.line_col) {
                                        span { class: "where", "{path}:{line}:{col}" }
                                    }
                                } else if let Some(near) = &near {
                                    span { class: "where", "near " code { "{near}" } }
                                }
                                span { class: "what", "{sentence(&d.message)}" }
                                for hint in d.hints.iter() {
                                    span { class: "hint", "{sentence(hint)}" }
                                }
                            }
                            if editor.driver().is_some() && let Some(family) = family {
                                FontRecovery { target: family.to_owned() }
                            } else if editor.driver().is_some() && let Some(c) = d.missing_glyph {
                                FontRecovery { target: format!("{c} (U+{:04X})", c as u32), glyph: c }
                            }
                            if !source && d.path.is_some() {
                                button { r#type: "button", class: "diag-fix", disabled, onclick: fix, "Fix in source" }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// A bar for the bar components ([`FormatBar`], [`ZoomControls`], [`Status`], [`ViewSwitch`],
/// [`FileSwitcher`], [`crate::DocumentSettings`]): their buttons take its look.
#[component]
pub fn Toolbar(
    /// More classes.
    #[props(default)]
    class: String,
    children: Element,
) -> Element {
    rsx! {
        div { class: "toolbar {class}", {children} }
    }
}
