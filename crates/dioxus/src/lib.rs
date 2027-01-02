#![doc = include_str!("../README.md")]

mod attachment;
#[cfg(target_arch = "wasm32")]
mod fonts;
pub mod icons;
mod insert;
mod page_edit;
mod platform;
mod rich;
mod settings;
mod text;
mod view;

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

pub use diotypst::typst_session;
use dioxus::prelude::*;
#[cfg(feature = "universe-packages")]
pub use typst_editor_engine::universe_packages;
pub use typst_editor_engine::{self as engine, Driver, FontOptions, Generation, Session, Snapshot};
use typst_editor_engine::{Caret, Jump, PagePoint};
pub use typst_editor_model::editor::Command;
use typst_editor_model::editor::{PageTarget, TextEdit};

pub use crate::platform::{load_fonts, sleep};
use crate::rich::Rich;
pub use crate::rich::RichEditor;
pub use crate::settings::DocumentSettings;
pub use crate::view::{
    Diagnostics, FileSwitcher, FormatBar, FormatBarProps, Pages, SourceEditor, Status, Toolbar,
    ToolbarProps, ViewSwitch, ZoomControls,
};

const STATIC_CSS: bool = cfg!(all(feature = "static-css", target_arch = "wasm32"));
#[used]
static CSS: Asset = asset!(
    "/assets/typst-editor.css",
    AssetOptions::css().with_static_head(STATIC_CSS)
);

/// One open Typst project and the state of the components that show it. Every field is a
/// `Copy` handle scoped to the component that called [`use_editor`]. Copies do
/// not extend that lifetime. Use on the UI thread, not in worker callbacks.
#[derive(Clone, Copy)]
pub struct Editor {
    /// Element ids start with this, so several editors fit on one page.
    prefix: CopyValue<String>,
    /// Only standalone projects have the editor's pack and recovery policy.
    driver: Signal<Option<Driver>>,
    live: Signal<Option<typst_session::Driver>>,
    image_upload: Signal<Option<Rc<ImageUpload>>>,
    state: Signal<Option<typst_session::DriverState>>,
    encoded: CopyValue<Option<Arc<Snapshot>>>,
    /// Bumped per session, so late reads of a replaced session are dropped.
    session_id: Signal<u64>,
    // One mailbox per binding. Only the worker writes; the next publication
    // delivers failures even if the submitting component has unmounted.
    failure: CopyValue<Arc<Mutex<Option<String>>>>,
    #[cfg(target_arch = "wasm32")]
    project_fonts: Signal<fonts::ProjectFonts>,
    pub(crate) paths: Signal<Vec<String>>,
    main: Signal<String>,
    /// The file being edited and its text (the editor's copy; the engine has the truth).
    pub(crate) open: Signal<String>,
    pub(crate) text: Signal<Arc<String>>,
    /// Bumped on a new session, file or switch to source. The textarea
    /// is uncontrolled and remounts only then: writing `value` on every render would race the
    /// desktop webview's asynchronous round trip and drop keystrokes.
    pub(crate) loaded: Signal<u64>,
    /// Where the cursor shows on the pages, and the cursor (a byte offset in the open file).
    pub(crate) marker: Signal<Option<Marker>>,
    cursor: Signal<Option<Cursor>>,
    pub(crate) zoom: Signal<f64>,
    /// The pages fit their pane's width (the zoom follows the pane).
    pub(crate) fit: Signal<bool>,
    /// The pages pane's width, in CSS pixels.
    pub(crate) pane: Signal<f64>,
    /// A problem to show (an image that could not be read, a file that is not text).
    pub(crate) message: Signal<Option<String>>,
    /// A passing note ("Links to https://..."), cleared after a few seconds.
    pub(crate) note: Signal<Option<String>>,
    pub(crate) mode: Signal<Mode>,
    /// The visual editor's view of the open file (in step with `text`).
    pub(crate) rich: Signal<Rich>,
    /// Bumped when the visual editor's caret moves (the toolbar follows it).
    pub(crate) caret: Signal<u64>,
    /// Editing on the pages (experimental): keys go to a hidden input, the caret is drawn on
    /// the page.
    pub(crate) page_edit: Signal<bool>,
    pub(crate) page_caret: Signal<Option<page_edit::PageCaret>>,
    /// Bumped on every edit.
    revision: Signal<u64>,
    edits: Signal<SavePoint>,
    /// The open popover: one at a time, the host's menus included.
    pub(crate) popover: Signal<Option<Popover>>,
    /// The source view wraps long lines (and shows no line numbers).
    pub(crate) wrap: Signal<bool>,
    /// The host's names for code the visual editor does not edit.
    pub(crate) code_labels: Signal<Option<CodeLabels>>,
}

type ImageUpload = dyn Fn(&str, Vec<u8>) -> Result<String, String>;

/// A point in one open project's edits. Text can return to an earlier state, but added
/// files, fonts and packages are outside text undo.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SavePoint {
    session: u64,
    additions: u64,
    changed: Rc<HashMap<String, FileEdit>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct FileEdit {
    original: Arc<String>,
    current: Arc<String>,
}

impl SavePoint {
    /// True for points from the same binding, even across edits and file switches.
    /// Check this before accepting an asynchronous save result.
    pub fn same_session(&self, other: &Self) -> bool {
        self.session != 0 && self.session == other.session
    }

