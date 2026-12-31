//! Application-level terminal view and default local session.
//!
//! `term-terminal` owns transport, parsing and session core logic. This module
//! owns all GPUI rendering and input handling for the shell.

use std::borrow::Cow;
use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use gpui::{
    App, Axis, Bounds, Context, DispatchPhase, FocusHandle, Focusable, InputHandler, InteractiveElement,
    IntoElement, FontWeight, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    ParentElement, Pixels, Render, ScrollDelta, ScrollEvent, ScrollHandle, SharedString,
    StatefulInteractiveElement, Styled, UTF16Selection, Window, canvas, div, fill, px,
};
use term_i18n::i18n;
use term_theme::{TerminalScheme, Theme};
use term_terminal::{
    ConnectionProfile, SessionState, TerminalGridSize, TerminalSession, TerminalSnapshot,
    TransportKind,
};
use term_ui::buttons::{Button, ButtonVariant};
use term_ui::layout::{SCROLLBAR_TRACK_WIDTH, Scrollbar, ScrollbarDrag, ScrollbarGeometry};
use term_ui::navigation::{tab_bar, tab_close_button, tab_item, tab_title};
use term_ui::primitives::{IconName, tinted_icon};
use term_ui::theme::{Theme as UiTheme, to_hsla};
use term_ui::typography::ui_text_size;

const DEJAVU_MONO_REGULAR: &[u8] =
    include_bytes!("../../assets/fonts/dejavu-sans-mono/DejaVuSansMono.ttf");
const DEJAVU_MONO_BOLD: &[u8] =
    include_bytes!("../../assets/fonts/dejavu-sans-mono/DejaVuSansMono-Bold.ttf");

// Keep terminal content off the panel edges while the gutter owns the left side.
const TERMINAL_VIEWPORT_PADDING_Y: f32 = 4.0;
const TERMINAL_VIEWPORT_PADDING_RIGHT: f32 = 16.0;
const TERMINAL_CONTENT_LEFT_PADDING: f32 = 8.0;
const TERMINAL_GUTTER_TEXT_INSET: f32 = 4.0;
// The gutter already reserves four pixels on each side. Add the requested
// additional four pixels only to the left side of the line-number text.
const TERMINAL_GUTTER_LEFT_INSET: f32 = TERMINAL_GUTTER_TEXT_INSET + 4.0;
const TERMINAL_GUTTER_RIGHT_INSET: f32 = TERMINAL_GUTTER_TEXT_INSET;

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
    scrollbar_drag: ScrollbarDrag,
}

impl TerminalScrollState {
    fn reset(&self) {
        self.bounds.set(None);
        self.finish_drag();
        self.wheel_accum.set(0.0);
    }

