//! The user's shell in a pseudoterminal and its grid (PNL-02): a PTY on macOS
//! and Linux, ConPTY on Windows. `alacritty_terminal` does both; here it is
//! translated to the types of `bc_engine::terminal`.
use alacritty_terminal::{
    Term,
    event::{Event, EventListener, WindowSize},
    event_loop::{EventLoop, EventLoopSender, Msg},
    grid::{Dimensions, Scroll as GridScroll},
    index::{Column, Line, Point, Side},
    selection::{Selection, SelectionType},
    sync::FairMutex,
    term::{Config, Osc52, TermMode, cell::Flags, viewport_to_point},
    tty::{self, Options, Shell},
    vte::ansi::{Color as AnsiColor, CursorShape as AnsiCursor, NamedColor, Rgb},
};
use anyhow::{Result, anyhow};
use bc_engine::{
    Workdir,
    terminal::{
        Color, Colors, Cursor, CursorShape, Ended, HISTORY, HISTORY_BYTES, Modes, Run, Screen,
        Scroll, Select, Size, Spot, Status, Style, Terminal, Terminals,
    },
};
use bc_i18n::platform as t;
use std::{
    path::PathBuf,
    sync::{Arc, Mutex, OnceLock, PoisonError, Weak},
    thread::JoinHandle,
};
use tokio::sync::watch;

/// What a cell takes in the grid.
const CELL: usize = size_of::<alacritty_terminal::term::cell::Cell>();

pub struct LocalTerminals;

struct Shared {
    status: watch::Sender<Status>,
    input: OnceLock<EventLoopSender>,
    size: Mutex<Size>,
    colors: Mutex<Colors>,
}

impl Shared {
    fn send(&self, message: Msg) {
        // Nobody listens once the shell has ended.
        if let Some(input) = self.input.get() {
            let _ = input.send(message);
        }
    }

    fn write(&self, bytes: Vec<u8>) {
        if !bytes.is_empty() {
            self.send(Msg::Input(bytes.into()));
        }
    }

    fn change(&self, change: impl FnOnce(&mut Status)) {
        self.status.send_modify(|status| {
            change(status);
            status.revision += 1;
        });
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Clone)]
struct Listener(Arc<Shared>);

impl EventListener for Listener {
    /// Called with the grid locked.
    fn send_event(&self, event: Event) {
        let shared = &self.0;
        match event {
            Event::Wakeup => shared.change(|_| {}),
            Event::Title(title) => shared.change(|s| s.title = Some(title)),
            Event::ResetTitle => shared.change(|s| s.title = None),
            Event::ChildExit(status) => shared.change(|s| {
                s.ended = Some(Ended {
                    code: status.code(),
                })
            }),
            Event::Exit => shared.change(|s| {
                s.ended.get_or_insert(Ended { code: None });
            }),
            Event::PtyWrite(text) => shared.write(text.into_bytes()),
            Event::ColorRequest(index, answer) => {
                let colors = *lock(&shared.colors);
                let found = match index {
                    0..16 => Some(colors.ansi[index]),
                    _ if index == NamedColor::Foreground as usize => Some(colors.foreground),
                    _ if index == NamedColor::Cursor as usize => Some(colors.foreground),
                    _ if index == NamedColor::Background as usize => Some(colors.background),
                    _ => None,
                };
                if let Some(color) = found {
                    let [_, r, g, b] = color.to_be_bytes();
                    shared.write(answer(Rgb { r, g, b }).into_bytes());
                }
            }
            Event::TextAreaSizeRequest(answer) => {
                let size = *lock(&shared.size);
                shared.write(answer(window_size(size)).into_bytes());
            }
            // The clipboard belongs to the user: a program, perhaps on another
            // computer, neither reads nor replaces it.
            Event::ClipboardStore(..) | Event::ClipboardLoad(..) => {}
            Event::Bell | Event::MouseCursorDirty | Event::CursorBlinkingChange => {}
        }
    }
}

