//! Thread-safe session handle shared by transports and GPUI views.

use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, RwLock};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::Result;
use async_channel::{Receiver, Sender, TryRecvError};
use term_theme::{TerminalScheme, ThemeMode};

use crate::engine::{TerminalEngine, TerminalGridSize, TerminalSelectionRange, TerminalSnapshot};
use crate::model::{ConnectionProfile, TransportKind};
use crate::mouse::TerminalMouseEvent;
use crate::transport::{self, Transport};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum SessionState {
    #[default]
    Connecting = 0,
    Online = 1,
    Disconnected = 2,
    ReadClosed = 3,
}

impl SessionState {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Connecting => "connecting",
            Self::Online => "online",
            Self::Disconnected => "disconnected",
            Self::ReadClosed => "read closed",
        }
    }

    fn from_u8(value: u8) -> Self {
        match value {
            0 => Self::Connecting,
            1 => Self::Online,
            3 => Self::ReadClosed,
            _ => Self::Disconnected,
        }
    }
}

/// Which kind of interactive ssh prompt was detected in the byte stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AuthPromptKind {
    /// Host-key confirmation (`Are you sure you want to continue connecting?`).
    HostKey,
    /// Password prompt (including keyboard-interactive password prompts).
    Password,
    /// Private-key passphrase prompt (`Enter passphrase for key ...`).
    Passphrase,
    /// A keyboard-interactive question from the server (OTP, 2FA, ...).
    /// The stream carries no structured name/instructions/echo flag like
    /// the protocol-level prompts on feature/gpui, so only the question
    /// text is available; it is always answered masked in the dialog.
    KeyboardInteractive,
}

/// One interactive ssh prompt awaiting an answer, surfaced so the UI can
/// confirm it in a dialog instead of leaving the operator to type blind
/// in the pane. The prompt text also reaches the terminal engine, so
/// answering in the pane remains a working fallback.
#[derive(Clone, Debug)]
pub struct AuthPrompt {
    /// Monotonic id, echoed back by `TerminalSession::respond_auth_prompt`.
    pub id: u64,
    pub kind: AuthPromptKind,
    /// Prompt text for display: the full host-key block (including the
    /// fingerprint lines) or the single password/passphrase line.
    pub message: String,
    /// 1-based count of secret prompts so far in this session (host-key
    /// prompts are not counted); >1 means a previous answer was rejected.
    pub attempt: u32,
    /// Host-key only: host as printed by ssh (`host (1.2.3.4)` or
    /// `[host]:port`, including the parenthesised address when present).
    pub host: Option<String>,
    /// Host-key only: key algorithm (`ED25519`, `RSA`, `ECDSA`, ...).
    pub algorithm: Option<String>,
    /// Host-key only: `SHA256:...` fingerprint. Answering a host-key
    /// prompt with this string trusts the key for this connection only
    /// (OpenSSH does not write it to known_hosts), mirroring feature/gpui's
    /// `HostKeyDecision::AcceptOnce`; answering `yes` saves it.
    pub fingerprint: Option<String>,
}

#[derive(Clone, Debug)]
pub enum SessionEvent {
    FrameUpdated(u64),
    StateChanged(SessionState),
    Error(String),
    Exited,
    /// ssh is blocked on an interactive prompt; see [`AuthPrompt`].
    AuthPrompt(AuthPrompt),
    /// The prompt was answered (for example by typing in the pane, which
    /// the dialog cannot observe directly) or the session ended prompting.
    AuthPromptResolved(u64),
    /// Command history fetched through this live session by the worker
    /// (already parsed by the history module); merge into the UI tracker.
    RemoteHistoryLoaded(Vec<String>),
}

enum SessionCommand {
    Write(Vec<u8>),
    Mouse(TerminalMouseEvent),
    Clear,
    Resize(TerminalGridSize),
    Scroll(i32),
    Scheme(TerminalScheme),
    /// Keyword highlighting toggle + colour table (theme mode).
    KeywordHighlight { enabled: bool, mode: ThemeMode },
    ExtractSelection {
        request_id: u64,
        selection: TerminalSelectionRange,
        buffer_revision: u64,
    },
    /// Answer a detected ssh auth prompt (`None` cancels the prompt by
    /// disconnecting, which is how an interactive ssh refuses to continue).
    RespondAuth {
        id: u64,
        answer: Option<String>,
    },
    /// Fetch the remote shell's command history through this live session
    /// (used when the side-channel ssh exec cannot authenticate).
    FetchRemoteHistory,
    Disconnect,
}

struct SessionInner {
    profile: ConnectionProfile,
    command_tx: Sender<SessionCommand>,
    event_rx: Receiver<SessionEvent>,
    latest_frame: Arc<RwLock<Arc<TerminalSnapshot>>>,
    /// The latest worker extraction result, tagged so the UI can ignore stale
    /// requests after changing tabs or making a new selection.
    selection_result: Arc<RwLock<Option<(u64, Option<String>)>>>,
    state: Arc<AtomicU8>,
}

impl Drop for SessionInner {
    fn drop(&mut self) {
        let _ = self.command_tx.try_send(SessionCommand::Disconnect);
    }
}

/// Cloneable handle to one terminal session.  Clones share the same worker,
/// snapshot and connection; they do not create parallel terminal grids.
#[derive(Clone)]
pub struct TerminalSession {
    inner: Arc<SessionInner>,
}

impl TerminalSession {
    /// Open a real transport on a background worker.
    pub fn connect(
        profile: ConnectionProfile,
        size: TerminalGridSize,
        scheme: TerminalScheme,
        max_scrollback: usize,
    ) -> Result<Self> {
        Self::start(profile, size, scheme, max_scrollback, true)
    }

