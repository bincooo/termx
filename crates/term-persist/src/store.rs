//! Filesystem-backed JSON documents and atomic replacement.
//!
//! TermX currently has exactly two persistence documents:
//! - `setting.json`: application configuration, log settings and form data.
//! - `workspace.json`: layout, main-window size and panel split state.

use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Map, Value};

use crate::{AppConfig, FormCollection, FormData, LayoutState};

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// The default TermX configuration directory.
pub fn default_config_dir() -> PathBuf {
    dirs::home_dir()
        .map(|home| home.join(".termx"))
        .unwrap_or_else(|| std::env::temp_dir().join(".termx"))
}

/// Read one JSON document, preserving serde's error kind for malformed data.
pub fn read_json<T>(path: &Path) -> io::Result<T>
where
    T: DeserializeOwned,
{
    let bytes = fs::read(path)?;
    serde_json::from_slice(&bytes)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

/// Read one JSON document, returning `T::default()` only when it does not exist.
/// Malformed or unreadable existing files are reported rather than overwritten.
pub fn read_json_or_default<T>(path: &Path) -> io::Result<T>
where
    T: DeserializeOwned + Default,
{
    match fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(T::default()),
        Err(error) => Err(error),
    }
}

fn temporary_path(path: &Path) -> io::Result<PathBuf> {
    let file_name = path.file_name().ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidInput, "JSON path has no file name")
    })?;
    let sequence = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let mut name = file_name.to_os_string();
    name.push(format!(".{}-{}.tmp", std::process::id(), sequence));
    Ok(path.with_file_name(name))
}

/// Serialize a value as pretty JSON and atomically replace `path`.
///
/// The temporary file is created with owner-only permissions on Unix. A failed
/// serialization or write leaves the previous destination untouched.
pub fn write_json_atomic<T>(path: &Path, value: &T) -> io::Result<()>
where
    T: Serialize + ?Sized,
{
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }

    // A stale temporary file from an earlier process must not prevent a write.
    for _ in 0..32 {
        let temporary = temporary_path(path)?;
        let mut options = fs::OpenOptions::new();
        options.create_new(true).write(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = match options.open(&temporary) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        };

        let write_result = (|| -> io::Result<()> {
            serde_json::to_writer_pretty(&mut file, value).map_err(io::Error::other)?;
            file.write_all(b"\n")?;
            file.sync_all()?;
            Ok(())
        })();
        // Close the temporary file before renaming it, including on Windows.
        drop(file);
        let result = match write_result {
            Ok(()) => fs::rename(&temporary, path),
            Err(error) => Err(error),
        };
        if result.is_err() {
            let _ = fs::remove_file(&temporary);
        }
        return result;
    }

    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "could not allocate a unique JSON temporary file",
    ))
}

fn read_object_or_default(path: &Path) -> io::Result<Map<String, Value>> {
    match fs::read(path) {
        Ok(bytes) => {
            let value: Value = serde_json::from_slice(&bytes)
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
            match value {
                Value::Object(object) => Ok(object),
                _ => Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("{} must contain a JSON object", path.display()),
                )),
            }
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Map::new()),
        Err(error) => Err(error),
    }
}

/// A filesystem store for application configuration, layout and form data.
#[derive(Clone, Debug)]
pub struct Store {
    root: PathBuf,
}

impl Default for Store {
    fn default() -> Self {
        Self::new(default_config_dir())
    }
}

impl Store {
    pub const SETTING_FILE: &'static str = "setting.json";
    pub const WORKSPACE_FILE: &'static str = "workspace.json";
    // Compatibility names for callers that use config/layout terminology.
    pub const CONFIG_FILE: &'static str = "setting.json";
    pub const LAYOUT_FILE: &'static str = "workspace.json";
    pub const RECENT_FILE: &'static str = "recent.json";

    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn setting_path(&self) -> PathBuf {
        self.root.join(Self::SETTING_FILE)
    }

    pub fn workspace_path(&self) -> PathBuf {
        self.root.join(Self::WORKSPACE_FILE)
    }

    pub fn config_path(&self) -> PathBuf {
        self.setting_path()
    }

    pub fn layout_path(&self) -> PathBuf {
        self.workspace_path()
    }