    // Keep only files differing from when the project opened. Share their strings with the
    // editor and earlier save points, so taking a save point doesn't copy the project.
    fn replace(&mut self, path: &str, old: &Arc<String>, new: &Arc<String>) {
        let changed = Rc::make_mut(&mut self.changed);
        let original = changed.get(path).map_or(old, |edit| &edit.original);
        if original == new {
            changed.remove(path);
        } else {
            let edit = FileEdit {
                original: original.clone(),
                current: new.clone(),
            };
            changed.insert(path.to_owned(), edit);
        }
    }
}

/// How the visual editor shows a piece of code it does not edit, when the host knows what it
/// stands for: a chip with a name instead of the code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodeLabel {
    /// The chip's text (what the code stands for, such as a form field's name).
    pub text: String,
    /// More about it, shown on hover (`None`: the code itself).
    pub hint: Option<String>,
}

/// The host's names for code: given the Typst source of code the visual editor shows as an atom
/// (inline, such as `#data.name`, or a line of its own), a [`CodeLabel`] to show instead, or
/// `None` to show the code. The source of embedded code starts with its `#`; a container's
/// code argument (`money(total)` in `#table([Total], money(total))`) has none, and for a spread
/// (`..items.map(..)`) it is the code after the `..`. Only the view
/// changes: the code stays as it is, and a chip is selected and deleted like the code it shows.
#[derive(Clone)]
pub struct CodeLabels(Rc<LabelFn>);

type LabelFn = dyn Fn(&str) -> Option<CodeLabel>;

impl CodeLabels {
    /// Wrap a synchronous UI callback. Clones compare by identity, not output.
    pub fn new(label: impl Fn(&str) -> Option<CodeLabel> + 'static) -> Self {
        Self(Rc::new(label))
    }

    /// The label for `source`, if any.
    pub fn label(&self, source: &str) -> Option<CodeLabel> {
        (self.0)(source)
    }
}

impl PartialEq for CodeLabels {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl std::fmt::Debug for CodeLabels {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("CodeLabels(..)")
    }
}

/// The menus and dialogs that open over the editor. One is open at a time: a host's own menus
/// join in as [`Popover::Other`], so opening one closes the editor's and the other way round.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[non_exhaustive]
pub enum Popover {
    /// Insert a block.
    Insert,
    /// Add or edit a link.
    Link,
    /// The formatting bar's controls that a narrow bar folds away.
    More,
    /// Document settings.
    Settings,
    /// Paragraph or heading style.
    Style,
    /// Host-defined menu with a stable name.
    Other(&'static str),
}

/// How the open file is edited.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    /// As it reads ([`RichEditor`]).
    Rich,
    /// As Typst source ([`SourceEditor`]).
    Source,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Cursor {
    byte: usize,
    /// Reveal this visual caret once its edit is laid out, not on subsequent layouts.
    reveal: bool,
}

#[derive(Clone, Copy)]
enum Reveal {
    File,
    Page(Generation),
    Diagnostic { attempt: Generation, source: bool },
}

#[derive(PartialEq)]
struct EditTarget {
    loaded: u64,
    mode: Mode,
    byte: Option<usize>,
    selection: typst_editor_model::editor::Selection,
    text: Arc<String>,
}

/// The current editor selection head. `byte` is a UTF-8 byte offset within `path`.
/// `generation` is absent until this source has a current successful layout.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditorCaret {
    /// Project-relative file name.
    pub path: String,
    /// Original source byte, including a leading BOM if present.
    pub byte: usize,
    /// Current layout only, never the token of retained stale pages.
    pub generation: Option<Generation>,
}

/// Where the cursor shows on the pages, in image points on `page` (0-based): a caret from `top` to
/// `bottom`.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Marker {
    /// Zero-based page occurrence.
    pub page: usize,
    /// Horizontal offset from the left edge.
    pub x: f64,
    /// Upper endpoint from the top of the image.
    pub top: f64,
    /// Lower endpoint from the top of the image.
    pub bottom: f64,
}

impl Marker {
    /// A caret at a point on a text's baseline: from a little below it up to about the height
    /// of a capital.
    fn at_baseline(p: PagePoint) -> Self {
        Self {
            page: p.page,
            x: p.x,
            top: p.y - 9.0,
            bottom: p.y + 2.5,
        }
    }
}

impl From<Caret> for Marker {
    fn from(c: Caret) -> Self {
        Self {
            page: c.page,
            x: c.x,
            top: c.top,
            bottom: c.bottom,
        }
    }
}

/// A new editor, its element ids made unique on the page (`te1-rich`, `te2-rich`, ...).
pub fn use_editor() -> Editor {
    let prefix = use_hook(|| {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        format!("te{n}-")
    });
    use_editor_with_ids(&prefix)
}

