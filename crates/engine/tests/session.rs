//! Engine behaviour on small documents, natively.

use std::sync::{Arc, Mutex};
use typst_editor_engine::{Driver, FontOptions, Jump, Session, Severity};

fn fonts() -> FontOptions {
    FontOptions {
        files: typst_assets::fonts().map(|f| f.to_vec()).collect(),
        ..Default::default()
    }
}

const DOC: &str = "#set page(width: 10cm, height: 6cm, margin: 1cm)\n= Title\n\nHello *world*, this is a test.\n\n#pagebreak()\nSecond page text.\n";

#[test]
fn compiles_and_renders_pages() {
    let mut s = Session::from_source(DOC, fonts());
    let report = s.compile();
    assert_eq!(report.errors, 0, "{:?}", s.diagnostics());
    assert_eq!(s.pages().len(), 2);
    assert_eq!(report.pages_rendered, 2);
    assert!(s.pages()[0].image.starts_with("data:image/svg+xml;base64,"));
    assert!((s.pages()[0].width_pt - 283.46).abs() < 0.1);
}

#[test]
fn an_edit_rerenders_only_the_changed_page() {
    let mut s = Session::from_source(DOC, fonts());
    s.compile();
    let first = s.pages()[0].clone();
    let at = s.text("main.typ").unwrap().find("Second").unwrap();
    s.edit("main.typ", at..at, "The ").unwrap();
    assert!(s.is_dirty());
    let report = s.compile();
    assert_eq!(report.pages_rendered, 1);
    assert_eq!(s.pages()[0], first, "page 1 reused as-is");
    assert!(!s.is_dirty());
}

#[test]
fn errors_keep_the_last_good_pages_and_locate_the_problem() {
    let mut s = Session::from_source(DOC, fonts());
    s.compile();
    let pages = s.pages().to_vec();
    let len = s.text("main.typ").unwrap().len();
    s.edit("main.typ", len..len, "#unknown-function()\n")
        .unwrap();
    let report = s.compile();
    assert_eq!(report.errors, 1);
    assert_eq!(s.pages(), &pages[..]);
    let d = &s.diagnostics()[0];
    assert_eq!(d.severity, Severity::Error);
    assert_eq!(d.path.as_deref(), Some("main.typ"));
    assert_eq!(d.line_col.map(|(line, _)| line), Some(8));
    assert!(d.message.contains("unknown"), "{}", d.message);
}

#[test]
fn rejects_edits_off_char_boundaries() {
    let mut s = Session::from_source("héllo", fonts());
    assert!(s.edit("main.typ", 2..2, "x").is_err());
    assert!(s.edit("main.typ", 0..99, "x").is_err());
    assert!(s.edit("nope.typ", 0..0, "x").is_err());
}

#[test]
fn clicks_jump_to_source_and_cursors_to_pages() {
    let mut s = Session::from_source(DOC, fonts());
    s.compile();
    let text = s.text("main.typ").unwrap().to_owned();
    let hello = text.find("Hello").unwrap();
    let points = s.positions_for_cursor("main.typ", hello + 2);
    let p = points.first().expect("Hello is on a page");
    assert_eq!(p.page, 0);
    // Clicking just right of where the word starts lands inside "Hello".
    match s.jump_from_click(0, p.x + 2.0, p.y - 3.0) {
        Some(Jump::Source { path, offset }) => {
            assert_eq!(path, "main.typ");
            assert!((hello..hello + 5).contains(&offset), "offset {offset}");
        }
        other => panic!("unexpected jump {other:?}"),
    }
}

#[test]
fn glyph_index_places_carets_and_skips_markup() {
    let mut s = Session::from_source(DOC, fonts());
    s.compile();
    let text = s.text("main.typ").unwrap().to_owned();
    let main = s.file_id("main.typ").unwrap();
    let glyphs = s.glyphs();
    let w = text.find("world").unwrap();
    let caret = glyphs.caret(main, w).expect("caret before 'world'");
    assert!(caret.exact);
    assert_eq!(caret.page, 0);
    // Stepping left from 'w' skips the `*` and lands after the space.
    assert_eq!(glyphs.step(main, w, false), Some(w - 2));
    // A click on the caret's position maps back to the same offset.
    let (file, offset) = glyphs
        .offset_at(0, caret.x + 0.1, (caret.top + caret.bottom) / 2.0)
        .unwrap();
    assert_eq!(file, main);
    assert_eq!(offset, w);
    // The second page's text is on page 1.
    let second = text.find("Second").unwrap();
    assert_eq!(glyphs.caret(main, second).unwrap().page, 1);
    // Selecting "world" gives one rectangle.
    assert_eq!(glyphs.selection(main, w..w + 5).len(), 1);
}

