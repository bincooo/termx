//! A small, transport-independent Alacritty terminal engine.
//!
//! The engine owns the VT parser and the Alacritty grid.  Transports only feed
//! bytes into [`TerminalEngine::feed`]; the GPUI view only reads immutable
//! snapshots.  This keeps protocol handling out of the renderer.

use std::{cell::Cell, collections::BTreeSet, sync::Arc};

use alacritty_terminal::{
    Term,
    event::{Event, EventListener, WindowSize},
    grid::{Dimensions, Scroll},
    index::{Column, Line, Point},
    sync::FairMutex,
    term::{Config, Osc52, TermMode, cell::Flags},
    vte::ansi::{
        ClearMode, Color, CursorShape, Handler, NamedColor, NamedPrivateMode, PrivateMode,
        Processor,
    },
};
use async_channel::{Receiver, Sender};
use term_theme::{ColorRgba, TerminalScheme, ThemeMode};

use crate::mouse::{
    TerminalMouseEvent, TerminalMouseEventKind, TerminalMouseMode,
    encode_mouse_event as encode_mouse_report,
};

const MAX_EVENTS: usize = 256;
const MAX_REPLIES: usize = 256 * 1024;

/// Send-safe Alacritty event sink.  Events which would require access to the
/// UI clipboard are intentionally ignored; terminal output remains bounded.
#[derive(Clone)]
pub struct EventProxy(Sender<Event>);

impl EventListener for EventProxy {
    fn send_event(&self, event: Event) {
        let _ = self.0.try_send(event);
    }
}

pub fn event_channel() -> (EventProxy, Receiver<Event>) {
    let (sender, receiver) = async_channel::bounded(MAX_EVENTS);
    (EventProxy(sender), receiver)
}

/// Shared, read-only access to the live Alacritty grid.
pub type SharedTerm = Arc<FairMutex<Term<EventProxy>>>;

/// Terminal dimensions in cells and, optionally, pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TerminalGridSize {
    pub cols: u16,
    pub rows: u16,
    pub cell_width_px: u16,
    pub cell_height_px: u16,
}

impl Default for TerminalGridSize {
    fn default() -> Self {
        Self {
            cols: 100,
            rows: 30,
            cell_width_px: 8,
            cell_height_px: 18,
        }
    }
}

struct GridSize(TerminalGridSize);

impl Dimensions for GridSize {
    fn total_lines(&self) -> usize {
        self.screen_lines()
    }

    fn screen_lines(&self) -> usize {
        usize::from(self.0.rows)
    }

    fn columns(&self) -> usize {
        usize::from(self.0.cols)
    }
}

/// One contiguous run of cells with the same paint attributes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TerminalSpan {
    pub text: String,
    pub fg: ColorRgba,
    pub bg: Option<ColorRgba>,
    pub bold: bool,
}

/// One terminal cell, including cells occupied only by a wide-glyph spacer.
/// The renderer uses the column and width to keep text, backgrounds and
/// procedural glyphs on the same grid.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TerminalCell {
    pub column: u16,
    pub text: String,
    pub fg: ColorRgba,
    pub bg: Option<ColorRgba>,
    pub bold: bool,
    /// Number of terminal columns occupied by the lead cell (1 or 2).
    pub width: u8,
    /// True for wide-character spacer cells, which have no foreground glyph.
    pub spacer: bool,
}

/// An immutable row in the visible terminal viewport.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TerminalRow {
    pub text: String,
    pub spans: Vec<TerminalSpan>,
    /// Cell-accurate rendering data, including wide-character spacer columns.
    pub cells: Vec<TerminalCell>,
    /// Logical line number, or `None` for a wrapped continuation row.
    pub line_number: Option<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TerminalCursor {
    pub row: u16,
    pub col: u16,
    pub visible: bool,
}

/// Immutable frame consumed by GPUI.  Cloning this value is cheap; row and
/// span storage is owned by the snapshot rather than by the live grid.
#[derive(Clone, Debug)]
pub struct TerminalSnapshot {
    pub revision: u64,
    /// Incremented when grid contents or geometry change, but not when the
    /// user only scrolls the viewport.
    pub buffer_revision: u64,
    pub size: TerminalGridSize,
    pub rows: Arc<[TerminalRow]>,
    pub cursor: TerminalCursor,
    pub title: Arc<str>,
    pub default_fg: ColorRgba,
    pub default_bg: ColorRgba,
    pub history_size: usize,
    pub display_offset: usize,
    /// Mouse tracking requested by the running terminal application. This is
    /// copied into each snapshot so the UI can choose reporting without
    /// locking the live grid.
    pub mouse_mode: TerminalMouseMode,
}

impl TerminalSnapshot {
    /// Map a rendered viewport row to its absolute buffer row. Scrolling
    /// changes only `display_offset`; it does not change the buffer revision.
    pub fn buffer_row(&self, viewport_row: usize) -> Option<usize> {
        self.history_size
            .checked_sub(self.display_offset)?
            .checked_add(viewport_row)
    }
}

/// A cell in the terminal buffer, addressed from the oldest scrollback row.
/// Unlike a viewport row, this remains stable while the user scrolls. The
/// coordinates are valid for one `buffer_revision`; content changes invalidate
/// them because history can grow, truncate, or reflow.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TerminalSelectionPoint {
    pub row: usize,
    pub column: usize,
}

