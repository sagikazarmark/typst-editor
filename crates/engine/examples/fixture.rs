//! Writes the fixtures the browser checks open:
//! `cargo run -p typst-editor-engine --example fixture -- e2e/fixtures`.
mod common;

use typst_editor_engine::{FontOptions, Session};

fn main() {
    let dir = std::path::PathBuf::from(std::env::args().nth(1).expect("output directory"));
    let mut s = Session::from_source(
        "#set page(width: 12cm, height: auto, margin: 1cm)\n= The Book\n\nIntro paragraph in main.\n\n#include \"chapter.typ\"\n",
        FontOptions::default(),
    );
    s.set_text(
        "chapter.typ",
        "== Chapter One\n\nChapter body text lives in its own file.\n",
    )
    .unwrap();
    std::fs::write(dir.join("book.typk"), s.to_pack().unwrap()).unwrap();
    // About 25 pages, with a MIDDLEMARK to type at.
    std::fs::write(dir.join("big.typ"), common::synthetic_document(30)).unwrap();
    println!("wrote {}", dir.display());
}
