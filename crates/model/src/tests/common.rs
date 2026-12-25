//! Corpus discovery (Typst Universe template scaffolds under `corpus/data/templates`).

use std::path::{Path, PathBuf};

pub struct CorpusFile {
    pub package: String,
    /// Relative to the package dir.
    pub rel: String,
    pub text: String,
}

/// Always exercise the corpus gates, including from the packaged crate.
pub fn load() -> Vec<CorpusFile> {
    let mut out = vec![CorpusFile {
        package: "local".into(),
        rel: "sample.typ".into(),
        text: include_str!("sample.typ").into(),
    }];
    let Some(dir) = std::env::var_os("TYPST_EDITOR_CORPUS") else {
        return out;
    };
    let rd = std::fs::read_dir(dir).expect("read TYPST_EDITOR_CORPUS");
    let mut pkgs: Vec<PathBuf> = rd
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    pkgs.sort();
    for pkg in pkgs {
        let package = std::fs::read_to_string(pkg.join(".package"))
            .map(|s| s.trim().to_string())
            .unwrap_or_else(|_| pkg.file_name().unwrap().to_string_lossy().into());
        let mut files = Vec::new();
        walk(&pkg, &mut files);
        files.sort();
        for path in files {
            let rel = path
                .strip_prefix(&pkg)
                .unwrap()
                .to_string_lossy()
                .to_string();
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            out.push(CorpusFile {
                package: package.clone(),
                rel,
                text,
            });
        }
    }
    assert!(
        out.len() > 1,
        "no readable .typ files in TYPST_EDITOR_CORPUS"
    );
    out
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            walk(&p, out);
        } else if p.extension().is_some_and(|x| x == "typ") {
            out.push(p);
        }
    }
}
