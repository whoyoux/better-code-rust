//! Both ends of the helper process. Apple's private libraries work only in the
//! helper, so their crash or their silence cannot take the window along.
//!
//! The helper is this same program started with `HELPER`. Commands go to its
//! standard input and events come from its standard output. Pictures are shared
//! memory (`IOSurface`) sent through a Mach port that no other process gets.
//! The helper owns three of them, so a slow window delays pictures instead of
//! collecting them.
use crate::{End, Event, Input, Link, Missing, Orientation, Phase, Session};
use futures::channel::mpsc;
use objc2_core_foundation::CFRetained;
use objc2_core_video::CVPixelBuffer;
use std::{
    ffi::{CString, OsString, c_char, c_int},
    fs::File,
    io::{self, Read as _, Write as _},
    os::fd::FromRawFd as _,
    os::unix::ffi::OsStringExt as _,
    path::Path,
    process::exit,
    ptr::{NonNull, null, null_mut},
    sync::{
        Arc, Condvar, Mutex, MutexGuard, Weak,
        atomic::{AtomicBool, Ordering::Relaxed},
        mpsc as queue,
    },
    thread,
    time::{Duration, Instant},
};

/// Commands that wait for the helper. A drag makes at most 120 in a second.
const WAITING: usize = 256;

/// How long the helper may take.
#[derive(Clone, Copy)]
struct Patience {
    /// To load Apple's libraries and find the device. The first time after a
    /// start of the Mac takes a few seconds.
    opening: Duration,
    /// To let go of the keys and end.
    farewell: Duration,
}
const PATIENCE: Patience = Patience {
    opening: Duration::from_secs(40),
    farewell: Duration::from_millis(1500),
};

#[repr(C)]
struct Child {
    pid: i32,
    input: c_int,
    output: c_int,
    pictures: u32,
}

#[repr(C)]
struct Picture {
    buffer: *mut CVPixelBuffer,
    number: u32,
    width: u32,
    height: u32,
    turn: u32,
    age: f64,
}

// `native/host.m` and `native/helper.m`.
unsafe extern "C" {
    fn bc_spawn(
        arguments: *const *const c_char,
        environment: *const *const c_char,
        child: *mut Child,
    ) -> c_int;
    fn bc_receive(port: u32, picture: *mut Picture) -> c_int;
    fn bc_close_port(port: u32);
    fn bc_simulator_helper(
        developer: *const c_char,
        udid: *const c_char,
        modern_input: bool,
    ) -> c_int;
}

// From the system library.
unsafe extern "C" {
    fn kill(pid: i32, signal: c_int) -> c_int;
    fn waitpid(pid: i32, status: *mut c_int, options: c_int) -> i32;
}
const SIGKILL: c_int = 9;
const WNOHANG: c_int = 1;

/// The answers of `bc_receive`.
const PICTURE: c_int = 0;
const NO_SENDER: c_int = 1;

/// Third argument: leave CoreDevice alone. Touches still work without it.
const OLD_INPUT: &str = "--old-input";
/// A helper broke while it was opening CoreDevice, the part that depends most
/// on the version of Xcode. The next ones do not try.
static AVOID_CORE_DEVICE: AtomicBool = AtomicBool::new(false);

/// The whole life of the helper process. `arguments` are those after `HELPER`.
pub fn run_helper(arguments: impl Iterator<Item = OsString>) -> ! {
    let mut arguments = arguments.filter_map(|one| CString::new(one.into_vec()).ok());
    let (Some(developer), Some(udid)) = (arguments.next(), arguments.next()) else {
        exit(1);
    };
    let modern = arguments.next().is_none();
    // SAFETY: both are valid C strings for the whole call. The function runs
    // once, in a process that does nothing else.
    exit(unsafe { bc_simulator_helper(developer.as_ptr(), udid.as_ptr(), modern) })
}