    /// Clear both the terminal drag and its scrollbar presentation override.
    fn finish_drag(&self) -> bool {
        let ended = self.drag.take().is_some();
        let was_active = self.scrollbar_drag.finish();
        ended || was_active
    }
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
fn terminal_font_features() -> gpui::FontFeatures {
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
    bounds: gpui::Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    let cell_width_px = px(cell_width);
    let line_height_px = px(line_height);

    for (row_index, row) in snapshot.rows.iter().enumerate() {
        let row_y = bounds.origin.y + line_height_px * row_index as f32;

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
            let paint_fg = if at_cursor {
                cursor_inverted_ink.unwrap_or_else(|| to_hsla(snapshot.default_bg))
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
            if width == 1 && text_is_ascii {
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

/// One independent terminal session and the metadata shown by its tab.
#[derive(Clone)]
struct TerminalTab {
    id: usize,
    title: String,
    profile: ConnectionProfile,
    session: TerminalSession,
    snapshot: Arc<TerminalSnapshot>,
    resize_cache: Rc<Cell<Option<TerminalGridSize>>>,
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
        Self {
            id,
            title,
            profile,
            session,
            snapshot,
            resize_cache: Rc::new(Cell::new(None)),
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

fn terminal_location(transport: TransportKind) -> &'static str {
    match transport {
        TransportKind::Tty => "Local",
        TransportKind::Ssh => "SSH",
        TransportKind::Tcp | TransportKind::Telnet => "Network",
        TransportKind::Serial => "Serial",
    }
}

fn session_dot_color(state: SessionState, ui: term_theme::UiTokens) -> term_theme::ColorRgba {
    match state {
        SessionState::Online => ui.accent_online,
        SessionState::Connecting => ui.status_connecting,
        SessionState::Disconnected | SessionState::ReadClosed => ui.muted,
    }
}

fn toolbar_button(
    id: &'static str,
    icon: IconName,
    label: &'static str,
    ui: term_theme::UiTokens,
) -> Button {
    Button::new(id, ButtonVariant::Ghost)
        .w(px(28.0))
        .h(px(28.0))
        .prefix(tinted_icon(icon, 16.0, to_hsla(ui.muted)))
        .tooltip(i18n(label).to_owned())
}

/// Terminal panel with independent tabs, each owning its own session and grid.
/// The renderer itself owns no parser or socket state; it consumes snapshots.
pub struct TerminalView {
    tabs: Vec<TerminalTab>,
    active_tab: usize,
    scheme: TerminalScheme,
    tab_scroll: ScrollHandle,
    terminal_scroll: TerminalScrollState,
    pub focus_handle: FocusHandle,
    font_size_px: f32,
    font_family: SharedString,
    /// Native IME composition, kept separate from the terminal snapshot.
    marked_text: String,
    /// Focus subscriptions need a Window, so install them on the first render.
    focus_listeners_installed: bool,
}

impl TerminalView {
    pub fn new(
        session: TerminalSession,
        font_size_px: f32,
        scheme: TerminalScheme,
        cx: &mut Context<Self>,
    ) -> Self {
        register_terminal_fonts(cx);
        let focus_handle = cx.focus_handle();
        let tab = TerminalTab::new(0, session);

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
                        this.refresh_snapshots();
                        cx.notify();
                    })
                    .is_ok();
                if !keep_going {
                    break;
                }
            }
        })
        .detach();

        Self {
            tabs: vec![tab],
            active_tab: 0,
            scheme,
            tab_scroll: ScrollHandle::new(),
            terminal_scroll: TerminalScrollState::default(),
            focus_handle,
            font_size_px: font_size_px.clamp(10.0, 24.0),
            font_family: SharedString::from("DejaVu Sans Mono"),
            marked_text: String::new(),
            focus_listeners_installed: false,
        }
    }

    fn refresh_snapshots(&mut self) {
        for tab in &mut self.tabs {
            let next = tab.session.snapshot();
            if next.revision != tab.snapshot.revision {
                tab.snapshot = next;
            }
        }
    }

    pub fn set_scheme(&mut self, scheme: TerminalScheme) {
        self.scheme = scheme.clone();
        for tab in &self.tabs {
            tab.session.set_scheme(scheme.clone());
        }
    }

    pub fn set_font_size(&mut self, size: f32, cx: &mut Context<Self>) {
        self.font_size_px = size.clamp(10.0, 24.0);
        cx.notify();
    }

    fn active_tab(&self) -> Option<&TerminalTab> {
        self.tabs.get(self.active_tab)
    }

    fn activate_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if index >= self.tabs.len() {
            return;
        }
        self.active_tab = index;
        self.marked_text.clear();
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
        let removed = self.tabs.remove(index);
        removed.session.disconnect();
        self.marked_text.clear();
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
        if let Some(tab) = self.active_tab() {
            tab.session.write(text.as_bytes());
        }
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
                        if this.terminal_scroll.drag.get().is_none() {
                            return;
                        }
                        this.move_terminal_scrollbar_drag(event, cx);
                        cx.stop_propagation();
                    });
                });
                let up_view = entity.clone();
                window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                    if phase != DispatchPhase::Capture || event.button != MouseButton::Left {
                        return;
                    }
                    let _ = up_view.update(cx, |this, cx| {
                        if this.end_terminal_scrollbar_drag(cx) {
                            cx.stop_propagation();
                        }
                    });
                });
            },
        )
        .absolute()
        .inset_0()
    }

    fn handle_terminal_scroll(
        &mut self,
        event: &ScrollEvent,
        line_height: f32,
        cx: &mut Context<Self>,
    ) {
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

    fn handle_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let key = event.keystroke.key.to_ascii_lowercase();
        let control = event.keystroke.modifiers.control;
        let shift = event.keystroke.modifiers.shift;
        // Ctrl+Shift+L is a local clear-screen action, not Ctrl+L's 0x0c
        // byte. Queue it through the session so the snapshot resets numbering.
        if key == "l" && control && shift {
            if self
                .active_tab()
                .is_some_and(|tab| tab.session.clear())
            {
                cx.stop_propagation();
            }
            return;
        }
        let bytes = match key.as_str() {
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
            _ => event
                .keystroke
                .key_char
                .as_deref()
                .filter(|value| !value.chars().any(char::is_control))
                .map(|value| value.as_bytes().to_vec()),
        };

        if let Some(bytes) = bytes
            && self
                .active_tab()
                .is_some_and(|tab| tab.session.write(&bytes))
        {
            cx.stop_propagation();
        }
    }
}