fn window_size(size: Size) -> WindowSize {
    WindowSize {
        num_lines: size.rows,
        num_cols: size.columns,
        cell_width: size.cell.0,
        cell_height: size.cell.1,
    }
}

/// The grid counts its lines with the history.
struct Area(Size);

impl Dimensions for Area {
    fn total_lines(&self) -> usize {
        self.screen_lines()
    }
    fn screen_lines(&self) -> usize {
        self.0.rows.into()
    }
    fn columns(&self) -> usize {
        self.0.columns.into()
    }
}

/// A grid needs a place for a wide character.
fn at_least(size: Size) -> Size {
    Size {
        columns: size.columns.max(2),
        rows: size.rows.max(1),
        ..size
    }
}

fn config(columns: u16) -> Config {
    Config {
        scrolling_history: HISTORY.min(HISTORY_BYTES / (usize::from(columns) * CELL)),
        osc52: Osc52::Disabled,
        ..Config::default()
    }
}

/// The program and its arguments, and what to call it.
fn shell() -> (Shell, String) {
    #[cfg(windows)]
    {
        // Full paths: CreateProcess would look in the current folder, too.
        let found = ["pwsh.exe", "powershell.exe"]
            .iter()
            .find_map(|name| which::which_global(name).ok());
        if let Some(path) = found {
            let name = path.display().to_string();
            return (
                Shell::new(format!("\"{name}\""), vec!["-NoLogo".into()]),
                name,
            );
        }
        let command = std::env::var("COMSPEC").unwrap_or_else(|_| "cmd.exe".into());
        (Shell::new(format!("\"{command}\""), Vec::new()), command)
    }
    #[cfg(not(windows))]
    {
        let fallback = if cfg!(target_os = "macos") {
            "/bin/zsh"
        } else {
            "/bin/sh"
        };
        let path = std::env::var("SHELL")
            .ok()
            .filter(|path| path.starts_with('/'))
            .unwrap_or_else(|| fallback.into());
        // A login shell, as in other terminals on macOS: an application
        // started from the Dock has almost no PATH.
        (Shell::new(path.clone(), vec!["-l".into()]), path)
    }
}

fn environment() -> Vec<(&'static str, &'static str)> {
    let mut set = vec![
        ("TERM_PROGRAM", "BetterCode"),
        ("TERM_PROGRAM_VERSION", env!("CARGO_PKG_VERSION")),
        ("COLORTERM", "truecolor"),
    ];
    if cfg!(not(windows)) {
        set.push(("TERM", "xterm-256color"));
        // Started from the Dock there is none, and then letters such as „ą”
        // are not letters.
        let known = |name| std::env::var_os(name).is_some_and(|value| !value.is_empty());
        if !known("LANG") && !known("LC_ALL") && !known("LC_CTYPE") {
            set.push(if cfg!(target_os = "macos") {
                ("LC_CTYPE", "UTF-8")
            } else {
                ("LC_CTYPE", "C.UTF-8")
            });
        }
    }
    set
}

impl Terminals for LocalTerminals {
    fn open(&self, place: Workdir, size: Size) -> Result<Arc<dyn Terminal>> {
        let folder = crate::working_directory(&place)?;
        let (shell, name) = shell();
        Ok(start(shell, folder, size).map_err(|e| anyhow!(t::shell_not_started(&name, &e)))?)
    }
}

