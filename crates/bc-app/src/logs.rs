//! Application logs (DIA-01): what happened and when, never what was said.
//!
//! [`Logs`] is the process's `tracing` subscriber. It accepts events of this
//! application's crates only (the ACP library traces raw messages) and, of
//! those, only [`FIELDS`] with numbers or short plain names. Free text, also an
//! event's own message, is never even formatted, so a careless call cannot put
//! a conversation or a key on the disk.
//!
//! Lines go through a bounded buffer to a thread that writes them. When the
//! buffer is full a line is dropped and counted; the caller never waits.
use std::{
    fmt::Write as _,
    fs, io,
    io::Write as _,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
        mpsc::{Receiver, SyncSender, TrySendError, sync_channel},
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tracing::{
    Event, Level, Metadata, Subscriber,
    field::{Field, Visit},
    level_filters::LevelFilter,
    span,
};

/// Lines waiting for the disk.
const BUFFER: usize = 1024;
/// At most `FILES` files of `FILE_BYTES` each stay in the folder.
const FILE_BYTES: u64 = 1024 * 1024;
const FILES: usize = 5;
/// How long quitting or a crash waits for the last lines.
const FLUSH: Duration = Duration::from_secs(1);

/// Everything a line can say besides the time, level and crate.
const FIELDS: [&str; 17] = [
    "arch", "at", "code", "count", "deep", "event", "kind", "ms", "os", "outcome", "provider",
    "queued", "reason", "resumed", "run", "state", "thread",
];
/// Also allowed, but only as a version number.
const VERSION: &str = "version";
const REMOVED: &str = "[removed]";

enum Message {
    Line(String),
    Flush(SyncSender<()>),
}

/// A cheap handle to the writer.
#[derive(Clone)]
pub struct Logs {
    queue: SyncSender<Message>,
    lost: Arc<AtomicU64>,
}

/// Installs the log of this process, also for panics. A folder that cannot be
/// written only costs the lines; it is tried again for the next one.
pub fn start(dir: PathBuf) -> Logs {
    let (logs, writer) = channel(dir, BUFFER, FILE_BYTES, FILES);
    let spawned = std::thread::Builder::new()
        .name("bc-logs".into())
        .spawn(move || writer.run());
    if spawned.is_ok() && tracing::subscriber::set_global_default(logs.clone()).is_ok() {
        let last = logs.clone();
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |panic| {
            // The message can quote a conversation; the place cannot.
            let at = panic.location().map(|at| place(at.file(), at.line()));
            tracing::error!(event = "app.panicked", at = at.as_deref());
            last.flush();
            previous(panic);
        }));
    }
    logs
}

fn channel(dir: PathBuf, buffer: usize, limit: u64, keep: usize) -> (Logs, Writer) {
    let (queue, messages) = sync_channel(buffer);
    let lost = Arc::new(AtomicU64::new(0));
    let writer = Writer {
        files: Files { dir, limit, keep },
        messages,
        lost: lost.clone(),
    };
    (Logs { queue, lost }, writer)
}

/// File name and line, without the folders of the machine that built it.
fn place(file: &str, line: u32) -> String {
    let file = file.rsplit(['/', '\\']).next().unwrap_or_default();
    format!("{file}:{line}")
}

impl Logs {
    /// Waits, for a limited time, until everything logged so far is written.
    pub fn flush(&self) {
        let (done, written) = sync_channel(1);
        let deadline = Instant::now() + FLUSH;
        let mut message = Message::Flush(done);
        while let Err(TrySendError::Full(back)) = self.queue.try_send(message) {
            if Instant::now() >= deadline {
                return;
            }
            message = back;
            std::thread::sleep(Duration::from_millis(5));
        }
        let _ = written.recv_timeout(deadline.saturating_duration_since(Instant::now()));
    }

    fn push(&self, line: String) {
        if self.queue.try_send(Message::Line(line)).is_err() {
            self.lost.fetch_add(1, Ordering::Relaxed);
        }
    }
}

/// `engine` for `bc_engine::pump`; `None` for other people's crates.
fn source(target: &str) -> Option<&str> {
    let name = target.split("::").next()?;
    if name == "better_code" {
        return Some("app");
    }
    name.strip_prefix("bc_")
}

