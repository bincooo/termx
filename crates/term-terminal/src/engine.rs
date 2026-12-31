//! A small, transport-independent Alacritty terminal engine.
//!
//! The engine owns the VT parser and the Alacritty grid.  Transports only feed
//! bytes into [`TerminalEngine::feed`]; the GPUI view only reads immutable
//! snapshots.  This keeps protocol handling out of the renderer.

use std::{collections::BTreeSet, sync::Arc};

use alacritty_terminal::{
    Term,
    event::{Event, EventListener, WindowSize},
    grid::{Dimensions, Scroll},
    index::{Column, Line, Point},
    sync::FairMutex,
    term::{Config, Osc52, cell::Flags},
    vte::ansi::{ClearMode, Color, CursorShape, Handler, NamedColor, Processor},
};
use async_channel::{Receiver, Sender};
use term_theme::{ColorRgba, TerminalScheme};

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
    pub size: TerminalGridSize,
    pub rows: Arc<[TerminalRow]>,
    pub cursor: TerminalCursor,
    pub title: Arc<str>,
    pub default_fg: ColorRgba,
    pub default_bg: ColorRgba,
    pub history_size: usize,
    pub display_offset: usize,
}

/// VT observer used only for line-number lifecycle events. All other handler
/// methods intentionally use vte's no-op defaults; the real parser still owns
/// the terminal grid.
#[derive(Default)]
struct NumberingObserver {
    reset_pending: bool,
}

impl NumberingObserver {
    fn take_reset(&mut self) -> bool {
        std::mem::take(&mut self.reset_pending)
    }
}

impl Handler for NumberingObserver {
    fn clear_screen(&mut self, mode: ClearMode) {
        // `Saved` only discards scrollback and partial erase modes do not
        // clear the visible screen; neither should restart visible numbering.
        if matches!(mode, ClearMode::All) {
            self.reset_pending = true;
        }
    }

    fn reset_state(&mut self) {
        self.reset_pending = true;
    }
}

/// Parser and grid owner used by a session worker thread.
pub struct TerminalEngine {
    term: SharedTerm,
    events_rx: Receiver<Event>,
    parser: Processor,
    size: TerminalGridSize,
    scheme: TerminalScheme,
    revision: u64,
    title: Arc<str>,
    /// A second, side-effect-free parser observes full-screen clears. Its
    /// parser state must persist across reads just like the real parser's.
    numbering_parser: Processor,
    numbering_observer: NumberingObserver,
    /// Grid-relative absolute positions at which numbering starts over.
    numbering_resets: BTreeSet<usize>,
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
            title: Arc::from("shell"),
            numbering_parser: Processor::new(),
            numbering_observer: NumberingObserver::default(),
            numbering_resets: BTreeSet::new(),
        })
    }

    pub fn with_scheme(mut self, scheme: TerminalScheme) -> Self {
        self.scheme = scheme;
        self
    }

    pub fn set_scheme(&mut self, scheme: TerminalScheme) {
        self.scheme = scheme;
    }

    #[must_use]
    pub fn term_handle(&self) -> SharedTerm {
        Arc::clone(&self.term)
    }

    /// Parse a chunk of bytes and return replies requested by the terminal
    /// application (for example a cursor-position report).
    pub fn feed(&mut self, bytes: &[u8]) -> Vec<u8> {
        let mut replies = Vec::new();
        for chunk in bytes.chunks(16 * 1024) {
            // Both parsers receive exactly the same bytes. The observer has no
            // terminal side effects, but retains partial escape sequences across
            // transport reads.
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

    /// Clear the visible terminal locally and restart logical line numbering.
    /// This uses the normal VT path so the grid and numbering observer stay in
    /// sync, including when the clear arrives in separate transport reads.
    pub fn clear_screen(&mut self) {
        let _ = self.feed(b"\x1b[H\x1b[2J");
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

    /// Capture the visible grid, including Alacritty's scrollback offset.
    pub fn snapshot(&mut self) -> Arc<TerminalSnapshot> {
        self.revision = self.revision.wrapping_add(1);
        let scheme = self.scheme.clone();
        let palette = scheme.palette_256();
        let (rows, cursor, default_fg, default_bg, history_size, display_offset) = {
            let term = self.term.lock();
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

            for viewport_row in 0..usize::from(self.size.rows) {
                let line = viewport_row as i32 - offset as i32;
                let mut text = String::new();
                let mut spans: Vec<TerminalSpan> = Vec::new();
                let mut cells = Vec::with_capacity(usize::from(self.size.cols));

                for col in 0..usize::from(self.size.cols) {
                    let cell = &grid[Point::new(Line(line), Column(col))];
                    let spacer = cell.flags.intersects(
                        Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER,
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

                    let mut fg = resolve_color(cell.fg, &scheme, &palette);
                    if cell.flags.contains(Flags::BOLD) {
                        if let Color::Named(name) = cell.fg
                            && (name as usize) < 8
                        {
                            fg = resolve_color(Color::Indexed((name as u8) + 8), &scheme, &palette);
                        }
                    }
                    let mut bg = (cell.bg != Color::Named(NamedColor::Background))
                        .then(|| resolve_color(cell.bg, &scheme, &palette));
                    if cell.flags.contains(Flags::INVERSE) {
                        let old_fg = fg;
                        fg = bg.unwrap_or_else(|| {
                            resolve_color(Color::Named(NamedColor::Background), &scheme, &palette)
                        });
                        bg = Some(old_fg);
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
            )
        };

        Arc::new(TerminalSnapshot {
            revision: self.revision,
            size: self.size,
            rows: Arc::from(rows),
            cursor,
            title: self.title.clone(),
            default_fg,
            default_bg,
            history_size,
            display_offset,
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
}