fn start(shell: Shell, folder: PathBuf, size: Size) -> Result<Arc<LocalTerminal>> {
    let size = at_least(size);
    let options = Options {
        shell: Some(shell),
        working_directory: Some(folder),
        drain_on_exit: true,
        env: environment()
            .into_iter()
            .map(|(name, value)| (name.to_owned(), value.to_owned()))
            .collect(),
        #[cfg(windows)]
        escape_args: true,
    };
    let shared = Arc::new(Shared {
        status: watch::Sender::new(Status::default()),
        input: OnceLock::new(),
        size: Mutex::new(size),
        colors: Mutex::default(),
    });
    let listener = Listener(shared.clone());
    let grid = Term::new(config(size.columns), &Area(size), listener.clone());
    let grid = Arc::new(FairMutex::new(grid));
    let pty = tty::new(&options, window_size(size), 0)?;
    #[cfg(unix)]
    let shell = pty.child().id();
    #[cfg(windows)]
    let shell = pty.child_watcher().pid().map_or(0, |id| id.get());
    let events = EventLoop::new(grid.clone(), listener, pty, true, false)?;
    let _ = shared.input.set(events.channel());
    // The thread ends with the shell, or when told to, and takes the PTY along.
    drop(events.spawn());
    let inner = Arc::new(Inner {
        shared,
        grid,
        shell,
        closed: Mutex::new(false),
    });
    let mut open = lock(&OPEN);
    open.retain(|known| known.strong_count() > 0);
    open.push(Arc::downgrade(&inner));
    Ok(Arc::new(LocalTerminal(inner)))
}

struct Inner {
    shared: Arc<Shared>,
    grid: Arc<FairMutex<Term<Listener>>>,
    shell: u32,
    closed: Mutex<bool>,
}

/// The shells to end with the application, and the threads ending some.
static OPEN: Mutex<Vec<Weak<Inner>>> = Mutex::new(Vec::new());
static ENDING: Mutex<Vec<JoinHandle<()>>> = Mutex::new(Vec::new());

/// Ends every shell and waits for it. The last thing before the process ends.
pub fn close_all() {
    let open = std::mem::take(&mut *lock(&OPEN));
    for inner in open.iter().filter_map(Weak::upgrade) {
        inner.close();
    }
    let ending = std::mem::take(&mut *lock(&ENDING));
    for thread in ending {
        let _ = thread.join();
    }
}

impl Inner {
    /// Ends the shell and what it started, in a thread of its own.
    fn close(&self) {
        if std::mem::replace(&mut *lock(&self.closed), true) {
            return;
        }
        let shared = self.shared.clone();
        #[cfg(unix)]
        let shell = self.shell;
        let ending = std::thread::spawn(move || {
            #[cfg(unix)]
            let left = processes::of(shell);
            // Closing the PTY tells the shell and its programs. Windows ends
            // what is still attached to the console itself.
            shared.send(Msg::Shutdown);
            #[cfg(unix)]
            processes::end(left);
        });
        let mut endings = lock(&ENDING);
        endings.retain(|thread| !thread.is_finished());
        endings.push(ending);
    }
}

struct LocalTerminal(Arc<Inner>);

impl Drop for LocalTerminal {
    fn drop(&mut self) {
        self.0.close();
    }
}

#[cfg(unix)]
mod processes {
    use rustix::process::{Pid, Signal, kill_process};
    use std::{
        collections::HashSet,
        process::{Command, Stdio},
        time::{Duration, Instant},
    };

    /// How long programs may take to end by themselves.
    const PATIENCE: Duration = Duration::from_millis(600);

    /// The start time tells a process from a later one with its number.
    #[derive(Clone, Debug, PartialEq, Eq, Hash)]
    pub struct Process {
        id: u32,
        started: String,
    }

    struct Row {
        process: Process,
        parent: u32,
        tty: String,
    }

    fn all() -> Vec<Row> {
        let listed = Command::new("/bin/ps")
            .args(["-axo", "pid=,ppid=,tty=,lstart="])
            .env("LC_ALL", "C")
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output();
        let text = listed.map(|o| o.stdout).unwrap_or_default();
        let text = String::from_utf8_lossy(&text);
        text.lines()
            .filter_map(|line| {
                let mut words = line.split_whitespace();
                Some(Row {
                    process: Process {
                        id: words.next()?.parse().ok()?,
                        started: String::new(),
                    },
                    parent: words.next()?.parse().ok()?,
                    tty: words.next()?.to_owned(),
                })
                .map(|mut row| {
                    row.process.started = words.collect::<Vec<_>>().join(" ");
                    row
                })
            })
            .collect()
    }

