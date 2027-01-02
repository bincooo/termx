//! Byte transports for the unified terminal session.
//!
//! Each transport is split into a reader and a writer.  Reader threads only
//! move bytes into a bounded channel; the session worker owns the Alacritty
//! parser and serializes all writes.  No transport knows about GPUI.

use std::collections::VecDeque;
use std::io::{self, Read, Write};
use std::net::{Shutdown, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use anyhow::{Context, Result};
use async_channel::{Receiver, TryRecvError};
use portable_pty::{CommandBuilder, MasterPty, PtySize, native_pty_system};

use crate::model::{
    ConnectionProfile, ProxyKind, SerialDataBits, SerialFlowControl, SerialParity, SerialStopBits,
    SshAuthMethod, TransportKind,
};
use crate::engine::TerminalGridSize;

const READ_TIMEOUT: Duration = Duration::from_millis(25);
/// Bound the ssh client's TCP/login phase so a dead peer surfaces an error
/// in the pane instead of leaving the session connecting forever.
const SSH_CONNECT_TIMEOUT_SECS: u32 = 15;
const MAX_PENDING_BYTES: usize = 128 * 1024;

/// A transport handle owned by one session worker.
pub struct Transport {
    incoming: Receiver<std::result::Result<Vec<u8>, String>>,
    writer: Box<dyn Write + Send>,
    stop: Arc<AtomicBool>,
    cleanup: Option<Box<dyn FnOnce() + Send>>,
    master: Option<Box<dyn MasterPty + Send>>,
    pending: VecDeque<u8>,
}

impl Transport {
    /// Non-blocking read from the reader channel.  `WouldBlock` means that no
    /// bytes are currently available; `Ok(0)` means the peer has closed.
    pub fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        if output.is_empty() {
            return Ok(0);
        }
        if self.pending.is_empty() {
            match self.incoming.try_recv() {
                Ok(Ok(bytes)) => self.pending.extend(bytes),
                Ok(Err(message)) => return Err(io::Error::other(message)),
                Err(TryRecvError::Empty) => return Err(io::ErrorKind::WouldBlock.into()),
                Err(TryRecvError::Closed) => return Ok(0),
            }
        }
        let count = output.len().min(self.pending.len());
        for slot in &mut output[..count] {
            if let Some(byte) = self.pending.pop_front() {
                *slot = byte;
            }
        }
        Ok(count)
    }

    pub fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.writer.write_all(bytes)?;
        self.writer.flush()
    }

    pub fn resize(&mut self, size: TerminalGridSize) -> io::Result<()> {
        if let Some(master) = &self.master {
            master
                .resize(PtySize {
                    rows: size.rows,
                    cols: size.cols,
                    pixel_width: size.cols.saturating_mul(size.cell_width_px),
                    pixel_height: size.rows.saturating_mul(size.cell_height_px),
                })
                .map_err(|error| io::Error::other(error.to_string()))?;
        }
        Ok(())
    }
}

impl Drop for Transport {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(cleanup) = self.cleanup.take() {
            cleanup();
        }
    }
}

/// Open the transport described by a profile.  The actual connection is made
/// on the session worker, never on GPUI's UI thread.
pub fn open(profile: &ConnectionProfile, size: TerminalGridSize) -> Result<Transport> {
    match profile.transport {
        TransportKind::Tty => open_tty(profile, size),
        TransportKind::Ssh => open_ssh(profile, size),
        TransportKind::Tcp => open_tcp(profile, false),
        TransportKind::Telnet => open_tcp(profile, true),
        TransportKind::Serial => open_serial(profile),
    }
}

fn open_tty(profile: &ConnectionProfile, size: TerminalGridSize) -> Result<Transport> {
    let pair = native_pty_system().openpty(pty_size(size))?;
    #[cfg(not(windows))]
    let shell = profile
        .shell
        .clone()
        .or_else(|| std::env::var("SHELL").ok().filter(|value| !value.trim().is_empty()))
        .unwrap_or_else(|| "/bin/sh".to_owned());
    #[cfg(windows)]
    let shell = profile
        .shell
        .clone()
        .or_else(|| std::env::var("COMSPEC").ok().filter(|value| !value.trim().is_empty()))
        .unwrap_or_else(|| "cmd.exe".to_owned());

    let mut command = CommandBuilder::new(&shell);
    if let Some(cwd) = &profile.initial_cwd
        && cwd.is_dir()
    {
        command.cwd(cwd);
    }
    command.env("TERM", profile.term_name());
    command.env("COLORTERM", "truecolor");

    let reader = pair.master.try_clone_reader()?;
    let writer = pair.master.take_writer()?;
    let child = pair.slave.spawn_command(command)?;
    drop(pair.slave);

    let child = Arc::new(Mutex::new(child));
    let cleanup_child = Arc::clone(&child);
    let cleanup: Box<dyn FnOnce() + Send> = Box::new(move || {
        if let Ok(mut child) = cleanup_child.lock() {
            let _ = child.kill();
        }
    });
    let mut transport = channel_transport(vec![reader], writer, Some(cleanup))?;
    // Keeping the master alive also makes resize and descriptor lifetime
    // explicit; the reader and writer have their own cloned handles.
    transport.master = Some(pair.master);
    Ok(transport)
}

