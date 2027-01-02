//! Typst Editor: the app around the editing components of `typst-editor-dioxus`.
//!
//! A visual editor (or the plain source) next to the live pages, kept in sync both ways: click a
//! page to put the caret there, move the caret to see where it lands on the page. The app adds
//! files (new, open, save, export, `.typk` project packs), unsaved-work drafts, notices, the
//! splitter and help.

// Without a platform feature (the unit tests) the UI is compiled but never launched.
#![cfg_attr(not(any(feature = "web", feature = "desktop")), allow(dead_code))]

mod platform;
mod sample;

use dioxus::prelude::*;
use typst_editor_dioxus::{
    CodeLabel, CodeLabels, Diagnostics, DocumentSettings, Editor, EditorRoot, FileSwitcher,
    FontOptions, FormatBar, Pages, Popover, RichEditor, SavePoint, Session, SourceEditor, Status,
    ViewSwitch, ZoomControls, icons, load_fonts, sleep, use_editor_with_ids,
};

#[used]
static STYLE: Asset = asset!(
    "/assets/style.css",
    AssetOptions::css().with_static_head(true)
);

/// The app's own popovers.
const SAVE: Popover = Popover::Other("save");
const HELP: Popover = Popover::Other("help");

fn main() {
    // Without a platform feature (`cargo test --no-default-features`) there is nothing to launch.
    #[cfg(any(feature = "web", feature = "desktop"))]
    dioxus::launch(App);
}

/// The app's state around the editor. Every field is a `Copy` signal, so the struct is passed
/// around freely.
#[derive(Clone, Copy)]
struct Shell {
    editor: Editor,
    fonts: Signal<Option<FontOptions>>,
    name: Signal<String>,
    /// A restored draft has no known saved version.
    saved: Signal<Option<SavePoint>>,
    dirty: Memo<bool>,
    /// Opened (or started) as a single `.typ` file, so Save writes one back.
    typ: Signal<bool>,
    /// A question in the notice bar.
    pending: Signal<Option<Pending>>,
    /// A passing note ("Saved report.typ"), cleared after a few seconds.
    flash: Signal<Option<String>>,
    /// Whether the pages show next to the editor.
    preview: Signal<bool>,
    /// The editor pane's share of the window, in percent.
    split: Signal<f64>,
    /// The window's width, in CSS pixels.
    viewport: Signal<f64>,
}

/// What the app asks before going on.
#[derive(Clone, PartialEq)]
enum Pending {
    /// Unsaved changes would be lost by `Next`.
    Discard(Next),
    /// An earlier session left unsaved work.
    Restore(platform::Draft),
    /// What a single source file would leave out.
    KeepLocal(&'static str),
}

impl PartialEq for platform::Draft {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name && self.typ == other.typ && self.data == other.data
    }
}

/// Something that replaces the open document.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Next {
    New,
    Open,
    Tour,
}

/// The formats Save writes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum SaveAs {
    /// The format the document was opened in (a `.typ` with images becomes a pack).
    Same,
    Typ,
    /// The user chose to leave out the local fonts or packages.
    SourceOnly,
    Typk,
    Pdf,
}

impl Shell {
    /// Edit `session`. `typ`: it came from a single `.typ` file.
    fn start(mut self, session: Session, name: impl Into<String>, typ: bool) {
        self.pending.set(None);
        self.flash.set(None);
        self.typ.set(typ);
        self.name.set(name.into());
        // Packages the document imports but the project doesn't carry come from Typst Universe.
        self.editor
            .open(session.with_packages(typst_editor_dioxus::universe_packages()));
        self.saved.set(Some(self.editor.save_point()));
    }

    fn message(self, text: String) {
        self.editor.set_message(Some(text));
    }

    /// Show a passing note.
    fn note(self, text: String) {
        let mut flash = self.flash;
        flash.set(Some(text.clone()));
        spawn(async move {
            sleep(4000).await;
            if flash.peek().as_deref() == Some(text.as_str()) {
                flash.set(None);
            }
        });
    }

    /// Go on to `next`, after asking if that would lose unsaved changes.
    fn replace(self, next: Next) {
        if *self.dirty.peek() {
            let mut pending = self.pending;
            pending.set(Some(Pending::Discard(next)));
        } else {
            self.proceed(next);
        }
    }