/// One command as `BcCommand` in `native/protocol.h`.
fn command(kind: u32, a: u32, b: u32, x: f64, y: f64) -> [u8; 32] {
    let mut bytes = [0; 32];
    for (at, word) in [kind, a, b].into_iter().enumerate() {
        bytes[at * 4..][..4].copy_from_slice(&word.to_ne_bytes());
    }
    bytes[16..24].copy_from_slice(&x.to_ne_bytes());
    bytes[24..].copy_from_slice(&y.to_ne_bytes());
    bytes
}

const FREE: u32 = 6;

fn encode(input: Input) -> [u8; 32] {
    match input {
        Input::Touch { phase, x, y } => {
            let phase = match phase {
                Phase::Down => 0,
                Phase::Move => 1,
                Phase::Up => 2,
            };
            command(1, phase, 0, x, y)
        }
        Input::Key { usage, down } => command(2, usage.into(), down.into(), 0., 0.),
        Input::Rotate(to) => {
            let to = match to {
                Orientation::Upright => 1,
                Orientation::UpsideDown => 2,
                Orientation::Left => 3,
                Orientation::Right => 4,
            };
            command(3, to, 0, 0., 0.)
        }
        Input::Show { width, height } => command(4, width, height, 0., 0.),
        Input::Hide => command(5, 0, 0, 0., 0.),
    }
}

/// Not an event for the window.
const SETTLED: u32 = 6;

/// An event as `BcEvent` in `native/protocol.h`.
fn decode(bytes: [u8; 16]) -> Option<Event> {
    let word = |at: usize| u32::from_ne_bytes(bytes[at * 4..][..4].try_into().unwrap());
    Some(match (word(0), word(1)) {
        (1, _) => Event::Ready,
        (2, 1) => Event::Missing(Missing::Touch),
        (2, 2) => Event::Missing(Missing::Keyboard),
        (2, 3) => Event::Missing(Missing::Rotation),
        (7, 1) => Event::Back(Missing::Touch),
        (7, 2) => Event::Back(Missing::Keyboard),
        (7, 3) => Event::Back(Missing::Rotation),
        (3, _) => Event::Dark,
        (4, _) => Event::Ended(End::Off),
        (5, 1) => Event::Ended(End::NoFrameworks),
        (5, 2 | 3) => Event::Ended(End::NoDevice),
        (5, 4) => Event::Ended(End::NoGraphics),
        (5, _) => Event::Ended(End::Changed),
        _ => return None,
    })
}

/// A picture of the device, ready for `Window::paint_surface`.
pub struct Frame {
    buffer: CFRetained<CVPixelBuffer>,
    pub width: u32,
    pub height: u32,
    /// How the picture is turned to be upright.
    pub orientation: Orientation,
    /// When it was read from the device.
    pub taken: Instant,
    number: u32,
    owner: Weak<Shared>,
}

// SAFETY: a CVPixelBuffer may be retained, read and released on any thread,
// and nothing writes to this one while the helper counts it as taken.
unsafe impl Send for Frame {}
unsafe impl Sync for Frame {}

impl Frame {
    pub fn buffer(&self) -> CFRetained<CVPixelBuffer> {
        self.buffer.clone()
    }
}

impl Drop for Frame {
    fn drop(&mut self) {
        if let Some(owner) = self.owner.upgrade() {
            owner.write(command(FREE, self.number, 0, 0., 0.));
        }
    }
}

struct Shared {
    commands: queue::SyncSender<[u8; 32]>,
    latest: Mutex<Option<Frame>>,
    process: Arc<Process>,
}

impl Shared {
    fn write(&self, bytes: [u8; 32]) {
        // A helper that stopped reading is of no more use.
        if let Err(queue::TrySendError::Full(_)) = self.commands.try_send(bytes) {
            self.process.kill();
        }
    }
}

/// The helper until it is reaped, so that its number never means another one.
struct Process {
    state: Mutex<Running>,
    changed: Condvar,
}

struct Running {
    pid: Option<i32>,
    ready: bool,
    /// Nobody needs it any more.
    left: bool,
    /// It sent a picture that is none, which is no fault of CoreDevice.
    invalid: bool,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poison| poison.into_inner())
}

