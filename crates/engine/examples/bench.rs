//! Per-keystroke cost natively: `cargo run --release -p typst-editor-engine --example bench`.
mod common;

use typst_editor_engine::{FontOptions, Session};
use web_time::Instant;

fn main() {
    let fonts = FontOptions {
        files: typst_assets::fonts().map(|f| f.to_vec()).collect(),
        ..Default::default()
    };
    println!(
        "| sections | pages | cold SVGs | SVGs/edit (min..max) | edit+compile ms | glyph index ms | total ms |\n|---|---|---|---|---|---|---|"
    );
    for sections in [5, 30, 100] {
        let mut s = Session::from_source(common::synthetic_document(sections), fonts.clone());
        let cold = s.compile().pages_rendered;
        s.glyphs();
        let start = s.text("main.typ").unwrap().find("MIDDLEMARK").unwrap();
        let (mut compile, mut index, mut total) = (Vec::new(), Vec::new(), Vec::new());
        let mut counts = Vec::with_capacity(15);
        for at in start..start + 15 {
            let t = Instant::now();
            s.edit("main.typ", at..at, "x").unwrap();
            let report = s.compile();
            let c = t.elapsed().as_secs_f64() * 1e3;
            let t2 = Instant::now();
            s.glyphs();
            let g = t2.elapsed().as_secs_f64() * 1e3;
            compile.push(c);
            index.push(g);
            total.push(c + g);
            assert_eq!(report.errors, 0);
            counts.push(report.pages_rendered);
        }
        let med = |v: &mut Vec<f64>| {
            v.sort_by(f64::total_cmp);
            v[v.len() / 2]
        };
        println!(
            "| {sections} | {} | {cold} | {}..{} | {:.1} | {:.1} | {:.1} |",
            s.pages().len(),
            counts.iter().min().unwrap(),
            counts.iter().max().unwrap(),
            med(&mut compile),
            med(&mut index),
            med(&mut total)
        );
    }
}
