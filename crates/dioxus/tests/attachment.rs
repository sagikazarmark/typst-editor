use diotypst::{FontSet, Project, RenderEnvironment};
use dioxus::prelude::*;
use std::{cell::OnceCell, rc::Rc, time::Duration};
use typst_editor_dioxus::{
    Command, Editor, Mode, Session as Standalone,
    typst_session::{Driver, Session},
    use_editor,
};

fn project(text: &str) -> Driver {
    let project = Project::builder("book.typ")
        .file("book.typ", "#include \"chapter.typ\"")
        .file("chapter.typ", text)
        .build()
        .unwrap();
    driver(project)
}

fn driver(project: Project) -> Driver {
    let env = RenderEnvironment::builder()
        .font_set(FontSet::from_font_files([include_bytes!(
            "../assets/fonts/LibertinusSerif-Regular.otf"
        )
        .to_vec()]))
        .build()
        .unwrap();
    Driver::new(Session::new(env.world(project).unwrap()))
}

#[tokio::test]
async fn extensionless_main_is_loaded_before_either_editor_can_replace_it() {
    let project = Project::from_source_file("report", "Test body.").unwrap();
    let owner = driver(project.clone());
    let handle = Rc::new(OnceCell::new());
    let mut dom = VirtualDom::new_with_props(panel, (owner.clone(), handle.clone()));
    dom.rebuild_in_place();
    let editor = *handle.get().unwrap();
    drive(&mut dom, || editor.state().is_some()).await;
    assert_eq!(editor.text(), "Test body.");
    editor.set_text("Change.".into());
    let read = |world: &typst_editor_dioxus::engine::EditorWorld| {
        world.project().file_bytes("report").unwrap().to_vec()
    };
    assert_eq!(owner.read(read).await.unwrap(), b"Change.");
    owner
        .update(|s| s.set_file("report", vec![0xff]).unwrap())
        .unwrap();
    drive(&mut dom, || !editor.is_open()).await;
    assert!(editor.message().unwrap().contains("report"));
    owner
        .update(|s| s.set_file("report", "Restored").unwrap())
        .unwrap();
    drive(&mut dom, || editor.is_open()).await;
    assert_eq!(editor.text(), "Restored");
    assert!(editor.message().is_none());
    editor.open(typst_editor_dioxus::Session::from_project(project, Default::default()).unwrap());
    assert_eq!(editor.text(), "Test body.");
    editor.set_text("Change.".into());
    assert_eq!(editor.live().unwrap().read(read).await.unwrap(), b"Change.");
}

#[tokio::test]
async fn attached_image_upload_requires_a_persistent_owner() {
    let owner = driver(Project::from_source_file("doc/report", "Hello").unwrap());
    let handle = Rc::new(OnceCell::new());
    let mut dom = VirtualDom::new_with_props(panel, (owner.clone(), handle.clone()));
    dom.rebuild_in_place();
    let editor = *handle.get().unwrap();
    drive(&mut dom, || editor.is_open()).await;
    let upload = || editor.insert_image("review.svg", b"<svg/>".to_vec(), true);
    assert!(upload().is_err());
    editor.attach_with_image_upload(owner.clone(), |_, _| Err("No space".into()));
    editor.attach(owner.clone());
    assert_eq!(upload().unwrap_err(), "No space");
    for path in [
        "",
        "/absolute.png",
        "../bad",
        "a//b",
        "doc/report",
        "doc",
        "C:/bad",
        "file.typk",
    ] {
        editor.attach_with_image_upload(owner.clone(), move |_, _| Ok(path.into()));
        assert!(upload().is_err(), "{path}");
    }
    assert_eq!(editor.text(), "Hello");
    assert_eq!(owner.state().requested, 0);

    let saved = Rc::new(OnceCell::new());
    let files = saved.clone();
    editor.attach_with_image_upload(owner.clone(), move |name, bytes| {
        assert_eq!(
            editor.text(),
            "Hello",
            "store before inserting the reference"
        );
        assert_eq!(name, "review.svg");
        files.set(bytes).unwrap();
        Ok("assets/renamed.svg".into())
    });
    dom.in_scope(ScopeId::ROOT, || upload().unwrap());
    assert_eq!(saved.get().unwrap(), b"<svg/>");
    assert!(
        editor
            .text()
            .contains("image(\"/assets/renamed.svg\", width: 80%)")
    );
    assert_eq!(
        owner.state().requested,
        1,
        "only the reference, not a second file write"
    );
    editor.attach(project("Other"));
    drive(&mut dom, || editor.is_open()).await;
    assert!(
        upload().is_err(),
        "do not reuse the previous project's hook"
    );
    // The host can shut down after storing the file, before admission of
    // the reference. Never report that as a successful insertion.
    let live = editor.live().unwrap();
    editor.attach_with_image_upload(live.clone(), move |_, _| {
        live.shutdown();
        Ok("saved.svg".into())
    });
    let before = editor.save_point();
    dom.in_scope(ScopeId::ROOT, || {
        assert!(upload().unwrap_err().contains("Stored saved.svg"));
    });
    assert_eq!(editor.save_point(), before);
    assert_eq!(editor.text(), "#include \"chapter.typ\"");
}

