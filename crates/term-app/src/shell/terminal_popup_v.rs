//! Floating command-history suggestion list for the terminal input line.
//!
//! `MainView` mounts this list as a detached layer above the window content.
//! This module owns its placement, clamping, badge text and rows. The terminal
//! view keeps the input state, and the rows call back into it to insert a
//! command or close the list.

use gpui::{
    AnyElement, App, Bounds, InteractiveElement, IntoElement, MouseButton, ParentElement,
    Pixels, SharedString, StatefulInteractiveElement, Styled, WeakEntity, Window, div, px,
};
use term_terminal::HistorySuggestion;
use term_ui::forms::{
    positioned_select_menu, select_menu_height_at_scale, select_option, select_value,
};
use term_ui::theme::{Theme as UiTheme, to_hsla};
use term_ui::typography::ui_text_size;

use super::terminal_v::{TerminalView, terminal_font_features};

/// Vertical offset that lifts the list slightly towards the cursor row.
const TERMINAL_HISTORY_DROPDOWN_LIFT: f32 = 2.0;
/// Gap kept between the list and the cursor row and between the list and the
/// content edges.
const HISTORY_EDGE_MARGIN: f32 = 4.0;
/// Largest use count shown in a row pill. Larger counts show this number with a `+` marker.
const HISTORY_USE_BADGE_LIMIT: usize = 99;

/// Number shown inside the use-count pill. Counts above the limit show the
/// limit itself; the overflow marker is drawn separately.
pub(super) fn history_use_badge(uses: usize) -> String {
    format!("×{}", uses.min(HISTORY_USE_BADGE_LIMIT))
}

/// Whether the count exceeds the pill limit and needs the `+` marker.
pub(super) fn history_use_overflows(uses: usize) -> bool {
    uses > HISTORY_USE_BADGE_LIMIT
}

/// Top edge of the list in content-local pixels.
///
/// The list opens below the cursor row when it fits inside the terminal
/// viewport. Otherwise it flips above the cursor row. If neither fits, it is
/// clamped into the viewport. The result is always kept inside the window
/// content area.
pub(super) fn history_dropdown_top(
    cursor_y: f32,
    line_height: f32,
    height: f32,
    viewport_top: f32,
    viewport_bottom: f32,
    content_height: f32,
) -> f32 {
    let below_top = cursor_y + line_height + HISTORY_EDGE_MARGIN - TERMINAL_HISTORY_DROPDOWN_LIFT;
    let above_top = cursor_y - height - TERMINAL_HISTORY_DROPDOWN_LIFT;
    let top = if below_top + height + HISTORY_EDGE_MARGIN <= viewport_bottom {
        below_top
    } else if above_top - HISTORY_EDGE_MARGIN >= viewport_top {
        above_top
    } else {
        below_top.clamp(
            viewport_top + HISTORY_EDGE_MARGIN,
            (viewport_bottom - height - HISTORY_EDGE_MARGIN)
                .max(viewport_top + HISTORY_EDGE_MARGIN),
        )
    };
    top.clamp(
        HISTORY_EDGE_MARGIN,
        (content_height - height - HISTORY_EDGE_MARGIN).max(HISTORY_EDGE_MARGIN),
    )
}

/// Use count on the right of a row: a fully rounded, bordered pill with a
/// darker track background and muted text, centred in a fixed width. Counts
/// above the limit get a bold `+` marker in the primary ink at the top-right corner.
fn history_use_count(uses: usize, cx: &gpui::App) -> gpui::Div {
    let ui = UiTheme::get(cx).ui;
    let mut pill = div()
        .relative()
        .h(px(15.0))
        .w(px(26.0))
        .px(px(3.0))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(7.5))
        .border_1()
        .border_color(to_hsla(ui.control_line))
        .bg(to_hsla(ui.segmented_track))
        .whitespace_nowrap()
        .text_color(to_hsla(ui.muted))
        .text_size(ui_text_size(9.0))
        .child(history_use_badge(uses));
    if history_use_overflows(uses) {
        // Deferred so the marker paints above the pill and its neighbours, even
        // though it sits partly outside the pill's bounds.
        pill = pill.child(gpui::deferred(
            div()
                .absolute()
                .top(px(-4.0))
                .right(px(-4.0))
                .text_size(ui_text_size(9.0))
                .font_weight(gpui::FontWeight::BOLD)
                .text_color(to_hsla(ui.ink))
                .child("+"),
        ));
    }
    pill
}