/// Inclusive anchor/head endpoints in buffer coordinates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TerminalSelectionRange {
    pub anchor: TerminalSelectionPoint,
    pub head: TerminalSelectionPoint,
}

impl TerminalSelectionRange {
    pub fn is_empty(&self) -> bool {
        self.anchor == self.head
    }

    pub fn normalized(&self) -> (TerminalSelectionPoint, TerminalSelectionPoint) {
        if (self.anchor.row, self.anchor.column) <= (self.head.row, self.head.column) {
            (self.anchor, self.head)
        } else {
            (self.head, self.anchor)
        }
    }

    /// Return the inclusive columns covered on one absolute buffer row.
    pub fn row_range(&self, row: usize, columns: usize) -> Option<(usize, usize)> {
        if self.is_empty() || columns == 0 {
            return None;
        }
        let (start, end) = self.normalized();
        if row < start.row || row > end.row {
            return None;
        }
        let last_column = columns - 1;
        let first = if row == start.row { start.column } else { 0 };
        let last = if row == end.row { end.column } else { last_column };
        let first = first.min(last_column);
        let last = last.min(last_column);
        (first <= last).then_some((first, last))
    }
}

/// VT observer used only for line-number lifecycle events. All other handler
/// methods intentionally use vte's no-op defaults; the real parser still owns
/// the terminal grid.
#[derive(Default)]
struct NumberingObserver {
    reset_pending: bool,
    /// Set for Ctrl+L/readline so the next ED 2 does not restart logical
    /// line numbering. It is consumed by that clear.
    preserve_next_clear: bool,
    alternate_screen: bool,
}

impl NumberingObserver {
    fn take_reset(&mut self) -> bool {
        std::mem::take(&mut self.reset_pending)
    }
}

impl Handler for NumberingObserver {
    fn clear_screen(&mut self, mode: ClearMode) {
        if !matches!(mode, ClearMode::All) {
            return;
        }

        // A preserved clear still reaches Alacritty through the real parser,
        // but must not add an anchor to the primary screen's numbering.
        if std::mem::take(&mut self.preserve_next_clear) {
            return;
        }

        // The alternate screen has an independent grid, so its clears must not
        // create a reset anchor in the primary screen's history.
        if !self.alternate_screen {
            self.reset_pending = true;
        }
    }

    fn input(&mut self, _c: char) {
        // Do not let an unused one-shot protection leak into a later clear
        // after unrelated printable output.
        self.preserve_next_clear = false;
    }

    fn set_private_mode(&mut self, mode: PrivateMode) {
        if matches!(
            mode,
            PrivateMode::Named(NamedPrivateMode::SwapScreenAndSetRestoreCursor)
        ) {
            self.alternate_screen = true;
            self.preserve_next_clear = false;
        }
    }

    fn unset_private_mode(&mut self, mode: PrivateMode) {
        if matches!(
            mode,
            PrivateMode::Named(NamedPrivateMode::SwapScreenAndSetRestoreCursor)
        ) {
            self.alternate_screen = false;
            self.preserve_next_clear = false;
        }
    }

    fn reset_state(&mut self) {
        // Alacritty's reset leaves the alternate screen and resets both grids.
        self.alternate_screen = false;
        self.preserve_next_clear = false;
        self.reset_pending = true;
    }
}

/// Parser and grid owner used by a session worker thread.
/// Per-viewport-row keyword-match cache entry (see
/// [`apply_keyword_highlight`]). Keyed by exact row signature, so there
/// are no hash collisions and the cache stays bounded by viewport size.
#[derive(Clone)]
struct KeywordRowCache {
    text: String,
    eligible: Vec<bool>,
    widths: Vec<u8>,
    spacers: Vec<bool>,
    matches: Vec<crate::highlight::KeywordMatch>,
}

pub struct TerminalEngine {
    term: SharedTerm,
    events_rx: Receiver<Event>,
    parser: Processor,
    size: TerminalGridSize,
    scheme: TerminalScheme,
    revision: u64,
    buffer_revision: u64,
    title: Arc<str>,
    /// A second, side-effect-free parser observes full-screen clears and
    /// alternate-screen transitions. Its parser state must persist across reads
    /// just like the real parser's.
    numbering_parser: Processor,
    numbering_observer: NumberingObserver,
    /// Grid-relative absolute positions at which numbering starts over.
    numbering_resets: BTreeSet<usize>,
    /// Keyword highlighting (gpui port): on by default, colours from
    /// `keyword_mode`. Applied to snapshots only, never to the grid.
    keyword_highlight: bool,
    keyword_mode: ThemeMode,
    keyword_cache: Vec<Option<KeywordRowCache>>,
}

