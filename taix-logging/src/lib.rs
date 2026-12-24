use std::fs::{self, OpenOptions};
use std::io::{BufWriter, Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};


// ERROR (0) < WARN (1) < INFO (2) < DEBUG (3) < TRACE (4)

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Lvl(u8);

const E: Lvl = Lvl(0); const W: Lvl = Lvl(1);
const I: Lvl = Lvl(2); const D: Lvl = Lvl(3); const T: Lvl = Lvl(4);

impl Lvl {
    fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "error"|"Error"|"ERROR" => E, "warn"|"Warn"|"WARN" => W,
            "info"|"Info"|"INFO" => I, "debug"|"Debug"|"DEBUG" => D,
            "trace"|"Trace"|"TRACE" => T, _ => return None,
        })
    }
    fn from_tracing(l: &tracing::Level) -> Self {
        match *l {
            tracing::Level::ERROR => E,
            tracing::Level::WARN => W,
            tracing::Level::INFO => I,
            tracing::Level::DEBUG => D,
            _ => T,
        }
    }
    fn as_str(self) -> &'static str {
        match self.0 { 0 => "ERROR", 1 => "WARN", 2 => "INFO", 3 => "DEBUG", _ => "TRACE" }
    }
}


struct Rule { target: Option<String>, level: Lvl }

fn parse_rules(s: &str) -> Vec<Rule> {
    s.split(',').map(|s| s.trim()).filter(|s| !s.is_empty())
        .filter_map(|s| s.find('=').map_or(
            Lvl::parse(s).map(|l| Rule { target: None, level: l }),
            |p| Lvl::parse(s[p+1..].trim()).map(|l|
                Rule { target: Some(s[..p].trim().to_owned()), level: l }
            ),
        ))
        .collect()
}

fn match_lvl(rules: &[Rule], target: &str) -> Option<Lvl> {
    let mut best = None;
    for r in rules {
        if let Some(t) = &r.target {
            if target.starts_with(t) {
                match best {
                    None => best = Some((r.level, t.len())),
                    Some((_, bl)) if t.len() > bl => best = Some((r.level, t.len())),
                    _ => {}
                }
            }
        }
    }
    best.map(|(l, _)| l)
        .or_else(|| rules.iter().find(|r| r.target.is_none()).map(|r| r.level))
}


fn now() -> (u64, u32) {
    SystemTime::now().duration_since(UNIX_EPOCH)
        .map(|d| (d.as_secs(), d.subsec_millis()))
        .unwrap_or((0, 0))
}

/// Howard Hinnant 返回 (y, m, d)
fn ymd(secs: u64) -> (u64, u64, u64) {
    let z = (secs / 86400) as i64 + 719468;
    let era = (if z >= 0 { z } else { z - 146096 }) / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    (y as u64, m as u64, d as u64)
}


fn write_ts(w: &mut Vec<u8>, secs: u64, ms: u32) {
    let (y, m, d) = ymd(secs);
    let sec = secs % 86400;
    let h = sec / 3600; let mi = (sec % 3600) / 60; let s = sec % 60;
    let _ = write!(w, "{y:04}-{m:02}-{d:02}T{h:02}:{mi:02}:{s:02}.{ms:03}Z");
}


struct Visitor<'a>(&'a mut Vec<u8>);

impl<'a> tracing::field::Visit for Visitor<'a> {
    fn record_debug(&mut self, f: &tracing::field::Field, v: &dyn std::fmt::Debug) {
        if f.name() == "message" { let _ = write!(self.0, "{v:?}"); }
        else { let _ = write!(self.0, " {}={:?}", f.name(), v); }
    }
    fn record_str(&mut self, f: &tracing::field::Field, v: &str) {
        if f.name() == "message" { let _ = write!(self.0, "{v}"); }
        else { let _ = write!(self.0, " {}={}", f.name(), v); }
    }
    fn record_i64(&mut self, f: &tracing::field::Field, v: i64) {
        let _ = write!(self.0, " {}={}", f.name(), v);
    }
    fn record_u64(&mut self, f: &tracing::field::Field, v: u64) {
        let _ = write!(self.0, " {}={}", f.name(), v);
    }
    fn record_bool(&mut self, f: &tracing::field::Field, v: bool) {
        let _ = write!(self.0, " {}={}", f.name(), v);
    }
}

fn open_log(path: &std::path::Path, max_bytes: u64) -> Option<(std::fs::File, u64)> {
    let mut file = OpenOptions::new().create(true).write(true).open(path).ok()?;
    let mut size = file.metadata().map(|m| m.len()).unwrap_or(0);
    if max_bytes > 0 && size > max_bytes && file.set_len(0).is_ok() {
        size = 0;
    }
    file.seek(SeekFrom::End(0)).ok()?;
    Some((file, size))
}

