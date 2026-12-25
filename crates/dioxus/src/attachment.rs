//! One subscription per editor, independent of which surfaces are mounted.

use super::*;
use diotypst::Project;
use engine::project_text;
use typst_session::{Driver as LiveDriver, DriverState};

impl Editor {
    /// Open a standalone project, starting its driver once. Each independent
    /// field should call this on its own editor.
    pub fn open(mut self, session: Session) {
        let main = session.main_path().to_owned();
        let Some(text) = session.text(&main).map(str::to_owned) else {
            self.set_message(Some(format!("{main} is not valid UTF-8 source")));
            return;
        };
        let paths = session.paths();
        #[cfg(target_arch = "wasm32")]
        let fonts = fonts::ProjectFonts::new(session.project_fonts());
        let (driver, _) = Driver::new(session);
        self.bind(Some(driver.live().clone()), Some(driver));
        #[cfg(target_arch = "wasm32")]
        self.project_fonts.set(fonts);
        self.paths.set(paths);
        self.main.set(main.clone());
        self.load(main, text);
    }

    /// Attach to the host's running project. The entrypoint is read in FIFO
    /// order, even after errors. Mount editing controls when [`Self::is_open`].
    /// Reattaching the same driver is a no-op, including any upload hook.
    ///
    /// Keep a driver clone in the workspace. It owns packages, the environment,
    /// saving and shutdown. Use one editor per project and as many roots as
    /// needed. Edits go straight to the driver. Observe [`Self::text`] and
    /// [`Self::open_path`] to update a host model; don't publish them again.
    /// Route host edits of the active file through [`Self::set_text`] to order
    /// them synchronously with typing. Other driver publications are observed
    /// without writing back or remounting an unchanged input.
    pub fn attach(self, live: LiveDriver) {
        if self.live.peek().as_ref() != Some(&live) {
            self.bind(Some(live), None);
        }
    }

    /// Attach with a synchronous host storage hook for Insert → Upload an image.
    /// Accept the picker filename and bytes, persist them in the host model,
    /// and return the actual project-relative path (without a leading slash).
    /// The host publishes the asset to the driver through its usual model sync.
    /// Return a fresh normalized path. Do not edit or rebind the editor in
    /// this callback. The picker reports errors via [`Self::message`]; direct
    /// callers receive a `Result`. See [`Self::insert_image`] for partial success.
    /// Replaces the hook even on the same driver. A new binding or detach clears it.
    pub fn attach_with_image_upload(
        mut self,
        live: LiveDriver,
        upload: impl Fn(&str, Vec<u8>) -> Result<String, String> + 'static,
    ) {
        self.attach(live);
        self.image_upload.set(Some(Rc::new(upload)));
    }

    /// Release the subscription and editor handle without shutting down other owners.
    pub fn detach(self) {
        self.bind(None, None);
    }