/// A new editor whose element ids start with `prefix` (`""`: the ids as they are, `rich`,
/// `source`, `bold`, ...; for a page with one editor and for tests).
/// The prefix is captured on mount. Use a unique CSS identifier such as `invoice-`.
pub fn use_editor_with_ids(prefix: &str) -> Editor {
    let prefix = prefix.to_owned();
    let editor = Editor {
        prefix: use_hook(|| CopyValue::new(prefix)),
        driver: use_signal(|| None),
        live: use_signal(|| None),
        image_upload: use_signal(|| None),
        state: use_signal(|| None),
        encoded: use_hook(|| CopyValue::new(None)),
        session_id: use_signal(|| 0),
        failure: use_hook(|| CopyValue::new(Arc::default())),
        #[cfg(target_arch = "wasm32")]
        project_fonts: use_signal(fonts::ProjectFonts::default),
        paths: use_signal(Vec::new),
        main: use_signal(String::new),
        open: use_signal(|| "main.typ".to_string()),
        text: use_signal(Arc::default),
        loaded: use_signal(|| 0),
        marker: use_signal(|| None),
        cursor: use_signal(|| None),
        zoom: use_signal(|| 1.0),
        fit: use_signal(|| true),
        pane: use_signal(|| 0.0),
        message: use_signal(|| None),
        note: use_signal(|| None),
        mode: use_signal(|| Mode::Rich),
        rich: use_signal(|| Rich::new("")),
        caret: use_signal(|| 0),
        page_edit: use_signal(|| false),
        page_caret: use_signal(|| None),
        revision: use_signal(|| 0),
        edits: use_signal(SavePoint::default),
        popover: use_signal(|| None),
        wrap: use_signal(|| false),
        code_labels: use_signal(|| None),
    };
    use_hook(move || {
        spawn(ui_loop(editor));
    });
    let prefix = editor.id("");
    use_drop(move || {
        document::eval(&format!("window.__typstEditorUi?.get({prefix:?})?.();"));
    });
    // The owner of use_editor (not a transient page, picker or menu) owns delivery.
    use_resource(move || editor.subscribe());
    // A new layout can place the marker again after pending edits or a failure.
    use_effect(move || {
        let _ = editor.state.read();
        if editor.cursor.peek().is_some() {
            spawn(async move {
                editor.place_marker().await;
            });
        }
    });
    editor
}

#[cfg(feature = "bundled-fonts")]
fn use_font_assets() -> Element {
    use typst_editor_fonts as assets;

    let faces = use_hook(assets::faces);
    rsx! {
        document::Style { "{faces}" }
        document::Link { rel: "license", title: "Editor font licenses", href: assets::LICENSES }
        document::Link { rel: "alternate", title: "NewCM10-Regular source (FontForge, XZ)", href: assets::NEWCM_SOURCE }
        if let Some(license) = assets::EMOJI_LICENSE {
            document::Link { rel: "license", title: "Noto Emoji — SIL Open Font License", href: license }
        }
    }
}

/// The root of an editor's components: they find their [`Editor`] here, and the stylesheet
/// comes with it. Use one around everything, or one per place the components go.
/// `bundled-fonts` adds the default font declarations and notice links.
/// Context is provided once: key the root by editor when switching handles.
#[component]
pub fn EditorRoot(
    editor: Editor,
    /// More classes for the root element (the look's custom properties can be set through one).
    #[props(default)]
    class: String,
    children: Element,
) -> Element {
    use_context_provider(|| editor);
    #[cfg(feature = "bundled-fonts")]
    let font_assets = use_font_assets();
    #[cfg(not(feature = "bundled-fonts"))]
    let font_assets = None::<Element>;
    #[cfg(target_arch = "wasm32")]
    let style = editor.project_fonts.read().style();
    #[cfg(not(target_arch = "wasm32"))]
    let style = None::<String>;
    rsx! {
        if !STATIC_CSS {
            document::Stylesheet { href: CSS }
        }
        {font_assets}
        div { class: "typst-editor {class}", "data-editor": "{editor.prefix.peek()}", style, {children} }
    }
}

impl PartialEq for Editor {
    fn eq(&self, other: &Self) -> bool {
        self.rich == other.rich
    }
}

impl Editor {
    /// The id of the editor's element `name` (`rich`, `source`, `pages`, `bold`, ...).
    pub fn id(&self, name: &str) -> String {
        format!("{}{name}", self.prefix.peek())
    }

    /// The file being edited (reactive).
    pub fn open_path(&self) -> String {
        self.open.read().clone()
    }

    /// Its source text (reactive).
    pub fn text(&self) -> String {
        self.text.read().as_ref().clone()
    }

    /// The project's files (reactive).
    pub fn paths(&self) -> Vec<String> {
        self.paths.read().clone()
    }

    /// Bumped on edits through this editor (reactive). External driver updates
    /// change [`Self::text`] without counting as local edits.
    pub fn revision(&self) -> u64 {
        *self.revision.read()
    }

    /// The edits made through this editor (reactive). Compare with a previous save point
    /// to tell when undo or redo has returned to the saved state.
    pub fn save_point(&self) -> SavePoint {
        self.edits.read().clone()
    }

    /// How the file is edited (reactive).
    pub fn mode(&self) -> Mode {
        *self.mode.read()
    }

    /// A problem to show the user (reactive).
    pub fn message(&self) -> Option<String> {
        self.message.read().clone()
    }

    /// Show a problem (`None`: dismiss it).
    pub fn set_message(mut self, message: Option<String>) {
        self.message.set(message);
    }

    /// A passing note to show the user (reactive).
    pub fn note(&self) -> Option<String> {
        self.note.read().clone()
    }

    /// Show a passing note; it goes after a few seconds.
    pub fn show_note(self, text: String) {
        let mut note = self.note;
        note.set(Some(text.clone()));
        spawn(async move {
            sleep(4000).await;
            if note.peek().as_deref() == Some(text.as_str()) {
                note.set(None);
            }
        });
    }

    /// The open popover (reactive).
    pub fn popover(&self) -> Option<Popover> {
        *self.popover.read()
    }