impl TerminalEngine {
    pub fn new(size: TerminalGridSize, max_scrollback: usize) -> anyhow::Result<Self> {
        validate_size(size)?;
        let config = Config {
            scrolling_history: max_scrollback.min(200_000),
            kitty_keyboard: true,
            osc52: Osc52::OnlyCopy,
            ..Config::default()
        };
        let (event_proxy, events_rx) = event_channel();
        let term = Arc::new(FairMutex::new(Term::new(
            config,
            &GridSize(size),
            event_proxy,
        )));
        Ok(Self {
            term,
            events_rx,
            parser: Processor::new(),
            size,
            scheme: TerminalScheme::dark(),
            revision: 0,
            buffer_revision: 0,
            title: Arc::from("shell"),
            numbering_parser: Processor::new(),
            numbering_observer: NumberingObserver::default(),
            numbering_resets: BTreeSet::new(),
            keyword_highlight: true,
            keyword_mode: ThemeMode::Dark,
            keyword_cache: Vec::new(),
        })
    }

    pub fn with_scheme(mut self, scheme: TerminalScheme) -> Self {
        self.scheme = scheme;
        self
    }

    pub fn set_scheme(&mut self, scheme: TerminalScheme) {
        self.scheme = scheme;
    }

    /// Enable/disable keyword highlighting and choose its colour table
    /// (the active theme mode). Cached row matches are dropped because
    /// eligibility does not depend on the mode, but colours are applied
    /// afresh from the mode on every snapshot anyway; clearing keeps the
    /// toggle itself cheap to reason about.
    pub fn set_keyword_highlight(&mut self, enabled: bool, mode: ThemeMode) {
        if self.keyword_highlight != enabled || self.keyword_mode != mode {
            self.keyword_highlight = enabled;
            self.keyword_mode = mode;
            self.keyword_cache.clear();
        }
    }

    #[must_use]
    pub fn term_handle(&self) -> SharedTerm {
        Arc::clone(&self.term)
    }

    /// Parse a chunk of bytes and return replies requested by the terminal
    /// application (for example a cursor-position report).
    pub fn feed(&mut self, bytes: &[u8]) -> Vec<u8> {
        if !bytes.is_empty() {
            self.buffer_revision = self.buffer_revision.wrapping_add(1);
        }
        let mut replies = Vec::new();
        for chunk in bytes.chunks(16 * 1024) {
            // Both parsers receive exactly the same bytes. The observer has no
            // terminal side effects, but retains partial escape sequences and
            // screen-mode state across transport reads. In particular, its
            // alternate-screen flag is evaluated when each clear is parsed,
            // before the real parser may have switched back to the primary grid.
            self.numbering_parser
                .advance(&mut self.numbering_observer, chunk);
            {
                let mut term = self.term.lock();
                self.parser.advance(&mut *term, chunk);
            }
            if self.numbering_observer.take_reset() {
                self.record_numbering_reset();
            }
            self.drain_events(&mut replies);
        }
        replies
    }

    /// Arm the one-shot exemption used by Ctrl+L/readline. The next ED 2 is
    /// still parsed by Alacritty, but does not create a numbering reset.
    pub(crate) fn preserve_numbering_for_next_clear(&mut self) {
        self.numbering_observer.preserve_next_clear = true;
    }

    /// Clear only the local scrollback, leaving the visible grid unchanged.
    /// ED 3 discards saved history without sending a keystroke to the shell.
    pub fn clear_history(&mut self) {
        self.numbering_observer.preserve_next_clear = false;
        let _ = self.feed(b"\x1b[3J");
    }

    fn record_numbering_reset(&mut self) {
        let term = self.term.lock();
        let history_size = term.grid().history_size();
        let display_offset = term.grid().display_offset();
        // `history_size + line` is stable while lines move through scrollback.
        // Start at the currently displayed top row after a full clear.
        let displayed_top = history_size.saturating_sub(display_offset);
        self.numbering_resets.insert(displayed_top);
    }

    fn drain_events(&mut self, replies: &mut Vec<u8>) {
        while let Ok(event) = self.events_rx.try_recv() {
            match event {
                Event::Title(title) => self.title = Arc::from(title.as_str()),
                Event::ResetTitle => self.title = Arc::from("shell"),
                Event::PtyWrite(text) => {
                    if replies.len().saturating_add(text.len()) <= MAX_REPLIES {
                        replies.extend_from_slice(text.as_bytes());
                    }
                }
                Event::TextAreaSizeRequest(format) => {
                    let response = format(WindowSize {
                        num_lines: self.size.rows,
                        num_cols: self.size.cols,
                        cell_width: self.size.cell_width_px,
                        cell_height: self.size.cell_height_px,
                    });
                    if replies.len().saturating_add(response.len()) <= MAX_REPLIES {
                        replies.extend_from_slice(response.as_bytes());
                    }
                }
                // Clipboard, bell, color and focus events do not affect the
                // unified text view.  They are deliberately drained so the
                // bounded Alacritty event queue cannot fill up.
                _ => {}
            }
        }
    }

    pub fn resize(&mut self, size: TerminalGridSize) -> anyhow::Result<()> {
        validate_size(size)?;
        self.term.lock().resize(GridSize(size));
        self.size = size;
        self.buffer_revision = self.buffer_revision.wrapping_add(1);
        // Reflow rewraps logical lines and shifts absolute grid indices, so a
        // reset recorded before the resize no longer points at its original
        // row and could restart numbering mid-screen. Re-anchor the restart
        // to the new displayed top, keeping the screen numbered from 1.
        // Sessions that never cleared keep their continuous numbering.
        if !self.numbering_resets.is_empty() {
            self.numbering_resets.clear();
            self.record_numbering_reset();
        }
        Ok(())
    }

