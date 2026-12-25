//! Project-only jumps and editable stops over the exact layout behind a view.

use std::sync::Arc;
use typst::syntax::{FileId, RootedPath, VirtualPath, VirtualRoot};
use typst_embed::{PdfOptions, ProjectPack, RenderError, export_pdf};
use typst_session::{Generation, Layout, PagePoint};

use crate::pack::{PinnedFonts, Resources, missing_font};
use crate::{Caret, GlyphIndex, SessionError};

/// The editor never treats package sources or generated values as project text.
#[derive(Clone, Debug, PartialEq)]
pub enum Jump {
    /// UTF-8 byte in the original project file, including any leading BOM.
    Source {
        path: String,
        offset: usize,
    },
    Url(String),
    Page {
        page: usize,
        x: f64,
        y: f64,
    },
}

/// Stateless editor adapter for a host-owned driver. The live session
/// caches geometry; the host owns its export policy.
#[derive(Clone, Default)]
#[non_exhaustive]
pub struct Geometry {}

impl Geometry {
    /// Pass the generation of the *displayed* image. An edit, failure, or
    /// superseded answer yields `None`, even if the image looks identical.
    pub async fn query<R: Send + 'static>(
        &self,
        driver: &typst_session::Driver,
        generation: Generation,
        f: impl FnOnce(EditingLayout<'_>) -> R + Send + 'static,
    ) -> Option<R> {
        driver
            .query(generation, move |layout| f(EditingLayout { layout }))
            .await
    }
}

/// A checked live layout with editor-specific navigation and selection geometry.
/// Only a standalone [`crate::Driver`] or [`crate::Session`] can authorize export.
///
/// ```compile_fail
/// fn export(view: typst_editor_engine::EditingLayout<'_>) {
///     let _ = view.pdf();
/// }
/// ```
pub struct EditingLayout<'a> {
    pub(crate) layout: Layout<'a>,
}

impl EditingLayout<'_> {
    pub fn glyphs(&self) -> Arc<GlyphIndex> {
        self.layout.glyphs()
    }

    pub fn file_id(&self, path: &str) -> Option<FileId> {
        file_id(path)
    }

    pub fn path_of(&self, file: FileId) -> Option<String> {
        project_path(file)
    }

    pub fn caret_for_cursor(&self, path: &str, offset: usize) -> Option<Caret> {
        self.layout.caret_for_cursor(path, offset)
    }

    pub fn positions_for_cursor(&self, path: &str, offset: usize) -> Vec<PagePoint> {
        self.layout.positions_for_cursor(path, offset)
    }

    pub fn jump_from_click(&self, page: usize, x: f64, y: f64) -> Option<Jump> {
        match self.layout.jump_from_click(PagePoint { page, x, y })? {
            typst_session::Jump::Source { source, offset } => Some(Jump::Source {
                path: project_path(source.id())?,
                offset: self.layout.project_offset(source.id(), offset)?,
            }),
            typst_session::Jump::Text(_) => None,
            typst_session::Jump::Url(url) => Some(Jump::Url(url)),
            typst_session::Jump::Page(PagePoint { page, x, y }) => Some(Jump::Page { page, x, y }),
        }
    }
}

/// Capture the standalone policy on the session owner, in order with recovery.
pub(crate) struct ExportPolicy {
    imported: Option<Arc<ProjectPack>>,
    pinned: Option<Arc<PinnedFonts>>,
}

impl ExportPolicy {
    pub fn new(resources: &Resources) -> Self {
        Self {
            imported: resources.imported.clone(),
            pinned: resources.pinned.clone(),
        }
    }

    pub fn verify(&self, layout: &Layout<'_>) -> Result<(), SessionError> {
        let world = layout.world();
        // Raw updates can bypass ingress. Check the effective tree with the
        // world's override precedence; unused pins need not be installed.
        if let Some(pack) = &self.imported {
            for spec in pack.external_packages() {
                if let Some(bundle) = world
                    .package_overrides()
                    .get(spec)
                    .or_else(|| world.environment().package_bundle(spec))
                {
                    pack.verify_package(bundle)?;
                }
            }
        }
        if let Some(pins) = &self.pinned {
            if let Some(pin) = pins.missing.first() {
                return Err(missing_font(pin).into());
            }
            if world.environment().font_set() != &pins.expected {
                return Err(SessionError::FontRequirements);
            }
        }
        Ok(())
    }

    pub fn pdf(&self, layout: &Layout<'_>) -> Result<Vec<u8>, SessionError> {
        self.verify(layout)?;
        export_pdf(layout.world(), layout.document(), &PdfOptions::default())
            .map(|pdf| pdf.bytes().to_vec())
            .map_err(|error| {
                SessionError::Pdf(match error {
                    RenderError::Diagnostics(messages) => messages
                        .iter()
                        .map(|d| d.message())
                        .collect::<Vec<_>>()
                        .join("; "),
                    other => other.to_string(),
                })
            })
    }
}

pub(crate) fn file_id(path: &str) -> Option<FileId> {
    Some(RootedPath::new(VirtualRoot::Project, VirtualPath::new(path).ok()?).intern())
}

pub(crate) fn project_path(id: FileId) -> Option<String> {
    let rooted = id.get();
    matches!(rooted.root(), VirtualRoot::Project)
        .then(|| rooted.vpath().get_without_slash().to_owned())
}
