//! Fonts: Geist for the interface, and Typst's own fonts, which the engine lays documents out
//! with (fetched at startup on the web; the desktop compiles them in) and the visual editor and
//! the source show text in. The fonts, licenses and NewCM Regular source ship with the crate.

use dioxus::prelude::*;

/// One per open project, shared by all of its editor roots. FontFaceSet is document-wide,
/// so never register a file under its real family (or a name supplied by the project).
#[cfg(target_arch = "wasm32")]
#[derive(Default)]
pub(crate) struct ProjectFonts {
    faces: Vec<web_sys::FontFace>,
    style: String,
}

#[cfg(target_arch = "wasm32")]
impl ProjectFonts {
    pub fn new(files: &[Vec<u8>]) -> Self {
        let mut fonts = Self::default();
        for file in files {
            fonts.add(file);
        }
        fonts
    }

    pub fn add(&mut self, file: &[u8]) {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let Some(document) = web_sys::window().and_then(|w| w.document()) else {
            return;
        };
        let alias = format!("te-project-{}", NEXT.fetch_add(1, Ordering::Relaxed));
        // A binary source loads directly, without a URL or a base64 copy in the DOM.
        if let Ok(face) = web_sys::FontFace::new_with_u8_array(&alias, file)
            && document.fonts().add(&face).is_ok()
        {
            self.faces.push(face);
            if self.style.is_empty() {
                self.style.push_str("--project-fonts: ");
            }
            self.style.push_str(&alias);
            self.style.push_str(", ");
        }
    }

    pub fn style(&self) -> Option<String> {
        // Dioxus preserves omitted properties when updating an inline style. Remove
        // the attribute altogether when switching to a project without fonts.
        (!self.style.is_empty()).then(|| self.style.clone())
    }
}

#[cfg(target_arch = "wasm32")]
impl Drop for ProjectFonts {
    fn drop(&mut self) {
        if let Some(document) = web_sys::window().and_then(|w| w.document()) {
            let fonts = document.fonts();
            for face in &self.faces {
                fonts.delete(face);
            }
        }
    }
}

#[cfg(target_arch = "wasm32")]
pub(crate) const EMOJI: Asset = asset!("/assets/fonts/NotoEmoji.ttf");

pub(crate) const LICENSES: Asset = asset!("/assets/fonts/Font-Licenses.txt");
pub(crate) const NEWCM_SOURCE: Asset = asset!("/assets/fonts/NewCM10-Regular.sfd.xz");

#[cfg(target_arch = "wasm32")]
pub(crate) const EMOJI_LICENSE: Option<Asset> = Some(asset!("/assets/fonts/NotoEmoji-OFL.txt"));
#[cfg(not(target_arch = "wasm32"))]
pub(crate) const EMOJI_LICENSE: Option<Asset> = None;

const LATIN: &str = "U+0000-00FF, U+0131, U+0152-0153, U+02BB-02BC, U+02C6, U+02DA, U+02DC, U+0304, U+0308, U+0329, \
    U+2000-206F, U+20AC, U+2122, U+2191, U+2193, U+2212, U+2215, U+FEFF, U+FFFD";
const LATIN_EXT: &str = "U+0100-02BA, U+02BD-02C5, U+02C7-02CC, U+02CE-02D7, U+02DD-02FF, U+0304, U+0308, U+0329, \
    U+1D00-1DBF, U+1E00-1E9F, U+1EF2-1EFF, U+2020, U+20A0-20AB, U+20AD-20C4, U+2113, U+2C60-2C7F, U+A720-A7FF";

/// The URLs of Typst's fonts, for the engine on the web.
#[cfg(target_arch = "wasm32")]
pub(crate) fn typst_fonts() -> Vec<String> {
    [
        asset!("/assets/fonts/LibertinusSerif-Regular.otf"),
        asset!("/assets/fonts/LibertinusSerif-Bold.otf"),
        asset!("/assets/fonts/LibertinusSerif-Italic.otf"),
        asset!("/assets/fonts/LibertinusSerif-BoldItalic.otf"),
        asset!("/assets/fonts/LibertinusSerif-Semibold.otf"),
        asset!("/assets/fonts/LibertinusSerif-SemiboldItalic.otf"),
        asset!("/assets/fonts/NewCMMath-Book.otf"),
        asset!("/assets/fonts/NewCMMath-Regular.otf"),
        asset!("/assets/fonts/NewCMMath-Bold.otf"),
        asset!("/assets/fonts/NewCM10-Regular.otf"),
        asset!("/assets/fonts/NewCM10-Bold.otf"),
        asset!("/assets/fonts/NewCM10-Italic.otf"),
        asset!("/assets/fonts/NewCM10-BoldItalic.otf"),
        asset!("/assets/fonts/DejaVuSansMono.ttf"),
        asset!("/assets/fonts/DejaVuSansMono-Bold.ttf"),
        asset!("/assets/fonts/DejaVuSansMono-Oblique.ttf"),
        asset!("/assets/fonts/DejaVuSansMono-BoldOblique.ttf"),
    ]
    .iter()
    .map(ToString::to_string)
    .collect()
}

