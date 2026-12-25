//! Typst Universe packages (`@preview/…`) for [`Session::with_packages`](crate::Session).
//!
//! - **Native:** the local package directory first (`@local` and any other namespace, as
//!   `typst compile` looks them up), then the Universe registry through the package cache that
//!   `typst` itself uses: a package downloaded once is found there by both.
//! - **WASM:** the browser fetches archives from the registry, which allows cross-origin
//!   requests. Nothing is kept between page loads beyond the browser's HTTP cache.

use std::sync::Arc;

use typst_embed::PackageSource;

/// Packages from Typst Universe, plus local packages on desktop.
#[cfg(not(target_arch = "wasm32"))]
pub fn universe_packages() -> Arc<dyn PackageSource> {
    use typst_package_source::{RustlsDownloader, SyncPackageSourceChain};

    let downloader = RustlsDownloader::new(concat!("typst-editor/", env!("CARGO_PKG_VERSION")));
    Arc::new(SyncPackageSourceChain::universe(downloader))
}

/// Packages from Typst Universe.
#[cfg(target_arch = "wasm32")]
pub fn universe_packages() -> Arc<dyn PackageSource> {
    Arc::new(typst_package_source::FetchPackageSource::universe())
}
