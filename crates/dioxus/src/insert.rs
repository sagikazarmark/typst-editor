//! The rich editor's Insert menu (tables, images, page breaks) and its link popover.

use dioxus::prelude::*;
use typst_editor_model::editor::{Command, NewBlock};

use crate::{Editor, Popover};

/// The largest table the picker offers (columns, rows).
const PICKER: (usize, usize) = (8, 8);

pub fn is_image(path: &str) -> bool {
    let ext = path.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase());
    matches!(
        ext.as_deref(),
        Some("png" | "jpg" | "jpeg" | "gif" | "svg" | "webp")
    )
}

/// Focus an element once it is in the page.
fn focus(selector: &str, select: bool) {
    let select = if select { "e.select?.();" } else { "" };
    document::eval(&format!(
        "requestAnimationFrame(() => {{ const e = document.querySelector({selector:?}); if (e) {{ e.focus(); {select} }} }});"
    ));
}

#[component]
pub fn InsertMenu(disabled: bool, #[props(default = true)] image_upload: bool) -> Element {
    let editor = use_context::<Editor>();
    let open = (editor.popover)() == Some(Popover::Insert);
    rsx! {
        div { class: "menu-anchor fmt-insert",
            button {
                r#type: "button",
                id: editor.id("insert"),
                class: if open { "on" } else { "" },
                disabled,
                title: "Insert a table, an image or a page break",
                "aria-label": "Insert",
                "aria-haspopup": "menu",
                "aria-expanded": "{open}",
                onclick: move |_| {
                    editor.toggle(Popover::Insert);
                    if *editor.popover.peek() == Some(Popover::Insert) {
                        focus(&format!("#{} [data-cell=\"1x1\"]", editor.id("insert-menu")), false);
                    }
                },
                // A narrow bar shows the icon instead of the word.
                span { class: "fmt-icon", {crate::icons::plus()} }
                span { class: "fmt-label", "Insert" }
                {crate::icons::chevron()}
            }
            if open {
                InsertPopover { image_upload }
            }
        }
    }
}

#[component]
fn InsertPopover(image_upload: bool) -> Element {
    let editor = use_context::<Editor>();
    let can_upload =
        image_upload && (editor.driver.read().is_some() || editor.image_upload.read().is_some());
    let mut hover = use_signal(|| (0usize, 0usize));
    let mut figure = use_signal(|| true);
    let images: Vec<String> = (editor.paths)()
        .into_iter()
        .filter(|p| is_image(p))
        .collect();

    let insert = move |new: NewBlock| {
        editor.command(Command::InsertBlock(new));
        editor.close_popover(true);
    };
    let upload = move |e: FormEvent| async move {
        let Some(file) = e.files().into_iter().next() else {
            return;
        };
        let name = file.name();
        let target = editor.edit_target();
        let bytes = file.read_bytes().await;
        if editor.edit_target() != target || !editor.is_open() {
            return;
        }
        match bytes
            .map_err(|e| e.to_string())
            .and_then(|bytes| editor.insert_image(&name, bytes.to_vec(), figure()))
        {
            Ok(()) => editor.close_popover(true),
            Err(error) => editor.set_message(Some(format!("Could not add {name}: {error}"))),
        }
    };
    // The picker is one stop for Tab; the arrow keys move in it.
    let keys = move |e: KeyboardEvent| {
        let (c, r) = hover();
        let (c, r) = (c.max(1), r.max(1));
        let next = match e.key() {
            Key::ArrowRight => ((c + 1).min(PICKER.0), r),
            Key::ArrowLeft => (c.saturating_sub(1).max(1), r),
            Key::ArrowDown => (c, (r + 1).min(PICKER.1)),
            Key::ArrowUp => (c, r.saturating_sub(1).max(1)),
            _ => return,
        };
        e.prevent_default();
        hover.set(next);
        focus(
            &format!(
                "#{} [data-cell=\"{}x{}\"]",
                editor.id("insert-menu"),
                next.0,
                next.1
            ),
            false,
        );
    };
    let (cols, rows) = hover();
    let stop = (cols.max(1), rows.max(1));

    rsx! {
        div { id: editor.id("insert-menu"), class: "popover insert-menu", onmousedown: |e| e.stop_propagation(),
            div { class: "menu-heading", id: editor.id("table-size"),
                if cols > 0 { "Table {cols} × {rows}" } else { "Table" }
            }
            div {
                class: "grid-picker",
                role: "grid",
                "aria-labelledby": editor.id("table-size"),
                onmouseleave: move |_| hover.set((0, 0)),
                onkeydown: keys,
                for r in 1..=PICKER.1 {
                    for c in 1..=PICKER.0 {
                        button {
                            r#type: "button",
                            key: "{r}-{c}",
                            "data-cell": "{c}x{r}",
                            class: if c <= cols && r <= rows { "on" } else { "" },
                            tabindex: if (c, r) == stop { "0" } else { "-1" },
                            title: "{c} × {r}",
                            "aria-label": "Table with {c} columns and {r} rows",
                            onmouseenter: move |_| hover.set((c, r)),
                            onfocus: move |_| hover.set((c, r)),
                            onclick: move |_| insert(NewBlock::Table {
                                columns: c,
                                rows: r - 1,
                                header: true,
                            }),
                        }
                    }
                }
            }
            if can_upload || !images.is_empty() {
                div { class: "menu-heading", "Image" }
                label { class: "menu-check",
                    input {
                        r#type: "checkbox",
                        checked: figure(),
                        onchange: move |e| figure.set(e.checked()),
                    }
                    " As a figure, with a caption"
                }
            }
            for path in images {
                button {
                    r#type: "button",
                    key: "{path}",
                    class: "menu-item",
                    "data-image": "{path}",
                    onclick: move |_| insert(NewBlock::Image {
                        path: editor.file_ref(&path),
                        figure: figure(),
                    }),
                    "{path}"
                }
            }
            if can_upload {
                button {
                    r#type: "button",
                    id: editor.id("upload-image"),
                    class: "menu-item",
                    onclick: move |_| {
                        document::eval(&format!("document.getElementById({:?})?.click();", editor.id("image-input")));
                    },
                    "Upload an image…"
                }
                input {
                    id: editor.id("image-input"),
                    r#type: "file",
                    accept: "image/*",
                    tabindex: "-1",
                    "aria-hidden": "true",
                    style: "display: none",
                    onchange: upload,
                }
            }
            div { class: "menu-sep" }
            button {
                r#type: "button",
                id: editor.id("insert-pagebreak"),
                class: "menu-item",
                onclick: move |_| insert(NewBlock::PageBreak),
                "Page break"
            }
        }
    }
}