    /// Scroll through the terminal's scrollback. Positive values move towards
    /// older output, matching Alacritty's `grid::Scroll::Delta` convention.
    pub fn scroll(&mut self, lines: i32) {
        if lines == 0 {
            return;
        }
        self.term.lock().scroll_display(Scroll::Delta(lines));
    }

    /// Show the newest output and reset the scrollbar to the bottom.
    pub fn scroll_to_bottom(&mut self) {
        self.term.lock().scroll_display(Scroll::Bottom);
    }

    /// Extract an inclusive selection from the live grid on the session
    /// worker. Absolute rows are validated against the same buffer revision
    /// captured by the UI, so a stale request cannot copy a different range.
    /// Wrapped physical rows are joined; other rows are separated by `\n`.
    pub fn selection_text(
        &self,
        selection: TerminalSelectionRange,
        buffer_revision: u64,
    ) -> Option<String> {
        if selection.is_empty() || buffer_revision != self.buffer_revision {
            return None;
        }

        let term = self.term.lock();
        let grid = term.grid();
        let history = grid.history_size();
        let columns = usize::from(self.size.cols);
        let total_rows = history.checked_add(usize::from(self.size.rows))?;
        let (start, end) = selection.normalized();
        if columns == 0
            || start.row >= total_rows
            || end.row >= total_rows
            || start.column >= columns
            || end.column >= columns
        {
            return None;
        }

        let mut output = String::new();
        let mut previous_wrapped = false;
        for absolute_row in start.row..=end.row {
            let line = absolute_row as i32 - history as i32;
            let Some((first, last)) = selection.row_range(absolute_row, columns) else {
                return None;
            };
            let mut selected = vec![false; columns];
            for column in first..=last {
                selected[column] = true;
            }

            // A wide glyph occupies two cells. If either half was picked,
            // include the complete glyph rather than copying a broken char.
            for column in 0..columns {
                if !selected[column] {
                    continue;
                }
                let cell = &grid[Point::new(Line(line), Column(column))];
                if cell.flags.contains(Flags::WIDE_CHAR) && column + 1 < columns {
                    selected[column + 1] = true;
                }
                if cell.flags.intersects(
                    Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER,
                ) && column > 0
                {
                    selected[column - 1] = true;
                }
            }

            let mut line_text = String::new();
            for column in 0..columns {
                if !selected[column] {
                    continue;
                }
                let cell = &grid[Point::new(Line(line), Column(column))];
                if cell.flags.intersects(
                    Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER,
                ) {
                    continue;
                }
                if cell.flags.contains(Flags::HIDDEN) {
                    line_text.push(' ');
                    continue;
                }
                line_text.push(if cell.c == '\0' { ' ' } else { cell.c });
                if let Some(extra) = cell.zerowidth() {
                    line_text.extend(extra);
                }
            }

            let wrapped = grid[Point::new(Line(line), grid.last_column())]
                .flags
                .contains(Flags::WRAPLINE);
            if absolute_row > start.row && !previous_wrapped {
                output.push('\n');
            }
            if !wrapped {
                let trimmed = line_text.trim_end_matches(' ');
                output.push_str(trimmed);
            } else {
                output.push_str(&line_text);
            }
            previous_wrapped = wrapped;
        }

        (!output.is_empty()).then_some(output)
    }

    /// Encode a mouse event using the mode currently owned by the parser.
    /// Coordinates are viewport-relative; the engine clamps them to the grid
    /// so a drag which leaves the window still has a valid report position.
    pub fn encode_mouse_event(&self, mut event: TerminalMouseEvent) -> Option<Vec<u8>> {
        event.row = event.row.min(usize::from(self.size.rows.saturating_sub(1)));
        event.column = event
            .column
            .min(usize::from(self.size.cols.saturating_sub(1)));
        let term = self.term.lock();
        if event.kind != TerminalMouseEventKind::Release
            && term.grid().display_offset() > 0
        {
            return None;
        }
        encode_mouse_report(*term.mode(), event)
    }

