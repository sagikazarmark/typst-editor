//! Save policy for imported projects with exact external dependencies.

use std::sync::Arc;
use typst_editor_engine::{Driver, FontOptions, Session};
use typst_embed::{MemoryPackages, PackageBundle, Project, ProjectPack, ProjectPackMetadata};

#[test]
fn entrypoint_is_source_even_without_a_known_extension() {
    for path in ["report", "doc/report.custom"] {
        let project = Project::from_source_file(path, "Test body.").unwrap();
        let bytes = ProjectPack::builder(project)
            .build()
            .unwrap()
            .to_bytes()
            .unwrap();
        let mut s = Session::from_pack(&bytes, FontOptions::default()).unwrap();
        assert_eq!(s.text(path), Some("Test body."));
        s.edit(path, 0..10, "Change.").unwrap();
        assert!(s.set_file(path, vec![0xff]).is_err());
        let saved = ProjectPack::from_bytes(s.to_pack().unwrap()).unwrap();
        assert_eq!(saved.project().file_bytes(path).unwrap(), b"Change.");
    }
    let mut invalid = Project::from_source("body");
    invalid.set_file("main.typ", vec![0xff, b'A']).unwrap();
    assert!(matches!(
        Session::from_project(invalid.clone(), FontOptions::default()),
        Err(typst_editor_engine::SessionError::NotText(_))
    ));
    let bytes = ProjectPack::builder(invalid)
        .build()
        .unwrap()
        .to_bytes()
        .unwrap();
    assert!(matches!(
        Session::from_pack(&bytes, FontOptions::default()),
        Err(typst_editor_engine::SessionError::NotText(_))
    ));
}

#[test]
fn each_container_is_required_even_with_a_present_family_and_a_pending_package() {
    let first = typst_assets::fonts().next().unwrap();
    let family = typst::text::FontInfo::iter(first).next().unwrap().family;
    let mut second = first.to_vec();
    second.push(0);
    let pack = ProjectPack::builder(Project::from_source("Hello"))
        .external_package_bundle(bundle("unused", "Hello"))
        .font_file(first)
        .external_font_file(second.clone())
        .build()
        .unwrap();
    let bytes = pack.to_bytes().unwrap();
    let mut s = Session::from_pack(&bytes, FontOptions::default()).unwrap();
    s.compile();
    assert!(s.font_families().contains(&family));
    assert!(s.document().is_none());
    assert!(s.pdf().is_err());
    assert!(s.add_missing_font(&family, first.to_vec()).is_err());
    s.add_missing_font(&family, second).unwrap();
    assert!(s.document().is_none());
    s.compile();
    assert!(s.document().is_some());
    assert!(s.pdf().is_ok());
    assert_eq!(s.to_pack().unwrap(), bytes);
}

#[test]
fn recovery_uses_the_trusted_host_and_requires_the_entire_layout_font_set() {
    use typst_embed::{FontSet, RenderEnvironment};
    let mut fonts = typst_assets::fonts();
    let [a, b, extra] = std::array::from_fn(|_| fonts.next().unwrap());
    let bytes = ProjectPack::builder(Project::from_source("Draft"))
        .external_font_file(a)
        .external_font_file(b)
        .build()
        .unwrap()
        .to_bytes()
        .unwrap();
    let s = Session::from_pack(
        &bytes,
        FontOptions {
            files: vec![a.to_vec()],
            ..Default::default()
        },
    )
    .unwrap();
    let host = |files| {
        RenderEnvironment::builder()
            .font_set(FontSet::from_font_files(files))
            .build()
            .unwrap()
    };
    futures_executor::block_on(async {
        let (driver, mut updates) = Driver::new(s);
        let view = updates.next().await.unwrap();
        let first = view.current_generation.unwrap();
        let state = driver.live().state();
        let raw = typst_editor_engine::Snapshot::from_state(&state, Some(&driver)).unwrap();
        assert_eq!(view.diagnostics, raw.diagnostics);
        assert!(raw.diagnostics.iter().any(|d| d.missing_font().is_some()));
        assert_eq!(raw.current_generation, Some(first));
        assert_eq!(raw.pages.len(), view.pages.len());
        // Even a raw exact set cannot clear the outstanding upload action.
        driver
            .update(move |s| s.replace_environment(host(vec![a, b])))
            .unwrap();
        assert!(driver.pdf(first).await.is_none());
        let raw = updates.next().await.unwrap().current_generation.unwrap();
        assert!(driver.pdf(raw).await.unwrap().is_err());

        // Raw changes must not displace the trusted host's first container.
        driver
            .update(move |s| s.replace_environment(host(vec![extra])))
            .unwrap();
        updates.next().await.unwrap();
        let family = typst::text::FontInfo::iter(b).next().unwrap().family;
        driver
            .recover(move |r| r.add_missing_font(&family, b.to_vec()))
            .await
            .unwrap()
            .unwrap();
        let recovered = updates.next().await.unwrap().current_generation.unwrap();
        assert!(driver.pdf(recovered).await.unwrap().is_ok());
        assert_eq!(driver.read(|i| i.to_pack().unwrap()).await.unwrap(), bytes);

        // Matching every pin at the old slot indices is insufficient.
        for (files, allowed) in [
            (vec![a, b, extra], false),
            (vec![b, a], false),
            (vec![a, b], true),
        ] {
            driver
                .update(move |s| s.replace_environment(host(files)))
                .unwrap();
            let token = updates.next().await.unwrap().current_generation.unwrap();
            assert_eq!(
                driver.pdf(token).await.map(|pdf| pdf.is_ok()),
                Some(allowed)
            );
        }
    });
}