fn panel((live, handle): (Driver, Rc<OnceCell<Editor>>)) -> Element {
    let editor = use_editor();
    use_hook(|| editor.attach(live));
    handle.get_or_init(|| editor);
    let _ = (
        editor.state(),
        editor.caret(),
        editor.is_open(),
        editor.message(),
    );
    rsx! {}
}

#[tokio::test]
async fn early_closed_and_detached_edits_do_not_advance_the_buffer() {
    let owner = project("Hello");
    let handle = Rc::new(OnceCell::new());
    let mut dom = VirtualDom::new_with_props(panel, (owner.clone(), handle.clone()));
    dom.rebuild_in_place();
    let editor = *handle.get().unwrap();
    assert!(!editor.is_open());
    editor.set_text("Early".into());
    assert_eq!(editor.text(), "");
    assert_eq!(owner.state().requested, 0);
    drive(&mut dom, || editor.is_open()).await;
    let opened = editor.save_point();
    let original = editor.text();
    owner.shutdown();
    // The shutdown notification hasn't reached the UI yet.
    editor.set_text("Rejected".into());
    assert!(editor.message().is_some());
    assert_eq!(editor.text(), original);
    assert_eq!(editor.save_point(), opened);
    assert_eq!(editor.revision(), 0);
    editor.detach();
    editor.command(Command::insert("late"));
    assert!(!editor.is_open());
    assert_eq!(editor.text(), "");
    assert!(!editor.save_point().same_session(&opened));
    assert_eq!(editor.revision(), 0);
}

#[tokio::test]
async fn a_queued_edit_of_a_removed_file_reports_failure_and_recovers_the_entrypoint() {
    let owner = project("Hello");
    let handle = Rc::new(OnceCell::new());
    let mut dom = VirtualDom::new_with_props(panel, (owner.clone(), handle.clone()));
    dom.rebuild_in_place();
    let editor = *handle.get().unwrap();
    drive(&mut dom, || editor.is_open()).await;
    dom.in_scope(ScopeId::ROOT, || {
        spawn(editor.reveal("chapter.typ".into(), 0));
    });
    drive(&mut dom, || editor.open_path() == "chapter.typ").await;
    owner
        .update(|s| assert!(s.remove_file("chapter.typ").unwrap()))
        .unwrap();
    editor.set_text("No longer editable".into());
    drive(&mut dom, || editor.message().is_some()).await;
    assert!(editor.message().unwrap().contains("chapter.typ"));
    assert_eq!(editor.open_path(), "book.typ");
    assert_eq!(editor.text(), "#include \"chapter.typ\"");
    assert!(!editor.paths().contains(&"chapter.typ".to_owned()));
    assert_eq!(owner.state().requested, 2);
    dom.in_scope(ScopeId::ROOT, || editor.command(Command::Undo));
    assert_eq!(editor.revision(), 1, "fresh history on file switch");
}