impl Subscriber for Logs {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        metadata.is_event()
            && *metadata.level() <= Level::INFO
            && source(metadata.target()).is_some()
    }

    fn max_level_hint(&self) -> Option<LevelFilter> {
        Some(LevelFilter::INFO)
    }

    fn event(&self, event: &Event<'_>) {
        let metadata = event.metadata();
        let Some(source) = source(metadata.target()) else {
            return;
        };
        let mut line = Line(start_of_line(*metadata.level(), source));
        event.record(&mut line);
        line.0.push('\n');
        self.push(line.0);
    }

    // Spans are not enabled, so nothing below is reached by our own code.
    fn new_span(&self, _: &span::Attributes<'_>) -> span::Id {
        span::Id::from_u64(1)
    }
    fn record(&self, _: &span::Id, _: &span::Record<'_>) {}
    fn record_follows_from(&self, _: &span::Id, _: &span::Id) {}
    fn enter(&self, _: &span::Id) {}
    fn exit(&self, _: &span::Id) {}
}

fn start_of_line(level: Level, source: &str) -> String {
    format!("{} {level:<5} {source}", utc(SystemTime::now()))
}

/// The filter: turns an event's fields into text.
struct Line(String);

impl Line {
    fn add(&mut self, field: &Field, value: std::fmt::Arguments<'_>) {
        let _ = write!(self.0, " {}={value}", field.name());
    }

    fn number(&mut self, field: &Field, value: std::fmt::Arguments<'_>) {
        if FIELDS.contains(&field.name()) {
            self.add(field, value);
        }
    }
}

impl Visit for Line {
    /// Messages, errors and `?`/`%` values: text nobody has checked.
    fn record_debug(&mut self, _: &Field, _: &dyn std::fmt::Debug) {}

    fn record_str(&mut self, field: &Field, value: &str) {
        let known = match field.name() {
            VERSION => value.len() <= 20 && value.starts_with(|c: char| c.is_ascii_digit()),
            name if FIELDS.contains(&name) => true,
            _ => return,
        };
        if known && plain(value) {
            self.add(field, format_args!("{value}"));
        } else {
            self.add(field, format_args!("{REMOVED}"));
        }
    }

    fn record_i64(&mut self, field: &Field, value: i64) {
        self.number(field, format_args!("{value}"));
    }

    fn record_u64(&mut self, field: &Field, value: u64) {
        self.number(field, format_args!("{value}"));
    }

    /// Thread and turn ids, as `state.db` writes them.
    fn record_u128(&mut self, field: &Field, value: u128) {
        self.number(field, format_args!("{value:032x}"));
    }

    fn record_bool(&mut self, field: &Field, value: bool) {
        self.number(field, format_args!("{value}"));
    }
}

/// A short name like `permission_denied` or `view.rs:120`, and nothing that
/// looks like a credential.
fn plain(value: &str) -> bool {
    let shape = (1..=40).contains(&value.len())
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.:".contains(&b));
    let opaque = value
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|part| {
            let digits = part.bytes().any(|b| b.is_ascii_digit());
            let letters = part.bytes().any(|b| b.is_ascii_alphabetic());
            part.len() >= 20 || (part.len() >= 10 && digits && letters)
        });
    let lower = value.to_ascii_lowercase();
    let prefixed = [
        "sk-",
        "pk-",
        "ghp_",
        "gho_",
        "github_pat_",
        "xox",
        "akia",
        "aiza",
        "eyj",
    ]
    .iter()
    .any(|prefix| lower.starts_with(prefix));
    shape && !opaque && !prefixed
}

/// `2026-12-15T16:02:03.456Z`.
fn utc(time: SystemTime) -> String {
    let since = time.duration_since(UNIX_EPOCH).unwrap_or_default();
    let (days, rest) = (since.as_secs() / 86_400, since.as_secs() % 86_400);
    // Days to a civil date, with years starting in March so that a leap day
    // comes last (H. Hinnant, "chrono-Compatible Low-Level Date Algorithms").
    let shifted = days + 719_468;
    let (era, day) = (shifted / 146_097, shifted % 146_097);
    let year = (day - day / 1460 + day / 36_524 - day / 146_096) / 365;
    let day = day - (365 * year + year / 4 - year / 100);
    let month = (5 * day + 2) / 153;
    let date = day - (153 * month + 2) / 5 + 1;
    let month = if month < 10 { month + 3 } else { month - 9 };
    let year = era * 400 + year + u64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{date:02}T{:02}:{:02}:{:02}.{:03}Z",
        rest / 3600,
        rest / 60 % 60,
        rest % 60,
        since.subsec_millis()
    )
}