    /// Create an offline preview using exactly the same parser and view path.
    /// This is useful for connection forms and for environments without a PTY.
    pub fn preview(
        profile: ConnectionProfile,
        size: TerminalGridSize,
        scheme: TerminalScheme,
        max_scrollback: usize,
    ) -> Result<Self> {
        Self::start(profile, size, scheme, max_scrollback, false)
    }

    fn start(
        profile: ConnectionProfile,
        size: TerminalGridSize,
        scheme: TerminalScheme,
        max_scrollback: usize,
        real_transport: bool,
    ) -> Result<Self> {
        let mut engine = TerminalEngine::new(size, max_scrollback)?.with_scheme(scheme);
        let initial_frame = engine.snapshot();
        let (command_tx, command_rx) = async_channel::bounded::<SessionCommand>(64);
        let (event_tx, event_rx) = async_channel::bounded::<SessionEvent>(256);
        let latest_frame = Arc::new(RwLock::new(initial_frame));
        let selection_result: Arc<RwLock<Option<(u64, Option<String>)>>> =
            Arc::new(RwLock::new(None));
        let state = Arc::new(AtomicU8::new(SessionState::Connecting as u8));
        let worker_profile = profile.clone();
        let worker_frame = Arc::clone(&latest_frame);
        let worker_selection_result = Arc::clone(&selection_result);
        let worker_state = Arc::clone(&state);
        let thread_name = format!("termx-terminal-{}", profile.id);

        thread::Builder::new()
            .name(thread_name)
            .spawn(move || {
                run_session(
                    worker_profile,
                    size,
                    engine,
                    real_transport,
                    command_rx,
                    event_tx,
                    worker_frame,
                    worker_selection_result,
                    worker_state,
                );
            })?;

        Ok(Self {
            inner: Arc::new(SessionInner {
                profile,
                command_tx,
                event_rx,
                latest_frame,
                selection_result,
                state,
            }),
        })
    }

    #[must_use]
    pub fn profile(&self) -> &ConnectionProfile {
        &self.inner.profile
    }

    #[must_use]
    pub fn snapshot(&self) -> Arc<TerminalSnapshot> {
        self.inner
            .latest_frame
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    #[must_use]
    pub fn events(&self) -> Receiver<SessionEvent> {
        self.inner.event_rx.clone()
    }

    #[must_use]
    pub fn state(&self) -> SessionState {
        SessionState::from_u8(self.inner.state.load(Ordering::Acquire))
    }

    /// Queue raw input for the transport.  Returns false when the bounded
    /// command queue is full or the session has already stopped.
    pub fn write(&self, bytes: &[u8]) -> bool {
        !bytes.is_empty()
            && self
                .inner
                .command_tx
                .try_send(SessionCommand::Write(bytes.to_vec()))
                .is_ok()
    }

    /// Answer an auth prompt previously reported via
    /// [`SessionEvent::AuthPrompt`]. `Some` is written to the transport
    /// followed by Enter; `None` cancels the prompt, which disconnects the
    /// session (ssh has no way to skip a password prompt and carry on).
    /// Returns false when the queue is full, the session has stopped, or
    /// the id is stale (already answered in the pane).
    pub fn respond_auth_prompt(&self, id: u64, answer: Option<String>) -> bool {
        self.inner
            .command_tx
            .try_send(SessionCommand::RespondAuth { id, answer })
            .is_ok()
    }

    /// Ask the worker to fetch the remote shell's command history through
    /// this live session. The worker writes the fetch script only once the
    /// authenticated shell prompt is idle; results arrive as
    /// [`SessionEvent::RemoteHistoryLoaded`]. Returns false when the
    /// command queue is full or the session has stopped.
    pub fn request_remote_history_fetch(&self) -> bool {
        self.inner
            .command_tx
            .try_send(SessionCommand::FetchRemoteHistory)
            .is_ok()
    }

    /// Queue a mouse event for encoding and delivery to the terminal
    /// application. The worker checks the live parser mode before writing;
    /// the UI snapshot is used only to choose the local interaction path.
    pub fn mouse(&self, event: TerminalMouseEvent) -> bool {
        self.inner
            .command_tx
            .try_send(SessionCommand::Mouse(event))
            .is_ok()
    }

    /// Clear only the local scrollback, leaving visible content unchanged.
    /// Unlike `write`, this does not send a keystroke to the remote shell.
    pub fn clear(&self) -> bool {
        self.inner
            .command_tx
            .try_send(SessionCommand::Clear)
            .is_ok()
    }

    /// Ask the session worker to extract a selection without locking Alacritty
    /// on the UI thread. The result is tagged with `request_id`.
    pub fn extract_selection(
        &self,
        request_id: u64,
        selection: TerminalSelectionRange,
        buffer_revision: u64,
    ) -> bool {
        self.inner
            .command_tx
            .try_send(SessionCommand::ExtractSelection {
                request_id,
                selection,
                buffer_revision,
            })
            .is_ok()
    }

    /// Take the result for `request_id`. `None` means not ready yet; the inner
    /// `Option` distinguishes a completed request with no text from no result.
    pub fn take_selection_text(&self, request_id: u64) -> Option<Option<String>> {
        let mut result = self
            .inner
            .selection_result
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let matches_request = result
            .as_ref()
            .is_some_and(|(id, _)| *id == request_id);
        if !matches_request {
            return None;
        }
        result.take().map(|(_, text)| text)
    }

    pub fn resize(&self, size: TerminalGridSize) -> bool {
        self.inner
            .command_tx
            .try_send(SessionCommand::Resize(size))
            .is_ok()
    }

    /// Move through this session's scrollback without writing to the PTY.
    /// Positive values reveal older output; zero leaves the viewport unchanged.
    pub fn scroll(&self, lines: i32) -> bool {
        self.inner
            .command_tx
            .try_send(SessionCommand::Scroll(lines))
            .is_ok()
    }

    pub fn set_scheme(&self, scheme: TerminalScheme) -> bool {
        self.inner
            .command_tx
            .try_send(SessionCommand::Scheme(scheme))
            .is_ok()
    }

    /// Enable/disable snapshot keyword highlighting and select its
    /// colour table by theme mode. Returns false when the command
    /// queue is full or the session has stopped.
    pub fn set_keyword_highlight(&self, enabled: bool, mode: ThemeMode) -> bool {
        self.inner
            .command_tx
            .try_send(SessionCommand::KeywordHighlight { enabled, mode })
            .is_ok()
    }

    pub fn disconnect(&self) {
        let _ = self.inner.command_tx.try_send(SessionCommand::Disconnect);
    }
}

/// State of an in-band remote-history fetch (SSH sessions only).
enum HistoryFetch {
    /// No fetch requested.
    Idle,
    /// Requested; waiting for the authenticated shell prompt to go idle.
    Pending,
    /// Script written to the PTY; collecting output bytes (not displayed
    /// or scanned) until the end marker arrives.
    Capturing {
        token: String,
        captured: Vec<u8>,
        deadline: Instant,
    },
    /// Attempt finished (delivered or abandoned); never retried.
    Done,
}

/// Upper bound on bytes buffered during an in-band history capture.
const MAX_HISTORY_CAPTURE_BYTES: usize = 8 * 1024 * 1024;

fn history_fetch_token() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!(
        "__TERMX_HIST_END_{:x}__",
        nanos ^ u128::from(std::process::id())
    )
}