#[tokio::test]
async fn late_reads_and_worker_failures_cannot_cross_a_rebind_to_the_same_driver() {
    let owner = project("Hello");
    let handle = Rc::new(OnceCell::new());
    let mut dom = VirtualDom::new_with_props(panel, (owner.clone(), handle.clone()));
    dom.rebuild_in_place();
    let editor = *handle.get().unwrap();
    drive(&mut dom, || editor.is_open()).await;
    let original = editor.save_point();
    // Hold the worker ahead of both the file lookup and an edit that will
    // fail. A -> B -> A cannot be detected by comparing driver handles.
    let (release, wait) = std::sync::mpsc::channel();
    owner
        .update(move |s| {
            wait.recv_timeout(Duration::from_secs(10)).unwrap();
            s.set_file("book.typ", vec![0xff]).unwrap();
        })
        .unwrap();
    let mut lookup = std::pin::pin!(editor.reveal("chapter.typ".into(), 0));
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    assert!(lookup.as_mut().poll(&mut cx).is_pending());
    editor.set_text("Obsolete".into());
    owner
        .update(|s| s.set_file("book.typ", "Restored").unwrap())
        .unwrap();
    editor.attach(project("Other"));
    editor.attach(owner.clone());
    release.send(()).unwrap();
    drive(&mut dom, || {
        editor.text() == "Restored" && editor.snapshot().is_some()
    })
    .await;
    lookup.await;
    assert_eq!(editor.open_path(), "book.typ");
    assert_eq!(editor.text(), "Restored");
    assert!(editor.message().is_none());
    assert!(!editor.save_point().same_session(&original));
}

#[tokio::test]
async fn uploads_are_bound_to_the_original_project_and_selection() {
    let owner = project("Hello");
    let handle = Rc::new(OnceCell::new());
    let mut dom = VirtualDom::new_with_props(panel, (owner.clone(), handle.clone()));
    dom.rebuild_in_place();
    let editor = *handle.get().unwrap();
    drive(&mut dom, || editor.is_open()).await;
    editor.attach_with_image_upload(owner.clone(), move |_, _| {
        editor.set_text("Changed while storing".into());
        Ok("new.png".into())
    });
    assert!(editor.insert_image("a.png", vec![], false).is_err());
    assert_eq!(editor.text(), "Changed while storing");
    editor.attach_with_image_upload(owner.clone(), move |_, _| {
        editor.open(Standalone::from_source("Replacement", Default::default()));
        Ok("other.png".into())
    });
    assert!(editor.insert_image("b.png", vec![], false).is_err());
    assert_eq!(editor.text(), "Replacement");
    assert_eq!(editor.live().unwrap().state().requested, 0);
    let opened = editor.save_point();
    for bad in [
        "",
        ".",
        "..",
        "a/b",
        "a\\b",
        "../danger",
        "bad\0.png",
        "x.typk",
    ] {
        assert!(editor.add_file(bad, vec![]).is_err(), "{bad:?}");
    }
    assert_eq!(editor.save_point(), opened);
    assert_eq!(
        editor.add_file("logo.png", vec![1]).unwrap(),
        "images/logo.png"
    );
    assert_eq!(
        editor.add_file("logo.png", vec![2]).unwrap(),
        "images/logo-2.png"
    );
    let live = editor.live().unwrap();
    live.read(|world| {
        assert_eq!(
            world.project().file_bytes("images/logo.png"),
            Some(&[1][..])
        );
        assert_eq!(
            world.project().file_bytes("images/logo-2.png"),
            Some(&[2][..])
        );
    })
    .await
    .unwrap();
    let saved = editor.save_point();
    assert!(saved.same_session(&opened));
    assert_ne!(saved, opened);
    live.shutdown();
    assert!(editor.add_file("closed", vec![]).is_err());
    assert_eq!(editor.save_point(), saved);
    assert_eq!(editor.paths().len(), 3);
}

