# typst-editor-model

**Edit one Typst source file and manage undo without a compiler, renderer or UI.**

Part of [Typst Editor](https://github.com/sagikazarmark/typst-editor).

## Quick start

Use Rust 1.92 or newer. Until the first release, put your application next
to the `typst-editor` checkout and add this to its `Cargo.toml`:

```toml
[dependencies]
typst-editor-model = { path = "../typst-editor/crates/model" }
```

In `src/main.rs`, insert a character and undo the edit:

```rust
use typst_editor_model::editor::{Command, Editor, Pos, Selection};

fn main() {
    let mut e = Editor::new("Hello");
    let at = Selection::caret(Pos::new(0, 5));
    let changed = e.apply(at, Command::insert("!")).unwrap();
    assert!(changed.edit.is_some());
    assert_eq!(e.text(), "Hello!");
    e.apply(changed.selection, Command::Undo).unwrap();
    assert_eq!(e.text(), "Hello");
}
```

Run `cargo run`. Both edits should complete without an assertion failure.

## Compatibility

The model uses `typst-syntax =0.15.1` and works on native Rust and
`wasm32-unknown-unknown`. It has no feature flags.

## Editing and history

Use one `Editor` per independent history. A `Pos` uses a zero-based visual
line and Unicode scalar offset; an inline atom counts as one. `Selection`
preserves anchor and active head. Convert with `pos_at_byte` and `byte_at_pos`;
markup and opaque blocks need not map one-to-one. For a preview hit use
`page_target` to avoid redirecting generated content into nearby prose.

Apply the returned `TextEdit` once to the **previous** source, in UTF-8 bytes.
Always adopt the new selection, even if opening a phantom line or changing
selection produced no edit. Keep the selection returned by `select` when
moving away from a phantom. A rejected command leaves source and history
intact. Match `Command` and `EditError` with a fallback for new variants.

Nearby consecutive typing or character deletions at the previous caret
can share an undo step. Field edits group by argument and nested path.
`copy` returns Typst, HTML and plain text; `Command::Paste` inserts a Typst
fragment in one step. A changed `set_text` records one external replacement;
an identical replacement is a no-op. New edits clear redo. Construct another
editor to reset history. Line keys are for view reuse; `rekey` can force an
IME-damaged element to remount. They are not persistent document IDs.

## Projection and adapter helpers

`project` preserves unsupported syntax as opaque islands. Keep the exact
source paired with its `Document`: preserve mode copies ranges directly,
including whitespace. Treat ranges as read-only; invalid ranges can panic.
Use commands for changes. `normalize` rewrites the whole document;
`emit_with_report` reports conservative fallbacks and blocks that failed
reparse verification. Check `failures` before accepting rewritten source.

```rust
use typst_editor_model::{Mode, emit_with_report, project};
use typst_editor_model::editor::{parse_string, quote_string};
use typst_editor_model::{rules, value};

let source = "= Title\r\n\r\n#unknown(x)\r\n";
let (text, report) = emit_with_report(&project(source), source, Mode::Preserve);
assert!(report.failures.is_empty());
assert_eq!(text, source);
assert_eq!(parse_string(&quote_string("a\"b")).as_deref(), Some("a\"b"));
assert_eq!(rules::length_pt("1in"), Some(72.0));
assert!(value::parse_date("2028-02-29").is_some()); // time 0.3 Date
```

The `model-bench` example needs a UTF-8 file with editable text near its middle:
`cargo run --release --example model-bench -- src/tests/sample.typ` from the crate.

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE) or <https://www.apache.org/licenses/LICENSE-2.0>)
- MIT license ([LICENSE-MIT](LICENSE-MIT) or <https://opensource.org/licenses/MIT>)

at your option.

### Contribution

Unless you explicitly state otherwise, any contribution intentionally submitted
for inclusion in the work by you, as defined in the Apache-2.0 license, shall be
dual licensed as above, without any additional terms or conditions.