    /// The shell, everything in its terminal and everything below them.
    pub fn of(shell: u32) -> Vec<Process> {
        let rows = all();
        // Only our own child: the number may be someone else's by now.
        let me = std::process::id();
        let Some(first) = rows
            .iter()
            .find(|r| r.process.id == shell && r.parent == me)
        else {
            return Vec::new();
        };
        let in_terminal = |row: &Row| !row.tty.contains('?') && row.tty == first.tty;
        let mut found: HashSet<u32> = rows
            .iter()
            .filter(|row| row.process.id == shell || in_terminal(row))
            .map(|row| row.process.id)
            .collect();
        loop {
            let before = found.len();
            let below = rows.iter().filter(|row| found.contains(&row.parent));
            let below: Vec<u32> = below.map(|row| row.process.id).collect();
            found.extend(below);
            if found.len() == before {
                break;
            }
        }
        rows.into_iter()
            .map(|row| row.process)
            .filter(|process| found.contains(&process.id))
            .collect()
    }

    /// Whether a program of the shell has the terminal. Not one it started in
    /// the background: many shells keep helpers of their own there.
    pub fn busy(shell: u32) -> bool {
        let listed = Command::new("/bin/ps")
            .args(["-o", "ppid=,pgid=,tpgid=", "-p", &shell.to_string()])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output();
        let text = listed.map(|o| o.stdout).unwrap_or_default();
        let text = String::from_utf8_lossy(&text);
        let numbers: Vec<i64> = text
            .split_whitespace()
            .filter_map(|word| word.parse().ok())
            .collect();
        matches!(numbers[..], [parent, group, front]
            if parent == i64::from(std::process::id()) && front > 0 && front != group)
    }

    #[cfg(test)]
    pub fn runs(process: &Process) -> bool {
        all().iter().any(|row| row.process == *process)
    }

    /// Waits until they are gone; what does not listen is killed.
    pub fn end(processes: Vec<Process>) {
        if processes.is_empty() {
            return;
        }
        let left = || {
            let now: HashSet<Process> = all().into_iter().map(|row| row.process).collect();
            let left = processes.iter().filter(|p| now.contains(p));
            left.cloned().collect::<Vec<_>>()
        };
        let begun = Instant::now();
        while begun.elapsed() < PATIENCE {
            if left().is_empty() {
                return;
            }
            std::thread::sleep(Duration::from_millis(40));
        }
        for process in left() {
            if let Some(pid) = i32::try_from(process.id).ok().and_then(Pid::from_raw) {
                let _ = kill_process(pid, Signal::KILL);
            }
        }
    }
}

#[cfg(windows)]
mod processes {
    use winsafe::{HPROCESSLIST, co};

    /// Whether the shell has started something that still runs.
    pub fn busy(shell: u32) -> bool {
        let Ok(mut all) = HPROCESSLIST::CreateToolhelp32Snapshot(co::TH32CS::SNAPPROCESS, None)
        else {
            return false;
        };
        all.iter_processes().map_while(Result::ok).any(|process| {
            process.th32ParentProcessID == shell
                && !process.szExeFile().eq_ignore_ascii_case("conhost.exe")
        })
    }
}

impl LocalTerminal {
    fn point(grid: &Term<Listener>, spot: Spot) -> (Point, Side) {
        let row = usize::from(spot.row).min(grid.screen_lines() - 1);
        let column = usize::from(spot.column).min(grid.columns() - 1);
        let side = if spot.right { Side::Right } else { Side::Left };
        let point = viewport_to_point(
            grid.grid().display_offset(),
            Point::new(row, Column(column)),
        );
        (point, side)
    }
}

impl Terminal for LocalTerminal {
    fn busy(&self) -> bool {
        self.0.shared.status.borrow().ended.is_none()
            && self.0.shell != 0
            && processes::busy(self.0.shell)
    }