#[test]
fn standalone_image_reference_is_undoable_but_storage_is_not() {
    VirtualDom::new(|| {
        let editor = use_editor();
        editor.open(Standalone::from_source("Draft", Default::default()));
        let before = editor.save_point();
        editor.insert_image("logo.png", vec![1], false).unwrap();
        assert!(editor.text().contains("#image(\"images/logo.png\")"));
        editor.command(Command::Undo);
        assert_eq!(editor.text(), "Draft");
        assert!(editor.paths().contains(&"images/logo.png".into()));
        assert_ne!(before, editor.save_point());
        rsx! {}
    })
    .rebuild_in_place();
}

#[tokio::test]
async fn diagnostic_navigation_requires_the_displayed_settled_attempt_even_without_pages() {
    let owner = project("é #oops()");
    let handle = Rc::new(OnceCell::new());
    let mut dom = VirtualDom::new_with_props(panel, (owner.clone(), handle.clone()));
    dom.rebuild_in_place();
    let editor = *handle.get().unwrap();
    drive(&mut dom, || editor.snapshot().is_some()).await;
    let first = editor.snapshot().unwrap();
    let token = first.report.generation;
    assert!(first.report.errors > 0 && first.pages.is_empty());
    assert!(first.current_generation.is_none());
    let diag = first
        .diagnostics
        .iter()
        .find(|d| d.path.as_deref() == Some("chapter.typ"))
        .unwrap();
    let byte = diag.range.clone().unwrap().start;
    let chapter = || "chapter.typ".to_string();
    assert!(!editor.reveal_at(token, chapter(), byte).await);
    assert!(!editor.reveal_diagnostic(token, chapter(), 1).await);
    assert_eq!(editor.open_path(), "book.typ");
    dom.in_scope(ScopeId::ROOT, || {
        editor.set_mode(Mode::Source);
        spawn(async move {
            assert!(editor.reveal_diagnostic(token, chapter(), byte).await);
        });
    });
    drive(&mut dom, || editor.caret().is_some()).await;
    assert_eq!(editor.caret().unwrap().byte, byte);
    assert_eq!(owner.state().requested, 0);
    owner
        .update(|s| s.set_file("chapter.typ", "#other()").unwrap())
        .unwrap();
    // Pending, or already superseded on the worker but not the UI.
    assert!(!editor.reveal_diagnostic(token, "book.typ".into(), 0).await);
    drive(&mut dom, || editor.text() == "#other()").await;
    let next = editor.snapshot().unwrap().report.generation;
    assert_ne!(next, token);
    assert!(!editor.reveal_diagnostic(token, chapter(), 0).await);
    owner.shutdown();
    assert!(!editor.reveal_diagnostic(next, chapter(), 0).await);
    editor.attach(project("#other()"));
    drive(&mut dom, || editor.snapshot().is_some()).await;
    assert!(!editor.reveal_diagnostic(next, chapter(), 0).await);
    assert_eq!(editor.open_path(), "book.typ");
}

