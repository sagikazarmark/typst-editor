//! Editor-specific behavior across layout generations.

use std::sync::Arc;
use typst_editor_engine::{Driver, FontOptions, Geometry, Jump, Session, typst_session};

fn session(text: &str) -> Session {
    Session::from_source(
        text,
        FontOptions {
            files: typst_assets::fonts().map(Vec::from).collect(),
            ..Default::default()
        },
    )
}

#[test]
fn bom_jumps_and_stops_edit_original_bytes_in_main_and_include() {
    use typst_embed::{Project, ProjectPack};
    let main = "main.typ";
    let chapter = "chapter.typ";
    let project = Project::builder(main)
        .file(main, "\u{feff}Abcd\r\n\r\n#include \"chapter.typ\"")
        .file(chapter, "\u{feff}Écho")
        .build()
        .unwrap();
    let bytes = ProjectPack::builder(project)
        .build()
        .unwrap()
        .to_bytes()
        .unwrap();
    let mut s = Session::from_pack(
        &bytes,
        FontOptions {
            files: typst_assets::fonts().map(Vec::from).collect(),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(s.compile().errors, 0);
    assert_eq!(s.to_pack().unwrap(), bytes);
    for (path, first, end) in [(main, "A", 7), (chapter, "É", 8)] {
        let file = s.file_id(path).unwrap();
        let g = s.glyphs();
        let stop = g.stops().iter().find(|p| p.file == file).unwrap();
        assert_eq!(&s.text(path).unwrap()[stop.src.clone()], first);
        assert_eq!(g.line_bounds(file, 3), Some((3, end)));
        assert_eq!(g.step(file, 3, true), Some(stop.src.end));
        assert!(g.caret(file, end).unwrap().exact);
        assert_eq!(g.selection(file, 0..end).len(), 1);
        let (x, y) = (stop.x0 + 0.1, stop.baseline - 2.0);
        assert_eq!(g.offset_at(0, x, y), Some((file, 3)));
        assert_eq!(
            s.jump_from_click(0, x, y),
            Some(Jump::Source {
                path: path.into(),
                offset: 3,
            })
        );
        for bad in [1, 2] {
            assert!(s.caret_for_cursor(path, bad).is_none());
            assert!(s.positions_for_cursor(path, bad).is_empty());
            assert!(s.edit(path, bad..bad, "X").is_err());
        }
        s.edit(path, stop.src.clone(), "X").unwrap();
        assert_eq!(s.compile().errors, 0);
    }
    let saved = ProjectPack::from_bytes(s.to_pack().unwrap()).unwrap();
    assert_eq!(
        saved.project().file_bytes(main).unwrap(),
        "\u{feff}Xbcd\r\n\r\n#include \"chapter.typ\"".as_bytes()
    );
    assert_eq!(
        saved.project().file_bytes(chapter).unwrap(),
        "\u{feff}Xcho".as_bytes()
    );
}

#[test]
fn closed_driver_rejects_submission_and_export() {
    futures_executor::block_on(async {
        let (driver, mut updates) = Driver::new(session("Ready"));
        let token = updates.next().await.unwrap().current_generation.unwrap();
        assert!(driver.pdf(token).await.unwrap().is_ok());
        driver.live().shutdown();
        assert!(driver.update(|_| panic!("closed")).is_err());
        assert!(driver.pdf(token).await.is_none());
        assert!(driver.read(|_| ()).await.is_none());
        assert!(driver.recover(|_| ()).await.is_none());
    });
}

#[test]
fn equal_images_rebase_live_and_host_jumps_when_the_bom_changes() {
    futures_executor::block_on(async {
        let (driver, mut updates) = Driver::new(session("Abcd"));
        let host = Geometry::default();
        let mut token = updates.next().await.unwrap().current_generation.unwrap();
        let hit = |l: typst_editor_engine::EditingLayout<'_>| {
            let g = l.glyphs();
            let first = &g.stops()[0];
            l.jump_from_click(0, first.x0 + 0.1, first.baseline - 2.0)
        };
        for offset in [3, 0] {
            driver
                .update(move |s| {
                    if offset == 3 {
                        s.edit("main.typ", 0..0, "\u{feff}").unwrap();
                    } else {
                        s.edit("main.typ", 0..3, "").unwrap();
                    }
                })
                .unwrap();
            let next = updates.next().await.unwrap();
            assert_eq!(next.report.pages_rendered, 0);
            assert!(host.query(driver.live(), token, hit).await.is_none());
            token = next.current_generation.unwrap();
            let expected = Some(Some(Jump::Source {
                path: "main.typ".into(),
                offset,
            }));
            assert_eq!(driver.query(token, hit).await, expected);
            assert_eq!(host.query(driver.live(), token, hit).await, expected);
        }
    });
}

#[test]
fn diagnostics_already_count_the_bom_in_file_ranges_only() {
    let mut s = session("\u{feff}#include \"chapter.typ\"");
    s.set_text("chapter.typ", "\u{feff}#oops").unwrap();
    assert_eq!(s.compile().errors, 1);
    let error = &s.diagnostics()[0];
    assert_eq!(error.path.as_deref(), Some("chapter.typ"));
    assert_eq!(error.line_col, Some((1, 2)));
    assert_eq!(error.range, Some(4..8));
}

#[test]
fn included_text_uses_incremental_spans_for_click_caret_and_selection() {
    let text = "First paragraph.\n\nSecond paragraph.\n\nThird paragraph.\n\nLast paragraph.";
    let mut s = session("#include \"chapter.typ\"");
    let path = "chapter.typ";
    s.set_text(path, text).unwrap();
    s.compile();
    let at = text.find("Second").unwrap() + 6;
    s.edit(path, at..at, " *bold*").unwrap();
    s.compile();
    let third = s.text(path).unwrap().find("Third").unwrap();
    let caret = s.caret_for_cursor(path, third).unwrap();
    let (x, y) = (caret.x + 0.5, (caret.top + caret.bottom) / 2.0);
    let file = s.file_id(path).unwrap();
    assert!(caret.exact);
    assert_eq!(s.glyphs().offset_at(0, x, y), Some((file, 44)));
    assert_eq!(
        s.jump_from_click(0, x, y),
        Some(Jump::Source {
            path: path.into(),
            offset: 44
        })
    );
    let rects = s.glyphs().selection(file, third..third + 5);
    assert_eq!(rects.len(), 1);
    assert_eq!(
        (rects[0].page, rects[0].x, rects[0].y),
        (0, caret.x, caret.top)
    );
    assert_eq!(rects[0].h, caret.bottom - caret.top);
    assert!(rects[0].w > 0.0);
}

#[test]
fn retained_images_never_authorize_dirty_or_failed_geometry_or_export() {
    let mut s = session("Same\n#pagebreak()\nSame");
    let first = s.compile();
    assert_eq!((first.pages, first.pages_rendered), (2, 1));
    assert!(Arc::ptr_eq(&s.pages()[0].image, &s.pages()[1].image));
    let original = s.glyphs();
    let caret = s.caret_for_cursor("main.typ", 0).unwrap();
    let (x, y) = (caret.x + 0.2, (caret.top + caret.bottom) / 2.0);
    assert!(s.pdf().unwrap().starts_with(b"%PDF"));
    s.edit("main.typ", 0..0, "#oops\n").unwrap();
    for dirty in [true, false] {
        if !dirty {
            assert_eq!(s.compile().errors, 1);
        }
        assert_eq!(s.is_dirty(), dirty);
        assert_eq!(s.pages().len(), 2);
        assert!(s.glyphs().stops().is_empty());
        assert!(s.caret_for_cursor("main.typ", 0).is_none());
        assert!(s.jump_from_click(0, x, y).is_none());
        assert!(s.positions_for_cursor("main.typ", 1).is_empty());
        assert!(s.document().is_none() && s.pdf().is_err());
    }
    let prefix = "New\n#pagebreak()\n";
    s.edit("main.typ", 0..6, prefix).unwrap();
    assert_eq!(s.compile().pages_rendered, 1);
    let current = s.glyphs();
    assert!(!Arc::ptr_eq(&original, &current));
    let main = s.file_id("main.typ").unwrap();
    for (page, offset) in [
        (1, prefix.len()),
        (2, s.text("main.typ").unwrap().rfind("Same").unwrap()),
    ] {
        assert_eq!(current.offset_at(page, x, y), Some((main, offset)));
        assert_eq!(current.caret(main, offset).unwrap().page, page);
        assert_eq!(current.selection(main, offset..offset + 4)[0].page, page);
    }
}

#[test]
fn two_views_share_a_driver_and_only_query_the_displayed_generation() {
    futures_executor::block_on(async {
        let text = "#set page(width: 100pt, height: 80pt, bleed: 5pt, margin: 10pt)\nWord";
        let at = text.find("Word").unwrap();
        let (editor, mut snapshots) = Driver::new(session(text));
        let view = editor.live().clone();
        let geometry = Geometry::default();
        let first = snapshots.next().await.unwrap().current_generation.unwrap();
        assert_eq!(view.state().current_generation(), Some(first));
        let caret = editor
            .query(first, move |l| l.caret_for_cursor("main.typ", at).unwrap())
            .await
            .unwrap();
        view.update(|s| {
            s.set_svg_options(typst_session::SvgOptions {
                render_bleed: true,
                pretty: false,
            })
        })
        .unwrap();
        assert!(editor.query(first, |l| l.glyphs()).await.is_none());
        let current = snapshots.next().await.unwrap().current_generation.unwrap();
        let after = geometry
            .query(&view, current, move |l| {
                let g = l.glyphs();
                assert!(Arc::ptr_eq(&g, &l.glyphs()));
                let file = l.file_id("main.typ").unwrap();
                let c = g.caret(file, at).unwrap();
                assert_eq!(g.offset_at(0, c.x + 0.1, c.top + 2.0), Some((file, at)));
                c
            })
            .await
            .unwrap();
        assert!((after.x - caret.x - 5.0).abs() < 1e-6);
        assert!((after.top - caret.top - 5.0).abs() < 1e-6);
        drop(editor);
        assert!(geometry.query(&view, current, |_| ()).await.is_some());
        view.shutdown();
        assert!(snapshots.next().await.is_none());
    });
}

#[test]
fn unicode_diagnostics_keep_both_severities_and_convert_positions_once() {
    let mut s = session("#set text(font: \"no-such-font-family\")\né🙂 #oops");
    let report = s.compile();
    assert_eq!((report.errors, report.warnings), (1, 1));
    let [error, warning] = s.diagnostics() else {
        panic!()
    };
    assert_eq!(
        (error.range.clone(), error.line_col),
        (Some(47..51), Some((2, 5)))
    );
    assert_eq!(
        (warning.range.clone(), warning.line_col),
        (Some(16..37), Some((1, 17)))
    );
    assert_eq!(warning.missing_font(), Some("no-such-font-family"));
}

#[cfg(all(feature = "system-fonts", not(target_arch = "wasm32")))]
#[test]
fn native_font_discovery_is_opt_in_and_host_environment_replaces_it() {
    let mut s = Session::from_source(
        "Hello",
        FontOptions {
            system: true,
            ..Default::default()
        },
    );
    assert!(!s.font_families().is_empty());
    assert_eq!(s.compile().errors, 0);
    let date = s.world().environment().render_date();
    let empty = typst_embed::RenderEnvironment::builder()
        .font_set(typst_embed::FontSet::empty())
        .render_date(date)
        .build()
        .unwrap();
    s.set_environment(&empty).unwrap();
    assert!(s.font_families().is_empty());
    assert_eq!(s.world().environment().render_date(), date);
}
