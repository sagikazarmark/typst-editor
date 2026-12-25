# Typst Editor proposal form

**Use [Typst Editor](../../README.md) to edit two independent fields with one preview area.**

The example keeps a proposal in memory. You can try it without an account
or a form backend.

[Run locally](#run-locally) · [Project](../../README.md) · [Documentation](../../docs/README.md)

## Try it

1. Change **Abstract**, then focus **Outline**. The preview switches to the
   outline and your abstract stays in place.
2. Select **Submit** to see the combined Typst source.
3. Select **Review submitted copy**, then **Add review heading**. Choose
   **Back to form** to see that the original fields are independent of the copy.

## Run locally

With [devenv](https://devenv.sh/) installed, run from the repository root:

```bash
devenv shell
just serve-fields
```

Open the URL printed by Dioxus. The preview starts on **Abstract**.

## How it works

In [the application](src/main.rs), `App` creates an editor for each field.
`Field` renders the input and toolbar. Focus selects which editor supplies
the preview. `Review` attaches to a separate driver for the submitted copy.

## Further reading

- [Compose multiple editors](../../crates/dioxus/README.md#two-independent-markup-fields-and-a-shared-preview-area)
