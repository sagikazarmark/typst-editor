//! Standalone defaults and recovery actions for one live session.

use std::ops::Range;
use std::sync::Arc;
use typst::World;
use typst::foundations::Bytes;
use typst::layout::Abs;
use typst::text::Font;
use typst_embed::{
    FontSet, PackageBundle, PackageSource, PackageSpec, PagedDocument, Project, ProjectPack,
    ProjectWorld, RenderDate, RenderEnvironment,
};
use typst_session::Session as LiveSession;

use crate::pack::Resources;
use crate::{
    Caret, CompileReport, Diagnostic, EditingLayout, FileId, GlyphIndex, Jump, PagePoint,
    RenderedPage, layout, preview,
};

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum SessionError {
    #[error(transparent)]
    Project(#[from] typst_embed::ProjectValidationError),
    #[error(transparent)]
    Edit(#[from] typst_session::EditError),
    #[error("no such file `{0}`")]
    NoSuchFile(String),
    #[error("`{0}` is not a UTF-8 text file")]
    NotText(String),
    #[error(transparent)]
    Pack(#[from] typst_embed::ProjectPackError),
    #[error("could not preserve the pack's exact font requirements")]
    FontRequirements,
    #[error("the pack does not contain {0}")]
    PackageMissing(PackageSpec),
    #[error("{0} is no longer missing")]
    PackageNotNeeded(PackageSpec),
    #[error("the font family “{0}” is no longer missing")]
    FontNotNeeded(String),
    #[error("Typst could not read a font from this file")]
    InvalidFont,
    #[error("the file does not contain the font family “{0}”")]
    FontMissing(String),
    #[error("a font for “{0}” is no longer needed")]
    GlyphNotNeeded(char),
    #[error("the file does not contain a glyph for “{0}”")]
    GlyphMissing(char),
    #[error("there is no current layout to export")]
    NotCompiled,
    #[error("could not write the PDF: {0}")]
    Pdf(String),
    #[error(transparent)]
    Environment(#[from] typst_embed::RenderEnvironmentError),
}

/// Standalone font choices, independent of feature unification in the host.
#[derive(Clone, Default)]
pub struct FontOptions {
    pub embedded: bool,
    pub system: bool,
    pub files: Vec<Vec<u8>>,
    pub fallbacks: Vec<Vec<u8>>,
}

impl FontOptions {
    pub fn all_available() -> Self {
        Self {
            embedded: cfg!(feature = "embedded-fonts"),
            system: cfg!(all(feature = "system-fonts", not(target_arch = "wasm32"))),
            ..Self::default()
        }
    }

    fn environment(self) -> RenderEnvironment {
        let fonts = FontSet::empty();
        #[cfg(feature = "embedded-fonts")]
        let fonts = if self.embedded {
            FontSet::bundled()
        } else {
            fonts
        };
        #[cfg(all(feature = "system-fonts", not(target_arch = "wasm32")))]
        let fonts = if self.system {
            fonts.with_system_fonts()
        } else {
            fonts
        };
        let fonts = fonts
            .with_font_files(self.files)
            .with_fallback_font_files(self.fallbacks);
        // Capture UTC once at open. Host environments supply their own fixed date.
        let elapsed = web_time::SystemTime::now()
            .duration_since(web_time::UNIX_EPOCH)
            .unwrap_or_default();
        let (y, m, d) = time::OffsetDateTime::from_unix_timestamp(elapsed.as_secs() as i64)
            .unwrap_or(time::OffsetDateTime::UNIX_EPOCH)
            .to_calendar_date();
        RenderEnvironment::builder()
            .font_set(fonts)
            .render_date(RenderDate::from_ymd(y, m as u8, d).unwrap())
            .build()
            .expect("standalone environment has no duplicate packages")
    }
}

/// Owns the project until it is transferred to [`crate::Driver`].
pub struct Session {
    pub(crate) live: LiveSession,
    pub(crate) resources: Resources,
    pub(crate) source: Option<Arc<dyn PackageSource>>,
    pub(crate) pages: Arc<[RenderedPage]>,
    diagnostics: Vec<Diagnostic>,
}

impl Session {
    /// Start a single-file project at `main.typ`.
    pub fn from_source(text: impl Into<String>, fonts: FontOptions) -> Self {
        Self::from_project(Project::from_source(text.into()), fonts).expect("UTF-8 source")
    }

    /// Open a validated project with host fonts. Use [`Self::from_pack`] to
    /// retain a pack's metadata, embedded resources and external requirements.
    pub fn from_project(project: Project, fonts: FontOptions) -> Result<Self, SessionError> {
        let main = project.root_path().get_without_slash();
        if project_text(&project, main).is_none() {
            return Err(SessionError::NotText(main.into()));
        }
        let world = fonts.environment().world(project)?;
        Ok(Self {
            live: LiveSession::new(world),
            resources: Resources::default(),
            source: None,
            pages: Arc::default(),
            diagnostics: vec![],
        })
    }

    /// Open a `.typk` project without acquiring missing resources.
    pub fn from_pack(bytes: &[u8], fonts: FontOptions) -> Result<Self, SessionError> {
        let pack = ProjectPack::from_bytes(bytes)?;
        let mut session = Self::from_project(pack.project().clone(), fonts)?;
        let mut overrides = typst_embed::PackageBundleSet::new();
        for bundle in pack.package_bundles() {
            overrides.upsert(bundle.clone());
        }
        session.live.replace_package_overrides(overrides);
        let host = session.world().environment().clone();
        session.resources.fonts = pack.font_files().to_vec();
        session.resources.imported = Some(Arc::new(pack));
        session.set_environment(&host)?;
        Ok(session)
    }

    /// Opt the live driver into package resolution. Synchronous compile never fetches.
    pub fn with_packages(mut self, source: Arc<dyn PackageSource>) -> Self {
        self.source = Some(self.resources.source(source));
        self
    }

    pub fn with_environment(
        mut self,
        environment: &RenderEnvironment,
    ) -> Result<Self, SessionError> {
        self.set_environment(environment)?;
        Ok(self)
    }

    /// Replace the host layer, retaining project fonts and package overrides.
    pub fn set_environment(&mut self, environment: &RenderEnvironment) -> Result<(), SessionError> {
        let next = self
            .resources
            .environment(environment, environment.font_set().clone())?;
        self.live.replace_environment(next);
        Ok(())
    }

    pub fn project_fonts(&self) -> &[Vec<u8>] {
        &self.resources.fonts
    }

    fn inputs(&self) -> Inputs<'_> {
        Inputs {
            world: self.world(),
            resources: &self.resources,
            resolved: &[],
        }
    }

    pub fn to_pack(&self) -> Result<Vec<u8>, SessionError> {
        self.inputs().to_pack()
    }

    pub fn has_local_fonts(&self) -> bool {
        self.inputs().has_local_fonts()
    }

    pub fn has_local_packages(&self) -> bool {
        self.inputs().has_local_packages()
    }

    pub fn font_families(&self) -> Vec<String> {
        self.inputs().font_families()
    }

    fn recovery(&mut self) -> Recovery<'_> {
        Recovery {
            live: &mut self.live,
            resources: &mut self.resources,
        }
    }

    pub fn add_missing_font(&mut self, family: &str, file: Vec<u8>) -> Result<(), SessionError> {
        self.recovery().add_missing_font(family, file)
    }

    pub fn add_glyph_font(&mut self, c: char, file: Vec<u8>) -> Result<(), SessionError> {
        self.recovery().add_glyph_font(c, file)
    }

    pub fn add_package(&mut self, bundle: PackageBundle) -> Result<(), SessionError> {
        self.recovery().add_package(bundle)
    }

    pub fn add_package_from_pack(
        &mut self,
        spec: &PackageSpec,
        bytes: &[u8],
    ) -> Result<(), SessionError> {
        self.recovery().add_package_from_pack(spec, bytes)
    }

    pub fn main_path(&self) -> &str {
        self.inputs().main_path()
    }

    pub fn paths(&self) -> Vec<String> {
        let mut paths: Vec<_> = self
            .world()
            .project()
            .files()
            .iter()
            .map(|file| file.path().get_without_slash().to_owned())
            .collect();
        paths.sort();
        paths
    }

    pub fn text(&self, path: &str) -> Option<&str> {
        self.inputs().text(path)
    }

    pub fn edit(
        &mut self,
        path: &str,
        range: Range<usize>,
        replacement: &str,
    ) -> Result<(), SessionError> {
        if !is_source_path(self.world().project(), path) {
            return Err(SessionError::NotText(path.into()));
        }
        Ok(self.live.edit(path, range, replacement)?)
    }

    pub fn set_text(&mut self, path: &str, text: impl Into<String>) -> Result<(), SessionError> {
        Ok(self.live.set_file(path, text.into())?)
    }

    pub fn set_file(&mut self, path: &str, bytes: Vec<u8>) -> Result<(), SessionError> {
        if is_source_path(self.world().project(), path) && std::str::from_utf8(&bytes).is_err() {
            return Err(SessionError::NotText(path.into()));
        }
        Ok(self.live.set_file(path, bytes)?)
    }

    pub fn remove_file(&mut self, path: &str) -> Result<(), SessionError> {
        if !self.live.remove_file(path)? {
            return Err(SessionError::NoSuchFile(path.into()));
        }
        Ok(())
    }

    pub fn set_main(&mut self, path: &str) -> Result<(), SessionError> {
        if let Some(bytes) = self.world().project().file_bytes(path)
            && std::str::from_utf8(bytes).is_err()
        {
            return Err(SessionError::NotText(path.into()));
        }
        Ok(self.live.set_main(path)?)
    }

    pub fn is_dirty(&self) -> bool {
        self.live.snapshot().is_dirty()
    }

    pub fn compile(&mut self) -> CompileReport {
        let report = self.live.compile();
        let snapshot = self.live.snapshot();
        self.pages = preview::images(&snapshot, &self.pages);
        self.diagnostics = preview::diagnostics(&snapshot);
        self.diagnostics.extend(self.resources.font_diagnostics());
        report
    }

    pub fn pages(&self) -> &[RenderedPage] {
        &self.pages
    }

    pub fn diagnostics(&self) -> &[Diagnostic] {
        &self.diagnostics
    }

    pub fn missing_packages(&self) -> Arc<[PackageSpec]> {
        self.live.snapshot().missing_packages
    }

    /// Advanced read-only Typkit interoperation. This world alone does not
    /// establish that a document is current or its resource pins are satisfied.
    pub fn world(&self) -> &ProjectWorld {
        self.live.world()
    }

    fn current(&self) -> Option<EditingLayout<'_>> {
        let generation = self.live.snapshot().layout_generation?;
        Some(EditingLayout {
            layout: self.live.layout(generation)?,
        })
    }

    pub fn document(&self) -> Option<&PagedDocument> {
        let current = self.current()?;
        layout::ExportPolicy::new(&self.resources)
            .verify(&current.layout)
            .ok()?;
        Some(current.layout.document())
    }

    pub fn pdf(&self) -> Result<Vec<u8>, SessionError> {
        let current = self.current().ok_or(SessionError::NotCompiled)?;
        layout::ExportPolicy::new(&self.resources).pdf(&current.layout)
    }

    /// Empty while an edit is pending or the last compilation failed.
    pub fn glyphs(&self) -> Arc<GlyphIndex> {
        self.current().map(|l| l.glyphs()).unwrap_or_default()
    }

    pub fn file_id(&self, path: &str) -> Option<FileId> {
        layout::file_id(path)
    }

    pub fn path_of(&self, id: FileId) -> Option<String> {
        layout::project_path(id)
    }

    pub fn jump_from_click(&self, page: usize, x: f64, y: f64) -> Option<Jump> {
        self.current()?.jump_from_click(page, x, y)
    }

    pub fn caret_for_cursor(&self, path: &str, offset: usize) -> Option<Caret> {
        self.current()?.caret_for_cursor(path, offset)
    }

    pub fn positions_for_cursor(&self, path: &str, offset: usize) -> Vec<PagePoint> {
        self.current()
            .map(|l| l.positions_for_cursor(path, offset))
            .unwrap_or_default()
    }
}

/// FIFO reads and saves do not require a successful layout.
pub struct Inputs<'a> {
    pub(crate) world: &'a ProjectWorld,
    pub(crate) resources: &'a Resources,
    pub(crate) resolved: &'a [PackageBundle],
}

