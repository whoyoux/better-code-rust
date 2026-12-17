//! Drives one running simulator without the window and says what came back.
//!
//! `cargo run --release -p bc-devices --example simulator -- <udid> <step>…`
//! with the steps `show`, `hide`, `wait:<ms>`, `tap:<x>,<y>`,
//! `drag:<x>,<y>,<x>,<y>`, `key:<usage>[+<usage>…]`, `turn:<n>`,
//! `count:<seconds>` (pictures in a second and the processor time of the
//! helper) and `save:<file.ppm>`.
#[cfg(not(target_os = "macos"))]
fn main() {}

#[cfg(target_os = "macos")]
fn main() -> std::process::ExitCode {
    macos::main()
}

#[cfg(target_os = "macos")]
mod macos {
    use bc_devices::*;
    use std::{
        path::Path,
        process::{Command, ExitCode},
        thread::sleep,
        time::{Duration, Instant},
    };

    pub fn main() -> ExitCode {
        let mut arguments = std::env::args_os().skip(1);
        let first = arguments.next().expect("the UDID of a simulator");
        if first == HELPER {
            return run_helper(arguments);
        }
        let udid = first.into_string().unwrap();
        let developer = Command::new("xcode-select").arg("-p").output().unwrap();
        let developer = String::from_utf8(developer.stdout).unwrap();
        let start = Instant::now();
        let program = std::env::current_exe().unwrap();
        let mut session = connect(&program, Path::new(developer.trim()), &udid).unwrap();
        let link = &session.link;
        let wait = |ms| sleep(Duration::from_millis(ms));
        let touch = |phase, x, y| link.send(Input::Touch { phase, x, y });
        let mut last = None;
        for step in arguments {
            let step = step.into_string().unwrap();
            let (name, rest) = step.split_once(':').unwrap_or((&step, ""));
            let numbers: Vec<f64> = rest.split([',', '+']).flat_map(str::parse).collect();
            match name {
                "show" => link.send(Input::Show {
                    width: 4000,
                    height: 4000,
                }),
                "hide" => link.send(Input::Hide),
                "wait" => wait(numbers[0] as u64),
                "tap" => {
                    touch(Phase::Down, numbers[0], numbers[1]);
                    wait(60);
                    touch(Phase::Up, numbers[0], numbers[1]);
                }
                "drag" => {
                    let at = |i: usize, part: f64| {
                        numbers[i] + (numbers[i + 2] - numbers[i]) * part
                    };
                    touch(Phase::Down, at(0, 0.), at(1, 0.));
                    for i in 1..=20 {
                        wait(16);
                        touch(Phase::Move, at(0, i as f64 / 20.), at(1, i as f64 / 20.));
                    }
                    touch(Phase::Up, at(0, 1.), at(1, 1.));
                }
                "key" => {
                    let key = |usage: f64, down| {
                        link.send(Input::Key {
                            usage: usage as u16,
                            down,
                        });
                        wait(30);
                    };
                    numbers.iter().for_each(|&one| key(one, true));
                    numbers.iter().rev().for_each(|&one| key(one, false));
                }
                "turn" => link.send(Input::Rotate(match numbers[0] as u32 {
                    0 => Orientation::Upright,
                    1 => Orientation::Left,
                    2 => Orientation::UpsideDown,
                    _ => Orientation::Right,
                })),
                "count" => {
                    let (mut frames, mut age) = (0, vec![]);
                    let end = Instant::now() + Duration::from_secs_f64(numbers[0]);
                    while Instant::now() < end {
                        if let Some(frame) = link.frame() {
                            frames += 1;
                            age.push(frame.taken.elapsed().as_secs_f64() * 1000.);
                            last = Some(frame);
                        }
                        sleep(Duration::from_micros(500));
                    }
                    age.sort_by(f64::total_cmp);
                    let middle = age.get(age.len() / 2).copied().unwrap_or(0.);
                    let size = last.as_ref().map(|one| (one.width, one.height));
                    println!(
                        "{:.1} pictures/s, {middle:.1} ms old, {size:?}",
                        f64::from(frames) / numbers[0]
                    );
                }
                "save" => save(last.as_ref().expect("`count` first"), rest),
                other => panic!("unknown step: {other}"),
            }
            while let Ok(event) = session.events.try_recv() {
                println!("{:>6} ms {event:?}", start.elapsed().as_millis());
            }
        }
        ExitCode::SUCCESS
    }

    /// The brightness only; the colors are checked in the window.
    fn save(frame: &Frame, file: &str) {
        use objc2_core_video::*;
        let buffer = frame.buffer();
        let (width, height) = (frame.width as usize, frame.height as usize);
        let mut out = format!("P5 {width} {height} 255\n").into_bytes();
        // SAFETY: the plane is locked while it is read, row by row.
        unsafe {
            CVPixelBufferLockBaseAddress(&buffer, CVPixelBufferLockFlags::ReadOnly);
            let base = CVPixelBufferGetBaseAddressOfPlane(&buffer, 0).cast::<u8>();
            let row = CVPixelBufferGetBytesPerRowOfPlane(&buffer, 0);
            for y in 0..height {
                out.extend(std::slice::from_raw_parts(base.add(y * row), width));
            }
            CVPixelBufferUnlockBaseAddress(&buffer, CVPixelBufferLockFlags::ReadOnly);
        }
        std::fs::write(file, out).unwrap();
    }
}