    /// Open or close a popover; opening one closes the others.
    pub fn toggle(self, p: Popover) {
        let mut open = self.popover;
        let now = *open.peek();
        open.set(if now == Some(p) { None } else { Some(p) });
    }

    /// Close the open popover; `refocus`: give the focus back to the visual editor.
    pub fn close_popover(self, refocus: bool) {
        let mut open = self.popover;
        if open.peek().is_none() {
            return;
        }
        open.set(None);
        if refocus && *self.mode.peek() == Mode::Rich {
            let mut rich = self.rich;
            rich.write().refocus();
        }
    }

    /// Editing on the pages (experimental; off by default).
    pub fn page_editing(&self) -> bool {
        *self.page_edit.read()
    }

    /// Enable or disable experimental page input in rich mode; clears its overlay.
    pub fn set_page_editing(self, on: bool) {
        let (mut p, mut c) = (self.page_edit, self.page_caret);
        p.set(on);
        c.set(None);
    }

    /// A file, font or package was added.
    fn edited(mut self) {
        self.edits.write().additions += 1;
        *self.revision.write() += 1;
    }

    // Admission is synchronous. Errors applying an admitted job arrive with
    // the driver's publication, never through UI signals on the worker.
    fn submit(
        self,
        job: impl FnOnce(&mut typst_session::Session) -> Result<(), String> + Send + 'static,
    ) -> Result<(), String> {
        let live = self.live.peek().clone().ok_or("No open project.")?;
        if self.open.peek().is_empty() {
            return Err("The project is not ready.".into());
        }
        let failure = self.failure.peek().clone();
        live.update(move |session| {
            if let Err(message) = job(session) {
                *failure.lock().unwrap() = Some(message);
            }
        })
        .map_err(|e| e.to_string())
    }

    fn text_edited(mut self, new: String, edit: TextEdit) -> bool {
        let old = self.text.peek().clone();
        let path = self.open.peek().clone();
        let external = self.driver.peek().is_none();
        let base = old.clone();
        let submitted = self.submit(move |s| {
            let mut range = edit.range;
            if external
                && let Some(current) = s.text(&path)
                && current != *base
            {
                // A host edit can already be in the queue when typing arrives.
                range = text::rebase(&base, current, range);
            }
            s.edit(&path, range, &edit.replacement)
                .map_err(|e| format!("Could not edit {path}: {e}"))
        });
        if let Err(message) = submitted {
            // A rich command or uncontrolled input may already have changed
            // its buffer. Restore the last accepted text on a closed binding.
            self.load(self.open_path(), old.as_ref().clone());
            self.set_message(Some(message));
            return false;
        }
        let new = Arc::new(new);
        self.edits.write().replace(&self.open.peek(), &old, &new);
        self.text.set(new);
        *self.revision.write() += 1;
        true
    }

    /// Apply a source change to the engine as the smallest edit that explains it.
    pub(crate) fn source_changed(self, new: String) {
        if self.text.peek().as_str() == new {
            return;
        }
        // The old byte belongs to the previous text, until the textarea reports its caret.
        self.move_cursor(None);
        let old = self.text.peek().clone();
        let (range, replacement) = text::diff(&old, &new);
        self.text_edited(new, TextEdit { range, replacement });
    }

    /// Show a project-relative file at a UTF-8 byte in its original source.
    /// Switching files starts fresh visual history. This unversioned operation
    /// is for explicit file selection, not page or diagnostic clicks.
    pub async fn reveal(self, path: String, offset: usize) {
        self.reveal_inner(path, offset, Reveal::File).await;
    }

    /// Reveal a UTF-8 byte in a project file from a displayed layout. Returns
    /// false for stale generations, invalid boundaries and non-editable targets.
    pub async fn reveal_at(self, generation: Generation, path: String, byte: usize) -> bool {
        self.reveal_inner(path, byte, Reveal::Page(generation))
            .await
    }

    /// Navigate a diagnostic at an original UTF-8 byte. Pass the displayed
    /// report's `generation`, including for a failed compile. Refuses pending,
    /// superseded or closed attempts. Does not require a successful layout.
    pub async fn reveal_diagnostic(self, attempt: Generation, path: String, byte: usize) -> bool {
        self.reveal_inner(
            path,
            byte,
            Reveal::Diagnostic {
                attempt,
                source: false,
            },
        )
        .await
    }

    fn accepts(self, from: Reveal) -> bool {
        let Some(live) = self.live.peek().clone() else {
            return false;
        };
        match from {
            Reveal::File => true,
            Reveal::Page(generation) => self.generation() == Some(generation),
            Reveal::Diagnostic { attempt, .. } => {
                let matches = |s: &typst_session::DriverState| {
                    !s.pending
                        && s.fetching.is_empty()
                        && s.snapshot.report.is_some_and(|r| r.generation == attempt)
                };
                self.state.peek().as_ref().is_some_and(matches) && matches(&live.state())
            }
        }
    }