    fn proceed(self, next: Next) {
        let Some(fonts) = self.fonts.peek().clone() else {
            return;
        };
        match next {
            Next::New => self.start(Session::from_source(sample::BLANK, fonts), "untitled", true),
            Next::Tour => self.start(Session::from_source(sample::DEMO, fonts), "tour", true),
            // The file input's change handler opens what was picked.
            Next::Open => {
                document::eval("document.getElementById('open-input')?.click();");
            }
        }
    }

    /// Save the document (or export it).
    async fn save(mut self, mut how: SaveAs) {
        let Some(driver) = self.editor.driver() else {
            return;
        };
        let typ = *self.typ.peek();
        let single = self.editor.paths().len() <= 1;
        if how == SaveAs::Same {
            how = if typ && single {
                SaveAs::Typ
            } else {
                SaveAs::Typk
            };
        }
        let stem = self.name.peek().clone();
        if matches!(*self.pending.peek(), Some(Pending::KeepLocal(_))) {
            self.pending.set(None);
        }
        // Capture the state being written, before the save dialog can allow further edits.
        let point = self.editor.save_point();
        let result = match how {
            SaveAs::Typ | SaveAs::SourceOnly => {
                let Some((text, local)) = driver
                    .read(|s| {
                        let local = match (s.has_local_fonts(), s.has_local_packages()) {
                            (true, true) => Some("fonts and packages"),
                            (true, false) => Some("fonts"),
                            (false, true) => Some("packages"),
                            (false, false) => None,
                        };
                        (s.text(s.main_path()).map(str::to_owned), local)
                    })
                    .await
                else {
                    return;
                };
                if how == SaveAs::Typ
                    && let Some(local) = local
                {
                    self.pending.set(Some(Pending::KeepLocal(local)));
                    return;
                }
                how = SaveAs::Typ;
                text.map(|text| (format!("{stem}.typ"), "text/plain", text.into_bytes()))
                    .ok_or_else(|| "the entrypoint is not valid UTF-8 source".to_owned())
            }
            SaveAs::Pdf => {
                let state = driver.live().state();
                let pdf = match state.current_generation() {
                    Some(token) => driver.pdf(token).await,
                    None => None,
                };
                match pdf {
                    Some(Ok(bytes)) => Ok((format!("{stem}.pdf"), "application/pdf", bytes)),
                    Some(Err(e)) => Err(e.to_string()),
                    None if state.snapshot.report.is_some_and(|r| r.errors > 0) => {
                        Err("the document has errors, so there is no PDF yet".into())
                    }
                    None => Err("there is no current layout to export".into()),
                }
            }
            _ => match driver.read(|s| s.to_pack()).await {
                Some(Ok(bytes)) => Ok((format!("{stem}.typk"), "application/zip", bytes)),
                Some(Err(e)) => Err(e.to_string()),
                None => return,
            },
        };
        let (name, mime, bytes) = match result {
            Ok(r) => r,
            Err(error) => {
                self.message(format!("Could not save: {error}"));
                return;
            }
        };
        match platform::save(&name, mime, bytes).await {
            Ok(Some(saved)) => {
                let current = self.editor.save_point();
                if !current.same_session(&point) {
                    return;
                }
                if how == SaveAs::Pdf {
                    self.note(format!("Exported {saved}"));
                    return;
                }
                let changed = current != point;
                self.saved.set(Some(point));
                self.typ.set(how == SaveAs::Typ);
                if changed {
                    spawn(self.keep_draft(self.editor.revision()));
                    return;
                }
                let images = if how == SaveAs::Typ && !single {
                    " (without its images: save a .typk to keep them)"
                } else {
                    ""
                };
                self.note(format!("Saved {saved}{images}"));
                platform::clear_draft().await;
            }
            Ok(None) => {}
            Err(error) => self.message(format!("Could not save: {error}")),
        }
    }

