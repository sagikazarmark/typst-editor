# Typst Editor

[![CI](https://img.shields.io/github/actions/workflow/status/sagikazarmark/typst-editor/ci.yaml?branch=main&style=flat-square&label=CI)](https://github.com/sagikazarmark/typst-editor/actions/workflows/ci.yaml)
[![OpenSSF Scorecard](https://api.securityscorecards.dev/projects/github.com/sagikazarmark/typst-editor/badge?style=flat-square)](https://securityscorecards.dev/viewer/?uri=github.com/sagikazarmark/typst-editor)

**Edit Typst documents visually or as source and see the typeset pages update as you type.**

Run the editor in a browser or on the desktop, or embed the parts you need
in a Rust application. A form can use just a rich text field. A document
editor can share a single compiler session across multiple views.

[Examples](#examples) · [Documentation](docs/README.md)

![Visual editor with headings, a list, math and a table beside the typeset page preview](docs/images/preview.png)

## Features

- ✍️ **Visual editing** — Format text, edit lists and undo changes while preserving surrounding Typst source.
- 🔎 **Source navigation** — Switch to source for custom code or click a page to find the corresponding text.
- 📄 **Live preview** — Inspect diagnostics and export a PDF from the current successful layout.
- 📦 **Portable projects** — Save source, images, fonts and packages together in a `.typk` project.
- 🧩 **Dioxus components** — Combine toolbars, editors and previews in your own layout.

## Crates

| Crate | Description | Version | Documentation |
|---|---|---|---|
| [`typst-editor-dioxus`](crates/dioxus/) | Embed editor components in a Dioxus application | *Unreleased* | [Component guide](crates/dioxus/README.md) |
| [`typst-editor-engine`](crates/engine/) | Compile projects, navigate pages and export PDFs without a UI | *Unreleased* | [Session guide](crates/engine/README.md) |
| [`typst-editor-fonts`](crates/fonts/) | Optional Dioxus font assets, CSS and notices | *Unreleased* | [Font guide](crates/fonts/README.md) |
| [`typst-editor-model`](crates/model/) | Edit Typst source and manage undo without a compiler | *Unreleased* | [Editing guide](crates/model/README.md) |

## Quick start

From a checkout with [devenv](https://devenv.sh/) installed, start the web app:

```bash
devenv shell
just serve
```

The first run downloads and verifies the editor fonts. Open the local URL
printed by Dioxus, change the welcome heading and select **Source**. The
heading changes in both the markup and the page preview.

To embed an editor, use a local path until the first release. For a Rust
2024 application next to the `typst-editor` checkout, add these entries to
your application's `Cargo.toml`:

```toml
[dependencies]
typst-editor-dioxus = { path = "../typst-editor/crates/dioxus" }
dioxus = { version = "0.7.9", default-features = false, features = ["launch", "web"] }
web-sys = { version = "0.3", features = ["Location"] }
```

In `src/main.rs`, open a document once and share its editor with a preview:

```rust
use dioxus::prelude::*;
use typst_editor_dioxus::{EditorRoot, Pages, RichEditor, Session, load_fonts, use_editor};

fn main() {
    dioxus::launch(App);
}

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
        if let Some(error) = editor.message() {
            p { role: "alert", "{error}" }
        }
        if editor.is_open() {
            EditorRoot { editor,
                div { style: "display:flex;height:24rem", RichEditor {} Pages {} }
            }
        }
    }
}
```

From your application directory in the same shell, run:

```bash
dx serve --platform web
```

Edit “Hello” to see the preview change. The [component guide](crates/dioxus/README.md)
shows how to add a toolbar or attach to a running project.

## Examples

| Example | Description | Run from the repository root |
|---|---|---|
| [Editor](crates/app/) | Open a project, edit its source and export a PDF | `just serve` or `just serve-desktop` |
| [Proposal form](examples/fields/) | Edit two fields independently and preview the focused field | `just serve-fields` |

## Documentation

| I want to… | Start here |
|---|---|
| Add a second view to a project | [Attach to a host-owned driver](crates/dioxus/README.md#attach-to-a-host-owned-driver) |
| Keep project resources when saving | [Saving](crates/engine/README.md#saving) |
| Test a template | [Template tests](docs/testing/README.md) |
| Host the web app | [Cloudflare Workers](docs/deployment.md) |

See the [documentation index](docs/README.md) for all guides.

## Feature flags

`typst-editor-dioxus` enables `bundled-fonts` by default. Set
`default-features = false` to [supply your own fonts](crates/dioxus/README.md#using-your-own-fonts)
and omit `typst-editor-fonts`. The other flags forward to `typst-editor-engine`.

| Feature | Default | Description |
|---|:---:|---|
| `bundled-fonts` | Yes | Supply editor font faces, redistribution notices and web compiler fonts |
| `embedded-fonts` | | Compile Typst's fonts into the binary for native use |
| `system-fonts` | | Discover installed fonts on native platforms |
| `universe-packages` | | Provide a Typst Universe package source for sessions that opt in |

The host selects a Dioxus renderer. On the web, serve the fonts and other
assets alongside the WebAssembly bundle. For a native session, supply font
files or enable a font source.

## Compatibility

The libraries require Rust 1.92 or newer (edition 2024). CI checks Linux
x86-64 and `wasm32-unknown-unknown`. The workspace locks Typkit 0.11.0,
Typst 0.15.1, Dioxus 0.7.10 and wasm-bindgen 0.2.126. Keep shared driver,
syntax and signal types on one compatible resolution.

## Limitations

Visual editing preserves unsupported expressions as opaque blocks. Switch
to **Source** to edit those expressions. Saving only a `.typ` file omits
images and other project resources.

## Font distribution

Fonts have separate licenses and source obligations. Read the
[distribution guide](crates/fonts/README.md) before shipping web assets,
desktop builds or engine binaries with `embedded-fonts`.

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE) or <https://www.apache.org/licenses/LICENSE-2.0>)
- MIT license ([LICENSE-MIT](LICENSE-MIT) or <https://opensource.org/licenses/MIT>)

at your option.

### Contribution

Unless you explicitly state otherwise, any contribution intentionally submitted
for inclusion in the work by you, as defined in the Apache-2.0 license, shall be
dual licensed as above, without any additional terms or conditions.