    /// Capture the visible grid, including Alacritty's scrollback offset.
    pub fn snapshot(&mut self) -> Arc<TerminalSnapshot> {
        self.revision = self.revision.wrapping_add(1);
        let scheme = self.scheme.clone();
        let palette = scheme.palette_256();
        let (
            mut rows,
            cursor,
            default_fg,
            default_bg,
            history_size,
            display_offset,
            mouse_mode,
            eligibilities,
        ) = {
            let term = self.term.lock();
            let mode = term.mode();
            let mouse_mode = TerminalMouseMode {
                click: mode.contains(TermMode::MOUSE_REPORT_CLICK),
                drag: mode.contains(TermMode::MOUSE_DRAG),
                motion: mode.contains(TermMode::MOUSE_MOTION),
            };
            let content = term.renderable_content();
            let grid = term.grid();
            let offset = content.display_offset;
            let history = grid.history_size();
            let line_numbers = {
                let topmost = grid.topmost_line().0;
                let bottommost = grid.bottommost_line().0;
                let last_column = grid.last_column();
                let mut numbers = vec![None; usize::from(self.size.rows)];
                let mut next_number = 1_usize;

                // Walk physical grid rows, not just the visible viewport. A
                // WRAPLINE flag belongs to the last cell of the row that wraps,
                // so the following physical row is a continuation.
                for line in (topmost..=bottommost).map(Line::from) {
                    let absolute_line = (line.0 + history as i32) as usize;
                    let reset = self.numbering_resets.contains(&absolute_line);
                    if reset {
                        next_number = 1;
                    }
                    let continuation = !reset
                        && line.0 > topmost
                        && grid[Point::new(Line(line.0 - 1), last_column)]
                            .flags
                            .contains(Flags::WRAPLINE);
                    let number = if continuation {
                        None
                    } else {
                        let number = next_number;
                        next_number = next_number.saturating_add(1);
                        Some(number)
                    };
                    let viewport_row = line.0 + offset as i32;
                    if viewport_row >= 0 && viewport_row < i32::from(self.size.rows) {
                        numbers[viewport_row as usize] = number;
                    }
                }
                numbers
            };
            let mut rows = Vec::with_capacity(usize::from(self.size.rows));
            let mut eligibilities: Vec<Vec<bool>> = Vec::with_capacity(usize::from(self.size.rows));

            for viewport_row in 0..usize::from(self.size.rows) {
                let line = viewport_row as i32 - offset as i32;
                let mut text = String::new();
                let mut spans: Vec<TerminalSpan> = Vec::new();
                let mut cells = Vec::with_capacity(usize::from(self.size.cols));
                let mut eligible_row: Vec<bool> = Vec::with_capacity(usize::from(self.size.cols));

                for col in 0..usize::from(self.size.cols) {
                    let cell = &grid[Point::new(Line(line), Column(col))];
                    let spacer = cell.flags.intersects(
                        Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER,
                    );
                    // Keyword highlighting may only recolour default-fg/
                    // default-bg cells (mirrors gpui's `default_colors`
                    // runs): explicit colours, inverse, dim and hidden
                    // cells shield their whole match from recolouring.
                    eligible_row.push(
                        cell.fg == Color::Named(NamedColor::Foreground)
                            && cell.bg == Color::Named(NamedColor::Background)
                            && !cell.flags.intersects(
                                Flags::INVERSE | Flags::DIM | Flags::HIDDEN,
                            ),
                    );

                    let mut cell_text = String::new();
                    if !spacer {
                        if cell.flags.contains(Flags::HIDDEN) {
                            cell_text.push(' ');
                        } else {
                            cell_text.push(if cell.c == '\0' { ' ' } else { cell.c });
                            if let Some(extra) = cell.zerowidth() {
                                cell_text.extend(extra);
                            }
                        }
                    }

                    // Bold affects glyph weight only (the renderer picks the
                    // bold font from the span/cell flag); the colour is never
                    // promoted to its bright variant. This matches the gpui
                    // branch's colour resolution and keeps the same program
                    // coloured identically over SSH and locally, even when a
                    // remote shell prompt bolds its green.
                    let mut fg = resolve_color(cell.fg, &scheme, &palette);
                    let mut bg = (cell.bg != Color::Named(NamedColor::Background))
                        .then(|| resolve_color(cell.bg, &scheme, &palette));
                    if cell.flags.contains(Flags::INVERSE) {
                        let old_fg = fg;
                        fg = bg.unwrap_or_else(|| {
                            resolve_color(Color::Named(NamedColor::Background), &scheme, &palette)
                        });
                        bg = Some(old_fg);
                    }
                    if cell.flags.contains(Flags::DIM) {
                        let under = bg.unwrap_or(scheme.background);
                        fg = dim_color(fg, under);
                    }
                    let bold = cell.flags.contains(Flags::BOLD);
                    let width = if cell.flags.contains(Flags::WIDE_CHAR) {
                        2
                    } else {
                        1
                    };
                    if !spacer {
                        push_span(&mut spans, &mut text, &cell_text, fg, bg, bold);
                    }
                    cells.push(TerminalCell {
                        column: col as u16,
                        text: cell_text,
                        fg,
                        bg,
                        bold,
                        width,
                        spacer,
                    });
                }
                eligibilities.push(eligible_row);
                rows.push(TerminalRow {
                    text,
                    spans,
                    cells,
                    line_number: line_numbers[viewport_row],
                });
            }

            let position = content.cursor.point;
            let row = position.line.0 + offset as i32;
            let visible = row >= 0
                && row < i32::from(self.size.rows)
                && content.cursor.shape != CursorShape::Hidden;
            let cursor = TerminalCursor {
                col: position.column.0.min(usize::from(self.size.cols - 1)) as u16,
                row: row.clamp(0, i32::from(self.size.rows - 1)) as u16,
                visible,
            };
            let default_fg = resolve_color(
                Color::Named(NamedColor::Foreground),
                &scheme,
                &palette,
            );
            let default_bg = resolve_color(
                Color::Named(NamedColor::Background),
                &scheme,
                &palette,
            );
            (
                rows,
                cursor,
                default_fg,
                default_bg,
                history,
                offset,
                mouse_mode,
                eligibilities,
            )
        };

        if self.keyword_highlight {
            if self.keyword_cache.len() != rows.len() {
                self.keyword_cache.resize_with(rows.len(), || None);
            }
            for (index, row) in rows.iter_mut().enumerate() {
                apply_keyword_highlight(
                    row,
                    &eligibilities[index],
                    &mut self.keyword_cache[index],
                    self.keyword_mode,
                );
            }
        }

        Arc::new(TerminalSnapshot {
            revision: self.revision,
            buffer_revision: self.buffer_revision,
            size: self.size,
            rows: Arc::from(rows),
            cursor,
            title: self.title.clone(),
            default_fg,
            default_bg,
            history_size,
            display_offset,
            mouse_mode,
        })
    }
}