    fn status(&self) -> watch::Receiver<Status> {
        self.0.shared.status.subscribe()
    }

    fn write(&self, bytes: Vec<u8>) {
        self.0.shared.write(bytes);
    }

    fn resize(&self, size: Size) {
        let size = at_least(size);
        let before = std::mem::replace(&mut *lock(&self.0.shared.size), size);
        if before == size {
            return;
        }
        if (before.columns, before.rows) != (size.columns, size.rows) {
            let mut grid = self.0.grid.lock();
            grid.resize(Area(size));
            if before.columns != size.columns {
                grid.set_options(config(size.columns));
            }
        }
        if self.0.shared.status.borrow().ended.is_none() {
            self.0.shared.send(Msg::Resize(window_size(size)));
        }
    }

    fn scroll(&self, by: Scroll) {
        let mut grid = self.0.grid.lock();
        grid.scroll_display(match by {
            Scroll::Lines(lines) => GridScroll::Delta(lines),
            Scroll::Bottom => GridScroll::Bottom,
        });
    }

    fn select(&self, what: Select) {
        let mut grid = self.0.grid.lock();
        let (kind, spot) = match what {
            Select::Characters(spot) => (SelectionType::Simple, spot),
            Select::Word(spot) => (SelectionType::Semantic, spot),
            Select::Line(spot) => (SelectionType::Lines, spot),
            Select::To(spot) => {
                let (point, side) = Self::point(&grid, spot);
                if let Some(selection) = grid.selection.as_mut() {
                    selection.update(point, side);
                }
                return;
            }
            Select::All => {
                let first = Point::new(grid.topmost_line(), Column(0));
                let last = Point::new(grid.bottommost_line(), grid.last_column());
                let mut selection = Selection::new(SelectionType::Simple, first, Side::Left);
                selection.update(last, Side::Right);
                grid.selection = Some(selection);
                return;
            }
            Select::Nothing => {
                grid.selection = None;
                return;
            }
        };
        let (point, side) = Self::point(&grid, spot);
        grid.selection = Some(Selection::new(kind, point, side));
    }

    fn selected(&self) -> Option<String> {
        let text = self.0.grid.lock().selection_to_string();
        text.filter(|text| !text.is_empty())
    }

    fn set_colors(&self, colors: Colors) {
        *lock(&self.0.shared.colors) = colors;
    }

    fn screen(&self) -> Screen {
        screen(&self.0.grid.lock())
    }
}

/// The 256 colors without the first 16, which are the theme's.
fn indexed(index: u8) -> Color {
    let level = |step: u8| if step == 0 { 0 } else { 55 + step * 40 };
    match index {
        0..16 => Color::Ansi(index),
        16..232 => {
            let cube = index - 16;
            Color::Rgb(level(cube / 36), level(cube / 6 % 6), level(cube % 6))
        }
        _ => {
            let gray = 8 + (index - 232) * 10;
            Color::Rgb(gray, gray, gray)
        }
    }
}

fn color(color: AnsiColor) -> Color {
    match color {
        AnsiColor::Spec(Rgb { r, g, b }) => Color::Rgb(r, g, b),
        AnsiColor::Indexed(index) => indexed(index),
        AnsiColor::Named(name) => match name as usize {
            index @ 0..16 => Color::Ansi(index as u8),
            _ if name == NamedColor::Background => Color::Background,
            // The dim ones keep their color and are drawn dim.
            index
                if (NamedColor::DimBlack as usize..=NamedColor::DimWhite as usize)
                    .contains(&index) =>
            {
                Color::Ansi((index - NamedColor::DimBlack as usize) as u8)
            }
            _ => Color::Foreground,
        },
    }
}

