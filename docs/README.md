# Typst Editor guides

| Task | Guide |
|---|---|
| Run the web or desktop editor | [Editor application](../crates/app/README.md) |
| Embed multiple editors | [Proposal form](../examples/fields/README.md) |
| Compose views or connect a live project | [Dioxus components](../crates/dioxus/README.md) |
| Compile, navigate and save projects | [Engine](../crates/engine/README.md) |
| Preserve source and manage undo | [Model](../crates/model/README.md) |
| Distribute fonts and notices | [Font distribution](../crates/fonts/README.md) |
| Exercise real templates | [Testing](testing/README.md) |
| Deploy the editor | [Cloudflare Workers](deployment.md) |
| Publish the libraries | [Release workflow](../.github/workflows/release.yaml) |

## Working in the checkout

From the repository root, enter `devenv shell`. Nix fetches the locked fonts
and the shell installs them after verifying their SHA-256 digests.
Without Nix, install [fontsource-rs](https://github.com/sagikazarmark/fontsource-rs)
and prepare the same files before invoking Cargo or `dx`:

```bash
cargo install --locked fontsource-cli --version 0.2.0
just fetch-fonts
```

`OFFLINE=1 just fetch-fonts` requires the files to be present and valid.
The optional `typst-editor-fonts` package includes the verified files.
An adapter build with `--no-default-features` needs no font setup.

```bash
export CARGO_BUILD_JOBS=3
just --list
just fonts
just test
just bench
```

Only the template tests need the [corpus](https://github.com/sagikazarmark/typst-editor-corpus).
Initialize the pinned submodule before running them:

```bash
git submodule update --init -- corpus
just corpus
```

`just test-corpus` exercises the model without extra fonts. `just starters`
fetches and verifies the extra browser fonts, then builds project packs.

## Lint rollout

The workspace forbids unsafe code, denies broken rustdoc links and enables
Clippy's `all` group. CI treats warnings as errors. To assess the remaining
documentation and pedantic lints on the public libraries, run:

```bash
cargo clippy --locked -p typst-editor-model -p typst-editor-engine -p typst-editor-fonts -p typst-editor-dioxus \
  --lib -- -W missing-docs -W clippy::pedantic
```

On Rust 1.100.1 the initial run reported 377 warnings in the model, 147 in
the engine and 72 in the components. Address these per crate before enabling
the additional lints in the workspace.

## Benchmark fixtures

To generate fixtures and time model edits, run:

```bash
mkdir -p target/fixtures
cargo run --locked -p typst-editor-engine --example fixture -- target/fixtures
cargo run --locked --release -p typst-editor-model --example model-bench -- target/fixtures/big.typ
```
