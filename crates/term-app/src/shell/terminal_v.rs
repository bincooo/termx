//! Application-level terminal view and default local session.
//!
//! `term-terminal` owns transport, parsing and session core logic. This module
//! owns all GPUI rendering and input handling for the shell.

use std::borrow::Cow;
use std::cell::Cell;
use std::collections::VecDeque;
use std::ops::Range;
use std::rc::Rc;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use gpui::{
    App, AppContext, Axis, Bounds, Context, CursorStyle, DispatchPhase, Entity, FocusHandle,
    Focusable, FontWeight, Hsla, InputHandler, InteractiveElement, IntoElement, KeyDownEvent,
    Keystroke,
    ModifiersChangedEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement,
    Pixels, Render, ScrollDelta, ScrollEvent, ScrollHandle, ScrollSource, SharedString,
    StatefulInteractiveElement, Styled, UTF16Selection, Window, canvas, div, fill,
    prelude::FluentBuilder, px,
};
use crate::actions::{
    TERMINAL_KEY_CONTEXT, TERMINAL_WITH_SELECTION_KEY_CONTEXT, TerminalClearScrollback,
    TerminalClearSelection, TerminalCopySelection, TerminalPasteClipboard,
};
use term_i18n::{i18n, i18n_args};
use term_theme::{TerminalScheme, Theme, ThemeMode};
use term_terminal::{
    AuthPromptKind, CommandHistory, ConnectionProfile, HISTORY_SUGGESTION_LIMIT, HistorySuggestion,
    ProxyKind, SessionEvent, SessionState,
    TerminalGridSize, TerminalMouseButton, TerminalMouseEvent, TerminalMouseEventKind,
    TerminalSelectionPoint, TerminalSelectionRange, TerminalSession, TerminalSnapshot, TerminalRow,
    TransportKind,
};
use term_ui::buttons::{Button, ButtonVariant};
use term_ui::forms::{FormField, Input, InputEvent, PasswordInput, TextInput};
use term_ui::layout::{
    LayoutExt, SCROLLBAR_TRACK_WIDTH, Scrollbar, ScrollbarDrag, ScrollbarGeometry,
};
use term_ui::modal::Dialog;
use term_ui::motion::light_sweep_bar;
use term_ui::navigation::{tab_bar, tab_close_button, tab_item, tab_title};
use term_ui::primitives::{IconName, tinted_icon};
use term_ui::theme::{Theme as UiTheme, to_hsla};
use term_ui::typography::ui_text_size;

use super::terminal_toolbar_v::{session_dot_color, TerminalToolbarView};

const DEJAVU_MONO_REGULAR: &[u8] =
    include_bytes!("../../assets/fonts/dejavu-sans-mono/DejaVuSansMono.ttf");
const DEJAVU_MONO_BOLD: &[u8] =
    include_bytes!("../../assets/fonts/dejavu-sans-mono/DejaVuSansMono-Bold.ttf");

// Keep terminal content off the panel edges while the gutter owns the left side.
const TERMINAL_VIEWPORT_PADDING_Y: f32 = 4.0;
// The scrollbar owns the right edge; avoid adding another large margin.
const TERMINAL_VIEWPORT_PADDING_RIGHT: f32 = SCROLLBAR_TRACK_WIDTH;
const TERMINAL_CONTENT_LEFT_PADDING: f32 = 8.0;
const TERMINAL_GUTTER_TEXT_INSET: f32 = 4.0;
// The gutter already reserves four pixels on each side. Add the requested
// additional four pixels only to the left side of the line-number text.
const TERMINAL_GUTTER_LEFT_INSET: f32 = TERMINAL_GUTTER_TEXT_INSET + 4.0;
const TERMINAL_GUTTER_RIGHT_INSET: f32 = TERMINAL_GUTTER_TEXT_INSET;

/// History suggestions are recomputed at most this often while text is being
/// entered.  The refresh loop supplies a trailing update after a typing burst.
const TERMINAL_HISTORY_THROTTLE: Duration = Duration::from_millis(120);

/// A drag is expressed in terminal rows, not in a GPUI list offset. Alacritty's
/// `display_offset` grows towards older output, while the thumb grows downwards.
#[derive(Clone, Copy)]
struct TerminalScrollDrag {
    start_y: f32,
    start_from_top: f32,
    current_display_offset: usize,
    history_size: usize,
    maximum: f32,
    travel: f32,
    line_height: f32,
}

#[derive(Clone, Default)]
struct TerminalScrollState {
    bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    drag: Rc<Cell<Option<TerminalScrollDrag>>>,
    wheel_accum: Rc<Cell<f32>>,
    mouse_wheel_x_accum: Rc<Cell<f32>>,
    mouse_wheel_y_accum: Rc<Cell<f32>>,
    scrollbar_drag: ScrollbarDrag,
}

impl TerminalScrollState {
    fn reset(&self) {
        self.bounds.set(None);
        self.finish_drag();
        self.wheel_accum.set(0.0);
        self.mouse_wheel_x_accum.set(0.0);
        self.mouse_wheel_y_accum.set(0.0);
    }

    /// Clear both the terminal drag and its scrollbar presentation override.
    fn finish_drag(&self) -> bool {
        let ended = self.drag.take().is_some();
        let was_active = self.scrollbar_drag.finish();
        ended || was_active
    }
}

#[derive(Clone, Copy)]
struct TerminalSelectionPaint {
    selection: TerminalSelectionRange,
}

/// A clicked buffer row and the theme's translucent row-highlight color.
#[derive(Clone, Copy)]
struct TerminalLineHighlightPaint {
    row: usize,
    color: Hsla,
}

/// The last laid-out content viewport, shared with paint-phase mouse events.
#[derive(Clone, Copy)]
pub(crate) struct TerminalSelectionGeometry {
    pub(crate) bounds: Bounds<Pixels>,
    pub(crate) cell_width: f32,
    pub(crate) line_height: f32,
    columns: usize,
    rows: usize,
    history_size: usize,
    display_offset: usize,
}

impl TerminalSelectionGeometry {
    /// Convert a window position to a zero-based viewport cell. Unlike the
    /// selection point, this deliberately does not include scrollback rows;
    /// mouse reports always address the application's current screen.
    fn viewport_point(&self, position: gpui::Point<Pixels>) -> (usize, usize) {
        let x = (position.x - self.bounds.origin.x) / px(1.0);
        let y = (position.y - self.bounds.origin.y) / px(1.0);
        let column = (x / self.cell_width.max(0.001)).floor().max(0.0) as usize;
        let viewport_row = (y / self.line_height.max(0.001)).floor().max(0.0) as usize;
        (
            viewport_row.min(self.rows.saturating_sub(1)),
            column.min(self.columns.saturating_sub(1)),
        )
    }

    fn point(&self, position: gpui::Point<Pixels>) -> TerminalSelectionPoint {
        let (viewport_row, column) = self.viewport_point(position);
        let row = self
            .history_size
            .saturating_sub(self.display_offset)
            .saturating_add(viewport_row);
        TerminalSelectionPoint { row, column }
    }
}

fn terminal_mouse_button(button: MouseButton) -> Option<TerminalMouseButton> {
    match button {
        MouseButton::Left => Some(TerminalMouseButton::Left),
        MouseButton::Middle => Some(TerminalMouseButton::Middle),
        MouseButton::Right => Some(TerminalMouseButton::Right),
        MouseButton::Navigate(_) => None,
    }
}

/// Return a per-cell mask for one rendered row. The mask includes both halves
/// of a wide glyph when either half is inside the inclusive selection.
fn terminal_selected_columns(
    snapshot: &TerminalSnapshot,
    row_index: usize,
    row: &TerminalRow,
    selection: &TerminalSelectionRange,
) -> Option<Vec<bool>> {
    let absolute_row = snapshot.buffer_row(row_index)?;
    let (first, last) = selection.row_range(absolute_row, row.cells.len())?;
    let mut selected = vec![false; row.cells.len()];
    for column in first..=last {
        selected[column] = true;
    }
    for column in 0..row.cells.len() {
        if !selected[column] {
            continue;
        }
        if row.cells[column].width > 1 && column + 1 < row.cells.len() {
            selected[column + 1] = true;
        }
        if row.cells[column].spacer && column > 0 {
            selected[column - 1] = true;
        }
    }
    Some(selected)
}

/// Terminal-specific geometry keeps the thumb ratio in rows while the track
/// itself is measured in pixels. This also handles a viewport with padding.
fn terminal_scrollbar_geometry(
    snapshot: &TerminalSnapshot,
    track_height: f32,
    line_height: f32,
) -> ScrollbarGeometry {
    let inset = 2.0_f32.min(track_height / 2.0);
    let track_size = (track_height - 2.0 * inset).max(0.0);
    let viewport = snapshot.rows.len().max(1) as f32 * line_height;
    let maximum = snapshot.history_size as f32 * line_height;
    let content = viewport + maximum;
    let ratio = if content > 0.0 {
        viewport / content
    } else {
        1.0
    };
    let thumb_size = (ratio * track_size).clamp(track_size.min(24.0), track_size);
    let travel = (track_size - thumb_size).max(0.0);
    let from_top = snapshot
        .history_size
        .saturating_sub(snapshot.display_offset) as f32
        * line_height;
    let fraction = if maximum > 0.0 {
        (from_top / maximum).clamp(0.0, 1.0)
    } else {
        0.0
    };
    ScrollbarGeometry {
        thumb_start: inset + fraction * travel,
        thumb_size,
        track_size,
        travel,
        inset,
    }
}

fn terminal_scroll_delta(current: usize, desired: usize) -> i32 {
    (desired as i64 - current as i64).clamp(i32::MIN as i64, i32::MAX as i64) as i32
}

/// Register the bundled monospace faces once per process. Without this, GPUI
/// can resolve the family name to a proportional system fallback and the grid
/// and cursor no longer share the same cell metrics.
fn register_terminal_fonts(cx: &App) {
    static REGISTERED: OnceLock<()> = OnceLock::new();
    REGISTERED.get_or_init(|| {
        let faces: Vec<Cow<'static, [u8]>> = vec![
            Cow::Borrowed(DEJAVU_MONO_REGULAR),
            Cow::Borrowed(DEJAVU_MONO_BOLD),
        ];
        if let Err(error) = cx.text_system().add_fonts(faces) {
            log::warn!("Could not register bundled terminal fonts: {error}");
        }
    });
}

/// OpenType features used by tty7's terminal shaper. In particular, disabling
/// only `calt` still allows `liga` and `clig` to join terminal cells.
pub(crate) fn terminal_font_features() -> gpui::FontFeatures {
    gpui::FontFeatures(Arc::new(vec![
        ("calt".to_string(), 0),
        ("liga".to_string(), 0),
        ("clig".to_string(), 0),
    ]))
}

fn is_procedural_cell(ch: char) -> bool {
    matches!(ch, '\u{2500}'..='\u{259f}' | '\u{2800}'..='\u{28ff}')
}

/// Convert the actual grid viewport into the dimensions reported to the PTY.
/// Pixel dimensions are device pixels, matching the terminal size query API.
fn terminal_grid_size(
    bounds: &Bounds<Pixels>,
    cell_width: f32,
    line_height: f32,
    scale_factor: f32,
) -> TerminalGridSize {
    // GPUI `Pixels` are logical pixels; scale_factor converts them to device
    // pixels for the PTY's pixel-size fields.
    let scale = if scale_factor.is_finite() && scale_factor > 0.0 {
        scale_factor
    } else {
        1.0
    };
    let width = bounds.size.width / px(1.0);
    let height = bounds.size.height / px(1.0);
    let cols = ((width / cell_width.max(0.001)).floor())
        .clamp(1.0, 1000.0) as u16;
    let rows = ((height / line_height.max(0.001)).floor())
        .clamp(1.0, 1000.0) as u16;
    let cell_width_px = (cell_width * scale).round().clamp(1.0, 65535.0) as u16;
    let cell_height_px = (line_height * scale).round().clamp(1.0, 65535.0) as u16;
    TerminalGridSize {
        cols,
        rows,
        cell_width_px,
        cell_height_px,
    }
}

/// A byte range of `text` painted in inverted colors: the focused cursor cell
/// inside a batched ASCII run, re-inked with the cell's background. The range
/// is a half-open interval `[byte_start, byte_end)` over UTF-8 bytes.
#[derive(Clone, Copy)]
struct RunInversion {
    byte_start: usize,
    byte_end: usize,
    color: gpui::Hsla,
}

