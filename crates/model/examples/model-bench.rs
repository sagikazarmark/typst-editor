//! Per-command cost of the rich-text editor on a large document.
//! cargo run --release -p typst-editor-model --example model-bench -- file.typ

use std::time::Instant;

use typst_editor_model::editor::{Command, Editor, Pos, Selection};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args()
        .nth(1)
        .ok_or("usage: model-bench FILE.typ")?;
    let text = std::fs::read_to_string(&path)?;
    let t = Instant::now();
    let mut e = Editor::new(&text);
    println!(
        "{path}: {} bytes, {} lines, opened in {:.1} ms",
        text.len(),
        e.lines().len(),
        ms(t)
    );
    // Type in the middle of the document, one character per command.
    let line = (e.lines().len() / 2..e.lines().len())
        .find(|&l| e.lines()[l].is_text() && e.lines()[l].len > 0)
        .ok_or("expected nonempty editable text in the second half of FILE.typ")?;
    let mut sel = Selection::caret(Pos::new(line, 1));
    let mut times = Vec::new();
    for c in "typing in the middle".chars() {
        let t = Instant::now();
        sel = e.apply(sel, Command::insert(c.to_string()))?.selection;
        times.push(ms(t));
    }
    let t = Instant::now();
    e.apply(sel, Command::Split)?;
    let split = ms(t);
    times.sort_by(f64::total_cmp);
    println!(
        "insert: median {:.2} ms, max {:.2} ms; split {:.2} ms",
        times[times.len() / 2],
        times[times.len() - 1],
        split
    );
    Ok(())
}

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}
