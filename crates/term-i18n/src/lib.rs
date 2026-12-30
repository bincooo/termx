//! English-first UI localization backed by embedded JSON language packs
//! (`locales/en.json`, `locales/zh.json`), parsed once into static catalogs.
//! Language packs may nest arbitrarily deep; nested objects flatten to
//! dot-separated keys, so `{ "window": { "minimize": "Minimize" } }` is
//! addressed as `window.minimize`. Translate only application-owned text,
//! never user data.
use serde::{Deserialize, Serialize};
use std::cell::Cell;
use std::collections::HashMap;
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    #[default]
    English,
    Chinese,
}
impl Language {
    /// Locale file stem (`locales/<name>.json`) backing this language.
    #[must_use]
    pub const fn file_name(self) -> &'static str {
        match self {
            Language::English => "en",
            Language::Chinese => "zh",
        }
    }

    /// Language selected by locale file stem; unknown names fall back to English.
    #[must_use]
    pub fn from_file_name(name: &str) -> Language {
        match name {
            "zh" => Language::Chinese,
            _ => Language::English,
        }
    }
}

thread_local! { static UI_LANGUAGE: Cell<Language> = const { Cell::new(Language::English) }; }

/// Sets the current language by locale file name (`"en"`, `"zh"`) on the UI thread.
/// Unknown names fall back to English. The caller owns persistence and refresh.
pub fn set_language(name: &str) {
    UI_LANGUAGE.with(|value| value.set(Language::from_file_name(name)));
}
#[must_use]
pub fn language() -> Language {
    UI_LANGUAGE.with(Cell::get)
}

const EN_JSON: &str = include_str!("../locales/en.json");
const ZH_JSON: &str = include_str!("../locales/zh.json");

fn catalog_for(language: Language) -> &'static HashMap<String, String> {
    match language {
        Language::English => {
            static CATALOG: OnceLock<HashMap<String, String>> = OnceLock::new();
            CATALOG.get_or_init(|| parse_catalog(EN_JSON))
        }
        Language::Chinese => {
            static CATALOG: OnceLock<HashMap<String, String>> = OnceLock::new();
            CATALOG.get_or_init(|| parse_catalog(ZH_JSON))
        }
    }
}

fn parse_catalog(json: &str) -> HashMap<String, String> {
    let mut catalog = HashMap::new();
    if let Ok(value) = serde_json::from_str::<serde_json::Value>(json) {
        flatten_catalog("", &value, &mut catalog);
    }
    catalog
}

/// Recursively flattens nested JSON objects into dot-separated keys;
/// string leaves become entries, non-string leaves are ignored.
fn flatten_catalog(prefix: &str, value: &serde_json::Value, catalog: &mut HashMap<String, String>) {
    match value {
        serde_json::Value::Object(entries) => {
            for (key, entry) in entries {
                let flattened = if prefix.is_empty() {
                    key.clone()
                } else {
                    format!("{prefix}.{key}")
                };
                flatten_catalog(&flattened, entry, catalog);
            }
        }
        serde_json::Value::String(text) if !prefix.is_empty() => {
            catalog.insert(prefix.to_owned(), text.clone());
        }
        _ => {}
    }
}

/// Translate an English application message into `language`; missing entries fall back to English.
#[must_use]
pub fn translate(language: Language, english: &str) -> &str {
    catalog_for(language)
        .get(english)
        .map_or(english, String::as_str)
}

/// Translate an English catalog key into the current UI language.
/// Call sites pass English keys; missing entries fall back to the key itself.
#[must_use]
pub fn i18n(english: &str) -> &str {
    translate(language(), english)
}

