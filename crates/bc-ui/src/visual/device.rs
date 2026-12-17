//! `BC_UI_DEVICE` shows the card “Device” (PNL-12b). With pretended devices:
//! `list`, `question` before shutting one down, `crashed` after the helper
//! ended, `limits` of the input, `no-xcode`, `empty` and `failed`. `real` shows
//! what this Mac has and touches nothing.
//!
//! `BC_UI_DEVICE=live` shows the running simulator `BC_UI_DEVICE_ID` of this
//! Mac, never another one, and follows `BC_UI_DEVICE_STEPS`, separated by
//! spaces: `wait:<ms>`, `tap:<x>,<y>`, `drag:<x>,<y>,<x>,<y>`, `wheel:<px>`,
//! `type:<text>`, `key:<name>`, `home`, `rotate`, `screenshot:<file>` (the PNG before
//! copying it to the clipboard), `toggle` (the card), `settings` (and
//! back), `minimize`, `activate`, `kill` (the helper), `again`, `chat` (the
//! first saved one), `question` (the button that shuts down), `stop` (its
//! answer), `start`, `measure:<s>` (pictures, their age when they were drawn, the cost of
//! drawing the window and the processor time of both processes) and
//! `save:<file>`. `BC_UI_CAPTURE` is the last picture.
use super::edit::{key, write};
use super::*;
use crate::devices::DevicePanel;
use bc_devices::{
    Device, Devices, End, Event, Frame, Input, Link, Missing, Power, Problem, Session,
};
use gpui_kit::{MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput, ScrollDelta};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

struct Pretended(String, Arc<AtomicBool>);

struct Screen(Arc<AtomicBool>);

impl Link for Screen {
    fn send(&self, input: Input) {
        match input {
            Input::Show { .. } => self.0.store(true, Ordering::SeqCst),
            Input::Hide => self.0.store(false, Ordering::SeqCst),
            _ => {}
        }
    }

    fn frame(&self) -> Option<Frame> {
        None
    }
}

impl Devices for Pretended {
    fn list(&self) -> Result<Vec<Device>, Problem> {
        match self.0.as_str() {
            "no-xcode" => return Err(Problem::NoXcode),
            "empty" => return Err(Problem::NoDevices),
            "failed" => {
                return Err(Problem::Failed(
                    "You have not agreed to the Xcode license agreements.".into(),
                ));
            }
            _ => {}
        }
        let all = [
            ("iPhone 18 Pro", "iOS 27.0", Power::On),
            ("iPad Pro 13-inch (M6)", "iOS 27.0", Power::Starting),
            ("iPhone 18 Pro Max", "iOS 27.0", Power::Off),
            ("iPhone Air", "iOS 27.0", Power::Off),
            ("iPhone 16e", "iOS 26.2", Power::Off),
        ];
        Ok(all
            .iter()
            .map(|(name, system, power)| Device {
                id: (*name).into(),
                name: (*name).into(),
                system: (*system).into(),
                power: *power,
            })
            .collect())
    }

    fn start(&self, _: &str) -> Result<(), String> {
        Ok(())
    }

    fn shut_down(&self, _: &str) -> Result<(), String> {
        Ok(())
    }

    fn connect(&self, _: &str) -> Result<Session, String> {
        let (say, events) = futures::channel::mpsc::unbounded();
        let _ = say.unbounded_send(Event::Ready);
        if self.0 == "limits" {
            let _ = say.unbounded_send(Event::Missing(Missing::Touch));
            let _ = say.unbounded_send(Event::Missing(Missing::Keyboard));
        } else if self.0 != "switch" {
            let _ = say.unbounded_send(Event::Ended(End::Crashed));
        }
        let (_, news) = futures::channel::mpsc::channel(0);
        Ok(Session {
            events,
            news,
            link: Box::new(Screen(self.1.clone())),
        })
    }

    fn home(&self, _: &str) -> Result<(), String> {
        Ok(())
    }

    fn screenshot(&self, _: &str) -> Result<Vec<u8>, String> {
        Err(String::new())
    }
}

/// A connected screen that records Show and Hide for the tab-switching test.
pub(super) fn screen(ws: &mut Workspace, cx: &mut Context<Workspace>) -> impl Fn() -> bool + use<> {
    let visible = Arc::<AtomicBool>::default();
    let devices = Arc::new(Pretended("switch".into(), visible.clone()));
    let device = devices.list().unwrap().remove(0);
    ws.device = crate::devices::Card::new(Some(devices));
    ws.toggle_device(cx);
    let panel = ws.device_panel(cx).unwrap();
    panel.update(cx, |panel, cx| panel.open(device, cx));
    move || visible.load(Ordering::SeqCst)
}

type Panel = Entity<DevicePanel>;

fn send(event: PlatformInput, window: &mut Window, cx: &mut App) {
    window.dispatch_event(event, cx);
}

