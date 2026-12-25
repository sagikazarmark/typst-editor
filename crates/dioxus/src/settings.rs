//! Document settings (the preamble's `#set page/text/par` rules) and the ruler over the pages.

use dioxus::prelude::*;
use typst_editor_model::editor::{Command, parse_string, quote_string};
use typst_editor_model::rules::{Margins, is_length, length_pt};

use crate::{Editor, Popover};

type Args = Option<Vec<(String, String)>>;

fn get(args: &Args, name: &str) -> Option<String> {
    args.as_ref()?
        .iter()
        .find(|(n, _)| n == name)
        .map(|(_, v)| v.clone())
}

fn set_rule(editor: Editor, func: &str, name: &str, value: Option<String>) {
    editor.command(Command::SetRuleArg {
        func: func.into(),
        name: name.into(),
        value,
    });
}

/// A length as typed, the way Typst writes it: `2 cm` is `2cm`, and a bare number takes `unit`.
/// None if it is not a length.
pub fn normalize_length(typed: &str, unit: &str) -> Option<String> {
    let v: String = typed.split_whitespace().collect();
    let v = v.replace(',', ".");
    let v = if v.parse::<f64>().is_ok_and(f64::is_finite) {
        format!("{v}{unit}")
    } else {
        v.to_lowercase()
    };
    is_length(&v).then_some(v)
}

const PAPERS: [(&str, &str); 6] = [
    ("A4", "a4"),
    ("A5", "a5"),
    ("A3", "a3"),
    ("US Letter", "us-letter"),
    ("US Legal", "us-legal"),
    ("Slides 16:9", "presentation-16-9"),
];

const NUMBERINGS: [(&str, &str); 4] = [
    ("1, 2, 3", "1"),
    ("1 / 3", "1 / 1"),
    ("i, ii, iii", "i"),
    ("a, b, c", "a"),
];

