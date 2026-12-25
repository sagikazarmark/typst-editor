//! Standalone save policy. A host environment is not a request to vendor
//! everything the host happens to have installed.

use std::sync::Arc;
use typst_embed::{
    ExternalFontRequirement, FontSet, PackageBundle, PackageSource, ProjectPack, ProjectPackError,
    ProjectWorld, RenderEnvironment,
};

use crate::SessionError;

#[derive(Default)]
pub(crate) struct Resources {
    pub imported: Option<Arc<ProjectPack>>,
    pub fonts: Vec<Vec<u8>>,
    pub pinned: Option<Arc<PinnedFonts>>,
}

/// Keep the trusted candidates separate from both project uploads and the
/// live environment, which can be replaced through a raw driver handle.
pub(crate) struct PinnedFonts {
    pub host: FontSet,
    pub expected: FontSet,
    pub missing: Vec<ExternalFontRequirement>,
}

impl Resources {
    pub fn missing_fonts(&self) -> &[ExternalFontRequirement] {
        self.pinned.as_ref().map_or(&[], |p| &p.missing)
    }

    /// Resolve against the supplied host at open/replacement, and against
    /// that same host on recovery. Publish the new policy only on success.
    pub fn environment(
        &mut self,
        environment: &RenderEnvironment,
        host: FontSet,
    ) -> Result<RenderEnvironment, SessionError> {
        for bundle in environment.package_bundles() {
            self.check_package(bundle)?;
        }
        let Some(pack) = self
            .imported
            .as_ref()
            .filter(|p| !p.external_font_requirements().is_empty())
        else {
            let fonts = host.with_font_files(self.fonts.iter().cloned());
            return Ok(environment.to_builder().font_set(fonts).build()?);
        };
        let (expected, missing) =
            pack.resolve_fonts(self.fonts.iter().map(Vec::as_slice), &host)?;
        let next = environment
            .to_builder()
            .font_set(expected.clone())
            .build()?;
        self.pinned = Some(Arc::new(PinnedFonts {
            host,
            expected,
            missing,
        }));
        Ok(next)
    }

    pub fn check_package(&self, bundle: &PackageBundle) -> Result<(), SessionError> {
        if let Some(pack) = &self.imported {
            pack.verify_package(bundle)?;
        }
        Ok(())
    }

    pub fn source(&self, source: Arc<dyn PackageSource>) -> Arc<dyn PackageSource> {
        match &self.imported {
            Some(pack) => pack.checked_source(source),
            None => source,
        }
    }

    pub fn save(
        &self,
        world: &ProjectWorld,
        resolved: &[PackageBundle],
    ) -> Result<Vec<u8>, SessionError> {
        let project = world.project().clone();
        let mut packages = world.package_overrides().clone();
        for bundle in resolved {
            if packages.get(bundle.spec()).is_none()
                && world.environment().package_bundle(bundle.spec()) == Some(bundle)
            {
                packages.upsert(bundle.clone());
            }
        }
        if let Some(original) = self.imported.as_deref() {
            for spec in original.external_packages() {
                if packages.get(spec).is_none()
                    && let Some(bundle) = world.environment().package_bundle(spec)
                {
                    packages.upsert(bundle.clone());
                }
            }
            let pack = original
                .clone()
                .with_project(project)?
                .reconcile_dependencies(
                    packages.bundles(),
                    self.fonts.iter().map(Vec::as_slice),
                    world.environment().font_set(),
                )?;
            return Ok(pack.to_bytes()?);
        }
        let mut builder = ProjectPack::builder(project);
        for file in &self.fonts {
            builder = builder.font_file(file.clone());
        }
        let pack = builder
            .package_bundles(packages.bundles().iter().cloned())
            .build()?;
        Ok(pack.to_bytes()?)
    }
}

pub(crate) fn missing_font(pin: &ExternalFontRequirement) -> ProjectPackError {
    ProjectPackError::MissingExternalFont {
        container_digest: pin.container_digest(),
        families: pin.families().to_vec(),
    }
}

pub(crate) fn digest_label(pin: &ExternalFontRequirement) -> String {
    use std::fmt::Write;
    let mut label = String::from("sha256:");
    for byte in pin.container_digest() {
        write!(label, "{byte:02x}").unwrap();
    }
    label
}
