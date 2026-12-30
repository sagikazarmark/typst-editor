/// One per open project, shared by all of its editor roots. FontFaceSet is document-wide,
/// so never register a file under its real family (or a name supplied by the project).
#[derive(Default)]
pub(crate) struct ProjectFonts {
    faces: Vec<web_sys::FontFace>,
    style: String,
}

impl ProjectFonts {
    pub fn new(files: &[Vec<u8>]) -> Self {
        let mut fonts = Self::default();
        for file in files {
            fonts.add(file);
        }
        fonts
    }

    pub fn add(&mut self, file: &[u8]) {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let Some(document) = web_sys::window().and_then(|w| w.document()) else {
            return;
        };
        let alias = format!("te-project-{}", NEXT.fetch_add(1, Ordering::Relaxed));
        // A binary source loads directly, without a URL or a base64 copy in the DOM.
        if let Ok(face) = web_sys::FontFace::new_with_u8_array(&alias, file)
            && document.fonts().add(&face).is_ok()
        {
            self.faces.push(face);
            if self.style.is_empty() {
                self.style.push_str("--project-fonts: ");
            }
            self.style.push_str(&alias);
            self.style.push_str(", ");
        }
    }

    pub fn style(&self) -> Option<String> {
        // Dioxus preserves omitted properties when updating an inline style. Remove
        // the attribute altogether when switching to a project without fonts.
        (!self.style.is_empty()).then(|| self.style.clone())
    }
}

impl Drop for ProjectFonts {
    fn drop(&mut self) {
        if let Some(document) = web_sys::window().and_then(|w| w.document()) {
            let fonts = document.fonts();
            for face in &self.faces {
                fonts.delete(face);
            }
        }
    }
}
