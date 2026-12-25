//! A container's code arguments: those that make content show in their place among its holes;
//! settings do not.

use crate::args::is_setting;
use crate::editor::*;

/// The container atom lines of `src`: their label, number of holes and code arguments.
fn containers(src: &str) -> Vec<(String, usize, Vec<CodeArg>)> {
    let e = Editor::new(src);
    assert_eq!(e.text(), src, "the source round-trips");
    e.lines()
        .iter()
        .filter_map(|l| match &l.kind {
            LineKind::Atom(a) if a.kind == AtomKind::Container => {
                Some((a.label.clone(), a.holes.len(), a.args.clone()))
            }
            _ => None,
        })
        .collect()
}

fn arg(before: usize, source: &str, kind: CodeArgKind) -> CodeArg {
    CodeArg {
        before,
        source: source.into(),
        kind,
    }
}

#[test]
fn a_container_shows_the_code_that_makes_its_content() {
    // An image beside content: the image shows before it, the settings do not.
    let src = "#grid(\n  columns: (1fr, auto),\n  image(\"logo.svg\", height: 1cm),\n  text(26pt, fill: red)[INVOICE],\n)\n";
    assert_eq!(
        containers(src),
        vec![(
            "grid".into(),
            1,
            vec![arg(
                0,
                "image(\"logo.svg\", height: 1cm)",
                CodeArgKind::Image("logo.svg".into())
            )]
        )]
    );

    // Values beside their labels, in a table nested in other calls; a rule is a setting.
    let src = "#align(right, block(width: 5cm, table(\n  columns: 2,\n  [Subtotal], money(subtotal),\n  table.hline(stroke: 1pt),\n  [Total], total,\n)))\n";
    assert_eq!(
        containers(src),
        vec![(
            "align".into(),
            2,
            vec![
                arg(1, "money(subtotal)", CodeArgKind::Code),
                arg(2, "total", CodeArgKind::Code),
            ]
        )]
    );
}

#[test]
fn a_layout_made_only_of_code_is_a_container() {
    let src = "#table(\n  columns: 2,\n  table.header(..heads.map(h => strong(h))),\n  ..items.map(i => (i.name, i.price)),\n)\n";
    assert_eq!(
        containers(src),
        vec![(
            "table".into(),
            0,
            vec![
                arg(
                    0,
                    "table.header(..heads.map(h => strong(h)))",
                    CodeArgKind::Header
                ),
                arg(
                    0,
                    "items.map(i => (i.name, i.price))",
                    CodeArgKind::Each {
                        from: Some("items".into()),
                        rows: true
                    }
                ),
            ]
        )]
    );
    assert_eq!(
        containers("#align(center, image(\"a.png\"))\n")[0].2,
        vec![arg(
            0,
            "image(\"a.png\")",
            CodeArgKind::Image("a.png".into())
        )]
    );
    // Other code, and layouts with nothing to show, stay code.
    assert!(containers("#v(1cm)\n\n#align(center)\n\n#lines(x)\n").is_empty());
}

#[test]
fn settings_are_not_shown() {
    for s in [
        "26pt",
        "1.5em",
        "-14deg",
        "50%",
        "right",
        "left + horizon",
        "red",
        "rgb(\"#333\")",
        "luma(110)",
        "color.mix(red, blue)",
        "2pt + red",
        "(1fr, auto)",
        "(x: 0pt, y: 3pt)",
        "none",
        "auto",
        "true",
        "3",
    ] {
        assert!(is_setting(s), "{s} is a setting");
    }
    for s in [
        "currency",
        "money(x)",
        "\"text\"",
        "data.name",
        "strong(field(d, \"n\"))",
        "[x]",
    ] {
        assert!(!is_setting(s), "{s} makes content");
    }
}

/// The layout of the first container in `src`.
fn layout(src: &str) -> Vec<Piece> {
    let e = Editor::new(src);
    e.lines()
        .iter()
        .find_map(|l| match &l.kind {
            LineKind::Atom(a) if a.kind == AtomKind::Container => Some(a.layout.clone()),
            _ => None,
        })
        .expect("a container")
}

fn cell(pieces: Vec<Piece>, colspan: usize, header: bool) -> LayoutCell {
    LayoutCell {
        pieces,
        colspan,
        header,
    }
}

#[test]
fn a_grid_lays_its_cells_out_in_its_columns() {
    use ColumnWidth::*;
    // Holes and code arguments as cells; a nested table as one cell with its own columns.
    let src = "#grid(\n  columns: (1fr, auto),\n  [From],\n  table(columns: 2, [No.], number, table.hline(), [Due], due),\n)\n";
    assert_eq!(
        layout(src),
        vec![Piece::Grid(LayoutGrid {
            widths: vec![Fr(1.0), Auto],
            table: false,
            cells: vec![
                cell(vec![Piece::Hole(0)], 1, false),
                cell(
                    vec![Piece::Grid(LayoutGrid {
                        widths: vec![Auto, Auto],
                        table: true,
                        cells: vec![
                            cell(vec![Piece::Hole(1)], 1, false),
                            cell(vec![Piece::Arg(0)], 1, false),
                            cell(vec![Piece::Hole(2)], 1, false),
                            cell(vec![Piece::Arg(1)], 1, false),
                        ],
                    })],
                    1,
                    false
                ),
            ],
        })]
    );

    // Header cells, a spanning cell, and rows made by code across the whole row.
    let src = "#table(\n  columns: 3,\n  table.header([A], [B], [C]),\n  table.cell(colspan: 2)[Wide], [x],\n  ..rows.flatten(),\n)\n";
    let [Piece::Grid(g)] = &layout(src)[..] else {
        panic!("one grid");
    };
    assert_eq!(
        g.cells,
        vec![
            cell(vec![Piece::Hole(0)], 1, true),
            cell(vec![Piece::Hole(1)], 1, true),
            cell(vec![Piece::Hole(2)], 1, true),
            cell(vec![Piece::Hole(3)], 2, false),
            cell(vec![Piece::Hole(4)], 1, false),
            cell(vec![Piece::Arg(0)], 0, false),
        ]
    );

    // No grid, or a grid of one column: one after the other, as before.
    assert!(layout("#align(center)[a]\n").is_empty());
    assert!(layout("#grid([a], [b])\n").is_empty());
    assert!(layout("#grid(columns: n, [a], [b])\n").is_empty());
}