fn open_ssh(profile: &ConnectionProfile, size: TerminalGridSize) -> Result<Transport> {
    if profile.host.trim().is_empty() {
        anyhow::bail!("SSH host is required");
    }
    let port = if profile.port == 0 { 22 } else { profile.port };
    let destination = if profile.username.is_empty() {
        profile.host.clone()
    } else {
        format!("{}@{}", profile.username, profile.host)
    };

    // Run the ssh client itself inside a local PTY, exactly like the TTY
    // transport, instead of spawning it with piped stdio. Pipes lose three
    // things ssh needs from a terminal:
    //
    // * Password, key-passphrase and host-key confirmation prompts are
    //   written to /dev/tty, not to stdin/stderr. With pipes they go to the
    //   process's controlling terminal (invisible behind the GUI, or
    //   nowhere when launched from a desktop), so the pane stays blank and
    //   the connection waits forever even though ssh is blocked on a
    //   prompt the operator cannot see or answer.
    // * The window size is only learnable from a tty. Through pipes the
    //   remote side got no usable size, and `Transport::resize` (which
    //   needs a master PTY) could never forward resizes to the server.
    // * Echo disabling for password entry needs termios on a tty.
    //
    // With the PTY slave as stdio, prompts appear in the pane, the initial
    // size above is the remote size from the start, and a later resize
    // reaches ssh, which forwards it as a window-change request.
    let pair = native_pty_system().openpty(pty_size(size))?;
    let mut command = CommandBuilder::new("ssh");
    command.arg("-tt");
    command.arg("-o");
    command.arg(format!("ConnectTimeout={SSH_CONNECT_TIMEOUT_SECS}"));
    // ssh forwards TERM to the server with the pty request, but not
    // COLORTERM. Without it, remote programs (nvim, bat, ...) fall back to
    // the 256-color palette while local ones render truecolor, so the same
    // program shows different colors over SSH than in a local TTY. Ask ssh
    // to send COLORTERM=truecolor; the server only accepts variables listed
    // in its sshd_config AcceptEnv and silently ignores the rest.
    command.arg("-o");
    command.arg("SendEnv=COLORTERM");
    command.arg("-o");
    command.arg("SetEnv=COLORTERM=truecolor");
    // Explorer-saved authentication choices. `Auto` keeps ssh defaults.
    // A saved password is not passed on the command line (ssh has no such
    // option); the session answers the first password prompt with it
    // instead (see `terminal_v.rs`). SOCKS5/HTTP proxy settings are
    // persisted but not yet applied — they need a ProxyCommand helper
    // that is out of scope here.
    match profile.auth_method {
        SshAuthMethod::Auto => {}
        SshAuthMethod::Agent => {
            command.arg("-o");
            command.arg("PreferredAuthentications=publickey");
        }
        SshAuthMethod::Password => {
            command.arg("-o");
            command.arg("PreferredAuthentications=password,keyboard-interactive");
            command.arg("-o");
            command.arg("PubkeyAuthentication=no");
        }
        SshAuthMethod::PrivateKey => {
            if let Some(key) = profile
                .private_key
                .as_deref()
                .filter(|key| !key.is_empty())
            {
                command.arg("-i");
                command.arg(key);
            }
            command.arg("-o");
            command.arg("IdentitiesOnly=yes");
            command.arg("-o");
            command.arg("PreferredAuthentications=publickey");
        }
        SshAuthMethod::KeyboardInteractive => {
            command.arg("-o");
            command.arg("PreferredAuthentications=keyboard-interactive");
            command.arg("-o");
            command.arg("PubkeyAuthentication=no");
        }
        SshAuthMethod::Gssapi => {
            command.arg("-o");
            command.arg("PreferredAuthentications=gssapi-with-mic");
        }
    }
    if profile.proxy.kind == ProxyKind::JumpHost {
        let jumps = profile.jump_hosts_spec();
        if !jumps.is_empty() {
            command.arg("-J");
            command.arg(jumps);
        }
    }
    command.arg("-p");
    command.arg(port.to_string());
    command.arg("--");
    command.arg(&destination);
    command.env("TERM", profile.term_name());
    command.env("COLORTERM", "truecolor");

    let reader = pair.master.try_clone_reader()?;
    let writer = pair.master.take_writer()?;
    let child = pair.slave.spawn_command(command)?;
    drop(pair.slave);

    let child = Arc::new(Mutex::new(child));
    let cleanup_child = Arc::clone(&child);
    let cleanup: Box<dyn FnOnce() + Send> = Box::new(move || {
        if let Ok(mut child) = cleanup_child.lock() {
            let _ = child.kill();
        }
    });
    let mut transport = channel_transport(vec![reader], writer, Some(cleanup))?;
    // Keep the master, as in open_tty, so resize() can reach the ssh client.
    transport.master = Some(pair.master);
    Ok(transport)
}

