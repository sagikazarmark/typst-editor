set ignore-comments := true

web := "target/dx/typst-editor/release/web/public"

[private]
default:
    @just --list --unsorted

# Install the editor's pinned binaries on first use; set OFFLINE=1 to require local files.
fetch-fonts:
    bash scripts/refresh-fonts.sh --ensure

# Verify local fonts and archive budget offline. Pass a .crate to check the actual package.
fonts archive="":
    bash scripts/check-fonts.sh {{quote(archive)}}

# Maintainers only: restore pinned font assets from upstream (requires network).
refresh-fonts:
    bash scripts/refresh-fonts.sh

# Run the web app with hot reload.
serve: fetch-fonts
    dx serve -p typst-editor

# Run the desktop app with hot reload.
serve-desktop: fetch-fonts
    dx serve -p typst-editor --platform desktop

# Release web bundle in target/dx/typst-editor/release/web/public.
build: fetch-fonts
    rm -rf {{web}}
    dx build --locked -p typst-editor --platform web --release --debug-symbols false
    cp _headers {{web}}/

[private]
worker-tools:
    npm ci --ignore-scripts --no-audit --no-fund

# Serve the existing release build locally with Cloudflare's runtime.
[positional-arguments]
worker *args:
    @test -s {{web}}/index.html || { echo "Run just build first" >&2; exit 1; }
    ./node_modules/.bin/wrangler dev --experimental-new-config --local --ip 127.0.0.1 --show-interactive-dev-session=false "$@"

# Package only the static assets emitted by the editor build.
[arg("target", pattern="production|preview")]
package-worker target="production": worker-tools
    @test -s {{web}}/index.html
    @if find {{web}} -type f -size +26214400c -print | grep .; then echo "Worker asset exceeds 25 MiB" >&2; exit 1; fi
    CLOUDFLARE_PREVIEW_BUILD={{ if target == "preview" { "true" } else { "false" } }} ./node_modules/.bin/cf-wrangler build
    diff -qr {{web}} .cloudflare/output/v1/workers/default/assets

# Validate a production build without uploading anything.
dry-run: build check-worker

# Validate the existing release bundle (also used by CI).
check-worker: package-worker
    ./node_modules/.bin/cf deploy --prebuilt --dry-run

# Run the Chromium application suite against a local Worker.
worker-test:
    #!/usr/bin/env bash
    set -euo pipefail
    ./node_modules/.bin/wrangler dev --experimental-new-config --local --ip 127.0.0.1 --port 8787 --show-interactive-dev-session=false --log-level warn &
    pid=$!
    trap 'kill "$pid" 2>/dev/null || true' EXIT
    curl --silent --fail --retry 10 --retry-delay 1 --retry-connrefused http://127.0.0.1:8787/ -o /dev/null
    kill -0 "$pid"
    cd e2e
    node app.mjs http://127.0.0.1:8787

# Build and deploy to workers.dev using the current Cloudflare account.
deploy: build package-worker
    ./node_modules/.bin/cf deploy --prebuilt

[arg("pull_request", pattern="[0-9]+")]
preview pull_request: build (package-worker "preview")
    ./node_modules/.bin/cf previews deploy --prebuilt --preview-name="pr-{{ pull_request }}"

# Run the two-field example (typst-editor-dioxus embedded in a form) with hot reload.
serve-fields: fetch-fonts
    dx serve -p typst-editor-example-fields

# Release web bundle of the two-field example.
build-fields: fetch-fonts
    dx build --locked -p typst-editor-example-fields --platform web --release --debug-symbols false

# Desktop bundles (.deb/.AppImage on Linux, .app/.dmg on macOS).
bundle: fetch-fonts
    dx bundle -p typst-editor --platform desktop --release

# Verify the checked-out corpus offline.
corpus:
    @test -f corpus/corpus.py || { echo 'Missing corpus: initialize the corpus checkout at corpus/' >&2; exit 1; }
    python3 corpus/corpus.py check

# Prepare only the extra fonts used by browser projects.
corpus-fonts:
    @test -f corpus/corpus.py || { echo 'Missing corpus: initialize the corpus checkout at corpus/' >&2; exit 1; }
    python3 corpus/corpus.py fonts

# Native tests of the engine, the document model, the components and the app.
test: fetch-fonts fonts
    cargo test --locked -p typst-editor-engine -p typst-editor-model -p typst-editor-fonts -p typst-editor-dioxus -p typst-editor --no-default-features

# Exercise the full model corpus, including the per-command sweep.
test-corpus: corpus
    TYPST_EDITOR_CORPUS="$PWD/corpus/data/templates" cargo test --locked -p typst-editor-model corpus -- --nocapture

fmt:
    cargo fmt --all --check

clippy: fetch-fonts
    cargo clippy --locked -p typst-editor-engine --all-targets -- -D warnings
    cargo clippy --locked -p typst-editor-model --all-targets -- -D warnings
    cargo clippy --locked -p typst-editor-fonts --all-targets -- -D warnings
    cargo clippy --locked -p typst-editor-dioxus --all-targets -- -D warnings
    cargo clippy --locked -p typst-editor --no-default-features --features desktop --all-targets -- -D warnings
    cargo clippy --locked -p typst-editor --target wasm32-unknown-unknown -- -D warnings
    cargo clippy --locked -p typst-editor-example-fields --target wasm32-unknown-unknown -- -D warnings

doc: fetch-fonts
    RUSTDOCFLAGS="-D warnings" cargo doc --locked --no-deps --all-features -p typst-editor-model -p typst-editor-engine -p typst-editor-fonts -p typst-editor-dioxus

audit:
    cargo audit

deny:
    cargo deny --workspace --all-features --locked check

# Browser checks against the release web bundles (the rich editor in all three engines).
e2e: build build-fields
    cd e2e && node app.mjs && node fields.mjs
    cd e2e && node rich.mjs chromium && ./with-mesa-egl.sh node rich.mjs firefox && ./with-mesa-egl.sh node rich.mjs webkit

# Build offline project packs in target/starters.
starters: corpus-fonts
    bash scripts/pack-starters.sh

# Open, edit, save and reopen the pinned templates in Chromium.
test-starters: starters build
    cd e2e && npx playwright test -c starters.config.mjs

# Exercise editing and PDF export with the pinned projects.
test-interactions: starters build
    cd e2e && ./with-mesa-egl.sh npx --offline playwright test -c interactions.config.mjs

# Native per-keystroke benchmark of the engine.
bench:
    cargo run --locked --release -p typst-editor-engine --example bench