/// Paint one text run at a terminal column. `force_width` is important here:
/// GPUI's normal text shaper otherwise uses the font's advance, which can drift
/// from the terminal grid after fallback or ligature substitution.
///
/// `inversion` recolors a byte range of `text` (the focused cursor cell inside
/// a batched ASCII run) without splitting the shape call: the force-width pass
/// keeps glyphs within 1px of their shaped position, so reshaping a substring
/// on its own would place it slightly differently and make text visibly shift
/// as the cursor moves. A styled sub-run of the same layout changes colors
/// only and leaves every glyph exactly where it would be without the cursor.
#[allow(clippy::too_many_arguments)]
fn paint_terminal_text_run(
    window: &mut Window,
    cx: &mut App,
    grid_origin: gpui::Point<Pixels>,
    row: usize,
    column: usize,
    clip_cells: usize,
    force_width_cells: f32,
    text: String,
    font_size: Pixels,
    cell_width: f32,
    line_height: f32,
    font: &gpui::Font,
    fg: gpui::Hsla,
    inversion: Option<RunInversion>,
) {
    if text.is_empty() || clip_cells == 0 {
        return;
    }
    let origin = gpui::point(
        grid_origin.x + px(cell_width * column as f32),
        grid_origin.y + px(line_height * row as f32),
    );
    let run_for = |len: usize, color: gpui::Hsla| gpui::TextRun {
        len,
        font: font.clone(),
        color,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let runs: Vec<gpui::TextRun> = if let Some(inversion) = inversion {
        let start = inversion.byte_start.min(text.len());
        let end = inversion.byte_end.max(start).min(text.len());
        let mut runs = Vec::with_capacity(3);
        if start > 0 {
            runs.push(run_for(start, fg));
        }
        if end > start {
            runs.push(run_for(end - start, inversion.color));
        }
        if end < text.len() {
            runs.push(run_for(text.len() - end, fg));
        }
        runs
    } else {
        vec![run_for(text.len(), fg)]
    };
    let shaped = window.text_system().shape_line(
        gpui::SharedString::from(text.clone()),
        font_size,
        &runs,
        Some(px(cell_width * force_width_cells)),
    );

    // ASCII has one byte per cell. If a shaper still collapsed glyphs despite
    // the disabled features, repaint the run one cell at a time instead of
    // allowing every following glyph to drift left.
    let drifted = text.is_ascii()
        && text.len() > 1
        && shaped
            .runs
            .iter()
            .flat_map(|run| run.glyphs.iter().map(|glyph| glyph.index))
            .enumerate()
            .any(|(index, glyph_index)| glyph_index != index);
    if drifted {
        for (offset, ch) in text.chars().enumerate() {
            let color = inversion
                .filter(|inversion| offset >= inversion.byte_start && offset < inversion.byte_end)
                .map_or(fg, |inversion| inversion.color);
            paint_terminal_text_run(
                window,
                cx,
                grid_origin,
                row,
                column + offset,
                1,
                1.0,
                ch.to_string(),
                font_size,
                cell_width,
                line_height,
                font,
                color,
                None,
            );
        }
        return;
    }

    let clip = gpui::Bounds::new(
        origin,
        gpui::size(
            px(cell_width * clip_cells as f32),
            px(line_height),
        ),
    );
    window.with_content_mask(Some(gpui::ContentMask { bounds: clip }), |window| {
        let _ = shaped.paint(
            origin,
            px(line_height),
            gpui::TextAlign::Left,
            None,
            window,
            cx,
        );
    });
}

/// Focused block cursor painted inside the grid so the glyph underneath is
/// drawn in inverted colors instead of being covered by an overlay.
#[derive(Clone, Copy)]
struct TerminalCursorPaint {
    row: usize,
    col: usize,
}

/// Paint the complete grid in one coordinate system. In particular, spacer
/// cells participate in background runs but never produce foreground text.
#[allow(clippy::too_many_arguments)]
fn paint_terminal_content(
    snapshot: &TerminalSnapshot,
    font: &gpui::Font,
    bold_font: &gpui::Font,
    font_size: Pixels,
    cell_width: f32,
    line_height: f32,
    cursor: Option<TerminalCursorPaint>,
    selection: Option<TerminalSelectionPaint>,
    line_highlight: Option<TerminalLineHighlightPaint>,
    bounds: gpui::Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    let cell_width_px = px(cell_width);
    let line_height_px = px(line_height);

    for (row_index, row) in snapshot.rows.iter().enumerate() {
        let row_y = bounds.origin.y + line_height_px * row_index as f32;
        let selected_columns = selection.as_ref().and_then(|selection| {
            terminal_selected_columns(snapshot, row_index, row, &selection.selection)
        });

        // Merge equal backgrounds. A wide-character spacer belongs to the
        // preceding lead cell's background run even when its raw cell flags
        // say otherwise; a leading spacer by itself has no background run.
        let mut background_index = 0;
        while background_index < row.cells.len() {
            let background = row.cells[background_index].bg;
            let Some(color) = background else {
                background_index += 1;
                continue;
            };
            if row.cells[background_index].spacer {
                background_index += 1;
                continue;
            }
            let start_index = background_index;
            let start_column = usize::from(row.cells[start_index].column);
            background_index += 1;
            while background_index < row.cells.len() {
                let next = &row.cells[background_index];
                if next.spacer || next.bg == background {
                    background_index += 1;
                } else {
                    break;
                }
            }
            let cells = background_index - start_index;
            // Snap both edges from the same column coordinates. Adjacent
            // background runs therefore share an exact device-pixel edge.
            let x0 = window.pixel_snap(
                bounds.origin.x + cell_width_px * start_column as f32,
            );
            let x1 = window.pixel_snap(
                bounds.origin.x + cell_width_px * (start_column + cells) as f32,
            );
            let y0 = window.pixel_snap(row_y);
            let y1 = window.pixel_snap(row_y + line_height_px);
            let rect = gpui::Bounds::from_corners(
                gpui::point(x0, y0),
                gpui::point(x1, y1),
            );
            window.paint_quad(gpui::fill(rect, to_hsla(color)));
        }

        // A simple buffer click highlights the whole rendered row. Paint it
        // after cell backgrounds so explicit cell colors remain visible through
        // the translucent theme color, but before selection and cursor paint.
        if let Some(highlight) = line_highlight {
            if snapshot.buffer_row(row_index) == Some(highlight.row) {
                let x0 = window.pixel_snap(bounds.origin.x);
                let x1 = window.pixel_snap(
                    bounds.origin.x + cell_width_px * row.cells.len() as f32,
                );
                let y0 = window.pixel_snap(row_y);
                let y1 = window.pixel_snap(row_y + line_height_px);
                window.paint_quad(gpui::fill(
                    gpui::Bounds::from_corners(
                        gpui::point(x0, y0),
                        gpui::point(x1, y1),
                    ),
                    highlight.color,
                ));
            }
        }

        // Selection uses opaque inverted cell colors, not a translucent
        // overlay. Paint each selected run after the ordinary backgrounds so
        // spaces and wide-character spacer columns are covered as well.
        if let Some(selected_columns) = selected_columns.as_ref() {
            let selection_background = |column: usize| {
                if row.cells[column].spacer && column > 0 {
                    row.cells[column - 1].fg
                } else {
                    row.cells[column].fg
                }
            };
            let mut column = 0;
            while column < row.cells.len() {
                if !selected_columns[column] {
                    column += 1;
                    continue;
                }
                let start = column;
                let color = selection_background(start);
                column += 1;
                while column < row.cells.len()
                    && selected_columns[column]
                    && selection_background(column) == color
                {
                    column += 1;
                }
                let x0 = window.pixel_snap(
                    bounds.origin.x + cell_width_px * start as f32,
                );
                let x1 = window.pixel_snap(
                    bounds.origin.x + cell_width_px * column as f32,
                );
                let y0 = window.pixel_snap(row_y);
                let y1 = window.pixel_snap(row_y + line_height_px);
                window.paint_quad(gpui::fill(
                    gpui::Bounds::from_corners(
                        gpui::point(x0, y0),
                        gpui::point(x1, y1),
                    ),
                    to_hsla(color),
                ));
            }
        }

        // The focused cursor cell, looked up once per row. Its band is painted
        // below and its glyph is re-inked through `cursor_inverted_ink`.
        let cursor_column = cursor
            .filter(|cursor| cursor.row == row_index)
            .map(|cursor| cursor.col);
        let cursor_cell = cursor_column.and_then(|col| {
            row.cells
                .iter()
                .find(|cell| !cell.spacer && usize::from(cell.column) == col)
        });
        // Invert the focused cursor cell's background before text is painted,
        // so the glyph drawn on top uses the original cell background as ink.
        if let Some(cell) = cursor_cell {
            let col = usize::from(cell.column);
            let span = usize::from(cell.width).max(1);
            let inverted_bg = cell.fg;
            let x0 = window.pixel_snap(bounds.origin.x + cell_width_px * col as f32);
            let x1 = window.pixel_snap(bounds.origin.x + cell_width_px * (col + span) as f32);
            let y0 = window.pixel_snap(row_y);
            let y1 = window.pixel_snap(row_y + line_height_px);
            window.paint_quad(gpui::fill(
                gpui::Bounds::from_corners(gpui::point(x0, y0), gpui::point(x1, y1)),
                to_hsla(inverted_bg),
            ));
        }
        // Ink for the cursor cell's glyph: its stored background, or the
        // default background when the cell carries none.
        let cursor_inverted_ink =
            cursor_cell.map(|cell| to_hsla(cell.bg.unwrap_or(snapshot.default_bg)));

        let mut cell_index = 0;
        while cell_index < row.cells.len() {
            if row.cells[cell_index].spacer {
                cell_index += 1;
                continue;
            }

            // Copy the small fields before advancing `cell_index`; only the
            // text path clones a String when it actually needs to paint.
            let column = row.cells[cell_index].column;
            let width = row.cells[cell_index].width;
            let bold = row.cells[cell_index].bold;
            let fg = row.cells[cell_index].fg;
            let at_cursor = cursor_column == Some(usize::from(column));
            let selected = selected_columns
                .as_ref()
                .and_then(|columns| columns.get(usize::from(column)).copied())
                .unwrap_or(false);
            let paint_fg = if at_cursor {
                cursor_inverted_ink.unwrap_or_else(|| to_hsla(snapshot.default_bg))
            } else if selected {
                to_hsla(row.cells[cell_index].bg.unwrap_or(snapshot.default_bg))
            } else {
                to_hsla(fg)
            };
            let text_is_ascii = row.cells[cell_index].text.is_ascii();
            let mut chars = row.cells[cell_index].text.chars();
            let first = chars.next();
            let single_char = chars.next().is_none();
            if width == 1 && single_char {
                if let Some(ch) = first.filter(|ch| is_procedural_cell(*ch)) {
                    let x0 = bounds.origin.x.as_f32() + cell_width * column as f32;
                    let y0 = bounds.origin.y.as_f32() + line_height * row_index as f32;
                    let x1 = x0 + cell_width;
                    let y1 = y0 + line_height;
                    let mut quads = Vec::new();
                    super::box_drawing::emit_procedural_cell_quads(
                        ch,
                        x0,
                        y0,
                        x1,
                        y1,
                        cell_width,
                        window.scale_factor(),
                        paint_fg,
                        &mut quads,
                    );
                    if quads.is_empty() {
                        // Some box-drawing codepoints are intentionally not
                        // procedural; keep them visible through the text path.
                        paint_terminal_text_run(
                            window,
                            cx,
                            bounds.origin,
                            row_index,
                            usize::from(column),
                            1,
                            1.0,
                            row.cells[cell_index].text.clone(),
                            font_size,
                            cell_width,
                            line_height,
                            if bold { bold_font } else { font },
                            paint_fg,
                            None,
                        );
                    } else {
                        for quad in quads {
                            window.paint_quad(quad);
                        }
                    }
                    cell_index += 1;
                    continue;
                }
            }

            let face = if bold { bold_font } else { font };
            if width == 1 && text_is_ascii && selected_columns.is_none() {
                // Batch only adjacent ASCII cells with identical paint. The
                // original spaces remain in this string; force_width below
                // makes each byte occupy exactly one terminal column. The run
                // keeps covering the cursor cell: splitting it would re-shape
                // the text and shift glyphs, so inversion is expressed as a
                // styled sub-run of this same shape call instead.
                let start = cell_index;
                let start_column = usize::from(column);
                let mut text = String::new();
                while cell_index < row.cells.len() {
                    let next = &row.cells[cell_index];
                    if next.spacer
                        || next.width != 1
                        || !next.text.is_ascii()
                        || next.fg != fg
                        || next.bold != bold
                        || usize::from(next.column) != start_column + (cell_index - start)
                    {
                        break;
                    }
                    text.push_str(&next.text);
                    cell_index += 1;
                }
                let run_cells = cell_index - start;
                let inversion = cursor_column
                    .filter(
                        |col| *col >= start_column && *col < start_column + run_cells,
                    )
                    .map(|col| RunInversion {
                        byte_start: col - start_column,
                        byte_end: col - start_column + 1,
                        color: cursor_inverted_ink
                            .unwrap_or_else(|| to_hsla(snapshot.default_bg)),
                    });
                paint_terminal_text_run(
                    window,
                    cx,
                    bounds.origin,
                    row_index,
                    start_column,
                    run_cells,
                    1.0,
                    text,
                    font_size,
                    cell_width,
                    line_height,
                    face,
                    to_hsla(fg),
                    inversion,
                );
                continue;
            }

            // Non-ASCII and wide cells are shaped independently. A wide lead
            // uses two columns for both its clip and its forced advance.
            paint_terminal_text_run(
                window,
                cx,
                bounds.origin,
                row_index,
                usize::from(column),
                usize::from(width),
                f32::from(width),
                row.cells[cell_index].text.clone(),
                font_size,
                cell_width,
                line_height,
                face,
                paint_fg,
                None,
            );
            cell_index += 1;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn terminal_content_canvas(
    snapshot: Arc<TerminalSnapshot>,
    font: gpui::Font,
    bold_font: gpui::Font,
    font_size: Pixels,
    cell_width: f32,
    line_height: f32,
    cursor: Option<TerminalCursorPaint>,
    selection: Option<TerminalSelectionPaint>,
    line_highlight: Option<TerminalLineHighlightPaint>,
) -> gpui::Canvas<()> {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, cx| {
            paint_terminal_content(
                &snapshot,
                &font,
                &bold_font,
                font_size,
                cell_width,
                line_height,
                cursor,
                selection,
                line_highlight,
                bounds,
                window,
                cx,
            );
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// The UI-side shadow of a simple shell command line.  The shell remains the
/// owner of the real input; this shadow is used only to offer history matches
/// and to replace that input when a suggestion is selected.
#[derive(Clone)]
pub(crate) struct TerminalInputState {
    command: String,
    history: CommandHistory,
    pub(crate) suggestions: Vec<HistorySuggestion>,
    pub(crate) selected: usize,
    open: bool,
    dirty: bool,
    last_refresh: Option<Instant>,
    /// False after an editing operation the shadow cannot safely mirror (for
    /// example history recall or a cursor move).  Normal keys still reach the
    /// shell, but suggestions are paused until the next submitted line.
    tracking: bool,
}

impl TerminalInputState {
    fn new(profile: &ConnectionProfile) -> Self {
        Self {
            command: String::new(),
            history: CommandHistory::load(profile),
            suggestions: Vec::new(),
            selected: 0,
            open: false,
            dirty: false,
            last_refresh: None,
            tracking: true,
        }
    }

    fn append(&mut self, text: &str) {
        if !self.tracking
            || text.is_empty()
            || text.chars().any(char::is_control)
        {
            self.invalidate();
            return;
        }
        self.command.push_str(text);
        self.schedule();
    }

    fn backspace(&mut self) {
        if !self.tracking {
            return;
        }
        self.command.pop();
        self.schedule();
    }

    fn invalidate(&mut self) {
        self.tracking = false;
        self.command.clear();
        self.last_refresh = None;
        self.close();
    }

    /// Finish the shadow line after Enter has been sent.  The returned command
    /// is used only to update the in-memory frequency count.
    fn finish(&mut self) -> Option<String> {
        let command = self
            .tracking
            .then(|| self.command.clone())
            .filter(|command| !command.trim().is_empty());
        self.command.clear();
        self.tracking = true;
        self.last_refresh = None;
        self.close();
        command
    }

    fn replace(&mut self, command: String) {
        self.command = command;
        self.tracking = true;
        self.last_refresh = None;
        self.close();
    }

    fn schedule(&mut self) {
        self.dirty = true;
        // Do not leave a stale list available for insertion while a new prefix
        // is waiting for the throttle's trailing refresh.
        self.open = false;
        self.selected = 0;
    }

    fn close(&mut self) {
        self.open = false;
        self.dirty = false;
        self.suggestions.clear();
        self.selected = 0;
    }

    pub(crate) fn is_open(&self) -> bool {
        self.tracking && self.open && !self.suggestions.is_empty()
    }

    fn selected_command(&self) -> Option<String> {
        if !self.is_open() {
            return None;
        }
        self.suggestions
            .get(self.selected)
            .map(|suggestion| suggestion.command.clone())
    }

    fn move_selection(&mut self, delta: isize) {
        if self.suggestions.is_empty() {
            return;
        }
        let len = self.suggestions.len() as isize;
        self.selected = (self.selected as isize + delta).rem_euclid(len) as usize;
    }

    /// Refresh only after the throttle interval.  The caller invokes this from
    /// the existing snapshot refresh loop, so no additional timer or persistence
    /// task is needed.
    fn refresh(&mut self, now: Instant) -> bool {
        if !self.dirty || !self.tracking {
            self.dirty = false;
            return false;
        }
        if self
            .last_refresh
            .is_some_and(|last| now.duration_since(last) < TERMINAL_HISTORY_THROTTLE)
        {
            return false;
        }
        self.history.drain_pending_remote();
        self.suggestions = self
            .history
            .suggestions(&self.command, HISTORY_SUGGESTION_LIMIT);
        self.selected = 0;
        self.dirty = false;
        self.last_refresh = Some(now);
        self.open = !self.command.is_empty() && !self.suggestions.is_empty();
        true
    }
}

enum TerminalInputEdit {
    Append(String),
    Backspace,
    Enter,
    Invalidate,
}

/// An ssh auth prompt waiting for confirmation in the dialog. Owned by
/// `TerminalView` (not the tab) so a prompt from a background tab can
/// still be answered; the session clone routes the answer back to the
/// tab that emitted it.
struct PendingAuthPrompt {
    id: u64,
    tab_id: usize,
    session: TerminalSession,
    endpoint: String,
    kind: AuthPromptKind,
    message: String,
    attempt: u32,
    host: Option<String>,
    algorithm: Option<String>,
    fingerprint: Option<String>,
}

/// `user@host:port` with IPv6 brackets, always with the port (feature/gpui's
/// auth dialogs show the full endpoint, unlike `profile.endpoint()` which
/// elides the default port).
fn session_endpoint(profile: &ConnectionProfile) -> String {
    let port = if profile.port == 0 { 22 } else { profile.port };
    let host = if profile.host.contains(':') && !profile.host.starts_with('[') {
        format!("[{}]", profile.host)
    } else {
        profile.host.clone()
    };
    if profile.username.is_empty() {
        format!("{host}:{port}")
    } else {
        format!("{}@{host}:{port}", profile.username)
    }
}

/// One independent terminal session and the metadata shown by its tab.
#[derive(Clone)]
pub(crate) struct TerminalTab {
    id: usize,
    title: String,
    profile: ConnectionProfile,
    session: TerminalSession,
    pub(crate) snapshot: Arc<TerminalSnapshot>,
    resize_cache: Rc<Cell<Option<TerminalGridSize>>>,
    pub(crate) input: TerminalInputState,
    /// Worker events drained by the refresh loop (auth prompts today).
    events: async_channel::Receiver<SessionEvent>,
}

impl TerminalTab {
    fn new(id: usize, session: TerminalSession) -> Self {
        let profile = session.profile().clone();
        let title = if profile.name.is_empty() {
            profile.endpoint()
        } else {
            profile.name.clone()
        };
        let snapshot = session.snapshot();
        let events = session.events();
        let input = TerminalInputState::new(&profile);
        Self {
            id,
            title,
            profile,
            session,
            snapshot,
            resize_cache: Rc::new(Cell::new(None)),
            input,
            events,
        }
    }
}

fn terminal_tab_icon(transport: TransportKind) -> IconName {
    match transport {
        TransportKind::Tty => IconName::Terminal,
        TransportKind::Ssh | TransportKind::Tcp | TransportKind::Telnet => IconName::Server,
        TransportKind::Serial => IconName::Serial,
    }
}

/// Encode keys that must be passed through to the active terminal.
/// Terminal-local commands are dispatched by the keymap before this fallback.
fn terminal_key_bytes(keystroke: &Keystroke) -> Option<Vec<u8>> {
    let key = keystroke.key.to_ascii_lowercase();
    let control = keystroke.modifiers.control;
    let shift = keystroke.modifiers.shift;

    match key.as_str() {
        "enter" => Some(b"\r".to_vec()),
        "backspace" => Some(vec![0x7f]),
        "tab" if shift => Some(b"\x1b[Z".to_vec()),
        "tab" => Some(b"\t".to_vec()),
        "escape" => Some(b"\x1b".to_vec()),
        "left" | "arrowleft" => Some(b"\x1b[D".to_vec()),
        "right" | "arrowright" => Some(b"\x1b[C".to_vec()),
        "up" | "arrowup" => Some(b"\x1b[A".to_vec()),
        "down" | "arrowdown" => Some(b"\x1b[B".to_vec()),
        "home" => Some(b"\x1b[H".to_vec()),
        "end" => Some(b"\x1b[F".to_vec()),
        "delete" => Some(b"\x1b[3~".to_vec()),
        "c" if control => Some(vec![0x03]),
        "d" if control => Some(vec![0x04]),
        "z" if control => Some(vec![0x1a]),
        "l" if control => Some(vec![0x0c]),
        _ => keystroke
            .key_char
            .as_deref()
            .filter(|value| !value.chars().any(char::is_control))
            .map(|value| value.as_bytes().to_vec()),
    }
}

/// Terminal panel with independent tabs, each owning its own session and grid.
/// The renderer itself owns no parser or socket state; it consumes snapshots.
pub struct TerminalView {
    tabs: Vec<TerminalTab>,
    active_tab: usize,
    tab_scroll: ScrollHandle,
    toolbar: Entity<TerminalToolbarView>,
    terminal_scroll: TerminalScrollState,
    selection: Option<TerminalSelectionRange>,
    /// Absolute buffer row highlighted by a simple buffer click.
    highlighted_buffer_row: Option<usize>,
    selecting: bool,
    /// Set when a press was sent to the application. Keeping the button here
    /// lets drag and release continue even when the pointer leaves the grid.
    mouse_report_button: Option<TerminalMouseButton>,
    pub(crate) selection_geometry: Rc<Cell<Option<TerminalSelectionGeometry>>>,
    /// A worker copy request is tied to the tab and request ID that created it.
    pending_clipboard: Option<(usize, u64)>,
    next_selection_request: u64,
    pub focus_handle: FocusHandle,
    font_size_px: f32,
    pub(crate) font_family: SharedString,
    /// Whether bold cells use the bold font weight. Bold never alters the
    /// cell colour (see the terminal engine), matching the gpui branch.
    render_bold: bool,
    /// Keyword highlighting state forwarded to every session engine
    /// (existing tabs via `set_keyword_highlight`, new tabs on open).
    keyword_highlight: bool,
    keyword_theme_mode: ThemeMode,
    /// Native IME composition, kept separate from the terminal snapshot.
    marked_text: String,
    /// Focus subscriptions need a Window, so install them on the first render.
    focus_listeners_installed: bool,
    /// ssh auth prompts awaiting dialog confirmation, oldest first. The
    /// dialog always confirms the front entry; later ones wait their turn
    /// (multiple tabs can prompt concurrently).
    auth_prompts: VecDeque<PendingAuthPrompt>,
    /// Secret editor for password/passphrase dialogs, reset per prompt.
    auth_editor: Entity<TextInput>,
    /// Prompt id the editor was last armed for; `None` once its dialog is
    /// gone and terminal focus has been restored.
    auth_editor_prompt_id: Option<u64>,
}

impl TerminalView {
    pub fn new(
        session: TerminalSession,
        font_size_px: f32,
        _scheme: TerminalScheme,
        cx: &mut Context<Self>,
    ) -> Self {
        register_terminal_fonts(cx);
        let focus_handle = cx.focus_handle();
        let tab = TerminalTab::new(0, session);
        let toolbar_title = tab.title.clone();
        let toolbar_transport = tab.profile.transport;
        let toolbar_state = tab.session.state();
        let toolbar = cx.new(move |_| {
            TerminalToolbarView::new(toolbar_title, toolbar_transport, toolbar_state)
        });

        // Refresh every tab, including tabs which are not currently mounted.
        // Revision comparison coalesces bursts of output without taking a
        // socket or Alacritty lock on the UI thread.
        cx.spawn(async move |weak: gpui::WeakEntity<Self>, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(50))
                    .await;
                let keep_going = weak
                    .update(cx, |this, cx| {
                        if let Some(text) = this.refresh_snapshots() {
                            cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
                        }
                        cx.notify();
                    })
                    .is_ok();
                if !keep_going {
                    break;
                }
            }
        })
        .detach();

        let auth_editor = cx.new(|cx| TextInput::new(cx).masked());
        let view = Self {
            tabs: vec![tab],
            active_tab: 0,
            tab_scroll: ScrollHandle::new(),
            toolbar,
            terminal_scroll: TerminalScrollState::default(),
            selection: None,
            highlighted_buffer_row: None,
            selecting: false,
            mouse_report_button: None,
            selection_geometry: Rc::new(Cell::new(None)),
            pending_clipboard: None,
            next_selection_request: 1,
            focus_handle,
            font_size_px: font_size_px.clamp(10.0, 24.0),
            font_family: SharedString::from("DejaVu Sans Mono"),
            render_bold: true,
            keyword_highlight: true,
            keyword_theme_mode: ThemeMode::Dark,
            marked_text: String::new(),
            focus_listeners_installed: false,
            auth_prompts: VecDeque::new(),
            auth_editor,
            auth_editor_prompt_id: None,
        };
        // Enter inside a password/passphrase dialog submits it, exactly
        // like the confirm button.
        cx.subscribe(&view.auth_editor, |this, _emitter, event, cx| {
            if matches!(*event, InputEvent::Submit) {
                this.submit_auth_prompt(cx);
            }
        })
        .detach();
        view
    }

    fn refresh_snapshots(&mut self) -> Option<String> {
        let active_tab = self.active_tab;
        self.refresh_active_history();
        let interaction_active = self.selection.is_some() || self.highlighted_buffer_row.is_some();
        let mut invalidate_selection = false;
        for (index, tab) in self.tabs.iter_mut().enumerate() {
            let next = tab.session.snapshot();
            if next.revision != tab.snapshot.revision {
                // Scrolling changes rows/display_offset but not the buffer
                // revision, so absolute selection and highlight coordinates
                // remain valid. Content changes and resizes can move history
                // and invalidate them instead of highlighting/copying wrong text.
                if index == active_tab
                    && interaction_active
                    && (next.size != tab.snapshot.size
                        || next.history_size != tab.snapshot.history_size
                        || next.buffer_revision != tab.snapshot.buffer_revision)
                {
                    invalidate_selection = true;
                }
                tab.snapshot = next;
            }
            // Drain worker events for this tab: ssh auth prompts join the
            // confirmation queue, resolved prompts leave it (the prompt was
            // answered in the pane, so the dialog must not linger).
            while let Ok(event) = tab.events.try_recv() {
                match event {
                    SessionEvent::AuthPrompt(prompt) => {
                        // A saved SSH password answers the first password
                        // prompt directly instead of opening the dialog; a
                        // rejected attempt (attempt > 1) falls back to the
                        // dialog so a stale saved password cannot loop.
                        // Never auto-answer through a jump chain, where the
                        // prompt may belong to a hop rather than this host.
                        let use_saved_password = !tab.profile.password.is_empty()
                            && prompt.kind == AuthPromptKind::Password
                            && prompt.attempt <= 1
                            && tab.profile.proxy.kind != ProxyKind::JumpHost;
                        let answered = use_saved_password
                            && tab.session.respond_auth_prompt(
                                prompt.id,
                                Some(tab.profile.password.clone()),
                            );
                        if !answered {
                            self.auth_prompts.push_back(PendingAuthPrompt {
                                id: prompt.id,
                                tab_id: tab.id,
                                session: tab.session.clone(),
                                endpoint: session_endpoint(&tab.profile),
                                kind: prompt.kind,
                                message: prompt.message,
                                attempt: prompt.attempt,
                                host: prompt.host,
                                algorithm: prompt.algorithm,
                                fingerprint: prompt.fingerprint,
                            });
                        }
                    }
                    SessionEvent::AuthPromptResolved(id) => {
                        self.auth_prompts.retain(|pending| pending.id != id);
                    }
                    SessionEvent::RemoteHistoryLoaded(commands) => {
                        tab.input.history.merge_remote_commands(commands);
                    }
                    _ => {}
                }
            }
            // Remote history (SSH/TCP/Telnet/Serial): request the in-band
            // fetch through this live session as soon as the session is
            // online. For SSH it races the side-channel ssh exec; the
            // first delivery wins and the other is ignored, so counts are
            // never doubled. The worker writes the fetch script only once
            // the shell prompt is idle (and, for SSH, authentication has
            // completed), so requesting early is safe.
            // `note_inband_requested` makes it a one-shot attempt per tab.
            // TTY tabs are excluded: they already read the local shell's
            // history files directly.
            if tab.profile.transport != TransportKind::Tty {
                tab.input.history.drain_pending_remote();
                if !tab.input.history.remote_fetch_done()
                    && !tab.input.history.inband_requested()
                    && tab.session.state() == SessionState::Online
                    && tab.session.request_remote_history_fetch()
                {
                    tab.input.history.note_inband_requested();
                }
            }
        }
        // A closed tab's prompt is moot, as is one whose session died while
        // prompting: dropping those session clones disconnects any ssh
        // still blocked on the prompt instead of leaking it. Mirrors
        // feature/gpui's stale-prompt discard (`ssh_prompt_is_current`).
        self.auth_prompts.retain(|pending| {
            matches!(
                pending.session.state(),
                SessionState::Connecting | SessionState::Online
            ) && self.tabs.iter().any(|tab| tab.id == pending.tab_id)
        });
        if invalidate_selection {
            self.clear_selection();
            self.selection_geometry.set(None);
        }
        self.take_pending_clipboard()
    }

    /// Submit the password/passphrase dialog: hand the secret to the
    /// session worker (which writes it to the ssh PTY) and wipe the editor.
    fn submit_auth_prompt(&mut self, cx: &mut Context<Self>) {
        let Some(front) = self.auth_prompts.front() else {
            return;
        };
        if front.kind == AuthPromptKind::HostKey {
            return;
        }
        let secret = self
            .auth_editor
            .update(cx, |editor, cx| editor.take_secret(cx));
        let Some(pending) = self.auth_prompts.pop_front() else {
            return;
        };
        pending
            .session
            .respond_auth_prompt(pending.id, Some(secret.to_string()));
        cx.notify();
    }

    /// Answer the host-key dialog with an explicit yes/no, mirroring what
    /// typing that answer at ssh's own prompt would do.
    fn answer_host_key(&mut self, accept: bool, cx: &mut Context<Self>) {
        let Some(pending) = self.auth_prompts.front() else {
            return;
        };
        if pending.kind != AuthPromptKind::HostKey {
            return;
        }
        let Some(pending) = self.auth_prompts.pop_front() else {
            return;
        };
        pending.session.respond_auth_prompt(
            pending.id,
            Some(if accept { "yes" } else { "no" }.to_owned()),
        );
        cx.notify();
    }

    /// Trust the host key for this connection only, mirroring feature/gpui's
    /// `HostKeyDecision::AcceptOnce`: answering ssh's prompt with the
    /// fingerprint string accepts it without writing known_hosts, so the
    /// next connection asks again.
    fn answer_host_key_once(&mut self, cx: &mut Context<Self>) {
        let Some(front) = self.auth_prompts.front() else {
            return;
        };
        if front.kind != AuthPromptKind::HostKey {
            return;
        }
        let Some(fingerprint) = front.fingerprint.clone() else {
            return;
        };
        let Some(pending) = self.auth_prompts.pop_front() else {
            return;
        };
        pending
            .session
            .respond_auth_prompt(pending.id, Some(fingerprint));
        cx.notify();
    }

    /// Cancel the front dialog. Rejecting a host key answers ssh's prompt
    /// with `no`; cancelling a password/passphrase prompt disconnects the
    /// session, since ssh cannot skip that prompt and continue.
    fn cancel_auth_prompt(&mut self, cx: &mut Context<Self>) {
        let Some(pending) = self.auth_prompts.pop_front() else {
            return;
        };
        match pending.kind {
            AuthPromptKind::HostKey => {
                pending
                    .session
                    .respond_auth_prompt(pending.id, Some("no".to_owned()));
            }
            AuthPromptKind::Password
            | AuthPromptKind::Passphrase
            | AuthPromptKind::KeyboardInteractive => {
                pending.session.respond_auth_prompt(pending.id, None);
            }
        }
        cx.notify();
    }

    /// Clear transient terminal interaction. The row highlight has its own
    /// state so a click can survive the empty selection's mouse-up cleanup,
    /// but it cannot survive a new interaction or a tab/buffer change.
    fn clear_selection(&mut self) {
        self.selection = None;
        self.highlighted_buffer_row = None;
        self.selecting = false;
        self.pending_clipboard = None;
    }

    pub fn set_scheme(&mut self, scheme: TerminalScheme) {
        for tab in &self.tabs {
            tab.session.set_scheme(scheme.clone());
        }
    }

    /// Forward the keyword-highlight toggle and its theme-mode colour
    /// table to every session engine, and remember them for tabs
    /// opened later. Mirrors the gpui branch's per-view setting.
    pub fn set_keyword_highlight(&mut self, enabled: bool, mode: ThemeMode) {
        self.keyword_highlight = enabled;
        self.keyword_theme_mode = mode;
        for tab in &self.tabs {
            tab.session.set_keyword_highlight(enabled, mode);
        }
    }

    pub fn set_font_size(&mut self, size: f32, cx: &mut Context<Self>) {
        self.font_size_px = size.clamp(10.0, 24.0);
        cx.notify();
    }

    /// Enable or disable bold glyph weight for bold cells. Mirrors the gpui
    /// branch's `set_render_bold`; the colour of bold cells is unaffected.
    pub fn set_render_bold(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.render_bold != enabled {
            self.render_bold = enabled;
            cx.notify();
        }
    }

    /// Title for a newly opened tab: the base title when no open tab uses
    /// it, otherwise the first free `base_1`, `base_2`, ... variant so
    /// repeatedly opening the same connection reads `bash`, `bash_1`,
    /// `bash_2`, and so on.
    fn unique_tab_title(&self, base: &str) -> String {
        if !self.tabs.iter().any(|tab| tab.title == base) {
            return base.to_owned();
        }
        let mut suffix = 1usize;
        loop {
            let candidate = format!("{base}_{suffix}");
            if !self.tabs.iter().any(|tab| tab.title == candidate) {
                return candidate;
            }
            suffix += 1;
        }
    }

    /// Open a saved connection as a new tab and make it active.
    ///
    /// Connection failures are reported by the session worker in the terminal
    /// snapshot. A preview fallback is used only when the worker itself could
    /// not be started, matching the default local-session behavior.
    pub fn open_profile(
        &mut self,
        profile: ConnectionProfile,
        scheme: TerminalScheme,
        cx: &mut Context<Self>,
    ) -> bool {
        let size = TerminalGridSize::default();
        let session = match TerminalSession::connect(
            profile.clone(),
            size,
            scheme.clone(),
            10_000,
        ) {
            Ok(session) => Some(session),
            Err(connect_error) => {
                log::warn!("Could not initialize terminal worker: {connect_error}");
                match TerminalSession::preview(profile, size, scheme, 10_000) {
                    Ok(session) => Some(session),
                    Err(preview_error) => {
                        log::warn!("Could not initialize terminal preview: {preview_error}");
                        None
                    }
                }
            }
        };
        let Some(session) = session else {
            return false;
        };

        let id = self
            .tabs
            .iter()
            .map(|tab| tab.id)
            .max()
            .unwrap_or(0)
            .saturating_add(1);
        let mut tab = TerminalTab::new(id, session);
        tab.session
            .set_keyword_highlight(self.keyword_highlight, self.keyword_theme_mode);
        tab.title = self.unique_tab_title(&tab.title);
        self.tabs.push(tab);
        self.active_tab = self.tabs.len() - 1;
        self.tab_scroll.scroll_to_item(self.active_tab);
        self.close_history();
        self.marked_text.clear();
        self.clear_selection();
        self.mouse_report_button = None;
        self.selection_geometry.set(None);
        self.terminal_scroll.reset();
        cx.notify();
        true
    }

    pub(crate) fn active_tab(&self) -> Option<&TerminalTab> {
        self.tabs.get(self.active_tab)
    }

    /// Connection metadata for the visible tab, used by companion panels such
    /// as the local/SFTP file browser.
    pub(crate) fn active_profile(&self) -> Option<&ConnectionProfile> {
        self.active_tab().map(|tab| &tab.profile)
    }

    fn active_input(&self) -> Option<&TerminalInputState> {
        self.active_tab().map(|tab| &tab.input)
    }

    fn refresh_active_history(&mut self) -> bool {
        let Some(tab) = self.tabs.get_mut(self.active_tab) else {
            return false;
        };
        tab.input.refresh(Instant::now())
    }

    pub(crate) fn close_history(&mut self) {
        if let Some(tab) = self.tabs.get_mut(self.active_tab) {
            tab.input.close();
        }
    }

    fn history_is_open(&self) -> bool {
        self.active_input().is_some_and(TerminalInputState::is_open)
    }

    fn request_selection_copy(&mut self) -> bool {
        let Some(selection) = self.selection.filter(|selection| !selection.is_empty()) else {
            return false;
        };
        let (tab_id, session, buffer_revision) = {
            let Some(tab) = self.active_tab() else {
                return false;
            };
            (tab.id, tab.session.clone(), tab.snapshot.buffer_revision)
        };
        let request_id = self.next_selection_request;
        self.next_selection_request = self.next_selection_request.wrapping_add(1).max(1);
        self.pending_clipboard = Some((tab_id, request_id));
        if session.extract_selection(request_id, selection, buffer_revision) {
            true
        } else {
            self.pending_clipboard = None;
            false
        }
    }

    fn take_pending_clipboard(&mut self) -> Option<String> {
        let (tab_id, request_id) = self.pending_clipboard?;
        if self.active_tab().map(|tab| tab.id) != Some(tab_id) {
            self.pending_clipboard = None;
            return None;
        }
        let session = self.active_tab()?.session.clone();
        match session.take_selection_text(request_id) {
            Some(Some(text)) => {
                self.pending_clipboard = None;
                Some(text)
            }
            Some(None) => {
                self.pending_clipboard = None;
                None
            }
            None => None,
        }
    }

    /// Keep the child toolbar's display props aligned with the active tab.
    /// The parent render is the single synchronization point, including after
    /// tab switches, session state changes and theme updates.
    fn sync_toolbar(&self, cx: &mut Context<Self>) {
        let active = self.active_tab().map(|tab| {
            (
                tab.title.clone(),
                tab.profile.transport,
                tab.session.state(),
            )
        });
        self.toolbar.update(cx, |toolbar, cx| {
            if let Some((title, transport, state)) = active {
                toolbar.set_session(title, transport, state, cx);
            } else {
                toolbar.clear(cx);
            }
        });
    }

    fn activate_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if index >= self.tabs.len() {
            return;
        }
        self.close_history();
        self.active_tab = index;
        self.marked_text.clear();
        self.clear_selection();
        self.mouse_report_button = None;
        self.selection_geometry.set(None);
        self.terminal_scroll.reset();
        self.tab_scroll.scroll_to_item(index);
        if let Some(tab) = self.tabs.get_mut(index) {
            let snapshot = tab.session.snapshot();
            tab.snapshot = snapshot;
        }
        let focus = self.focus_handle.clone();
        window.focus(&focus, cx);
        cx.notify();
    }

    fn close_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if index >= self.tabs.len() {
            return;
        }
        self.close_history();
        let removed = self.tabs.remove(index);
        removed.session.disconnect();
        self.marked_text.clear();
        self.clear_selection();
        self.mouse_report_button = None;
        self.selection_geometry.set(None);
        self.terminal_scroll.reset();
        if self.tabs.is_empty() {
            self.active_tab = 0;
        } else {
            if index < self.active_tab {
                self.active_tab -= 1;
            } else if self.active_tab >= self.tabs.len() {
                self.active_tab = self.tabs.len() - 1;
            }
            let active = self.active_tab;
            if let Some(tab) = self.tabs.get_mut(active) {
                tab.snapshot = tab.session.snapshot();
            }
            self.tab_scroll.scroll_to_item(active);
            let focus = self.focus_handle.clone();
            window.focus(&focus, cx);
        }
        cx.notify();
    }

    /// Commit native text input (including a completed IME composition) to the
    /// same bounded session queue used by ordinary keystrokes.
    fn input_text(&mut self, text: &str, cx: &mut Context<Self>) {
        if text.is_empty() {
            return;
        }
        let edit = if matches!(text, "\r" | "\n") {
            TerminalInputEdit::Enter
        } else if text == "\u{7f}" {
            TerminalInputEdit::Backspace
        } else if text.chars().any(char::is_control) {
            TerminalInputEdit::Invalidate
        } else {
            TerminalInputEdit::Append(text.to_owned())
        };
        {
            let Some(tab) = self.tabs.get_mut(self.active_tab) else {
                return;
            };
            if !tab.session.write(text.as_bytes()) {
                return;
            }
            match edit {
                TerminalInputEdit::Append(value) => tab.input.append(&value),
                TerminalInputEdit::Backspace => tab.input.backspace(),
                TerminalInputEdit::Enter => {
                    if let Some(command) = tab.input.finish() {
                        tab.input.history.record(&command);
                    }
                }
                TerminalInputEdit::Invalidate => tab.input.invalidate(),
            }
        }
        self.clear_selection();
        self.refresh_active_history();
        cx.notify();
    }

    fn set_marked_text(&mut self, text: String, cx: &mut Context<Self>) {
        self.marked_text = text;
        cx.notify();
    }

    fn clear_marked_text(&mut self, cx: &mut Context<Self>) {
        if !self.marked_text.is_empty() {
            self.marked_text.clear();
            cx.notify();
        }
    }

    fn scroll_drag_listener(entity: gpui::Entity<Self>) -> impl IntoElement {
        canvas(
            |_, _, _| (),
            move |_, _, window, _| {
                let move_view = entity.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                    if phase != DispatchPhase::Capture {
                        return;
                    }
                    let _ = move_view.update(cx, |this, cx| {
                        if this.move_terminal_selection(event, cx) {
                            cx.stop_propagation();
                            return;
                        }
                        if this.handle_terminal_mouse_move(event, cx) {
                            cx.stop_propagation();
                            return;
                        }
                        if this.terminal_scroll.drag.get().is_none() {
                            return;
                        }
                        this.move_terminal_scrollbar_drag(event, cx);
                        cx.stop_propagation();
                    });
                });
                let up_view = entity.clone();
                window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                    if phase != DispatchPhase::Capture {
                        return;
                    }
                    let _ = up_view.update(cx, |this, cx| {
                        if this.end_terminal_selection(event, cx) {
                            cx.stop_propagation();
                            return;
                        }
                        if this.end_terminal_mouse_report(event, cx) {
                            cx.stop_propagation();
                            return;
                        }
                        if event.button == MouseButton::Left && this.end_terminal_scrollbar_drag(cx)
                        {
                            cx.stop_propagation();
                        }
                    });
                });
            },
        )
        .absolute()
        .inset_0()
    }

    fn mouse_mode_active(&self) -> bool {
        self.active_tab().is_some_and(|tab| {
            // A scrolled-back viewport is not the screen the application is
            // displaying. Keep local selection/scrolling in that state rather
            // than reporting coordinates for a different part of the grid.
            tab.snapshot.display_offset == 0 && tab.snapshot.mouse_mode.is_active()
        })
    }

    /// Build a core mouse event from the last content viewport geometry.
    /// Outside positions are accepted only for an already-reported drag/release.
    fn mouse_event_at(
        &self,
        kind: TerminalMouseEventKind,
        button: Option<TerminalMouseButton>,
        position: gpui::Point<Pixels>,
        shift: bool,
        alt: bool,
        control: bool,
        allow_outside: bool,
    ) -> Option<TerminalMouseEvent> {
        let geometry = self.selection_geometry.get()?;
        let inside = geometry.bounds.contains(&position);
        if !inside && !(allow_outside && self.mouse_report_button.is_some()) {
            return None;
        }
        let (row, column) = geometry.viewport_point(position);
        Some(TerminalMouseEvent {
            kind,
            button,
            row,
            column,
            shift,
            alt,
            control,
        })
    }

    fn send_mouse_event(&self, event: TerminalMouseEvent) -> bool {
        self.active_tab()
            .is_some_and(|tab| tab.session.mouse(event))
    }

    /// Report a press instead of starting a local selection or row highlight
    /// when the running application has enabled mouse tracking. Shift keeps the
    /// local interaction path, which is also what makes Shift+click extension
    /// available in TUIs.
    fn handle_terminal_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.terminal_scroll.drag.get().is_some() {
            return false;
        }
        let Some(button) = terminal_mouse_button(event.button) else {
            return false;
        };
        if event.modifiers.shift || !self.mouse_mode_active() {
            return false;
        }
        let Some(report) = self.mouse_event_at(
            TerminalMouseEventKind::Press,
            Some(button),
            event.position,
            event.modifiers.shift,
            event.modifiers.alt,
            event.modifiers.control,
            false,
        ) else {
            return false;
        };
        self.clear_selection();
        // Keep the button captured even if this press is dropped because the
        // bounded worker queue is full. Later motion/release can then be sent,
        // and the release always clears the capture state.
        self.mouse_report_button = Some(button);
        let _ = self.send_mouse_event(report);
        // Consume the press even if the bounded worker queue is full; falling
        // through would unexpectedly start a text selection in a TUI.
        cx.stop_propagation();
        cx.notify();
        true
    }

    /// Report drag and, when mode 1003 is active, hover motion. A reported
    /// drag remains captured after the pointer leaves the terminal grid.
    fn handle_terminal_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        let reported_button = self.mouse_report_button;
        let pressed_button = event
            .pressed_button
            .and_then(terminal_mouse_button);
        if event.pressed_button.is_some() && reported_button.is_none() {
            // The press belonged to local selection or another widget.
            return false;
        }
        let mode = self
            .active_tab()
            .map(|tab| tab.snapshot.mouse_mode)
            .unwrap_or_default();
        if !mode.is_active()
            || event.modifiers.shift
            || (reported_button.is_none() && !self.mouse_mode_active())
        {
            return false;
        }
        if reported_button.is_none() && !mode.motion {
            return false;
        }
        let button = reported_button.or(pressed_button);
        let Some(report) = self.mouse_event_at(
            TerminalMouseEventKind::Motion,
            button,
            event.position,
            event.modifiers.shift,
            event.modifiers.alt,
            event.modifiers.control,
            reported_button.is_some(),
        ) else {
            return false;
        };
        if self.send_mouse_event(report) {
            cx.notify();
        }
        cx.stop_propagation();
        true
    }

    /// Finish a reported drag. The release is consumed even if the parser has
    /// since disabled mouse mode, so the UI never leaves a stale drag behind.
    fn end_terminal_mouse_report(
        &mut self,
        event: &MouseUpEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(button) = terminal_mouse_button(event.button) else {
            return false;
        };
        if self.mouse_report_button != Some(button) {
            return false;
        }
        let report = self.mouse_event_at(
            TerminalMouseEventKind::Release,
            Some(button),
            event.position,
            event.modifiers.shift,
            event.modifiers.alt,
            event.modifiers.control,
            true,
        );
        self.mouse_report_button = None;
        if let Some(report) = report {
            self.send_mouse_event(report);
            cx.notify();
        }
        cx.stop_propagation();
        true
    }

    /// Forward pointer wheel/trackpad deltas as xterm wheel buttons. Touch
    /// pans and Shift+wheel retain the existing local scrollback behavior.
    fn report_terminal_mouse_wheel(
        &mut self,
        event: &ScrollEvent,
        line_height: f32,
        cx: &mut Context<Self>,
    ) -> bool {
        if event.source != ScrollSource::Pointer
            || event.modifiers.shift
            || !self.mouse_mode_active()
        {
            return false;
        }
        let Some(geometry) = self.selection_geometry.get() else {
            return false;
        };
        if !geometry.bounds.contains(&event.position) {
            return false;
        }

        let raw_y = match event.delta {
            ScrollDelta::Lines(delta) => delta.y,
            ScrollDelta::Pixels(delta) => {
                delta.y / px(1.0) / line_height.max(1.0)
            }
        };
        let raw_x = match event.delta {
            ScrollDelta::Lines(delta) => delta.x,
            ScrollDelta::Pixels(delta) => {
                delta.x / px(1.0) / geometry.cell_width.max(1.0)
            }
        };
        let accumulated_y = self.terminal_scroll.mouse_wheel_y_accum.get() + raw_y;
        let whole_y = accumulated_y.trunc();
        self
            .terminal_scroll
            .mouse_wheel_y_accum
            .set(accumulated_y - whole_y);
        let accumulated_x = self.terminal_scroll.mouse_wheel_x_accum.get() + raw_x;
        let whole_x = accumulated_x.trunc();
        self
            .terminal_scroll
            .mouse_wheel_x_accum
            .set(accumulated_x - whole_x);

        let mut sent = false;
        let y_steps = whole_y.abs().min(30.0) as usize;
        for _ in 0..y_steps {
            let kind = if whole_y > 0.0 {
                TerminalMouseEventKind::WheelUp
            } else {
                TerminalMouseEventKind::WheelDown
            };
            if let Some(report) = self.mouse_event_at(
                kind,
                None,
                event.position,
                event.modifiers.shift,
                event.modifiers.alt,
                event.modifiers.control,
                false,
            ) {
                sent |= self.send_mouse_event(report);
            }
        }
        let x_steps = whole_x.abs().min(30.0) as usize;
        for _ in 0..x_steps {
            let kind = if whole_x > 0.0 {
                TerminalMouseEventKind::WheelLeft
            } else {
                TerminalMouseEventKind::WheelRight
            };
            if let Some(report) = self.mouse_event_at(
                kind,
                None,
                event.position,
                event.modifiers.shift,
                event.modifiers.alt,
                event.modifiers.control,
                false,
            ) {
                sent |= self.send_mouse_event(report);
            }
        }
        if sent {
            cx.notify();
        }
        // Even a sub-cell trackpad delta belongs to the application now; do
        // not fall through and scroll the local scrollback as well.
        cx.stop_propagation();
        true
    }

    fn begin_terminal_selection(&mut self, event: &MouseDownEvent) -> bool {
        if event.button != MouseButton::Left || self.terminal_scroll.drag.get().is_some() {
            return false;
        }
        let Some(geometry) = self.selection_geometry.get() else {
            return false;
        };
        if !geometry.bounds.contains(&event.position) {
            return false;
        }
        self.mouse_report_button = None;
        let point = geometry.point(event.position);
        self.highlighted_buffer_row = None;
        if event.modifiers.shift && self.selection.is_some() {
            // Shift+click extends the existing anchor, including after the
            // viewport has been scrolled to a different part of history.
            self.pending_clipboard = None;
            self.selecting = true;
            if let Some(selection) = self.selection.as_mut() {
                selection.head = point;
            }
            return true;
        }
        self.clear_selection();
        self.selection = Some(TerminalSelectionRange {
            anchor: point,
            head: point,
        });
        self.selecting = true;
        self.highlighted_buffer_row = Some(point.row);
        true
    }

    fn finish_terminal_selection(&mut self) {
        self.selecting = false;
        if self
            .selection
            .as_ref()
            .is_some_and(|selection| selection.is_empty())
        {
            self.selection = None;
            self.pending_clipboard = None;
        } else {
            // A drag is a text selection, not a clicked-row highlight.
            self.highlighted_buffer_row = None;
        }
    }

    /// Update a selection even when the pointer leaves the viewport. The
    /// geometry clamps the head to the nearest row and column at the edge.
    fn move_terminal_selection(
        &mut self,
        event: &MouseMoveEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.selecting {
            return false;
        }
        if event.pressed_button != Some(MouseButton::Left) {
            self.finish_terminal_selection();
            cx.notify();
            return true;
        }
        let Some(geometry) = self.selection_geometry.get() else {
            self.clear_selection();
            cx.notify();
            return true;
        };
        let point = geometry.point(event.position);
        if let Some(selection) = self.selection.as_mut()
            && selection.head != point
        {
            selection.head = point;
            cx.notify();
        }
        true
    }

    fn end_terminal_selection(
        &mut self,
        event: &MouseUpEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        if event.button != MouseButton::Left || !self.selecting {
            return false;
        }
        if let Some(geometry) = self.selection_geometry.get()
            && let Some(selection) = self.selection.as_mut()
        {
            selection.head = geometry.point(event.position);
        }
        self.finish_terminal_selection();
        cx.notify();
        true
    }

    fn handle_terminal_scroll(
        &mut self,
        event: &ScrollEvent,
        line_height: f32,
        cx: &mut Context<Self>,
    ) {
        if self.report_terminal_mouse_wheel(event, line_height, cx) {
            return;
        }
        // One wheel notch is three rows. Trackpads provide pixel deltas, so
        // retain the fractional row until a complete row can be scrolled.
        let raw_rows = match event.delta {
            ScrollDelta::Lines(delta) => delta.y * 3.0,
            ScrollDelta::Pixels(delta) => delta.y / px(1.0) / line_height.max(1.0),
        };
        if raw_rows.abs() < 0.05 {
            return;
        }
        let accumulated = self.terminal_scroll.wheel_accum.get() + raw_rows;
        let whole = accumulated.trunc();
        self.terminal_scroll.wheel_accum.set(accumulated - whole);
        if whole == 0.0 {
            return;
        }
        let Some(session) = self.active_tab().map(|tab| tab.session.clone()) else {
            return;
        };
        // Alacritty's positive Delta reveals older output; preserve the
        // wheel delta's sign when translating it into terminal rows.
        let rows = (whole.abs() as i32).clamp(1, 30);
        let lines = if whole > 0.0 { rows } else { -rows };
        if session.scroll(lines) {
            cx.notify();
        }
        cx.stop_propagation();
    }

    fn begin_terminal_scrollbar_drag(
        &mut self,
        event: &MouseDownEvent,
        line_height: f32,
        cx: &mut Context<Self>,
    ) {
        let Some(bounds) = self.terminal_scroll.bounds.get() else {
            return;
        };
        let Some((session, snapshot)) = self
            .active_tab()
            .map(|tab| (tab.session.clone(), Arc::clone(&tab.snapshot)))
        else {
            return;
        };
        let history_size = snapshot.history_size;
        if history_size == 0 {
            return;
        }
        let track_height = bounds.size.height / px(1.0);
        let geometry = terminal_scrollbar_geometry(&snapshot, track_height, line_height);
        let y = (event.position.y - bounds.origin.y) / px(1.0);
        let maximum = history_size as f32 * line_height;
        let from_top = history_size.saturating_sub(snapshot.display_offset) as f32 * line_height;
        let start_from_top = if (geometry.thumb_start..=geometry.thumb_start + geometry.thumb_size)
            .contains(&y)
        {
            from_top
        } else {
            let fraction = ((y - geometry.thumb_size * 0.5 - geometry.inset)
                / geometry.travel.max(1.0))
                .clamp(0.0, 1.0);
            fraction * maximum
        };
        let desired = history_size
            .saturating_sub((start_from_top / line_height.max(1.0)).round() as usize)
            .min(history_size);
        let delta = terminal_scroll_delta(snapshot.display_offset, desired);
        if delta != 0 && !session.scroll(delta) {
            return;
        }
        self.terminal_scroll.drag.set(Some(TerminalScrollDrag {
            start_y: event.position.y / px(1.0),
            start_from_top,
            current_display_offset: desired,
            history_size,
            maximum,
            travel: geometry.travel,
            line_height,
        }));
        self.terminal_scroll.scrollbar_drag.start();
        cx.notify();
    }

    fn move_terminal_scrollbar_drag(
        &mut self,
        event: &MouseMoveEvent,
        cx: &mut Context<Self>,
    ) {
        if event.pressed_button != Some(MouseButton::Left) {
            if self.terminal_scroll.finish_drag() {
                cx.notify();
            }
            return;
        }
        let Some(drag) = self.terminal_scroll.drag.get() else {
            return;
        };
        let Some(session) = self.active_tab().map(|tab| tab.session.clone()) else {
            if self.terminal_scroll.finish_drag() {
                cx.notify();
            }
            return;
        };
        let y = event.position.y / px(1.0);
        let next_from_top = (drag.start_from_top
            + (y - drag.start_y) / drag.travel.max(1.0) * drag.maximum)
            .clamp(0.0, drag.maximum);
        let next_display = drag
            .history_size
            .saturating_sub((next_from_top / drag.line_height.max(1.0)).round() as usize)
            .min(drag.history_size);
        let delta = terminal_scroll_delta(drag.current_display_offset, next_display);
        if delta != 0 && !session.scroll(delta) {
            return;
        }
        self.terminal_scroll.drag.set(Some(TerminalScrollDrag {
            current_display_offset: next_display,
            ..drag
        }));
        cx.notify();
    }

    fn end_terminal_scrollbar_drag(&mut self, cx: &mut Context<Self>) -> bool {
        let ended = self.terminal_scroll.finish_drag();
        if ended {
            cx.notify();
        }
        ended
    }

    fn copy_selection(&mut self) {
        self.request_selection_copy();
    }

    fn paste_clipboard(&mut self, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            let written = {
                let Some(tab) = self.tabs.get_mut(self.active_tab) else {
                    return;
                };
                if !tab.session.write(text.as_bytes()) {
                    false
                } else {
                    tab.input.append(&text);
                    true
                }
            };
            if written {
                self.clear_selection();
                self.refresh_active_history();
                cx.notify();
            }
        }
    }

    fn clear_scrollback(&mut self, cx: &mut Context<Self>) {
        let cleared = self
            .active_tab()
            .is_some_and(|tab| tab.session.clear());
        if cleared {
            self.clear_selection();
            cx.notify();
        }
    }

    fn clear_selection_command(&mut self, cx: &mut Context<Self>) {
        self.clear_selection();
        cx.notify();
    }

    fn move_history_selection(&mut self, delta: isize, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.get_mut(self.active_tab) else {
            return;
        };
        if !tab.input.is_open() {
            return;
        }
        tab.input.move_selection(delta);
        cx.notify();
    }

    /// Insert a history row into the shell's current input.  Backspacing the
    /// shadowed line replaces the partially typed prefix; no Enter byte is
    /// added, so selection can never execute the command by itself.
    pub(crate) fn insert_history_command(
        &mut self,
        command: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        {
            let Some(tab) = self.tabs.get_mut(self.active_tab) else {
                return;
            };
            if !tab.input.is_open() || !tab.input.tracking {
                return;
            }
            let backspaces = tab.input.command.chars().count();
            let mut bytes = Vec::with_capacity(backspaces + command.len());
            bytes.resize(backspaces, 0x7f);
            bytes.extend_from_slice(command.as_bytes());
            if !tab.session.write(&bytes) {
                return;
            }
            tab.input.replace(command);
        }
        self.clear_selection();
        let focus = self.focus_handle.clone();
        window.focus(&focus, cx);
        cx.notify();
    }

    fn insert_selected_history(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let command = self
            .active_input()
            .and_then(TerminalInputState::selected_command);
        if let Some(command) = command {
            self.insert_history_command(command, window, cx);
        }
    }

    /// Embedded confirmation dialog for the front auth prompt, if any.
    /// Mounted over the whole terminal panel while ssh is blocked on a
    /// prompt. Layout and wording follow feature/gpui's auth dialogs
    /// (`shell/session/auth.rs`): Auth/Security category, endpoint summary
    /// row, the question, a labelled masked input, attempt hint, and
    /// CANCEL / CONTINUE for secrets or CANCEL / ACCEPT ONCE /
    /// ACCEPT & SAVE for host keys. Kinds feature/gpui reaches over the
    /// SSH protocol that a system-ssh byte stream cannot produce
    /// (private-key path, proxy password, credential-store actions,
    /// password<->key method switching) are not offered here.
    fn auth_prompt_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui::AnyElement> {
        let Some(pending) = self.auth_prompts.front() else {
            // The last dialog just closed: hand the keyboard back.
            if self.auth_editor_prompt_id.take().is_some() {
                let focus = self.focus_handle.clone();
                window.focus(&focus, cx);
            }
            return None;
        };
        let kind = pending.kind;
        let prompt_id = pending.id;
        let endpoint = pending.endpoint.clone();
        let message = pending.message.clone();
        let attempt = pending.attempt;
        let host = pending.host.clone();
        let algorithm = pending.algorithm.clone();
        let fingerprint = pending.fingerprint.clone();
        let ui = UiTheme::get(cx).ui;
        let secret = kind != AuthPromptKind::HostKey;

        if secret {
            // Arm the editor once per prompt (reset, then focus). The 50ms
            // refresh loop re-renders constantly; re-arming every frame
            // would wipe what the operator is typing.
            if self.auth_editor_prompt_id != Some(prompt_id) {
                self.auth_editor_prompt_id = Some(prompt_id);
                self.auth_editor.update(cx, |editor, cx| editor.reset(cx));
            }
            let editor_focus = self.auth_editor.read(cx).focus_handle(cx);
            window.focus(&editor_focus, cx);
        } else if self.auth_editor_prompt_id.take().is_some() {
            // A secret dialog just handed over to this host-key dialog:
            // its editor is unmounting, so return focus to the pane.
            let focus = self.focus_handle.clone();
            window.focus(&focus, cx);
        }

        let (category_key, title_key) = match kind {
            AuthPromptKind::HostKey => (
                "terminal.auth_prompt.security_category",
                "terminal.auth_prompt.host_key_title",
            ),
            AuthPromptKind::Password => (
                "terminal.auth_prompt.auth_category",
                "terminal.auth_prompt.password_title",
            ),
            AuthPromptKind::Passphrase => (
                "terminal.auth_prompt.auth_category",
                "terminal.auth_prompt.passphrase_title",
            ),
            AuthPromptKind::KeyboardInteractive => (
                "terminal.auth_prompt.auth_category",
                "terminal.auth_prompt.keyboard_title",
            ),
        };

        let mut body: Vec<gpui::AnyElement> = vec![div()
            .ui_text(12.0, ui.muted)
            .child(endpoint)
            .into_any_element()];

        if kind == AuthPromptKind::HostKey {
            // Structured identity rows when the prompt block parsed;
            // otherwise fall back to the raw block ssh printed.
            if host.is_none() && algorithm.is_none() && fingerprint.is_none() {
                body.push(
                    div()
                        .w_full()
                        .bg(to_hsla(ui.panel_2))
                        .border_1()
                        .border_color(to_hsla(ui.line))
                        .px(px(12.0))
                        .py(px(10.0))
                        .child(div().ui_text(12.0, ui.ink).child(message))
                        .into_any_element(),
                );
            } else {
                if let Some(host) = &host {
                    body.push(
                        div()
                            .ui_text(12.0, ui.ink)
                            .child(i18n_args(
                                "terminal.auth_prompt.host_authenticity",
                                &[("host", host)],
                            ))
                            .into_any_element(),
                    );
                }
                if let Some(algorithm) = &algorithm {
                    body.push(
                        div()
                            .ui_text(12.0, ui.ink)
                            .child(format!(
                                "{} {}",
                                algorithm,
                                i18n("terminal.auth_prompt.host_fingerprint_is")
                            ))
                            .into_any_element(),
                    );
                }
                if let Some(fingerprint) = &fingerprint {
                    body.push(
                        div()
                            .px(px(6.0))
                            .py(px(3.0))
                            .bg(to_hsla(ui.active))
                            .font_family(self.font_family.clone())
                            .ui_text(12.0, ui.ink)
                            .child(fingerprint.clone())
                            .into_any_element(),
                    );
                }
                body.push(
                    div()
                        .ui_text(12.0, ui.ink)
                        .child(i18n("terminal.auth_prompt.hostkey_question"))
                        .into_any_element(),
                );
            }
        } else {
            // The question for this authentication step.
            body.push(
                div()
                    .ui_text(12.0, ui.ink)
                    .child(message)
                    .into_any_element(),
            );
            if attempt > 1 {
                body.push(
                    div()
                        .ui_text(12.0, ui.ink)
                        .child(i18n("terminal.auth_prompt.attempt_failed"))
                        .into_any_element(),
                );
            }
            let label_key = match kind {
                AuthPromptKind::Password => "terminal.auth_prompt.password_label",
                AuthPromptKind::Passphrase => "terminal.auth_prompt.passphrase_label",
                _ => "terminal.auth_prompt.response_label",
            };
            let hint_key = if kind == AuthPromptKind::Password {
                "terminal.auth_prompt.secret_hint"
            } else {
                "terminal.auth_prompt.response_hint"
            };
            body.push(
                FormField::new(i18n(label_key).to_uppercase())
                    .hint(i18n(hint_key))
                    .child(PasswordInput::new(
                        Input::new("terminal-auth-password", &self.auth_editor),
                        "terminal-auth-password-eye",
                    ))
                    .into_any_element(),
            );
        }

        let cancel_button = Button::new("terminal-auth-cancel", ButtonVariant::Secondary)
            .child(i18n("terminal.auth_prompt.cancel").to_uppercase())
            .on_click(cx.listener(|this, _, _window, cx| {
                this.cancel_auth_prompt(cx);
            }));

        let mut dialog = Dialog::embedded(
            "terminal-auth-dialog",
            i18n(category_key),
            i18n(title_key),
        )
        .width(480.0)
        .children(body)
        .action(cancel_button);

        dialog = if secret {
            dialog.action(
                Button::new("terminal-auth-submit", ButtonVariant::Primary)
                    .child(i18n("terminal.auth_prompt.confirm").to_uppercase())
                    .on_click(cx.listener(|this, _, _window, cx| {
                        this.submit_auth_prompt(cx);
                    })),
            )
        } else {
            // Accept&save stays the primary action; accept-once only exists
            // when the fingerprint was parsed (it is the answer ssh expects).
            if fingerprint.is_some() {
                dialog = dialog.action(
                    Button::new("terminal-auth-accept-once", ButtonVariant::Secondary)
                        .child(i18n("terminal.auth_prompt.accept_once").to_uppercase())
                        .on_click(cx.listener(|this, _, _window, cx| {
                            this.answer_host_key_once(cx);
                        })),
                );
            }
            dialog.action(
                Button::new("terminal-auth-accept", ButtonVariant::Primary)
                    .child(i18n("terminal.auth_prompt.trust").to_uppercase())
                    .on_click(cx.listener(|this, _, _window, cx| {
                        this.answer_host_key(true, cx);
                    })),
            )
        };

        Some(dialog.into_any_element())
    }

    /// Handle navigation inside an open suggestion list before forwarding keys
    /// to the terminal.  Enter and Tab insert only; pressing Enter again after
    /// insertion submits the now-visible command line.
    fn handle_history_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.history_is_open() {
            return false;
        }
        let key = event.keystroke.key.to_ascii_lowercase();
        match key.as_str() {
            "up" | "arrowup" => {
                self.move_history_selection(-1, cx);
                cx.stop_propagation();
                true
            }
            "down" | "arrowdown" => {
                self.move_history_selection(1, cx);
                cx.stop_propagation();
                true
            }
            "enter" | "tab" => {
                self.insert_selected_history(window, cx);
                cx.stop_propagation();
                true
            }
            "escape" => {
                self.close_history();
                cx.notify();
                cx.stop_propagation();
                true
            }
            _ => false,
        }
    }

    fn handle_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // While an auth dialog is open it owns the keyboard: the secret
        // editor and its buttons handle their own keys, and nothing may
        // leak into the session behind the dialog. Escape cancels; Enter
        // accepts a host-key confirmation (secret dialogs submit through
        // the editor's own Enter handling / confirm button).
        if let Some(kind) = self.auth_prompts.front().map(|pending| pending.kind) {
            match event.keystroke.key.to_ascii_lowercase().as_str() {
                "escape" => self.cancel_auth_prompt(cx),
                "enter" if kind == AuthPromptKind::HostKey => self.answer_host_key(true, cx),
                _ => {}
            }
            cx.stop_propagation();
            return;
        }
        if self.handle_history_key(event, window, cx) {
            return;
        }
        let Some(bytes) = terminal_key_bytes(&event.keystroke) else {
            return;
        };
        let key = event.keystroke.key.to_ascii_lowercase();
        let edit = match key.as_str() {
            "enter" => TerminalInputEdit::Enter,
            "backspace" => TerminalInputEdit::Backspace,
            _ if !event.keystroke.modifiers.control && !event.keystroke.modifiers.alt => event
                .keystroke
                .key_char
                .as_deref()
                .filter(|value| {
                    !value.is_empty() && !value.chars().any(char::is_control)
                })
                .map(|value| TerminalInputEdit::Append(value.to_owned()))
                .unwrap_or(TerminalInputEdit::Invalidate),
            _ => TerminalInputEdit::Invalidate,
        };
        {
            let Some(tab) = self.tabs.get_mut(self.active_tab) else {
                return;
            };
            if !tab.session.write(&bytes) {
                return;
            }
            match edit {
                TerminalInputEdit::Append(text) => tab.input.append(&text),
                TerminalInputEdit::Backspace => tab.input.backspace(),
                TerminalInputEdit::Enter => {
                    if let Some(command) = tab.input.finish() {
                        tab.input.history.record(&command);
                    }
                }
                TerminalInputEdit::Invalidate => tab.input.invalidate(),
            }
        }
        self.clear_selection();
        self.refresh_active_history();
        cx.notify();
        cx.stop_propagation();
    }
}