    async fn reveal_inner(mut self, path: String, offset: usize, from: Reveal) -> bool {
        let from_page = matches!(from, Reveal::Page(_));
        if !self.is_open() || !valid_path(&path) || !self.accepts(from) {
            return false;
        }
        let switching = *self.open.peek() != path;
        // Even for the same file a diagnostic needs a FIFO read: a closed
        // driver can still expose its last (failed) report.
        if switching || matches!(from, Reveal::Diagnostic { .. }) {
            let Some(driver) = self.live() else {
                return false;
            };
            let target = self.edit_target();
            let query_path = path.clone();
            let text = driver
                .read(move |w| engine::project_text(w.project(), &query_path).map(str::to_owned))
                .await;
            if self.edit_target() != target || !self.accepts(from) {
                return false;
            }
            let Some(text) = text else { return false };
            let Some(text) = text else {
                self.message
                    .set(Some(format!("{path} cannot be edited as text")));
                return false;
            };
            if !text.is_char_boundary(offset) {
                return false;
            }
            if switching {
                self.load(path, text);
            } else if self.text.peek().as_str() != text {
                return false;
            }
        } else if !self.text.peek().is_char_boundary(offset) {
            return false;
        }
        if matches!(from, Reveal::Diagnostic { source: true, .. }) {
            self.set_mode(Mode::Source);
        }
        if *self.mode.peek() == Mode::Rich {
            let target = {
                let rich = self.rich.peek();
                if from_page {
                    rich.model.page_target(offset)
                } else {
                    rich.model.pos_at_byte(offset).map(PageTarget::Text)
                }
            };
            match target {
                Some(PageTarget::Text(pos)) => {
                    self.rich.write().reveal(pos);
                    self.caret_moved(!from_page);
                }
                Some(PageTarget::Field { line, name }) => {
                    self.cursor.set(None);
                    self.marker.set(None);
                    let id = self.id(&format!("field-{name}"));
                    let focused = document::eval(&format!(
                        "await new Promise(requestAnimationFrame);
                         const field = document.getElementById({id:?});
                         const form = field?.closest('details.fields');
                         if (form?.dataset.line !== '{line}') return false;
                         form.open = true;
                         field.focus();
                         field.select();
                         return document.activeElement === field;"
                    ))
                    .join::<bool>()
                    .await;
                    if !matches!(focused, Ok(true)) {
                        self.preview_miss();
                        return false;
                    }
                }
                None => {
                    if from_page {
                        self.preview_miss();
                    }
                    return false;
                }
            }
            return true;
        }
        self.reveal_source(offset);
        self.place_marker().await;
        true
    }

    fn reveal_source(self, offset: usize) {
        // A programmatic selection doesn't fire the textarea's click or key handlers.
        self.move_cursor(Some(Cursor {
            byte: offset,
            reveal: false,
        }));
        let utf16 = text::utf16_index(&self.text.peek(), offset);
        let source = self.id("source");
        let loaded = *self.loaded.peek();
        // Wait for the new textarea, but don't steal a newer selection or focus.
        // In particular WebKit can select all for a replacement before the frame runs.
        document::eval(&format!(
            "const focus = document.activeElement;
             const previous = document.getElementById({source:?});
             requestAnimationFrame(() => {{
               const t = document.getElementById({source:?});
               if (t?.dataset.loaded !== '{loaded}' || !t.getClientRects().length) return;
               if (document.activeElement !== focus && document.activeElement !== document.body) return;
               if (t !== previous && t.selectionStart !== t.selectionEnd) return;
               t.focus(); t.setSelectionRange({utf16}, {utf16});
               const line = t.value.substring(0, {utf16}).split('\\n').length;
               const lh = parseFloat(getComputedStyle(t).lineHeight) || 18;
               t.scrollTop = Math.max(0, (line - 6) * lh);
             }});"
        ));
    }

    /// Give the focus back to the visual editor, at its selection (after a host's control took
    /// it, such as a menu that ran a [`Command`]). Nothing happens in the source view.
    pub fn focus(self) {
        if *self.mode.peek() == Mode::Rich {
            let mut rich = self.rich;
            rich.write().refocus();
        }
    }

    /// Name code for the visual editor ([`CodeLabels`]); `None`: show all code as code. Set it
    /// again when what the code stands for changes.
    pub fn set_code_labels(self, labels: Option<CodeLabels>) {
        let mut current = self.code_labels;
        current.set(labels);
    }

    /// Replace the open file's text with `text` changed outside the editor (by the host): the
    /// engine gets the smallest edit that explains it, the visual editor takes it over as one
    /// undo step, and the source view shows it. Nothing happens when the text is the same.
    /// Wait for [`Self::is_open`]. Early or closed submissions set [`Self::message`]
    /// without advancing [`Self::revision`]. Accepted edits are optimistic.
    pub fn set_text(self, text: String) {
        if !self.is_open() {
            self.set_message(Some("The project is not ready.".into()));
            return;
        }
        if self.text.peek().as_str() == text {
            return;
        }
        let edit = self.prepare_replacement(&text);
        self.text_edited(text, edit);
    }

    // Both host paths (set_text and a driver publication) preserve the active
    // selection. Only set_text submits the returned edit.
    fn prepare_replacement(mut self, text: &str) -> TextEdit {
        let old = self.text.peek().clone();
        let (range, replacement) = text::diff(&old, text);
        let shift = |byte| text::translate(byte, &range, replacement.len());
        let source_mode = *self.mode.peek() == Mode::Source;
        let mut byte = (*self.cursor.peek()).map(|c| shift(c.byte));
        let mut rich = self.rich.write();
        let anchor = rich.model.byte_at_pos(rich.sel.anchor);
        rich.set_text(text);
        if !source_mode && let (Some(anchor), Some(head)) = (anchor, byte) {
            rich.select_bytes(shift(anchor), head);
            byte = rich.model.byte_at_pos(rich.sel.head);
        }
        drop(rich);
        self.move_cursor(byte.map(|byte| Cursor {
            byte,
            reveal: false,
        }));
        if source_mode {
            self.replace_source_input(&old, text, &range, replacement.len());
        }
        TextEdit { range, replacement }
    }