fn screen(grid: &Term<Listener>) -> Screen {
    let content = grid.renderable_content();
    let mode = content.mode;
    let scrolled = content.display_offset;
    let mut rows: Vec<Vec<Run>> = vec![Vec::new(); grid.screen_lines()];
    // A program may redefine a color of the palette.
    let redefined = |color: Color| match color {
        Color::Ansi(index) => {
            content.colors[usize::from(index)].map_or(color, |Rgb { r, g, b }| Color::Rgb(r, g, b))
        }
        _ => color,
    };
    for indexed in content.display_iter {
        let (point, cell) = (indexed.point, indexed.cell);
        let flags = cell.flags;
        if flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
            continue;
        }
        let Some(row) = usize::try_from(point.line.0 + scrolled as i32)
            .ok()
            .and_then(|row| rows.get_mut(row))
        else {
            continue;
        };
        let wide = flags.contains(Flags::WIDE_CHAR);
        let (mut foreground, mut background) = (color(cell.fg), color(cell.bg));
        if flags.contains(Flags::INVERSE) {
            std::mem::swap(&mut foreground, &mut background);
        }
        let style = Style {
            foreground: redefined(foreground),
            background: redefined(background),
            bold: flags.contains(Flags::BOLD),
            italic: flags.contains(Flags::ITALIC),
            dim: flags.contains(Flags::DIM),
            underline: flags.intersects(Flags::ALL_UNDERLINES),
            strikeout: flags.contains(Flags::STRIKEOUT),
            selected: content.selection.is_some_and(|range| {
                let next = Point::new(point.line, point.column + 1);
                range.contains(point) || (wide && range.contains(next))
            }),
        };
        let hidden = flags.contains(Flags::HIDDEN) || cell.c.is_control();
        let character = if hidden { ' ' } else { cell.c };
        let marks = cell.zerowidth().filter(|_| !hidden).unwrap_or_default();
        let blank = character == ' ' && marks.is_empty();
        let column = point.column.0 as u16;
        if blank
            && style.background == Color::Background
            && !(style.selected || style.underline || style.strikeout)
            && row.last().is_none_or(|run| run.style != style)
        {
            continue;
        }
        let alone = wide || !marks.is_empty();
        match row.last_mut() {
            Some(run)
                if run.style == style
                    && run.column + run.columns == column
                    && !alone
                    // One character that takes two columns, or has marks.
                    && run.text.chars().count() == usize::from(run.columns) =>
            {
                run.text.push(character);
                run.columns += 1;
            }
            _ => row.push(Run {
                column,
                columns: if wide { 2 } else { 1 },
                text: std::iter::once(character)
                    .chain(marks.iter().copied())
                    .collect(),
                style,
            }),
        }
    }
    let shape = match content.cursor.shape {
        AnsiCursor::Hidden => None,
        AnsiCursor::Beam => Some(CursorShape::Beam),
        AnsiCursor::Underline => Some(CursorShape::Underline),
        AnsiCursor::Block | AnsiCursor::HollowBlock => Some(CursorShape::Block),
    };
    let Point {
        line: Line(line),
        column,
    } = content.cursor.point;
    let line = line + scrolled as i32;
    Screen {
        cursor: shape
            .filter(|_| (0..rows.len() as i32).contains(&line))
            .map(|shape| Cursor {
                column: column.0 as u16,
                row: line as u16,
                shape,
            }),
        history: grid.history_size(),
        scrolled,
        modes: Modes {
            cursor_keys: mode.contains(TermMode::APP_CURSOR),
            bracketed_paste: mode.contains(TermMode::BRACKETED_PASTE),
            whole_screen: mode.contains(TermMode::ALT_SCREEN),
            wheel_as_arrows: mode.contains(TermMode::ALT_SCREEN | TermMode::ALTERNATE_SCROLL),
            mouse: mode.intersects(TermMode::MOUSE_MODE) && mode.contains(TermMode::SGR_MOUSE),
        },
        rows,
    }
}

pub mod command;
#[cfg(test)]
#[path = "terminal_tests.rs"]
mod tests;