/// Heuristic readiness check for the in-band history fetch: the normalised
/// tail's last non-empty line ends like a shell prompt.
/// Find the in-band fetch end marker as a whole line. The echoed command
/// line itself contains the token (`...; echo <token>`), so a bare substring
/// search would match the echo and mistake everything after it (the real
/// output) for the post-marker suffix. Only an occurrence delimited by
/// line boundaries (or buffer ends) counts as the printed marker.
fn find_end_marker(text: &str, token: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut from = 0;
    while let Some(rel) = text[from..].find(token) {
        let start = from + rel;
        let before_ok =
            start == 0 || matches!(bytes.get(start - 1), Some(b'\n' | b'\r'));
        let after_ok = matches!(
            bytes.get(start + token.len()),
            None | Some(b'\n') | Some(b'\r')
        );
        if before_ok && after_ok {
            return Some(start);
        }
        from = start + 1;
    }
    None
}

/// True when the tail's last line looks like a login/password prompt.
/// The idle history-fetch fallback must not fire there: the script bytes
/// would be consumed as the username or password answer.
fn tail_looks_like_login_prompt(tail: &str) -> bool {
    match tail.lines().rev().find(|line| !line.trim().is_empty()) {
        Some(line) => {
            let line = line.trim().to_ascii_lowercase();
            line.ends_with(':')
                && (line.contains("login")
                    || line.contains("password")
                    || line.contains("username"))
        }
        None => false,
    }
}

fn tail_looks_like_shell_prompt(tail: &str) -> bool {
    match tail.lines().rev().find(|line| !line.trim().is_empty()) {
        Some(line) => line.trim_end().ends_with(['$', '#', '%', '>', '❯', '➜']),
        None => false,
    }
}

fn set_state(state: &AtomicU8, next: SessionState, events: &Sender<SessionEvent>) {
    state.store(next as u8, Ordering::Release);
    let _ = events.try_send(SessionEvent::StateChanged(next));
}

fn publish(
    engine: &mut TerminalEngine,
    latest_frame: &RwLock<Arc<TerminalSnapshot>>,
    events: &Sender<SessionEvent>,
) {
    let snapshot = engine.snapshot();
    {
        let mut frame = latest_frame
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *frame = Arc::clone(&snapshot);
    }
    let _ = events.try_send(SessionEvent::FrameUpdated(snapshot.revision));
}

fn feed_error(engine: &mut TerminalEngine, message: &str) {
    let text = format!("\r\n[{message}]\r\n");
    let _ = engine.feed(text.as_bytes());
}

/// Rolling tail retained for auth-prompt detection: enough for the whole
/// multi-line host-key block, small enough to stay cheap on a busy pane.
const AUTH_TAIL_MAX: usize = 8192;
const AUTH_TAIL_KEEP: usize = 4096;

struct DetectedPrompt {
    kind: AuthPromptKind,
    message: String,
    /// Byte offset of the prompt start within the scanner tail.
    start: usize,
    host: Option<String>,
    algorithm: Option<String>,
    fingerprint: Option<String>,
}

enum ScannerEvent {
    Prompt(AuthPrompt),
    Resolved(u64),
}

/// Observes the outgoing byte stream of an ssh session for the prompts
/// ssh blocks on (host-key confirmation, password, key passphrase) so the
/// UI can confirm them in a dialog. Detection is observation-only: every
/// byte still reaches the engine, so a missed prompt degrades to plain
/// terminal behaviour and typing the answer in the pane keeps working.
/// A prompt answered in the pane is noticed on the next output chunk and
/// reported as resolved, which dismisses the dialog.
struct AuthPromptScanner {
    enabled: bool,
    /// Normalised tail: ANSI escapes stripped, CRLF folded to LF.
    tail: String,
    next_id: u64,
    /// (id, prompt start offset in `tail`) awaiting an answer.
    outstanding: Option<(u64, usize)>,
    /// Still in the pre-shell authentication phase. Generic
    /// keyboard-interactive questions are only matched while this holds,
    /// so ordinary shell output later cannot false-positive a dialog;
    /// the specific password/passphrase patterns match at any time
    /// (they also cover a later `sudo` prompt).
    auth_phase: bool,
    answered_any: bool,
    secret_attempts: u32,
}