#[test]
fn glyph_index_is_rebuilt_after_edits() {
    let mut s = Session::from_source(DOC, fonts());
    s.compile();
    let main = s.file_id("main.typ").unwrap();
    let before = s.glyphs().stops().len();
    s.edit("main.typ", 0..0, "Intro words here.\n\n").unwrap();
    s.compile();
    let glyphs = s.glyphs();
    assert!(glyphs.stops().len() > before);
    let second = s.text("main.typ").unwrap().find("Second").unwrap();
    assert!(
        glyphs.caret(main, second).unwrap().exact,
        "offsets shifted correctly"
    );
}

#[test]
fn the_cursor_shows_at_its_character_once_laid_out() {
    let mut s = Session::from_source(DOC, fonts());
    s.compile();
    let text = s.text("main.typ").unwrap().to_owned();
    let hello = text.find("Hello").unwrap();
    // `jump_from_cursor` gives the start of the text: the same point anywhere in "Hello".
    let start = s.positions_for_cursor("main.typ", hello + 1);
    assert_eq!(start, s.positions_for_cursor("main.typ", hello + 4));
    // The glyph index moves right with the cursor, on the same line.
    let a = s
        .caret_for_cursor("main.typ", hello + 1)
        .expect("caret in Hello");
    let b = s
        .caret_for_cursor("main.typ", hello + 4)
        .expect("caret in Hello");
    assert!(a.exact && b.exact);
    assert!(b.x > a.x + 1.0, "{} then {}", a.x, b.x);
    assert_eq!((a.page, a.top, a.bottom), (b.page, b.top, b.bottom));
    // An edit not laid out yet: no caret from the stale index.
    s.edit("main.typ", 0..0, "x").unwrap();
    assert_eq!(s.caret_for_cursor("main.typ", hello + 2), None);
    s.compile();
    assert!(s.caret_for_cursor("main.typ", hello + 2).is_some());
}

#[test]
fn multi_file_projects_edit_and_jump_per_file() {
    let mut s = Session::from_source(
        "#set page(width: 10cm, height: auto)\n= Book\n#include \"chapter.typ\"\n",
        fonts(),
    );
    s.set_text("chapter.typ", "Chapter text here.\n").unwrap();
    s.set_file("data.csv", b"a,b\n1,2\n".to_vec()).unwrap();
    let report = s.compile();
    assert_eq!(report.errors, 0, "{:?}", s.diagnostics());
    assert_eq!(s.paths(), vec!["chapter.typ", "data.csv", "main.typ"]);
    let points = s.positions_for_cursor("chapter.typ", 3);
    let p = points.first().expect("chapter text is shown");
    match s.jump_from_click(p.page, p.x + 2.0, p.y - 3.0) {
        Some(Jump::Source { path, .. }) => assert_eq!(path, "chapter.typ"),
        other => panic!("unexpected {other:?}"),
    }
    s.edit("chapter.typ", 0..7, "Section").unwrap();
    assert_eq!(s.compile().errors, 0);
    assert!(s.text("chapter.typ").unwrap().starts_with("Section text"));
}

#[test]
fn packs_round_trip() {
    let mut s = Session::from_source(DOC, fonts());
    s.set_text("notes.md", "notes").unwrap();
    s.set_file("logo.bin", vec![0, 159, 146, 150]).unwrap();
    let bytes = s.to_pack().unwrap();
    let mut t = Session::from_pack(&bytes, fonts()).unwrap();
    assert_eq!(t.main_path(), "main.typ");
    assert_eq!(t.paths(), s.paths());
    assert_eq!(t.text("main.typ"), s.text("main.typ"));
    assert_eq!(t.text("notes.md"), Some("notes"));
    assert_eq!(t.compile().errors, 0);
    assert!(Session::from_pack(b"not a zip", fonts()).is_err());
}

