//! Application-wide configuration data.

use std::io;

use serde::{Deserialize, Serialize};
use term_theme::{Metrics, ThemeMode};

/// Serializable application preferences stored in `setting.json`.
///
/// `Store` merges these known fields into the JSON object, so unrelated log,
/// form and future fields are preserved without being deserialized into this
/// type and accidentally written back with stale values.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub theme_mode: ThemeMode,
    pub language: String,
    pub font_size_px: f32,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            theme_mode: ThemeMode::Dark,
            language: "en".to_owned(),
            font_size_px: Metrics::default().terminal_font_size,
        }
    }
}

impl AppConfig {
    pub fn validate(&self) -> io::Result<()> {
        if !self.font_size_px.is_finite() || !(10.0..=24.0).contains(&self.font_size_px) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "font_size_px must be a finite value between 10 and 24",
            ));
        }
        Ok(())
    }
}

/// Short alias for callers that prefer `term_persist::Config`.
pub type Config = AppConfig;
