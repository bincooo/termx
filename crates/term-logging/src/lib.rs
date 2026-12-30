//! Application event logging; terminal input/output and credentials are never logged here.
use chrono::Local;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LogLevel {
    Off,
    Error,
    Warn,
    #[default]
    Info,
    Debug,
    Trace,
}
impl LogLevel {
    pub const ALL: [Self; 6] = [
        Self::Off,
        Self::Error,
        Self::Warn,
        Self::Info,
        Self::Debug,
        Self::Trace,
    ];
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Error => "Error",
            Self::Warn => "Warn",
            Self::Info => "Info",
            Self::Debug => "Debug",
            Self::Trace => "Trace",
        }
    }
    #[must_use]
    pub const fn allows(self, event: Self) -> bool {
        !matches!(self, Self::Off) && !matches!(event, Self::Off) && (event as u8) <= (self as u8)
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LogFormat {
    #[default]
    Text,
    Json,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LogForm {
    #[serde(skip)]
    pub config_dir: PathBuf,
    pub level: LogLevel,
    pub format: LogFormat,
    pub max_size_mb: u32,
    pub keep: u32,
}
impl Default for LogForm {
    fn default() -> Self {
        Self {
            config_dir: PathBuf::new(),
            level: LogLevel::Info,
            format: LogFormat::Text,
            max_size_mb: 10,
            keep: 3,
        }
    }
}
impl LogForm {
    pub fn validate(&self) -> io::Result<()> {
        if self.max_size_mb > 1024 || self.keep > 20 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Log size must be 0-1024 MB and retained files 0-20",
            ));
        }
        Ok(())
    }
}

pub struct AppLogger {
    pub f_log: LogForm,
}
impl AppLogger {
    /// Load existing settings. Invalid settings are reported instead of silently overwritten.
    pub fn load(config_dir: PathBuf) -> io::Result<Self> {
        let mut f_log = match fs::read(config_dir.join("setting.json")) {
            Ok(bytes) => serde_json::from_slice::<LogForm>(&bytes)
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => LogForm::default(),
            Err(e) => return Err(e),
        };
        f_log.config_dir = config_dir;
        f_log.validate()?;
        Ok(Self { f_log })
    }
    /// Load settings, preferring an already-migrated `settings.json` `log` section
    /// over the legacy standalone `setting.json` file.
    pub fn load_preferred(config_dir: PathBuf, preferred: Option<LogForm>) -> io::Result<Self> {
        let Some(mut f_log) = preferred else {
            return Self::load(config_dir);
        };
        f_log.config_dir = config_dir;
        f_log.validate()?;
        Ok(Self { f_log })
    }
    #[must_use]
    pub fn default_for(config_dir: PathBuf) -> Self {
        Self {
            f_log: LogForm {
                config_dir,
                ..LogForm::default()
            },
        }
    }
    #[must_use]
    pub fn default_log_path(&self) -> PathBuf {
        self.f_log.config_dir.join("logs").join(dated_log_filename())
    }
    /// Build a log file path in a user-selected directory with the dated
    /// default file name.
    pub fn path_in_selected_directory(
        &self,
        f_log: &LogForm,
        directory: &Path,
    ) -> io::Result<String> {
        f_log.validate()?;
        if !directory.is_absolute() || !directory.is_dir() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Please choose a valid absolute directory",
            ));
        }
        let path = directory.join(dated_log_filename());
        path.to_str().map(str::to_owned).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "Directory name cannot be represented as text",
            )
        })
    }
    /// Validate the destination before atomically replacing the on-disk settings.
    /// Validate the destination before atomically replacing the on-disk settings
    /// (legacy `setting.json`; apps that migrated to `settings.json` should
    /// use [`Self::configure_with`]).
    pub fn configure(&mut self, f_log: LogForm) -> io::Result<()> {
        self.configure_with(f_log, |f_log| Self::write_legacy_form(f_log))
    }
    /// Validate the destination, create the log file, then persist through `persist`
    /// (the app writes the `settings.json` `log` section) and apply `f_log`.
    pub fn configure_with<F>(&mut self, mut f_log: LogForm, persist: F) -> io::Result<()>
    where
        F: FnOnce(&LogForm) -> io::Result<()>,
    {
        f_log.config_dir = self.f_log.config_dir.clone();
        f_log.validate()?;
        let path = self.default_log_path();
        let parent = path.parent().ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "Log file path is invalid")
        })?;
        fs::create_dir_all(parent)?;
        let _ = open_append(&path)?;
        persist(&f_log)?;
        self.f_log = f_log;
        Ok(())
    }
    fn write_legacy_form(f_log: &LogForm) -> io::Result<()> {
        let config_dir = &f_log.config_dir;
        fs::create_dir_all(config_dir)?;
        let temp = config_dir.join(format!(".setting-{}.tmp", std::process::id()));
        let result: io::Result<()> = (|| {
            let mut f = create_private(&temp, true)?;
            serde_json::to_writer_pretty(&mut f, f_log).map_err(io::Error::other)?;
            f.write_all(b"\n")?;
            f.sync_all()?;
            fs::rename(&temp, config_dir.join("setting.json"))?;
            Ok(())
        })();
        if result.is_err() {
            let _ = fs::remove_file(&temp);
        }
        result
    }
    pub fn record(&self, level: LogLevel, target: &str, message: &str) -> io::Result<()> {
        if !self.f_log.level.allows(level) {
            return Ok(());
        }
        let path = self.default_log_path();
        let parent = path
            .parent()
            .ok_or_else(|| io::Error::other("invalid log path"))?;
        fs::create_dir_all(parent)?;
        let now = Local::now();
        let level_name = level.label().to_ascii_uppercase();
        let clean = |v: &str| v.replace('\r', "\\r").replace('\n', "\\n");
        let line = match self.f_log.format {
            LogFormat::Text => format!(
                "{} {:5} [{}] {}\n",
                now.format("%Y-%m-%d %H:%M:%S%.3f"),
                level_name,
                clean(target),
                clean(message)
            ),
            LogFormat::Json => format!(
                "{}\n",
                serde_json::json!({"time": now.to_rfc3339(), "level": level_name, "target": target, "message": message})
            ),
        };
        let current = fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        let cap = u64::from(self.f_log.max_size_mb) * 1024 * 1024;
        if cap > 0 && current > 0 && current.saturating_add(line.len() as u64) > cap {
            rotate(&path, self.f_log.keep)?;
        }
        let mut file = open_append(&path)?;
        file.write_all(line.as_bytes())
    }
}
fn dated_log_filename() -> String {
    format!("{}-termx.log", Local::now().format("%Y-%m-%d"))
}
fn suffix(path: &Path, n: u32) -> PathBuf {
    let mut s = path.as_os_str().to_os_string();
    s.push(format!(".{n}"));
    PathBuf::from(s)
}
fn rotate(path: &Path, keep: u32) -> io::Result<()> {
    if keep == 0 {
        let _ = create_private(path, true)?;
        return Ok(());
    }
    for n in (1..keep).rev() {
        let source = suffix(path, n);
        if source.exists() {
            fs::rename(source, suffix(path, n + 1))?;
        }
    }
    if path.exists() {
        fs::rename(path, suffix(path, 1))?;
    }
    Ok(())
}
fn open_append(path: &Path) -> io::Result<fs::File> {
    let mut opts = fs::OpenOptions::new();
    opts.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    opts.open(path)
}
fn create_private(path: &Path, truncate: bool) -> io::Result<fs::File> {
    let mut opts = fs::OpenOptions::new();
    opts.create(true).write(true).truncate(truncate);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    opts.open(path)
}