fn font_file(family: &str) -> Vec<u8> {
    typst_assets::fonts()
        .find(|data| typst::text::FontInfo::iter(data).any(|info| info.family == family))
        .unwrap()
        .to_vec()
}

#[test]
fn supplying_a_missing_font_checks_the_faces_and_round_trips_the_layout() {
    let serif = font_file("Libertinus Serif");
    let mono = font_file("DejaVu Sans Mono");
    let fallback = FontOptions {
        files: vec![serif.clone()],
        ..Default::default()
    };
    let source =
        "#set text(font: \"DejaVu Sans Mono\")\nTitle\n#text(font: \"Adwaita Mono\")[Body]";
    let mut s = Session::from_source(source, fallback.clone());
    s.add_package(greet_package()).unwrap();
    s.edit("main.typ", source.len()..source.len(), "\nMy edits")
        .unwrap();
    assert_eq!(s.compile().warnings, 2, "{:?}", s.diagnostics());
    let before = s.pages()[0].image.clone();
    let family = "dejavu sans mono";
    assert!(s.add_missing_font(family, b"broken".to_vec()).is_err());
    let wrong = s.add_missing_font(family, serif).unwrap_err();
    assert!(wrong.to_string().contains(family));
    assert!(!s.is_dirty() && !s.has_local_fonts());

    s.add_missing_font("DejaVu Sans Mono", mono.clone())
        .unwrap();
    assert!(s.is_dirty() && s.has_local_fonts());
    assert!(s.add_missing_font(family, mono.clone()).is_err());
    assert_eq!(s.compile().pages_rendered, 1);
    assert_ne!(s.pages()[0].image, before);
    assert_eq!(s.diagnostics().len(), 1);
    assert_eq!(s.diagnostics()[0].missing_font(), Some("adwaita mono"));
    let bytes = s.to_pack().unwrap();
    let pack = typst_embed::ProjectPack::from_bytes(&bytes).unwrap();
    assert_eq!(pack.font_files(), &[mono]);
    let mut reopened = Session::from_pack(&bytes, fallback).unwrap();
    assert!(reopened.has_local_fonts() && reopened.has_local_packages());
    assert_eq!(
        reopened.text("main.typ").unwrap(),
        format!("{source}\nMy edits")
    );
    assert_eq!(reopened.compile().warnings, 1);
    assert_eq!(reopened.pages()[0].image, s.pages()[0].image);
}

#[test]
fn missing_glyphs_follow_the_layout_including_generated_symbols_and_cached_pages() {
    let source = "// 🧊\n#let unused = \"🎲\"\n#hide[🪩]\n\
        #box[#emoji.phone #emoji.email #emoji.globe.meridian] 📱\u{fe0f}\u{200d}\n\
        #pagebreak()\nSecond page 📱";
    let mut s = Session::from_source(source, fonts());
    for rendered in [2, 0] {
        let report = s.compile();
        assert_eq!(report.errors, 0, "{:?}", s.diagnostics());
        assert_eq!(report.pages_rendered, rendered);
        assert_eq!(report.warnings, 3, "{:?}", s.diagnostics());
        for (c, code) in [('📱', "U+1F4F1"), ('📧', "U+1F4E7"), ('🌐', "U+1F310")] {
            let d = s
                .diagnostics()
                .iter()
                .find(|d| d.missing_glyph == Some(c))
                .unwrap();
            assert!(d.message.contains(c) && d.message.contains(code));
            assert!(d.hints.iter().any(|hint| hint.contains("font")));
        }
    }
    s.set_text("main.typ", "Office e\u{301} #text(fallback: false)[☀]")
        .unwrap();
    s.compile();
    assert!(s.diagnostics().is_empty(), "{:?}", s.diagnostics());
}