    /// Open a file the user picked.
    async fn open_file(self, name: String, bytes: Vec<u8>) {
        let Some(fonts) = self.fonts.peek().clone() else {
            return;
        };
        let stem = name
            .rsplit_once('.')
            .map_or(name.as_str(), |(stem, _)| stem)
            .to_owned();
        if name.ends_with(".typk") {
            match Session::from_pack(&bytes, fonts) {
                Ok(session) => self.start(session, stem, false),
                Err(error) => self.message(format!("Could not open {name}: {error}")),
            }
        } else {
            match String::from_utf8(bytes) {
                Ok(text) => self.start(Session::from_source(text, fonts), stem, true),
                Err(_) => self.message(format!(
                    "Could not open {name}: it is not a Typst file (.typ) or a project pack (.typk)"
                )),
            }
        }
        platform::clear_draft().await;
    }

    /// Keep the unsaved work once the edits settle.
    async fn keep_draft(self, revision: u64) {
        sleep(1500).await;
        let restoring = matches!(*self.pending.peek(), Some(Pending::Restore(_)));
        if self.editor.revision() != revision || !*self.dirty.peek() || restoring {
            return;
        }
        let Some(driver) = self.editor.driver() else {
            return;
        };
        if let Some(Ok(bytes)) = driver.read(|s| s.to_pack()).await
            && self.editor.revision() == revision
            && *self.dirty.peek()
        {
            let draft = platform::Draft::new(self.name.peek().clone(), *self.typ.peek(), &bytes);
            platform::save_draft(draft).await;
        }
    }

    /// Reopen the unsaved work of an earlier session.
    fn restore(mut self, draft: platform::Draft) {
        let Some(fonts) = self.fonts.peek().clone() else {
            return;
        };
        let session = draft
            .bytes()
            .and_then(|b| Session::from_pack(&b, fonts).ok());
        match session {
            Some(session) => {
                self.start(session, draft.name, draft.typ);
                self.saved.set(None);
            }
            None => self.message("The unsaved work could not be restored".into()),
        }
    }
}

/// The app's keys and the window, from `ui.js`.
#[derive(serde::Deserialize, Debug)]
#[serde(tag = "t", rename_all = "lowercase")]
enum UiMsg {
    Key { k: String },
    Window { w: f64 },
}

const UI: &str = include_str!("ui.js");

async fn ui_loop(shell: Shell) {
    let mut eval = document::eval(UI);
    while let Ok(msg) = eval.recv::<UiMsg>().await {
        match msg {
            UiMsg::Key { k } if k == "save" => {
                spawn(shell.save(SaveAs::Same));
            }
            UiMsg::Key { k } if k == "open" => shell.replace(Next::Open),
            UiMsg::Key { .. } => {}
            UiMsg::Window { w } => {
                let mut viewport = shell.viewport;
                viewport.set(w);
            }
        }
    }
}

