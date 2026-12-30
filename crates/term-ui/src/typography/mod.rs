//! UI font family and scale, independent of terminal glyphs.
static UI_FONT_OVERRIDE: std::sync::RwLock<Option<String>> = std::sync::RwLock::new(None);
static RESOLVED_UI_FONT: std::sync::RwLock<Option<(String, Option<gpui::SharedString>)>> =
    std::sync::RwLock::new(None);

/// Set the selected UI family without affecting terminal glyph fonts.
pub fn set_ui_font_family(font: Option<String>) {
    *UI_FONT_OVERRIDE.write().unwrap_or_else(|e| e.into_inner()) = font;
    *RESOLVED_UI_FONT.write().unwrap_or_else(|e| e.into_inner()) = None;
}

/// Current explicit family, if one is selected.
#[must_use]
pub fn ui_font_family_override() -> Option<gpui::SharedString> {
    UI_FONT_OVERRIDE
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .map(|font| gpui::SharedString::from(font.clone()))
}

/// Resolve an explicit family once per setting, falling back when it is not installed.
/// Setting the family again invalidates the cache so newly available fonts can be used.
pub fn resolve_ui_font_override(window: &gpui::Window) -> Option<gpui::SharedString> {
    let requested = ui_font_family_override()?;
    if let Some((name, result)) = RESOLVED_UI_FONT
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        && name == requested.as_ref()
    {
        return result.clone();
    }
    let result = window
        .text_system()
        .all_font_names()
        .into_iter()
        .find(|name| name.eq_ignore_ascii_case(requested.as_ref()))
        .map(gpui::SharedString::from);
    *RESOLVED_UI_FONT.write().unwrap_or_else(|e| e.into_inner()) =
        Some((requested.to_string(), result.clone()));
    result
}

/// Scale ordinary UI text independently of terminal glyphs.
static UI_FONT_SIZE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(13);

/// Update the UI base size; invalid settings are clamped to the compact layout range.
pub fn set_ui_font_size(size: u32) {
    UI_FONT_SIZE.store(size.clamp(10, 16), std::sync::atomic::Ordering::Relaxed);
}

/// Scale a default UI text size by the configured base size.
#[must_use]
pub fn ui_text_size(default: f32) -> gpui::Pixels {
    gpui::px(default * UI_FONT_SIZE.load(std::sync::atomic::Ordering::Relaxed) as f32 / 12.0)
}