impl AuthPromptScanner {
    fn new(enabled: bool) -> Self {
        Self {
            enabled,
            tail: String::new(),
            next_id: 1,
            outstanding: None,
            auth_phase: true,
            answered_any: false,
            secret_attempts: 0,
        }
    }

    /// Forget an outstanding prompt answered through the dialog. Returns
    /// false for a stale id (the pane answered first).
    fn clear_outstanding(&mut self, id: u64) -> bool {
        match self.outstanding {
            Some((outstanding, _)) if outstanding == id => {
                self.outstanding = None;
                self.answered_any = true;
                true
            }
            _ => false,
        }
    }

    fn observe(&mut self, bytes: &[u8]) -> Vec<ScannerEvent> {
        if !self.enabled {
            // Non-SSH transports get no auth dialogs, but the tail is
            // still tracked: the in-band history fetch uses it to recognise
            // an idle shell prompt on TCP/Telnet/Serial sessions too.
            append_normalised(&mut self.tail, bytes);
            self.trim_tail();
            return Vec::new();
        }
        let outstanding_at_entry = self.outstanding.is_some();
        let chunk_text = String::from_utf8_lossy(bytes);
        let chunk_has_lines = bytes.contains(&b'\n')
            && !chunk_text.contains("Permission denied");
        append_normalised(&mut self.tail, bytes);
        self.trim_tail();
        let detected = detect_auth_prompt(&self.tail, self.auth_phase);
        // The first ordinary line after an answered prompt means the
        // shell (or its banner) started: close the generic-prompt window.
        // A `Permission denied` line keeps the phase open for the retry
        // prompt that follows it.
        if !outstanding_at_entry
            && detected.is_none()
            && self.answered_any
            && chunk_has_lines
        {
            self.auth_phase = false;
        }
        let mut events = Vec::new();
        if let Some((id, start)) = self.outstanding {
            match &detected {
                // The same prompt still sits at the tail (split delivery
                // across chunks): keep waiting for the answer.
                Some(detected) if detected.start == start => return events,
                // A new prompt (retry) replaced it, or output moved on:
                // ssh is no longer blocked on the outstanding prompt.
                Some(detected) => {
                    events.push(ScannerEvent::Resolved(id));
                    events.push(ScannerEvent::Prompt(self.emit(detected)));
                }
                None => {
                    self.outstanding = None;
                    self.answered_any = true;
                    events.push(ScannerEvent::Resolved(id));
                }
            }
            return events;
        }
        if let Some(detected) = detected {
            events.push(ScannerEvent::Prompt(self.emit(&detected)));
        }
        events
    }

    fn emit(&mut self, detected: &DetectedPrompt) -> AuthPrompt {
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1).max(1);
        self.outstanding = Some((id, detected.start));
        let attempt = if detected.kind == AuthPromptKind::HostKey {
            1
        } else {
            self.secret_attempts = self.secret_attempts.saturating_add(1).max(1);
            self.secret_attempts
        };
        AuthPrompt {
            id,
            kind: detected.kind,
            message: detected.message.clone(),
            attempt,
            host: detected.host.clone(),
            algorithm: detected.algorithm.clone(),
            fingerprint: detected.fingerprint.clone(),
        }
    }

    fn trim_tail(&mut self) {
        if self.tail.len() <= AUTH_TAIL_MAX {
            return;
        }
        let mut cut = self.tail.len() - AUTH_TAIL_KEEP;
        while cut < self.tail.len() && !self.tail.is_char_boundary(cut) {
            cut += 1;
        }
        if let Some((_, start)) = self.outstanding.as_mut() {
            *start = start.saturating_sub(cut);
        }
        self.tail.drain(..cut);
    }
}

/// Match a prompt awaiting input at the very end of the normalised tail.
/// A prompt has no trailing newline: ssh flushed the question and is now
/// blocked reading the answer, which is what makes the end-of-tail test
/// reliable against ordinary shell output (lines end with `\n`).
fn detect_auth_prompt(tail: &str, auth_phase: bool) -> Option<DetectedPrompt> {
    let trimmed = tail.trim_end_matches([' ', '\t']);
    if trimmed.is_empty() || trimmed.ends_with('\n') {
        return None;
    }
    let line_start = trimmed.rfind('\n').map_or(0, |index| index + 1);
    let last_line = &trimmed[line_start..];

    // Host-key confirmation is a multi-line block ending in the
    // `(yes/no/[fingerprint])?` question. Parse the structured identity
    // (host / algorithm / fingerprint) feature/gpui carries in its
    // HostIdentity, as far as the text block supplies it.
    if trimmed.ends_with('?') && last_line.contains("continue connecting") {
        let block_start = trimmed
            .rfind("The authenticity of host")
            .unwrap_or_else(|| last_lines_start(trimmed, 6));
        let block = &trimmed[block_start..];
        // First quoted span on the authenticity line (the apostrophe in
        // `can't` later in the same line must not win the search).
        let host = block.lines().find_map(|line| {
            let quoted_start = line.find('\'')?;
            let rest = &line[quoted_start + 1..];
            let quoted_end = rest.find('\'')?;
            Some(rest[..quoted_end].to_owned())
        });
        let mut algorithm = None;
        let mut fingerprint = None;
        for line in block.lines() {
            if line.contains("key fingerprint is") {
                algorithm = line.split_whitespace().next().map(ToOwned::to_owned);
            }
            if fingerprint.is_none() {
                fingerprint = line.split_whitespace().find_map(|token| {
                    token
                        .strip_prefix("SHA256:")
                        .map(|rest| format!("SHA256:{}", rest.trim_end_matches(['.', ','])))
                });
            }
        }
        return Some(DetectedPrompt {
            kind: AuthPromptKind::HostKey,
            message: block.trim().to_owned(),
            start: block_start,
            host,
            algorithm,
            fingerprint,
        });
    }

    if trimmed.ends_with(':') || trimmed.ends_with('?') {
        let lower = last_line.to_ascii_lowercase();
        let specific = if lower.contains("passphrase") {
            Some(AuthPromptKind::Passphrase)
        } else if lower.contains("password") {
            Some(AuthPromptKind::Password)
        } else {
            None
        };
        let kind = match specific {
            Some(kind) => kind,
            // Generic keyboard-interactive question, only while still in
            // the authentication phase (see AuthPromptScanner::auth_phase).
            None if auth_phase && last_line.trim().len() >= 3 => {
                AuthPromptKind::KeyboardInteractive
            }
            None => return None,
        };
        return Some(DetectedPrompt {
            kind,
            message: last_line.trim().to_owned(),
            start: line_start,
            host: None,
            algorithm: None,
            fingerprint: None,
        });
    }

    None
}