/// Native text-input adapter for the terminal. The shell owns the real input;
/// `TerminalView` keeps only a small shadow for history suggestions. Mouse
/// selection remains separate, and committed text is sent directly to the
/// session instead of being stored in an editable document buffer.
struct TerminalInputHandler {
    view: gpui::Entity<TerminalView>,
    cursor_bounds: Option<Bounds<Pixels>>,
    cell_width: Pixels,
}

impl TerminalInputHandler {
    fn new(
        view: gpui::Entity<TerminalView>,
        cursor_bounds: Option<Bounds<Pixels>>,
        cell_width: Pixels,
    ) -> Self {
        Self {
            view,
            cursor_bounds,
            cell_width,
        }
    }
}

impl InputHandler for TerminalInputHandler {
    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: 0..0,
            reversed: false,
        })
    }

    fn marked_text_range(&mut self, _window: &mut Window, cx: &mut App) -> Option<Range<usize>> {
        let marked = self.view.read(cx).marked_text.clone();
        (!marked.is_empty()).then_some(0..marked.encode_utf16().count())
    }

    fn text_for_range(
        &mut self,
        _range_utf16: Range<usize>,
        _adjusted_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Option<String> {
        None
    }

    fn replace_text_in_range(
        &mut self,
        _replacement_range: Option<Range<usize>>,
        text: &str,
        _window: &mut Window,
        cx: &mut App,
    ) {
        let text = text.to_owned();
        self.view.update(cx, |view, cx| {
            view.clear_marked_text(cx);
            view.input_text(&text, cx);
        });
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _range_utf16: Option<Range<usize>>,
        new_text: &str,
        _new_selected_range: Option<Range<usize>>,
        _window: &mut Window,
        cx: &mut App,
    ) {
        let new_text = new_text.to_owned();
        self.view
            .update(cx, |view, cx| view.set_marked_text(new_text, cx));
    }

    fn unmark_text(&mut self, _window: &mut Window, cx: &mut App) {
        self.view
            .update(cx, |view, cx| view.clear_marked_text(cx));
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Option<Bounds<Pixels>> {
        let mut bounds = self.cursor_bounds?;
        bounds.origin.x += self.cell_width * range_utf16.start as f32;
        Some(bounds)
    }

    fn character_index_for_point(
        &mut self,
        _point: gpui::Point<Pixels>,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Option<usize> {
        None
    }

    fn element_bounds(&mut self, _window: &mut Window, _cx: &mut App) -> Option<Bounds<Pixels>> {
        self.cursor_bounds
    }

    fn apple_press_and_hold_enabled(&mut self) -> bool {
        false
    }
}

impl Focusable for TerminalView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for TerminalView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_toolbar(cx);
        let focused = self.focus_handle.is_focused(window);
        if !self.focus_listeners_installed {
            // Focus changes must invalidate the view even when no terminal
            // output arrives with them. The cursor style is derived from the
            // live focus handle again on the next render.
            cx.on_focus_in(&self.focus_handle, window, |_this, _, cx| {
                cx.notify();
            })
            .detach();
            cx.on_blur(&self.focus_handle, window, |_this, _, cx| {
                cx.notify();
            })
            .detach();
            self.focus_listeners_installed = true;
        }

        let (ui, metrics, line_highlight) = {
            let theme = UiTheme::get(cx);
            let mode = theme.mode;
            let line_highlight = to_hsla(theme.ui.terminal_line_highlight);
            (theme.ui, Theme::for_mode(mode).metrics, line_highlight)
        };
        let active_data = self.active_tab().map(|tab| {
            (
                Arc::clone(&tab.snapshot),
                tab.session.clone(),
                Rc::clone(&tab.resize_cache),
            )
        });
        let background = to_hsla(
            active_data
                .as_ref()
                .map_or(ui.terminal, |data| data.0.default_bg),
        );
        let foreground = to_hsla(
            active_data
                .as_ref()
                .map_or(ui.ink, |data| data.0.default_fg),
        );
        // With no open tabs the tab strip and toolbar rows are hidden and
        // the panel shows the empty-state hint instead.
        let has_tabs = active_data.is_some();

        // The tab strip and toolbar are chrome for the active terminal panel,
        // not part of the terminal grid. Each tab owns its session and snapshot.
        let tab_scroll = self.tab_scroll.clone();
        // Only the Gold palette supplies this optional accent. Keep the effect
        // in an absolute overlay so tab sizing and hit targets stay unchanged.
        let tab_top_accent = ui.session_tab_top_accent;
        let tab_items: Vec<_> = self
            .tabs
            .iter()
            .enumerate()
            .map(|(index, tab)| {
                let selected = index == self.active_tab;
                let title = tab.title.clone();
                let icon = terminal_tab_icon(tab.profile.transport);
                let dot = to_hsla(session_dot_color(tab.session.state(), ui));
                let close_id = ("terminal-tab-close", tab.id);
                let item = tab_item(
                    ("terminal-tab", index),
                    selected,
                    to_hsla(ui.session_tab_active_bg),
                    to_hsla(ui.tab_bar_bg),
                )
                .w(px(160.0))
                .flex_shrink_0()
                .relative()
                .flex()
                .items_center()
                .px(px(7.0))
                .gap(px(5.0))
                .border_r_1()
                .border_color(to_hsla(ui.line))
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.activate_tab(index, window, cx);
                }))
                .child(tinted_icon(icon, 14.5, to_hsla(ui.icon_terminal_tab)))
                .child(
                    tab_title(
                        title,
                        selected,
                        to_hsla(ui.ink),
                        to_hsla(ui.session_tab_ink),
                        ui_text_size(12.0),
                    )
                    .flex_1()
                    .min_w_0(),
                )
                .child(
                    div()
                        .w(px(6.0))
                        .h(px(6.0))
                        .rounded(px(3.0))
                        .bg(dot),
                )
                .child(
                    tab_close_button(
                        close_id,
                        i18n("terminal.tab.close").to_owned(),
                        cx,
                        18.0,
                        12.5,
                    )
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.close_tab(index, window, cx);
                    })),
                );
                if let Some(accent) = tab_top_accent {
                    item.child(
                        light_sweep_bar(
                            Duration::from_millis(2400),
                            to_hsla(accent),
                            56.0,
                            216.0,
                        )
                        .absolute()
                        .top_0()
                        .left_0()
                        .right_0()
                        .h(px(3.0)),
                    )
                } else {
                    item
                }
            })
            .collect();

        let tab_strip = tab_bar(
            "terminal-tab-bar",
            metrics.tab_bar_height,
            to_hsla(ui.tab_bar_bg),
            Some(to_hsla(ui.line)),
        )
        .flex_shrink_0()
        .child(
            div()
                .id("terminal-tab-scroll")
                .flex_1()
                .min_w_0()
                .h_full()
                .overflow_x_scroll()
                .track_scroll(&tab_scroll)
                .flex()
                .items_center()
                .children(tab_items),
        );

        let body: gpui::AnyElement = if let Some((snapshot, session, resize_cache)) =
            active_data
        {
            let font_family = self.font_family.clone();
            let font_size = self.font_size_px;
            let font_features = terminal_font_features();
            // Measure the primary monospace advance so the cursor uses the same
            // cell metrics as the rendered rows. Keep a conservative fallback for
            // platforms that cannot resolve the font during the first frame.
            let terminal_font = gpui::Font {
                family: font_family.clone(),
                // Do not let contextual alternates or ligatures join cells.
                features: font_features.clone(),
                fallbacks: None,
                weight: FontWeight::NORMAL,
                style: gpui::FontStyle::Normal,
            };
            let bold_terminal_font = if self.render_bold {
                gpui::Font {
                    weight: FontWeight::BOLD,
                    ..terminal_font.clone()
                }
            } else {
                terminal_font.clone()
            };
            let font_id = window.text_system().resolve_font(&terminal_font);
            let cell_width = window
                .text_system()
                .advance(font_id, px(font_size), 'm')
                .ok()
                .map(|advance| advance.width / px(1.0))
                .filter(|width| *width > 2.0)
                .unwrap_or(font_size * 0.6);
            // Use device-pixel-snapped logical metrics for both painting and the
            // PTY size report. This prevents fractional advance accumulation.
            let cell_width = (window.pixel_snap(px(cell_width)) / px(1.0)).max(1.0);
            let line_height = (window.pixel_snap(px(font_size * 1.42)) / px(1.0)).max(1.0);

            let mut grid = div()
                .id("terminal-grid")
                .relative()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .w_full()
                .overflow_hidden()
                .flex()
                .flex_col()
                .bg(background)
                .text_color(foreground)
                .font_family(font_family.clone())
                .font_features(font_features)
                .line_height(px(line_height))
                .text_size(px(font_size))
                .capture_any_mouse_down(cx.listener(
                    |this, event: &MouseDownEvent, window, cx| {
                        // Modal auth dialog owns the pointer while open.
                        // GPUI dispatches capture-phase mouse-down in paint
                        // order (back to front), so this grid — painted
                        // below the dialog — would otherwise steal every
                        // press over the dialog (focus/selection) and stop
                        // propagation before the dialog's bubble handlers
                        // (buttons, input, scrollbar drag) could arm.
                        // The dialog backdrop also occludes this hitbox;
                        // this guard keeps the terminal inert even where
                        // occlusion does not prune the dispatch path.
                        if this.auth_prompts.front().is_some() {
                            return;
                        }
                        window.focus(&this.focus_handle, cx);
                        let reporting = this.handle_terminal_mouse_down(event, cx);
                        let selecting = !reporting
                            && event.button == MouseButton::Left
                            && this.begin_terminal_selection(event);
                        let over_scrollbar = this
                            .terminal_scroll
                            .bounds
                            .get()
                            .is_some_and(|bounds| bounds.contains(&event.position));
                        if event.button == MouseButton::Left && !selecting && !over_scrollbar {
                            this.clear_selection();
                        }
                        if selecting || reporting {
                            cx.stop_propagation();
                        }
                        window.prevent_default();
                        cx.notify();
                    },
                ))
                .on_scroll(cx.listener(move |this, event: &ScrollEvent, _, cx| {
                    this.handle_terminal_scroll(event, line_height, cx);
                }));

            // The core snapshot owns logical line numbers. A wrapped row has
            // `None` and is painted as `-`, without consuming a number.
            let widest_line_number = snapshot
                .rows
                .iter()
                .filter_map(|row| row.line_number)
                .max()
                .unwrap_or(1);
            // Measure the actual shaped text rather than estimating digits or
            // using the theme's fixed gutter metric.
            let gutter_label = widest_line_number.to_string();
            let gutter_font_size = ui_text_size(11.0);
            let gutter_run = gpui::TextRun {
                len: gutter_label.len(),
                font: terminal_font.clone(),
                color: to_hsla(ui.gutter_ink),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let gutter_text_width = window
                .text_system()
                .shape_line(
                    SharedString::from(gutter_label),
                    gutter_font_size,
                    &[gutter_run],
                    None,
                )
                .width()
                / px(1.0);
            let gutter_width = (gutter_text_width
                + TERMINAL_GUTTER_LEFT_INSET
                + TERMINAL_GUTTER_RIGHT_INSET)
                .max(0.0);
            let gutter = div()
                .id("terminal-line-numbers")
                .absolute()
                .left_0()
                .top_0()
                .bottom_0()
                .w(px(gutter_width))
                .overflow_hidden()
                .border_r_1()
                .border_color(to_hsla(ui.line))
                .bg(background)
                .child(
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .top(px(TERMINAL_VIEWPORT_PADDING_Y))
                        .bottom(px(TERMINAL_VIEWPORT_PADDING_Y))
                        .overflow_hidden()
                        .flex()
                        .flex_col()
                        .font_family(font_family.clone())
                        .line_height(px(line_height))
                        .text_size(gutter_font_size)
                        .children(snapshot.rows.iter().map(|row| {
                            let label = row
                                .line_number
                                .map_or_else(|| "-".to_owned(), |number| number.to_string());
                            div()
                                .w_full()
                                .h(px(line_height))
                                .flex_shrink_0()
                                .child(
                                    div()
                                        .w_full()
                                        .h_full()
                                        .flex()
                                        .items_center()
                                        .justify_end()
                                        .pl(px(TERMINAL_GUTTER_LEFT_INSET))
                                        .pr(px(TERMINAL_GUTTER_RIGHT_INSET))
                                        .whitespace_nowrap()
                                        .text_color(to_hsla(ui.gutter_ink))
                                        .child(label),
                                )
                        })),
                );
            let mut terminal_area = div()
                .id("terminal-area")
                .absolute()
                .left(px(gutter_width))
                .top_0()
                .right_0()
                .bottom_0()
                .overflow_hidden()
                .bg(background);
            // A TUI that reports mouse input owns pointer interaction, so use
            // the normal arrow instead of an I-beam. Shift retains text
            // selection, and a scrolled-back viewport retains the I-beam too.
            let mouse_cursor = if snapshot.display_offset == 0
                && snapshot.mouse_mode.is_active()
                && !window.modifiers().shift
            {
                CursorStyle::Arrow
            } else {
                CursorStyle::IBeam
            };
            let mut viewport = div()
                .id("terminal-viewport")
                .absolute()
                .left(px(TERMINAL_CONTENT_LEFT_PADDING))
                .top(px(TERMINAL_VIEWPORT_PADDING_Y))
                .right(px(TERMINAL_VIEWPORT_PADDING_RIGHT))
                .bottom(px(TERMINAL_VIEWPORT_PADDING_Y))
                .overflow_hidden()
                .cursor(mouse_cursor)
                .bg(background);
            let cursor = snapshot.cursor;
            // Focused cursor is painted in the grid itself so text under it is
            // inverted; an unfocused terminal keeps the hollow cell outline.
            let grid_cursor = (focused && cursor.visible).then(|| TerminalCursorPaint {
                row: usize::from(cursor.row),
                col: usize::from(cursor.col),
            });
            let selection_paint = self
                .selection
                .filter(|selection| !selection.is_empty())
                .map(|selection| TerminalSelectionPaint { selection });
            let line_highlight_paint = self.highlighted_buffer_row.map(|row| {
                TerminalLineHighlightPaint {
                    row,
                    color: line_highlight,
                }
            });
            let mut content = div().relative().size_full().overflow_hidden();
            content = content.child(terminal_content_canvas(
                Arc::clone(&snapshot),
                terminal_font,
                bold_terminal_font,
                px(font_size),
                cell_width,
                line_height,
                grid_cursor,
                selection_paint,
                line_highlight_paint,
            ));
            if let Some(cursor_element) = (!focused && cursor.visible).then(|| {
                div()
                    .absolute()
                    .left(px(f32::from(cursor.col) * cell_width))
                    .top(px(f32::from(cursor.row) * line_height))
                    .w(px(cell_width))
                    .h(px(line_height))
                    .border_1()
                    .border_color(foreground)
            }) {
                content = content.child(cursor_element);
            }

            // `handle_input` is a paint-phase API. Keep this anchor inside the
            // content viewport so its origin and the cursor cell use the same
            // coordinate system (the gutter and chrome are outside it).
            let input_view = cx.entity();
            let input_focus = self.focus_handle.clone();
            let selection_geometry = Rc::clone(&self.selection_geometry);
            let selection_columns = usize::from(snapshot.size.cols).max(1);
            let selection_rows = snapshot.rows.len().max(1);
            let selection_history_size = snapshot.history_size;
            let selection_display_offset = snapshot.display_offset;
            let input_anchor = canvas(
                move |bounds, window, _| {
                    // The canvas covers the content viewport below the chrome.
                    // Report its real size so btop and other TUIs reflow after resize.
                    let next_size = terminal_grid_size(
                        &bounds,
                        cell_width,
                        line_height,
                        window.scale_factor(),
                    );
                    if resize_cache.get() != Some(next_size) && session.resize(next_size) {
                        resize_cache.set(Some(next_size));
                    }
                    bounds
                },
                move |_, bounds, window, cx| {
                    selection_geometry.set(Some(TerminalSelectionGeometry {
                        bounds,
                        cell_width,
                        line_height,
                        columns: selection_columns,
                        rows: selection_rows,
                        history_size: selection_history_size,
                        display_offset: selection_display_offset,
                    }));
                    let cursor_bounds = cursor.visible.then(|| {
                        Bounds::new(
                            gpui::point(
                                bounds.origin.x + px(cell_width * f32::from(cursor.col)),
                                bounds.origin.y + px(line_height * f32::from(cursor.row)),
                            ),
                            gpui::size(px(cell_width), px(line_height)),
                        )
                    });
                    window.handle_input(
                        &input_focus,
                        TerminalInputHandler::new(input_view.clone(), cursor_bounds, px(cell_width)),
                        cx,
                    );
                    if input_focus.is_focused(window) {
                        window.invalidate_character_coordinates();
                    }
                },
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full();
            content = content.child(input_anchor);
            viewport = viewport.child(content);
            terminal_area = terminal_area.child(viewport);
            if snapshot.history_size > 0 {
                let scrollbar_snapshot = Arc::clone(&snapshot);
                let scrollbar_bounds = Rc::clone(&self.terminal_scroll.bounds);
                let scrollbar_color = to_hsla(ui.sb_thumb);
                let scrollbar_drag = self.terminal_scroll.scrollbar_drag.clone();
                let track = div()
                    .absolute()
                    .right_0()
                    .top_0()
                    .bottom_0()
                    .w(px(SCROLLBAR_TRACK_WIDTH))
                    .cursor_default()
                    .on_scroll(cx.listener(move |this, event: &ScrollEvent, _, cx| {
                        this.handle_terminal_scroll(event, line_height, cx);
                        cx.stop_propagation();
                    }))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                            this.begin_terminal_scrollbar_drag(event, line_height, cx);
                            cx.stop_propagation();
                        }),
                    );
                terminal_area = terminal_area.child(
                    Scrollbar::new(
                        "terminal-scrollbar",
                        track,
                        move |motion| {
                            canvas(
                                move |bounds, _, _| {
                                    scrollbar_bounds.set(Some(bounds));
                                },
                                move |bounds, _, window, _| {
                                    let geometry = terminal_scrollbar_geometry(
                                        &scrollbar_snapshot,
                                        bounds.size.height / px(1.0),
                                        line_height,
                                    );
                                    if geometry.thumb_size > 0.0 {
                                        let thumb = motion.thumb(scrollbar_color);
                                        let thumb_bounds = thumb.bounds(
                                            bounds,
                                            Axis::Vertical,
                                            geometry.thumb_start,
                                            geometry.thumb_size,
                                        );
                                        window.paint_quad(fill(thumb_bounds, thumb.color));
                                    }
                                },
                            )
                            .size_full()
                            .into_any_element()
                        },
                    )
                    .set_drag(scrollbar_drag),
                );
            }
            grid = grid.child(gutter);
            grid = grid.child(terminal_area);
            grid.into_any_element()
        } else {
            // Empty state: centered icon badge, title and a short hint on
            // how to get a terminal back, instead of a blank panel.
            div()
                .id("terminal-empty")
                .flex_1()
                .min_w_0()
                .min_h_0()
                .w_full()
                .bg(background)
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(8.0))
                .px(px(24.0))
                .child(
                    div()
                        .w(px(56.0))
                        .h(px(56.0))
                        .mb(px(4.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .border_1()
                        .border_color(to_hsla(ui.line_soft))
                        .bg(to_hsla(ui.panel_2))
                        .child(tinted_icon(
                            IconName::Terminal,
                            26.0,
                            to_hsla(ui.faint),
                        )),
                )
                .child(
                    div()
                        .text_size(ui_text_size(13.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(to_hsla(ui.ink))
                        .child(i18n("terminal.empty_title").to_owned()),
                )
                .child(
                    div()
                        .max_w(px(420.0))
                        .text_size(ui_text_size(12.0))
                        .text_color(to_hsla(ui.muted))
                        .child(i18n("terminal.empty_hint").to_owned()),
                )
                .into_any_element()
        };

        let auth_dialog = self.auth_prompt_dialog(window, cx);
        let scroll_drag_listener = Self::scroll_drag_listener(cx.entity());
        let root = div()
            .id("terminal-panel")
            .flex_1()
            .min_w_0()
            .min_h_0()
            .h_full()
            .overflow_hidden()
            .relative()
            .flex()
            .flex_col()
            .bg(background)
            .track_focus(&self.focus_handle)
            .key_context(if self.selection.is_some() {
                TERMINAL_WITH_SELECTION_KEY_CONTEXT
            } else {
                TERMINAL_KEY_CONTEXT
            })
            .on_action(cx.listener(|this, _: &TerminalClearSelection, _, cx| {
                this.clear_selection_command(cx);
            }))
            .on_action(cx.listener(|this, _: &TerminalCopySelection, _, _| {
                this.copy_selection();
            }))
            .on_action(cx.listener(|this, _: &TerminalPasteClipboard, _, cx| {
                this.paste_clipboard(cx);
            }))
            .on_action(cx.listener(|this, _: &TerminalClearScrollback, _, cx| {
                this.clear_scrollback(cx);
            }))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                this.handle_key(event, window, cx);
            }))
            .on_modifiers_changed(cx.listener(|_this, _event: &ModifiersChangedEvent, _, cx| {
                // The cursor style reads the live Shift state during paint.
                cx.notify();
            }))
            .child(scroll_drag_listener)
            .when(has_tabs, |el| el.child(tab_strip))
            .when(has_tabs, |el| el.child(self.toolbar.clone()))
            .child(body);

        match auth_dialog {
            Some(dialog) => root.child(dialog),
            None => root,
        }
    }
}

/// Create the default local TTY session. Connection errors are reported by
/// the session snapshot; this fallback only covers worker initialization
/// failures (for example, an unavailable thread).
pub fn local_session(scheme: TerminalScheme) -> TerminalSession {
    let profile = ConnectionProfile::local();
    let size = TerminalGridSize::default();
    match TerminalSession::connect(profile.clone(), size, scheme.clone(), 10_000) {
        Ok(session) => session,
        Err(connect_error) => {
            log::warn!("Could not initialize local terminal worker: {connect_error}");
            TerminalSession::preview(profile, size, scheme, 10_000).unwrap_or_else(|preview_error| {
                panic!("could not initialize terminal preview: {preview_error}")
            })
        }
    }
}
