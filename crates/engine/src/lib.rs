#![doc = include_str!("../README.md")]

mod driver;
mod layout;
mod pack;
#[cfg(feature = "universe-packages")]
mod packages;
mod preview;
mod session;

pub use driver::{Driver, Snapshots};
pub use layout::{EditingLayout, Geometry, Jump};
pub use preview::{Diagnostic, RenderedPage, Snapshot};
pub use session::{
    FontOptions, Inputs, Recovery, Session, SessionError, font_families, is_text_path, project_text,
};
pub use typst::syntax::FileId;
pub use typst_embed::{DiagnosticSeverity as Severity, ProjectWorld as EditorWorld};
pub use typst_session::{
    self, Caret, CompileReport, Generation, GlyphIndex, Line, PagePoint, Rect, Stop,
};

#[cfg(feature = "universe-packages")]
pub use packages::universe_packages;
// What a package source is and gives: implement `PackageSource` to serve packages from
// elsewhere (a proxy, an app's own bundle).
pub use typst_embed::{
    PackageBundle, PackageResolveError, PackageResolveFuture, PackageSource, PackageSpec,
    RenderDate, RenderEnvironment,
};
