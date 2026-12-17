use gpui::{
    App, AppContext, Bounds, Context, IntoElement, Render, Styled, Window, WindowBounds,
    WindowOptions, canvas, px, size,
};
use objc2_core_foundation::CFRetained;
use objc2_core_video::CVPixelBuffer;
use std::{
    cell::RefCell,
    ptr::NonNull,
    rc::Rc,
    time::{Duration, Instant},
};

unsafe extern "C" {
    fn connect_sim();
    fn tap();
    fn capture() -> *mut CVPixelBuffer;
    fn read_expo();
    fn take_decoded() -> *mut CVPixelBuffer;
    fn marker(frame: &CVPixelBuffer) -> i32;
    fn cpu_seconds() -> f64;
}

const WARMUP: Duration = Duration::from_secs(3);
const RUN: Duration = Duration::from_secs(15);
const PERIOD: Duration = Duration::from_millis(750);

#[derive(Default)]
struct Samples {
    sent: usize,
    pending: Option<(Instant, bool)>,
    latency: Vec<f64>,
    frames: usize,
}

impl Samples {
    fn observe(&mut self, now: Instant, white: bool) {
        self.frames += 1;
        if let Some((then, previous)) = self.pending
            && previous != white
        {
            self.latency.push((now - then).as_secs_f64() * 1000.);
            self.pending = None;
        }
    }

    fn send(&mut self, now: Instant, white: bool) {
        self.sent += 1;
        self.pending = Some((now, white));
    }
}

struct Trial {
    expo: bool,
    last: Option<CFRetained<CVPixelBuffer>>,
    opened: Instant,
    start: Option<(Instant, f64)>,
    samples: Samples,
}

impl Trial {
    fn draw(&mut self, window: &mut Window, bounds: Bounds<gpui::Pixels>, cx: &mut App) {
        // Both functions transfer one retained reference, or NULL if unchanged.
        let ptr = unsafe { if self.expo { take_decoded() } else { capture() } };
        if let Some(ptr) = NonNull::new(ptr) {
            self.last = Some(unsafe { CFRetained::from_raw(ptr) });
        }
        let Some(frame) = &self.last else {
            assert!(self.opened.elapsed() < Duration::from_secs(10), "no frames");
            return;
        };
        let white = unsafe { marker(frame) } >= 128;
        window.paint_surface(bounds, frame.clone());
        let now = Instant::now();
        if self.opened.elapsed() < WARMUP {
            return;
        }
        let &(start, cpu) = &*self.start.get_or_insert_with(|| {
            println!("start");
            (now, unsafe { cpu_seconds() })
        });
        let elapsed = now - start;
        if elapsed >= RUN {
            let percent = 100. * (unsafe { cpu_seconds() } - cpu) / elapsed.as_secs_f64();
            println!("stop");
            eprintln!(
                "fps={:.2} cpu={percent:.2} sent={} ms={:?}",
                self.samples.frames as f64 / elapsed.as_secs_f64(),
                self.samples.sent,
                self.samples.latency
            );
            cx.quit();
            return;
        }
        if !ptr.is_null() {
            self.samples.observe(now, white);
        }
        // Never overlap two taps. A lost response invalidates the run.
        if self.samples.pending.is_none() && elapsed >= PERIOD * self.samples.sent as u32 {
            self.samples.send(Instant::now(), white);
            if self.expo {
                println!("tap");
            } else {
                // The client is initialized once and used only on the UI thread.
                unsafe { tap() };
            }
        }
    }
}

struct View(Rc<RefCell<Trial>>);

impl Render for View {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        window.request_animation_frame();
        let trial = self.0.clone();
        canvas(
            |_, _, _| (),
            move |bounds, (), window, cx| {
                trial.borrow_mut().draw(window, bounds, cx);
            },
        )
        .size_full()
    }
}

fn main() {
    let expo = match std::env::args().nth(1).as_deref() {
        Some("expo") => true,
        Some("native") => false,
        _ => panic!("expected native or expo"),
    };
    gpui_platform::application().run(move |cx: &mut App| {
        if expo {
            std::thread::spawn(|| unsafe { read_expo() });
        } else {
            unsafe { connect_sim() };
        }
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(268.), px(582.67)),
                cx,
            ))),
            ..Default::default()
        };
        let opening = cx.open_window(options, move |_, cx| {
            cx.new(|_| {
                View(Rc::new(RefCell::new(Trial {
                    expo,
                    last: None,
                    opened: Instant::now(),
                    start: None,
                    samples: Samples::default(),
                })))
            })
        });
        cx.spawn(async move |_| {
            opening.await.unwrap();
        })
        .detach();
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn counts_only_the_first_transition_after_a_tap() {
        let mut samples = Samples::default();
        let now = Instant::now();
        samples.observe(now, false);
        samples.send(now, false);
        samples.observe(now + Duration::from_millis(10), false);
        assert!(samples.pending.is_some());
        samples.observe(now + Duration::from_millis(40), true);
        samples.observe(now + Duration::from_millis(55), true);
        assert_eq!(samples.latency, [40.]);
        assert_eq!(samples.frames, 4);
        assert!(samples.pending.is_none());
    }
}
