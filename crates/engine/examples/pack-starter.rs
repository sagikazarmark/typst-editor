//! Build an offline fixture from an unpacked Typst Universe archive (scripts/pack-starters.sh).
use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};
use typst_embed::{PackageBundle, Project, ProjectPack};

fn files(dir: &Path) -> std::io::Result<Vec<PathBuf>> {
    let mut paths = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        if kind.is_dir() {
            paths.extend(files(&entry.path())?);
        } else if kind.is_file() {
            paths.push(entry.path());
        }
    }
    paths.sort();
    Ok(paths)
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args().skip(1);
    let spec = args
        .next()
        .ok_or("missing package spec")?
        .parse()
        .map_err(String::from)?;
    let root = PathBuf::from(args.next().ok_or("missing package directory")?);
    let template = root.join(args.next().ok_or("missing template directory")?);
    let entrypoint = args.next().ok_or("missing template entrypoint")?;
    let output = args.next().ok_or("missing output file")?;
    let mut package = PackageBundle::builder(spec);
    let mut project = Project::builder(entrypoint);
    for path in files(&root)? {
        let data = fs::read(&path)?;
        if let Ok(rel) = path.strip_prefix(&template) {
            project = project.file(rel.to_string_lossy(), data.clone());
        }
        package = package.file(path.strip_prefix(&root)?.to_string_lossy(), data);
    }
    let mut pack = ProjectPack::builder(project.build()?).package_bundle(package.build()?);
    while let Some(arg) = args.next() {
        if arg == "--package" {
            let spec = args
                .next()
                .ok_or("missing dependency spec")?
                .parse()
                .map_err(String::from)?;
            let dir = PathBuf::from(args.next().ok_or("missing dependency directory")?);
            let mut dependency = PackageBundle::builder(spec);
            for path in files(&dir)? {
                dependency =
                    dependency.file(path.strip_prefix(&dir)?.to_string_lossy(), fs::read(&path)?);
            }
            pack = pack.package_bundle(dependency.build()?);
        } else {
            pack = pack.font_file(fs::read(arg)?);
        }
    }
    fs::write(output, pack.build()?.to_bytes()?)?;
    Ok(())
}
