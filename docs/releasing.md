# Releasing the libraries

[CI](../.github/workflows/ci.yaml) runs on pull requests to `main`,
pushes to `main` and manual dispatch. [Release](../.github/workflows/release.yaml)
is manual. One reviewed commit, one version and one annotated `vX.Y.Z` tag
cover `typst-editor-model`, `typst-editor-engine`, `typst-editor-fonts`
and `typst-editor-dioxus`. Cargo publishes the dependencies before the
component crate, including its optional font package.

## Repository setup

- Uploads require `sagikazarmark/typst-editor` and `main`. Protect `main`
  and restrict changes to `v*` tags. Allow the release job to create tags
  and GitHub releases.
- In GitHub **Settings → Environments**, create `crates`, restrict deployments
  to `main` and require reviewer approval. Configure these rules before the
  first upload: the workflow's environment reference alone does not set them.
- For new, unregistered names only, set `CRATES_IO_BOOTSTRAP_TOKEN` **in that environment**
  to a temporary crates.io API token with permission to create new crates.
  Never paste a token into workflow inputs.

## Prepare and verify

1. Review the workspace version, all exact sibling versions in the root
   `Cargo.toml`, `Cargo.lock` and installation examples together.
   Merge the prepared version and wait for successful **push** CI on `main`.
2. From a separate clean checkout of that exact commit, in `devenv shell`,
   create an independent pre-upload record outside the checkout:

   ```sh
   just fetch-fonts
   CARGO_BUILD_JOBS=3 python3 scripts/release-crates.py verify 0.1.0 > ../editor-0.1.0.json
   ```

   This checks registry availability, runs Cargo's coordinated publication
   dry run and inspects the staged archives. Keep the JSON with the release
   evidence. It binds the commit and version to all four SHA-256 digests.
   Cargo marks the fonts archive dirty because it includes ignored font
   binaries. The release script still requires a clean Git checkout, verifies
   every downloaded font against the tracked manifest and checks the exact
   archive membership and bytes. Use this script rather than publishing by hand.
3. In **Actions → Release → Run workflow**, select `main`,
   enter the version without `v` and choose `verify` (default). Paste the
   independent JSON into `record` to require an exact match. This mode only
   verifies and saves `release.json` as a workflow artifact.

## Publish and recover

Dispatch on the same commit with the same version and independent JSON.
Choose `publish` for existing names, including names reserved with `0.0.0`.
Configure the trusted publisher below before running this mode. `bootstrap`
is only for new crate names. If the other names are reserved, reserve
`typst-editor-fonts` and configure its trusted publisher before a coordinated
`publish`; the workflow does not mix new and existing names.
Compare the verified summary with the saved record before approving `crates`.
After upload, the workflow checks the index and downloaded archives against
the record before tagging and creating the GitHub release.

After the first release, confirm all four crates' owners and docs.rs builds, revoke
the temporary token and delete the secret. For each crate, configure a
[trusted publisher](https://crates.io/docs/trusted-publishing) for
`sagikazarmark/typst-editor`, workflow `release.yaml`, environment `crates`.

If publication stops partway through, wait for the registry to catch up and
**rerun failed jobs on the original run**. This retains the SHA and approved
record even if `main` advances. The publisher checks visible archives and
rehearses only missing uploads. A tag or GitHub release failure needs only
the final job retried. Stop on a conflicting tag, yanked version or checksum
mismatch. Never regenerate the record from downloads or move a release tag.