    /// Load a typed settings value from `setting.json`.
    ///
    /// Unknown JSON fields are ignored by serde, allowing log settings, app
    /// configuration and form data to coexist in the same document.
    pub fn load_setting<T>(&self) -> io::Result<T>
    where
        T: DeserializeOwned + Default,
    {
        read_json_or_default(&self.setting_path())
    }

    /// Merge a typed settings object into `setting.json`.
    ///
    /// Existing unrelated fields, including the `forms` collection, are kept.
    pub fn save_setting<T>(&self, value: &T) -> io::Result<()>
    where
        T: Serialize + ?Sized,
    {
        let value = serde_json::to_value(value).map_err(io::Error::other)?;
        let fields = value.as_object().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "settings must serialize as a JSON object",
            )
        })?;
        let mut document = read_object_or_default(&self.setting_path())?;
        for (key, value) in fields {
            document.insert(key.clone(), value.clone());
        }
        write_json_atomic(&self.setting_path(), &document)
    }

    /// Update the JSON object in `setting.json` without replacing unrelated
    /// fields. This is useful for modules with their own typed settings model.
    pub fn update_setting<F>(&self, update: F) -> io::Result<()>
    where
        F: FnOnce(&mut Map<String, Value>) -> io::Result<()>,
    {
        let mut document = read_object_or_default(&self.setting_path())?;
        update(&mut document)?;
        write_json_atomic(&self.setting_path(), &document)
    }

    pub fn load_config(&self) -> io::Result<AppConfig> {
        let config = self.load_setting::<AppConfig>()?;
        config.validate()?;
        Ok(config)
    }

    pub fn save_config(&self, config: &AppConfig) -> io::Result<()> {
        config.validate()?;
        self.save_setting(config)
    }

    /// Form drafts live under the `forms` key in `setting.json`, not in a third
    /// file. Other settings and log fields remain untouched.
    pub fn load_forms(&self) -> io::Result<FormCollection> {
        let document = read_object_or_default(&self.setting_path())?;
        let Some(value) = document.get("forms") else {
            return Ok(FormCollection::new());
        };
        if value.is_null() {
            return Ok(FormCollection::new());
        }
        serde_json::from_value(value.clone())
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
    }

    pub fn save_forms(&self, forms: &FormCollection) -> io::Result<()> {
        self.update_setting(|document| {
            let value = serde_json::to_value(forms).map_err(io::Error::other)?;
            document.insert("forms".to_owned(), value);
            Ok(())
        })
    }

    pub fn load_form(&self, form_id: &str) -> io::Result<FormData> {
        validate_form_id(form_id)?;
        Ok(self
            .load_forms()?
            .get(form_id)
            .cloned()
            .unwrap_or_default())
    }

    pub fn save_form(&self, form_id: &str, data: &FormData) -> io::Result<()> {
        validate_form_id(form_id)?;
        let mut forms = self.load_forms()?;
        forms.insert(form_id.to_owned(), data.clone());
        self.save_forms(&forms)
    }

    pub fn remove_form(&self, form_id: &str) -> io::Result<()> {
        validate_form_id(form_id)?;
        let mut forms = self.load_forms()?;
        if forms.remove(form_id).is_some() {
            self.save_forms(&forms)?;
        }
        Ok(())
    }

    /// Load layout, main-window size and panel split state from
    /// `workspace.json`.
    pub fn load_workspace(&self) -> io::Result<LayoutState> {
        let mut workspace = read_json_or_default::<LayoutState>(&self.workspace_path())?;
        workspace.clamp_sizes();
        Ok(workspace)
    }

    /// Save all workspace fields while retaining unrelated fields already
    /// present in `workspace.json`.
    pub fn save_workspace(&self, workspace: &LayoutState) -> io::Result<()> {
        let value = serde_json::to_value(workspace).map_err(io::Error::other)?;
        let fields = value.as_object().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "workspace must serialize as a JSON object",
            )
        })?;
        let mut document = read_object_or_default(&self.workspace_path())?;
        for (key, value) in fields {
            document.insert(key.clone(), value.clone());
        }
        write_json_atomic(&self.workspace_path(), &document)
    }

    /// Layout terminology aliases for existing `MainView` callers.
    pub fn load_layout(&self) -> io::Result<LayoutState> {
        self.load_workspace()
    }

    pub fn save_layout(&self, layout: &LayoutState) -> io::Result<()> {
        self.save_workspace(layout)
    }

    pub fn recent_path(&self) -> PathBuf {
        self.root.join(Self::RECENT_FILE)
    }

    /// Load the recently opened sessions from `recent.json`.
    pub fn load_recent(&self) -> io::Result<crate::recent::RecentSessions> {
        read_json_or_default(&self.recent_path())
    }

    /// Save the recently opened sessions to `recent.json`.
    pub fn save_recent(&self, recent: &crate::recent::RecentSessions) -> io::Result<()> {
        write_json_atomic(&self.recent_path(), recent)
    }
}