/// A typed field for one argument of a rule.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    /// A length or ratio (`2cm`, `1.2em`); a bare number takes the unit.
    Length(&'static str),
    /// A string (`"en"`).
    Text,
    /// A string from a list; the empty choice removes the argument.
    Choice(&'static [(&'static str, &'static str)]),
    /// `true`, or removed.
    Flag,
    /// A whole number of at least one; one removes the argument.
    Count,
}

/// The toolbar's button for the document settings. The dialog itself comes with the visual
/// editor (`SettingsDialog`), so the setup band's "Settings…" opens it without this button.
#[component]
pub fn DocumentSettings() -> Element {
    let editor = use_context::<Editor>();
    let open = (editor.popover)() == Some(Popover::Settings);
    let disabled = (editor.mode)() != crate::Mode::Rich;

    rsx! {
        div { class: "menu-anchor",
            button {
                r#type: "button",
                id: editor.id("settings"),
                class: if open { "on" } else { "" },
                disabled,
                title: "Page size and margins, fonts, paragraph spacing",
                "aria-haspopup": "dialog",
                "aria-expanded": "{open}",
                onclick: move |_| editor.toggle(Popover::Settings),
                "Document…"
            }
        }
    }
}

/// The document settings dialog, while it is open (whichever button opened it).
#[component]
pub(crate) fn SettingsDialog() -> Element {
    let editor = use_context::<Editor>();
    if (editor.popover)() != Some(Popover::Settings) {
        return rsx! {};
    }
    // A menu anchor: a click in the dialog is not a click outside the editor's popovers.
    rsx! {
        div { class: "menu-anchor", SettingsPopover {} }
    }
}

#[component]
fn SettingsPopover() -> Element {
    let editor = use_context::<Editor>();
    // The font families the project can use, for the font field's suggestions.
    let mut fonts = use_signal(Vec::<String>::new);
    use_hook(move || {
        spawn(async move {
            if let Some(driver) = editor.live()
                && let Some(names) = driver.read(crate::engine::font_families).await
            {
                fonts.set(names);
            }
        });
    });
    let rich = editor.rich.read();
    let page = rich.model.rule("page");
    let text = rich.model.rule("text");
    let par = rich.model.rule("par");
    let template = rich.model.has_template();
    drop(rich);
    let margin = get(&page, "margin");
    let margins = margin
        .as_deref()
        .map_or(Some(Margins::default()), Margins::parse);
    // What an unset field means: Typst's default, or whatever the template sets.
    let default = move |d: &'static str| if template { "template's" } else { d };

    rsx! {
        div { class: "dialog-backdrop", onclick: move |_| editor.close_popover(true) }
        div {
            class: "popover settings dialog",
            role: "dialog",
            "aria-modal": "true",
            "aria-labelledby": editor.id("settings-title"),
            onmousedown: |e| e.stop_propagation(),
            div { class: "dialog-head",
                h2 { id: editor.id("settings-title"), "Document settings" }
                button {
                    r#type: "button",
                    id: editor.id("settings-close"),
                    class: "dialog-close",
                    title: "Close (Esc)",
                    "aria-label": "Close",
                    onclick: move |_| editor.close_popover(true),
                    {crate::icons::close()}
                }
            }
            if template {
                p { class: "settings-note",
                    "This document uses a template. Empty fields keep what the template sets."
                }
            }
            div { class: "menu-heading", "Page" }
            div { class: "settings-grid",
                {setting(editor, "page", "paper", "Paper", Kind::Choice(&PAPERS), &page, default("A4"))}
                {setting(editor, "page", "flipped", "Landscape", Kind::Flag, &page, "")}
                {setting(editor, "page", "columns", "Columns", Kind::Count, &page, "")}
                {setting(editor, "page", "numbering", "Page numbers", Kind::Choice(&NUMBERINGS), &page, default("None"))}
                span { class: "settings-label", "Margins" }
                match margins {
                    Some(m) => rsx! {
                        div { class: "margins",
                            for side in ["top", "bottom", "left", "right"] {
                                MarginField { key: "{side}", side, margins: m.clone(), placeholder: default("2.5cm") }
                            }
                        }
                    },
                    None => rsx! {
                        code { class: "field-code", title: "Set in the source: {margin.clone().unwrap_or_default()}",
                            "{margin.clone().unwrap_or_default()}"
                        }
                    },
                }
            }
            div { class: "menu-heading", "Text" }
            div { class: "settings-grid",
                {setting(editor, "text", "font", "Font", Kind::Text, &text, default("Libertinus Serif"))}
                {setting(editor, "text", "size", "Size", Kind::Length("pt"), &text, default("11pt"))}
                {setting(editor, "text", "lang", "Language", Kind::Text, &text, default("en"))}
            }
            datalist { id: editor.id("font-families"),
                for f in fonts() {
                    option { key: "{f}", value: "{f}" }
                }
            }
            div { class: "menu-heading", "Paragraphs" }
            div { class: "settings-grid",
                {setting(editor, "par", "justify", "Justify", Kind::Flag, &par, "")}
                {setting(editor, "par", "leading", "Line spacing", Kind::Length("em"), &par, default("0.65em"))}
                {setting(editor, "par", "spacing", "Paragraph spacing", Kind::Length("em"), &par, default("1.2em"))}
                {setting(editor, "par", "first-line-indent", "First-line indent", Kind::Length("em"), &par, default("0pt"))}
            }
        }
    }
}

fn setting(
    editor: Editor,
    func: &'static str,
    name: &'static str,
    label: &'static str,
    kind: Kind,
    args: &Args,
    placeholder: &'static str,
) -> Element {
    let value = get(args, name);
    let id = editor.id(&format!("set-{func}-{name}"));
    let input = match kind {
        Kind::Length(unit) => {
            let shown = value.clone().unwrap_or_default();
            if value.as_deref().is_some_and(|v| !is_length(v)) {
                return read_only(label, &id, &shown);
            }
            return rsx! {
                LengthField { id, label, value: shown, unit, placeholder,
                    on_set: move |v| set_rule(editor, func, name, v),
                }
            };
        }
        Kind::Text => {
            let text = match &value {
                None => String::new(),
                Some(v) => match parse_string(v) {
                    Some(t) => t,
                    None => return read_only(label, &id, v),
                },
            };
            rsx! {
                input {
                    id: "{id}",
                    r#type: "text",
                    placeholder: "{placeholder}",
                    list: if name == "font" { "font-families" } else { "" },
                    value: "{text}",
                    onchange: move |e| {
                        let v = e.value().trim().to_owned();
                        set_rule(editor, func, name, (!v.is_empty()).then(|| quote_string(&v)));
                    },
                }
            }
        }
        Kind::Choice(options) => {
            let current = match &value {
                None => String::new(),
                Some(v) => match parse_string(v) {
                    Some(t) => t,
                    None => return read_only(label, &id, v),
                },
            };
            let known = current.is_empty() || options.iter().any(|(_, v)| *v == current);
            rsx! {
                select {
                    id: "{id}",
                    onchange: move |e| {
                        let v = e.value();
                        set_rule(editor, func, name, (!v.is_empty()).then(|| quote_string(&v)));
                    },
                    option { value: "", selected: current.is_empty(), {default_label(placeholder)} }
                    for (text, v) in options.iter() {
                        option { key: "{v}", value: "{v}", selected: *v == current, "{text}" }
                    }
                    if !known {
                        option { value: "{current}", selected: true, "{current}" }
                    }
                }
            }
        }
        Kind::Flag => {
            let on = match value.as_deref().map(str::trim) {
                None | Some("false") => false,
                Some("true") => true,
                Some(v) => return read_only(label, &id, v),
            };
            rsx! {
                input {
                    id: "{id}",
                    r#type: "checkbox",
                    checked: on,
                    onchange: move |e| {
                        set_rule(editor, func, name, e.checked().then(|| "true".to_owned()));
                    },
                }
            }
        }
        Kind::Count => {
            let n = match value.as_deref().map(str::trim) {
                None => 1,
                Some(v) => match v.parse::<usize>() {
                    Ok(n) => n,
                    Err(_) => return read_only(label, &id, v),
                },
            };
            rsx! {
                input {
                    id: "{id}",
                    r#type: "number",
                    min: "1",
                    max: "6",
                    value: "{n}",
                    onchange: move |e| {
                        if let Ok(n) = e.value().trim().parse::<usize>() {
                            set_rule(editor, func, name, (n > 1).then(|| n.to_string()));
                        }
                    },
                }
            }
        }
    };
    rsx! {
        label { r#for: "{id}", "{label}" }
        {input}
    }
}

fn read_only(label: &str, id: &str, code: &str) -> Element {
    rsx! {
        label { r#for: "{id}", "{label}" }
        code { id: "{id}", class: "field-code", title: "Set in the source: {code}", "{code}" }
    }
}

/// The empty choice of a list: what leaving it unset means.
fn default_label(placeholder: &str) -> String {
    match placeholder {
        "" => "Default".into(),
        "template's" => "From the template".into(),
        "None" => "None".into(),
        d => format!("Default ({d})"),
    }
}

/// A length, checked as it is set: a mistake shows under the field and leaves the document as
/// it was.
#[component]
fn LengthField(
    id: String,
    label: &'static str,
    value: String,
    unit: &'static str,
    placeholder: &'static str,
    on_set: EventHandler<Option<String>>,
) -> Element {
    let mut error = use_signal(|| None::<String>);
    let error_id = format!("{id}-error");
    rsx! {
        label { r#for: "{id}", "{label}" }
        input {
            id: "{id}",
            r#type: "text",
            placeholder,
            value: "{value}",
            "aria-invalid": "{error().is_some()}",
            "aria-describedby": if error().is_some() { error_id.clone() } else { String::new() },
            onchange: move |e| {
                let typed = e.value();
                if typed.trim().is_empty() {
                    error.set(None);
                    on_set.call(None);
                } else if let Some(v) = normalize_length(&typed, unit) {
                    error.set(None);
                    on_set.call(Some(v));
                } else {
                    error.set(Some(format!("“{}” is not a length. Try 2cm, 11pt or 1.2em.", typed.trim())));
                }
            },
        }
        if let Some(text) = error() {
            p { id: "{error_id}", class: "field-error", role: "alert", "{text}" }
        }
    }
}

/// One side of the page margins.
#[component]
fn MarginField(side: &'static str, margins: Margins, placeholder: &'static str) -> Element {
    let editor = use_context::<Editor>();
    let value = match side {
        "top" => margins.top.clone(),
        "right" => margins.right.clone(),
        "bottom" => margins.bottom.clone(),
        _ => margins.left.clone(),
    };
    let label = match side {
        "top" => "Top",
        "right" => "Right",
        "bottom" => "Bottom",
        _ => "Left",
    };
    rsx! {
        div { class: "margin-side",
            LengthField {
                id: "set-page-margin-{side}",
                label,
                value: value.unwrap_or_default(),
                unit: "cm",
                placeholder,
                on_set: move |v| {
                    let mut m = margins.clone();
                    match side {
                        "top" => m.top = v,
                        "right" => m.right = v,
                        "bottom" => m.bottom = v,
                        _ => m.left = v,
                    }
                    set_margins(editor, &m);
                },
            }
        }
    }
}

const CM: f64 = 72.0 / 2.54;
const MM: f64 = 72.0 / 25.4;

#[derive(Clone, Copy, PartialEq)]
struct Drag {
    left: bool,
    /// Where the drag started (client x) and the margin then, in points.
    x0: f64,
    pt0: f64,
    pt: f64,
}

/// A ruler for the first page: centimetres, the left and right margins (when the document says
/// what they are), and handles to drag them.
#[component]
pub fn Ruler(width_pt: f64, height_pt: f64, zoom: f64) -> Element {
    let editor = use_context::<Editor>();
    let mut drag = use_signal(|| None::<Drag>);
    let template = editor.rich.read().model.has_template();
    let margins = page_margins(editor);
    // Typst's default margins: 2.5/21 of the shorter side. Under a template, an unset side may
    // be anything.
    let default = (2.5 / 21.0) * width_pt.min(height_pt);
    let side = |s: &Option<String>| match s {
        None if template => None,
        None => Some(default),
        Some(v) => length_pt(v),
    };
    let left = margins.as_ref().and_then(|m| side(&m.left));
    let right = margins.as_ref().and_then(|m| side(&m.right));
    let (left, right) = match drag() {
        Some(d) if d.left => (Some(d.pt), right),
        Some(d) => (left, Some(d.pt)),
        None => (left, right),
    };
    let w = width_pt * zoom;
    let cm = CM * zoom;
    // Allow 8px per digit at 11px and a gap. Labels are centred on their ticks.
    let digits = ((width_pt / CM) as usize).to_string().len();
    let spacing = 8.0 * digits as f64 + 4.0;
    let step = if cm >= spacing {
        1
    } else if 2.0 * cm >= spacing {
        2
    } else {
        5
    };
    let last = ((w - spacing / 2.0) / cm) as usize;
    let max = width_pt / 2.0 - CM;

    let start = move |is_left: bool, pt: f64| {
        move |e: MouseEvent| {
            e.prevent_default();
            drag.set(Some(Drag {
                left: is_left,
                x0: e.client_coordinates().x,
                pt0: pt,
                pt,
            }));
        }
    };
    // The arrow keys move a margin by a millimetre (a centimetre with Shift).
    let nudge = move |is_left: bool, pt: f64| {
        move |e: KeyboardEvent| {
            let step = if e.modifiers().shift() { 10.0 } else { 1.0 } * MM;
            // The left handle moves right as its margin grows; the right one, left.
            let grow = match e.key() {
                Key::ArrowRight => is_left,
                Key::ArrowLeft => !is_left,
                _ => return,
            };
            e.prevent_default();
            let pt = if grow { pt + step } else { pt - step };
            let pt = (pt.clamp(0.0, max) / MM).round() * MM;
            let mut m = page_margins(editor).unwrap_or_default();
            let v = Some(format_cm(pt));
            if is_left {
                m.left = v;
            } else {
                m.right = v;
            }
            set_margins(editor, &m);
        }
    };
    let finish = move |_| {
        let Some(d) = drag() else {
            return;
        };
        drag.set(None);
        if (d.pt - d.pt0).abs() < 0.01 {
            return;
        }
        let mut m = page_margins(editor).unwrap_or_default();
        let v = Some(format_cm(d.pt));
        if d.left {
            m.left = v;
        } else {
            m.right = v;
        }
        set_margins(editor, &m);
    };

    rsx! {
        div {
            class: "ruler",
            id: editor.id("ruler"),
            style: "width: {w}px; --cm: {cm}px",
            for i in (step..=last).step_by(step) {
                span { key: "{i}", class: "ruler-num", style: "left: {i as f64 * cm}px", "{i}" }
            }
            if let Some(l) = left {
                div { class: "ruler-margin", style: "left: 0; width: {l * zoom}px" }
                div {
                    class: "ruler-handle",
                    id: editor.id("ruler-left"),
                    title: "Left margin: {format_cm(l)}",
                    style: "left: {l * zoom}px",
                    tabindex: "0",
                    role: "slider",
                    "aria-label": "Left margin",
                    "aria-valuemin": "0",
                    "aria-valuemax": "{(max / MM).round()}",
                    "aria-valuenow": "{(l / MM).round()}",
                    "aria-valuetext": "{format_cm(l)}",
                    onmousedown: start(true, l),
                    onkeydown: nudge(true, l),
                }
            }
            if let Some(r) = right {
                div { class: "ruler-margin", style: "right: 0; width: {r * zoom}px" }
                div {
                    class: "ruler-handle",
                    id: editor.id("ruler-right"),
                    title: "Right margin: {format_cm(r)}",
                    style: "left: {w - r * zoom}px",
                    tabindex: "0",
                    role: "slider",
                    "aria-label": "Right margin",
                    "aria-valuemin": "0",
                    "aria-valuemax": "{(max / MM).round()}",
                    "aria-valuenow": "{(r / MM).round()}",
                    "aria-valuetext": "{format_cm(r)}",
                    onmousedown: start(false, r),
                    onkeydown: nudge(false, r),
                }
            }
            if let Some(d) = drag() {
                div { class: "ruler-tip",
                    style: if d.left { format!("left: {}px", d.pt * zoom) } else { format!("left: {}px", w - d.pt * zoom) },
                    "{format_cm(d.pt)}"
                }
                // Catches the pointer anywhere while dragging.
                div {
                    class: "drag-overlay",
                    onmousemove: move |e| {
                        let dx = (e.client_coordinates().x - d.x0) / zoom;
                        let pt = if d.left { d.pt0 + dx } else { d.pt0 - dx };
                        // Whole millimetres.
                        let pt = (pt.clamp(0.0, max) / MM).round() * MM;
                        drag.set(Some(Drag { pt, ..d }));
                    },
                    onmouseup: finish,
                    onmouseleave: finish,
                }
            }
        }
    }
}

/// The margins the page rule sets (none: all default); None if they have no fixed sides.
fn page_margins(editor: Editor) -> Option<Margins> {
    let page = editor.rich.read().model.rule("page");
    get(&page, "margin").map_or(Some(Margins::default()), |m| Margins::parse(&m))
}

/// Points as centimetres to the millimetre: `2.5cm`, `3cm`.
fn format_cm(pt: f64) -> String {
    let mm = (pt / MM).round();
    let cm = mm / 10.0;
    if mm % 10.0 == 0.0 {
        format!("{cm:.0}cm")
    } else {
        format!("{cm:.1}cm")
    }
}

/// Set the page margins, changing only the sides that changed in the dictionary written now.
fn set_margins(editor: Editor, m: &Margins) {
    let page = editor.rich.read().model.rule("page");
    set_rule(
        editor,
        "page",
        "margin",
        m.edit_of(get(&page, "margin").as_deref()),
    );
}