fn open_tcp(profile: &ConnectionProfile, telnet: bool) -> Result<Transport> {
    if profile.host.trim().is_empty() || profile.port == 0 {
        anyhow::bail!("TCP host and port are required");
    }
    let stream = TcpStream::connect((profile.host.as_str(), profile.port))
        .with_context(|| format!("failed to connect to {}:{}", profile.host, profile.port))?;
    stream.set_read_timeout(Some(READ_TIMEOUT))?;
    let writer_stream = stream.try_clone()?;
    let shutdown_stream = stream.try_clone()?;
    let cleanup: Box<dyn FnOnce() + Send> = Box::new(move || {
        let _ = shutdown_stream.shutdown(Shutdown::Both);
    });

    if telnet {
        let response = stream.try_clone()?;
        let reader = TelnetReader::new(stream, response);
        let writer = TelnetWriter::new(writer_stream);
        Ok(channel_transport(
            vec![Box::new(reader)],
            Box::new(writer),
            Some(cleanup),
        )?)
    } else {
        Ok(channel_transport(
            vec![Box::new(stream)],
            Box::new(writer_stream),
            Some(cleanup),
        )?)
    }
}

fn open_serial(profile: &ConnectionProfile) -> Result<Transport> {
    let device = if profile.serial.device.trim().is_empty() {
        profile.host.as_str()
    } else {
        profile.serial.device.as_str()
    };
    if device.trim().is_empty() || profile.serial.baud_rate == 0 {
        anyhow::bail!("serial device and a positive baud rate are required");
    }
    let data_bits = match profile.serial.data_bits {
        SerialDataBits::Five => serialport::DataBits::Five,
        SerialDataBits::Six => serialport::DataBits::Six,
        SerialDataBits::Seven => serialport::DataBits::Seven,
        SerialDataBits::Eight => serialport::DataBits::Eight,
    };
    let parity = match profile.serial.parity {
        SerialParity::None => serialport::Parity::None,
        SerialParity::Odd => serialport::Parity::Odd,
        SerialParity::Even => serialport::Parity::Even,
    };
    let stop_bits = match profile.serial.stop_bits {
        SerialStopBits::One => serialport::StopBits::One,
        SerialStopBits::Two => serialport::StopBits::Two,
    };
    let flow_control = match profile.serial.flow_control {
        SerialFlowControl::None => serialport::FlowControl::None,
        SerialFlowControl::Software => serialport::FlowControl::Software,
        SerialFlowControl::Hardware => serialport::FlowControl::Hardware,
    };
    let port = serialport::new(device, profile.serial.baud_rate)
        .data_bits(data_bits)
        .parity(parity)
        .stop_bits(stop_bits)
        .flow_control(flow_control)
        .timeout(READ_TIMEOUT)
        .open()
        .with_context(|| format!("failed to open serial device {device}"))?;
    let port = Arc::new(Mutex::new(port));
    Ok(channel_transport(
        vec![Box::new(SerialReader {
            port: Arc::clone(&port),
        })],
        Box::new(SerialWriter { port }),
        None,
    )?)
}

fn pty_size(size: TerminalGridSize) -> PtySize {
    PtySize {
        rows: size.rows,
        cols: size.cols,
        pixel_width: size.cols.saturating_mul(size.cell_width_px),
        pixel_height: size.rows.saturating_mul(size.cell_height_px),
    }
}

/// Start one reader thread per input stream and return the shared transport
/// handle.  The writer remains on the session worker thread.
fn channel_transport(
    readers: Vec<Box<dyn Read + Send>>,
    writer: Box<dyn Write + Send>,
    cleanup: Option<Box<dyn FnOnce() + Send>>,
) -> io::Result<Transport> {
    let stop = Arc::new(AtomicBool::new(false));
    let (sender, incoming) =
        async_channel::bounded::<std::result::Result<Vec<u8>, String>>(128);
    for mut reader in readers {
        let sender = sender.clone();
        let stop = Arc::clone(&stop);
        thread::Builder::new()
            .name("termx-terminal-reader".to_owned())
            .spawn(move || {
                let mut buffer = [0_u8; 16 * 1024];
                while !stop.load(Ordering::Acquire) {
                    match reader.read(&mut buffer) {
                        Ok(0) => break,
                        Ok(count) => {
                            if sender
                                .send_blocking(Ok(buffer[..count].to_vec()))
                                .is_err()
                            {
                                break;
                            }
                        }
                        Err(error)
                            if matches!(
                                error.kind(),
                                io::ErrorKind::Interrupted
                                    | io::ErrorKind::WouldBlock
                                    | io::ErrorKind::TimedOut
                            ) =>
                        {
                            continue;
                        }
                        Err(error) => {
                            let _ = sender.send_blocking(Err(error.to_string()));
                            break;
                        }
                    }
                }
            })?;
    }
    drop(sender);
    Ok(Transport {
        incoming,
        writer,
        stop,
        cleanup,
        master: None,
        pending: VecDeque::with_capacity(MAX_PENDING_BYTES.min(16 * 1024)),
    })
}

