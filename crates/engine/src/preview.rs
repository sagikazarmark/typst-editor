//! Compatibility view for the editor's existing `<img>` and diagnostics props.
//! Rendering, reuse decisions and the authoritative reports belong to typst-session.

use base64::Engine as _;
use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;
use typst_embed::RenderSourceIdentity;
use typst_session::{CompileReport, DriverState, Generation};

use crate::{Driver, PackageSpec, Severity};

#[derive(Clone, Debug)]
pub struct RenderedPage {
    /// Visual identity, not a key for source offsets.
    pub hash: u128,
    pub image: Arc<str>,
    pub width_pt: f64,
    pub height_pt: f64,
}

impl PartialEq for RenderedPage {
    fn eq(&self, other: &Self) -> bool {
        self.hash == other.hash && Arc::ptr_eq(&self.image, &other.image)
    }
}

pub(crate) fn images(
    state: &typst_session::Snapshot,
    previous: &[RenderedPage],
) -> Arc<[RenderedPage]> {
    let mut urls: HashMap<_, _> = previous.iter().map(|p| (p.hash, p.image.clone())).collect();
    state
        .pages
        .iter()
        .map(|p| {
            let image = urls.entry(p.image_hash).or_insert_with(|| {
                let mut url = String::from("data:image/svg+xml;base64,");
                base64::engine::general_purpose::STANDARD.encode_string(&p.image.svg, &mut url);
                url.into()
            });
            RenderedPage {
                hash: p.image_hash,
                image: image.clone(),
                width_pt: p.image.width_pt,
                height_pt: p.image.height_pt,
            }
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq)]
pub struct Diagnostic {
    pub severity: Severity,
    pub message: String,
    pub hints: Vec<String>,
    pub missing_glyph: Option<char>,
    pub source: Option<RenderSourceIdentity>,
    /// Editable project path only.
    pub path: Option<String>,
    pub range: Option<Range<usize>>,
    /// One-based display position, in Unicode scalar values.
    pub line_col: Option<(usize, usize)>,
    family: Option<String>,
}

impl Diagnostic {
    pub fn missing_font(&self) -> Option<&str> {
        self.family.as_deref()
    }
}

impl crate::pack::Resources {
    pub(crate) fn font_diagnostics(&self) -> impl Iterator<Item = Diagnostic> + '_ {
        self.missing_fonts().iter().map(|pin| Diagnostic {
            severity: Severity::Warning,
            message: crate::pack::missing_font(pin).to_string(),
            hints: vec![format!(
                "Supply the exact file ({}) to enable PDF export.",
                crate::pack::digest_label(pin)
            )],
            missing_glyph: None,
            source: None,
            path: None,
            range: None,
            line_col: None,
            family: Some(pin.families().first().map_or_else(
                || crate::pack::digest_label(pin),
                |name| name.to_lowercase(),
            )),
        })
    }
}

pub(crate) fn diagnostics(state: &typst_session::Snapshot) -> Vec<Diagnostic> {
    // typst-session 0.11 appends one warning per missing glyph, in order.
    let first_glyph = state
        .diagnostics
        .len()
        .checked_sub(state.missing_glyphs.len());
    state
        .diagnostics
        .iter()
        .enumerate()
        .map(|(i, d)| Diagnostic {
            severity: d.severity(),
            message: d.message().to_owned(),
            hints: d.hints().to_vec(),
            missing_glyph: first_glyph
                .and_then(|start| i.checked_sub(start))
                .map(|k| state.missing_glyphs[k]),
            source: d.source_identity().cloned(),
            path: d.project_path().map(|p| p.get_without_slash().to_owned()),
            range: d.byte_range(),
            line_col: d
                .source_range()
                .map(|r| (r.start_line() + 1, r.start_column() + 1)),
            family: d.missing_font().map(str::to_owned),
        })
        .collect()
}

/// A preview of the last attempt. Only `current_generation` is a layout
/// query token. Display images can outlive that generation.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Snapshot<P = RenderedPage> {
    pub current_generation: Option<Generation>,
    pub pages: Arc<[P]>,
    pub diagnostics: Arc<[Diagnostic]>,
    pub report: CompileReport,
    pub fetching: Arc<[String]>,
    pub missing_packages: Arc<[PackageSpec]>,
    pub can_retry_packages: bool,
}

impl Snapshot {
    /// Encode SVG images for an image element. Reuse URLs from the previous
    /// view of this project. Supply the owning driver for standalone font warnings.
    pub fn published(
        state: &DriverState,
        previous: Option<&Self>,
        standalone: Option<&Driver>,
    ) -> Option<Self> {
        let pages = images(&state.snapshot, previous.map_or(&[], |s| s.pages.as_ref()));
        Self::project(
            state,
            pages,
            standalone.map(Driver::font_diagnostics).unwrap_or_default(),
        )
    }
}

impl Snapshot<typst_session::RenderedPage> {
    /// Project diagnostics and progress without encoding images. Supply the
    /// owning driver for standalone font warnings, `None` for a host project.
    pub fn from_state(state: &DriverState, standalone: Option<&Driver>) -> Option<Self> {
        Self::project(
            state,
            state.snapshot.pages.clone(),
            standalone.map(Driver::font_diagnostics).unwrap_or_default(),
        )
    }
}

impl<P> Snapshot<P> {
    pub(crate) fn project(
        state: &DriverState,
        pages: Arc<[P]>,
        mut messages: Vec<Diagnostic>,
    ) -> Option<Self> {
        let snapshot = &state.snapshot;
        let report = snapshot.report?;
        messages.extend(diagnostics(snapshot));
        for d in &mut messages {
            // Keep the import's location, adding progress or the actual source failure.
            if d.severity == Severity::Error && d.message.contains("package not found") {
                if let Some(pin) = state
                    .fetching
                    .iter()
                    .find(|pin| d.message.contains(&pin.to_string()))
                {
                    d.message = format!("downloading package {pin}");
                } else if let Some((_, error)) = state
                    .failures
                    .iter()
                    .find(|(pin, _)| d.message.contains(&pin.to_string()))
                {
                    d.hints.push(error.to_string());
                }
            }
        }
        Some(Self {
            current_generation: state.current_generation(),
            pages,
            diagnostics: messages.into(),
            report,
            fetching: state.fetching.iter().map(ToString::to_string).collect(),
            missing_packages: snapshot
                .missing_packages
                .iter()
                .filter(|s| !state.fetching.contains(s))
                .cloned()
                .collect(),
            can_retry_packages: !state.failures.is_empty(),
        })
    }

    pub fn is_stale(&self) -> bool {
        self.current_generation.is_none() && !self.pages.is_empty()
    }
}