    fn bind(mut self, live: Option<LiveDriver>, driver: Option<Driver>) {
        // Save points from independent editors must not compare equal.
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        self.session_id
            .set(NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
        self.failure.set(Arc::default());
        self.popover.set(None);
        self.message.set(None);
        self.note.set(None);
        self.driver.set(driver);
        self.image_upload.set(None);
        self.live.set(live);
        self.state.set(None);
        self.encoded.set(None);
        #[cfg(target_arch = "wasm32")]
        self.project_fonts.set(fonts::ProjectFonts::default());
        self.edits.set(SavePoint {
            session: *self.session_id.peek(),
            ..Default::default()
        });
        if self.driver.peek().is_none() {
            self.paths.set(Vec::new());
            self.main.set(String::new());
            self.load(String::new(), String::new());
        }
    }

    pub(super) fn load(mut self, path: String, text: String) {
        self.open.set(path);
        self.rich.write().load(&text);
        self.text.set(Arc::new(text));
        *self.loaded.write() += 1;
        self.marker.set(None);
        self.page_caret.set(None);
        self.cursor.set(None);
    }

    /// Reactive readiness: the active file has been read, not necessarily compiled.
    /// Shutdown is observed asynchronously. Submission can still fail.
    pub fn is_open(&self) -> bool {
        self.live.read().is_some() && !self.open.read().is_empty()
    }

    /// Standalone save and resource policy (nonreactive). For attached projects use [`Self::live`].
    pub fn driver(&self) -> Option<Driver> {
        self.driver.peek().clone()
    }

    /// The same live project for additional viewers, reads and queries (reactive).
    pub fn live(&self) -> Option<LiveDriver> {
        self.live.read().clone()
    }

    /// Last publication, including queued work (reactive). Use the displayed
    /// generation for navigation, never the numeric attempt count.
    pub fn state(&self) -> Option<DriverState> {
        self.state.read().clone()
    }

    /// Compatibility view with encoded images (reactive). [`Pages`] uses the
    /// shared viewer instead; these URLs are only built on explicit request.
    pub fn snapshot(&self) -> Option<Arc<Snapshot>> {
        let state = self.state()?;
        let mut encoded = self.encoded;
        let view = Snapshot::published(&state, encoded.peek().as_deref(), self.driver().as_ref())?;
        let view = Arc::new(view);
        encoded.set(Some(view.clone()));
        Some(view)
    }

    // Only the binding is reactive. A new binding cancels the previous task;
    // also check its identity across awaits before touching any signals.
    pub(super) async fn subscribe(mut self) {
        let Some(live) = self.live() else { return };
        let id = *self.session_id.peek();
        let external = self.driver().is_none();
        let mut updates = live.subscribe();
        while let Some(state) = updates.next().await {
            if *self.session_id.peek() != id {
                return;
            }
            let failed = !state.pending && self.failure.peek().lock().unwrap().is_some();
            if failed || external && (!state.pending || self.open.peek().is_empty()) {
                // Project clones share file bytes. A newer submission (including
                // local typing) invalidates this read; its publication follows.
                let Some(project) = live.read(|world| world.project().clone()).await else {
                    break;
                };
                if *self.session_id.peek() != id {
                    return;
                }
                if live.state().requested != state.requested {
                    continue;
                }
                self.sync_project(&project);
                if failed && let Some(message) = self.failure.peek().lock().unwrap().take() {
                    self.message.set(Some(message));
                }
            }
            self.publish(state);
        }
        if *self.session_id.peek() == id {
            self.publish(live.state());
            self.message.set(Some("The project was closed.".into()));
            self.live.set(None);
            self.driver.set(None);
            self.image_upload.set(None);
        }
    }

    fn publish(mut self, state: DriverState) {
        if self
            .state
            .peek()
            .as_ref()
            .and_then(DriverState::current_generation)
            != state.current_generation()
        {
            self.marker.set(None);
            self.page_caret.set(None);
        }
        self.state.set(Some(state));
    }

    fn sync_project(mut self, project: &Project) {
        let mut paths: Vec<_> = project
            .files()
            .iter()
            .map(|f| f.path().get_without_slash().to_owned())
            .collect();
        paths.sort();
        if *self.paths.peek() != paths {
            self.paths.set(paths);
        }
        let main = project.root_path().get_without_slash();
        if *self.main.peek() != main {
            self.main.set(main.to_owned());
        }
        let path = self.open.peek().clone();
        if let Some(text) = project_text(project, &path) {
            if self.text.peek().as_str() != text {
                // This edit is already in the driver. Preserve visual undo,
                // without incrementing the local publication counter.
                self.prepare_replacement(text);
                self.text.set(Arc::new(text.to_owned()));
            }
        } else if let Some(text) = project_text(project, main) {
            if path.is_empty() {
                self.message.set(None);
            }
            self.load(main.to_owned(), text.to_owned());
        } else {
            if !path.is_empty() {
                self.load(String::new(), String::new());
            }
            self.message
                .set(Some(format!("{main} is not valid UTF-8 source")));
        }
    }
}
