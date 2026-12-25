# Testing with templates

The [corpus](../../corpus/README.md) supplies the frozen inputs. Keep its
checkout at `corpus/` (for a submodule, `git submodule update --init -- corpus`).
Run `just corpus`
to verify their checksums and manifest references offline. The editor owns
the test cases, packer and generated projects.

## Sampled model tests

Run `just test-corpus` from the editor root. It sets `TYPST_EDITOR_CORPUS`
to `corpus/data/templates` and runs the model's round-trip, normalization,
truncation, editing and undo checks. `just test` uses the bundled sample
unless `TYPST_EDITOR_CORPUS` is set explicitly.

## Pinned browser projects

From the repository root in the development shell, run:

```sh
npm ci --prefix e2e
just test-starters
```

`just starters` alone prepares 63 projects. It runs `just corpus-fonts` to
download the additional project fonts if needed and check SHA-256 digests, then
uses `typst-embed` to build `.typk` files with the template's assets, package
and selected fonts. Open `target/starters/NAME.typk` manually in the editor.
To compare a prepared build with a repeat build without downloads (including Cargo):

```sh
jq -r '.templates[].name | "target/starters/" + . + ".typk"' corpus/starters.json |
  xargs sha256sum > target/starters.sha256
OFFLINE=1 CARGO_NET_OFFLINE=true just starters
sha256sum -c target/starters.sha256
```

The browser suite uses the release build and Chromium. Each case opens a
pack, changes a field or rich text in Visual (or a precise Source range for
two code-driven documents), checks that the preview changed
and only the expected source changed, then saves and reopens the pack in a
fresh context. All pages must render identically after reopening. External
requests and compilation errors fail the test. Warnings such as missing
optional fonts are allowed. `unzip` from the development shell checks the saved
entrypoint byte for byte, including CRLF, and compares the remaining project,
font and package files against the original. The edited packs and their
`source.png` and `reopened.png` screenshots are in `e2e/test-results/starters/`
until the next run.

To retest one project with the existing fixtures and build:

```sh
cd e2e
npx playwright test -c starters.config.mjs -g invar
```

### Adding a case

1. Pick a version from the [Universe index](https://packages.typst.org/preview/index.json).
   Inspect `typst.toml`, the template and its assets. Compile the original with
   the editor's Typst version (currently 0.15.1). Check both PDF and SVG:
   a valid PDF doesn't guarantee that the browser can decode every SVG.
2. Download `https://packages.typst.org/preview/NAME-VERSION.tar.gz`, inspect
   the template and record the archive's `sha256sum` in `starters.json`.
   Set `path` if `template.path` differs from `template`, and `entrypoint` for
   a root other than `main.typ`. `entryImport` identifies the exact imported
   package when a starter imports a theme provider instead of itself (Aqua).
   Pin all required imports as described below.
3. Sync the corpus as described in its README. In `e2e/starter-edits.json`,
   use the package name as the key and set `edit` to visible text whose first occurrence
   in the source is the intended edit. To edit a form control instead of rich
   text, also set `field` to the part of its ID after `field-`. The test
   appends ` II` to the value unless `replacement` is set. Use `sourceEdit: true`
   for opaque code without a Visual target. Enable `checkGlyphs` for new cases.
4. Run `just test-starters` and review the screenshot. Commit the corpus
   update and the matching edit case. Record any failure with the package version, edit and
   screenshot so another person can reproduce it.

### Pinning transitive imports

The fixture packer consumes an explicit lock, **not** a package resolver.
For each project use a fresh directory, extract the package under
`local/preview/NAME/VERSION`, then run the standalone CLI, for example:

```sh
typst compile --ignore-system-fonts --package-path local --package-cache-path deps \
  local/preview/basic-report/0.5.0/template/main.typ original.pdf
```

Inspect `deps/preview/NAME/VERSION` for all imports, including those from
other packages. Verify the contents against downloaded Universe archives.
Pin each `name:version` once in the top-level `dependencies` SHA-256 map and
list every required spec in the template's `dependencies` array. The namespace
is always `preview`. `scripts/pack-starters.sh` sorts these specs and uses the same
package directory for all its consumers. Nothing updates pins at test time. Both Hydra versions are
intentional: Basic Report and Bookly share `oxifmt` through different Hydras.
Only dependencies used by these starters and tested edits are covered;
changing a theme or enabling other features can require new imports.

### Project groups

The five `source: "typesetter"` entries use the pinned
[Typesetter](https://codeberg.org/haydn/typesetter) snapshot. It includes
the exact starter versions used in the original review, including Diatypst
0.9.2 and Metropole Report 0.2.0. Meliora's Liberation Serif comes from the
pinned Debian `fonts-liberation2` package.

The second batch adds 25 Universe starters: five papers and theses, four
CVs, four presentations, four reports, three business documents, three
books and two multilingual cases. The `googleFonts` entries pin Amiri and
Noto Sans SC for projects with Arabic and Chinese text. Only the test packs
that list those families embed them. `checkGlyphs: true` also checks for
missing character diagnostics after reopening. To try the larger projects manually,
open `classic-msc-thesis.typk` (multiple chapters), `orange-book.typk`
(long document) or `zhaji.typk` (Chinese and mathematics).

The [next 25 projects](P3.md) include all three dependency pilots, four
Touying versions, a non-default entrypoint and additional CJK fonts.
Run the cases offline after preparing the bundle and browser:

```sh
cd e2e
npx --offline playwright test -c starters.config.mjs
```

## Interaction tests

Use the development shell (including Poppler's `pdfinfo`, `pdffonts`,
`pdftotext`, `pdfimages` and `pdftoppm`). From the repository root:

```sh
npm ci --prefix e2e
just test-interactions
```

This prepares the same 63 packs and the release web bundle. Chromium runs
everything; Firefox and WebKit repeat editing, clipboard, keyboard and
navigation checks. The parsed export checks in `pdf.mjs` run in Chromium.
The business cases also compare PDF text and rasterized pages in all three engines.
One worker owns the browser clipboard. External browser requests fail the
test, including on fresh-context reopen.

With the build, packs, browsers and dependencies already installed, run
offline from `e2e/`:

```sh
./with-mesa-egl.sh npx --offline playwright test -c interactions.config.mjs
./with-mesa-egl.sh npx --offline playwright test -c interactions.config.mjs --project=firefox -g 'Alcyone'
```

The Mesa wrapper uses `PLAYWRIGHT_MESA` from the Linux development shell
on hosts without a system EGL driver. Set `BUNDLE` to an absolute path to
compare another release. Review the screenshots, saved packs, parsed
exports and representative PDF page renders in `e2e/test-results/interactions/`
before the next run. Check the active caret, scrolling, text and controls
at 1024, 1100, 1280 and 1500 px. Playwright also saves failure screenshots
and reports the failing assertion and source differences.

To extend coverage, add an `.mjs` file in `e2e/interactions/`. Import
`test`, `expect` and `openStarter` from `./support.mjs`. Start from the
pinned source it returns. Use `change(page, expectedSource, action)` for
an edit, `preview(page)` to compare decoded pages and `saveAndReopen` for
a fresh session. Check the active file and both ends of a selection where
relevant. Prefer real clicks and keys; the resume tests use the rich
selection hook for precise mixed-format ranges. Wait for the observed
state, and put screenshots and downloads under `info.outputPath(...)`.