/// Install a best-effort panic report, independent of the configurable event logger.
///
/// Reports omit panic payloads, which can contain terminal data or credentials. Rust panics
/// are reported before unwinding or aborting; signals and process termination cannot generally
/// be reported here. The previous hook is retained for normal stderr diagnostics.
pub fn install_panic_reporter(config_dir: PathBuf) {
    use std::sync::atomic::{AtomicBool, Ordering};
    static RECORDING: AtomicBool = AtomicBool::new(false);
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if !RECORDING.swap(true, Ordering::AcqRel) {
            if let Err(error) = write_panic_report(&config_dir, info) {
                let _ = writeln!(
                    io::stderr().lock(),
                    "TermX could not write its panic report: {error}"
                );
            }
            RECORDING.store(false, Ordering::Release);
        }
        previous(info);
    }));
}

fn write_panic_report(config_dir: &Path, info: &std::panic::PanicHookInfo<'_>) -> io::Result<()> {
    let dir = config_dir.join("logs");
    fs::create_dir_all(&dir)?;
    let path = dir.join("crash.log");
    // A small independent bound even if ordinary event logging is disabled or configured elsewhere.
    if fs::metadata(&path)
        .map(|m| m.len() >= 2 * 1024 * 1024)
        .unwrap_or(false)
    {
        rotate(&path, 3)?;
    }
    let mut file = open_append(&path)?;
    writeln!(
        file,
        "{} ERROR [panic] process={} thread={:?}",
        Local::now().to_rfc3339(),
        std::process::id(),
        std::thread::current().id()
    )?;
    if let Some(location) = info.location() {
        writeln!(
            file,
            "location: {}:{}:{}",
            location.file(),
            location.line(),
            location.column()
        )?;
    }
    writeln!(
        file,
        "panic payload omitted to protect terminal data and credentials"
    )?;
    writeln!(
        file,
        "backtrace:\n{}",
        std::backtrace::Backtrace::force_capture()
    )?;
    writeln!(file, "--- end panic report ---")?;
    file.sync_data()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn temp() -> PathBuf {
        let p = std::env::temp_dir().join(format!(
            "termx-log-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn selected_directory_uses_dated_filename() {
        let dir = temp();
        let log = AppLogger::default_for(dir.clone());
        let f_log = LogForm::default();
        assert_eq!(
            log.path_in_selected_directory(&f_log, &dir).unwrap(),
            dir.join(dated_log_filename()).to_str().unwrap()
        );
        assert!(
            log.path_in_selected_directory(&f_log, Path::new("relative"))
                .is_err()
        );
        assert!(
            log.path_in_selected_directory(&f_log, &dir.join("missing"))
                .is_err()
        );
        fs::remove_dir_all(dir).unwrap();
    }
}