    // Update the uncontrolled input in place only for a host replacement.
    // Remounting it would leave a frame with no focus, losing the next key.
    fn replace_source_input(
        self,
        old: &str,
        text: &str,
        range: &std::ops::Range<usize>,
        inserted: usize,
    ) {
        let (a, b) = (
            text::utf16_index(old, range.start),
            text::utf16_index(old, range.end),
        );
        let end = text::utf16_index(text, range.start + inserted);
        let source = self.id("source");
        let loaded = *self.loaded.peek();
        let value = serde_json::json!(text);
        document::eval(&format!(
            r#"
            const t = document.getElementById({source:?});
            if (t?.dataset.loaded !== '{loaded}') return;
            const move = i => i < {a} ? i : {end} + Math.max(0, i - {b});
            const start = move(t.selectionStart), end = move(t.selectionEnd);
            const direction = t.selectionDirection;
            t.value = {value};
            t.setSelectionRange(start, end, direction);
        "#
        ));
    }

    /// The visual editor changed the source: keep the text and the engine in step.
    fn rich_edited(self, edit: TextEdit) -> bool {
        let text = self.rich.peek().model.text().to_owned();
        self.text_edited(text, edit)
    }

    /// Store via [`Self::add_file`], then insert a reference at the rich selection.
    /// `figure` wraps it with a caption. Success means a text edit was queued,
    /// not that the image decodes or compilation succeeded. Storage is not
    /// rolled back if the binding/selection changes or insertion fails.
    pub fn insert_image(self, name: &str, bytes: Vec<u8>, figure: bool) -> Result<(), String> {
        if !self.is_open() || *self.mode.peek() != Mode::Rich {
            return Err("Open a document in the visual editor to insert an image.".into());
        }
        let target = self.edit_target();
        let path = self.add_file(name, bytes)?;
        if self.edit_target() != target {
            return Err("The insertion point changed during upload.".into());
        }
        if !self.run_command(Command::InsertBlock(
            typst_editor_model::editor::NewBlock::Image {
                path: self.file_ref(&path),
                figure,
            },
        )) {
            return Err(format!("Stored {path}, but could not insert the image."));
        }
        Ok(())
    }

    /// Add a file to the project and return its project-relative path.
    /// Pass a single filename. Standalone editors queue the bytes under
    /// `images/`, numbering duplicates. Attached editors require
    /// [`Self::attach_with_image_upload`]; only the host writes the file.
    pub fn add_file(mut self, name: &str, bytes: Vec<u8>) -> Result<String, String> {
        if !self.is_open() {
            return Err("The project is not ready.".into());
        }
        if name.contains('/') || !valid_path(name) {
            return Err("Expected a single filename.".into());
        }
        let taken = self.paths.peek().clone();
        if self.driver().is_none() {
            let upload = self
                .image_upload
                .peek()
                .clone()
                .ok_or("The host does not support image uploads.")?;
            let loaded = *self.loaded.peek();
            let path = upload(name, bytes)?;
            if *self.loaded.peek() != loaded || !self.is_open() {
                return Err("The open file changed during upload.".into());
            }
            if !valid_upload_path(&path) || taken.iter().any(|p| conflicts(p, &path)) {
                return Err(format!("Invalid or occupied upload path: {path}"));
            }
            return Ok(path);
        }
        if taken.iter().any(|p| p == "images") {
            return Err("A file already occupies the images directory.".into());
        }
        let (stem, ext) = name.rfind('.').map_or((name, ""), |i| name.split_at(i));
        let mut path = format!("images/{name}");
        let mut n = 2;
        while taken.iter().any(|p| conflicts(p, &path)) {
            path = format!("images/{stem}-{n}{ext}");
            n += 1;
        }
        if !valid_upload_path(&path) {
            return Err(format!("Invalid upload path: {path}"));
        }
        let p = path.clone();
        self.submit(move |s| s.set_file(&p, bytes).map_err(|e| e.to_string()))?;
        self.edited();
        self.paths.write().push(path.clone());
        Ok(path)
    }

    /// How the open file refers to a project file: relative from the root, or from the
    /// project root (`/..`) when the open file is in a folder.
    pub(crate) fn file_ref(self, path: &str) -> String {
        if self.open.peek().contains('/') {
            format!("/{path}")
        } else {
            path.to_owned()
        }
    }

    /// Run an editing command at the visual editor's selection (what its toolbar does).
    /// Ignored outside an open rich view. Some commands only affect selection
    /// or stored marks; a model refusal leaves text and revision unchanged.
    pub fn command(self, command: Command) {
        self.run_command(command);
    }

    fn run_command(self, command: Command) -> bool {
        if !self.is_open() || *self.mode.peek() != Mode::Rich {
            return false;
        }
        let mut rich = self.rich;
        let edit = rich.write().command(command);
        let submitted = edit.is_some_and(|edit| self.rich_edited(edit));
        self.caret_moved(true);
        submitted
    }

    // Identity of the open buffer, text and selection across a picker or lookup.
    fn edit_target(self) -> EditTarget {
        EditTarget {
            loaded: *self.loaded.peek(),
            mode: *self.mode.peek(),
            byte: (*self.cursor.peek()).map(|cursor| cursor.byte),
            selection: self.rich.peek().sel,
            text: self.text.peek().clone(),
        }
    }

