use std::fmt::Write as _;

const WORDS: &[&str] = &[
    "typesetting",
    "document",
    "layout",
    "the",
    "of",
    "and",
    "paragraph",
    "editor",
    "a",
    "with",
    "markup",
    "page",
    "is",
    "in",
    "structure",
    "for",
    "content",
    "style",
    "to",
    "rendering",
    "incremental",
    "source",
    "text",
    "that",
    "compile",
    "glyph",
    "line",
    "break",
    "on",
    "table",
];

/// A deterministic report-like document: `sections` sections of headings, justified paragraphs,
/// lists, tables and equations. Roughly one A4 page per section.
pub fn synthetic_document(sections: usize) -> String {
    let mut seed: u64 = 0x2545_f491_4f6c_dd1d;
    let mut word = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        WORDS[(seed % WORDS.len() as u64) as usize]
    };
    let mut out = String::from(
        "#set page(paper: \"a4\", numbering: \"1\")\n#set par(justify: true)\n#set heading(numbering: \"1.1\")\n\n= Benchmark document\n\n#outline()\n\n",
    );
    for s in 0..sections {
        let _ = writeln!(out, "== Section {s}\n");
        for p in 0..4 {
            for w in 0..110 {
                if w > 0 {
                    out.push(' ');
                }
                if w == 37 {
                    let _ = write!(out, "*{}*", word());
                } else if w == 71 {
                    let _ = write!(out, "_{}_", word());
                } else {
                    out.push_str(word());
                }
            }
            if s == sections / 2 && p == 1 {
                out.push_str(" MIDDLEMARK");
            }
            out.push_str(".\n\n");
        }
        for _ in 0..3 {
            let _ = writeln!(out, "- {} {} {} {}", word(), word(), word(), word());
        }
        out.push('\n');
        if s % 3 == 0 {
            out.push_str("#table(columns: 3, [*A*], [*B*], [*C*],\n");
            for _ in 0..4 {
                let _ = writeln!(out, "  [{}], [{}], [{}],", word(), word(), word());
            }
            out.push_str(")\n\n");
        }
        if s % 2 == 0 {
            out.push_str("$ sum_(i=1)^n x_i^2 = integral_0^1 f(x) dif x $\n\n");
        }
    }
    out
}
