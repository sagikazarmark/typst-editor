//! Idiomatic emission and minimal escaping, verified by re-parsing.

use crate::model::*;
use crate::{Mode, emit_with_report, project};

/// Emit a model from scratch; assert it re-parses to the same model without
/// needing the conservative fallback, and return the text.
fn emit_new(doc: &Document) -> String {
    let (out, rep) = emit_with_report(doc, "", Mode::Normalize);
    assert!(rep.failures.is_empty(), "{:?}", rep.failures);
    assert_eq!(rep.fallbacks, 0, "needed conservative fallback for {out:?}");
    assert_eq!(
        canonical(&project(&out)),
        canonical(doc),
        "re-parse mismatch for {out:?}"
    );
    out
}

fn para(v: Vec<Inline>) -> Document {
    Document {
        blocks: vec![Block {
            lead: Gap::default(),
            ..Block::new(BlockKind::Paragraph(v))
        }],
        trailing: Gap::default(),
    }
}

fn t(s: &str) -> Inline {
    Inline::text(s)
}

fn k(kind: InlineKind) -> Inline {
    Inline::new(kind)
}

#[test]
fn escaping_is_minimal_and_correct() {
    let cases = [
        ("2 * 3 = 6", r"2 \* 3 = 6"),
        ("snake_case and a*b", "snake_case and a*b"),
        ("_lead and trail_", r"\_lead and trail\_"),
        ("#hashtag", r"\#hashtag"),
        ("costs $5", r"costs \$5"),
        ("mail me@example.com", r"mail me\@example.com"),
        ("an @ sign", "an @ sign"),
        ("<tag> and a < b", r"\<tag> and a < b"),
        ("= not a heading", r"\= not a heading"),
        ("== nor this", r"\== nor this"),
        ("a = b", "a = b"),
        ("- not a list", r"\- not a list"),
        ("+ not an enum", r"\+ not an enum"),
        ("1. not an enum", r"1\. not an enum"),
        ("/ not a term", r"\/ not a term"),
        ("back\\slash", r"back\\slash"),
        ("a -- b --- c", r"a \-- b \-\-- c"),
        ("well-known", "well-known"),
        ("-5 degrees", r"\-5 degrees"),
        ("wait...", r"wait\..."),
        ("see http://x.org now", r"see http:\//x.org now"),
        ("a // b", r"a \// b"),
        ("[1] cite", "[1] cite"),
        ("a ] b", r"a \] b"),
        ("nbsp~here", r"nbsp\~here"),
        ("`code`", r"\`code\`"),
        ("He said \"hi\" and 'bye'", "He said \"hi\" and 'bye'"),
        ("100% sure: yes", "100% sure: yes"),
        ("a */ b", r"a \*/ b"),
    ];
    for (input, expected) in cases {
        let out = emit_new(&para(Inline::plain(input)));
        assert_eq!(out, expected, "input {input:?}");
    }
}