impl Running {
    fn kill(&self) {
        if let Some(pid) = self.pid {
            // SAFETY: a plain system call; `pid` is a child not yet reaped and
            // the leader of its own group, so it means nobody else. Its
            // children hold the same pipes.
            unsafe { kill(-pid, SIGKILL) };
        }
    }
}

impl Process {
    fn kill(&self) {
        lock(&self.state).kill();
    }

    fn tell(&self, change: impl FnOnce(&mut Running)) {
        change(&mut lock(&self.state));
        self.changed.notify_all();
    }

    /// Its standard output is closed: it ended, or it will never say more.
    fn reap(&self) {
        self.kill();
        loop {
            let mut state = lock(&self.state);
            let Some(pid) = state.pid else { break };
            // SAFETY: `waitpid` accepts a null status. It does not wait here:
            // the window may want the same lock.
            let done = unsafe { waitpid(pid, null_mut(), WNOHANG) };
            let interrupted = || io::Error::last_os_error().kind() == io::ErrorKind::Interrupted;
            if done > 0 || done < 0 && !interrupted() {
                state.pid = None;
                break;
            }
            drop(state);
            thread::sleep(Duration::from_millis(2));
        }
        self.changed.notify_all();
    }

    /// Ends a helper that does not get ready or does not end. It has a thread
    /// of its own: the one that writes may be stuck in a full pipe.
    fn supervise(&self, patience: Patience) {
        let wait = |state, time, busy: fn(&Running) -> bool| {
            let wait = self
                .changed
                .wait_timeout_while(state, time, |state: &mut Running| {
                    state.pid.is_some() && busy(state)
                });
            wait.unwrap_or_else(|poison| poison.into_inner())
        };
        let (state, late) = wait(lock(&self.state), patience.opening, |one| {
            !one.ready && !one.left
        });
        if late.timed_out() {
            state.kill();
        }
        let state = self
            .changed
            .wait_while(state, |state| state.pid.is_some() && !state.left)
            .unwrap_or_else(|poison| poison.into_inner());
        let (state, late) = wait(state, patience.farewell, |_| true);
        if late.timed_out() {
            state.kill();
        }
    }
}

struct Connection(Arc<Shared>);

impl Drop for Connection {
    /// The end of the commands tells the helper to end, if it listens at all.
    fn drop(&mut self) {
        self.0.process.tell(|state| state.left = true);
    }
}

impl Link for Connection {
    #[cfg(feature = "visual-test")]
    fn helper_pid(&self) -> Option<i32> {
        lock(&self.0.process.state).pid
    }

    #[cfg(feature = "visual-test")]
    fn crash_helper(&self) {
        self.0.process.kill();
    }

    fn send(&self, input: Input) {
        self.0.write(encode(input));
    }

    fn frame(&self) -> Option<Frame> {
        lock(&self.0.latest).take()
    }
}

/// Variables that Apple's libraries need. The rest of the environment, with
/// whatever keys it has, stays here.
const ENVIRONMENT: [&str; 5] = ["HOME", "USER", "LOGNAME", "PATH", "TMPDIR"];

/// Starts `program` as the helper for one running device.
pub fn connect(program: &Path, developer: &Path, udid: &str) -> io::Result<Session> {
    let (events, news, link) = launch(program, developer, udid, PATIENCE)?;
    Ok(Session {
        events,
        news,
        link: Box::new(link),
    })
}

type Launched = (
    mpsc::UnboundedReceiver<Event>,
    mpsc::Receiver<()>,
    Connection,
);

