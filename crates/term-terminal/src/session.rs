//! Thread-safe session handle shared by transports and GPUI views.

use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, RwLock};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::Result;
use async_channel::{Receiver, Sender, TryRecvError};
use term_theme::TerminalScheme;

use crate::engine::{TerminalEngine, TerminalGridSize, TerminalSnapshot};
use crate::model::ConnectionProfile;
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

#[derive(Clone, Debug)]
pub enum SessionEvent {
    FrameUpdated(u64),
    StateChanged(SessionState),
    Error(String),
    Exited,
}

enum SessionCommand {
    Write(Vec<u8>),
    Clear,
    Resize(TerminalGridSize),
    Scroll(i32),
    Scheme(TerminalScheme),
    Disconnect,
}

struct SessionInner {
    profile: ConnectionProfile,
    command_tx: Sender<SessionCommand>,
    event_rx: Receiver<SessionEvent>,
    latest_frame: Arc<RwLock<Arc<TerminalSnapshot>>>,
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
        let state = Arc::new(AtomicU8::new(SessionState::Connecting as u8));
        let worker_profile = profile.clone();
        let worker_frame = Arc::clone(&latest_frame);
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
                    worker_state,
                );
            })?;

        Ok(Self {
            inner: Arc::new(SessionInner {
                profile,
                command_tx,
                event_rx,
                latest_frame,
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

    /// Clear the visible terminal locally and reset its logical line numbers.
    /// Unlike `write`, this does not send a keystroke to the remote shell.
    pub fn clear(&self) -> bool {
        self.inner
            .command_tx
            .try_send(SessionCommand::Clear)
            .is_ok()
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

    pub fn disconnect(&self) {
        let _ = self.inner.command_tx.try_send(SessionCommand::Disconnect);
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

#[allow(clippy::too_many_arguments)]
fn run_session(
    profile: ConnectionProfile,
    size: TerminalGridSize,
    mut engine: TerminalEngine,
    real_transport: bool,
    command_rx: Receiver<SessionCommand>,
    event_tx: Sender<SessionEvent>,
    latest_frame: Arc<RwLock<Arc<TerminalSnapshot>>>,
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
    'session: loop {
        // Commands are drained without blocking output processing.  A full
        // input queue applies backpressure to the caller instead of the UI.
        loop {
            match command_rx.try_recv() {
                Ok(SessionCommand::Write(bytes)) => {
                    if let Some(active) = transport.as_mut()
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
                    engine.clear_screen();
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
                    engine.scroll(lines);
                    publish(&mut engine, &latest_frame, &event_tx);
                }
                Ok(SessionCommand::Scheme(scheme)) => {
                    engine.set_scheme(scheme);
                    publish(&mut engine, &latest_frame, &event_tx);
                }
                Ok(SessionCommand::Disconnect) => break 'session,
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Closed) => break 'session,
            }
        }

        if let Some(active) = transport.as_mut() {
            match active.read(&mut buffer) {
                Ok(0) => {
                    final_state = SessionState::ReadClosed;
                    set_state(&state, final_state, &event_tx);
                    break;
                }
                Ok(count) => {
                    let replies = engine.feed(&buffer[..count]);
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
}