fn validate_size(size: TerminalGridSize) -> anyhow::Result<()> {
    anyhow::ensure!(size.cols > 0 && size.rows > 0, "terminal dimensions must be non-zero");
    anyhow::ensure!(size.cols <= 1_000 && size.rows <= 1_000, "terminal dimensions are too large");
    Ok(())
}

fn resolve_color(color: Color, scheme: &TerminalScheme, palette: &[ColorRgba; 256]) -> ColorRgba {
    match color {
        Color::Spec(rgb) => ColorRgba {
            r: rgb.r,
            g: rgb.g,
            b: rgb.b,
            a: 255,
        },
        Color::Indexed(index) => palette[usize::from(index)],
        Color::Named(name) => {
            let index = name as usize;
            match name {
                NamedColor::Foreground
                | NamedColor::BrightForeground
                | NamedColor::DimForeground => scheme.foreground,
                NamedColor::Background => scheme.background,
                NamedColor::Cursor => scheme.cursor,
                _ if index < palette.len() => palette[index],
                _ => scheme.foreground,
            }
        }
    }
}

/// Opacity applied to SGR 2 (faint) text before the legibility rescue.
/// Ported from the gpui branch's `term-terminal/src/render/color.rs`
/// (`DIM_OPACITY` / `dim_fg`), adapted from gpui `Hsla` to `ColorRgba`.
const DIM_OPACITY: f32 = 0.66;
/// WCAG AA text floor used to walk faint ink back toward its undimmed contrast.
const TEXT_FLOOR: f32 = 4.5;

fn pack_rgb(c: ColorRgba) -> u32 {
    (u32::from(c.r) << 16) | (u32::from(c.g) << 8) | u32::from(c.b)
}

fn unpack_rgb(n: u32, a: u8) -> ColorRgba {
    ColorRgba {
        r: (n >> 16) as u8,
        g: (n >> 8) as u8,
        b: n as u8,
        a,
    }
}

fn mix_rgb(a: u32, b: u32, t: f32) -> u32 {
    let (ar, ag, ab) = (a >> 16 & 0xff, a >> 8 & 0xff, a & 0xff);
    let (br, bgc, bb) = (b >> 16 & 0xff, b >> 8 & 0xff, b & 0xff);
    let ch = |x: u32, y: u32| (x as f32 + (y as f32 - x as f32) * t).round() as u32;
    (ch(ar, br) << 16) | (ch(ag, bgc) << 8) | ch(ab, bb)
}

fn relative_luminance(c: u32) -> f32 {
    fn chan(v: u32) -> f32 {
        let s = v as f32 / 255.0;
        if s <= 0.03928 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    }
    0.2126 * chan(c >> 16 & 0xff) + 0.7152 * chan(c >> 8 & 0xff) + 0.0722 * chan(c & 0xff)
}

fn contrast_ratio(a: u32, b: u32) -> f32 {
    let (l1, l2) = (relative_luminance(a), relative_luminance(b));
    let (hi, lo) = if l1 >= l2 { (l1, l2) } else { (l2, l1) };
    (hi + 0.05) / (lo + 0.05)
}

fn is_dark(bg: u32) -> bool {
    relative_luminance(bg) < 0.5
}

fn bisect_contrast(from: u32, toward: u32, against: u32, target: f32) -> u32 {
    const STEPS: u32 = 12;
    let rising = contrast_ratio(toward, against) > contrast_ratio(from, against);
    if rising && contrast_ratio(toward, against) <= target {
        return toward;
    }
    if !rising && contrast_ratio(toward, against) >= target {
        return toward;
    }
    let (mut lo, mut hi) = (0.0f32, 1.0f32);
    for _ in 0..STEPS {
        let m = 0.5 * (lo + hi);
        let reached = if rising {
            contrast_ratio(mix_rgb(from, toward, m), against) >= target
        } else {
            contrast_ratio(mix_rgb(from, toward, m), against) <= target
        };
        if reached {
            hi = m;
        } else {
            lo = m;
        }
    }
    mix_rgb(from, toward, hi)
}

/// The opaque ink faint text is painted in on a light cell when the plain fade
/// would drop under the text floor; `None` when the fade already reads.
fn legible_dim(ink: u32, bg: u32, opacity: f32) -> Option<u32> {
    if is_dark(bg) {
        return None;
    }
    let faded = mix_rgb(bg, ink, opacity);
    let floor = TEXT_FLOOR.min(contrast_ratio(ink, bg));
    if contrast_ratio(faded, bg) >= floor {
        return None;
    }
    Some(bisect_contrast(faded, ink, bg, floor))
}

