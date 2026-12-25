# typst-editor-engine

**Compile Typst projects, navigate between source and pages, and export PDFs without a UI.**

Part of [Typst Editor](https://github.com/sagikazarmark/typst-editor).

## Quick start

Use Rust 1.92 or newer. Until the first release, put your application next
to the `typst-editor` checkout and add this to its `Cargo.toml`. Use
`embedded-fonts` for this native example.

```toml
[dependencies]
typst-editor-engine = { path = "../typst-editor/crates/engine", features = ["embedded-fonts"] }
```

In `src/main.rs`, compile a document and change its source:

```rust
use typst_editor_engine::{FontOptions, Session, SessionError};

fn main() {
    let mut session = Session::from_source("Draft", FontOptions::all_available());
    assert_eq!(session.compile().errors, 0);
    assert!(session.pdf().unwrap().starts_with(b"%PDF"));
    session.set_text("main.typ", "Changed").unwrap();
    assert!(matches!(session.pdf(), Err(SessionError::NotCompiled)));
    let saved = session.to_pack().unwrap();
    assert!(!saved.is_empty());
}
```

Run `cargo run`. The assertions check that the first layout produces a PDF
and that you can save the changed inputs even before recompiling.

## Feature flags

The default build includes the compiler, pack support, SVG previews and PDF
export. `FontOptions::default()` supplies no fonts. Provide files or enable
capabilities explicitly:

| Feature | Default | Description |
|---|:---:|---|
| `embedded-fonts` | | Compile stock fonts into the binary. See [Redistribution](#redistribution) before shipping. |
| `system-fonts` | | Scan installed fonts on native platforms. |
| `universe-packages` | | Provide `universe_packages()` using native directories, cache and Rustls or browser fetch on WebAssembly. |

Acquisition requires passing a source to `with_packages` and starting the
driver. Implement `PackageSource` for a custom source.

## Compatibility

Edition 2024, declared Rust minimum 1.92. Keep one compatible resolution of
Typkit 0.11 (tested with 0.11.0) and Typst `=0.15.1` across the host and
engine. Use `typst_editor_engine::typst_session` for driver and geometry
types, and its `typst_embed` re-export for `Project`, `ProjectWorld`,
`ProjectPack` and `PagedDocument`.

The session indexes editable glyphs on first use. `Caret`, `GlyphIndex`,
`Line`, `Rect` and `Stop` are re-exported here. The separate syntax model
owns commands and undo.

## One project, one driver

Use `Session::from_source`, `Session::from_project` or `Session::from_pack`. Standalone
sessions capture the UTC date at open. `FontOptions::all_available()` opts into
the compiled-in `embedded-fonts` and native `system-fonts` features. Explicit
files and project fonts precede fallback faces. `with_environment` replaces
the standalone defaults (including the date), retaining project resources.
Use `with_packages` to opt into acquisition, e.g. `universe_packages()` with
the `universe-packages` feature.

`Session::compile` is synchronous. `Driver::new(session)` instead transfers
ownership to the shared scheduler. Its second return value provides completed
publications for the existing editor UI. Use `driver.live().clone()` for another
view of that same project. Do not start a second driver. This native example
uses `futures-executor = "0.3"` in addition to the dependency above:

```rust
use typst_editor_engine::{Driver, FontOptions, Session};

let (editor, mut updates) = Driver::new(Session::from_source("Draft", FontOptions::all_available()));
futures_executor::block_on(async {
    let view = updates.next().await.unwrap();
    let token = view.current_generation.unwrap();
    let id = editor.query(token, |layout| layout.file_id("main.typ")).await;
    assert!(id.flatten().is_some());
    editor.update(|s| s.edit("main.typ", 0..5, "Final").unwrap()).unwrap();
    assert!(editor.pdf(token).await.is_none());
    let bytes = editor.read(|inputs| inputs.to_pack()).await.unwrap().unwrap();
    assert!(!bytes.is_empty());
});
```

For a host-owned `typst_session::Driver`, call
`Geometry::default().query(&driver, token, |layout| layout.glyphs())`.
This adapter is stateless: all views share the same session index.
Use the **displayed** `DriverState::current_generation()` token. Drop a `None`
answer and recheck after further awaits. Editor jumps, glyphs, diagnostic
ranges and cursor queries use UTF-8 bytes in the original file, including
any leading BOM. Only a raw `typst_session::Jump::Source` uses parsed
offsets: convert with `layout.project_offset(source.id(), offset)` inside
the query. Diagnostic display columns count parsed characters.
Pages are zero-based; coordinates are image points including rendered bleed. Indexes are for that generation
only, even when an image is reused. A caret can approximate a gap in markup
with the preceding stop; `exact` means a direct anchor, not one character per
glyph. Case changes such as `#lower[İabc]` or `#upper[ıabc]` can overlap or
skip source characters. The experimental page editor rejects stops inside
opaque code rather than moving to its start. Edit such expressions in source. Vertical
movement may return a different file; never apply that offset to the open
file. Generic navigation (including generated text) is available directly
through `typst_session::Driver::query`.

`update` queues a callback on a raw `&mut typst_session::Session`.
`Err(Closed)` means submission failed. `Ok(())` is not proof of successful
editing or compilation: handle edit results in the callback. Keep callbacks
short, nonblocking and non-reentrant. Raw access is advanced interoperability,
not a sandbox. `read` inspects inputs even on failure, `recover` installs
checked resources in order, and `query` requires a generation. Use
`driver.live().retry_package(spec)` for an explicit retry. The native driver
compiles on its worker; WASM coalesces edits and compiles on the browser thread.
Dropping the last handle stops the driver; `live().shutdown()` stops all views.

`Snapshots::next` yields the latest completed attempts and may skip intermediate
ones. `Snapshot::from_state` uses the session's pages; `Snapshot::published`
encodes SVG data URLs. A failed attempt can retain older images. Use the
settled **attempt** (`report.generation`) for diagnostics, even after failure;
discard pending or superseded locations. Use only `current_generation`
for layout queries. Numeric counters, image hashes and diagnostic strings
are not identity or authorization. Check structured package progress and
failures in `DriverState`; treat hints and message text as display content.

## Saving

The editor retains the imported `ProjectPack`. It checks supplied packages
with `verify_package`, wraps acquisition with `checked_source` and passes
only overrides, still-installed acquisitions and exact external fulfillments
to `reconcile_dependencies`. File-only edits keep metadata,
assets, embedded resources and exact external declarations; no-op saves preserve
the archive bytes. New project fonts, manual packages and driver acquisitions
are embedded, except that fulfilling an external pin keeps it external. Host
resources are not automatically vendored. Replacing dependencies requires
every retained external tree and font container: if unavailable, saving returns
an error instead of silently removing them. Editing an unresolved project does
not certify that all requirements have been met.

Standalone document and PDF access recheck each installed external package
in the current layout, even after `driver.live().update(...)`. A project
override shadows the host tree for that spec. An absent, unused pin does not
block export. Use `driver.pdf(token).await` for standalone export. `None`
means no current answer, `Some(Err(error))` means export failed (including
unmet pins), and `Some(Ok(bytes))` is the PDF. Allow additional `SessionError`
variants. `Geometry` provides navigation only; hosts own export policy.

Entrypoints must be UTF-8 but need no particular extension. In packs with
external fonts, the host supplies candidates for the exact declared containers.
`ProjectPack::resolve_fonts` supplies the available declarations in pack order
plus explicit editor additions. Missing pins have a diagnostic and an upload
action, even when another face of the same family is present. `Session::document`,
`Session::pdf` and `Driver::pdf` require complete
resolution and the same ordered font set in the layout world, including any
additions. Use `Session::set_environment`
to verify and order replacement fonts. Hosts attaching a `typst_session::Driver`
own the corresponding checks for their project.

## Redistribution

Fonts have separate terms. **Engine-only** products using `embedded-fonts`
embed `typst-assets` 0.15.1 fonts even without the Dioxus asset bundle.
When distributing those binaries, obtain the matching
[notices and build instructions](https://github.com/sagikazarmark/typst-editor/blob/main/crates/dioxus/assets/fonts/Font-Licenses.txt)
and [NewCM10-Regular source](https://github.com/sagikazarmark/typst-editor/blob/main/crates/dioxus/assets/fonts/NewCM10-Regular.sfd.xz)
from the same editor release (`crates/dioxus/assets/fonts/`). Ship the
notices and provide clear directions and ongoing no-extra-charge access to
the corresponding source alongside downloads. The engine does not install
these files for you. The uncompressed SFD SHA-256 is
`b61bd87b79d5797d60dad6d3a6fec4e22ac644c84189fa7ef2ab98f13ba494eb`.

NewCM10-Regular is GPL-3.0-or-later with Font and Distribution Exceptions.
Document embedding and program distribution differ: the latter exception
covers the unchanged font in GPLv3-compatible programs. Glyph changes can
invalidate it. Check host compatibility; do not assume proprietary products
qualify. Review physical distribution separately under GPL §6. Retain the
Libertinus OFL, DejaVu permissions and GUST/LPPL notices for the remaining
NewCM faces. Keep the fonts unmodified and installable. See the
[distribution guide](https://github.com/sagikazarmark/typst-editor/blob/main/crates/dioxus/FONTS.md).

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE) or <https://www.apache.org/licenses/LICENSE-2.0>)
- MIT license ([LICENSE-MIT](LICENSE-MIT) or <https://opensource.org/licenses/MIT>)

at your option.

### Contribution

Unless you explicitly state otherwise, any contribution intentionally submitted
for inclusion in the work by you, as defined in the Apache-2.0 license, shall be
dual licensed as above, without any additional terms or conditions.
