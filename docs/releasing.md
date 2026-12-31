# Releasing the libraries

The manual [Release](../.github/workflows/release.yaml) workflow publishes
`typst-editor-model`, `typst-editor-engine`, `typst-editor-fonts` and
`typst-editor-dioxus` together under one version and annotated tag.

## Repository setup

- Allow the workflow to push the version commit to `main`, create `v*` tags
  and publish GitHub releases.
- In GitHub **Settings → Environments**, create `crates`, restrict deployments
  to `main` and require reviewer approval. Configure these rules before the
  first upload: the workflow's environment reference alone does not set them.
- Configure a [trusted publisher](https://crates.io/docs/trusted-publishing)
  on each of the four reserved crates for `sagikazarmark/typst-editor`,
  workflow `release.yaml`, environment `crates`.

## Prepare and verify

1. Wait for [CI](../.github/workflows/ci.yaml) to pass on `main`.
2. In **Actions → Release → Run workflow**, select `main`. For the first
   release, choose `bump: version` and enter an exact version without `v`
   (for example `0.1.0`). This also supports prereleases. After the first
   stable tag, you can choose `patch`, `minor` or `major` and leave `version` blank.
3. The workflow updates the workspace version, exact sibling requirements and
   lockfile. It commits locally, fetches the pinned fonts, runs a locked
   workspace publication dry run and checks the fonts archive. Only then
   does it push the version commit and annotated tag together.

## Publish and recover

Approve the `crates` deployment for the verified commit. The engine is a
pinned dev-dependency of the fonts crate, so it publishes first. The fonts
upload needs `--allow-dirty` for the verified Git-ignored binaries. The
workspace publisher checks all four versions and uploads the remaining crates.
The GitHub release follows successful publication.

If publication stops after tagging, **re-run failed jobs on the original run**.
This reuses the selected version and commit and skips published versions.
If a push or GitHub release may have succeeded, check GitHub before retrying.
Never move the tag or request another bump to finish the same release.
