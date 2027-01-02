//! Unified terminal sessions backed by `alacritty_terminal`.
//!
//! The crate contains only transport-independent core logic:
//! - [`model`]: connection profiles for all transports;
//! - [`engine`]: Alacritty parsing and immutable snapshots;
//! - [`session`] / [`transport`]: background I/O and shared session state.
//!
//! GPUI rendering and input handling live in `term-app`.

pub mod engine;
pub mod history;
pub mod highlight;
pub mod model;
pub mod mouse;
pub mod session;
pub mod transport;

pub use engine::{
    SharedTerm, TerminalCell, TerminalCursor, TerminalEngine, TerminalGridSize,
    TerminalSelectionPoint, TerminalSelectionRange, TerminalRow, TerminalSnapshot, TerminalSpan,
};
pub use history::{CommandHistory, HISTORY_SUGGESTION_LIMIT, HistorySuggestion};
pub use model::{
    ConnectionProfile, JumpHostSettings, ProxyKind, ProxySettings, SerialDataBits,
    SerialFlowControl, SerialParity, SerialSettings, SerialStopBits, SshAuthMethod, TransportKind,
};
pub use mouse::{
    TerminalMouseButton, TerminalMouseEvent, TerminalMouseEventKind, TerminalMouseMode,
};
pub use session::{
    AuthPrompt, AuthPromptKind, SessionEvent, SessionState, TerminalSession,
};
