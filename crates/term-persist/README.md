# term-persist

`term-persist` provides filesystem-backed JSON persistence without depending on
GPUI, `term-app` or `term-log`.

## Documents

`Store::default()` uses `~/.termx`. It currently writes exactly two documents:

- `setting.json`: application preferences, log settings and form drafts. Form
  drafts are stored under the document's `forms` key, keyed by a stable form ID.
  Each form value is a JSON object of field names to JSON values (`FormData`).
- `workspace.json`: `LayoutState`, including panel visibility, panel widths and
  heights, `left_panel_split`, `right_panel_split`, `footer_panel_split`, the
  left/right/footer internal split ratios (`left_split_ratio`,
  `right_split_ratio`, and `footer_split_ratio`), and the main window's
  `window_width` and `window_height` in logical pixels. Side-panel splits are
  vertical; the footer split is horizontal (left/right panes).

Missing documents load their default values. Malformed existing documents return
an error instead of being silently replaced. Typed settings and form updates
merge into `setting.json`, and workspace updates merge into `workspace.json`, so
unrelated fields are preserved. Writes use a uniquely named temporary file,
sync it, close it, and atomically rename it over the destination. Temporary files
are owner-only on Unix.

```rust
use term_persist::{FormData, Store};

fn example() -> std::io::Result<()> {
    let store = Store::default();
    let workspace = store.load_workspace()?;
    store.save_workspace(&workspace)?;

    let mut draft = FormData::new();
    draft.insert("host".into(), "localhost".into());
    store.save_form("connection", &draft)?;
    Ok(())
}
```

`read_json`, `read_json_or_default`, and `write_json_atomic` are also public for
existing modules that need the same storage guarantees without using the
`Store` facade.
