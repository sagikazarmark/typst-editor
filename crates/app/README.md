# Typst Editor application

**Use [Typst Editor](../../README.md) to edit and export a document in your browser or on the desktop.**

Start with the included welcome document. The compiler runs locally.
Documents that import packages can request them from Typst Universe.

[Run locally](#run-locally) · [Project](../../README.md) · [Documentation](../../docs/README.md)

## Try it

1. Change the welcome heading in **Visual**. Watch the page preview update.
2. Select **Source** to see the same edit in Typst markup. Click the heading
   on the preview page to move the source caret.
3. Open the menu next to **Save** and choose **Export PDF**. To keep editable
   source and images together, choose **Save as project pack (.typk)**.

## Run locally

With [devenv](https://devenv.sh/) installed, run from the repository root:

```bash
devenv shell
just serve
```

Open the URL printed by Dioxus and look for the welcome page. The first run
downloads and checks the fonts. For the desktop application, run
`just serve-desktop` instead.

## Source code

| Location | Description |
|---|---|
| [Application](src/main.rs) | Open projects, compose the views and handle save and export |
| [Platform adapter](src/platform.rs) | Save files through browser downloads or native dialogs |
| [Components](../dioxus/README.md) | Reuse the editor in another application |

## Troubleshooting

If a required font fails to load, run `just fetch-fonts` from the repository
root and restart Dioxus. If the preview pauses, select a diagnostic to jump
to the source and fix the error before exporting.

## Further reading

- [Host your own copy on Cloudflare Workers](../../docs/deployment.md)
