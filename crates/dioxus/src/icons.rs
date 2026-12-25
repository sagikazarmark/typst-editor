//! The toolbar's icons: drawn on a 16-unit grid with one 1.5-unit stroke in the text colour.

use dioxus::prelude::*;

fn icon(body: Element) -> Element {
    rsx! {
        svg {
            class: "icon",
            width: "16",
            height: "16",
            "viewBox": "0 0 16 16",
            fill: "none",
            stroke: "currentColor",
            "stroke-width": "1.5",
            "stroke-linecap": "round",
            "stroke-linejoin": "round",
            "aria-hidden": "true",
            "focusable": "false",
            {body}
        }
    }
}

pub(crate) fn undo() -> Element {
    icon(rsx! { path { d: "M4 6.5h6a3.25 3.25 0 0 1 0 6.5H7.5M6.5 4 4 6.5 6.5 9" } })
}

pub(crate) fn redo() -> Element {
    icon(rsx! { path { d: "M12 6.5H6A3.25 3.25 0 0 0 6 13h2.5M9.5 4 12 6.5 9.5 9" } })
}

pub(crate) fn outdent() -> Element {
    icon(rsx! { path { d: "M7.5 4.5h5.5M7.5 8h5.5M7.5 11.5h5.5M5 6 3 8l2 2" } })
}

pub(crate) fn indent() -> Element {
    icon(rsx! { path { d: "M7.5 4.5h5.5M7.5 8h5.5M7.5 11.5h5.5M3 6l2 2-2 2" } })
}

pub(crate) fn bullets() -> Element {
    icon(rsx! {
        path { d: "M6.5 4.5h6.5M6.5 8h6.5M6.5 11.5h6.5" }
        circle { cx: "3.5", cy: "4.5", r: ".6", fill: "currentColor" }
        circle { cx: "3.5", cy: "8", r: ".6", fill: "currentColor" }
        circle { cx: "3.5", cy: "11.5", r: ".6", fill: "currentColor" }
    })
}

pub(crate) fn numbers() -> Element {
    icon(rsx! {
        path { d: "M7 4.5h6M7 8h6M7 11.5h6" }
        path { d: "M2.75 3.25 3.75 2.75v3.5M2.6 9.25a1 1 0 1 1 1.6.8L2.6 11.75h1.9", "stroke-width": "1.1" }
    })
}

/// Decorative down chevron. Label the surrounding control.
pub fn chevron() -> Element {
    icon(rsx! { path { d: "M4.5 6.5 8 10l3.5-3.5" } })
}

/// Decorative close symbol. Label the surrounding control.
pub fn close() -> Element {
    icon(rsx! { path { d: "M4.5 4.5l7 7M11.5 4.5l-7 7" } })
}

pub(crate) fn minus() -> Element {
    icon(rsx! { path { d: "M4 8h8" } })
}

pub(crate) fn plus() -> Element {
    icon(rsx! { path { d: "M4 8h8M8 4v8" } })
}

/// Decorative help symbol. Label the surrounding control.
pub fn help() -> Element {
    icon(rsx! {
        circle { cx: "8", cy: "8", r: "6.25" }
        path { d: "M6.3 6.3a1.75 1.75 0 1 1 2.5 1.6c-.5.25-.8.6-.8 1.1v.3" }
        circle { cx: "8", cy: "11.4", r: ".5", fill: "currentColor", stroke: "none" }
    })
}

pub(crate) fn link() -> Element {
    icon(rsx! {
        path { d: "M6.75 9.25a2.5 2.5 0 0 0 3.55 0l2-2a2.5 2.5 0 0 0-3.55-3.55l-.6.6M9.25 6.75a2.5 2.5 0 0 0-3.55 0l-2 2a2.5 2.5 0 0 0 3.55 3.55l.6-.6" }
    })
}

pub(crate) fn more() -> Element {
    icon(rsx! {
        circle { cx: "3.5", cy: "8", r: ".9", fill: "currentColor", stroke: "none" }
        circle { cx: "8", cy: "8", r: ".9", fill: "currentColor", stroke: "none" }
        circle { cx: "12.5", cy: "8", r: ".9", fill: "currentColor", stroke: "none" }
    })
}