impl<'a> Inputs<'a> {
    pub fn main_path(&self) -> &'a str {
        self.world.project().root_path().get_without_slash()
    }

    pub fn text(&self, path: &str) -> Option<&'a str> {
        project_text(self.world.project(), path)
    }

    pub fn has_local_fonts(&self) -> bool {
        !self.resources.fonts.is_empty()
    }

    pub fn has_local_packages(&self) -> bool {
        !self.world.package_overrides().bundles().is_empty()
    }

    pub fn font_families(&self) -> Vec<String> {
        font_families(self.world)
    }

    pub fn to_pack(&self) -> Result<Vec<u8>, SessionError> {
        self.resources.save(self.world, self.resolved)
    }
}

/// Font suggestions for document settings, including a host's environment.
pub fn font_families(world: &ProjectWorld) -> Vec<String> {
    let mut names: Vec<_> = world.book().families().map(|(n, _)| n.to_owned()).collect();
    names.sort_by_key(|n| n.to_lowercase());
    names.dedup();
    names
}

/// Install a local resource on the session owner, rechecking the need at application time.
pub struct Recovery<'a> {
    pub(crate) live: &'a mut LiveSession,
    pub(crate) resources: &'a mut Resources,
}

impl Recovery<'_> {
    pub fn add_package_from_pack(
        &mut self,
        spec: &PackageSpec,
        bytes: &[u8],
    ) -> Result<(), SessionError> {
        if !self.live.snapshot().missing_packages.contains(spec)
            || self.live.world().package_overrides().get(spec).is_some()
        {
            return Err(SessionError::PackageNotNeeded(spec.clone()));
        }
        let pack = ProjectPack::from_bytes(bytes)?;
        let bundle = pack
            .package_bundles()
            .iter()
            .find(|p| p.spec() == spec)
            .ok_or_else(|| SessionError::PackageMissing(spec.clone()))?;
        self.add_package(bundle.clone())
    }

    pub fn add_package(&mut self, bundle: PackageBundle) -> Result<(), SessionError> {
        self.resources.check_package(&bundle)?;
        let mut overrides = self.live.world().package_overrides().clone();
        overrides.upsert(bundle);
        self.live.replace_package_overrides(overrides);
        Ok(())
    }

    pub fn add_missing_font(&mut self, family: &str, file: Vec<u8>) -> Result<(), SessionError> {
        let family = family.to_lowercase();
        let mut missing = self
            .resources
            .missing_fonts()
            .iter()
            .filter(|pin| {
                pin.families()
                    .iter()
                    .any(|name| name.to_lowercase() == family)
                    || (pin.families().is_empty() && crate::pack::digest_label(pin) == family)
            })
            .peekable();
        if missing.peek().is_some() {
            let digest = typst_pack::Digest::of(&file);
            if !missing.any(|pin| pin.container_digest() == *digest.as_bytes()) {
                return Err(SessionError::FontRequirements);
            }
            return self.install_font(file);
        }
        if self.live.world().book().contains_family(&family)
            || !self
                .live
                .snapshot()
                .diagnostics
                .iter()
                .any(|d| d.missing_font() == Some(&family))
        {
            return Err(SessionError::FontNotNeeded(family));
        }
        if !font_faces(&file)?
            .iter()
            .any(|face| face.info().family.to_lowercase() == family)
        {
            return Err(SessionError::FontMissing(family));
        }
        self.install_font(file)
    }

    pub fn add_glyph_font(&mut self, c: char, file: Vec<u8>) -> Result<(), SessionError> {
        if !self.live.snapshot().missing_glyphs.contains(&c)
            || self
                .live
                .world()
                .book()
                .select_fallback(None, Default::default(), c.encode_utf8(&mut [0; 4]))
                .is_some()
        {
            return Err(SessionError::GlyphNotNeeded(c));
        }
        // A cmap's listed codepoints can include entries mapped to .notdef.
        let faces = font_faces(&file)?;
        if !faces.iter().any(|face| {
            let instance =
                face.clone()
                    .instantiate(face.info().variant, Abs::pt(11.0), &Default::default());
            !face.info().is_last_resort()
                && instance.ttf().glyph_index(c).is_some_and(|id| id.0 != 0)
        }) {
            return Err(SessionError::GlyphMissing(c));
        }
        let missing = self.resources.missing_fonts();
        if missing.iter().any(|pin| {
            pin.families()
                .iter()
                .any(|name| faces.iter().any(|face| face.info().family == *name))
        }) {
            let digest = typst_pack::Digest::of(&file);
            if !missing
                .iter()
                .any(|pin| pin.container_digest() == *digest.as_bytes())
            {
                return Err(SessionError::FontRequirements);
            }
        }
        self.install_font(file)
    }

    fn install_font(&mut self, file: Vec<u8>) -> Result<(), SessionError> {
        let env = self.live.world().environment();
        let Some(pins) = &self.resources.pinned else {
            let fonts = env.font_set().clone().with_font_files([file.clone()]);
            let next = env.to_builder().font_set(fonts).build()?;
            self.resources.fonts.push(file);
            self.live.replace_environment(next);
            return Ok(());
        };
        let host = pins.host.clone();
        self.resources.fonts.push(file);
        match self.resources.environment(env, host) {
            Ok(environment) => self.live.replace_environment(environment),
            Err(error) => {
                self.resources.fonts.pop();
                return Err(error);
            }
        }
        Ok(())
    }
}

