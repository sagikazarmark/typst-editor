# Deploy Typst Editor to Cloudflare Workers

The Worker serves the Dioxus web build as [static assets](https://developers.cloudflare.com/workers/static-assets/).
Typst runs in the browser. The app needs no Worker script, database or
server-side compiler. Imported packages can trigger browser requests to
Typst Universe.

## Test locally

From the repository root with [devenv](https://devenv.sh/) installed:

```bash
devenv shell
npm ci --ignore-scripts
just build
just worker --port 8787
```

Open <http://127.0.0.1:8787> and change the welcome document. `build` creates
the release bundle, including the fonts, notices and corresponding source.

To run the Chromium suite, stop the local server first, then run:

```bash
npm ci --prefix e2e --ignore-scripts
just worker-test
```

The test starts and stops its own Wrangler server on port 8787. Rebuild after
source changes. Keep each file within the [25 MiB asset limit](https://developers.cloudflare.com/workers/platform/limits/),
especially the WebAssembly module.

## Deploy from your machine

Choose a unique Worker name in [cloudflare.config.ts](../cloudflare.config.ts)
and enable `workers.dev` on your Cloudflare account. Authenticate with the
Cloudflare CLI, or set `CLOUDFLARE_ACCOUNT_ID` and `CLOUDFLARE_API_TOKEN` in
your shell. After the local test above:

```bash
./node_modules/.bin/cf auth login
just deploy
```

`just deploy` rebuilds and publishes the app to the URL printed by the CLI.
For a named preview, use `just preview 123` with the pull request number.
Only `target/dx/typst-editor/release/web/public` is served. Keep the
[font notices and source](../crates/fonts/README.md) together with the app.

## GitHub Actions

[CI](../.github/workflows/ci.yaml) deploys pushes to `main` as the named
`main` preview. Same-repository pull requests by non-bot authors get a
preview and a link in the pull request. Only [Release](../.github/workflows/release.yaml)
promotes a finalized stable release to production. Both paths use
[Artifacts](../.github/workflows/artifacts.yaml) to build the editor with Nix.
CI tests it in Chromium, Firefox and WebKit. [Deploy](../.github/workflows/deploy.yaml)
downloads the web files by artifact ID into the configured assets directory.
Retry a failed deployment in the original run while its artifact is retained.

Configure the `production` and `preview` environments in GitHub and authorize
`sagikazarmark/typst-editor` for the `worker.deploy` scope in Cloudflare STS.
The workflow exchanges a GitHub OIDC token for short-lived credentials.
For a fork, change the repository guards, Worker name and STS endpoint to
your own values.
