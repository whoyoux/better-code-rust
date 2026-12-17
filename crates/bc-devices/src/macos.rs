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
/// What the helper gets to let go of the keys and end.
const FAREWELL: Duration = Duration::from_millis(1500);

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
    fn bc_receive(port: u32, picture: *mut Picture) -> bool;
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
    pid: Mutex<Option<i32>>,
    ended: Condvar,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poison| poison.into_inner())
}

impl Process {
    fn kill(&self) {
        if let Some(pid) = *lock(&self.pid) {
            // SAFETY: a plain system call; `pid` is a child not yet reaped.
            unsafe { kill(pid, SIGKILL) };
        }
    }

    /// Its standard output is closed: it ended, or it will never say more.
    fn reap(&self) {
        self.kill();
        let mut pid = lock(&self.pid);
        if let Some(pid) = pid.take() {
            // SAFETY: `waitpid` accepts a null status.
            while unsafe { waitpid(pid, null_mut(), 0) } < 0
                && io::Error::last_os_error().kind() == io::ErrorKind::Interrupted
            {}
        }
        self.ended.notify_all();
    }

    fn kill_after(&self, patience: Duration) {
        let pid = lock(&self.pid);
        let (pid, late) = self
            .ended
            .wait_timeout_while(pid, patience, |pid| pid.is_some())
            .unwrap_or_else(|poison| poison.into_inner());
        drop(pid);
        if late.timed_out() {
            self.kill();
        }
    }
}

struct Connection(Arc<Shared>);

impl Link for Connection {
    #[cfg(feature = "visual-test")]
    fn helper_pid(&self) -> Option<i32> {
        *lock(&self.0.process.pid)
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
        pid: Mutex::new(Some(child.pid)),
        ended: Condvar::new(),
    });
    let (commands, waiting) = queue::sync_channel::<[u8; 32]>(WAITING);
    let shared = Arc::new(Shared {
        commands,
        latest: Mutex::new(None),
        process: process.clone(),
    });

    let writer = process.clone();
    thread::spawn(move || {
        for command in waiting {
            if input.write_all(&command).is_err() {
                break;
            }
        }
        drop(input);
        writer.kill_after(FAREWELL);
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
            opening |= modern && matches!(event, Event::Ready);
            ended = matches!(event, Event::Ended(_));
            let _ = say.unbounded_send(event);
        }
        process.reap();
        if !ended {
            // Without an owner it was told to end.
            if opening && watched.strong_count() > 0 {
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
        // SAFETY: the port belongs to this thread and `picture` is written
        // whole before `true` comes back.
        while unsafe { bc_receive(child.pictures, &mut picture) } {
            let Some(buffer) = NonNull::new(picture.buffer) else {
                break;
            };
            // SAFETY: the call passed one reference to us.
            let buffer = unsafe { CFRetained::from_raw(buffer) };
            let Some(shared) = owner.upgrade() else { break };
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
        }
        // SAFETY: the port is not used any more.
        unsafe { bc_close_port(child.pictures) };
    });
    Ok(Session {
        events,
        news,
        link: Box::new(Connection(shared)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures::{StreamExt as _, executor::block_on};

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
        assert!(matches!(event(5, 5), Some(Event::Ended(End::Changed))));
        assert!(event(9, 0).is_none());
    }

    /// Any program stands in for a helper that breaks.
    fn end_of(program: &str) -> End {
        let session = connect(Path::new(program), Path::new("/"), "none").unwrap();
        let last = block_on(session.events.collect::<Vec<_>>()).pop();
        let Some(Event::Ended(end)) = last else {
            panic!("no end: {last:?}");
        };
        // Nothing happens to the caller.
        session.link.send(Input::Hide);
        assert!(session.link.frame().is_none());
        end
    }

    #[test]
    fn a_broken_helper_is_an_event() {
        assert_eq!(end_of("/usr/bin/true"), End::Crashed);
        // It answers, but with something that is no event.
        assert_eq!(end_of("/bin/echo"), End::Crashed);
        assert!(connect(Path::new("/no/such/program"), Path::new("/"), "none").is_err());
    }

    #[test]
    fn a_session_that_is_dropped_ends_its_process() {
        let session = connect(Path::new("/bin/cat"), Path::new("/dev/zero"), "none");
        // `cat` fails on the first argument and reads nothing.
        let Session { events, link, .. } = session.unwrap();
        drop(link);
        assert!(matches!(
            block_on(events.collect::<Vec<_>>()).pop(),
            Some(Event::Ended(End::Crashed))
        ));
    }
}