struct Writer {
    files: Files,
    messages: Receiver<Message>,
    lost: Arc<AtomicU64>,
}

impl Writer {
    fn run(self) {
        while let Ok(message) = self.messages.recv() {
            match message {
                Message::Line(line) => self.write(&line),
                Message::Flush(done) => {
                    let _ = done.send(());
                }
            }
        }
    }

    fn write(&self, line: &str) {
        let lost = self.lost.swap(0, Ordering::Relaxed);
        if lost > 0 {
            let start = start_of_line(Level::WARN, "app");
            let note = format!("{start} event=logs.dropped count={lost}\n");
            if self.files.append(note.as_bytes()).is_err() {
                self.lost.fetch_add(lost, Ordering::Relaxed);
            }
        }
        if self.files.append(line.as_bytes()).is_err() {
            self.lost.fetch_add(1, Ordering::Relaxed);
        }
    }
}

/// `better-code.log` and the older `better-code.1.log`, `better-code.2.log`…
struct Files {
    dir: PathBuf,
    limit: u64,
    keep: usize,
}

impl Files {
    fn path(&self, age: usize) -> PathBuf {
        self.dir.join(match age {
            0 => "better-code.log".to_owned(),
            age => format!("better-code.{age}.log"),
        })
    }

    /// Opens the file for every line: they are rare, the user may delete the
    /// folder at any time, and a second instance may have rotated the files.
    fn append(&self, line: &[u8]) -> io::Result<()> {
        private_dir(&self.dir)?;
        let mut file = open(&self.path(0))?;
        if file.metadata()?.len() + line.len() as u64 > self.limit {
            drop(file);
            self.rotate()?;
            file = open(&self.path(0))?;
        }
        file.write_all(line)
    }