#[component]
fn App() -> Element {
    // One editor in the window: its element ids as they are (`rich`, `bold`, ...).
    let editor = use_editor_with_ids("");
    let saved = use_signal(|| Some(SavePoint::default()));
    let shell = Shell {
        editor,
        fonts: use_signal(|| None),
        name: use_signal(|| "untitled".to_string()),
        saved,
        dirty: use_memo(move || *saved.read() != Some(editor.save_point())),
        typ: use_signal(|| true),
        pending: use_signal(|| None),
        flash: use_signal(|| None),
        preview: use_signal(|| true),
        split: use_signal(|| 42.0),
        viewport: use_signal(|| 0.0),
    };
    use_context_provider(|| shell);
    // For tests: `?chips` names `field("..")` calls, as a host names its code (a form field).
    use_hook(move || {
        if platform::chips() {
            editor.set_code_labels(Some(CodeLabels::new(|source| {
                let key = source.trim().trim_start_matches('#');
                let key = key.strip_prefix("field(\"")?.strip_suffix("\")")?;
                (!key.contains('"')).then(|| CodeLabel {
                    text: key.to_owned(),
                    hint: None,
                })
            })));
        }
    });

    // Load fonts, then open the welcome document (and offer the unsaved work of the last session).
    use_hook(move || {
        spawn(ui_loop(shell));
        spawn(async move {
            let mut shell = shell;
            match load_fonts().await {
                Ok(fonts) => {
                    shell.fonts.set(Some(fonts.clone()));
                    let (text, name) = if platform::demo_requested() {
                        (sample::DEMO, "tour")
                    } else {
                        (sample::WELCOME, "welcome")
                    };
                    shell.start(Session::from_source(text, fonts), name, true);
                    if let Some(draft) = platform::load_draft().await {
                        shell.pending.set(Some(Pending::Restore(draft)));
                    }
                }
                Err(error) => shell.message(format!("Fonts could not be loaded: {error}")),
            }
        });
    });

    // Undo or redo can return to the last save, even after a draft was written.
    use_effect(move || {
        let revision = editor.revision();
        if revision > 0 {
            if *shell.dirty.peek() {
                if shell.flash.peek().is_some() {
                    let mut flash = shell.flash;
                    flash.set(None);
                }
                spawn(shell.keep_draft(revision));
            } else if !matches!(*shell.pending.peek(), Some(Pending::Restore(_))) {
                spawn(platform::clear_draft());
            }
        }
    });
    use_effect(move || {
        let dirty = (shell.dirty)();
        document::eval(&format!("window.__dirty = {dirty};"));
    });

    let preview = (shell.preview)();
    rsx! {
        EditorRoot { editor, class: "app",
            if cfg!(feature = "desktop") {
                document::Stylesheet { href: STYLE }
            }
            Toolbar {}
            Notices {}
            if !editor.is_open() {
                div { class: "loading", "Loading fonts…" }
            } else {
                div { class: "workspace",
                    div {
                        class: if preview { "editor-pane" } else { "editor-pane full" },
                        style: if preview { format!("width: {}%", (shell.split)()) } else { String::new() },
                        RichEditor {}
                        SourceEditor {}
                    }
                    if preview {
                        Splitter {}
                        div { class: "preview",
                            Pages {}
                            div { class: "toolbar preview-bar", role: "group", "aria-label": "Preview",
                                ZoomControls {}
                                span { class: "sep" }
                                Status {}
                            }
                        }
                    }
                }
                Diagnostics {}
            }
        }
    }
}

/// The border between the editor and the preview: drag it (or use the arrow keys) to share the
/// window differently; a double click restores the default.
#[component]
fn Splitter() -> Element {
    let shell = use_context::<Shell>();
    let mut dragging = use_signal(|| false);
    let split = (shell.split)();
    let set = move |v: f64| {
        let mut s = shell.split;
        s.set(v.clamp(25.0, 70.0));
    };
    rsx! {
        div {
            id: "splitter",
            class: if dragging() { "splitter on" } else { "splitter" },
            role: "separator",
            tabindex: "0",
            title: "Drag to resize the editor and the preview",
            "aria-orientation": "vertical",
            "aria-label": "Editor width",
            "aria-valuenow": "{split.round()}",
            "aria-valuemin": "25",
            "aria-valuemax": "70",
            onmousedown: move |e| {
                e.prevent_default();
                dragging.set(true);
            },
            onkeydown: move |e| {
                let step = match e.key() {
                    Key::ArrowLeft => -2.0,
                    Key::ArrowRight => 2.0,
                    _ => return,
                };
                e.prevent_default();
                set(split + step);
            },
            ondoubleclick: move |_| set(42.0),
        }
        if dragging() {
            div {
                class: "drag-overlay",
                onmousemove: move |e| {
                    let vw = *shell.viewport.peek();
                    if vw > 0.0 {
                        set(e.client_coordinates().x / vw * 100.0);
                    }
                },
                onmouseup: move |_| dragging.set(false),
                onmouseleave: move |_| dragging.set(false),
            }
        }
    }
}