struct Writer {
    file: Option<BufWriter<std::fs::File>>,
    log_dir: PathBuf,
    sync: bool,
    stdout: bool,
    max_bytes: u64,
    size: u64,
}

impl Writer {
    fn new(name: &str, dir: &std::path::Path, sync: bool, mut stdout: bool, max_bytes: u64) -> Self {
        let path = dir.join(format!("{name}.log"));
        let opened = fs::create_dir_all(dir)
            .ok()
            .and_then(|_| open_log(&path, max_bytes));
        let (file, size) = match opened {
            Some((f, size)) => (Some(BufWriter::new(f)), size),
            None => {
                eprintln!(
                    "[taix-logging] 日志不落盘（{} 不可写），仅输出到标准流",
                    path.display()
                );
                stdout = true;
                (None, 0)
            }
        };
        Writer {
            file, log_dir: dir.to_owned(), sync, stdout, max_bytes, size,
        }
    }
    fn write(&mut self, buf: &[u8], flush: bool) {
        if let Some(f) = self.file.as_mut() {
            if self.max_bytes > 0
                && self.size > 0
                && self.size.saturating_add(buf.len() as u64) > self.max_bytes
            {
                let _ = f.flush();
                let file = f.get_mut();
                if file.set_len(0).is_ok() {
                    let _ = file.seek(SeekFrom::Start(0));
                    self.size = 0;
                }
            }
            if f.write_all(buf).is_ok() {
                self.size += buf.len() as u64;
                if flush { let _ = f.flush(); }
            }
        }
        if self.stdout {
            let _ = std::io::stdout().lock().write_all(buf);
        }
    }
}


struct Buf(Vec<u8>);

impl Buf {
    /// Vec<u8> is reused across events to avoid repeated allocation
    fn with<R>(f: impl FnOnce(&mut Vec<u8>) -> R) -> R {
        std::thread_local! {
            static B: std::cell::RefCell<Buf> = const { std::cell::RefCell::new(Buf(Vec::new())) };
            static INIT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
        }
        INIT.with(|init| {
            if !init.replace(true) {
                B.with(|b| b.borrow_mut().0.reserve(256));
            }
        });
        B.with(|b| {
            let mut b = b.borrow_mut();
            b.0.clear();
            f(&mut b.0)
        })
    }
}


struct Sub { rules: Vec<Rule>, next_id: std::sync::atomic::AtomicU64 }

impl Sub {
    fn next_id(&self) -> tracing::Id {
        tracing::Id::from_u64(self.next_id.fetch_add(1, std::sync::atomic::Ordering::Relaxed).max(1))
    }
    fn is_enabled(&self, meta: &tracing::Metadata<'_>) -> bool {
        let el = Lvl::from_tracing(meta.level());
        match_lvl(&self.rules, meta.target()).map_or(false, |rl| el <= rl)
    }
}

impl tracing::Subscriber for Sub {
    fn enabled(&self, meta: &tracing::Metadata<'_>) -> bool {
        self.is_enabled(meta)
    }
    fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::Id { self.next_id() }
    fn record(&self, _: &tracing::Id, _: &tracing::span::Record<'_>) {}
    fn record_follows_from(&self, _: &tracing::Id, _: &tracing::Id) {}
    fn enter(&self, _: &tracing::Id) {}
    fn exit(&self, _: &tracing::Id) {}
    fn clone_span(&self, _id: &tracing::Id) -> tracing::Id { self.next_id() }
    fn drop_span(&self, _: tracing::Id) {}
    fn register_callsite(&self, meta: &'static tracing::Metadata<'static>) -> tracing::subscriber::Interest {
        if self.is_enabled(meta) {
            tracing::subscriber::Interest::always()
        } else {
            tracing::subscriber::Interest::never()
        }
    }
    fn event(&self, ev: &tracing::Event<'_>) {
        let mut guard = match LOGGER.get().and_then(|l| l.lock().ok()) { Some(g) => g, None => return };
        let w = &mut *guard;
        let meta = ev.metadata();
        let level = Lvl::from_tracing(meta.level());
        let flush = w.sync && (cfg!(debug_assertions) || level <= I);
        let (s, ms) = now();
        Buf::with(|buf| {
            write_ts(buf, s, ms);
            let _ = write!(buf, " {} {}: {}:{}",
                           level.as_str(),
                           meta.target(), meta.file().unwrap_or("?"), meta.line().unwrap_or(0));
            { let mut v = Visitor(buf); ev.record(&mut v); }
            buf.push(b'\n');
            w.write(buf, flush);
        });
    }
}


static LOGGER: OnceLock<Mutex<Writer>> = OnceLock::new();


pub enum PanicMode { LogOnly, SyncFile }

pub struct LoggingGuard;

impl Drop for LoggingGuard {
    fn drop(&mut self) {
        if let Some(l) = LOGGER.get() {
            if let Ok(mut g) = l.lock() {
                if let Some(f) = g.file.as_mut() { let _ = f.flush(); }
            }
        }
    }
}

pub fn log_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("TAIX_LOG_DIR") {
        return PathBuf::from(dir);
    }