    /// Mark where the visual editor's caret appears on the pages. Only follow moves
    /// from the editor itself: clicking the preview already chose a view of the pages.
    pub(crate) fn caret_moved(self, reveal: bool) {
        if *self.mode.peek() != Mode::Rich {
            return;
        }
        let mut caret = self.caret;
        *caret.write() += 1;
        let byte = {
            let rich = self.rich.peek();
            rich.model.byte_at_pos(rich.sel.head)
        };
        self.move_cursor(byte.map(|byte| Cursor {
            byte,
            reveal: reveal && !*self.page_edit.peek(),
        }));
        if byte.is_some() {
            spawn(async move {
                self.place_marker().await;
            });
        }
    }

    fn move_cursor(mut self, cursor: Option<Cursor>) {
        if cursor.is_none() || (*self.cursor.peek()).map(|c| c.byte) != cursor.map(|c| c.byte) {
            self.marker.set(None);
        }
        self.cursor.set(cursor);
    }

    fn generation(&self) -> Option<Generation> {
        let token = self.state.peek().as_ref()?.current_generation()?;
        (self.live.peek().as_ref()?.state().current_generation() == Some(token)).then_some(token)
    }

    /// Reactive caret for a host preview. Only pair it with the matching page generation.
    pub fn caret(&self) -> Option<EditorCaret> {
        let cursor = (*self.cursor.read())?;
        let _ = self.state.read();
        Some(EditorCaret {
            path: self.open_path(),
            byte: cursor.byte,
            generation: self.generation(),
        })
    }

    /// Reactive marker for the active caret or internal link, in image points.
    pub fn marker(&self) -> Option<(Generation, Marker)> {
        let _ = self.state.read();
        Some((self.generation()?, (*self.marker.read())?))
    }

    /// The driver checks its inputs. Also discard results when this editor
    /// switched files or opened another project while the request was in flight.
    async fn query_page<R: Send + 'static>(
        &self,
        generation: engine::Generation,
        query: impl FnOnce(engine::EditingLayout<'_>) -> R + Send + 'static,
    ) -> Option<R> {
        let loaded = *self.loaded.peek();
        let answer = if let Some(driver) = self.driver() {
            driver.query(generation, query).await?
        } else {
            engine::Geometry::default()
                .query(&self.live()?, generation, query)
                .await?
        };
        (self.generation() == Some(generation) && *self.loaded.peek() == loaded).then_some(answer)
    }

    /// Resolve a source caret without moving focus. Returns image points for
    /// this exact layout or `None` if the byte cannot be placed.
    pub async fn caret_at(
        self,
        generation: Generation,
        path: String,
        byte: usize,
    ) -> Option<Marker> {
        self.query_page(generation, move |s| {
            s.caret_for_cursor(&path, byte)
                .map(Marker::from)
                .or_else(|| {
                    let p = s.positions_for_cursor(&path, byte).into_iter().next()?;
                    Some(Marker::at_baseline(p))
                })
        })
        .await?
    }

    /// Place the marker only against the displayed, current layout.
    async fn place_marker(mut self) -> bool {
        let Some(cursor) = *self.cursor.peek() else {
            return false;
        };
        let byte = cursor.byte;
        let path = self.open.peek().clone();
        let Some(generation) = self.generation() else {
            return false;
        };
        let found = self.caret_at(generation, path, byte).await;
        // Only when nothing moved it meanwhile.
        if self.generation() != Some(generation) || *self.cursor.peek() != Some(cursor) {
            return false;
        }
        if *self.marker.peek() != found {
            self.marker.set(found);
        }
        if cursor.reveal {
            self.cursor.set(Some(Cursor {
                byte,
                reveal: false,
            }));
            if found.is_some() && (*self.mode.peek() == Mode::Source || !*self.page_edit.peek()) {
                self.scroll_to_marker();
            }
        }
        found.is_some()
    }

    /// Edit visually or as source.
    pub fn set_mode(mut self, mode: Mode) {
        if *self.mode.peek() == mode {
            return;
        }
        match mode {
            // The textarea remounts with the current text.
            Mode::Source => *self.loaded.write() += 1,
            // Take over what was typed in the source.
            Mode::Rich => {
                let text = self.text.peek().clone();
                self.rich.write().set_text(&text);
            }
        }
        self.mode.set(mode);
    }

    /// Only the view switch follows the caret. Fields and diagnostics supply their own target.
    fn switch_view(mut self, mode: Mode) {
        if *self.mode.peek() == mode {
            return;
        }
        self.set_mode(mode);
        let Some(cursor) = *self.cursor.peek() else {
            return;
        };
        if !self.text.peek().is_char_boundary(cursor.byte) {
            return;
        }
        match mode {
            Mode::Source => self.reveal_source(cursor.byte),
            Mode::Rich => {
                // Match against the updated model. Don't redirect code to unrelated prose.
                let target = self.rich.peek().model.page_target(cursor.byte);
                if let Some(PageTarget::Text(pos)) = target {
                    self.rich.write().reveal(pos);
                    self.caret_moved(false);
                }
            }
        }
    }