/// SGR 2's colour: the ink at `DIM_OPACITY` over its cell, or — on a light
/// cell where that fade would be illegible — the opaque ink the contrast
/// bisection solves for. Ported from the gpui branch's `dim_fg`, whose
/// translucent wash composites to exactly this opaque mix over the cell.
fn dim_color(fg: ColorRgba, under: ColorRgba) -> ColorRgba {
    // A faint run is one (ink, background) pair repeated across the row, and
    // the rescue is a contrast bisection — remember the last answer so a
    // screen of dim text costs one solve per colour change, not one per cell.
    thread_local! {
        static LAST_DIM: Cell<Option<(u32, u32, Option<u32>)>> = const { Cell::new(None) };
    }
    let (ink, bg) = (pack_rgb(fg), pack_rgb(under));
    let solved = LAST_DIM.with(|last| match last.get() {
        Some((i, b, s)) if i == ink && b == bg => s,
        _ => {
            let s = legible_dim(ink, bg, DIM_OPACITY);
            last.set(Some((ink, bg, s)));
            s
        }
    });
    let packed = solved.unwrap_or_else(|| mix_rgb(bg, ink, DIM_OPACITY));
    unpack_rgb(packed, fg.a)
}

#[allow(clippy::too_many_arguments)]
fn push_span(
    spans: &mut Vec<TerminalSpan>,
    row_text: &mut String,
    text: &str,
    fg: ColorRgba,
    bg: Option<ColorRgba>,
    bold: bool,
) {
    row_text.push_str(text);
    if let Some(previous) = spans.last_mut().filter(|previous| {
        previous.fg == fg && previous.bg == bg && previous.bold == bold
    }) {
        previous.text.push_str(text);
    } else {
        spans.push(TerminalSpan {
            text: text.to_owned(),
            fg,
            bg,
            bold,
        });
    }
}