    #[cfg(target_os = "windows")]
    {
        if let Some(dir) = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.join("Logs")))
        {
            return dir;
        }
        return PathBuf::from("Logs");
    }

    #[cfg(target_os = "macos")]
    {
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home).join("Library").join("Logs").join("Taix");
        }
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if let Some(state) = std::env::var_os("XDG_STATE_HOME") {
            return PathBuf::from(state).join("taix").join("logs");
        }
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home).join(".local").join("state").join("taix").join("logs");
        }
    }

    PathBuf::from("Logs")
}

pub fn active_log_dir() -> Option<PathBuf> {
    LOGGER
        .get()
        .and_then(|l| l.lock().ok())
        .map(|g| g.log_dir.clone())
}

pub fn init(name: &str, default_filter: &str, panic_mode: PanicMode, max_log_bytes: u64) -> LoggingGuard {
    let filter = std::env::var("RUST_LOG").unwrap_or_else(|_| default_filter.to_owned());
    let rules = parse_rules(&filter);

    let sync = matches!(panic_mode, PanicMode::SyncFile);
    let stdout = match std::env::var("TAIX_LOG_STDOUT") {
        Ok(value) => {
            let value = value.trim();
            !(value.is_empty()
                || value == "0"
                || value.eq_ignore_ascii_case("false")
                || value.eq_ignore_ascii_case("off"))
        }
        Err(_) => cfg!(debug_assertions),
    };
    let log_dir = log_dir();
    let writer = Writer::new(name, &log_dir, sync, stdout, max_log_bytes);
    let _ = LOGGER.set(Mutex::new(writer));
    let _ = tracing::subscriber::set_global_default(Sub { rules, next_id: std::sync::atomic::AtomicU64::new(1) });

    install_panic_hook(name, &log_dir, panic_mode, max_log_bytes);
    LoggingGuard
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truncates_when_exceeding_limit() {
        let dir = std::env::temp_dir().join(format!("taix-logging-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let mut w = Writer::new("test", &dir, true, false, 40);
        w.write(b"1234567890123456789012345678901234567890", true);
        assert_eq!(fs::metadata(dir.join("test.log")).unwrap().len(), 40);
        w.write(b"next\n", true);
        assert_eq!(fs::read_to_string(dir.join("test.log")).unwrap(), "next\n");
        let _ = fs::remove_dir_all(&dir);
    }
}


fn install_panic_hook(name: &str, log_dir: &std::path::Path, mode: PanicMode, max_log_bytes: u64) {
    let n = name.to_owned(); let d = log_dir.to_path_buf();
    match mode {
        PanicMode::LogOnly => {
            let prev = std::panic::take_hook();
            std::panic::set_hook(Box::new(move |info| {
                tracing::error!(target: "panic", "{info}");
                prev(info);
            }));
        }
        PanicMode::SyncFile => {
            std::panic::set_hook(Box::new(move |info| {
                let payload = info.payload().downcast_ref::<&str>()
                    .map(|s| s.to_string())
                    .or_else(|| info.payload().downcast_ref::<String>().cloned())
                    .unwrap_or_else(|| "Unknown panic payload".to_string());
                let loc = info.location()
                    .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
                    .unwrap_or_else(|| "unknown location".to_string());
                let (s, ms) = now();
                let buf = Buf::with(|buf| {
                    write_ts(buf, s, ms);
                    let _ = write!(buf, " ERROR {n}: PANIC at {loc}\n    payload: {payload}\n");
                    buf.clone()
                });
                let path = d.join(format!("{n}.log"));
                if let Some((mut f, size)) = open_log(&path, max_log_bytes) {
                    if max_log_bytes > 0
                        && size > 0
                        && size.saturating_add(buf.len() as u64) > max_log_bytes
                    {
                        if f.set_len(0).is_ok() {
                            let _ = f.seek(SeekFrom::Start(0));
                        }
                    }
                    let _ = f.write_all(&buf); let _ = f.flush();
                }
                let _ = std::io::stderr().write_all(&buf);
            }));
        }
    }
}