#[test]
fn idiomatic_marks() {
    let strong = |s: &str| k(InlineKind::Strong(vec![t(s)]));
    let emph = |s: &str| k(InlineKind::Emph(vec![t(s)]));
    let cases: Vec<(Vec<Inline>, &str)> = vec![
        (vec![t("a "), strong("b"), t(" c")], "a *b* c"),
        (vec![t("a "), emph("b"), t(".")], "a _b_."),
        // Delimiters inside a word don't work in Typst: use the function form.
        (
            vec![t("un"), strong("believ"), t("able")],
            "un#strong[believ]able",
        ),
        (vec![strong("x"), t("y")], "#strong[x]y"),
        (vec![t("x"), emph("y")], "x#emph[y]"),
        (vec![strong("a "), emph("b")], "*a *_b_"),
        (
            vec![k(InlineKind::Strong(vec![t("bold "), emph("both")]))],
            "*bold _both_*",
        ),
        (
            vec![
                k(InlineKind::Mark {
                    mark: Mark::Underline,
                    args: String::new(),
                    body: vec![t("u")],
                }),
                t(" x"),
            ],
            "#underline[u] x",
        ),
        (
            vec![
                k(InlineKind::Mark {
                    mark: Mark::Sub,
                    args: String::new(),
                    body: vec![t("2")],
                }),
                t("O"),
            ],
            "#sub[2]O",
        ),
        (
            vec![
                k(InlineKind::Styled {
                    args: "fill: red".into(),
                    body: vec![t("red")],
                }),
                t("[x]"),
            ],
            "#text(fill: red)[red];[x]",
        ),
        (
            vec![
                k(InlineKind::Link {
                    url: "https://typst.app".into(),
                    body: None,
                }),
                t(" rocks"),
            ],
            "https://typst.app rocks",
        ),
        (
            vec![k(InlineKind::Link {
                url: "https://typst.app".into(),
                body: Some(vec![t("Typst")]),
            })],
            "#link(\"https://typst.app\")[Typst]",
        ),
        (
            vec![
                t("see "),
                k(InlineKind::Ref {
                    target: "fig".into(),
                    supplement: None,
                }),
                t("."),
            ],
            "see @fig.",
        ),
        (
            vec![
                k(InlineKind::Ref {
                    target: "fig".into(),
                    supplement: None,
                }),
                t("-a"),
            ],
            "#ref(<fig>)-a",
        ),
        (
            vec![t("line"), k(InlineKind::Linebreak), t("next")],
            "line\\ next",
        ),
        // Regressions found by the corpus edit sweeps:
        // `/*` would open a block comment.
        // (The text escape is decided before the mark picks its form, hence `\/`.)
        (vec![t("01/"), strong("2024")], "01\\/#strong[2024]"),
        (vec![t("a "), strong("/b")], "a #strong[/b]"),
        // An auto link would swallow the closing `*`.
        (
            vec![k(InlineKind::Strong(vec![
                t("see "),
                k(InlineKind::Link {
                    url: "https://x.org/a/".into(),
                    body: None,
                }),
            ]))],
            "#strong[see https://x.org/a/]",
        ),
        // Brackets are balanced per inline sequence: moving `[` into a mark
        // leaves both halves unmatched, so both get escaped.
        (vec![t("a "), strong("[b"), t(" c]")], "a *\\[b* c\\]"),
        (vec![t("a [b "), strong("c"), t("] d")], "a [b *c*] d"),
        (vec![k(InlineKind::Escape('*')), t("x")], "\\*x"),
    ];
    for (inl, expected) in cases {
        assert_eq!(emit_new(&para(inl)), expected);
    }
}

#[test]
fn blocks_are_idiomatic() {
    let mut doc = Document::default();
    doc.blocks.push(Block {
        lead: Gap::default(),
        ..Block::new(BlockKind::Heading {
            level: 2,
            body: Inline::plain("Intro"),
        })
    });
    let mut h = Block::new(BlockKind::Paragraph(Inline::plain("Text")));
    h.lead.breaks = 1;
    doc.blocks.push(h);
    let nested = Document {
        blocks: vec![Block {
            lead: Gap::default(),
            ..Block::new(BlockKind::Paragraph(Inline::plain("inner")))
        }],
        trailing: Gap::default(),
    };
    let mut item_body = Document {
        blocks: vec![Block {
            lead: Gap::default(),
            ..Block::new(BlockKind::Paragraph(Inline::plain("outer")))
        }],
        trailing: Gap::default(),
    };
    let mut inner_item = Block::new(BlockKind::Item {
        marker: ItemMarker::Bullet,
        body: nested,
    });
    inner_item.lead.breaks = 1;
    item_body.blocks.push(inner_item);
    doc.blocks.push(Block::new(BlockKind::Item {
        marker: ItemMarker::Bullet,
        body: item_body,
    }));
    let mut e = Block::new(BlockKind::Item {
        marker: ItemMarker::Numbered(Some(3)),
        body: Document {
            blocks: vec![Block {
                lead: Gap::default(),
                ..Block::new(BlockKind::Paragraph(Inline::plain("- three")))
            }],
            trailing: Gap::default(),
        },
    });
    e.lead.breaks = 1;
    doc.blocks.push(e);
    let out = emit_new(&doc);
    assert_eq!(out, "== Intro\nText\n\n- outer\n  - inner\n3. \\- three");
}

#[test]
fn syntax_errors_become_islands_and_roundtrip() {
    for src in [
        "*unclosed strong\n\nnext",
        "#let x = (\n\n= after",
        "#figure(image(\"a.png\"\n",
        "]",
        "#",
        "$ x",
    ] {
        let doc = project(src);
        assert_eq!(crate::emit(&doc, src), src);
        let (n, _) = emit_with_report(&doc, "", Mode::Normalize);
        assert_eq!(canonical(&project(&n)), canonical(&doc), "{src:?}");
        assert!(
            doc.blocks
                .iter()
                .any(|b| matches!(&b.kind, BlockKind::Island(i) if i.kind == IslandKind::Error)),
            "{src:?}: {:?}",
            doc.blocks
        );
    }
}