    /// Mark where the source cursor appears on the pages.
    pub(crate) async fn sync_cursor(self) {
        let loaded = *self.loaded.peek();
        let text = self.text.peek().clone();
        let source = self.id("source");
        let Ok(utf16) = document::eval(&format!(
            "const t = document.getElementById({source:?});
             return t?.selectionDirection === 'backward' ? t.selectionStart : t?.selectionEnd;"
        ))
        .join::<usize>()
        .await
        else {
            return;
        };
        if *self.mode.peek() != Mode::Source
            || *self.loaded.peek() != loaded
            || !Arc::ptr_eq(&text, &self.text.peek())
        {
            return;
        }
        let offset = text::byte_index(&text, utf16);
        self.move_cursor(Some(Cursor {
            byte: offset,
            reveal: true,
        }));
        self.place_marker().await;
    }

    fn scroll_to_marker(self) {
        let marker = self.id("marker");
        // A newly mounted marker can be inside an off-screen page skipped by
        // content-visibility: auto. Force its layout before scrolling: Firefox
        // can otherwise ignore scrollIntoView even though the marker exists.
        document::eval(&format!(
            "requestAnimationFrame(() => {{
                 const m = document.getElementById({marker:?});
                 if (m?.getBoundingClientRect().height) m.scrollIntoView({{block: 'nearest', inline: 'nearest'}});
             }});"
        ));
    }

    /// A click on page `index` at (`x`, `y`) points: show that place in the editor.
    pub(crate) async fn page_clicked(
        mut self,
        generation: engine::Generation,
        index: usize,
        x: f64,
        y: f64,
    ) {
        let target = self.edit_target();
        let Some(hit) = self
            .query_page(generation, move |s| s.jump_from_click(index, x, y))
            .await
        else {
            return;
        };
        if self.edit_target() != target {
            return;
        }
        match hit {
            Some(Jump::Source { path, offset }) => {
                self.reveal_at(generation, path, offset).await;
            }
            Some(Jump::Url(url)) => self.show_note(format!("Links to {url}")),
            Some(Jump::Page { page, x, y }) => {
                self.cursor.set(None);
                self.marker
                    .set(Some(Marker::at_baseline(PagePoint { page, x, y })));
            }
            None => self.preview_miss(),
        }
    }

    fn preview_miss(mut self) {
        self.cursor.set(None);
        self.marker.set(None);
        self.show_note("No editable text here. Try the template fields or source.".into());
    }

    /// Zoom the pages by `step` (a share of real size); they no longer fit the pane.
    pub fn zoom_by(self, step: f64) {
        if step == 0.0 || !step.is_finite() {
            return;
        }
        let (mut fit, mut zoom) = (self.fit, self.zoom);
        fit.set(false);
        let real = (*zoom.peek() / step.abs()).round() * step.abs();
        zoom.set((real + step).clamp(0.3, 2.25));
    }

    /// Fit the pages to the width of their pane.
    pub fn fit_width(self) {
        let mut fit = self.fit;
        fit.set(true);
    }
}

fn valid_path(path: &str) -> bool {
    !path.trim().is_empty()
        && !path.chars().any(char::is_control)
        && typst_syntax::VirtualPath::new(path).is_ok_and(|p| p.get_without_slash() == path)
}

// Check the proposed name against the pack format too (e.g. nested
// .typk files and archive member length), without copying project assets.
fn valid_upload_path(path: &str) -> bool {
    valid_path(path)
        && diotypst::Project::from_source_file(path, "").is_ok_and(|project| {
            diotypst::typst_embed::ProjectPack::builder(project)
                .build()
                .is_ok()
        })
}

fn conflicts(a: &str, b: &str) -> bool {
    a == b
        || a.strip_prefix(b).is_some_and(|s| s.starts_with('/'))
        || b.strip_prefix(a).is_some_and(|s| s.starts_with('/'))
}

/// The editor's page-wide listeners, from `ui.js`.
#[derive(serde::Deserialize, Debug)]
#[serde(tag = "t", rename_all = "lowercase")]
enum UiMsg {
    /// A pointer went down outside every menu.
    Outside,
    Escape,
    /// The pages pane was resized.
    Pane {
        w: f64,
    },
}

const UI: &str = include_str!("ui.js");

async fn ui_loop(editor: Editor) {
    let ids = serde_json::json!({
        "pages": editor.id("pages"),
        "source": editor.id("source"),
        "gutter": editor.id("gutter"),
        "sourceHl": editor.id("source-hl"),
        "prefix": editor.id(""),
    });
    let mut eval = document::eval(&format!("const IDS = {ids};\n{UI}"));
    while let Ok(msg) = eval.recv::<UiMsg>().await {
        match msg {
            UiMsg::Outside => editor.close_popover(false),
            UiMsg::Escape => editor.close_popover(true),
            UiMsg::Pane { w } => {
                let mut pane = editor.pane;
                pane.set(w);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn save_points_follow_undo_and_redo_but_keep_added_files() {
        VirtualDom::new(|| {
            let editor = use_editor();
            editor.open(Session::from_source("", FontOptions::default()));
            let opened = editor.save_point();
            editor.set_text("Sender".into());
            let saved = editor.save_point();
            assert_ne!(saved, opened);
            editor.command(Command::Undo);
            assert_eq!(editor.save_point(), opened);
            editor.command(Command::Redo);
            assert_eq!(editor.save_point(), saved);
            editor.add_file("logo.png", vec![]).unwrap();
            editor.command(Command::Undo);
            assert_ne!(editor.save_point(), opened);
            rsx! {}
        })
        .rebuild_in_place();
    }
}