/// Questions and errors, in a bar under the toolbar.
#[component]
fn Notices() -> Element {
    let shell = use_context::<Shell>();
    let mut pending = shell.pending;
    let name = (shell.name)();
    rsx! {
        match pending() {
            Some(Pending::Discard(next)) => rsx! {
                div { class: "notice ask", role: "alertdialog", "aria-label": "Unsaved changes",
                    span { "“{name}” has changes that are not saved." }
                    span { class: "notice-actions",
                        button {
                            id: "discard",
                            onclick: move |_| {
                                pending.set(None);
                                spawn(platform::clear_draft());
                                shell.proceed(next);
                            },
                            "Discard changes"
                        }
                        button {
                            id: "keep",
                            onclick: move |_| pending.set(None),
                            "Keep editing"
                        }
                    }
                }
            },
            Some(Pending::Restore(draft)) => rsx! {
                div { class: "notice ask", role: "alertdialog", "aria-label": "Unsaved work",
                    span { "“{draft.name}” has unsaved changes from your last session." }
                    span { class: "notice-actions",
                        button {
                            id: "restore",
                            onclick: {
                                let draft = draft.clone();
                                move |_| {
                                    pending.set(None);
                                    shell.restore(draft.clone());
                                }
                            },
                            "Restore"
                        }
                        button {
                            id: "restore-discard",
                            onclick: move |_| {
                                pending.set(None);
                                spawn(platform::clear_draft());
                            },
                            "Discard"
                        }
                    }
                }
            },
            Some(Pending::KeepLocal(local)) => rsx! {
                div { class: "notice ask", role: "alertdialog", "aria-label": "Keep local {local}",
                    span { "A .typ file saves only the source. Save a .typk to keep the local {local}." }
                    span { class: "notice-actions",
                        button {
                            id: "keep-packages",
                            onclick: move |_| { spawn(shell.save(SaveAs::Typk)); },
                            "Save .typk"
                        }
                        button {
                            id: "source-only",
                            onclick: move |_| { spawn(shell.save(SaveAs::SourceOnly)); },
                            "Save only .typ"
                        }
                        button { onclick: move |_| pending.set(None), "Cancel" }
                    }
                }
            },
            None => rsx! {},
        }
        if let Some(text) = shell.editor.message() {
            div { class: "notice error", role: "alert",
                span { "{text}" }
                button {
                    class: "notice-close",
                    "aria-label": "Dismiss",
                    title: "Dismiss",
                    onclick: move |_| shell.editor.set_message(None),
                    {icons::close()}
                }
            }
        }
    }
}

#[component]
fn Toolbar() -> Element {
    let shell = use_context::<Shell>();
    let editor = shell.editor;
    let name = (shell.name)();
    let dirty = (shell.dirty)();
    let popover = editor.popover();
    let preview = (shell.preview)();
    let flash = (shell.flash)().or_else(|| editor.note());

    let open_file = move |e: FormEvent| async move {
        let Some(file) = e.files().into_iter().next() else {
            return;
        };
        let name = file.name();
        match file.read_bytes().await {
            Ok(bytes) => shell.open_file(name, bytes.to_vec()).await,
            Err(error) => shell.message(format!("Could not open {name}: {error}")),
        }
    };
    let save_as = move |how: SaveAs| {
        move |_| {
            editor.close_popover(false);
            spawn(shell.save(how));
        }
    };

    rsx! {
        header { class: "toolbar topbar",
            strong { class: "brand", "Typst Editor" }
            div { class: "doc",
                input {
                    id: "doc-name",
                    class: "doc-name",
                    r#type: "text",
                    "aria-label": "Document name",
                    title: "The name files are saved under",
                    size: "{name.chars().count().clamp(6, 28)}",
                    value: "{name}",
                    onchange: move |e| {
                        let v = e.value().trim().to_owned();
                        let mut n = shell.name;
                        n.set(if v.is_empty() { "untitled".into() } else { v });
                    },
                }
                span {
                    id: "doc-state",
                    class: if dirty { "doc-state edited" } else { "doc-state" },
                    if let Some(f) = flash { "{f}" } else if dirty { "Edited" } else { "Saved" }
                }
            }
            span { class: "sep" }
            button { id: "new", title: "Start a new document", onclick: move |_| shell.replace(Next::New), "New" }
            button { id: "open", title: "Open a .typ file or a .typk pack (Ctrl+O)", onclick: move |_| shell.replace(Next::Open), "Open…" }
            input {
                id: "open-input",
                r#type: "file",
                accept: ".typk,.typ",
                tabindex: "-1",
                "aria-hidden": "true",
                style: "display: none",
                onchange: open_file,
            }
            div { class: "segmented menu-anchor save-group",
                button {
                    id: "save",
                    title: "Save (Ctrl+S)",
                    onclick: move |_| { spawn(shell.save(SaveAs::Same)); },
                    "Save"
                }
                button {
                    id: "save-menu",
                    class: if popover == Some(SAVE) { "on" } else { "" },
                    title: "Save as, export",
                    "aria-label": "More ways to save",
                    "aria-haspopup": "menu",
                    "aria-expanded": "{popover == Some(SAVE)}",
                    onclick: move |_| editor.toggle(SAVE),
                    {icons::chevron()}
                }
                if popover == Some(SAVE) {
                    div { class: "popover save-menu", role: "menu",
                        button { id: "save-typ", class: "menu-item", role: "menuitem", onclick: save_as(SaveAs::Typ),
                            "Save as Typst file (.typ)"
                        }
                        button { id: "save-typk", class: "menu-item", role: "menuitem", onclick: save_as(SaveAs::Typk),
                            "Save as project pack (.typk)"
                        }
                        div { class: "menu-sep" }
                        button { id: "export-pdf", class: "menu-item", role: "menuitem", onclick: save_as(SaveAs::Pdf),
                            "Export PDF"
                        }
                    }
                }
            }
            DocumentSettings {}
            span { class: "sep" }
            ViewSwitch {}
            FileSwitcher {}
            span { class: "spacer" }
            button {
                id: "preview",
                class: if preview { "on" } else { "" },
                "aria-pressed": "{preview}",
                title: "Show the rendered pages next to the editor",
                onclick: move |_| {
                    let mut p = shell.preview;
                    let v = !p();
                    p.set(v);
                },
                "Preview"
            }
            // With the preview shown, the status sits under the pages with the zoom.
            if !preview || !editor.is_open() {
                Status {}
            }
            HelpMenu {}
        }
        // Formatting, in a bar of its own under the file and view controls.
        nav { class: "toolbar formatbar", "aria-label": "Formatting",
            FormatBar { page_editing: platform::labs() }
        }
    }
}