/// Byte offset where the last `count` lines of `text` begin.
fn last_lines_start(text: &str, count: usize) -> usize {
    let mut start = 0;
    let mut lines = 0;
    let mut cursor = text.len();
    while lines < count {
        match text[..cursor].rfind('\n') {
            Some(index) => {
                start = index + 1;
                lines += 1;
                if index == 0 {
                    break;
                }
                cursor = index;
            }
            None => {
                start = 0;
                break;
            }
        }
    }
    start
}

/// Append `bytes` to the scanner tail with ANSI escapes removed and CRLF
/// folded to LF. Escape sequences split across chunks may leak their tail
/// end into the buffer; ssh's own prompts are plain text, and the state
/// machine only has to survive the remote banner noise around them.
fn append_normalised(tail: &mut String, bytes: &[u8]) {
    #[derive(Clone, Copy, PartialEq)]
    enum Mode {
        Ground,
        Escaped,
        Csi,
        Osc,
    }
    let text = String::from_utf8_lossy(bytes);
    let mut chars = text.chars().peekable();
    let mut mode = Mode::Ground;
    while let Some(ch) = chars.next() {
        match mode {
            Mode::Osc => {
                if ch == '\u{7}' || ch == '\u{1b}' {
                    mode = Mode::Ground;
                }
            }
            Mode::Csi => {
                if ('\u{40}'..='\u{7e}').contains(&ch) {
                    mode = Mode::Ground;
                }
            }
            Mode::Escaped => {
                mode = match ch {
                    '[' => Mode::Csi,
                    ']' => Mode::Osc,
                    _ => Mode::Ground,
                };
            }
            Mode::Ground => match ch {
                '\u{1b}' => mode = Mode::Escaped,
                // Fold CRLF (and lone CR) to a single LF so prompt lines
                // compare equal regardless of the PTY's ONLCR setting.
                '\r' => {
                    if chars.peek() != Some(&'\n') {
                        tail.push('\n');
                    }
                }
                '\n' | '\t' => tail.push(ch),
                ch if ch.is_control() => {}
                ch => tail.push(ch),
            },
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn run_session(
    profile: ConnectionProfile,
    size: TerminalGridSize,
    mut engine: TerminalEngine,
    real_transport: bool,
    command_rx: Receiver<SessionCommand>,
    event_tx: Sender<SessionEvent>,
    latest_frame: Arc<RwLock<Arc<TerminalSnapshot>>>,
    selection_result: Arc<RwLock<Option<(u64, Option<String>)>>>,
    state: Arc<AtomicU8>,
) {
    let mut transport: Option<Transport> = None;

    if real_transport {
        match transport::open(&profile, size) {
            Ok(opened) => transport = Some(opened),
            Err(error) => {
                feed_error(&mut engine, &error.to_string());
                publish(&mut engine, &latest_frame, &event_tx);
                set_state(&state, SessionState::Disconnected, &event_tx);
                let _ = event_tx.try_send(SessionEvent::Error(error.to_string()));
                let _ = event_tx.try_send(SessionEvent::Exited);
                return;
            }
        }
    } else {
        let banner = format!(
            "\r\nTermX unified terminal\r\n{} · {} · offline preview\r\n",
            profile.transport.badge(),
            profile.endpoint()
        );
        let _ = engine.feed(banner.as_bytes());
    }

    set_state(&state, SessionState::Online, &event_tx);
    publish(&mut engine, &latest_frame, &event_tx);

    let mut buffer = [0_u8; 16 * 1024];
    let mut final_state = SessionState::Disconnected;
    // PTY resize (SIGWINCH) pending a quiet period, set on every grid resize.
    let mut pending_pty_resize: Option<(TerminalGridSize, Instant)> = None;
    // Ctrl+L may produce its readline redraw in a later PTY read. Keep the
    // viewport at the bottom through that first output as well.
    let mut scroll_to_bottom_pending = false;
    // Only ssh blocks on interactive prompts; other transports have no
    // prompt phase to confirm.
    let mut auth_scanner = AuthPromptScanner::new(
        real_transport && profile.transport == TransportKind::Ssh,
    );
    let mut history_fetch = HistoryFetch::Idle;
    let mut history_user_input_seen = false;
    let mut last_read_at = Instant::now();
    'session: loop {
        // Commands are drained without blocking output processing.  A full
        // input queue applies backpressure to the caller instead of the UI.
        loop {
            match command_rx.try_recv() {
                Ok(SessionCommand::Write(bytes)) => {
                    // Track a partial user line: the history fetch
                    // script must never splice into it.
                    if bytes.iter().any(|byte| *byte == b'\r' || *byte == b'\n') {
                        history_user_input_seen = false;
                    } else if !bytes.is_empty() {
                        history_user_input_seen = true;
                    }
                    // Ctrl+L is delegated to readline. Arm the engine's
                    // one-shot exemption only when there is a real transport;
                    // readline's ED 2 must not restart logical line numbers.
                    let is_ctrl_l = bytes.len() == 1 && bytes[0] == 0x0c;
                    if is_ctrl_l && transport.is_some() {
                        engine.preserve_numbering_for_next_clear();
                    }
                    if let Some(active) = transport.as_mut()
                        && let Err(error) = active.write(&bytes)
                    {
                        feed_error(&mut engine, &error.to_string());
                        publish(&mut engine, &latest_frame, &event_tx);
                        set_state(&state, SessionState::Disconnected, &event_tx);
                        let _ = event_tx.try_send(SessionEvent::Error(error.to_string()));
                        break 'session;
                    }
                    if is_ctrl_l {
                        engine.scroll_to_bottom();
                        scroll_to_bottom_pending = true;
                        publish(&mut engine, &latest_frame, &event_tx);
                    }
                }
                Ok(SessionCommand::Mouse(event)) => {
                    if let Some(bytes) = engine.encode_mouse_event(event)
                        && let Some(active) = transport.as_mut()
                        && let Err(error) = active.write(&bytes)
                    {
                        feed_error(&mut engine, &error.to_string());
                        publish(&mut engine, &latest_frame, &event_tx);
                        set_state(&state, SessionState::Disconnected, &event_tx);
                        let _ = event_tx.try_send(SessionEvent::Error(error.to_string()));
                        break 'session;
                    }
                }
                Ok(SessionCommand::Clear) => {
                    scroll_to_bottom_pending = false;
                    engine.clear_history();
                    publish(&mut engine, &latest_frame, &event_tx);
                }
                Ok(SessionCommand::Resize(next_size)) => {
                    if let Err(error) = engine.resize(next_size) {
                        feed_error(&mut engine, &error.to_string());
                    }
                    // The grid reflows immediately above, but the PTY resize
                    // is debounced: the shell redraws its prompt on every
                    // SIGWINCH, so an interactive drag would splice one prompt
                    // fragment per frame into the scrollback. The shell hears
                    // the final size once it settles briefly.
                    pending_pty_resize =
                        Some((next_size, Instant::now() + Duration::from_millis(200)));
                    publish(&mut engine, &latest_frame, &event_tx);
                }
                Ok(SessionCommand::Scroll(lines)) => {
                    scroll_to_bottom_pending = false;
                    engine.scroll(lines);
                    publish(&mut engine, &latest_frame, &event_tx);
                }
                Ok(SessionCommand::Scheme(scheme)) => {
                    engine.set_scheme(scheme);
                    publish(&mut engine, &latest_frame, &event_tx);
                }
                Ok(SessionCommand::KeywordHighlight { enabled, mode }) => {
                    engine.set_keyword_highlight(enabled, mode);
                    publish(&mut engine, &latest_frame, &event_tx);
                }
                Ok(SessionCommand::ExtractSelection {
                    request_id,
                    selection,
                    buffer_revision,
                }) => {
                    let text = engine.selection_text(selection, buffer_revision);
                    let mut result = selection_result
                        .write()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    *result = Some((request_id, text));
                }
                Ok(SessionCommand::RespondAuth { id, answer }) => {
                    if auth_scanner.clear_outstanding(id) {
                        match answer {
                            Some(answer) => {
                                let mut bytes = answer.into_bytes();
                                bytes.push(b'\r');
                                if let Some(active) = transport.as_mut()
                                    && let Err(error) = active.write(&bytes)
                                {
                                    feed_error(&mut engine, &error.to_string());
                                    publish(&mut engine, &latest_frame, &event_tx);
                                    set_state(&state, SessionState::Disconnected, &event_tx);
                                    let _ =
                                        event_tx.try_send(SessionEvent::Error(error.to_string()));
                                    break 'session;
                                }
                            }
                            None => {
                                let _ =
                                    event_tx.try_send(SessionEvent::AuthPromptResolved(id));
                                break 'session;
                            }
                        }
                    }
                }
                Ok(SessionCommand::FetchRemoteHistory) => {
                    if matches!(history_fetch, HistoryFetch::Idle) {
                        history_fetch = HistoryFetch::Pending;
                    }
                }
                Ok(SessionCommand::Disconnect) => break 'session,
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Closed) => break 'session,
            }
        }

        // Start an in-band remote-history fetch as soon as the shell can
        // run it as the first command: a prompt-shaped tail line (or, for
        // unrecognised prompt shapes, a long idle stretch with no login
        // prompt showing), output idle briefly, no auth prompt outstanding,
        // and no partial user line the script could splice into. Writing
        // during the auth phase is unsafe (bytes could be consumed as the
        // password/host-key answer), and writing while startup output is
        // still streaming risks the queued line being discarded or echoed
        // by the tty discipline before readline ever reads it.
        let auth_completed = auth_scanner.answered_any && !auth_scanner.auth_phase;
        let prompt_ready = tail_looks_like_shell_prompt(&auth_scanner.tail);
        let output_idle = last_read_at.elapsed() >= Duration::from_millis(400);
        let idle_fallback = (auth_completed || profile.transport != TransportKind::Ssh)
            && !history_user_input_seen
            && !tail_looks_like_login_prompt(&auth_scanner.tail)
            && last_read_at.elapsed() >= Duration::from_millis(1500);
        if matches!(history_fetch, HistoryFetch::Pending)
            && transport.is_some()
            && auth_scanner.outstanding.is_none()
            && !history_user_input_seen
            && output_idle
            && (prompt_ready || idle_fallback)
        {
            let token = history_fetch_token();
            let token_hex = token
                .strip_prefix("__TERMX_HIST_END_")
                .and_then(|hex| hex.strip_suffix("__"))
                .unwrap_or_default();
            let script = format!(
                "echo __TERMX_HISTORY__:$HOME/.bash_history; tail -n 5000 $HOME/.bash_history 2>/dev/null; echo __TERMX_HISTORY__:$HOME/.zsh_history; tail -n 5000 $HOME/.zsh_history 2>/dev/null; echo __TERMX_HISTORY__:$HOME/.local/share/fish/fish_history; tail -n 5000 $HOME/.local/share/fish/fish_history 2>/dev/null; echo __TERMX_HISTORY__:$HOME/.sh_history; tail -n 5000 $HOME/.sh_history 2>/dev/null; echo __TERMX_HIST_END_''{token_hex}__\r"
            );
            if let Some(active) = transport.as_mut() {
                match active.write(script.as_bytes()) {
                    Ok(()) => {
                        history_fetch = HistoryFetch::Capturing {
                            token,
                            captured: Vec::new(),
                            deadline: Instant::now() + Duration::from_secs(15),
                        };
                    }
                    Err(error) => {
                        log::warn!("remote history fetch write failed: {error}");
                        history_fetch = HistoryFetch::Done;
                    }
                }
            }
        }
        // Abandon a capture that overran its deadline: discard what
        // arrived instead of showing it (a dump on screen is never wanted),
        // and give up on this fetch.
        let capture_expired = matches!(
            &history_fetch,
            HistoryFetch::Capturing { deadline, .. } if Instant::now() >= *deadline
        );
        if capture_expired
            && let HistoryFetch::Capturing { captured, .. } =
                std::mem::replace(&mut history_fetch, HistoryFetch::Done)
        {
            let buffered = String::from_utf8_lossy(&captured);
            log::warn!(
                "in-band remote history fetch timed out; discarding {} buffered bytes ({} section markers seen)",
                captured.len(),
                buffered.matches("__TERMX_HISTORY__:").count()
            );
        }

        if let Some(active) = transport.as_mut() {
            match active.read(&mut buffer) {
                Ok(0) => {
                    final_state = SessionState::ReadClosed;
                    set_state(&state, final_state, &event_tx);
                    break;
                }
                Ok(count) => {
                    last_read_at = Instant::now();
                    // While an in-band history fetch captures, incoming
                    // bytes are held back from both the display and the auth
                    // scanner (a history dump can contain "password:" lines
                    // that must not raise dialogs) until the end marker
                    // arrives; only the suffix after the marker is shown.
                    let mut chunk = std::borrow::Cow::Borrowed(&buffer[..count]);
                    let mut scan_chunk = true;
                    if matches!(history_fetch, HistoryFetch::Capturing { .. }) {
                        let HistoryFetch::Capturing {
                            token,
                            mut captured,
                            deadline,
                        } = std::mem::replace(&mut history_fetch, HistoryFetch::Done)
                        else {
                            unreachable!("checked capturing above");
                        };
                        captured.extend_from_slice(&buffer[..count]);
                        let text = String::from_utf8_lossy(&captured).into_owned();
                        if let Some(end) = find_end_marker(&text, &token) {
                            let commands =
                                crate::history::parse_remote_history(&text[..end]);
                            let mut suffix = &text[end + token.len()..];
                            for ending in ["\r\n", "\n", "\r"] {
                                if let Some(rest) = suffix.strip_prefix(ending) {
                                    suffix = rest;
                                    break;
                                }
                            }
                            chunk = std::borrow::Cow::Owned(suffix.as_bytes().to_vec());
                            log::info!(
                                "in-band remote history fetch captured {} commands from {} buffered bytes",
                                commands.len(),
                                captured.len()
                            );
                            // The event queue also carries frame updates;
                            // wait briefly for room instead of dropping
                            // this one-shot delivery.
                            let mut waits = 0;
                            while event_tx.is_full() && waits < 50 {
                                std::thread::sleep(Duration::from_millis(10));
                                waits += 1;
                            }
                            let _ = event_tx
                                .try_send(SessionEvent::RemoteHistoryLoaded(commands));
                        } else if captured.len() > MAX_HISTORY_CAPTURE_BYTES {
                            // Overran the cap with no end marker: discard
                            // the buffer (never show a dump) and give up.
                            log::warn!(
                                "in-band remote history fetch exceeded capture cap; discarding buffered output"
                            );
                            chunk = std::borrow::Cow::Owned(Vec::new());
                            scan_chunk = false;
                        } else {
                            history_fetch = HistoryFetch::Capturing {
                                token,
                                captured,
                                deadline,
                            };
                            chunk = std::borrow::Cow::Owned(Vec::new());
                            scan_chunk = false;
                        }
                    }
                    // Surface ssh auth prompts to the UI (dialog) before
                    // publishing the frame; the bytes still feed the engine
                    // below, so pane-typed answers keep working.
                    if scan_chunk {
                        for scanner_event in auth_scanner.observe(&chunk) {
                            match scanner_event {
                                ScannerEvent::Prompt(prompt) => {
                                    let _ = event_tx
                                        .try_send(SessionEvent::AuthPrompt(prompt));
                                }
                                ScannerEvent::Resolved(id) => {
                                    let _ = event_tx
                                        .try_send(SessionEvent::AuthPromptResolved(id));
                                }
                            }
                        }
                    }
                    let replies = engine.feed(&chunk);
                    if scroll_to_bottom_pending {
                        engine.scroll_to_bottom();
                        scroll_to_bottom_pending = false;
                    }
                    if !replies.is_empty()
                        && let Err(error) = active.write(&replies)
                    {
                        feed_error(&mut engine, &error.to_string());
                        publish(&mut engine, &latest_frame, &event_tx);
                        set_state(&state, SessionState::Disconnected, &event_tx);
                        let _ = event_tx.try_send(SessionEvent::Error(error.to_string()));
                        break 'session;
                    }
                    publish(&mut engine, &latest_frame, &event_tx);
                }
                Err(error)
                    if matches!(
                        error.kind(),
                        std::io::ErrorKind::WouldBlock
                            | std::io::ErrorKind::TimedOut
                            | std::io::ErrorKind::Interrupted
                    ) => {}
                Err(error) => {
                    feed_error(&mut engine, &error.to_string());
                    publish(&mut engine, &latest_frame, &event_tx);
                    set_state(&state, SessionState::Disconnected, &event_tx);
                    let _ = event_tx.try_send(SessionEvent::Error(error.to_string()));
                    break 'session;
                }
            }
        }

        // Flush a settled PTY resize; each newer size resets the deadline.
        let resize_due = pending_pty_resize
            .is_some_and(|(_, deadline)| Instant::now() >= deadline);
        if resize_due
            && let Some((next_size, _)) = pending_pty_resize.take()
        {
            if let Some(active) = transport.as_mut()
                && let Err(error) = active.resize(next_size)
            {
                feed_error(&mut engine, &error.to_string());
            }
            publish(&mut engine, &latest_frame, &event_tx);
        }

        if command_rx.is_closed() && command_rx.is_empty() {
            break;
        }
        thread::sleep(Duration::from_millis(2));
    }

    drop(transport.take());
    set_state(&state, final_state, &event_tx);
    let _ = event_tx.try_send(SessionEvent::Exited);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::TransportKind;

    #[test]
    fn preview_uses_the_same_snapshot_pipeline_for_every_transport() {
        for kind in TransportKind::ALL {
            let mut profile = crate::model::ConnectionProfile::local();
            profile.transport = kind;
            let session = TerminalSession::preview(
                profile,
                TerminalGridSize::default(),
                TerminalScheme::dark(),
                100,
            )
            .unwrap();
            session.disconnect();
            assert!(!session.snapshot().rows.is_empty());
        }
    }

    #[test]
    fn detects_password_and_passphrase_prompts_at_tail() {
        let detected = detect_auth_prompt("banner\nuser@host's password: ", true)
            .expect("password prompt");
        assert_eq!(detected.kind, AuthPromptKind::Password);
        assert_eq!(detected.message, "user@host's password:");

        let detected =
            detect_auth_prompt("Enter passphrase for key '/home/u/.ssh/id_ed25519': ", true)
                .expect("passphrase prompt");
        assert_eq!(detected.kind, AuthPromptKind::Passphrase);

        // A completed line is ordinary output, not a prompt.
        assert!(detect_auth_prompt("user@host's password:\n", true).is_none());
        assert!(detect_auth_prompt("some log line: done\n", true).is_none());
        // Generic questions only match inside the auth phase.
        let detected = detect_auth_prompt("Verification code: ", true).expect("ki prompt");
        assert_eq!(detected.kind, AuthPromptKind::KeyboardInteractive);
        assert!(detect_auth_prompt("Verification code: ", false).is_none());
    }

    #[test]
    fn detects_host_key_confirmation_with_fingerprint_context() {
        let tail = "Warning: Permanently added 'host'(ED25519) to the list.\n\
            The authenticity of host 'host (1.2.3.4)' can't be established.\n\
            ED25519 key fingerprint is SHA256:abc123.\n\
            Are you sure you want to continue connecting (yes/no/[fingerprint])? ";
        let detected = detect_auth_prompt(tail, true).expect("host key prompt");
        assert_eq!(detected.kind, AuthPromptKind::HostKey);
        assert!(detected.message.contains("SHA256:abc123"));
        assert!(detected.message.contains("authenticity of host"));
        assert_eq!(
            detected.host.as_deref(),
            Some("host (1.2.3.4)")
        );
        assert_eq!(detected.algorithm.as_deref(), Some("ED25519"));
        assert_eq!(detected.fingerprint.as_deref(), Some("SHA256:abc123"));
    }

    #[test]
    fn scanner_emits_once_and_resolves_when_pane_answers() {
        let mut scanner = AuthPromptScanner::new(true);
        // Split delivery: nothing until the prompt is complete.
        assert!(scanner.observe(b"user@ho").is_empty());
        let events = scanner.observe(b"st's password: ");
        assert_eq!(events.len(), 1);
        let ScannerEvent::Prompt(prompt) = &events[0] else {
            panic!("expected prompt event");
        };
        assert_eq!(prompt.kind, AuthPromptKind::Password);
        // Trailing space chunk: still the same outstanding prompt.
        assert!(scanner.observe(b" ").is_empty());
        // Output moving on means the pane answered; dialog must dismiss.
        let events = scanner.observe(b"\r\nlast login: today\r\n");
        assert_eq!(events.len(), 1);
        assert!(matches!(events[0], ScannerEvent::Resolved(id) if id == prompt.id));
    }

    #[test]
    fn scanner_disabled_never_emits() {
        let mut scanner = AuthPromptScanner::new(false);
        assert!(scanner.observe(b"user@host's password: ").is_empty());
    }

    #[test]
    fn end_marker_search_skips_the_echoed_echo_command() {
        let token = "__TERMX_HIST_END_abc123__";
        // The tty echoes the typed script line, which contains the token
        // mid-line; only the printed marker line may match.
        let echoed = format!("echo {token}\r\nreal output\r\n{token}\r\nprompt$ ");
        assert_eq!(find_end_marker(&echoed, token), Some(echoed.rfind(token)));
        // No standalone marker line yet: keep waiting.
        assert_eq!(find_end_marker(&format!("echo {token}\r\npartial"), token), None);
    }
}