fn launch(
    program: &Path,
    developer: &Path,
    udid: &str,
    patience: Patience,
) -> io::Result<Launched> {
    let text = |value: OsString| CString::new(value.into_vec()).map_err(io::Error::other);
    let mut arguments = vec![
        text(program.into())?,
        text(crate::HELPER.into())?,
        text(developer.into())?,
        text(udid.into())?,
    ];
    let modern = !AVOID_CORE_DEVICE.load(Relaxed);
    if !modern {
        arguments.push(text(OLD_INPUT.into())?);
    }
    let mut environment = vec![];
    for name in ENVIRONMENT {
        if let Some(value) = std::env::var_os(name) {
            let mut pair = OsString::from(name);
            pair.push("=");
            pair.push(value);
            environment.push(text(pair)?);
        }
    }
    let list = |all: &[CString]| -> Vec<*const c_char> {
        all.iter().map(|one| one.as_ptr()).chain([null()]).collect()
    };
    let mut child = Child {
        pid: 0,
        input: -1,
        output: -1,
        pictures: 0,
    };
    // SAFETY: both lists end with a null and point to strings that outlive the
    // call; `child` is written only on success.
    let error = unsafe {
        bc_spawn(
            list(&arguments).as_ptr(),
            list(&environment).as_ptr(),
            &mut child,
        )
    };
    if error != 0 {
        return Err(io::Error::from_raw_os_error(error));
    }
    // SAFETY: `bc_spawn` opened them for us and nothing else closes them.
    let (mut input, mut output) = unsafe {
        (
            File::from_raw_fd(child.input),
            File::from_raw_fd(child.output),
        )
    };
    let process = Arc::new(Process {
        state: Mutex::new(Running {
            pid: Some(child.pid),
            ready: false,
            left: false,
            invalid: false,
        }),
        changed: Condvar::new(),
    });
    let watched = process.clone();
    thread::spawn(move || watched.supervise(patience));
    let (commands, waiting) = queue::sync_channel::<[u8; 32]>(WAITING);
    let shared = Arc::new(Shared {
        commands,
        latest: Mutex::new(None),
        process: process.clone(),
    });

    thread::spawn(move || {
        for command in waiting {
            if input.write_all(&command).is_err() {
                break;
            }
        }
    });

    let (say, events) = mpsc::unbounded();
    let watched = Arc::downgrade(&shared);
    thread::spawn(move || {
        let mut bytes = [0; 16];
        let (mut ended, mut opening) = (false, false);
        while !ended && output.read_exact(&mut bytes).is_ok() {
            if bytes[..4] == SETTLED.to_ne_bytes() {
                opening = false;
                continue;
            }
            let Some(event) = decode(bytes) else { break };
            if matches!(event, Event::Ready) {
                opening = modern;
                process.tell(|state| state.ready = true);
            }
            ended = matches!(event, Event::Ended(_));
            let _ = say.unbounded_send(event);
        }
        process.reap();
        if !ended {
            // Without an owner it was told to end.
            let invalid = lock(&process.state).invalid;
            if opening && !invalid && watched.strong_count() > 0 {
                AVOID_CORE_DEVICE.store(true, Relaxed);
            }
            let _ = say.unbounded_send(Event::Ended(End::Crashed));
        }
    });

    let (mut tell, news) = mpsc::channel(0);
    let owner = Arc::downgrade(&shared);
    thread::spawn(move || {
        let mut picture = Picture {
            buffer: null_mut(),
            number: 0,
            width: 0,
            height: 0,
            turn: 0,
            age: 0.,
        };
        let answer = loop {
            // SAFETY: the port belongs to this thread and `picture` is written
            // whole before `PICTURE` comes back.
            let answer = unsafe { bc_receive(child.pictures, &mut picture) };
            let Some(buffer) = NonNull::new(picture.buffer).filter(|_| answer == PICTURE) else {
                break answer;
            };
            // SAFETY: the call passed one reference to us.
            let buffer = unsafe { CFRetained::from_raw(buffer) };
            let Some(shared) = owner.upgrade() else {
                break answer;
            };
            let frame = Frame {
                buffer,
                width: picture.width,
                height: picture.height,
                orientation: match picture.turn {
                    1 => Orientation::Left,
                    2 => Orientation::UpsideDown,
                    3 => Orientation::Right,
                    _ => Orientation::Upright,
                },
                taken: Instant::now()
                    .checked_sub(Duration::try_from_secs_f64(picture.age).unwrap_or_default())
                    .unwrap_or_else(Instant::now),
                number: picture.number,
                owner: owner.clone(),
            };
            let passed = lock(&shared.latest).replace(frame);
            drop(passed);
            // Full means that the window has not looked yet.
            let _ = tell.try_send(());
        };
        // The last picture would stay in the window as if it were live. What
        // the helper has said before is still read, also its own reason.
        if let Some(shared) = owner.upgrade() {
            shared
                .process
                .tell(|state| state.invalid = answer != NO_SENDER);
            shared.process.kill();
        }
        // SAFETY: the port is not used any more.
        unsafe { bc_close_port(child.pictures) };
    });
    Ok((events, news, Connection(shared)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures::{StreamExt as _, executor::block_on};
    use std::{path::PathBuf, process::Command, sync::OnceLock};

    #[test]
    fn commands_and_events_keep_their_layout() {
        let touch = encode(Input::Touch {
            phase: Phase::Up,
            x: 0.25,
            y: 1.,
        });
        assert_eq!(touch[..12], [1, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(touch[16..24], 0.25f64.to_ne_bytes());
        assert_eq!(touch[24..], 1f64.to_ne_bytes());
        let key = encode(Input::Key {
            usage: 0x104,
            down: true,
        });
        assert_eq!(key[..12], [2, 0, 0, 0, 4, 1, 0, 0, 1, 0, 0, 0]);
        let event = |kind: u8, a: u8| {
            let mut bytes = [0; 16];
            (bytes[0], bytes[4]) = (kind, a);
            decode(bytes)
        };
        assert!(matches!(event(1, 0), Some(Event::Ready)));
        assert!(matches!(
            event(2, 2),
            Some(Event::Missing(Missing::Keyboard))
        ));
        assert!(matches!(event(7, 1), Some(Event::Back(Missing::Touch))));
        assert!(matches!(event(5, 5), Some(Event::Ended(End::Changed))));
        assert!(event(9, 0).is_none());
    }

    /// Builds one program of `tests/native`, next to what build.rs built.
    fn built(name: &str, more: &[&str]) -> PathBuf {
        let program = Path::new(env!("OUT_DIR")).join(name);
        // Another run of the tests may be using the last one.
        let fresh = program.with_extension(std::process::id().to_string());
        let native = Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut compiler = Command::new("/usr/bin/cc");
        compiler
            .args(["-fobjc-arc", "-Wall", "-Werror", "-o"])
            .arg(&fresh)
            .arg(native.join(format!("tests/native/{name}.m")))
            .args(more.iter().map(|one| native.join(one)));
        for framework in ["CoreVideo", "Foundation", "IOSurface"] {
            compiler.args(["-framework", framework]);
        }
        assert!(compiler.status().unwrap().success());
        std::fs::rename(fresh, &program).unwrap();
        program
    }

    fn passes(program: &Path, argument: &str) {
        let done = Command::new(program).arg(argument).output().unwrap();
        let said = String::from_utf8_lossy(&done.stdout);
        assert!(done.status.success(), "{argument}: {} {said}", done.status);
    }

    const SOON: Patience = Patience {
        opening: Duration::from_secs(30),
        farewell: Duration::from_millis(200),
    };

    /// `tests/native/fake.m` as the helper.
    fn fake(how: &str, patience: Patience) -> Launched {
        static FAKE: OnceLock<PathBuf> = OnceLock::new();
        let program = FAKE.get_or_init(|| built("fake", &[]));
        launch(program, Path::new(how), "none", patience).unwrap()
    }

    /// All events until the end, which must come.
    fn rest(events: mpsc::UnboundedReceiver<Event>) -> Vec<Event> {
        let (tell, all) = queue::channel();
        thread::spawn(move || tell.send(block_on(events.collect::<Vec<_>>())));
        all.recv_timeout(Duration::from_secs(10))
            .expect("the session goes on")
    }

    fn crashed(events: &[Event]) -> bool {
        matches!(events.last(), Some(Event::Ended(End::Crashed)))
    }

    /// Any program stands in for a helper that breaks.
    fn end_of(program: &str) {
        let session = connect(Path::new(program), Path::new("/"), "none").unwrap();
        assert!(crashed(&rest(session.events)));
        // Nothing happens to the caller.
        session.link.send(Input::Hide);
        assert!(session.link.frame().is_none());
    }

    #[test]
    fn a_broken_helper_is_an_event() {
        end_of("/usr/bin/true");
        // It answers, but with something that is no event.
        end_of("/bin/echo");
        assert!(connect(Path::new("/no/such/program"), Path::new("/"), "none").is_err());
        // A reason that it gave itself is not replaced.
        let (events, _news, _link) = fake("gone", SOON);
        let events = rest(events);
        assert!(matches!(events.last(), Some(Event::Ended(End::Off))));
    }

    #[test]
    fn a_session_that_is_dropped_ends_a_helper_that_does_not_read() {
        let (mut events, _news, link) = fake("deaf", SOON);
        assert!(matches!(block_on(events.next()), Some(Event::Ready)));
        // Fills the pipe. The queue stays full only when the writer is stuck.
        let mut full = 0;
        while full < 10 {
            match link.0.commands.try_send(encode(Input::Hide)) {
                Ok(()) => full = 0,
                Err(_) => {
                    full += 1;
                    thread::sleep(Duration::from_millis(20));
                }
            }
        }
        let process = link.0.process.clone();
        let pid = lock(&process.state).pid.expect("it lives");
        // SAFETY: signal 0 only asks whether the process is there.
        assert_eq!(unsafe { kill(pid, 0) }, 0);
        drop(link);
        assert!(crashed(&rest(events)));
        assert_eq!(lock(&process.state).pid, None);
    }

    #[test]
    fn a_helper_that_is_never_ready_is_ended() {
        let patience = Patience {
            opening: Duration::from_millis(300),
            ..SOON
        };
        let (events, _news, link) = fake("silent", patience);
        let events = rest(events);
        assert!(events.len() == 1 && crashed(&events));
        drop(link);
        // One that is ready has all the time it wants.
        let (mut events, _news, link) = fake("deaf", patience);
        assert!(matches!(block_on(events.next()), Some(Event::Ready)));
        thread::sleep(patience.opening * 2);
        assert!(events.try_recv().is_err() && lock(&link.0.process.state).pid.is_some());
        drop(link);
        rest(events);
    }

    #[test]
    fn a_lost_channel_or_a_wrong_picture_ends_the_session() {
        let (events, mut news, link) = fake("good", SOON);
        assert_eq!(block_on(news.next()), Some(()));
        let frame = link.frame().unwrap();
        assert_eq!((frame.width, frame.height), (64, 64));
        assert!(lock(&link.0.process.state).pid.is_some());
        drop((news, link));
        rest(events);
        // The first one closes the port and lives on. The others send surfaces
        // that the renderer must never get.
        for how in [
            "no-port",
            "size",
            "odd",
            "luma",
            "chroma-height",
            "chroma-width",
            "chroma-bytes",
        ] {
            let (events, _news, link) = fake(how, SOON);
            assert!(crashed(&rest(events)), "{how}");
            assert!(link.frame().is_none());
            assert_eq!(lock(&link.0.process.state).invalid, how != "no-port");
        }
    }

    #[test]
    fn a_failed_start_leaves_nothing_open() {
        passes(&built("spawn", &[]), "");
    }

    #[test]
    fn touches_stay_with_the_channel_that_works() {
        let program = built("input", &["native/input.m"]);
        for how in [
            "keyboard-fails",
            "keyboard-slow",
            "touch-slow",
            "nothing",
            "send-fails",
        ] {
            passes(&program, how);
        }
    }
}