#[test]
fn supplying_a_glyph_font_checks_coverage_and_keeps_it_in_the_pack() {
    let serif = font_file("Libertinus Serif");
    let options = FontOptions {
        files: vec![serif.clone()],
        ..Default::default()
    };
    let mut s = Session::from_source("Sunny ☀", options.clone());
    assert_eq!(s.compile().warnings, 1, "{:?}", s.diagnostics());
    assert_eq!(s.diagnostics()[0].missing_glyph, Some('☀'));
    let before = s.pages()[0].image.clone();
    assert!(s.add_glyph_font('☀', serif).is_err());
    assert!(!s.is_dirty() && !s.has_local_fonts());

    let mono = font_file("DejaVu Sans Mono");
    s.add_glyph_font('☀', mono.clone()).unwrap();
    assert!(s.add_glyph_font('☀', mono).is_err());
    assert_eq!(s.compile().warnings, 0);
    assert_ne!(s.pages()[0].image, before);
    let mut reopened = Session::from_pack(&s.to_pack().unwrap(), options).unwrap();
    assert_eq!(reopened.compile().warnings, 0);
    assert_eq!(reopened.pages()[0].image, s.pages()[0].image);
}

#[test]
fn the_driver_coalesces_edits_and_answers_queries() {
    futures_executor::block_on(async {
        let (driver, mut snapshots) = Driver::new(Session::from_source(DOC, fonts()));
        let first = snapshots.next().await.unwrap();
        assert_eq!(first.pages.len(), 2);
        assert!(!first.is_stale());

        // A burst of edits: at most one compilation per drained batch, and the last snapshot
        // reflects all of them.
        for i in 0..20 {
            driver
                .update(move |s| {
                    let len = s.text("main.typ").unwrap().len();
                    s.edit("main.typ", len..len, &format!("w{i} ")).unwrap();
                })
                .unwrap();
        }
        let mut last = snapshots.next().await.unwrap();
        while last.report.revision < first.report.revision + 20 {
            last = snapshots.next().await.unwrap();
        }
        // Intermediate attempts can be superseded, and a slow view sees only the latest.
        assert!(last.report.generation.number() < first.report.generation.number() + 20);
        let text = driver
            .read(|s| s.text("main.typ").unwrap().to_owned())
            .await
            .unwrap();
        let suffix: String = (0..20).map(|i| format!("w{i} ")).collect();
        assert_eq!(text, format!("{DOC}{suffix}"));
        let old = first.current_generation.unwrap();
        assert!(driver.query(old, |_| ()).await.is_none());
        let pdf = driver.pdf(last.current_generation.unwrap()).await;
        assert!(pdf.unwrap().unwrap().starts_with(b"%PDF"));
    });
}

/// An in-memory `@preview/greet:0.1.0`, as a package source would deliver it.
fn greet_package() -> typst_embed::PackageBundle {
    greet_version("0.1.0")
}

fn greet_version(version: &str) -> typst_embed::PackageBundle {
    let spec = format!("@preview/greet:{version}").parse().unwrap();
    typst_embed::PackageBundle::builder(spec)
        .file(
            "typst.toml",
            format!(
                "[package]\nname = \"greet\"\nversion = \"{version}\"\nentrypoint = \"lib.typ\"\n"
            ),
        )
        .file("lib.typ", "#let greet(name) = [Hello, #name!]\n")
        .build()
        .unwrap()
}

const IMPORTS_GREET: &str = "#import \"@preview/greet:0.1.0\": greet\n#greet[packages]\n";

// Hold the source until the subscriber has observed the in-flight state.
// The driver's latest-only subscription can otherwise skip it entirely.
type Reply = Option<typst_embed::PackageBundle>;

#[derive(Default)]
struct Pending(Mutex<Option<futures_channel::oneshot::Receiver<Reply>>>);

impl Pending {
    fn request(&self) -> futures_channel::oneshot::Sender<Reply> {
        let (send, receive) = futures_channel::oneshot::channel();
        *self.0.lock().unwrap() = Some(receive);
        send
    }
}

impl typst_embed::PackageSource for Pending {
    fn resolve<'a>(
        &'a self,
        spec: &'a typst_embed::PackageSpec,
    ) -> typst_embed::PackageResolveFuture<'a> {
        let receive = self.0.lock().unwrap().take().expect("unexpected request");
        Box::pin(async move {
            receive
                .await
                .unwrap()
                .ok_or_else(|| typst_embed::PackageResolveError::NotFound { spec: spec.clone() })
        })
    }
}