fn validate_form_id(form_id: &str) -> io::Result<()> {
    if form_id.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "form ID must not be empty",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PaneZone;

    fn temp_dir() -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "termx-persist-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn forms_and_settings_share_setting_json() {
        let root = temp_dir();
        let store = Store::new(root.clone());
        let mut config = AppConfig::default();
        config.language = "zh".to_owned();
        store.save_config(&config).unwrap();

        let mut connection = FormData::new();
        connection.insert(
            "host".to_owned(),
            Value::String("localhost".to_owned()),
        );
        store.save_form("connection", &connection).unwrap();

        let mut logging = FormData::new();
        logging.insert("level".to_owned(), Value::String("info".to_owned()));
        store.save_form("logging", &logging).unwrap();

        assert_eq!(store.load_config().unwrap().language, "zh");
        assert_eq!(store.load_form("connection").unwrap(), connection);
        assert_eq!(store.load_form("logging").unwrap(), logging);
        assert!(store.load_form("missing").unwrap().is_empty());
        assert!(store.setting_path().ends_with("setting.json"));
        store.remove_form("connection").unwrap();
        assert!(store.load_form("connection").unwrap().is_empty());
        assert_eq!(store.load_form("logging").unwrap(), logging);
        assert_eq!(store.load_config().unwrap().language, "zh");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn workspace_save_preserves_unknown_fields_and_window_size() {
        let root = temp_dir();
        let store = Store::new(root.clone());
        fs::write(
            store.workspace_path(),
            br#"{"left_width":400,"window_width":1200,"future":{"keep":true}}"#,
        )
        .unwrap();

        let mut workspace = store.load_workspace().unwrap();
        assert_eq!(workspace.left_width, 400.0);
        assert_eq!(workspace.window_width, 1200.0);
        workspace.set_window_size(1280.0, 800.0);
        workspace.set_split_ratio(PaneZone::Left, 0.25);
        workspace.set_split_ratio(PaneZone::Right, 0.5);
        workspace.set_footer_split_ratio(0.75);
        workspace.set_panel_split(PaneZone::Left, true);
        workspace.set_panel_split(PaneZone::Right, true);
        workspace.set_panel_split(PaneZone::Footer, true);
        store.save_workspace(&workspace).unwrap();

        let document: Value = read_json(&store.workspace_path()).unwrap();
        assert_eq!(document["window_width"].as_f64(), Some(1280.0));
        assert_eq!(document["window_height"].as_f64(), Some(800.0));
        assert_eq!(document["left_split_ratio"].as_f64(), Some(0.25));
        assert_eq!(document["right_split_ratio"].as_f64(), Some(0.5));
        assert_eq!(document["footer_split_ratio"].as_f64(), Some(0.75));
        assert_eq!(document["left_panel_split"].as_bool(), Some(true));
        assert_eq!(document["right_panel_split"].as_bool(), Some(true));
        assert_eq!(document["footer_panel_split"].as_bool(), Some(true));
        assert_eq!(document["future"]["keep"].as_bool(), Some(true));
        assert!(store.workspace_path().ends_with("workspace.json"));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn missing_documents_use_defaults() {
        let root = temp_dir();
        let store = Store::new(root.clone());
        assert_eq!(store.load_config().unwrap().language, "en");
        assert!(store.load_workspace().unwrap().left_panel_visible);
        assert!(store.load_forms().unwrap().is_empty());
        fs::remove_dir_all(root).unwrap();
    }
}
