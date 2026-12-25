//! Editor adapters over the shared driver's inbox, queries and subscriptions.

use crate::layout::ExportPolicy;
use crate::pack::Resources;
use crate::{
    EditingLayout, Generation, Geometry, Inputs, Recovery, RenderedPage, Session, SessionError,
    Snapshot,
};
use std::sync::{Arc, Mutex};

/// One shared live driver, plus the standalone project's resource policy.
#[derive(Clone)]
pub struct Driver {
    live: typst_session::Driver,
    resources: Arc<Mutex<Resources>>,
}

impl Driver {
    pub fn new(session: Session) -> (Self, Snapshots) {
        let live = match session.source {
            Some(source) => typst_session::Driver::with_packages(session.live, source),
            None => typst_session::Driver::new(session.live),
        };
        let resources = Arc::new(Mutex::new(session.resources));
        let snapshots = Snapshots {
            updates: live.subscribe(),
            pages: session.pages,
            resources: resources.clone(),
        };
        (Self { live, resources }, snapshots)
    }

    /// Clone this handle to subscribe to the very same project in another view.
    pub fn live(&self) -> &typst_session::Driver {
        &self.live
    }

    pub(crate) fn font_diagnostics(&self) -> Vec<crate::Diagnostic> {
        self.resources.lock().unwrap().font_diagnostics().collect()
    }

    /// Queue a raw Typkit input change. Success means accepted, not applied
    /// or compiled. Handle edit errors inside the callback; don't block it.
    pub fn update(
        &self,
        edit: impl FnOnce(&mut typst_session::Session) + Send + 'static,
    ) -> Result<(), typst_session::Closed> {
        self.live.update(edit)
    }

    /// Navigate the displayed generation, discarding superseded answers.
    pub async fn query<R: Send + 'static>(
        &self,
        generation: Generation,
        f: impl FnOnce(EditingLayout<'_>) -> R + Send + 'static,
    ) -> Option<R> {
        Geometry::default().query(&self.live, generation, f).await
    }

    /// Export only a current successful layout with the project's exact resources.
    /// `None` means unavailable or superseded; `Some(Err(_))` is an export failure.
    pub async fn pdf(&self, generation: Generation) -> Option<Result<Vec<u8>, SessionError>> {
        let resources = self.resources.clone();
        self.live
            .query(generation, move |layout| {
                let policy = ExportPolicy::new(&resources.lock().unwrap());
                policy.pdf(&layout)
            })
            .await
    }

    /// Inspect inputs in submission order, even after a failed compile.
    pub async fn read<R: Send + 'static>(
        &self,
        f: impl FnOnce(Inputs<'_>) -> R + Send + 'static,
    ) -> Option<R> {
        let resources = self.resources.clone();
        let live = self.live.clone();
        self.live
            .read(move |world| {
                // Read acquisitions on the owner, in order with package installations.
                f(Inputs {
                    world,
                    resources: &resources.lock().unwrap(),
                    resolved: &live.state().resolved,
                })
            })
            .await
    }

    /// Return validation errors to a resource picker without a separate job loop.
    pub async fn recover<R: Send + 'static>(
        &self,
        f: impl FnOnce(&mut Recovery<'_>) -> R + Send + 'static,
    ) -> Option<R> {
        let (tx, rx) = futures_channel::oneshot::channel();
        let resources = self.resources.clone();
        self.live
            .update(move |live| {
                let result = f(&mut Recovery {
                    live,
                    resources: &mut resources.lock().unwrap(),
                });
                let _ = tx.send(result);
            })
            .ok()?;
        rx.await.ok()
    }
}

/// Latest completed publications only. Does not keep the driver alive.
pub struct Snapshots {
    updates: typst_session::Updates,
    pages: Arc<[RenderedPage]>,
    resources: Arc<Mutex<Resources>>,
}

impl Snapshots {
    pub async fn next(&mut self) -> Option<Arc<Snapshot>> {
        loop {
            let state = self.updates.next().await?;
            if !state.pending {
                let pages = crate::preview::images(&state.snapshot, &self.pages);
                let fonts = self.resources.lock().unwrap().font_diagnostics().collect();
                let Some(view) = Snapshot::project(&state, pages, fonts) else {
                    continue;
                };
                self.pages = view.pages.clone();
                return Some(Arc::new(view));
            }
        }
    }
}