#[component]
pub fn LinkMenu(disabled: bool) -> Element {
    let editor = use_context::<Editor>();
    let open = (editor.popover)() == Some(Popover::Link);
    rsx! {
        div { class: "menu-anchor fmt-link",
            button {
                r#type: "button",
                id: editor.id("link"),
                class: if open { "on" } else { "" },
                disabled,
                title: "Link the selection, or insert a link (Ctrl+K)",
                "aria-label": "Link",
                "aria-haspopup": "dialog",
                "aria-expanded": "{open}",
                onclick: move |_| editor.toggle(Popover::Link),
                {crate::icons::link()}
                span { class: "fmt-label", "Link" }
            }
            if open {
                LinkPopover {}
            }
        }
    }
}

#[component]
fn LinkPopover() -> Element {
    let editor = use_context::<Editor>();
    // The selection's link, when it has one.
    let existing = use_hook(|| {
        let rich = editor.rich.peek();
        rich.model.link_at(rich.sel)
    });
    let mut url = use_signal(|| existing.clone().unwrap_or_default());
    let select_existing = existing.is_some();
    let apply = move |target: Option<String>| {
        editor.command(Command::SetLink(target));
        editor.close_popover(true);
    };
    rsx! {
        div {
            class: "popover link-menu",
            role: "dialog",
            "aria-label": "Link",
            // The URL field takes the focus (the toolbar otherwise keeps it in the editor).
            onmousedown: |e| e.stop_propagation(),
            label { r#for: editor.id("link-url"), "Link to" }
            input {
                id: editor.id("link-url"),
                r#type: "url",
                // Focused as it is created: keys typed right after Ctrl+K land here, not in the
                // text. An existing link is selected, for typing to replace it. (Without
                // scrolling: in a host's panel that clips, the field may not be placed yet, and
                // focusing it would scroll the panel's content sideways.)
                onmounted: move |_| {
                    let select = if select_existing { "e.select();" } else { "" };
                    document::eval(&format!(
                        "{{ const e = document.getElementById({:?}); if (e) {{ e.focus({{ preventScroll: true }}); {select} }} }}",
                        editor.id("link-url")
                    ));
                },
                placeholder: "https://…",
                value: "{url}",
                oninput: move |e| url.set(e.value()),
                onkeydown: move |e| {
                    if e.key() == Key::Enter {
                        e.prevent_default();
                        apply(Some(url()));
                    }
                },
            }
            button { r#type: "button", id: editor.id("link-apply"), onclick: move |_| apply(Some(url())), "Apply" }
            if existing.is_some() {
                button { r#type: "button", id: editor.id("link-remove"), onclick: move |_| apply(None), "Remove link" }
            }
        }
    }
}