/// A mouse on the picture, at parts of it.
fn mouse(panel: &Panel, x: f32, y: f32, step: u8, window: &mut Window, cx: &mut App) {
    let place = panel.read(cx).place();
    let position = place.origin + point(place.size.width * x, place.size.height * y);
    let (button, modifiers) = (MouseButton::Left, Modifiers::default());
    send(
        match step {
            0 => PlatformInput::MouseDown(MouseDownEvent {
                button,
                position,
                modifiers,
                click_count: 1,
                first_mouse: false,
            }),
            1 => PlatformInput::MouseMove(MouseMoveEvent {
                position,
                pressed_button: Some(button),
                modifiers,
            }),
            _ => PlatformInput::MouseUp(MouseUpEvent {
                button,
                position,
                modifiers,
                click_count: 1,
            }),
        },
        window,
        cx,
    );
}

/// Processor time of this process and of its children, in seconds.
fn processor(helper: i32) -> [f64; 2] {
    let me = std::process::id().to_string();
    let list = quiet("ps")
        .args(["-p", &format!("{me},{helper}"), "-o", "pid=,cputime="])
        .output()
        .unwrap_or_else(|e| fail(e));
    let mut used = [0.; 2];
    for line in String::from_utf8_lossy(&list.stdout).lines() {
        let words: Vec<_> = line.split_whitespace().collect();
        if let [pid, time] = words.as_slice() {
            used[usize::from(*pid != me)] += time.split(':').fold(0., |all, part| {
                all * 60. + part.parse::<f64>().unwrap_or(0.)
            });
        }
    }
    used
}