#[test]
fn a_same_family_substitute_never_authorizes_export() {
    use typst::World;
    use typst_embed::{FontSet, RenderEnvironment};
    let family = "Libertinus Serif";
    let stock = typst_assets::fonts()
        .find(|file| {
            typst::text::FontInfo::iter(file)
                .any(|face| face.family == family && face.variant == Default::default())
        })
        .unwrap()
        .to_vec();
    let mut exact = stock.clone();
    exact.push(0);
    let source = "#set text(font: \"Libertinus Serif\")\nHello";
    let pack = ProjectPack::builder(Project::from_source(source))
        .external_font_file(exact.clone())
        .build()
        .unwrap();
    let bytes = pack.to_bytes().unwrap();
    let mut s = Session::from_pack(
        &bytes,
        FontOptions {
            files: vec![stock.clone()],
            ..Default::default()
        },
    )
    .unwrap();
    s.compile();
    assert!(s.pdf().is_err());
    assert!(
        s.diagnostics()
            .iter()
            .any(|d| d.message.contains("external font"))
    );
    assert_eq!(s.to_pack().unwrap(), bytes);
    s.edit("main.typ", source.len()..source.len(), "!").unwrap();
    let saved = ProjectPack::from_bytes(s.to_pack().unwrap()).unwrap();
    assert_eq!(
        saved.external_font_requirements(),
        pack.external_font_requirements()
    );
    let host = |files| {
        RenderEnvironment::builder()
            .font_set(FontSet::from_font_files(files))
            .build()
            .unwrap()
    };
    s.set_environment(&host(vec![stock.clone(), exact.clone()]))
        .unwrap();
    s.compile();
    let selected = s
        .world()
        .book()
        .select("libertinus serif", Default::default())
        .unwrap();
    assert_eq!(&s.world().font(selected).unwrap().data()[..], exact);
    assert!(s.pdf().unwrap().starts_with(b"%PDF"));
    s.set_environment(&host(vec![stock.clone()])).unwrap();
    s.compile();
    assert!(s.pdf().is_err());
    assert!(s.add_missing_font(family, stock.clone()).is_err());
    futures_executor::block_on(async {
        let (driver, mut updates) = Driver::new(s);
        let token = updates.next().await.unwrap().current_generation.unwrap();
        assert!(driver.pdf(token).await.unwrap().is_err());
        driver
            .recover(move |r| r.add_missing_font(family, exact))
            .await
            .unwrap()
            .unwrap();
        let token = updates.next().await.unwrap().current_generation.unwrap();
        assert!(driver.pdf(token).await.unwrap().is_ok());
        assert_eq!(
            driver.read(|s| s.to_pack().unwrap()).await.unwrap(),
            saved.to_bytes().unwrap()
        );
        // Even direct changes on the shared handle must not authorize the wrong layout.
        driver
            .update(move |s| s.replace_environment(host(vec![stock])))
            .unwrap();
        let token = updates.next().await.unwrap().current_generation.unwrap();
        assert!(driver.pdf(token).await.unwrap().is_err());
    });
}

fn bundle(name: &str, value: &str) -> PackageBundle {
    PackageBundle::builder(format!("@preview/{name}:1.0.0").parse().unwrap())
        .file(
            "typst.toml",
            format!("[package]\nname = \"{name}\"\nversion = \"1.0.0\"\nentrypoint = \"lib.typ\""),
        )
        .file("lib.typ", format!("#let greet = [{value}]"))
        .build()
        .unwrap()
}