    fn rotate(&self) -> io::Result<()> {
        for age in (1..self.keep).rev() {
            // Replaces the older file. One that is missing or held open by
            // another program must not stop the rest.
            let _ = fs::rename(self.path(age - 1), self.path(age));
        }
        // Still there if it could not be renamed: the limit matters more.
        match fs::File::options()
            .write(true)
            .truncate(true)
            .open(self.path(0))
        {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }
}

/// Only this user can read the folder and files. Windows profiles are private.
fn private_dir(dir: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(dir)
}

fn open(path: &Path) -> io::Result<fs::File> {
    let mut options = fs::File::options();
    options.append(true).create(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tracing::{error, info, subscriber::with_default};

    /// What `act` leaves on the disk, oldest file first.
    fn logged(limit: u64, act: impl FnOnce()) -> Vec<String> {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("logs");
        let (logs, writer) = channel(folder.clone(), BUFFER, limit, 3);
        let thread = std::thread::spawn(move || writer.run());
        with_default(logs, act);
        // The last sender is gone.
        thread.join().unwrap();
        read(&folder)
    }

    fn read(folder: &Path) -> Vec<String> {
        let files = Files {
            dir: folder.to_owned(),
            limit: 0,
            keep: 0,
        };
        let found: Vec<_> = (0..20)
            .rev()
            .filter_map(|age| fs::read_to_string(files.path(age)).ok())
            .collect();
        let all = fs::read_dir(folder).map_or(0, |entries| entries.count());
        assert_eq!(found.len(), all, "unexpected files");
        found
    }

    #[test]
    fn keys_tokens_and_free_text_never_reach_the_file() {
        const SECRETS: [&str; 8] = [
            "sk-ant-api03-fake",
            "ghp_fakefakefake",
            "eyJhbGciOi.fake.token",
            "Bearer fake",
            "a1b2c3d4e5f6",
            "AbcdefghijklmnopqrstuvwxyZ",
            "Please fix the login page",
            "Zażółć",
        ];
        let text = logged(FILE_BYTES, || {
            for secret in SECRETS {
                // Formatted and structured, under unknown and known names.
                error!("failed: {secret}");
                error!(event = "test.unknown", prompt = secret, token = secret);
                error!(event = "test.debug", kind = ?secret, reason = %secret);
                error!(event = "test.known", kind = secret, version = secret);
                let error = io::Error::other(secret);
                error!(
                    event = "test.error",
                    kind = &error as &(dyn std::error::Error + 'static)
                );
                // The ACP library traces whole messages.
                error!(target: "agent_client_protocol::jsonrpc", event = secret);
                tracing::debug!(event = "test.debug_level", kind = "detail");
            }
            error!(event = "test.number", prompt = 4242, api_key = true);
            info!(
                event = "test.last",
                provider = "kilo",
                run = 255u128,
                ms = 7u64
            );
        })
        .concat();
        for secret in SECRETS {
            for word in secret.split(' ') {
                assert!(!text.contains(word), "{word} in {text}");
            }
        }
        assert!(!text.contains("4242") && !text.contains("api_key"));
        assert!(!text.contains("test.debug_level"));
        let known = "ERROR app event=test.known kind=[removed] version=[removed]\n";
        assert_eq!(text.matches(known).count(), SECRETS.len());
        let id = format!("{:032x}", 255);
        let last = format!("INFO  app event=test.last provider=kilo run={id} ms=7\n");
        assert!(text.ends_with(&last), "{text}");
    }

    #[test]
    fn the_names_we_log_pass_the_filter() {
        for name in [
            "session.opening",
            "permission_denied",
            "0.4.0",
            "x86_64",
            "aarch64",
            "attachments.rs:1204",
        ] {
            assert!(plain(name), "{name}");
        }
        assert_eq!(place(r"C:\Users\jan\src\view.rs", 12), "view.rs:12");
        assert_eq!(place("/Users/jan/src/view.rs", 12), "view.rs:12");
        assert_eq!(source("bc_engine::pump"), Some("engine"));
        assert_eq!(source("better_code"), Some("app"));
        assert_eq!(source("hyper::client"), None);
    }

    #[test]
    fn rotation_bounds_the_folder_and_keeps_the_newest_lines() {
        const LIMIT: u64 = 2000;
        let files = logged(LIMIT, || {
            for count in 0..500u64 {
                info!(event = "test.line", count);
            }
        });
        assert_eq!(files.len(), 3);
        assert!(files.iter().all(|file| file.len() as u64 <= LIMIT));
        let counts: Vec<u64> = files
            .concat()
            .lines()
            .map(|line| line.rsplit('=').next().unwrap().parse().unwrap())
            .collect();
        let first = counts[0];
        assert!(first > 0);
        assert_eq!(counts, (first..500).collect::<Vec<_>>());
    }

    #[test]
    fn a_folder_that_cannot_rotate_stays_within_the_limit() {
        let dir = tempfile::tempdir().unwrap();
        let files = Files {
            dir: dir.path().to_owned(),
            limit: 100,
            keep: 2,
        };
        // A folder in the place of the older file refuses the rename.
        fs::create_dir_all(files.path(1).join("taken")).unwrap();
        for _ in 0..50 {
            files.append(b"0123456789\n").unwrap();
            assert!(fs::metadata(files.path(0)).unwrap().len() <= 100);
        }
    }

    #[test]
    fn a_full_buffer_drops_lines_without_waiting_and_counts_them() {
        let dir = tempfile::tempdir().unwrap();
        let (logs, writer) = channel(dir.path().to_owned(), 4, FILE_BYTES, 3);
        // Nobody writes yet.
        with_default(logs, || {
            for count in 0..10u64 {
                info!(event = "test.line", count);
            }
        });
        writer.run();
        let text = read(dir.path()).concat();
        assert_eq!(text.matches("event=test.line").count(), 4);
        assert_eq!(text.matches("event=logs.dropped count=6\n").count(), 1);
    }

    #[test]
    fn writing_goes_on_after_the_folder_was_deleted() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("logs");
        let (logs, writer) = channel(folder.clone(), BUFFER, FILE_BYTES, 3);
        let thread = std::thread::spawn(move || writer.run());
        with_default(logs.clone(), || info!(event = "test.before"));
        logs.flush();
        assert!(read(&folder).concat().contains("test.before"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(&folder), 0o700);
            assert_eq!(mode(&folder.join("better-code.log")), 0o600);
        }
        fs::remove_dir_all(&folder).unwrap();
        with_default(logs.clone(), || info!(event = "test.after"));
        drop(logs);
        thread.join().unwrap();
        assert!(read(&folder).concat().contains("test.after"));
    }

    #[test]
    fn times_are_utc() {
        for (seconds, text) in [
            (0, "1970-01-01T00:00:00.007Z"),
            (951_782_400, "2000-02-29T00:00:00.007Z"),
            (1_735_689_599, "2024-12-31T23:59:59.007Z"),
            (1_772_323_200, "2026-03-01T00:00:00.007Z"),
        ] {
            let time = UNIX_EPOCH + Duration::from_millis(seconds * 1000 + 7);
            assert_eq!(utc(time), text);
        }
    }
}
