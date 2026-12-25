---
name: Typst Editor
description: A WYSIWYG editor for real Typst documents; a quiet contemporary shell around registered plates.
colors:
  ink: "#17181c"
  ink-secondary: "#5a5d66"
  ink-tertiary: "#6c6f78"
  paper: "#ffffff"
  chrome-bg: "#fbfbfc"
  chrome-line: "#e6e6eb"
  chrome-hover: "#efeff3"
  line: "#dcdce2"
  line-soft: "#ececf0"
  hover: "#f0f0f4"
  panel: "#f6f6f8"
  ground: "#f2f2f5"
  ground-warm: "#f7f4f4"
  ground-green: "#eef3f0"
  periwinkle: "#3d43a8"
  periwinkle-deep: "#2a2f86"
  periwinkle-focus: "#5b62d9"
  on-tint: "#ebecfb"
  on-ink: "#2f348f"
  code-bg: "#f6f6f8"
  code-line: "#e3e3e9"
  code-ink: "#50535c"
  warn-bg: "#fdf6e3"
  warn-line: "#f0e2b8"
  warn: "#7a5a0c"
  bad-bg: "#fdeeee"
  bad-line: "#f4cfcf"
  bad: "#b42318"
  edited: "#d08a12"
  live: "#3aa66a"
  crop-mark: "#9a9aa3"
typography:
  ui:
    fontFamily: "Geist, system-ui, sans-serif"
    fontSize: "14px"
    fontWeight: 400
    lineHeight: 1.4
  control:
    fontFamily: "Geist, system-ui, sans-serif"
    fontSize: "14px"
    fontWeight: 500
    lineHeight: 1.4
  title:
    fontFamily: "Geist, system-ui, sans-serif"
    fontSize: "16px"
    fontWeight: 600
    lineHeight: 1.4
    letterSpacing: "-0.01em"
  section:
    fontFamily: "Geist, system-ui, sans-serif"
    fontSize: "13.5px"
    fontWeight: 600
    lineHeight: 1.4
  panel:
    fontFamily: "Geist, system-ui, sans-serif"
    fontSize: "13px"
    fontWeight: 400
    lineHeight: 1.4
  label:
    fontFamily: "Geist, system-ui, sans-serif"
    fontSize: "12px"
    fontWeight: 600
    lineHeight: 1.4
  meta:
    fontFamily: "Geist, system-ui, sans-serif"
    fontSize: "12px"
    fontWeight: 500
    lineHeight: 1.4
  document:
    fontFamily: "Libertinus Serif, Georgia, serif"
    fontSize: "16px"
    fontWeight: 400
    lineHeight: 1.55
  code:
    fontFamily: "DejaVu Sans Mono, ui-monospace, monospace"
    fontSize: "13px"
    fontWeight: 400
    lineHeight: "19px"
rounded:
  control: "6px"
  surface: "10px"
  dialog: "12px"
  pill: "999px"
spacing:
  bar-x: "0.75rem"
  editor-y: "1.5rem"
  editor-x: "2rem"
  page-gap: "3rem"
components:
  button-ghost:
    backgroundColor: "transparent"
    textColor: "{colors.ink}"
    typography: "{typography.control}"
    rounded: "{rounded.control}"
    padding: "0.25rem 0.6rem"
    height: "2rem"
  button-ghost-hover:
    backgroundColor: "{colors.hover}"
  button-on:
    backgroundColor: "{colors.on-tint}"
    textColor: "{colors.on-ink}"
    rounded: "{rounded.control}"
  button-quiet:
    backgroundColor: "{colors.paper}"
    textColor: "{colors.ink}"
    typography: "{typography.control}"
    rounded: "{rounded.control}"
    padding: "0.2rem 0.6rem"
  save-primary:
    backgroundColor: "{colors.ink}"
    textColor: "{colors.paper}"
    rounded: "{rounded.control}"
    padding: "0.25rem 0.7rem"
  view-switch-thumb:
    backgroundColor: "{colors.paper}"
    textColor: "{colors.ink}"
    rounded: "{rounded.control}"
    padding: "0.15rem 0.75rem"
    height: "1.75rem"
  status-chip:
    backgroundColor: "transparent"
    textColor: "{colors.ink-secondary}"
    typography: "{typography.meta}"
    rounded: "{rounded.pill}"
    padding: "0.2rem 0.55rem"
  status-chip-stale:
    backgroundColor: "{colors.bad-bg}"
    textColor: "{colors.bad}"
    rounded: "{rounded.pill}"
  input:
    backgroundColor: "{colors.paper}"
    textColor: "{colors.ink}"
    rounded: "{rounded.control}"
    padding: "0.3rem 0.5rem"
  popover:
    backgroundColor: "{colors.paper}"
    textColor: "{colors.ink}"
    typography: "{typography.panel}"
    rounded: "{rounded.surface}"
    padding: "0.35rem"
  menu-item:
    backgroundColor: "transparent"
    textColor: "{colors.ink}"
    rounded: "{rounded.control}"
    padding: "0.4rem 0.55rem"
  setup-panel:
    backgroundColor: "{colors.panel}"
    textColor: "{colors.ink}"
    typography: "{typography.panel}"
    rounded: "{rounded.surface}"
    padding: "0.6rem 0.6rem 0.6rem 0.9rem"
  opaque-block:
    backgroundColor: "{colors.code-bg}"
    textColor: "{colors.code-ink}"
    rounded: "{rounded.control}"
    padding: "0.3em 0.6em"
