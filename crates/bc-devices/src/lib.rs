//! Simulated devices shown in the application (PNL-12): what the window needs
//! to know about them, and the connection to the process that reads the screen
//! of an iOS simulator.
//!
//! This is the only crate with `unsafe`, see `macos.rs`. Finding Xcode and
//! starting devices is in `bc_platform::devices`.
use futures::channel::mpsc;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub use macos::{Frame, connect, run_helper};

/// A picture of the device. Only macOS has any so far.
#[cfg(not(target_os = "macos"))]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub orientation: Orientation,
    pub taken: std::time::Instant,
}

/// The first argument of the program when it runs as the helper process.
pub const HELPER: &str = "--ios-simulator";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Power {
    Off,
    Starting,
    On,
    Stopping,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    pub id: String,
    pub name: String,
    /// As people say it: “iOS 27.0”.
    pub system: String,
    pub power: Power,
}

/// Why there is nothing to list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Problem {
    /// No Xcode, or only its command line tools.
    NoXcode,
    /// Xcode without a simulator of an iPhone or iPad.
    NoDevices,
    Failed(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Down,
    Move,
    Up,
}

/// As iOS counts them, seen from the front.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Orientation {
    #[default]
    Upright,
    UpsideDown,
    /// Turned left: the top is on the left.
    Left,
    Right,
}

impl Orientation {
    /// A quarter turn to the left.
    pub fn turned(self) -> Self {
        match self {
            Self::Upright => Self::Left,
            Self::Left => Self::UpsideDown,
            Self::UpsideDown => Self::Right,
            Self::Right => Self::Upright,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Input {
    /// `x` and `y` are parts of the picture, 0–1 from its top left corner.
    Touch {
        phase: Phase,
        x: f64,
        y: f64,
    },
    /// A key by its usage on the USB keyboard page.
    Key {
        usage: u16,
        down: bool,
    },
    Rotate(Orientation),
    /// Send pictures not larger than this, in pixels.
    Show {
        width: u32,
        height: u32,
    },
    /// Stop reading the screen and let go of everything held.
    Hide,
}

/// What does not work with this Xcode or this device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Missing {
    Touch,
    Keyboard,
    Rotation,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    /// The device was shut down.
    Off,
    /// Xcode has no SimulatorKit where it is expected.
    NoFrameworks,
    /// The device is not there or is not running.
    NoDevice,
    /// The Mac has no Metal.
    NoGraphics,
    /// A private function changed in a newer Xcode.
    Changed,
    /// The helper process ended by itself or stopped answering.
    Crashed,
}

#[derive(Debug)]
pub enum Event {
    Ready,
    Missing(Missing),
    /// It works again.
    Back(Missing),
    /// The device is on and has no picture yet.
    Dark,
    /// Nothing comes after it.
    Ended(End),
}

/// A device on the screen. Dropping it ends the helper process, not the device.
pub struct Session {
    pub events: mpsc::UnboundedReceiver<Event>,
    /// One notice for any number of pictures that came since the last one.
    pub news: mpsc::Receiver<()>,
    pub link: Box<dyn Link>,
}

/// A running connection, real or of a test.
pub trait Link: Send + Sync {
    /// Never waits.
    fn send(&self, input: Input);
    /// The newest picture, once.
    fn frame(&self) -> Option<Frame>;

    #[cfg(feature = "visual-test")]
    fn helper_pid(&self) -> Option<i32> {
        None
    }

    #[cfg(feature = "visual-test")]
    fn crash_helper(&self) {}
}

/// The devices of this computer. Everything here may take seconds.
pub trait Devices: Send + Sync {
    fn list(&self) -> Result<Vec<Device>, Problem>;
    fn start(&self, id: &str) -> Result<(), String>;
    fn shut_down(&self, id: &str) -> Result<(), String>;
    fn connect(&self, id: &str) -> Result<Session, String>;
    fn home(&self, id: &str) -> Result<(), String>;
    /// A PNG of the whole screen.
    fn screenshot(&self, id: &str) -> Result<Vec<u8>, String>;
}

#[cfg(test)]
mod tests {
    use super::Orientation::{self, *};

    #[test]
    fn four_turns_are_a_whole_one() {
        let turns: Vec<_> = std::iter::successors(Some(Upright), |one| Some(one.turned()))
            .take(5)
            .collect();
        assert_eq!(turns, [Upright, Left, UpsideDown, Right, Upright]);
        assert_eq!(Orientation::default(), Upright);
    }
}
