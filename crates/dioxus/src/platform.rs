//! What differs between the web and the desktop: fonts and timers.

use typst_editor_engine::FontOptions;

/// On WASM with `bundled-fonts`, fetch the stock assets in order, then optional Noto Emoji.
/// Otherwise use [`FontOptions::all_available`] without fetching any files.
pub async fn load_fonts() -> Result<FontOptions, String> {
    #[cfg(all(target_arch = "wasm32", feature = "bundled-fonts"))]
    {
        Ok(FontOptions {
            files: diotypst::load_browser_fonts(typst_editor_fonts::typst_fonts()).await?,
            // A failed fallback download shouldn't prevent opening the document:
            // missing glyphs can also be supplied from the diagnostics.
            fallbacks: diotypst::load_browser_fonts([typst_editor_fonts::EMOJI.to_string()])
                .await
                .unwrap_or_default(),
            ..Default::default()
        })
    }
    #[cfg(not(all(target_arch = "wasm32", feature = "bundled-fonts")))]
    {
        Ok(FontOptions::all_available())
    }
}

/// Wait `ms` milliseconds (through the webview's timer, on the web and the desktop alike).
/// Best effort for UI notifications only: a missing or closed document can return early.
pub async fn sleep(ms: u32) {
    let _ = dioxus::prelude::document::eval(&format!(
        "await new Promise((r) => setTimeout(r, {ms})); return 0;"
    ))
    .join::<i32>()
    .await;
}