#[test]
fn imported_packages_are_fetched_and_saved_into_packs() {
    futures_executor::block_on(async {
        let source = Arc::new(Pending::default());
        let send = source.request();
        let session = Session::from_source(IMPORTS_GREET, fonts()).with_packages(source);
        let (driver, mut snapshots) = Driver::new(session);

        // While it is fetched, the import says so (not "not found") and the snapshot names it.
        let first = snapshots.next().await.unwrap();
        assert_eq!(&*first.fetching, ["@preview/greet:0.1.0".to_owned()]);
        assert!(
            first
                .diagnostics
                .iter()
                .any(|d| d.message.contains("downloading")),
            "{:?}",
            first.diagnostics
        );

        send.send(Some(greet_package())).unwrap();
        let last = snapshots.next().await.unwrap();
        assert!(last.fetching.is_empty());
        assert_eq!(last.report.errors, 0, "{:?}", last.diagnostics);
        assert_eq!(last.pages.len(), 1);

        // Saved packs carry the fetched package, so they open without a source.
        assert_eq!(driver.read(|s| s.has_local_packages()).await, Some(false));
        let pack = driver.read(|s| s.to_pack().unwrap()).await.unwrap();
        let mut reopened = Session::from_pack(&pack, fonts()).unwrap();
        assert_eq!(reopened.compile().errors, 0);
    });
}

#[test]
fn failed_imports_wait_for_an_explicit_retry_of_the_exact_pin() {
    futures_executor::block_on(async {
        let source = Arc::new(Pending::default());
        let send = source.request();
        let session = Session::from_source(IMPORTS_GREET, fonts()).with_packages(source.clone());
        let (driver, mut snapshots) = Driver::new(session);
        assert!(!snapshots.next().await.unwrap().fetching.is_empty());
        send.send(None).unwrap();
        let last = snapshots.next().await.unwrap();
        let error = last
            .diagnostics
            .iter()
            .find(|d| d.severity == Severity::Error)
            .unwrap();
        assert!(
            error.message.contains("package not found"),
            "{}",
            error.message
        );
        assert!(last.pages.is_empty() && !last.is_stale());
        let pin = greet_package().spec().clone();
        assert_eq!(&*last.missing_packages, std::slice::from_ref(&pin));
        assert!(last.can_retry_packages);

        // An edit compiles again, but the failed package is not asked for again.
        driver
            .update(|s| s.edit("main.typ", 0..0, "x").unwrap())
            .unwrap();
        let after = snapshots.next().await.unwrap();
        assert!(after.fetching.is_empty());
        assert!(
            after
                .diagnostics
                .iter()
                .any(|d| d.message.contains("package not found"))
        );
        assert_eq!(after.missing_packages, last.missing_packages);

        let send = source.request();
        driver.live().retry_package(pin.clone()).unwrap();
        let retry = snapshots.next().await.unwrap();
        assert_eq!(&*retry.fetching, ["@preview/greet:0.1.0"]);
        assert!(retry.missing_packages.is_empty());
        send.send(None).unwrap();
        let failed = snapshots.next().await.unwrap();
        assert_eq!(failed.missing_packages, last.missing_packages);
        assert!(failed.fetching.is_empty());

        // A cached failure must disappear when the import goes away, but the next
        // failure now has real pages to retain.
        driver
            .update(|s| s.set_file("main.typ", DOC).unwrap())
            .unwrap();
        let good = snapshots.next().await.unwrap();
        assert!(good.missing_packages.is_empty());
        driver
            .update(|s| s.set_file("main.typ", IMPORTS_GREET).unwrap())
            .unwrap();
        let stale = snapshots.next().await.unwrap();
        assert!(stale.is_stale());
        assert_eq!(stale.pages, good.pages);
        assert_eq!(stale.missing_packages, last.missing_packages);

        let mut donor = Session::from_source("Unrelated", fonts());
        donor.add_package(greet_package()).unwrap();
        let pack = donor.to_pack().unwrap();
        assert_eq!(driver.read(|s| s.has_local_packages()).await, Some(false));
        driver
            .recover(move |s| s.add_package_from_pack(&pin, &pack))
            .await
            .unwrap()
            .unwrap();
        let installed = driver
            .read(|s| s.has_local_packages() && s.text("main.typ") == Some(IMPORTS_GREET))
            .await;
        assert_eq!(installed, Some(true));
        let recovered = snapshots.next().await.unwrap();
        assert_eq!(recovered.report.errors, 0);
        assert!(recovered.missing_packages.is_empty() && recovered.fetching.is_empty());
    });
}

