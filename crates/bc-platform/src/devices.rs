//! The iOS simulators of the user's Xcode (PNL-12): finding Xcode, the list,
//! power, the home screen and screenshots through `simctl`. The live picture
//! and the input are in `bc_devices`.
use bc_devices::{Device, Devices, Power, Problem, Session};
use bc_i18n::platform as t;
use std::{
    io::Read as _,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

/// Anything but starting a device takes about a second.
const SOON: Duration = Duration::from_secs(30);
/// The first start after an update of Xcode prepares the device for minutes.
const STARTING: Duration = Duration::from_secs(600);
/// Where the App Store puts Xcode. It may be there while the command line
/// tools alone are selected.
const XCODE: &str = "/Applications/Xcode.app/Contents/Developer";
const HOME_SCREEN: &str = "com.apple.springboard";

pub(crate) struct Simulators {
    /// This program; it is also the helper process.
    pub(crate) program: PathBuf,
}

impl Simulators {
    fn simctl(&self, arguments: &[&str], patience: Duration) -> Result<Vec<u8>, String> {
        let developer = developer().ok_or_else(|| t::xcode_missing().to_owned())?;
        let mut command = Command::new(developer.join("usr/bin/simctl"));
        command
            .env("DEVELOPER_DIR", &developer)
            .args(arguments)
            .stdin(Stdio::null());
        output(command, patience)
    }
}

impl Devices for Simulators {
    fn list(&self) -> Result<Vec<Device>, Problem> {
        if developer().is_none() {
            return Err(Problem::NoXcode);
        }
        let json = self
            .simctl(&["list", "devices", "available", "--json"], SOON)
            .map_err(Problem::Failed)?;
        let devices = parse(&json).map_err(Problem::Failed)?;
        if devices.is_empty() {
            return Err(Problem::NoDevices);
        }
        Ok(devices)
    }

    fn start(&self, id: &str) -> Result<(), String> {
        self.simctl(&["boot", id], STARTING).map(drop)
    }

    fn shut_down(&self, id: &str) -> Result<(), String> {
        self.simctl(&["shutdown", id], SOON * 2).map(drop)
    }

    fn connect(&self, id: &str) -> Result<Session, String> {
        let developer = developer().ok_or_else(|| t::xcode_missing().to_owned())?;
        bc_devices::connect(&self.program, &developer, id).map_err(|error| error.to_string())
    }

    fn home(&self, id: &str) -> Result<(), String> {
        self.simctl(&["launch", id, HOME_SCREEN], SOON).map(drop)
    }

    fn screenshot(&self, id: &str) -> Result<Vec<u8>, String> {
        // Its help offers the standard output, and then it writes a file "-".
        let folder = tempfile::tempdir().map_err(|error| error.to_string())?;
        let file = folder.path().join("screen.png");
        let path = file
            .to_str()
            .ok_or_else(|| t::screenshot_failed().to_owned())?;
        self.simctl(&["io", id, "screenshot", "--type=png", path], SOON)?;
        std::fs::read(&file).map_err(|_| t::screenshot_failed().to_owned())
    }
}

/// The folder of the Xcode to use. Asks `xcode-select`, never `xcrun`: without
/// any tools that one opens a window of the system that offers to install them.
fn developer() -> Option<PathBuf> {
    let mut command = Command::new("/usr/bin/xcode-select");
    command.arg("-p").stdin(Stdio::null());
    if let Some(chosen) = std::env::var_os("DEVELOPER_DIR") {
        command.env("DEVELOPER_DIR", chosen);
    }
    let selected = output(command, SOON)
        .ok()
        .and_then(|path| String::from_utf8(path).ok())
        .map(|path| PathBuf::from(path.trim()));
    pick(selected, Path::new(XCODE))
}

/// The command line tools have no `simctl`.
fn pick(selected: Option<PathBuf>, usual: &Path) -> Option<PathBuf> {
    selected
        .into_iter()
        .chain([usual.to_owned()])
        .find(|one| one.join("usr/bin/simctl").is_file())
}

/// What a program wrote, or the last line of its complaint. It gets only the
/// variables it needs: the rest may hold the user's keys.
fn output(mut command: Command, patience: Duration) -> Result<Vec<u8>, String> {
    let kept: Vec<_> = command
        .get_envs()
        .filter_map(|(name, value)| Some((name.to_owned(), value?.to_owned())))
        .collect();
    let needed = ["HOME", "USER", "LOGNAME", "PATH", "TMPDIR"];
    let mut child = command
        .env_clear()
        .envs(
            needed
                .iter()
                .filter_map(|name| Some((name, std::env::var_os(name)?))),
        )
        .envs(kept)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| error.to_string())?;
    // Read while it runs: a screenshot does not fit in a pipe.
    let (mut out, mut err) = (child.stdout.take(), child.stderr.take());
    let written = thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(out) = &mut out {
            let _ = out.read_to_end(&mut bytes);
        }
        bytes
    });
    let complaint = thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(err) = &mut err {
            let _ = err.take(64 * 1024).read_to_end(&mut bytes);
        }
        String::from_utf8_lossy(&bytes).into_owned()
    });
    let end = Instant::now() + patience;
    let mut pause = Duration::from_millis(5);
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < end => {
                thread::sleep(pause);
                pause = (pause * 2).min(Duration::from_millis(100));
            }
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(t::simctl_timeout().into());
            }
            Err(error) => return Err(error.to_string()),
        }
    };
    if status.success() {
        return Ok(written.join().unwrap_or_default());
    }
    let complaint = complaint.join().unwrap_or_default();
    let last = complaint.lines().rev().find(|line| !line.trim().is_empty());
    Err(last.map_or_else(|| status.to_string(), |line| line.trim().to_owned()))
}