---

# Design System: Typst Editor

## Overview

**Creative North Star: "Plate"**

The rendered pages are registered plates, as in a design annual's plate section: each one lies on a quiet stock, carries a soft layered shadow, and has crop marks just outside its four corners. The stock drifts warm at its top-left corner and green at its bottom-right, faintly enough that it reads as paper rather than as a gradient. That is the system's one signature, and everything around it stays out of its way.

The shell is contemporary and dense, an Operate-mode tool surface. One grotesque (Geist) runs the whole interface; the document itself is set in its own Typst face (Libertinus Serif) in the rich editor, so the writer's text never looks like interface. Controls are ghosts: no edge at rest, a grey tint on hover, a periwinkle tint when on. Depth is soft and layered, never hard. One ink (#17181c) and one periwinkle accent carry all emphasis.

The only primary-weight object in the shell is Save, and only while the document has unsaved edits: then the split button fills with ink. At rest it is a quiet outlined pair.

**Key Characteristics:**
- Crop-marked plates on a two-tone drifting stock are the signature; nothing else is decorative.
- Ghost controls: edge on hover only, state as a tint (periwinkle on a pale periwinkle wash).
- One grotesque for the interface, the document's own serif for the document, one mono for source.
- Soft layered shadows (a 1px hairline ring plus two diffuse drops), 6px controls, 10px surfaces.
- Two working palettes, chrome (top bar) and paper (everything else), mapped onto the same working names.
- Authored SVG icons on a 16-unit grid with a single 1.5 stroke in currentColor.

## Colors

A near-monochrome cool-grey system with one periwinkle accent, two quiet signal colours (amber for edited, green for live) and tinted warn/error washes.

### Primary
- **Plate Periwinkle** (periwinkle): links, the caret, ruler margin handles, the labels on opaque blocks, the "add" list action. Its deeper step (periwinkle-deep) is the ruler handle on hover; the lighter step (periwinkle-focus) is the focus ring and focused-input border.
- **Periwinkle Wash** (on-tint, with on-ink text): the "on" state of any toggle, segmented button, selected menu item or grid-picker cell. State is a tint, never a border or fill of the accent itself.

### Neutral
- **Registration Ink** (ink): all primary text in both palettes, the wordmark, and the filled Save button while edits are unsaved.
- **Secondary Ink** (ink-secondary): labels in forms, help text, inactive view-switch labels, zoom readout, status text.
- **Tertiary Ink** (ink-tertiary): line numbers, menu section titles, the "Saved" state, comments and phantoms in the rich editor. It is the lightest text the system allows (5.0:1 on paper, 4.65:1 on panel).
- **Paper** (paper): the editor pane, popovers, dialogs, inputs, quiet buttons, the page plates, the floating preview bar.
- **Chrome** (chrome-bg, chrome-line, chrome-hover): the top bar and the hairlines that divide the workspace's panes.
- **Lines** (line, line-soft): line is input and popover-level borders; line-soft is inner dividers (menu separators, gutter, diagnostics rows, dialog sections).
- **Panel** (panel): the borderless document-setup row and template-fields block.
- **Stock** (ground, ground-warm, ground-green): the preview's backdrop; the warm and green steps are radial drifts from opposite corners.
- **Crop Mark** (crop-mark): the hairline registration marks around each plate, drawn inside an SVG border image.

### Signal
- **Edited Amber** (edited): a 6px dot before "Edited". Never text.
- **Live Green** (live): a 6px dot in the status chip when the preview is current. Never text.
- **Warn** (warn on warn-bg, warn-line): notices and warning diagnostics; also label references in the rich editor.
- **Error** (bad on bad-bg, bad-line): error notices, error diagnostics, the stale status chip and the "paused" note over the pages.

### Named Rules
**The Tint-Not-Fill Rule.** An "on" control is a pale periwinkle wash with periwinkle-ink text. The only filled control is the unsaved Save button, filled with ink, not accent.

