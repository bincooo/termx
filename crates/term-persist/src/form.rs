//! Form draft data.
//!
//! Values stay as JSON so text, numbers, booleans, selections and nested form
//! state can share `setting.json` without coupling this crate to individual
//! forms. The collection is stored under the document's `forms` key.

use std::collections::BTreeMap;

use serde_json::Value;

/// Fields and values belonging to one form.
pub type FormData = BTreeMap<String, Value>;

/// All saved forms, keyed by a stable caller-provided form ID.
pub type FormCollection = BTreeMap<String, FormData>;
