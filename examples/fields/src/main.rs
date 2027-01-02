//! Two Typst fields in one form, and a preview of either: how `typst-editor-dioxus` embeds.
//!
//! Each field is its own [`Editor`] (its own document, history and engine) with a formatting bar
//! and the visual editor. The preview is a second root of whichever editor it shows. Submit reads
//! both fields' Typst source. The submitted copy belongs to the host: its review panel can
//! be closed and reopened while that project stays alive.
//!
//! `dx serve -p typst-editor-example-fields` (or `just serve-fields`).

use dioxus::prelude::*;
use typst_editor_dioxus::{
    Diagnostics, Driver, Editor, EditorRoot, FormatBar, Pages, RichEditor, Session, SourceEditor,
    Status, Toolbar, ViewSwitch, ZoomControls, load_fonts, typst_session, use_editor,
};

#[used]
static STYLE: Asset = asset!(
    "/assets/style.css",
    AssetOptions::css().with_static_head(true)
);

const ABSTRACT: &str = "Typst lays documents out *as you type*. This talk shows how.";
const OUTLINE: &str =
    "= Outline\n\n+ Why _incremental_ layout matters\n+ A tour of the engine\n+ Questions\n";

fn main() {
    #[cfg(any(feature = "web", feature = "desktop"))]
    dioxus::launch(App);
}

#[component]
fn App() -> Element {
    let fields = [("Abstract", use_editor()), ("Outline", use_editor())];
    let mut shown = use_signal(|| 0);
    let mut problem = use_signal(|| None::<String>);
    let mut available = use_signal(|| None);
    let mut submitted = use_signal(|| None);
    let mut review = use_signal(|| false);
    use_hook(move || {
        spawn(async move {
            match load_fonts().await {
                Ok(fonts) => {
                    fields[0]
                        .1
                        .open(Session::from_source(ABSTRACT, fonts.clone()));
                    fields[1]
                        .1
                        .open(Session::from_source(OUTLINE, fonts.clone()));
                    available.set(Some(fonts));
                }
                Err(error) => problem.set(Some(error)),
            }
        });
    });
    let submit = move |e: FormEvent| {
        e.prevent_default();
        let Some(fonts) = available.peek().clone() else {
            return;
        };
        let source = fields
            .iter()
            .map(|(label, editor)| format!("// {label}\n{}", editor.text()))
            .collect::<Vec<_>>()
            .join("\n\n");
        let (driver, _) = Driver::new(Session::from_source(source.clone(), fonts));
        submitted.set(Some((source, driver.live().clone())));
    };
    let (label, editor) = fields[shown()];

    rsx! {
        if cfg!(feature = "desktop") {
            document::Stylesheet { href: STYLE }
        }
        if let Some((_, driver)) = submitted() && review() {
            Review { driver, close: move |_| review.set(false) }
        }
        div { class: "proposal-page", hidden: review(),
            form { class: "proposal", onsubmit: submit,
                h1 { "Talk proposal" }
                if let Some(problem) = problem() {
                    p { class: "problem", "{problem}" }
                }
                label { class: "plain",
                    span { "Title" }
                    input { id: "title", r#type: "text", value: "Layout at the speed of typing" }
                }
                for (i, (label, editor)) in fields.into_iter().enumerate() {
                    Field { key: "{i}", label, editor, onfocus: move |_| shown.set(i) }
                }
                div { class: "actions",
                    button { id: "submit", r#type: "submit", "Submit" }
                }
                if let Some((source, _)) = submitted() {
                    pre { id: "submitted", "{source}" }
                    button { id: "review", r#type: "button", onclick: move |_| review.set(true), "Review submitted copy" }
                }
            }
            aside { class: "preview", "aria-label": "Preview",
                // A second root of the editor it shows: keyed, so switching remounts it.
                for i in [shown()] {
                    EditorRoot { key: "{i}", editor, class: "preview-root",
                        Toolbar { class: "preview-bar",
                            span { id: "preview-of", class: "preview-of", "{label}" }
                            span { class: "spacer" }
                            ZoomControls {}
                            Status {}
                        }
                        Pages {}
                    }
                }
            }
        }
    }
}

/// Closing drops the editor and both roots, but the form retains the live driver.
#[component]
fn Review(driver: typst_session::Driver, close: EventHandler<()>) -> Element {
    let editor = use_editor();
    use_hook(|| editor.attach(driver.clone()));
    let Some(state) = editor.state().filter(|_| editor.is_open()) else {
        return rsx! { "Opening…" };
    };
    rsx! {
        div { class: "proposal-page", id: "review-panel",
            "data-requests": "{state.requested}",
            "data-caret": editor.caret().map(|c| format!("{}:{}", c.path, c.byte)),
            section { class: "proposal",
                h1 { "Submitted copy" }
                div {
                    button { id: "close-review", onclick: move |_| close.call(()), "Back to form" }
                    button {
                        id: "add-heading",
                        onmousedown: |e| e.prevent_default(),
                        onclick: move |_| {
                            let _ = driver.update(|s| s.edit("main.typ", 0..0, "= Review\n\n").unwrap());
                        },
                        "Add review heading"
                    }
                }
                EditorRoot { editor, class: "field-root",
                    Toolbar { ViewSwitch {} }
                    Toolbar { FormatBar {} }
                    div { class: "field-text", RichEditor {} SourceEditor {} }
                    Diagnostics {}
                }
            }
            aside { class: "preview",
                EditorRoot { editor, class: "preview-root",
                    Toolbar { ZoomControls {} Status {} }
                    Pages {}
                }
            }
        }
    }
}

/// One Typst field: its formatting, its text, and its problems.
#[component]
fn Field(label: &'static str, editor: Editor, onfocus: EventHandler<FocusEvent>) -> Element {
    let heading = editor.id("label");
    rsx! {
        section { class: "field", "aria-labelledby": "{heading}", onfocusin: move |e| onfocus.call(e),
            h2 { id: "{heading}", "{label}" }
            EditorRoot { editor, class: "field-root",
                Toolbar { FormatBar {} }
                div { class: "field-text", RichEditor {} }
                Diagnostics {}
            }
        }
    }
}