fn font_faces(file: &[u8]) -> Result<Vec<Font>, SessionError> {
    let faces: Vec<_> = Font::iter(Bytes::new(file.to_vec())).collect();
    if faces.is_empty() {
        return Err(SessionError::InvalidFont);
    }
    Ok(faces)
}

/// The entrypoint is source regardless of its suffix. Other files opt in by type.
pub fn project_text<'a>(project: &'a Project, path: &str) -> Option<&'a str> {
    if !is_source_path(project, path) {
        return None;
    }
    std::str::from_utf8(project.file_bytes(path)?).ok()
}

fn is_source_path(project: &Project, path: &str) -> bool {
    is_text_path(path)
        || typst::syntax::VirtualPath::new(path).as_ref().ok() == Some(project.root_path())
}

/// Non-entrypoint files the editor treats as editable text.
pub fn is_text_path(path: &str) -> bool {
    let ext = path
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default();
    matches!(
        ext.as_str(),
        "typ"
            | "txt"
            | "md"
            | "csv"
            | "json"
            | "toml"
            | "yaml"
            | "yml"
            | "xml"
            | "bib"
            | "svg"
            | "tsv"
    )
}

#[test]
fn a_current_document_with_a_substituted_pin_is_not_exportable() {
    let package = |value| {
        PackageBundle::builder("@demo/sample:1.0.0".parse().unwrap())
            .file("lib.typ", value)
            .build()
            .unwrap()
    };
    let bytes = ProjectPack::builder(Project::from_source("Draft"))
        .external_package_bundle(package("exact"))
        .build()
        .unwrap()
        .to_bytes()
        .unwrap();
    let mut s = Session::from_pack(&bytes, FontOptions::default()).unwrap();
    let mut overrides = typst_embed::PackageBundleSet::new();
    overrides.upsert(package("wrong"));
    s.live.replace_package_overrides(overrides);
    assert_eq!(s.compile().errors, 0);
    assert!(s.document().is_none());
    assert!(matches!(s.pdf(), Err(SessionError::Pack(_))));
    s.add_package(package("exact")).unwrap();
    assert!(s.document().is_none());
    assert_eq!(s.compile().errors, 0);
    assert!(s.document().is_some() && s.pdf().is_ok());
    assert_eq!(s.to_pack().unwrap(), bytes);
}