/// iPhones and iPads: running ones first, then the newest system, then as
/// Xcode has them.
fn parse(json: &[u8]) -> Result<Vec<Device>, String> {
    let listed: serde_json::Value =
        serde_json::from_slice(json).map_err(|error| error.to_string())?;
    let mut found = Vec::new();
    for (runtime, devices) in listed["devices"].as_object().into_iter().flatten() {
        let Some((_, version)) = runtime.split_once(".SimRuntime.iOS-") else {
            continue;
        };
        let number: Vec<u32> = version.split('-').flat_map(str::parse).collect();
        let system = format!("iOS {}", version.replace('-', "."));
        for (at, one) in devices.as_array().into_iter().flatten().enumerate() {
            let text = |name: &str| one[name].as_str().map(str::to_owned);
            let (Some(id), Some(name)) = (text("udid"), text("name")) else {
                continue;
            };
            let power = match one["state"].as_str() {
                Some("Booted") => Power::On,
                Some("Booting") => Power::Starting,
                Some("Shutting Down") => Power::Stopping,
                _ => Power::Off,
            };
            let order = (power == Power::Off, std::cmp::Reverse(number.clone()), at);
            let system = system.clone();
            found.push((
                order,
                Device {
                    id,
                    name,
                    system,
                    power,
                },
            ));
        }
    }
    found.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(found.into_iter().map(|(_, device)| device).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_phones_and_tablets_running_first() {
        let json = br#"{"devices": {
            "com.apple.CoreSimulator.SimRuntime.iOS-18-6": [
                {"udid": "A", "name": "iPhone 16", "state": "Shutdown", "isAvailable": true}],
            "com.apple.CoreSimulator.SimRuntime.watchOS-12-0": [
                {"udid": "B", "name": "Apple Watch", "state": "Booted"}],
            "com.apple.CoreSimulator.SimRuntime.iOS-27-0": [
                {"udid": "C", "name": "iPhone 18 Pro", "state": "Shutdown"},
                {"udid": "D", "name": "iPad mini", "state": "Booted"},
                {"udid": "E", "name": "iPhone Air", "state": "Shutting Down"}]}}"#;
        let found = parse(json).unwrap();
        let ids: Vec<_> = found.iter().map(|one| one.id.as_str()).collect();
        assert_eq!(ids, ["D", "E", "C", "A"]);
        assert_eq!(found[0].system, "iOS 27.0");
        assert_eq!(found[0].power, Power::On);
        assert_eq!(found[1].power, Power::Stopping);
        assert_eq!(parse(br#"{"devices": {}}"#).unwrap(), []);
        assert!(parse(b"An error").is_err());
    }

    #[test]
    fn the_command_line_tools_are_not_xcode() {
        let dir = tempfile::tempdir().unwrap();
        let (tools, xcode) = (dir.path().join("tools"), dir.path().join("xcode"));
        std::fs::create_dir_all(tools.join("usr/bin")).unwrap();
        assert_eq!(pick(Some(tools.clone()), &xcode), None);
        assert_eq!(pick(None, &xcode), None);
        std::fs::create_dir_all(xcode.join("usr/bin")).unwrap();
        std::fs::write(xcode.join("usr/bin/simctl"), "").unwrap();
        assert_eq!(pick(Some(tools), &xcode), Some(xcode));
    }

    #[test]
    fn a_program_that_fails_or_hangs_is_told() {
        let sh = |script: &str, patience| {
            let mut command = Command::new("/bin/sh");
            command.args(["-c", script]).env("CHOSEN", "yes");
            output(command, patience)
        };
        let out = sh("echo $CHOSEN", SOON).unwrap();
        assert_eq!(out, b"yes\n");
        // More than a pipe holds.
        let out = sh("head -c 300000 /dev/zero", SOON).unwrap();
        assert_eq!(out.len(), 300_000);
        let error = sh("echo first >&2; echo last >&2; echo >&2; exit 3", SOON);
        assert_eq!(error.unwrap_err(), "last");
        let error = sh("exec sleep 30", Duration::from_millis(50));
        assert_eq!(error.unwrap_err(), t::simctl_timeout());
    }
}
