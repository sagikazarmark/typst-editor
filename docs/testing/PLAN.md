# Template testing priorities

The [current suite](README.md) covers 63 projects. The original targets below
started from 38. [P3 results](P3.md) include the three pilots exactly once.
P2 interaction checks are part of `just test-interactions`.

## 1. Package dependencies — unblock the next batch

P3 embeds explicitly pinned package sets. Automatic discovery and the
synthetic resolver tests below remain separate work.

1. In an explicit update mode, compile a starter with no network package
   source and use `Session::missing_packages()` to discover exact imports.
   Fetch each missing archive, add its bundle and recompile until resolved.
   Deduplicate by namespace, name **and version**. Stop on no progress or
   a bounded package count; report the unresolved imports and diagnostics.
2. Record archive SHA-256s and each starter's complete dependency list in
   version control. Normal `just starters` should only fetch pinned inputs,
   verify cached bytes and embed the bundles in stable order. Never silently
   upgrade versions or update the lock during a test.
3. Pilot `basic-report`, `gh-minimal-slides` and `bookly`. Test a shared
   dependency, two versions of one package, a corrupt archive and a missing
   pin. Include a small synthetic chain to exercise an import two levels deep.

**Done when:** cold and cached builds produce identical packs, missing or
corrupt pins fail clearly, and the 38 existing projects plus the three pilots
open, edit, save and reopen with external browser requests blocked.

## 2. Interactions — catch problems that round trips miss

Start on the existing fixtures while dependency support is in progress.
Use a small representative set rather than every interaction on every pack.

| Order | Cases | What must hold |
|---|---|---|
| 1 | Invar, Classic MSc Thesis | Undo and redo field, rich-text and table edits. Check the exact source at each step, the active file and the reopened result. |
| 2 | Basic Resume, Zhaji, Araby Book | Copy and paste formatted text, links and mixed scripts. Check boundaries, whitespace, selection and undo. |
| 3 | Classic MSc Thesis, Alcyone | Tab and arrow through a table, switch chapters, follow the active slide. Check the selected file and pane overflow at 1024 and 1100 px. |
| 4 | Charged IEEE, MinimalBC, Orange Book | Export after editing and reopening. Parse the PDF, compare page count to preview and check edited text, citations or graphics on representative pages. |

**Done when:** each scenario has an automated assertion and actionable failure
evidence. Run the full set in Chromium and repeat selection, clipboard and
keyboard scenarios in Firefox and WebKit. Review screenshots for clipping and
unreadable text; identical SVGs alone cannot detect editor-side rendering bugs.

## 3. Add 25 projects — five reviewable groups

These were the candidates. See the [actual projects and substitutions](P3.md)
for the tested versions.

| Group | Candidates | Main risk |
|---|---|---|
| 1 | `basic-report`, `gh-minimal-slides`, `bookly`, `basic-cv-with-photo`, `classy-german-invoice` | Package chains, images, structured data |
| 2 | `clean-math-paper`, `charged-vde`, `classic-unipi-thesis`, `simple-ntnu-report`, `latexlike-report` | Mathematics, bibliography, figures |
| 3 | `clean-math-presentation`, `touying-aqua`, `touying-flow`, `barbet-slides`, `dudi-colorful-slides` | Slide navigation, outlines, theme compatibility |
| 4 | `neat-book`, `latexy-book`, `min-book`, `ilm`, `classic-uni-thesis` | Long and multi-file projects, references |
| 5 | `gakusyun-doc`, `shiyin-reader`, `hadronic-rirekisho`, `rasko-europass`, `elegant-paper` | Script coverage, columns and font fallback |

For each group, pin and compile the unmodified starter with the same Typst
version as the editor. If it also fails in the CLI, record the upstream
failure and substitute another candidate in that category. For editor-only
failures, capture the version, steps, source diff and screenshots, then file
an issue and add a focused regression before counting the case as passing.

**Done when:** 63 distinct projects pass offline round trips, each new group
has had a visual review and the interaction checks still pass.
