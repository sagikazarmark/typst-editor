//! What differs between the web and the desktop: saving files, drafts and flags.

/// Save `bytes` as `name`: a download on the web, a save dialog on the desktop. Returns where
/// it went, or `None` when the user cancelled.
pub async fn save(name: &str, mime: &str, bytes: Vec<u8>) -> Result<Option<String>, String> {
    #[cfg(feature = "desktop")]
    {
        let _ = mime;
        let Some(handle) = rfd::AsyncFileDialog::new()
            .set_file_name(name)
            .save_file()
            .await
        else {
            return Ok(None);
        };
        let path = handle.path().to_path_buf();
        std::fs::write(&path, bytes).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(Some(path.display().to_string()))
    }
    #[cfg(not(feature = "desktop"))]
    {
        use base64::Engine as _;
        let data = base64::engine::general_purpose::STANDARD.encode(bytes);
        let name_js = format!("{name:?}");
        dioxus::prelude::document::eval(&format!(
            "const a = document.createElement('a'); a.href = 'data:{mime};base64,{data}'; \
             a.download = {name_js}; document.body.appendChild(a); a.click(); a.remove();"
        ));
        Ok(Some(name.to_owned()))
    }
}

/// Unsaved work, kept while editing so a reload or a crash does not lose it: the project as a
/// pack, its name, and whether it was opened as a single `.typ` file.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct Draft {
    pub name: String,
    pub typ: bool,
    /// The pack, base64-encoded.
    pub data: String,
}

impl Draft {
    pub fn new(name: String, typ: bool, bytes: &[u8]) -> Self {
        use base64::Engine as _;
        Self {
            name,
            typ,
            data: base64::engine::general_purpose::STANDARD.encode(bytes),
        }
    }

    pub fn bytes(&self) -> Option<Vec<u8>> {
        use base64::Engine as _;
        base64::engine::general_purpose::STANDARD
            .decode(&self.data)
            .ok()
    }
}

/// The draft store: IndexedDB on the web (a pack can outgrow local storage).
#[cfg(not(feature = "desktop"))]
const DRAFTS: &str = r#"
const db = () => new Promise((resolve, reject) => {
  const r = indexedDB.open("typst-editor", 1);
  r.onupgradeneeded = () => r.result.createObjectStore("drafts");
  r.onsuccess = () => resolve(r.result);
  r.onerror = () => reject(r.error);
});
const run = async (mode, f) => {
  const d = await db();
  return await new Promise((resolve, reject) => {
    const t = d.transaction("drafts", mode);
    const req = f(t.objectStore("drafts"));
    t.oncomplete = () => resolve(req.result);
    t.onerror = () => reject(t.error);
  });
};
"#;

/// Keep `draft` as the unsaved work.
pub async fn save_draft(draft: Draft) {
    #[cfg(feature = "desktop")]
    {
        let dir = draft_dir();
        let _ = std::fs::create_dir_all(&dir);
        if let Ok(json) = serde_json::to_vec(&draft) {
            let _ = std::fs::write(dir.join("draft.json"), json);
        }
    }
    #[cfg(not(feature = "desktop"))]
    {
        let eval = dioxus::prelude::document::eval(&format!(
            "{DRAFTS} try {{ const d = await dioxus.recv(); await run('readwrite', (s) => s.put(d, 'current')); }} catch (e) {{}} return 0;"
        ));
        let _ = eval.send(draft);
        let _ = eval.join::<i32>().await;
    }
}

/// The unsaved work of an earlier session, if any.
pub async fn load_draft() -> Option<Draft> {
    #[cfg(feature = "desktop")]
    {
        let json = std::fs::read(draft_dir().join("draft.json")).ok()?;
        serde_json::from_slice(&json).ok()
    }
    #[cfg(not(feature = "desktop"))]
    {
        dioxus::prelude::document::eval(&format!(
            "{DRAFTS} try {{ return (await run('readonly', (s) => s.get('current'))) ?? null; }} catch (e) {{ return null; }}"
        ))
        .join::<Option<Draft>>()
        .await
        .ok()
        .flatten()
    }
}

/// Forget the unsaved work (it was saved or discarded).
pub async fn clear_draft() {
    #[cfg(feature = "desktop")]
    {
        let _ = std::fs::remove_file(draft_dir().join("draft.json"));
    }
    #[cfg(not(feature = "desktop"))]
    {
        let _ = dioxus::prelude::document::eval(&format!(
            "{DRAFTS} try {{ await run('readwrite', (s) => s.delete('current')); }} catch (e) {{}} return 0;"
        ))
        .join::<i32>()
        .await;
    }
}

#[cfg(feature = "desktop")]
fn draft_dir() -> std::path::PathBuf {
    std::env::temp_dir().join("typst-editor")
}

/// Whether the page was opened with `?demo`: start with the tour document.
pub fn demo_requested() -> bool {
    flag("demo")
}

/// Whether experimental features were asked for: `?labs` (web) or `--labs` (desktop).
pub fn labs() -> bool {
    flag("labs")
}

/// Whether the tests asked for chips: `?chips` (web) or `--chips` (desktop).
pub fn chips() -> bool {
    flag("chips")
}

fn flag(name: &str) -> bool {
    #[cfg(target_arch = "wasm32")]
    {
        web_sys::window()
            .and_then(|w| w.location().search().ok())
            .is_some_and(|s| s.trim_start_matches('?').split('&').any(|p| p == name))
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let flag = format!("--{name}");
        std::env::args().any(|a| a == flag)
    }
}