/// Native text-input adapter for the terminal. The terminal has no editable
/// document buffer; its selection is always empty and committed text is sent
/// directly to the session instead of being stored in a text field.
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

        let (ui, metrics) = {
            let theme = UiTheme::get(cx);
            (theme.ui, Theme::for_mode(theme.mode).metrics)
        };
        let active_data = self.active_tab().map(|tab| {
            (
                Arc::clone(&tab.snapshot),
                tab.session.clone(),
                Rc::clone(&tab.resize_cache),
                tab.profile.clone(),
                tab.title.clone(),
                tab.session.state(),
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

        // The tab strip and toolbar are chrome for the active terminal panel,
        // not part of the terminal grid. Each tab owns its session and snapshot.
        let tab_scroll = self.tab_scroll.clone();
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
                tab_item(
                    ("terminal-tab", index),
                    selected,
                    to_hsla(ui.session_tab_active_bg),
                    to_hsla(ui.tab_bar_bg),
                )
                .w(px(160.0))
                .flex_shrink_0()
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
                        i18n("Close terminal tab").to_owned(),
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
                )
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

        let (active_title, location, active_state) = active_data.as_ref().map_or_else(
            || ("No terminal".to_owned(), "Local", SessionState::Disconnected),
            |data| {
                (
                    data.4.clone(),
                    terminal_location(data.3.transport),
                    data.5,
                )
            },
        );
        let breadcrumb = div()
            .flex_1()
            .min_w_0()
            .h(px(26.0))
            .px(px(10.0))
            .bg(to_hsla(ui.terminal_breadcrumb_bg))
            .border_1()
            .border_color(to_hsla(ui.terminal_breadcrumb_line))
            .overflow_hidden()
            .flex()
            .items_center()
            .gap(px(6.0))
            .child(
                div()
                    .text_size(ui_text_size(11.5))
                    .text_color(to_hsla(ui.muted))
                    .child("Shell sessions"),
            )
            .child(tinted_icon(
                IconName::ChevronRight,
                12.5,
                to_hsla(ui.muted),
            ))
            .child(
                div()
                    .text_size(ui_text_size(11.5))
                    .text_color(to_hsla(ui.muted))
                    .child(location.to_owned()),
            )
            .child(tinted_icon(
                IconName::ChevronRight,
                12.5,
                to_hsla(ui.muted),
            ))
            .child(
                div()
                    .text_size(ui_text_size(12.0))
                    .text_color(to_hsla(ui.terminal_breadcrumb_ink))
                    .child(active_title),
            )
            .child(
                div()
                    .w(px(6.0))
                    .h(px(6.0))
                    .rounded(px(3.0))
                    .bg(to_hsla(session_dot_color(active_state, ui))),
            );

        // These controls are deliberately visual only for now. Tab creation,
        // activation and closing are the interactive terminal-chrome actions.
        let toolbar = div()
            .id("terminal-toolbar")
            .h(px(metrics.terminal_toolbar_height))
            .w_full()
            .flex_shrink_0()
            .bg(to_hsla(ui.terminal_toolbar_bg))
            .border_b_1()
            .border_color(to_hsla(ui.line))
            .px(px(8.0))
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(
                div()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(px(2.0))
                    .child(toolbar_button(
                        "tb-fullscreen",
                        IconName::Fullscreen,
                        "Maximize terminal panel",
                        ui,
                    ))
                    .child(toolbar_button(
                        "tb-find",
                        IconName::Search,
                        "Find in terminal",
                        ui,
                    ))
                    .child(
                        div()
                            .mx(px(3.0))
                            .w(px(1.0))
                            .h(px(15.0))
                            .bg(to_hsla(ui.line)),
                    )
                    .child(toolbar_button(
                        "tb-copy",
                        IconName::Copy,
                        "Copy terminal",
                        ui,
                    ))
                    .child(toolbar_button(
                        "tb-refresh",
                        IconName::Refresh,
                        "Refresh terminal",
                        ui,
                    )),
            )
            .child(breadcrumb)
            .child(
                div()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(px(2.0))
                    .child(toolbar_button(
                        "tb-star",
                        IconName::Star,
                        "Add this session to favorites",
                        ui,
                    ))
                    .child(toolbar_button(
                        "tb-more",
                        IconName::Kebab,
                        "Pane menu",
                        ui,
                    )),
            );

        let body: gpui::AnyElement = if let Some((snapshot, session, resize_cache, ..)) =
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
            let bold_terminal_font = gpui::Font {
                weight: FontWeight::BOLD,
                ..terminal_font.clone()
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
                    |this, _: &MouseDownEvent, window, cx| {
                        window.focus(&this.focus_handle, cx);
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
            let mut viewport = div()
                .id("terminal-viewport")
                .absolute()
                .left(px(TERMINAL_CONTENT_LEFT_PADDING))
                .top(px(TERMINAL_VIEWPORT_PADDING_Y))
                .right(px(TERMINAL_VIEWPORT_PADDING_RIGHT))
                .bottom(px(TERMINAL_VIEWPORT_PADDING_Y))
                .overflow_hidden()
                .bg(background);
            let cursor = snapshot.cursor;
            // Focused cursor is painted in the grid itself so text under it is
            // inverted; an unfocused terminal keeps the hollow cell outline.
            let grid_cursor = (focused && cursor.visible).then(|| TerminalCursorPaint {
                row: usize::from(cursor.row),
                col: usize::from(cursor.col),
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
            div()
                .id("terminal-empty")
                .flex_1()
                .min_w_0()
                .min_h_0()
                .w_full()
                .bg(background)
                .into_any_element()
        };

        let scroll_drag_listener = Self::scroll_drag_listener(cx.entity());
        div()
            .id("terminal-panel")
            .flex_1()
            .min_w_0()
            .min_h_0()
            .h_full()
            .overflow_hidden()
            .flex()
            .flex_col()
            .bg(background)
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                this.handle_key(event, cx);
            }))
            .child(scroll_drag_listener)
            .child(tab_strip)
            .child(toolbar)
            .child(body)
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