**The Two Palettes Rule.** The top bar draws from the chrome set and everything else, its own popovers included, from the paper set, through the same working names (ink, line, hover, on). A new region picks one set; it never mixes literals from both.

## Typography

**Interface Font:** Geist (variable; system-ui, sans-serif fallback)
**Document Font:** Libertinus Serif (Georgia, serif fallback); New Computer Modern Math for inline math atoms
**Mono Font:** DejaVu Sans Mono (ui-monospace fallback)

**Character:** A crisp contemporary grotesque for every control, against the document's own book serif in the writing surface. The serif belongs to the document, so the rich editor feels like the page and the chrome feels like a tool.

### Hierarchy
- **Title** (600, 16px, -0.01em): dialog headings only.
- **Section** (600, 13.5px): section heads inside the settings dialog, separated by a line-soft rule.
- **UI / Control** (400 / 500, 14px, 1.4): the base for bars; controls and menu items take 450 to 500, the wordmark 650 at -0.015em.
- **Panel** (400, 13px, 1.4): popovers, the setup row, template fields, diagnostics, the stale note.
- **Label / Meta** (600 or 500, 12px): the setup title, menu section titles (500, tertiary ink), status text, keyboard hints, form notes and field errors. Numbers in status, zoom, ruler and kbd use tabular figures.
- **Document** (400, 16px, 1.55): the rich editor's body, with headings at 1.6em, 1.3em and 1.1em; it follows the document's own settings where it can.
- **Code** (400, 13px/19px): the source view and its gutter; 12px for code snippets in fields and opaque blocks.

### Named Rules
**The Document Owns Its Face Rule.** Libertinus Serif appears only for document content in the rich editor. Every control, label and panel is Geist, including labels that sit inside the editor (opaque-block kinds, named content holes).

**The Sentence-Case Label Rule.** Labels are sentence case at normal tracking. The opaque-block kind ("math", "table") is the smallest label, 11.5px/600 in periwinkle, and it names what the block is; it is not an eyebrow over a heading.

## Layout

A full-height app: a top bar (chrome), a format bar (paper), then the workspace, with notices and diagnostics as full-width bands. The workspace splits into the editor pane (42% by default, minimum 22rem, resizable with a 6px splitter that tints on hover) and the preview. With the preview hidden, the rich editor centres at 50rem and the setup and fields at 46rem.

Bars are single rows with tight gaps (0.25rem between controls, 0.5rem to 0.8rem horizontal padding), divided by short 1.1rem separators. Below 1240px the wordmark drops so the top bar stays one row. The rich editor pads 1.5rem by 2rem with 40vh of runway below. The preview pads 1.25rem, centres pages that fit and scrolls wider ones from their left edge, stacks pages 3rem apart, and keeps 5rem clear at the bottom for the floating preview bar, which sits centred 14px above the bottom edge. A sticky ruler rides over the pages.

Spacing is rem-based in small steps (0.25, 0.35, 0.5, 0.75, 1rem); there is no spacing token scale beyond the page gap.

## Elevation & Depth

Layered and soft. Every lifted surface carries a 1px hairline ring in ink at 6 to 7% plus one or two diffuse ink-tinted drops; no hard offsets, no pure-black shadows. Surfaces at rest inside the editor (setup row, fields, opaque blocks) are flat and separated by tone.

### Shadow Vocabulary
- **Plate** (`0 0 0 1px rgba(23,24,28,.06), 0 1px 2px rgba(23,24,28,.06), 0 10px 28px rgba(23,24,28,.07)`): each rendered page.
- **Popover** (`0 0 0 1px rgba(23,24,28,.07), 0 4px 10px rgba(23,24,28,.06), 0 18px 44px rgba(23,24,28,.14)`): menus, the settings dialog, the floating preview bar.
- **Thumb** (`0 0 0 1px rgba(23,24,28,.06), 0 1px 3px rgba(23,24,28,.12)`): the selected segment of the view switch.
- **Ruler** (`0 0 0 1px rgba(23,24,28,.06), 0 1px 2px rgba(23,24,28,.06)`): the sticky ruler strip.
- **Quiet button** (`0 1px 2px rgba(23,24,28,.05)`): outlined white buttons in panels and notices.
- **Focus glow** (`0 0 0 3px rgba(91,98,217,.18)`): focused text inputs, with a periwinkle-focus border.
- **Backdrop** (`rgba(23,24,28,.3)`): behind the settings dialog.

### Named Rules
**The Hairline Ring Rule.** Popovers and floating bars have no CSS border; their edge is the 1px ring inside the shadow.

## Shapes