/// One history row: command text on the left, use-count pill on the right.
fn history_option_row(
    index: usize,
    suggestion: &HistorySuggestion,
    is_selected: bool,
    font_family: &SharedString,
    terminal: &WeakEntity<TerminalView>,
    cx: &App,
) -> AnyElement {
    let command = suggestion.command.clone();
    let count = history_use_count(suggestion.uses, cx);
    // Family and OpenType features follow the terminal so the list reads like
    // the command line it completes. Size stays with the UI scale.
    select_option(("terminal-history-option", index), cx, is_selected)
        .font_family(font_family.clone())
        .font_features(terminal_font_features())
        .child(select_value(command.clone()).text_ellipsis())
        .child(count)
        .on_click({
            let terminal_row = terminal.clone();
            move |_, window, cx| {
                let _ = terminal_row.update(cx, |this, cx| {
                    this.insert_history_command(command.clone(), window, cx);
                });
            }
        })
        .into_any_element()
}

/// Snapshot of the live history list, taken by `MainView` each frame
/// it renders the top layer. Unlike the menu bindings, the history
/// list is derived state (suggestions, selection and cursor anchor
/// change with every keystroke and output refresh), so its binding
/// is rebuilt per frame from `TerminalView` instead of being stored
/// when the list opens; the rows still dispatch back into the
/// terminal through its weak entity, as in `explorer_popup`.
pub(crate) struct HistorySnapshot {
    suggestions: Vec<HistorySuggestion>,
    selected: usize,
    cursor_row: u16,
    cursor_col: u16,
    bounds: Bounds<Pixels>,
    cell_width: f32,
    line_height: f32,
    font_family: SharedString,
}

impl TerminalView {
    /// Current history-list snapshot, or `None` when no list is open
    /// (or its geometry has not painted yet). `MainView` mounts
    /// [`history_dropdown_layer`] from this on its top layer.
    pub(crate) fn history_snapshot(&self) -> Option<HistorySnapshot> {
        let tab = self.active_tab()?;
        if !tab.input.is_open() {
            return None;
        }
        // The input anchor is populated by the first paint. The existing
        // snapshot refresh will render the list on the following frame.
        let geometry = self.selection_geometry.get()?;
        if tab.input.suggestions.is_empty() {
            return None;
        }
        Some(HistorySnapshot {
            suggestions: tab.input.suggestions.clone(),
            selected: tab.input.selected,
            cursor_row: tab.snapshot.cursor.row,
            cursor_col: tab.snapshot.cursor.col,
            bounds: geometry.bounds,
            cell_width: geometry.cell_width,
            line_height: geometry.line_height,
            font_family: self.font_family.clone(),
        })
    }
}