/// The shortcuts the help lists.
const SHORTCUTS: [(&str, &str); 12] = [
    ("Ctrl+S", "Save"),
    ("Ctrl+O", "Open"),
    ("Ctrl+Z / Ctrl+Shift+Z", "Undo / redo"),
    ("Ctrl+B / I / U", "Bold, italic, underline"),
    ("Ctrl+K", "Link"),
    ("Ctrl+Alt+0", "Paragraph"),
    ("Ctrl+Alt+1 … 6", "Heading 1 … 6"),
    ("Ctrl+Shift+8 / 7", "Bulleted / numbered list"),
    ("Tab / Shift+Tab", "Indent / outdent a list item"),
    ("Tab in a table", "Next cell (a new row after the last)"),
    ("Shift+Enter", "Line break"),
    ("Esc", "Close a menu"),
];

/// Help: the shortcuts, the tour document, and what the code blocks are.
#[component]
fn HelpMenu() -> Element {
    let shell = use_context::<Shell>();
    let editor = shell.editor;
    let open = editor.popover() == Some(HELP);
    rsx! {
        div { class: "menu-anchor help",
            button {
                id: "help",
                class: if open { "on" } else { "" },
                title: "Help and keyboard shortcuts",
                "aria-label": "Help",
                "aria-haspopup": "dialog",
                "aria-expanded": "{open}",
                onclick: move |_| editor.toggle(HELP),
                {icons::help()}
            }
            if open {
                div { class: "popover help-menu", role: "dialog", "aria-label": "Help",
                    onmousedown: |e| e.stop_propagation(),
                    button {
                        id: "help-tour",
                        class: "menu-item",
                        onclick: move |_| {
                            editor.close_popover(false);
                            shell.replace(Next::Tour);
                        },
                        "Open the tour document"
                    }
                    div { class: "menu-sep" }
                    div { class: "menu-heading", "Code in the document" }
                    p { class: "help-text",
                        "Grey blocks are Typst code the visual editor keeps exactly as written. "
                        "Click one to select it; switch to Source to change it."
                    }
                    div { class: "menu-heading", "Keyboard shortcuts" }
                    dl { class: "shortcuts",
                        for (keys, what) in SHORTCUTS {
                            dt { key: "{keys}", kbd { "{keys}" } }
                            dd { "{what}" }
                        }
                    }
                }
            }
        }
    }
}