/// `@font-face` rules for every face the interface uses.
pub fn faces() -> String {
    // (family, url, weight, style, unicode range)
    let faces = [
        (
            "Geist",
            asset!("/assets/ui-fonts/geist-latin.woff2"),
            "100 900",
            "normal",
            LATIN,
        ),
        (
            "Geist",
            asset!("/assets/ui-fonts/geist-latin-ext.woff2"),
            "100 900",
            "normal",
            LATIN_EXT,
        ),
        (
            "Libertinus Serif",
            asset!("/assets/fonts/LibertinusSerif-Regular.otf"),
            "400",
            "normal",
            "",
        ),
        (
            "Libertinus Serif",
            asset!("/assets/fonts/LibertinusSerif-Italic.otf"),
            "400",
            "italic",
            "",
        ),
        (
            "Libertinus Serif",
            asset!("/assets/fonts/LibertinusSerif-Semibold.otf"),
            "600",
            "normal",
            "",
        ),
        (
            "Libertinus Serif",
            asset!("/assets/fonts/LibertinusSerif-Bold.otf"),
            "700",
            "normal",
            "",
        ),
        (
            "Libertinus Serif",
            asset!("/assets/fonts/LibertinusSerif-BoldItalic.otf"),
            "700",
            "italic",
            "",
        ),
        (
            "DejaVu Sans Mono",
            asset!("/assets/fonts/DejaVuSansMono.ttf"),
            "400",
            "normal",
            "",
        ),
        (
            "DejaVu Sans Mono",
            asset!("/assets/fonts/DejaVuSansMono-Bold.ttf"),
            "700",
            "normal",
            "",
        ),
        (
            "New Computer Modern Math",
            asset!("/assets/fonts/NewCMMath-Regular.otf"),
            "400",
            "normal",
            "",
        ),
    ];
    faces
        .iter()
        .map(|(family, url, weight, style, range)| {
            let range = if range.is_empty() {
                String::new()
            } else {
                format!(" unicode-range: {range};")
            };
            format!(
                "@font-face {{ font-family: \"{family}\"; src: url(\"{url}\"); font-weight: {weight}; font-style: {style}; font-display: swap;{range} }}\n"
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use crate::{FontOptions, Session};

    fn web_fonts() -> FontOptions {
        FontOptions {
            files: vec![include_bytes!("../assets/fonts/LibertinusSerif-Regular.otf").to_vec()],
            fallbacks: vec![include_bytes!("../assets/fonts/NotoEmoji.ttf").to_vec()],
            ..Default::default()
        }
    }

    #[test]
    fn minimalbc_symbols_render_without_the_requested_family() {
        let source =
            "#set text(font: \"Lucida Sans\")\n#emoji.phone #emoji.email #emoji.globe.meridian";
        let mut s = Session::from_source(source, web_fonts());
        assert_eq!(s.compile().warnings, 1, "{:?}", s.diagnostics());
        assert_eq!(s.diagnostics()[0].missing_font(), Some("lucida sans"));
        assert!(!s.has_local_fonts());
        let mut options = web_fonts();
        let emoji = options.fallbacks.pop().unwrap();
        let mut embedded = Session::from_source(source, options);
        assert_eq!(embedded.compile().warnings, 4);
        assert_ne!(s.pages()[0].image, embedded.pages()[0].image);
        embedded.add_glyph_font('📱', emoji).unwrap();
        assert_eq!(embedded.compile().warnings, 1);
        assert_eq!(s.pages()[0].image, embedded.pages()[0].image);
    }

    #[test]
    fn project_glyphs_take_priority_over_emoji_even_when_added_after_open() {
        // Noto Emoji is a closer style match to Libertinus than a monospace font.
        // The sun should nevertheless come from the project, and the globe from Noto.
        let source = "#text(font: \"DejaVu Sans Mono\")[Title]\n☀ 🌐";
        let mut s = Session::from_source(source, web_fonts());
        s.compile();
        s.add_missing_font(
            "DejaVu Sans Mono",
            include_bytes!("../assets/fonts/DejaVuSansMono.ttf").to_vec(),
        )
        .unwrap();
        assert_eq!(s.compile().warnings, 0);
        let mut reopened = Session::from_pack(&s.to_pack().unwrap(), web_fonts()).unwrap();
        assert_eq!(reopened.compile().warnings, 0);
        assert_eq!(reopened.pages()[0].image, s.pages()[0].image);
        s.set_text(
            "main.typ",
            source.replace('☀', "#text(font: \"DejaVu Sans Mono\")[☀]"),
        )
        .unwrap();
        s.compile();
        assert_eq!(reopened.pages()[0].image, s.pages()[0].image);
    }
}
