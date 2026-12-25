//! Corpus round-trip gates.

use super::common as corpus;
use crate::model::canonical;
use crate::{Mode, emit, emit_with_report, normalize, project};

#[test]
fn lossless_roundtrip() {
    let files = corpus::load();
    let mut bad = Vec::new();
    for f in &files {
        let doc = project(&f.text);
        let out = emit(&doc, &f.text);
        if out != f.text {
            bad.push(format!("{}/{}", f.package, f.rel));
        }
    }
    eprintln!(
        "lossless: {}/{} files",
        files.len() - bad.len(),
        files.len()
    );
    assert!(bad.is_empty(), "not byte-identical: {bad:#?}");
}

#[test]
fn structural_idempotency() {
    let files = corpus::load();
    let mut bad = Vec::new();
    let mut fallbacks = 0;
    for f in &files {
        let doc = project(&f.text);
        let (n1, rep) = emit_with_report(&doc, "", Mode::Normalize);
        fallbacks += rep.fallbacks;
        let doc1 = project(&n1);
        let name = format!("{}/{}", f.package, f.rel);
        if canonical(&doc1) != canonical(&doc) {
            bad.push(format!("{name}: model changed"));
            continue;
        }
        if normalize(&doc1) != n1 {
            bad.push(format!("{name}: normalize not a fixed point"));
        }
        if !rep.failures.is_empty() {
            bad.push(format!("{name}: {:?}", rep.failures));
        }
    }
    eprintln!(
        "idempotent: {}/{} files, {fallbacks} conservative fallbacks",
        files.len() - bad.len(),
        files.len()
    );
    assert!(bad.is_empty(), "{bad:#?}");
}

/// Cut every corpus file at pseudo-random points (producing unclosed
/// delimiters, half calls, dangling `#` etc.): projection must stay lossless
/// and normalize must still round-trip structurally.
#[test]
fn truncated_inputs_roundtrip() {
    let files = corpus::load();
    let mut seed: u64 = 0x9e3779b97f4a7c15;
    let mut n = 0;
    let mut bad = Vec::new();
    for f in &files {
        for _ in 0..8 {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            let mut cut = (seed >> 33) as usize % (f.text.len() + 1);
            while !f.text.is_char_boundary(cut) {
                cut -= 1;
            }
            let text = &f.text[..cut];
            n += 1;
            let doc = project(text);
            if emit(&doc, text) != text {
                bad.push(format!("{}/{} @{cut}: not lossless", f.package, f.rel));
                continue;
            }
            let (n1, rep) = emit_with_report(&doc, "", Mode::Normalize);
            if canonical(&project(&n1)) != canonical(&doc) || !rep.failures.is_empty() {
                bad.push(format!(
                    "{}/{} @{cut}: normalize changed the model",
                    f.package, f.rel
                ));
            }
        }
    }
    eprintln!("truncated: {}/{n} ok", n - bad.len());
    assert!(bad.is_empty(), "{bad:#?}");
}

#[test]
fn edge_inputs_roundtrip() {
    let cases = [
        "",
        "\n\n\n",
        "   ",
        "\u{feff}= BOM heading\n",
        "= A\r\n\r\nCRLF text\r\nnext line\r\n\r\n- item\r\n  - nested\r\n",
        "\t- tab indented\n\t\t- more\n",
        "- a\n\n  loose para\n- b\n",
        "+ one\n+ two\n\n3. three\n",
        "/ Term: description\n  continued\n",
        "```\nunclosed raw",
        "#{\n  let x = 1\n}\n#[content *block*]\n",
        "text <label> more @ref[sup] and @ref.\n",
        "#let f(x) = [*#x*]\n#f[hi]\n",
        "a\\\nb \\ c",
        "#set text(red) // comment\n#show heading: it => it\n",
        "= Heading // trailing comment\nText",
        "#figure(\n  table(columns: 2, [a], [b]),\n  caption: [Cap],\n) <tab>\n",
        "$ x $ <eq>\n\n$y$ alone\n",
        "#",
        "#f(",
        "*a _b* c_",
        "]",
    ];
    for src in cases {
        let doc = project(src);
        assert_eq!(emit(&doc, src), src, "{src:?}");
        let (n1, rep) = emit_with_report(&doc, "", Mode::Normalize);
        assert!(rep.failures.is_empty(), "{src:?}: {:?}", rep.failures);
        assert_eq!(
            canonical(&project(&n1)),
            canonical(&doc),
            "{src:?} → {n1:?}"
        );
        assert_eq!(normalize(&project(&n1)), n1, "{src:?}");
    }
}