pub(super) fn drive(
    view: Entity<Workspace>,
    output: std::ffi::OsString,
    window: &mut Window,
    cx: &mut App,
) {
    let mode = std::env::var("BC_UI_DEVICE").unwrap_or_default();
    view.update(cx, |ws, cx| {
        if mode != "live" && mode != "real" {
            ws.device =
                crate::devices::Card::new(Some(Arc::new(Pretended(mode.clone(), Arc::default()))));
        }
        if let Ok(width) = std::env::var("BC_UI_FILES_WIDTH") {
            ws.files_width = width.parse().unwrap_or_else(|e| fail(e));
        }
        ws.toggle_device(cx);
    });
    window
        .spawn(cx, async move |cx| {
            macro_rules! act {
                ($f:expr) => {
                    cx.update($f).unwrap_or_else(|e| fail(e))
                };
            }
            let pause = async |ms: u64, cx: &mut AsyncWindowContext| {
                cx.background_executor()
                    .timer(Duration::from_millis(ms))
                    .await;
            };
            let panel = loop {
                pause(50, cx).await;
                if let Some(panel) = act!(|_, cx| view.update(cx, |ws, cx| ws.device_panel(cx)))
                    && panel.read_with(cx, |panel, _| panel.ready())
                {
                    break panel;
                }
            };
            if mode != "live" {
                let first = panel.read_with(cx, |panel, _| panel.device("iPhone 18 Pro"));
                act!(|_, cx| panel.update(cx, |panel, cx| match mode.as_str() {
                    "question" => panel.stop(first.unwrap(), cx),
                    "crashed" | "limits" => panel.open(first.unwrap(), cx),
                    _ => {}
                }));
                pause(300, cx).await;
                act!(|window, cx| save_frame(output, window, cx));
                return;
            }
            let id = std::env::var("BC_UI_DEVICE_ID").unwrap_or_else(|e| fail(e));
            let device = panel
                .read_with(cx, |panel, _| panel.device(&id))
                .unwrap_or_else(|| fail("no such device"));
            let shown = async |cx: &mut AsyncWindowContext| {
                for _ in 0..600 {
                    if panel.read_with(cx, |panel, _| panel.drawn().0 > 0) {
                        return;
                    }
                    pause(50, cx).await;
                }
                fail("no picture");
            };
            let steps = std::env::var("BC_UI_DEVICE_STEPS").unwrap_or_default();
            // `start` begins with the device that is off.
            if device.power == Power::On {
                act!(|_, cx| panel.update(cx, |panel, cx| panel.open(device.clone(), cx)));
                shown(cx).await;
            }
            for step in steps.split(' ').filter(|step| !step.is_empty()) {
                let (name, rest) = step.split_once(':').unwrap_or((step, ""));
                let numbers: Vec<f32> = rest.split(',').flat_map(str::parse).collect();
                match name {
                    "wait" => pause(numbers[0] as u64, cx).await,
                    "tap" => {
                        let (x, y) = (numbers[0], numbers[1]);
                        act!(|window, cx| mouse(&panel, x, y, 0, window, cx));
                        pause(60, cx).await;
                        act!(|window, cx| mouse(&panel, x, y, 2, window, cx));
                    }
                    "drag" => {
                        let at = |i: usize, part: f32| {
                            numbers[i] + (numbers[i + 2] - numbers[i]) * part
                        };
                        let step = |part: f32, step, cx: &mut AsyncWindowContext| {
                            act_mouse(&panel, at(0, part), at(1, part), step, cx);
                        };
                        step(0., 0, cx);
                        for i in 1..=20 {
                            pause(16, cx).await;
                            step(i as f32 / 20., 1, cx);
                        }
                        step(1., 2, cx);
                    }
                    "wheel" => {
                        for _ in 0..10 {
                            let delta = point(px(0.), px(numbers[0] / 10.));
                            act!(|window, cx| {
                                let place = panel.read(cx).place();
                                send(
                                    PlatformInput::Scroll(ScrollEvent {
                                        position: place.center(),
                                        delta: ScrollDelta::Pixels(delta),
                                        ..ScrollEvent::default()
                                    }),
                                    window,
                                    cx,
                                );
                            });
                            pause(16, cx).await;
                        }
                    }
                    "type" => act!(|window, cx| write(rest, window, cx)),
                    "key" => act!(|window, cx| key(rest, window, cx)),
                    "home" => panel.update(cx, |panel, cx| panel.home(cx)),
                    "rotate" => panel.update(cx, |panel, _| panel.rotate()),
                    "screenshot" => {
                        let devices = panel.read_with(cx, |panel, _| panel.backend());
                        let id = device.id.clone();
                        let png = cx.background_executor().spawn(async move { devices.screenshot(&id) }).await
                            .unwrap_or_else(|e| fail(e));
                        assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
                        std::fs::write(rest, png).unwrap_or_else(|e| fail(e));
                    }
                    "toggle" => act!(|_, cx| view.update(cx, |ws, cx| ws.toggle_device(cx))),
                    "settings" => act!(|_, cx| view.update(cx, |ws, cx| {
                        ws.settings_open = !ws.settings_open;
                        cx.notify();
                    })),
                    "minimize" => act!(|window, _| window.minimize_window()),
                    "activate" => act!(|window, cx| {
                        cx.activate(true);
                        window.activate_window();
                    }),
                    "chat" => act!(|window, cx| view.update(cx, |ws, cx| ws.show(0, window, cx))),
                    "kill" => {
                        panel.read_with(cx, |panel, _| {
                            panel.connection().unwrap_or_else(|| fail("no helper")).crash_helper();
                        });
                    }
                    "again" => {
                        act!(|_, cx| panel.update(cx, |panel, cx| panel.open(device.clone(), cx)));
                        shown(cx).await;
                    }
                    "question" => act!(|_, cx| panel.update(cx, |panel, cx| {
                        panel.stop(device.clone(), cx);
                    })),
                    // Only the device of the try, which belongs to it.
                    "stop" => act!(|_, cx| panel.update(cx, |panel, cx| {
                        panel.shut_down(device.id.clone(), cx);
                    })),
                    "start" => {
                        act!(|_, cx| panel.update(cx, |panel, cx| panel.start(device.clone(), cx)));
                        shown(cx).await;
                    }
                    "measure" => {
                        let helper = panel.read_with(cx, |panel, _| panel.connection().and_then(Link::helper_pid))
                            .unwrap_or_else(|| fail("helper is not running"));
                        let before = (processor(helper), act!(|_, cx| panel.read(cx).drawn()));
                        let begun = std::time::Instant::now();
                        pause((numbers[0] * 1000.) as u64, cx).await;
                        let seconds = begun.elapsed().as_secs_f64();
                        let after = (processor(helper), act!(|_, cx| panel.read(cx).drawn()));
                        let reading = panel.read_with(cx, |panel, _| panel.reads());
                        // What one frame takes of the thread of the window.
                        let mut drawn: Vec<f64> = vec![];
                        for _ in 0..60 {
                            pause(16, cx).await;
                            drawn.push(act!(long::draw));
                        }
                        drawn.sort_by(f64::total_cmp);
                        let share = |i: usize| (after.0[i] - before.0[i]) / seconds * 100.;
                        eprintln!(
                            "visual-test: {}, {:.1} pictures/s, {:.1} ms old, window {:.1}% and helper {:.1}% of a core, \
                             a frame {:.2} ms, at most {:.2} ms",
                            if reading { "reads the screen" } else { "rests" },
                            (after.1.0 - before.1.0) as f64 / seconds,
                            after.1.1.as_secs_f64() * 1000.,
                            share(0),
                            share(1),
                            drawn[30],
                            drawn[59],
                        );
                    }
                    "save" => act!(|window, _| {
                        let frame = window.render_to_image().unwrap_or_else(|e| fail(e));
                        frame.save(rest).unwrap_or_else(|e| fail(e));
                    }),
                    other => fail(format_args!("unknown step: {other}")),
                }
                eprintln!("visual-test: {step}");
            }
            act!(|window, cx| save_frame(output, window, cx));
        })
        .detach();
}

fn act_mouse(panel: &Panel, x: f32, y: f32, step: u8, cx: &mut AsyncWindowContext) {
    cx.update(|window, cx| mouse(panel, x, y, step, window, cx))
        .unwrap_or_else(|e| fail(e));
}
