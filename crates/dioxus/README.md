# typst-editor-dioxus

**Compose a visual Typst editor, source input and paged preview in a Dioxus application.**

Part of [Typst Editor](https://github.com/sagikazarmark/typst-editor).

One [`Editor`] connects a file buffer and its rich history to
one live project. Bring your own layout, storage and export controls.

## Quick start

Use Rust 1.92 or newer and Dioxus CLI 0.7.10. Until the first release,
place a Rust 2024 binary next to the `typst-editor` checkout. In that checkout,
enter `devenv shell` or [prepare the fonts without Nix](https://github.com/sagikazarmark/typst-editor/tree/main/crates/fonts#maintenance-workspace-root).
Add this to your binary's `Cargo.toml`:

```toml
[dependencies]
typst-editor-dioxus = { path = "../typst-editor/crates/dioxus" }
dioxus = { version = "0.7.9", default-features = false, features = ["launch"] }
web-sys = { version = "0.3", features = ["Location"], optional = true }

[features]
default = ["web"]
web = ["dioxus/web", "dep:web-sys"]
desktop = ["dioxus/desktop", "typst-editor-dioxus/embedded-fonts"]
```

Put this component in `src/main.rs` and add
`fn main() { dioxus::launch(App); }`. Open once, not on every render.

```rust,no_run
use dioxus::prelude::*;
use typst_editor_dioxus::{
    Diagnostics, EditorRoot, FormatBar, Pages, RichEditor, Session, SourceEditor,
    Toolbar, ViewSwitch, load_fonts, use_editor,
};

#[component]
fn App() -> Element {
    let editor = use_editor();
    use_future(move || async move {
        match load_fonts().await {
            Ok(fonts) => editor.open(Session::from_source("= Hello", fonts)),
            Err(error) => editor.set_message(Some(error)),
        }
    });
    rsx! {
        if let Some(message) = editor.message() {
            p { role: "alert", "{message}" }
        }
        if editor.is_open() {
            EditorRoot { editor,
                Toolbar { ViewSwitch {} FormatBar {} }
                div { style: "display:flex;height:20rem", RichEditor {} SourceEditor {} Pages {} }
                Diagnostics {}
            }
        }
    }
}
```

With the `wasm32-unknown-unknown` target installed, run:

```bash
dx serve --platform web
```

Open the printed URL. Change “Hello” in the visual editor and select
**Source** to see the updated markup alongside the preview.

## Feature flags

`bundled-fonts` controls the optional `typst-editor-fonts` dependency.
The other three flags independently select engine features.

| Feature | Default | Description |
|---|:---:|---|
| `bundled-fonts` | Yes | Add default editor faces, notice links and browser compiler assets |
| `embedded-fonts` | | Make stock fonts available to native `load_fonts()` |
| `system-fonts` | | Discover installed fonts on native platforms |
| `universe-packages` | | Provide `universe_packages()` for sessions that opt in to downloads |

## Platform support

The adapter supplies Dioxus asset, document, hooks, HTML, macro, mounted
and signals support. The host chooses the renderer. Use `dx serve --platform
desktop` for native builds (with Cargo, `--no-default-features --features desktop`).
Desktop needs the platform webview and development libraries. The web
renderer needs `web-sys/Location` even for native checks of the web feature;
keep this workaround on the host feature, not just a WASM target table.
Use `dx build --release` with the same platform to collect the application
and assets.

## Compatibility

Keep a single Dioxus 0.7 resolution (workspace: 0.7.10, `dx` 0.7.10),
Typkit 0.11 (tested with 0.11.0) and Typst 0.15.1. Web builds pin
`wasm-bindgen` **0.2.126**; match the CLI if running it separately.
The four editor crates are versioned together.

## Standalone editing

[`Editor::open`] takes an engine [`Session`] and starts a standalone
[`Driver`]. A valid entrypoint is available immediately, before layout.
Use `Session::from_pack` for `.typk` v2 projects. `editor.driver()` gives
the standalone handle; `driver.read(|inputs| inputs.to_pack()).await`
reads queued inputs even after a compile error. For PDF pass the token
from `driver.live().state().current_generation()` to `driver.pdf(token).await`:
`None` means unavailable or superseded, `Some(Err(error))` means export
was refused or failed. Saving source alone omits other files and resources.

Capture `let point = editor.save_point();` before saving. On success
compare `editor.save_point().same_session(&point)` before recording **that
point** as saved. Equality with the saved point detects a return by undo;
adding files, fonts or packages is outside text undo. This tracks edits
submitted through this editor, not arbitrary driver mutations or host
persistence. Keep standalone writes on the editor.

## Attach to a host-owned driver

The host retains a `typst_session::Driver` clone and keys `Panel` by project.
The type is the same one used by `diotypst` live previews. No second compiler
is started by attaching or adding a preview root.

```rust,no_run
use dioxus::prelude::*;
use typst_editor_dioxus::{
    EditorRoot, FormatBar, Pages, RichEditor, SourceEditor, Toolbar, ViewSwitch,
    typst_session, use_editor,
};

#[component]
fn Panel(driver: typst_session::Driver) -> Element {
    let editor = use_editor();
    use_hook(|| editor.attach(driver));
    rsx! {
        if let Some(message) = editor.message() {
            p { role: "alert", "{message}" }
        }
        if editor.is_open() {
            EditorRoot { editor,
                Toolbar { ViewSwitch {} FormatBar {} }
                div { style: "display:flex;height:24rem", RichEditor {} SourceEditor {} }
            }
            EditorRoot { editor,
                div { style: "display:flex;height:24rem", Pages {} }
            }
        }
    }
}
```

* Wait for [`Editor::is_open`]: attachment reads the entrypoint in queue
  order, including after failed compilation. An empty pending buffer is
  **not** an edit. Invalid UTF-8 can recover after a host update.
* `live()` is the shared handle in either mode. Attached `driver()` is
  `None`: the host owns resources, acquisition, persistence, export policy
  and shutdown. Don't block or re-enter a driver from worker callbacks.
  `detach()` releases the binding; it does not shut down other owners.
* Keep `use_editor()` above transient panels to retain selection and undo.
  Plain `attach` to the same driver preserves history and any upload hook.
  A new binding resets file history and clears the hook. Do not retain
  signal handles past their owning scope.
* Route active host replacements through `set_text`. A changed value is one
  visual undo step. Observe `revision()`, `open_path()` and `text()` to
  mirror edits without resubmitting them. Compare with the last agreed
  value to suppress echoes. External driver publications update the buffer
  without incrementing local revision. The adapter can translate a local
  edit past a queued host prefix; it is not a collaborative merge protocol.
* Revision counts locally admitted changes, not completed compiles. A
  synchronous rejection does not advance it. An admitted edit can still
  fail (e.g. the host removed the file); the editor reports the error via
  `message()` and reconciles with the published project. Use the actual
  host project for saving. Check binding, file and selection again after
  awaiting host work.

## Two independent markup fields and a shared preview area

Each `open` creates an independent driver, **even without Pages**. This
example submits only strings, so it hides image uploads. A preview switches
between them using a keyed one-item list: Dioxus provides root context once.

```rust,no_run
use dioxus::prelude::*;
use typst_editor_dioxus::{
    EditorRoot, FormatBar, Pages, RichEditor, Session, Toolbar, load_fonts, use_editor,
};

#[component]
fn Fields() -> Element {
    let fields = [use_editor(), use_editor()];
    let mut shown = use_signal(|| 0usize);
    use_future(move || async move {
        match load_fonts().await {
            Ok(fonts) => {
                fields[0].open(Session::from_source("Abstract", fonts.clone()));
                fields[1].open(Session::from_source("Outline", fonts));
            }
            Err(error) => fields[0].set_message(Some(error)),
        }
    });
    rsx! {
        for (i, editor) in fields.into_iter().enumerate() {
            section { key: "{i}", onfocusin: move |_| shown.set(i),
                if let Some(error) = editor.message() { p { role: "alert", "{error}" } }
                if editor.is_open() {
                    EditorRoot { editor,
                        Toolbar { FormatBar { image_upload: false } }
                        div { style: "display:flex;height:10rem", RichEditor {} }
                    }
                }
            }
        }
        for i in [shown()] {
            EditorRoot { key: "{i}", editor: fields[i],
                div { style: "display:flex;height:24rem", Pages {} }
            }
        }
    }
}
```

## Composition and input

| Component | Props and behavior |
|---|---|
| [`EditorRoot`] | `editor`, `children`, optional `class` (empty by default). Supplies context and CSS; `bundled-fonts` adds font declarations and notice links. |
| [`Toolbar`] | `children`, optional `class`. Hosts controls and custom actions. |
| [`FormatBar`] | `history`, `block_style`, `lists`, `link`, `insert`, `image_upload` default true; `page_editing` defaults false and offers an experimental toggle. Controls disable in source mode. Hiding controls does not restrict commands. |
| [`RichEditor`], [`SourceEditor`], [`ViewSwitch`] | No props. Mount both for switching. Rich is initially active. The switch follows a representable caret; `set_mode` just changes views. |
| [`FileSwitcher`], [`DocumentSettings`] | No props. Select the entrypoint or recognized text files; settings edit rich document rules. Mount `RichEditor` for the settings dialog. |
| [`Pages`], [`ZoomControls`], [`Status`], [`Diagnostics`] | No props. Live pages, fit/zoom, progress and located errors or warnings. Resource recovery controls are standalone only. |

Use RSX props (also `EditorRootProps`, `ToolbarProps`, `FormatBarProps`).
Give scrolling surfaces a bounded flex container, with `min-height:0` on
shrinking ancestors. Override CSS variables on `.typst-editor.my-class`
such as `--accent`, `--ui-font`, `--p-*` (paper) and `--k-*` (controls).
Use one mount per named surface per editor across all its roots. `use_editor`
generates unique prefixes; `use_editor_with_ids` takes a stable, CSS-safe
prefix. Use `editor.id("rich")`, `id("source")` and `id("pages")` for the
main elements. Internal markup, other selectors and JS messages are private.

For web apps built with `dx`, enable `typst-editor-dioxus/static-css` in
the app's `web` feature to link the component stylesheet in the initial
HTML. Desktop and other hosts keep the runtime stylesheet.

The browser owns the composing rich line until the IME finishes. Let the
bridge handle input, clipboard and selection; avoid remounting, replacing
content or forcing focus during composition. `focus()` requests rich focus
at the stored selection, not source focus. Grouped typing and deletion
share rich history. The uncontrolled textarea uses browser undo; returning
to rich incorporates changed source as a replacement. Switching **files**
loads a fresh model, even on return; there is no per-file undo cache.

`command(Command::Paste { typst })` inserts markup at the visual selection.
For advanced payloads such as `NewBlock`, marks or `BlockType`, depend on
the matching `typst-editor-model` and import from `typst_editor_model::editor`.
`CodeLabels::new` maps opaque source to optional `CodeLabel` chips without
rewriting code. `Popover::Other("name")` coordinates a host menu with
editor popovers. The `icons` helpers are decorative. `sleep` is a best-effort
document timer for UI notes.

### Images

`add_file(name, bytes)` accepts a single filename. Standalone storage uses
`images/` and numbers collisions (`logo-2.png`). Attached storage requires
`attach_with_image_upload(driver, callback)`. The UI-thread callback receives
`(&str, Vec<u8>)` and synchronously returns `Result<String, String>`. Persist
the bytes in the host model, choose a fresh normalized project-relative path
(no leading slash, dot segments, backslashes, controls, pack names or file
tree conflicts), and publish the asset once through host sync. The adapter
does not write a second copy. Validate names and collisions in the host too:
the editor only knows published paths. Never rebind or edit in the callback.

`insert_image(name, bytes, figure)` stores first and submits a rich reference,
rooted with `/` when editing a nested file. A storage error leaves text
alone. Storage and insertion are **not atomic**: a rejected path, changed
target, shutdown or refused command can leave an unused file. Success does
not verify image bytes, worker completion or compilation. The picker drops
late reads when the buffer or selection changes. Direct callers handle
`Result`; the picker displays errors through `message()`.

### Preview and navigation

`state()` observes the latest delivered publication, which can lag
`live().state()`. `snapshot()` optionally encodes page images for custom
views. Before the first report it returns `None`. Pending work or a failed
attempt can retain old images; a first failure can have no pages. Use
structured severity, hints, missing glyphs, fonts and package progress,
not English message text. A glyph fallback does not satisfy an exact font pin.

* Use only `current_generation()` for page navigation (`reveal_at`), marker
  placement (`caret_at`) and checked queries. Image equality and numeric
  attempt counters do not establish freshness. Markers use zero-based page
  occurrences and image points. The IDE fallback can be approximate;
  experimental page editing refuses opaque code.
* Pass the displayed `report.generation` to `reveal_diagnostic` for a
  settled attempt, **including failure**. `reveal` is unversioned file
  selection. Route generated text in the host.
* Use original UTF-8 byte boundaries, including BOM and CRLF. DOM selections
  use UTF-16 and normalized newlines; the adapter translates at the boundary.
  `caret()` tracks the active end. Pair `marker()` with matching pages only.

## Fonts and packages

`engine` re-exports `typst-editor-engine`; `typst_session` is the live API.

* `embedded-fonts` supplies stock fonts on native; `system-fonts` adds
  native system discovery. Native `load_fonts()` chooses enabled sets;
  neither enabled means neither set. `FontOptions::default()` is empty.
* On WASM with `bundled-fonts`, `load_fonts()` requests 17 required local faces in order, then
  optional Noto Emoji. A missing required face is an error. Serve `dx` assets
  on the same origin under the configured base path. Web project font aliases
  are scoped to a standalone binding and removed on replacement or drop.
* `universe-packages` makes `universe_packages()` available. Opt a session
  into downloads with `session.with_packages(universe_packages())` or
  supply an `engine::PackageSource`. Native Universe uses cache and Rustls;
  WASM uses browser fetch. Without a source, provide dependencies locally.

### Using your own fonts

Disable the default feature to build without the asset package or font setup:

```toml
typst-editor-dioxus = { path = "../typst-editor/crates/dioxus", default-features = false }
```

`load_fonts()` now performs no network requests and returns
`FontOptions::all_available()` (empty with no engine features). Pass your
own bytes to Typst instead, or attach a driver with its own fonts:

```rust
use typst_editor_dioxus::{FontOptions, Session};

fn open(text: &str, regular: Vec<u8>) -> Session {
    let fonts = FontOptions { files: vec![regular], ..Default::default() };
    Session::from_source(text, fonts)
}
```

`EditorRoot` still installs the component stylesheet and supports project
fonts. It omits bundled `@font-face` rules and notice links. For the editor
surface, provide your own stylesheet and override the font stacks using
`EditorRoot { editor, class: "my-editor", ... }`:

```css
.typst-editor.my-editor {
  --ui-font: system-ui, sans-serif;
  --doc-font: "My Serif", var(--project-fonts) Georgia, serif;
  --mono: ui-monospace, monospace;
  --math-font: "My Math", serif;
}
```

CSS controls the editor surface; compiler font files control layout and PDF
output. Cargo merges features, so check other dependencies if `bundled-fonts`
is still enabled.

### Redistribution

**Fonts have separate terms.** When using `bundled-fonts`, ship the complete
asset directory, including `Font-Licenses.txt`, `NotoEmoji-OFL.txt` when
distributing Noto, and `NewCM10-Regular.sfd.xz`. Keep notices and clear,
no-extra-charge access to corresponding source with downloads, including
desktop embedding. NewCM10-Regular is GPL-3.0-or-later with Font and
Distribution Exceptions; the latter concerns the unchanged font in a
GPLv3-compatible program. Review compatibility before distribution. See
the [font distribution guide](https://github.com/sagikazarmark/typst-editor/tree/main/crates/fonts)
for the full selection, obligations and build instructions. Native
`embedded-fonts` still carries these obligations without `bundled-fonts`.

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE) or <https://www.apache.org/licenses/LICENSE-2.0>)
- MIT license ([LICENSE-MIT](LICENSE-MIT) or <https://opensource.org/licenses/MIT>)

at your option.

### Contribution

Unless you explicitly state otherwise, any contribution intentionally submitted
for inclusion in the work by you, as defined in the Apache-2.0 license, shall be
dual licensed as above, without any additional terms or conditions.
