"""Inspect editor packages, rehearse a release, or resume a verified upload."""

import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tarfile
import tempfile
import time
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


def run(*args, **kwargs):
    # Keep stdout exclusively for the pre-upload JSON.
    subprocess.run(args, check=True, stdout=sys.stderr, **kwargs)


def workspace(requested):
    require(not output("git", "status", "--porcelain"), "Release requires a clean checkout")
    # Cargo considers even explicitly included, Git-ignored assets dirty.
    # Allow exactly the pinned files, including on the final pre-upload check.
    verified_font_binaries()
    meta = json.loads(output("cargo", "metadata", "--locked", "--format-version", "1", "--no-deps"))
    libs = {p["name"]: p for p in meta["packages"] if p["publish"] != []}
    require(libs.keys() == LIBS.keys(), f"Unexpected publishable set: {list(libs)}")
    version = requested if requested is not None else libs[COMPONENTS]["version"]
    require(re.fullmatch(r"(?:0|[1-9][0-9]*)(?:\.(?:0|[1-9][0-9]*)){2}", version), "Expected X.Y.Z")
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
            run("bash", "scripts/check-fonts.sh", archive)
    return hashlib.sha256(archive.read_bytes()).hexdigest()


def fetch(url, dest):
    time.sleep(1)  # Serialize registry requests and identify the caller.
    status = output("curl", "-sS", "--retry", "3", "--max-time", "60",
                    "-A", f"typst-editor-release (https://github.com/{REPO})",
                    "-o", dest, "-w", "%{http_code}", url)
    require(status in ("200", "404"), f"{url}: HTTP {status}")
    return status == "200"


def lookup(name, version, tmp):
    """Return absent name, absent version, or a non-yanked index checksum."""
    api = tmp / "api.json"
    index = tmp / "index"
    exists = fetch(f"https://crates.io/api/v1/crates/{name}", api)
    data = json.loads(api.read_bytes())
    indexed = fetch(f"https://index.crates.io/ty/ps/{name}", index)
    require(exists == indexed, f"Registry API and index disagree for {name}")
    if not exists:
        require(data["errors"] == [{"detail": f"crate `{name}` does not exist"}],
                f"Unrecognized registry response for {name}")
        return "new"
    rows = [json.loads(line) for line in index.read_bytes().splitlines()]
    require(data["crate"]["name"] == name and rows and all(r["name"] == name for r in rows),
            f"Unexpected registry name: {name}")
    matches = [r for r in rows if r["vers"] == version]
    versions = [v for v in data["versions"] if v["num"] == version]
    if not matches and not versions:
        return "missing"
    require(len(matches) == len(versions) == 1 and matches[0]["yanked"] is False
            and versions[0]["yanked"] is False and matches[0]["cksum"] == versions[0]["checksum"]
            and re.fullmatch("[0-9a-f]{64}", matches[0]["cksum"]),
            f"Yanked, ambiguous or inconsistent version: {name} {version}")
    return matches[0]["cksum"]


def pending(tmp, version, sha, approved, mode):
    # A failed registry endpoint must never look like free names.
    require(lookup("typst-session", "0.11.0", tmp) not in ("new", "missing"),
            "Registry control lookup failed")
    missing = []
    for name in LIBS:
        state = lookup(name, version, tmp)
        if state == "new":
            require(mode != "publish", f"{name} needs first-publication authorization")
            for alias in (name.replace("-", "_", 1), name.replace("editor-", "editor_"),
                          name.replace("-", "_")):
                require(lookup(alias, version, tmp) == "new", f"Name conflict: {alias}")
        if state in ("new", "missing"):
            require(mode != "bootstrap" or state == "new", f"{name} already exists")
            missing.append(name)
            continue
        require(approved and approved[name] == state,
                f"{name} {version} exists; need matching original pre-upload record")
        archive = tmp / f"{name}-{version}.crate"
        require(fetch(f"https://static.crates.io/crates/{name}/{archive.name}", archive)
                and inspect(archive, name, version, sha) == state, f"Bad download: {name}")
    return missing


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=["package", "verify", "publish", "check"])
    parser.add_argument("version", nargs="?")
    args = parser.parse_args()
    os.chdir(ROOT)
    require(args.action == "package" or args.version is not None, "Specify the reviewed version")
    sha, version = workspace(args.version)
    mode = os.getenv("RELEASE_MODE", "verify")
    record = os.getenv("RELEASE_RECORD")
    approved = {}
    if record:
        data = json.loads(record)
        approved = data["crates"]
        require(data == {"sha": sha, "version": version, "crates": approved}
                and approved.keys() == LIBS.keys()
                and all(re.fullmatch("[0-9a-f]{64}", v) for v in approved.values()),
                "Expected all verified archive digests at this commit and version")
    if args.action in ("publish", "check") or mode in ("bootstrap", "publish"):
        require(approved, "Missing pre-upload release record")
    if args.action == "publish":
        require(mode in ("bootstrap", "publish") and os.getenv("GITHUB_REPOSITORY") == REPO
                and os.getenv("GITHUB_REF") == "refs/heads/main" and os.getenv("GITHUB_SHA") == sha,
                "Publish only from the reviewed main workflow")

    token = os.environ.pop("CARGO_REGISTRY_TOKEN", None)
    with tempfile.TemporaryDirectory() as work:
        tmp = Path(work)
        names = list(LIBS) if args.action == "package" else pending(tmp, version, sha, approved, mode)
        if args.action == "check":
            require(not names, f"Not yet published: {names}")
            return

        digests = approved.copy()
        flags = ["--locked", "--registry", "crates-io"]
        if FONTS in names:
            flags.append("--allow-dirty")
        for name in names:
            flags.extend(["-p", name])
        if names:
            # Never accept stale archives. Cargo publish stages in tmp-crate,
            # separately from the .crate files written by cargo package.
            os.environ["CARGO_TARGET_DIR"] = str(tmp / "target")
            directory = tmp / "target/package"
            if args.action == "package":
                run("cargo", "package", "--no-verify", *flags)
            else:
                if args.action == "publish":
                    # The read-only job already built the approved bytes.
                    flags.append("--no-verify")
                run("cargo", "publish", "--dry-run", *flags)
                directory /= "tmp-crate"
            for name in names:
                digest = inspect(directory / f"{name}-{version}.crate", name, version, sha)
                require(not approved or approved[name] == digest, f"Archive mismatch: {name}")
                digests[name] = digest

        result = json.dumps({"sha": sha, "version": version, "crates": digests},
                            sort_keys=True, separators=(",", ":"))
        tag = f"refs/tags/v{version}"
        if args.action != "package" and output("git", "tag", "--list", f"v{version}"):
            require(not names and output("git", "cat-file", "-t", tag) == "tag"
                    and output("git", "rev-parse", f"{tag}^{{commit}}") == sha
                    and output("git", "for-each-ref", "--format=%(body)", tag) == result,
                    "Conflicting release tag")
        if args.action == "verify":
            print(result)
        elif args.action == "publish" and names:
            require(token, "Missing crates.io credential")
            require(workspace(version) == (sha, version), "Release checkout changed")
            run("cargo", "publish", *flags, env={**os.environ, "CARGO_REGISTRY_TOKEN": token})


if __name__ == "__main__":
    main()
