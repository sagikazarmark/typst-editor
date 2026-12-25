//! What differs between the web and the desktop: fonts and timers.

use typst_editor_engine::FontOptions;

/// On WASM, load required stock assets in order, then optional Noto Emoji.
/// On native, use [`FontOptions::all_available`]: no fonts without opt-ins.
pub async fn load_fonts() -> Result<FontOptions, String> {
    #[cfg(target_arch = "wasm32")]
    {
        Ok(FontOptions {
            files: diotypst::load_browser_fonts(crate::fonts::typst_fonts()).await?,
            // A failed fallback download shouldn't prevent opening the document:
            // missing glyphs can also be supplied from the diagnostics.
            fallbacks: diotypst::load_browser_fonts([crate::fonts::EMOJI.to_string()])
                .await
                .unwrap_or_default(),
            ..Default::default()
        })
    }
    #[cfg(not(target_arch = "wasm32"))]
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
