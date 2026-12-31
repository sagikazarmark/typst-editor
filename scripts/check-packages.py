"""Check the publishable editor packages and their archive contents in CI."""

import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tarfile
import tempfile
import tomllib


ROOT = Path(__file__).resolve().parents[1]
REPO = "sagikazarmark/typst-editor"
LIBS = {f"typst-editor-{part}": Path("crates", part) for part in ("model", "engine", "fonts", "dioxus")}
COMPONENTS = "typst-editor-dioxus"
FONTS = "typst-editor-fonts"


def verified_font_binaries():
    assets = LIBS[FONTS] / "assets"
    binaries = []
    for line in (assets / "fonts.sha256").read_text().splitlines():
        sha, filename = line.split()
        path = assets / filename
        if path.suffix in (".otf", ".ttf", ".woff2"):
            require(path.is_file() and not path.is_symlink()
                    and hashlib.sha256(path.read_bytes()).hexdigest() == sha,
                    f"Missing or invalid {path}; run just fetch-fonts")
            binaries.append(path)
    return binaries


def require(condition, message):
    if not condition:
        sys.exit(message)


def output(*args):
    return subprocess.check_output(args, text=True).strip()


def workspace():
    require(not output("git", "status", "--porcelain"), "Packaging requires a clean checkout")
    meta = json.loads(output("cargo", "metadata", "--locked", "--format-version", "1", "--no-deps"))
    libs = {p["name"]: p for p in meta["packages"] if p["publish"] != []}
    require(libs.keys() == LIBS.keys(), f"Unexpected publishable set: {list(libs)}")
    version = libs[COMPONENTS]["version"]
    for name, path in LIBS.items():
        pkg = libs[name]
        require(pkg["manifest_path"] == str(ROOT / path / "Cargo.toml")
                and pkg["version"] == version and pkg["publish"] == ["crates-io"]
                and pkg["repository"] == f"https://github.com/{REPO}", f"Wrong metadata for {name}")
    sha = output("git", "rev-parse", "HEAD")
    require(sha == os.getenv("GITHUB_SHA", sha), "Checkout differs from dispatched commit")
    return sha, version


def inspect(archive, name, version, sha):
    path = LIBS[name]
    prefix = f"{name}-{version}/"
    tracked = output("git", "ls-files", "--", path).splitlines()
    files = {str(Path(f).relative_to(path)): Path(f) for f in tracked}
    if name == FONTS:
        files.update({str(f.relative_to(path)): f for f in verified_font_binaries()})
    files["Cargo.toml.orig"] = files.pop("Cargo.toml")
    generated = {"Cargo.lock", "Cargo.toml", ".cargo_vcs_info.json"}
    with tarfile.open(archive, "r:gz") as tar:
        members = tar.getmembers()
        expected = {prefix + f for f in files.keys() | generated}
        require(len(members) == len(expected) and all(m.isfile() for m in members)
                and set(tar.getnames()) == expected, f"Unexpected archive contents: {name}")

        def read(member):
            return tar.extractfile(prefix + member).read()

        vcs = json.loads(read(".cargo_vcs_info.json"))
        require(vcs["path_in_vcs"] == str(path) and vcs["git"]["sha1"] == sha
                and (name == FONTS or not vcs["git"].get("dirty")), f"Wrong VCS source: {name}")
        for member, source in files.items():
            require(read(member) == source.read_bytes(), f"Modified archive member: {source}")
        manifest = tomllib.loads(read("Cargo.toml").decode())
        pkg = manifest["package"]
        require(pkg["name"] == name and pkg["version"] == version, f"Wrong package: {name}")
        if name == COMPONENTS:
            for sibling in LIBS.keys() - {name}:
                dep = manifest["dependencies"][sibling]
                require(dep["version"] == f"={version}" and "path" not in dep and "git" not in dep,
                        f"Expected registry dependency {sibling} ={version}")
            require(manifest["dependencies"][FONTS].get("optional") is True,
                    "The component crate must allow opting out of bundled fonts")
        if name == FONTS:
            subprocess.run(["bash", "scripts/check-fonts.sh", archive], check=True)


def main():
    os.chdir(ROOT)
    sha, version = workspace()
    with tempfile.TemporaryDirectory() as work:
        # Cargo treats explicitly included, Git-ignored font binaries as dirty.
        packages = [f"--package={name}" for name in LIBS]
        subprocess.run(["cargo", "package", "--locked", "--no-verify", "--allow-dirty",
                        "--target-dir", work, *packages], check=True)
        for name in LIBS:
            inspect(Path(work) / "package" / f"{name}-{version}.crate", name, version, sha)


if __name__ == "__main__":
    main()