async fn drive(dom: &mut VirtualDom, done: impl Fn() -> bool) {
    tokio::time::timeout(Duration::from_secs(10), async {
        while !done() {
            dom.wait_for_work().await;
            dom.render_immediate(&mut dioxus::core::NoOpMutations);
        }
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn attached_marker_uses_raw_bytes_for_both_glyphs_and_ide_fallback() {
    let text = "\u{feff}#upper[ß]\r\n#pagebreak()\r\nSecond";
    let owner = project(text);
    let handle = Rc::new(OnceCell::new());
    let mut dom = VirtualDom::new_with_props(panel, (owner.clone(), handle.clone()));
    dom.rebuild_in_place();
    let editor = *handle.get().unwrap();
    let current = || editor.state().and_then(|s| s.current_generation());
    drive(&mut dom, || current().is_some()).await;
    let token = current().unwrap();
    let at = text.find('ß').unwrap();
    let baseline = owner
        .query(token, move |layout| {
            assert!(layout.caret_for_cursor("chapter.typ", at).is_none());
            layout.positions_for_cursor("chapter.typ", at)[0]
        })
        .await
        .unwrap();
    let marker = editor
        .caret_at(token, "chapter.typ".into(), at)
        .await
        .unwrap();
    assert_eq!(
        (marker.page, marker.x, marker.top, marker.bottom),
        (0, baseline.x, baseline.y - 9.0, baseline.y + 2.5)
    );
    assert!(
        editor
            .caret_at(token, "chapter.typ".into(), at + 1)
            .await
            .is_none()
    );
    assert_eq!(
        editor
            .caret_at(token, "chapter.typ".into(), text.len())
            .await
            .unwrap()
            .page,
        1
    );
    assert_eq!(owner.state().requested, 0);
    assert!(editor.driver().is_none());
}

#[tokio::test]
async fn included_source_tracks_host_publications_and_rejects_replaced_layouts() {
    let owner = project("Héllo world");
    let handle = Rc::new(OnceCell::new());
    let mut dom = VirtualDom::new_with_props(panel, (owner.clone(), handle.clone()));
    dom.rebuild_in_place();
    let editor = *handle.get().unwrap();
    let current = || editor.state().and_then(|s| s.current_generation());
    drive(&mut dom, || current().is_some()).await;
    assert_eq!(editor.open_path(), "book.typ");
    let first = current().unwrap();
    let chapter = || "chapter.typ".to_owned();
    let at = editor.caret_at(first, chapter(), 3).await.unwrap();
    assert!(editor.caret_at(first, chapter(), 2).await.is_none());
    assert!(!editor.reveal_at(first, chapter(), 2).await);
    assert_eq!(editor.open_path(), "book.typ");
    dom.in_scope(ScopeId::ROOT, || {
        spawn(async move {
            assert!(editor.reveal_at(first, "chapter.typ".into(), 3).await);
        });
    });
    drive(&mut dom, || editor.caret().is_some()).await;
    assert_eq!(editor.open_path(), chapter());
    assert_eq!(editor.caret().unwrap().byte, 3);

    // Queue typing before the external prefix can reach the UI.
    owner
        .update(|s| s.edit("chapter.typ", 0..0, "// 🌍\n").unwrap())
        .unwrap();
    editor.set_text("Héllo world!".into());
    editor.set_text("Héllo world!!".into());
    assert!(!editor.reveal_at(first, "book.typ".into(), 0).await);
    drive(&mut dom, || {
        current().is_some_and(|g| g != first) && editor.text() == "// 🌍\nHéllo world!!"
    })
    .await;
    assert_eq!(owner.state().requested, 3);
    assert_eq!(editor.revision(), 2);
    assert_eq!(
        editor
            .caret_at(current().unwrap(), chapter(), "// 🌍\nHé".len())
            .await,
        Some(at)
    );

    let previous = current().unwrap();
    owner
        .update(|s| s.set_file("chapter.typ", "#oops()").unwrap())
        .unwrap();
    drive(&mut dom, || editor.text() == "#oops()").await;
    assert!(editor.snapshot().unwrap().is_stale());
    assert!(editor.caret_at(previous, chapter(), 3).await.is_none());
    let replacement = project("Different");
    editor.attach(replacement.clone());
    drive(&mut dom, || current().is_some()).await;
    assert_eq!(current(), replacement.state().current_generation());
    assert!(!editor.reveal_at(first, chapter(), 3).await);
    owner.shutdown();
    replacement.shutdown();
    drive(&mut dom, || !editor.is_open()).await;
    assert!(current().is_none());
}