/// Build the detached history list for the main view's top layer from
/// a [`HistorySnapshot`] (see [`TerminalView::history_snapshot`]).
/// The list is anchored to the cursor cell and kept on screen. It opens
/// below the cursor, flips above when there is not enough room, and is
/// clamped to the terminal viewport and the window content area.
pub(crate) fn history_dropdown_layer(
    snapshot: Option<&HistorySnapshot>,
    terminal: &WeakEntity<TerminalView>,
    content_left: f32,
    content_top: f32,
    content_width: f32,
    content_height: f32,
    window: &mut Window,
    cx: &App,
) -> AnyElement {
    let Some(snapshot) = snapshot else {
        return div().into_any_element();
    };

    // Canvas bounds are window-local, while the main view's top layer uses
    // content-local coordinates (excluding the window shadow margins).
    let cursor_x = f32::from(snapshot.bounds.origin.x)
        + snapshot.cell_width * f32::from(snapshot.cursor_col)
        - content_left;
    // Keep this as the top of the cursor row. The below-placement adds one
    // line height below; using the row bottom here as well would move the
    // list down by an extra terminal line.
    let cursor_y = f32::from(snapshot.bounds.origin.y)
        + snapshot.line_height * f32::from(snapshot.cursor_row)
        - content_top;

    let longest = snapshot
        .suggestions
        .iter()
        .map(|suggestion| suggestion.command.chars().count())
        .max()
        .unwrap_or(1);
    let available_width = (content_width - 16.0).max(1.0);
    let width = (longest as f32 * snapshot.cell_width + 88.0)
        .max(220.0)
        .min(available_width);
    // Never taller than the window content area. A very short window scrolls
    // the rows instead of pushing them past the main window edge.
    let height = select_menu_height_at_scale(snapshot.suggestions.len(), window.scale_factor())
        .min((content_height - 2.0 * HISTORY_EDGE_MARGIN).max(1.0));
    let left = cursor_x.clamp(
        HISTORY_EDGE_MARGIN,
        (content_width - width - HISTORY_EDGE_MARGIN).max(HISTORY_EDGE_MARGIN),
    );
    // The canvas bounds are the terminal viewport in window coordinates.
    // Convert its edges into the content-local space used by this layer.
    let viewport_top = f32::from(snapshot.bounds.origin.y) - content_top;
    let viewport_bottom = viewport_top + f32::from(snapshot.bounds.size.height);
    let top = history_dropdown_top(
        cursor_y,
        snapshot.line_height,
        height,
        viewport_top,
        viewport_bottom,
        content_height,
    );

    let rows: Vec<AnyElement> = snapshot
        .suggestions
        .iter()
        .enumerate()
        .map(|(index, suggestion)| {
            history_option_row(
                index,
                suggestion,
                index == snapshot.selected,
                &snapshot.font_family,
                terminal,
                cx,
            )
        })
        .collect();
    let menu = positioned_select_menu(
        "terminal-history-dropdown",
        cx,
        left,
        top,
        width,
        height,
    )
    .overflow_y_scroll()
    .child(div().children(rows));

    let terminal_backdrop = terminal.clone();
    div()
        .id("terminal-history-backdrop")
        .occlude()
        .absolute()
        .inset_0()
        .on_mouse_down(MouseButton::Left, move |_, _, cx| {
            let _ = terminal_backdrop.update(cx, |this, cx| {
                this.close_history();
                cx.notify();
            });
        })
        .on_scroll(|_, _, cx| cx.stop_propagation())
        .child(menu)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(actual: f32, expected: f32) {
        assert!(
            (actual - expected).abs() < 0.001,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn badge_shows_exact_counts_up_to_limit() {
        assert_eq!(history_use_badge(1), "×1");
        assert_eq!(history_use_badge(99), "×99");
        assert!(!history_use_overflows(99));
    }

    #[test]
    fn badge_caps_counts_above_limit_and_flags_overflow() {
        assert_eq!(history_use_badge(100), "×99");
        assert_eq!(history_use_badge(12_345), "×99");
        assert!(history_use_overflows(100));
        assert!(history_use_overflows(12_345));
    }

    #[test]
    fn opens_below_cursor_when_it_fits() {
        // below_top = 100 + 20 + 4 - 2 = 122
        let top = history_dropdown_top(100.0, 20.0, 140.0, 60.0, 760.0, 800.0);
        approx(top, 122.0);
    }

    #[test]
    fn flips_above_cursor_near_viewport_bottom() {
        // below would end at 722 + 140 + 4 > 760, so it flips: 700 - 140 - 2 = 558
        let top = history_dropdown_top(700.0, 20.0, 140.0, 60.0, 760.0, 800.0);
        approx(top, 558.0);
        assert!(top + 140.0 <= 760.0);
    }

    #[test]
    fn stays_inside_content_when_window_is_tiny() {
        let (height, content_height) = (112.0, 120.0);
        let top = history_dropdown_top(0.0, 20.0, height, 40.0, 100.0, content_height);
        assert!(top >= HISTORY_EDGE_MARGIN);
        assert!(top + height <= content_height - HISTORY_EDGE_MARGIN + 0.001);
    }
}