#[test]
fn standalone_exports_check_the_effective_package_after_raw_updates() {
    use typst_editor_engine::SessionError;
    use typst_embed::{FontSet, PackageBundleSet, ProjectPackError, RenderEnvironment};

    let bytes = ProjectPack::builder(Project::from_source(
        "#import \"@preview/greeting:1.0.0\": greet\n#greet",
    ))
    .external_package_bundle(bundle("greeting", "Hello"))
    .external_package_bundle(bundle("unused", "Absent"))
    .build()
    .unwrap()
    .to_bytes()
    .unwrap();
    let fonts = FontSet::from_font_files(typst_assets::fonts());
    let host = |value| {
        RenderEnvironment::builder()
            .font_set(fonts.clone())
            .package_bundle(bundle("greeting", value))
            .build()
            .unwrap()
    };
    let mut s = Session::from_pack(&bytes, FontOptions::default()).unwrap();
    assert!(s.set_environment(&host("Wrong")).is_err());
    s.set_environment(&host("Hello")).unwrap();
    assert_eq!(s.compile().errors, 0);
    assert!(s.document().is_some());
    let hello = s.pdf().unwrap();
    let mismatch = |result| {
        assert!(matches!(
            result,
            Err(SessionError::Pack(ProjectPackError::MismatchedExternalPackage { spec }))
                if spec.to_string() == "@preview/greeting:1.0.0"
        ));
    };

    futures_executor::block_on(async {
        let (driver, mut updates) = Driver::new(s);
        let mut token = updates.next().await.unwrap().current_generation.unwrap();
        assert_eq!(driver.pdf(token).await.unwrap().unwrap(), hello);
        for (environment, over, allowed) in [
            ("Wrong", None, false),
            ("Wrong", Some("Hello"), true),
            ("Hello", Some("Wrong"), false),
            ("Hello", None, true),
        ] {
            let env = host(environment);
            let change = move |live: &mut typst_editor_engine::typst_session::Session| {
                let mut overrides = PackageBundleSet::new();
                if let Some(value) = over {
                    overrides.upsert(bundle("greeting", value));
                }
                live.replace_environment(env);
                live.replace_package_overrides(overrides);
            };
            if over.is_some() {
                driver.live().update(change).unwrap();
            } else {
                driver.update(change).unwrap();
            }
            assert!(driver.pdf(token).await.is_none());
            token = updates.next().await.unwrap().current_generation.unwrap();
            let pdf = driver.pdf(token).await.unwrap();
            let saved = driver.read(|i| i.to_pack()).await.unwrap();
            if allowed {
                assert_eq!(pdf.unwrap(), hello);
                assert_eq!(saved.unwrap(), bytes);
            } else {
                mismatch(pdf);
                mismatch(saved);
            }
        }
    });
}

fn original() -> ProjectPack {
    let project = Project::builder("report.typ")
        .file(
            "report.typ",
            "#import \"@preview/greeting:1.0.0\": greet\n#greet",
        )
        .file("assets/logo.bin", [0, 255])
        .build()
        .unwrap();
    let mut fonts = typst_assets::fonts();
    ProjectPack::builder(project)
        .metadata(
            ProjectPackMetadata::new()
                .with_name("Book")
                .with_author("Ada"),
        )
        .external_package_bundle(bundle("greeting", "Hello"))
        .package_bundle(bundle("unused", "Original"))
        .external_font_file(fonts.next().unwrap())
        .font_file(fonts.next().unwrap())
        .build()
        .unwrap()
}

#[test]
fn host_replacement_is_atomic_and_only_supplements_retained_pins_on_save() {
    use typst_embed::{FontSet, RenderEnvironment};
    let before = original();
    let bytes = before.to_bytes().unwrap();
    let mut s = Session::from_pack(&bytes, FontOptions::default()).unwrap();
    let host = RenderEnvironment::builder()
        .package_bundles([bundle("greeting", "Hello"), bundle("ambient", "Ignore")])
        .font_set(FontSet::from_font_files(typst_assets::fonts()))
        .input("key", "value")
        .build()
        .unwrap();
    s.set_environment(&host).unwrap();
    assert_eq!(s.compile().errors, 0);
    assert!(s.document().is_some());
    assert_eq!(s.world().environment().inputs(), host.inputs());
    assert_eq!(s.to_pack().unwrap(), bytes);
    let wrong = RenderEnvironment::builder()
        .package_bundles([bundle("greeting", "Hallo")])
        .font_set(FontSet::empty())
        .build()
        .unwrap();
    assert!(s.set_environment(&wrong).is_err());
    assert!(s.pdf().is_ok());
    s.add_package(bundle("added", "New")).unwrap();
    let edited = ProjectPack::from_bytes(s.to_pack().unwrap()).unwrap();
    assert_eq!(
        edited.external_package_requirements(),
        before.external_package_requirements()
    );
    assert_eq!(
        edited.as_pack().font_requirements(),
        before.as_pack().font_requirements()
    );
    assert_eq!(
        edited
            .package_bundles()
            .iter()
            .map(|b| b.spec().name.as_str())
            .collect::<Vec<_>>(),
        ["added", "unused"]
    );
}