/// Translate an English catalog key and fill in `{name}` placeholders.
///
/// This is the parameterized form of [`i18n`]: substitution happens here, so
/// call sites only pass the values. Unknown placeholders are left untouched.
#[must_use]
pub fn i18n_args(english: &str, args: &[(&str, &str)]) -> String {
    let mut message = i18n(english).to_owned();
    for (name, value) in args {
        message = message.replace(&format!("{{{name}}}"), value);
    }
    message
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn english_keys_translate_to_chinese_and_fall_back_to_english() {
        assert_eq!(translate(Language::English, "window.minimize"), "Minimize");
        assert_eq!(translate(Language::Chinese, "window.minimize"), "最小化");
        assert_eq!(translate(Language::Chinese, "window.close"), "关闭窗口");
        assert_eq!(
            translate(Language::Chinese, "untranslated-key"),
            "untranslated-key"
        );
    }
    #[test]
    fn languages_serialize_and_legacy_missing_field_defaults_to_english() {
        assert_eq!(Language::default(), Language::English);
        assert_eq!(
            serde_json::to_string(&Language::English).unwrap(),
            "\"english\""
        );
        assert_eq!(
            serde_json::from_str::<Language>("\"chinese\"").unwrap(),
            Language::Chinese
        );
        #[derive(Deserialize)]
        struct LegacyConfig {
            #[serde(default)]
            language: Language,
        }
        assert_eq!(
            serde_json::from_str::<LegacyConfig>("{}").unwrap().language,
            Language::English
        );
    }
    #[test]
    fn ui_thread_local_language_and_unknown_keys_fall_back() {
        set_language("en");
        assert_eq!(i18n("window.minimize"), "Minimize");
        set_language("zh");
        assert_eq!(i18n("window.minimize"), "最小化");
        assert_eq!(i18n("window.maximize"), "最大化");
        assert_eq!(i18n("unknown-key"), "unknown-key");
        set_language("fr");
        assert_eq!(language(), Language::English);
        assert_eq!(i18n("window.minimize"), "Minimize");
        set_language("en");
    }

    #[test]
    fn language_file_names_round_trip() {
        assert_eq!(Language::English.file_name(), "en");
        assert_eq!(Language::Chinese.file_name(), "zh");
        assert_eq!(Language::from_file_name("en"), Language::English);
        assert_eq!(Language::from_file_name("zh"), Language::Chinese);
        assert_eq!(Language::from_file_name(""), Language::English);
    }

    #[test]
    fn nested_json_flattens_to_dot_keys() {
        let catalog = parse_catalog(
            r#"{"window":{"minimize":"Minimize","nested":{"deep":"Deep"}},"flat.key":"Flat","count":3,"empty":{}}"#,
        );
        assert_eq!(catalog.get("window.minimize").map(String::as_str), Some("Minimize"));
        assert_eq!(
            catalog.get("window.nested.deep").map(String::as_str),
            Some("Deep")
        );
        assert_eq!(catalog.get("flat.key").map(String::as_str), Some("Flat"));
        assert_eq!(catalog.len(), 3, "non-string and empty nodes are skipped");
        assert!(parse_catalog("not json").is_empty());
    }

    #[test]
    fn remaining_catalog_keys_have_both_languages() {
        for (key, english) in [
            (
                "theme.switch_tip",
                "Switch interface theme (current: {theme})",
            ),
            ("theme.gold_name", "Gold theme"),
            (
                "lock.screen_tip",
                "Lock screen (right-click to set password)",
            ),
        ] {
            assert_eq!(translate(Language::English, key), english);
            assert_ne!(
                translate(Language::Chinese, key),
                english,
                "missing translation: {key}"
            );
        }
    }

    #[test]
    fn catalog_keys_and_values_are_unique() {
        let zh_catalog = catalog_for(Language::Chinese);
        let en_catalog = catalog_for(Language::English);
        assert!(!zh_catalog.is_empty(), "Chinese catalog failed to load");
        assert_eq!(en_catalog.len(), zh_catalog.len(), "locale key sets differ");
        let mut owners: std::collections::HashMap<&str, Vec<&str>> =
            std::collections::HashMap::new();
        for (key, zh) in zh_catalog.iter() {
            assert_eq!(translate(Language::Chinese, key), zh.as_str());
            assert_eq!(
                translate(Language::English, key),
                en_catalog.get(key).unwrap().as_str()
            );
            owners.entry(zh.as_str()).or_default().push(key.as_str());
        }
        for (zh, keys) in owners {
            assert_eq!(keys.len(), 1, "duplicate Chinese value: {zh} for {keys:?}");
        }
    }
}