#[test]
fn supplying_a_package_takes_only_the_exact_bundle_and_preserves_the_project() {
    let font = typst_assets::fonts().next().unwrap().to_vec();
    let project = typst_embed::Project::builder("report.typ")
        .file("report.typ", IMPORTS_GREET)
        .file("logo.bin", [0, 255])
        .build()
        .unwrap();
    let original = typst_embed::ProjectPack::builder(project)
        .package_bundle(greet_version("0.0.1"))
        .font_file(font.clone())
        .build()
        .unwrap()
        .to_bytes()
        .unwrap();
    let mut s = Session::from_pack(&original, fonts()).unwrap();
    s.edit("report.typ", 0..0, "My edits\n").unwrap();
    assert_eq!(s.compile().errors, 1);
    let pin = greet_package().spec().clone();
    let mut donor = Session::from_source("Other document", fonts());
    donor.set_file("logo.bin", vec![42]).unwrap();
    donor.add_package(greet_version("0.2.0")).unwrap();
    assert!(s.add_package_from_pack(&pin, b"broken").is_err());
    let wrong = s
        .add_package_from_pack(&pin, &donor.to_pack().unwrap())
        .unwrap_err();
    assert!(wrong.to_string().contains("@preview/greet:0.1.0"));
    assert!(!s.is_dirty());
    donor.add_package(greet_package()).unwrap();
    s.add_package_from_pack(&pin, &donor.to_pack().unwrap())
        .unwrap();
    assert_eq!(s.compile().errors, 0, "{:?}", s.diagnostics());
    assert!(s.missing_packages().is_empty());
    let bytes = s.to_pack().unwrap();
    let pack = typst_embed::ProjectPack::from_bytes(&bytes).unwrap();
    assert_eq!(pack.project().file_bytes("logo.bin"), Some(&[0, 255][..]));
    assert_eq!(pack.font_files(), &[font]);
    assert_eq!(pack.package_bundles().len(), 2);
    for expected in [greet_version("0.0.1"), greet_package()] {
        let bundle = pack
            .package_bundles()
            .iter()
            .find(|p| p.spec() == expected.spec())
            .unwrap();
        for (path, data) in expected.files() {
            assert_eq!(bundle.file_bytes(path), Some(data));
        }
    }
    let mut reopened = Session::from_pack(&bytes, fonts()).unwrap();
    assert_eq!(reopened.main_path(), "report.typ");
    assert_eq!(
        reopened.text("report.typ").unwrap(),
        format!("My edits\n{IMPORTS_GREET}")
    );
    assert_eq!(reopened.compile().errors, 0);
}

#[test]
fn without_a_package_source_imports_are_not_found() {
    let mut s = Session::from_source(IMPORTS_GREET, fonts());
    assert_eq!(s.compile().errors, 1);
    assert!(
        s.diagnostics()[0].message.contains("package not found"),
        "{}",
        s.diagnostics()[0].message
    );
    assert_eq!(&*s.missing_packages(), &[greet_package().spec().clone()]);
}

/// Fetches `@preview/example` from Typst Universe into Typst's package cache:
/// `cargo test -p typst-editor-engine --features universe-packages -- --ignored`.
#[cfg(feature = "universe-packages")]
#[test]
#[ignore = "downloads from Typst Universe"]
fn universe_packages_are_downloaded() {
    futures_executor::block_on(async {
        let doc = "#import \"@preview/example:0.1.0\": add\n#add(1, 2)\n";
        let session = Session::from_source(doc, fonts())
            .with_packages(typst_editor_engine::universe_packages());
        let (_driver, mut snapshots) = Driver::new(session);
        let mut last = snapshots.next().await.unwrap();
        while !last.fetching.is_empty() {
            last = snapshots.next().await.unwrap();
        }
        assert_eq!(last.report.errors, 0, "{:?}", last.diagnostics);
    });
}