/// Recolour default-coloured cells covered by keyword matches and
/// rebuild the row spans from the recoloured cells. Matches are cached
/// per viewport row by exact signature (text + eligibility + widths +
/// spacers), so unchanged rows cost one comparison per snapshot.
fn apply_keyword_highlight(
    row: &mut TerminalRow,
    eligible: &[bool],
    cache: &mut Option<KeywordRowCache>,
    mode: ThemeMode,
) {
    let widths: Vec<u8> = row.cells.iter().map(|cell| cell.width).collect();
    let spacers: Vec<bool> = row.cells.iter().map(|cell| cell.spacer).collect();
    let matches = match cache.as_ref().filter(|entry| {
        entry.text == row.text
            && entry.eligible.as_slice() == eligible
            && entry.widths == widths
            && entry.spacers == spacers
    }) {
        Some(entry) => entry.matches.clone(),
        None => {
            let found = crate::highlight::keyword_matches(&row.text, &row.cells, eligible);
            *cache = Some(KeywordRowCache {
                text: row.text.clone(),
                eligible: eligible.to_vec(),
                widths,
                spacers,
                matches: found.clone(),
            });
            found
        }
    };
    if matches.is_empty() {
        return;
    }
    for hit in &matches {
        let color = mode.keyword_color(hit.kind);
        for cell in row.cells.iter_mut() {
            if !cell.spacer && cell.column >= hit.start_col && cell.column < hit.end_col {
                cell.fg = color;
            }
        }
    }
    let mut spans = Vec::new();
    let mut text = String::new();
    for cell in &row.cells {
        if !cell.spacer {
            push_span(&mut spans, &mut text, &cell.text, cell.fg, cell.bg, cell.bold);
        }
    }
    row.spans = spans;
    row.text = text;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn engine() -> TerminalEngine {
        TerminalEngine::new(
            TerminalGridSize {
                cols: 40,
                rows: 6,
                ..TerminalGridSize::default()
            },
            100,
        )
        .unwrap()
    }

    #[test]
    fn feeds_text_and_ansi_through_one_snapshot() {
        let mut engine = engine();
        engine.feed(b"hello \x1b[31mred\x1b[0m");
        let snapshot = engine.snapshot();
        assert!(snapshot.rows[0].text.starts_with("hello red"));
        assert!(snapshot.rows[0].spans.iter().any(|span| span.text.as_str() == "red"));
    }

    #[test]
    fn keyword_highlight_recolors_default_cells_only() {
        let mut engine = engine();
        engine.feed(b"ERROR \x1b[31mERROR\x1b[0m warning");
        let snapshot = engine.snapshot();
        let row = &snapshot.rows[0];
        let fg_at = |col: u16| row.cells.iter().find(|cell| cell.column == col).unwrap().fg;
        // Plain ERROR/warning take the gpui keyword colours...
        assert_eq!(
            fg_at(0),
            ThemeMode::Dark.keyword_color(term_theme::KeywordKind::Error)
        );
        assert_eq!(
            fg_at(12),
            ThemeMode::Dark.keyword_color(term_theme::KeywordKind::Warning)
        );
        // ...while the explicit-red ERROR keeps its own colour.
        assert_ne!(
            fg_at(6),
            ThemeMode::Dark.keyword_color(term_theme::KeywordKind::Error)
        );
    }

    #[test]
    fn split_escape_sequences_are_parsed_incrementally() {
        let mut engine = engine();
        engine.feed(b"a\x1b[");
        engine.feed(b"32mb\x1b[0mc");
        let snapshot = engine.snapshot();
        assert!(snapshot.rows[0].text.starts_with("abc"));
    }

    #[test]
    fn resize_changes_the_visible_grid() {
        let mut engine = engine();
        engine
            .resize(TerminalGridSize {
                cols: 20,
                rows: 4,
                ..TerminalGridSize::default()
            })
            .unwrap();
        let snapshot = engine.snapshot();
        assert_eq!(snapshot.size.cols, 20);
        assert_eq!(snapshot.rows.len(), 4);
    }

    #[test]
    fn scroll_to_bottom_resets_display_offset() {
        let mut engine = engine();
        engine.feed(b"one\r\ntwo\r\nthree\r\nfour\r\nfive\r\nsix\r\nseven");
        engine.scroll(1);
        assert!(engine.snapshot().display_offset > 0);

        engine.scroll_to_bottom();
        assert_eq!(engine.snapshot().display_offset, 0);
    }

    #[test]
    fn wrapped_rows_do_not_consume_line_numbers() {
        let mut engine = TerminalEngine::new(
            TerminalGridSize {
                cols: 4,
                rows: 5,
                ..TerminalGridSize::default()
            },
            100,
        )
        .unwrap();
        engine.feed(b"abcdefghij");
        let snapshot = engine.snapshot();
        assert_eq!(snapshot.rows[0].line_number, Some(1));
        assert_eq!(snapshot.rows[1].line_number, None);
        assert_eq!(snapshot.rows[2].line_number, None);

        engine.feed(b"\r\nxy");
        let snapshot = engine.snapshot();
        assert_eq!(snapshot.rows[3].line_number, Some(2));
    }

    #[test]
    fn full_clear_resets_line_numbers_across_chunks() {
        let mut engine = engine();
        engine.feed(b"one\r\ntwo\r\nthree");
        engine.feed(b"\x1b[H\x1b[2");
        engine.feed(b"Jnew");
        let snapshot = engine.snapshot();
        assert_eq!(snapshot.rows[0].line_number, Some(1));
    }

    #[test]
    fn preserved_clear_keeps_line_numbers_across_chunks() {
        let mut engine = engine();
        engine.feed(b"one\r\ntwo\r\nthree");
        engine.preserve_numbering_for_next_clear();
        engine.feed(b"\x1b[H\x1b[2");
        engine.feed(b"Jnew");
        let snapshot = engine.snapshot();
        assert!(snapshot.rows[0].line_number.is_some_and(|number| number > 1));
        assert!(engine.numbering_resets.is_empty());
    }

    #[test]
    fn history_clear_preserves_visible_content() {
        let mut engine = engine();
        engine.feed(b"one\r\ntwo\r\nthree\r\nfour\r\nfive\r\nsix\r\nseven");
        let before = engine.snapshot();
        assert!(before.history_size > 0);

        engine.clear_history();
        let cleared = engine.snapshot();
        assert_eq!(cleared.history_size, 0);
        assert_eq!(cleared.display_offset, 0);
        for (before_row, cleared_row) in before.rows.iter().zip(cleared.rows.iter()) {
            assert_eq!(before_row.text.as_str(), cleared_row.text.as_str());
        }
    }

    #[test]
    fn alternate_screen_clear_does_not_reset_primary_line_numbers() {
        let mut engine = engine();
        engine.feed(b"one\r\ntwo\r\nthree\r\nfour\r\nfive\r\nsix\r\nseven");
        let before = engine.snapshot();

        // btop clears the alternate screen immediately before leaving it. Keep
        // the whole sequence in one read so reset anchoring sees the primary
        // grid after the mode transition, as it does with a coalesced PTY read.
        engine.feed(b"\x1b[?1049h\x1b[2J\x1b[?1049l");

        let after = engine.snapshot();
        assert_eq!(after.history_size, before.history_size);
        assert_eq!(after.rows[0].line_number, before.rows[0].line_number);
    }

    #[test]
    fn dim_text_stays_readable_on_dark_and_light_schemes() {
        for scheme in [TerminalScheme::dark(), TerminalScheme::light()] {
            let dim = dim_color(scheme.foreground, scheme.background);
            let ratio = contrast_ratio(pack_rgb(dim), pack_rgb(scheme.background));
            assert!(ratio >= 4.5, "dim contrast {ratio}");
            assert_ne!(dim, scheme.foreground);
        }
    }

    #[test]
    fn dim_color_matches_plain_fade_on_dark_cells() {
        let scheme = TerminalScheme::dark();
        let dim = dim_color(scheme.foreground, scheme.background);
        let expected = unpack_rgb(
            mix_rgb(
                pack_rgb(scheme.background),
                pack_rgb(scheme.foreground),
                DIM_OPACITY,
            ),
            scheme.foreground.a,
        );
        assert_eq!(dim, expected);
    }
}
