//! Menu geometry regression tests.
use super::*;
use term_theme::{Theme, ThemeMode};

#[test]
fn menu_height_includes_both_equal_insets_and_dividers() {
    assert_eq!(menu_panel_height(0, 0), 10.0);
    assert_eq!(
        menu_panel_height_at_scale(13, 6, 1.0),
        menu_panel_height(13, 6)
    );
    // 31px rows and 1+4+4px separators are rounded independently.
    assert_eq!(
        menu_panel_height_at_scale(13, 6, 1.1),
        (13.0 * 34.0 + 6.0 * 9.0 + 2.0 * 5.0) / 1.1
    );
    assert_eq!(menu_panel_height(3, 1), 3.0 * 31.0 + 9.0 + 10.0);
    assert_eq!(
        menu_panel_height(12, 3),
        12.0 * 31.0 + 3.0 * 9.0 + 10.0
    );
}