struct SerialReader {
    port: Arc<Mutex<Box<dyn serialport::SerialPort>>>,
}

impl Read for SerialReader {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let mut port = self
            .port
            .lock()
            .map_err(|_| io::Error::other("serial port lock is poisoned"))?;
        port.read(buffer)
    }
}

struct SerialWriter {
    port: Arc<Mutex<Box<dyn serialport::SerialPort>>>,
}

impl Write for SerialWriter {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        let mut port = self
            .port
            .lock()
            .map_err(|_| io::Error::other("serial port lock is poisoned"))?;
        port.write(buffer)
    }

    fn flush(&mut self) -> io::Result<()> {
        let mut port = self
            .port
            .lock()
            .map_err(|_| io::Error::other("serial port lock is poisoned"))?;
        port.flush()
    }
}

// Minimal Telnet option negotiation.  Unknown options are refused, while IAC
// escaping and sub-negotiation are consumed so they never reach the VT parser.
const IAC: u8 = 255;
const DONT: u8 = 254;
const DO: u8 = 253;
const WONT: u8 = 252;
const WILL: u8 = 251;
const SB: u8 = 250;
const SE: u8 = 240;

struct TelnetReader {
    stream: TcpStream,
    response: TcpStream,
    raw: Vec<u8>,
    decoded: VecDeque<u8>,
}

impl TelnetReader {
    fn new(stream: TcpStream, response: TcpStream) -> Self {
        Self {
            stream,
            response,
            raw: Vec::new(),
            decoded: VecDeque::new(),
        }
    }

    fn decode(&mut self) -> io::Result<()> {
        let mut index = 0;
        while index < self.raw.len() {
            if self.raw[index] != IAC {
                self.decoded.push_back(self.raw[index]);
                index += 1;
                continue;
            }
            if index + 1 >= self.raw.len() {
                break;
            }
            let command = self.raw[index + 1];
            if command == IAC {
                self.decoded.push_back(IAC);
                index += 2;
                continue;
            }
            if matches!(command, WILL | WONT | DO | DONT) {
                if index + 2 >= self.raw.len() {
                    break;
                }
                let option = self.raw[index + 2];
                let reply = if matches!(command, WILL | WONT) { DONT } else { WONT };
                self.response.write_all(&[IAC, reply, option])?;
                self.response.flush()?;
                index += 3;
                continue;
            }
            if command == SB {
                let mut end = index + 2;
                let mut found = false;
                while end + 1 < self.raw.len() {
                    if self.raw[end] == IAC && self.raw[end + 1] == SE {
                        found = true;
                        break;
                    }
                    end += 1;
                }
                if !found {
                    break;
                }
                index = end + 2;
                continue;
            }
            index += 2;
        }
        self.raw.drain(..index);
        Ok(())
    }
}

impl Read for TelnetReader {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        if output.is_empty() {
            return Ok(0);
        }
        loop {
            if !self.decoded.is_empty() {
                let count = output.len().min(self.decoded.len());
                for slot in &mut output[..count] {
                    if let Some(byte) = self.decoded.pop_front() {
                        *slot = byte;
                    }
                }
                return Ok(count);
            }
            let mut raw = [0_u8; 2048];
            match self.stream.read(&mut raw) {
                Ok(0) => return Ok(0),
                Ok(count) => {
                    self.raw.extend_from_slice(&raw[..count]);
                    self.decode()?;
                }
                Err(error) => return Err(error),
            }
        }
    }
}

struct TelnetWriter {
    stream: TcpStream,
}

impl TelnetWriter {
    fn new(stream: TcpStream) -> Self {
        Self { stream }
    }
}

impl Write for TelnetWriter {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        let mut encoded = Vec::with_capacity(buffer.len());
        for &byte in buffer {
            encoded.push(byte);
            if byte == IAC {
                encoded.push(IAC);
            }
        }
        self.stream.write_all(&encoded)?;
        Ok(buffer.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.stream.flush()
    }
}