// --- A render environment -------------------------------------------------------------------

/// An environment with Typst's fonts, `sys.inputs.name`, a fixed date and `greet`.
fn environment(name: &str) -> typst_embed::RenderEnvironment {
    typst_embed::RenderEnvironment::builder()
        .font_set(typst_embed::FontSet::from_font_files(
            typst_assets::fonts().map(|f| f.to_vec()),
        ))
        .render_date(typst_embed::RenderDate::from_ymd(2026, 12, 6).unwrap())
        .input("name", name)
        .package_bundle(greet_package())
        .build()
        .unwrap()
}

const USES_THE_ENVIRONMENT: &str = "#import \"@preview/greet:0.1.0\": greet\n\
    #assert.eq(datetime.today(), datetime(year: 2026, month: 12, day: 6))\n\
    #set text(font: \"Libertinus Serif\")\n\
    #greet(sys.inputs.name)\n";

#[test]
fn an_environment_gives_inputs_date_fonts_and_packages() {
    let mut s = Session::from_source(USES_THE_ENVIRONMENT, FontOptions::default())
        .with_environment(&environment("Ada"))
        .unwrap();
    let report = s.compile();
    assert_eq!(report.errors, 0, "{:?}", s.diagnostics());
    assert!(
        s.diagnostics().is_empty(),
        "no font fallback: {:?}",
        s.diagnostics()
    );
    assert_eq!(s.pages().len(), 1);
    assert!(s.font_families().iter().any(|f| f == "Libertinus Serif"));
    // Neither the package's literal text nor the generated input is editable.
    assert!(s.glyphs().stops().is_empty());
    let saved = typst_embed::ProjectPack::from_bytes(s.to_pack().unwrap()).unwrap();
    assert!(saved.package_bundles().is_empty() && saved.font_files().is_empty());
}

#[test]
fn supplying_a_font_preserves_the_render_environment() {
    let env = environment("Ada")
        .to_builder()
        .font_set(typst_embed::FontSet::from_font_files([font_file(
            "DejaVu Sans Mono",
        )]))
        .build()
        .unwrap();
    let mut s = Session::from_source(USES_THE_ENVIRONMENT, fonts())
        .with_environment(&env)
        .unwrap();
    assert_eq!(s.compile().warnings, 1);
    s.add_missing_font("Libertinus Serif", font_file("Libertinus Serif"))
        .unwrap();
    s.compile();
    assert!(s.diagnostics().is_empty(), "{:?}", s.diagnostics());
    assert_eq!(s.font_families(), ["DejaVu Sans Mono", "Libertinus Serif"]);
    s.set_environment(&env).unwrap();
    s.compile();
    assert!(s.diagnostics().is_empty(), "{:?}", s.diagnostics());
}

#[test]
fn a_new_environment_applies_to_the_next_compilation() {
    let mut s = Session::from_source(
        "#assert.eq(sys.inputs.name, \"Bo\")",
        FontOptions::default(),
    )
    .with_environment(&environment("Ada"))
    .unwrap();
    assert_eq!(s.compile().errors, 1, "the assertion fails with Ada");
    s.set_environment(&environment("Bo")).unwrap();
    assert!(s.is_dirty());
    assert_eq!(s.compile().errors, 0, "{:?}", s.diagnostics());
}

#[test]
fn edits_stay_incremental_with_an_environment() {
    let mut s = Session::from_source(DOC, FontOptions::default())
        .with_environment(&environment("Ada"))
        .unwrap();
    s.compile();
    let first = s.pages()[0].clone();
    let at = s.text("main.typ").unwrap().find("Second").unwrap();
    s.edit("main.typ", at..at, "The ").unwrap();
    let report = s.compile();
    assert_eq!(report.pages_rendered, 1);
    assert_eq!(s.pages()[0], first, "page 1 reused as-is");
}
