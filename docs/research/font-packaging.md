# Packaging editor fonts for crates.io

Research snapshot: 2026-12-25. **Recommendation: keep the current split.**
Use Typst’s embedded fonts on native and ship Dioxus assets for the web and
UI. The package fits today. If releases become frequent, move stable assets
to an independently versioned crate so code updates can reuse cached fonts.

## What counts toward the limit

The [Cargo Book](https://doc.rust-lang.org/cargo/reference/publishing.html#packaging-a-crate)
calls the limit “10MB”. The registry’s [defaults](https://github.com/rust-lang/crates.io/blob/71b54c207f4895063d8dd03655b336cf37768f53/src/config/publish_limits.rs#L30-L40)
are **10 MiB (10,485,760 bytes) per compressed `.crate`** and **512 MiB
decompressed**. [Per-crate upload overrides](https://github.com/rust-lang/crates.io/blob/71b54c207f4895063d8dd03655b336cf37768f53/src/controllers/krate/publish.rs#L275-L291)
exist. Our [9,000,000-byte budget](../../scripts/check-fonts.sh) is local.

Local measurement (working tree v0.1.0, Cargo 1.100.1):

```sh
cargo package --locked --offline --allow-dirty --no-verify \
  -p typst-editor-model -p typst-editor-engine -p typst-editor-dioxus
bash scripts/check-fonts.sh target/package/typst-editor-dioxus-0.1.0.crate
cargo tree -e normal,features -i typst-assets -p typst-editor-dioxus
```

The actual Dioxus archive passed at **8,444,151 compressed bytes**, 555,849
below budget. All 17 stock fonts (9,683,068 uncompressed bytes) matched
[typst-assets 0.15.1](https://crates.io/api/v1/crates/typst-assets/0.15.1)
byte for byte. The dependency tree includes that crate even without its
`fonts` feature. A cold Cargo download therefore gets the fonts twice.
This measurement says nothing about duplicate bytes in the executable,
Wasm or deployed assets; measure those separately.

## Embedding and delivery

- **Native:** share one [`include_bytes!`](https://doc.rust-lang.org/std/macro.include_bytes.html)
  reference per file (`&'static [u8; N]`). Here, reuse
  [Typst’s `fonts()`](https://docs.rs/crate/typst-assets/0.15.1/source/src/lib.rs)
  through [`embedded-fonts`](../../crates/engine/Cargo.toml). The
  [desktop app](../../crates/app/Cargo.toml) separately enables `system-fonts`.
- **Web:** [`load_fonts()`](../../crates/dioxus/src/platform.rs) fetches
  [17 ordered assets](../../crates/dioxus/src/fonts.rs), then optional Noto Emoji.
  Keep those bytes out of Wasm. Preserve each platform’s order and exact files
  for pinned projects. Ship the complete `dx` asset directory on both platforms;
  offline browser startup also needs the required URLs cached or served locally.
- **Deduplication:** [features can unify](https://doc.rust-lang.org/cargo/reference/features.html#feature-unification)
  and gate compilation, but cannot shrink a published archive. For optional
  downloads, [epaint](https://github.com/emilk/egui/blob/74e4dac7ac472446af76e8e6ec85581bb777fdfb/crates/epaint/Cargo.toml)
  puts [font bytes](https://github.com/emilk/egui/blob/74e4dac7ac472446af76e8e6ec85581bb777fdfb/crates/epaint_default_fonts/src/lib.rs)
  in an optional dependency. A Dioxus asset crate would need to own its
  `asset!` calls: [Manganis 0.7.10](https://docs.rs/crate/manganis-macro/0.7.10/source/src/lib.rs#287-347)
  rejects paths outside the calling crate. Splitting alone would still
   duplicate Typst’s download on first use. Give the crate a usable Rust API
   for the asset handles and notices; [crates.io policy](https://crates.io/policies)
   requires Cargo-compatible packages.

## Packaging and offline checks

1. [Cargo normally skips Git-ignored files](https://doc.rust-lang.org/cargo/reference/manifest.html#the-exclude-and-include-fields).
   Our [explicit `include`](../../crates/dioxus/Cargo.toml) selects `/assets/**`.
   In Git, run `just fetch-fonts` and [`cargo fetch --locked`](https://doc.rust-lang.org/cargo/commands/cargo-fetch.html)
   before going offline; then `OFFLINE=1 just fetch-fonts` and `cargo build --frozen`.
   Registry consumers get the files directly. A raw `git = "…"` dependency
   misses those ignored files. If Git dependencies must work without setup,
   track the files or depend on a published asset crate. Avoid `build.rs` downloads:
   [docs.rs blocks network access](https://docs.rs/about/builds#hitting-resource-limits).
2. [`cargo package --list`](https://doc.rust-lang.org/cargo/commands/cargo-package.html)
   checks membership; `just fonts` estimates compressed size. The measurement
   above skipped the unpacked build. For release, use the [clean-checkout
   verification workflow](../releasing.md#prepare-and-verify): it runs
   `cargo publish --dry-run` and checks staged archives against reviewed files.
   Cargo treats explicitly included but untracked assets as dirty. The
   [release script](../../scripts/release-crates.py) checks Git status and
   pinned bytes before using `--allow-dirty`; the flag alone skips that safeguard.

## Redistribution requirements

[crates.io requires `license` or `license-file`](https://doc.rust-lang.org/cargo/reference/manifest.html#the-license-and-license-file-fields).
The code license does not relicense fonts. Keep [upstream inputs](../../scripts/refresh-fonts.sh),
[SHA-256 pins](../../crates/dioxus/assets/fonts.sha256), notices and source together.
See [FONTS.md](../../crates/dioxus/FONTS.md) and [Typst’s NOTICE](https://docs.rs/crate/typst-assets/0.15.1/source/NOTICE):
retain [OFL](https://openfontlicense.org/open-font-license-official-text/) copyrights
and terms for Libertinus, Geist and Noto, DejaVu’s Bitstream/Arev notices,
and original installable names for the six GUST/[LPPL](https://www.latex-project.org/lppl/lppl-1-3c.txt) NewCM faces.

**NewCM10-Regular is different.** Under [NewCM’s GPL-3.0-or-later terms, §§6–7](https://mirrors.ctan.org/fonts/newcomputermodern/License.txt),
the Font Exception covers documents embedding the font or unaltered portions.
The Distribution Exception protects a **GPLv3-compatible program** distributing
the font **as-is** from GPL coverage solely due to the font. Changing glyphs
or adding/removing them invalidates it. Check the host license before relying
on it. The font’s GPL obligations remain: for downloads under §6(d), offer
equivalent access to corresponding source at no extra charge. Keep the
[FontForge source and build directions](../../crates/dioxus/assets/fonts/Font-Licenses.txt)
accessible alongside downloads, including desktop binaries.