#[test]
fn file_edits_retain_unresolved_resources_and_assets_without_acquisition() {
    let before = original();
    let bytes = before.to_bytes().unwrap();
    let mut s = Session::from_pack(&bytes, FontOptions::default()).unwrap();
    assert_eq!(s.compile().errors, 1);
    assert_eq!(s.to_pack().unwrap(), bytes);
    s.set_text("book.typ", "= New entry").unwrap();
    s.set_main("book.typ").unwrap();
    let edited = ProjectPack::from_bytes(s.to_pack().unwrap()).unwrap();
    assert_ne!(before.as_pack().identity(), edited.as_pack().identity());
    assert_eq!(edited.as_pack().entrypoint(), "book.typ");
    assert_eq!(
        edited.project().file_bytes("assets/logo.bin"),
        Some(&[0, 255][..])
    );
    assert_eq!(edited.metadata(), before.metadata());
    assert_eq!(
        edited.as_pack().package_requirements(),
        before.as_pack().package_requirements()
    );
    assert_eq!(
        edited.as_pack().font_requirements(),
        before.as_pack().font_requirements()
    );
    // The provider cannot merge new dependencies with unresolved declarations.
    s.add_package(bundle("added", "New")).unwrap();
    assert!(
        s.to_pack()
            .unwrap_err()
            .to_string()
            .contains("@preview/greeting:1.0.0")
    );
    s.add_package(bundle("greeting", "Hello")).unwrap();
    assert!(
        s.to_pack()
            .unwrap_err()
            .to_string()
            .contains("external font")
    );
}

#[test]
fn exact_fulfillment_stays_external_and_new_downloads_are_vendored() {
    futures_executor::block_on(async {
        let before = original();
        let bytes = before.to_bytes().unwrap();
        let fonts = FontOptions {
            files: typst_assets::fonts().map(Vec::from).collect(),
            ..Default::default()
        };
        let s = Session::from_pack(&bytes, fonts).unwrap();
        let added = bundle("added", "New");
        let source = MemoryPackages::new([bundle("greeting", "Hello"), added.clone()]).unwrap();
        let (driver, mut updates) = Driver::new(s.with_packages(Arc::new(source)));
        while !updates.next().await.unwrap().fetching.is_empty() {}
        assert!(driver.live().state().current_generation().is_some());
        assert_eq!(driver.read(|s| s.to_pack().unwrap()).await.unwrap(), bytes);
        driver
            .update(|s| {
                s.edit("report.typ", 0..0, "#import \"@preview/added:1.0.0\"\n")
                    .unwrap()
            })
            .unwrap();
        while !updates.next().await.unwrap().fetching.is_empty() {}
        let token = driver.live().state().current_generation().unwrap();
        assert!(driver.pdf(token).await.unwrap().is_ok());
        let bytes = driver.read(|s| s.to_pack().unwrap()).await.unwrap();
        let saved = ProjectPack::from_bytes(bytes).unwrap();
        assert_eq!(saved.metadata(), before.metadata());
        assert_eq!(
            saved.external_package_requirements(),
            before.external_package_requirements()
        );
        assert_eq!(
            saved.as_pack().font_requirements(),
            before.as_pack().font_requirements()
        );
        assert_eq!(saved.package_bundles().len(), 2);
        // The archive orders files canonically; a source can deliver them in any order.
        for expected in [added, bundle("unused", "Original")] {
            let (_, actual) = saved
                .as_pack()
                .packages()
                .find(|(spec, _)| *spec == expected.spec())
                .unwrap();
            assert_eq!(
                actual,
                &typst_pack::package::Tree::new(expected.files()).unwrap()
            );
        }
    });
}

#[test]
fn a_same_pin_same_length_substitution_is_not_fulfillment() {
    futures_executor::block_on(async {
        let bytes = original().to_bytes().unwrap();
        let mut s = Session::from_pack(&bytes, FontOptions::default()).unwrap();
        let wrong = bundle("greeting", "Hallo");
        assert!(s.add_package(wrong.clone()).is_err());
        let source = MemoryPackages::new([wrong]).unwrap();
        let (driver, mut updates) = Driver::new(s.with_packages(Arc::new(source)));
        while !updates.next().await.unwrap().fetching.is_empty() {}
        let state = driver.live().state();
        assert!(state.resolved.is_empty() && state.current_generation().is_none());
        assert!(
            state.failures[0]
                .1
                .to_string()
                .contains("exact package tree")
        );
        assert_eq!(driver.read(|s| s.to_pack().unwrap()).await.unwrap(), bytes);
    });
}