Gently rounded rectangles: 6px on every control, input, menu item, opaque block and ruler; 10px on surfaces (popovers, setup row, fields, floating preview bar); 12px on the dialog. Status chips and the stale note are full pills. Plates are square-cornered, as printed pages are. The view switch is an 8px track with 2px of inset around 6px thumbs. Status and edited indicators are 6px circles.

Crop marks: four L-pairs of 9px hairlines set 13.5px out from each page corner, drawn by the page's own border image (14px slice) so off-screen paint containment never clips them.

## Components

### Buttons
Quiet, edge-on-hover, never loud.
- **Ghost (bars):** transparent, no visible border, 2rem high, 500 weight; hover is a grey tint; transitions 120ms ease-out on background, colour and shadow.
- **On:** periwinkle wash with periwinkle ink (bold, italic, underline, Preview, the open menu trigger).
- **Segmented:** ghost buttons 1px apart, each fully rounded.
- **Quiet outlined (panels, notices, diagnostics):** white, a line-coloured 1px border, a 1px soft drop, 500 weight.
- **Disabled:** 45% opacity.

### Save (signature)
A split button: Save plus a chevron menu, inside one group that draws the edge (an inset 1px line ring) so its halves cannot separate; a 1px inset line divides them. While the document has unsaved edits the group fills with ink, its text turns white and its divider becomes white at 22%; hover deepens to a near-ink step. "Saved" is tertiary text beside it; "Edited" gains an amber dot.

### View Switch
A pale grey track holding Visual and Source. Inactive labels are secondary ink; the selected one is a white thumb with the thumb shadow.

### Status Chip
A pill with a 6px dot and a few words ("1 page"): live-green dot and secondary text when current; error wash, error text and error dot when the preview is paused.

### Popovers and Menus
Paper, 10px radius, popover shadow, no border, 0.35rem inset. Menu items are 6px-rounded rows with a hover tint; the current style item takes the on tint and its shortcut softens to 80%. Section titles are 12px/500 tertiary ink. Separators are line-soft and bleed to the popover's edge.

### Settings Dialog
A centred popover-styled dialog (up to 34rem wide, 12px radius) over a 30% ink backdrop, with a sticky paper header (16px/600 title and a ghost close icon). Sections are separated by a line-soft rule and a 13.5px/600 heading; fields lay out on a 10rem label column. It fades and rises in over 220ms with an expo-out curve, only when reduced motion is not requested.

### Inputs / Fields
- **Style:** paper fill, 1px line border, 6px radius, 0.3rem by 0.5rem padding, inheriting the panel type.
- **Focus:** border turns periwinkle-focus with a 3px periwinkle glow; no outline.
- **Error:** a 12px error-red message under the field.

### Setup Row and Template Fields
Borderless panel-tinted blocks with 10px radius above the document: a 12px/600 title, a secondary summary, quiet outlined actions on the right.

### Opaque Blocks
Code the rich editor cannot express (math, raw calls, tables' own line) appears as a code-tinted 6px block with a 1px code-line border, a periwinkle 11.5px kind label and the source in mono. A table's line sits as a tab on top of its editable cell grid, whose header cells take the code tint.

### Crop-Marked Plates (signature)
Each rendered page is a white plate with the plate shadow and crop marks at its corners, on the drifting stock. When the preview is paused by an error, plates drop to 55% opacity and an error-wash pill note sits above them.

### Floating Preview Bar
A paper capsule (10px radius, popover shadow) centred at the bottom of the preview: zoom out, the zoom readout, zoom in, Fit, a separator and the status chip.

### Icons
Authored inline SVG on a 16-unit grid, stroke 1.5, round caps and joins, currentColor, aria-hidden. No glyph icons.

## Do's and Don'ts

### Do:
- **Do** route every colour through a token on the app root and the working names (ink, line, hover, on); a region chooses the chrome set or the paper set.
- **Do** keep controls as ghosts: transparent at rest, grey tint on hover, periwinkle wash when on.
- **Do** give lifted surfaces the hairline-ring layered shadows from the vocabulary above, at 6px (controls) or 10px (surfaces) radius.
- **Do** keep the crop-marked plate as the single signature; draw new page-like objects the same way rather than inventing a second ornament.
- **Do** set document content in the document's own face and everything else in Geist.
- **Do** draw new icons on the 16-unit grid with the 1.5 stroke in currentColor.
- **Do** keep amber and green to 6px dots beside words; meaning is always also in text.

### Don't:
- **Don't** fill a control with the periwinkle accent; the only filled control is unsaved Save, in ink.
- **Don't** add visible borders to bar controls at rest, or a CSS border to a popover.
- **Don't** use hard offset or pure-black shadows.
- **Don't** set labels in uppercase with wide tracking; labels are sentence case.
- **Don't** use unicode glyphs or an icon font for icons.
- **Don't** text-colour anything lighter than tertiary ink.
