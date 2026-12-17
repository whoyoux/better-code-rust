//! One device on the screen: its pictures, the mouse as a finger and the
//! keyboard. The picture fills the panel and keeps its shape.
use super::{CONTEXT, DevicePanel, keys, reason, strip};
use crate::theme::palette;
use bc_devices::{Device, End, Event, Frame, Input, Link, Missing, Orientation, Phase, Session};
use bc_i18n::ui as t;
use futures::StreamExt as _;
use gpui_kit::component::{Sizable as _, button::Button, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::time::{Duration, Instant};

/// Pictures that nobody draws for so long are not needed.
const UNSEEN: Duration = Duration::from_secs(1);
/// The finger of the wheel goes up after this pause.
const WHEEL: Duration = Duration::from_millis(120);
/// How many times in that pause the device hears that the finger stays.
const STILL: u32 = 4;
/// It hears only of a finger that moved, so this one trembles by a pixel.
const PIXEL: f64 = 0.0005;
/// A wheel starts away from the edges, where a swipe belongs to the system.
const INSIDE: (f64, f64) = (0.06, 0.94);

pub(super) enum State {
    Connecting,
    Live,
    Ended(End),
    Failed(String),
}

pub(super) struct Live {
    pub(super) device: Device,
    pub(super) state: State,
    link: Option<Box<dyn Link>>,
    frame: Option<Frame>,
    /// What does not work in this connection.
    pub(super) missing: Vec<Missing>,
    orientation: Orientation,
    /// The most pixels last asked for; `None` while the helper rests.
    asked: Option<(u32, u32)>,
    /// When a picture came that has not been drawn yet.
    waiting: Option<Instant>,
    /// Where the picture is in the window.
    place: Bounds<Pixels>,
    finger: bool,
    wheel: Option<Point<f64>>,
    /// How many pictures were drawn, and the usual age of one then.
    #[cfg(feature = "visual-test")]
    drawn: (usize, Duration),
    _lift: Option<Task<()>>,
    _tasks: Vec<Task<()>>,
}

impl Live {
    fn send(&self, input: Input) {
        if let Some(link) = &self.link {
            link.send(input);
        }
    }

    /// The helper rests until the next `fit`.
    pub(super) fn hide(&mut self) {
        self.frame = None;
        self.waiting = None;
        self.finger = false;
        self.wheel = None;
        if self.asked.take().is_some() {
            self.send(Input::Hide);
        }
    }

    fn rotate(&mut self) {
        self.orientation = self.orientation.turned();
        self.send(Input::Rotate(self.orientation));
    }

    fn touch(&self, phase: Phase, at: Point<f64>) {
        self.send(Input::Touch {
            phase,
            x: at.x,
            y: at.y,
        });
    }

    /// The newest picture, if there is one since the last time.
    fn take(&mut self) {
        if let Some(frame) = self.link.as_ref().and_then(|link| link.frame()) {
            if self.frame.is_none() {
                self.orientation = frame.orientation;
            }
            #[cfg(feature = "visual-test")]
            {
                let (count, usual) = self.drawn;
                let age = frame.taken.elapsed();
                let usual = if count == 0 {
                    age
                } else {
                    (usual * 15 + age) / 16
                };
                self.drawn = (count + 1, usual);
            }
            self.frame = Some(frame);
        }
    }

    /// The panel in this frame: asks for pictures of its size and takes the
    /// newest one. A window may be drawn once more while nobody sees it.
    fn fit(&mut self, bounds: Bounds<Pixels>, scale: f32, visible: bool) {
        if !visible {
            return;
        }
        let pixels = |length: Pixels| (f32::from(length) * scale).round().max(2.) as u32;
        let most = (pixels(bounds.size.width), pixels(bounds.size.height));
        if self.asked != Some(most) && self.link.is_some() {
            self.asked = Some(most);
            self.send(Input::Show {
                width: most.0,
                height: most.1,
            });
        }
        self.take();
        self.waiting = None;
        if let Some(frame) = &self.frame {
            self.place = place((frame.width, frame.height), bounds, scale);
        }
    }
}

/// Where a picture goes in `bounds`: whole, in the middle, and pixel for pixel
/// when it was made for this size.
fn place(picture: (u32, u32), bounds: Bounds<Pixels>, scale: f32) -> Bounds<Pixels> {
    let (width, height) = (picture.0 as f32 / scale, picture.1 as f32 / scale);
    let room = (
        f32::from(bounds.size.width) / width,
        f32::from(bounds.size.height) / height,
    );
    let grow = room.0.min(room.1);
    // The helper rounds to whole pairs of pixels.
    let exact = (grow - 1.) * width.max(height) * scale < 2.5 && grow >= 1.;
    let grow = if exact { 1. } else { grow };
    let size = size(px(width * grow), px(height * grow));
    let origin = bounds.origin + point((bounds.size.width - size.width) / 2., px(0.));
    Bounds { origin, size }
}

/// A point of the window as parts of the picture.
fn spot(place: Bounds<Pixels>, at: Point<Pixels>) -> Point<f64> {
    let part = |at: Pixels, start: Pixels, length: Pixels| {
        (f64::from(f32::from(at - start)) / f64::from(f32::from(length).max(1.))).clamp(0., 1.)
    };
    point(
        part(at.x, place.origin.x, place.size.width),
        part(at.y, place.origin.y, place.size.height),
    )
}

impl DevicePanel {
    pub(crate) fn rotate(&mut self) {
        if let Some(live) = &mut self.live {
            live.rotate();
        }
    }

    /// Shows a running device.
    pub(crate) fn open(&mut self, device: Device, cx: &mut Context<Self>) {
        let devices = self.devices.clone();
        let id = device.id.clone();
        let session = cx.background_spawn(async move { devices.connect(&id) });
        let connecting = cx.spawn(async move |this, cx| {
            let session = session.await;
            let _ = this.update(cx, |this, cx| this.connected(session, cx));
        });
        self.live = Some(Live {
            device,
            state: State::Connecting,
            link: None,
            frame: None,
            missing: vec![],
            orientation: Orientation::Upright,
            asked: None,
            waiting: None,
            place: Bounds::default(),
            finger: false,
            wheel: None,
            #[cfg(feature = "visual-test")]
            drawn: Default::default(),
            _lift: None,
            _tasks: vec![connecting],
        });
        cx.notify();
    }

    fn connected(&mut self, session: Result<Session, String>, cx: &mut Context<Self>) {
        let Some(live) = &mut self.live else { return };
        let Session {
            mut events,
            mut news,
            link,
        } = match session {
            Ok(session) => session,
            Err(error) => {
                live.state = State::Failed(error);
                return cx.notify();
            }
        };
        live.link = Some(link);
        let told = cx.spawn(async move |this, cx| {
            while let Some(event) = events.next().await {
                if this.update(cx, |this, cx| this.event(event, cx)).is_err() {
                    break;
                }
            }
        });
        let drawn = cx.spawn(async move |this, cx| {
            while news.next().await.is_some() {
                if this.update(cx, Self::picture).is_err() {
                    break;
                }
            }
        });
        // The finished task that led here may go.
        live._tasks = vec![told, drawn];
        cx.notify();
    }

    /// A new picture waits. The system says when the window cannot be seen, see
    /// `sighted`. This is for a window that does not draw for another reason.
    fn picture(&mut self, cx: &mut Context<Self>) {
        let Some(live) = &mut self.live else { return };
        // An in-flight notification may arrive just after Hide.
        if live.asked.is_none() {
            if let Some(link) = &live.link {
                let _ = link.frame();
            }
            return;
        }
        let since = *live.waiting.get_or_insert_with(Instant::now);
        if since.elapsed() > UNSEEN {
            live.hide();
        } else if live.frame.is_none() {
            // It takes the place of a message.
            live.take();
        }
        cx.notify();
    }

    fn event(&mut self, event: Event, cx: &mut Context<Self>) {
        let Some(live) = &mut self.live else { return };
        match event {
            Event::Ready => live.state = State::Live,
            Event::Missing(one) => {
                if !live.missing.contains(&one) {
                    live.missing.push(one);
                }
            }
            Event::Back(one) => live.missing.retain(|other| *other != one),
            Event::Dark => live.frame = None,
            Event::Ended(End::Off) => return self.leave(cx),
            Event::Ended(end) => {
                live.state = State::Ended(end);
                live.link = None;
                live.hide();
            }
        }
        cx.notify();
    }

    fn press(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.focus.clone().focus(window, cx);
        let Some(live) = &mut self.live else { return };
        if live.frame.is_none() || !live.place.contains(&event.position) {
            return;
        }
        if let Some(at) = live.wheel.take() {
            live.touch(Phase::Up, at);
        }
        live.finger = true;
        live.touch(Phase::Down, spot(live.place, event.position));
    }

    fn drag(&mut self, at: Point<Pixels>, phase: Phase) {
        if let Some(live) = self.live.as_mut().filter(|live| live.finger) {
            live.finger = phase != Phase::Up;
            live.touch(phase, spot(live.place, at));
        }
    }

    /// The wheel drags a finger that stays under the pointer.
    fn wheel(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) {
        let Some(live) = self
            .live
            .as_mut()
            .filter(|l| l.frame.is_some() && !l.finger)
        else {
            return;
        };
        let delta = event.delta.pixel_delta(px(20.));
        if delta.x == px(0.) && delta.y == px(0.) {
            return;
        }
        let inside = |part: f64| part.clamp(INSIDE.0, INSIDE.1);
        let from = live.wheel.unwrap_or_else(|| {
            let start = spot(live.place, event.position);
            let start = point(inside(start.x), inside(start.y));
            live.touch(Phase::Down, start);
            start
        });
        let part = |length: Pixels, whole: Pixels| f64::from(length / whole.max(px(1.)));
        let to = point(
            from.x + part(delta.x, live.place.size.width),
            from.y + part(delta.y, live.place.size.height),
        );
        let stop = point(inside(to.x), inside(to.y));
        live.touch(Phase::Move, stop);
        // At the edge the finger goes up, and the next turn starts again.
        if stop == to {
            live.wheel = Some(to);
        } else {
            live.touch(Phase::Up, stop);
            live.wheel = None;
        }
        live._lift = Some(cx.spawn(async move |this, cx| {
            // The finger stands still before it goes up. Without this iOS goes
            // on scrolling, and a trackpad has already sent its own momentum.
            for i in 0..STILL {
                cx.background_executor().timer(WHEEL / STILL).await;
                let _ = this.update(cx, |this, _| {
                    if let Some(live) = &this.live
                        && let Some(at) = live.wheel
                    {
                        let aside = if i % 2 == 0 { PIXEL } else { 0. };
                        live.touch(Phase::Move, point(at.x, at.y + aside));
                    }
                });
            }
            let _ = this.update(cx, |this, _| {
                if let Some(live) = &mut this.live
                    && let Some(at) = live.wheel.take()
                {
                    live.touch(Phase::Up, at);
                }
            });
        }));
    }

    /// Every key goes down and up at once: macOS tells nothing about the
    /// release of a key under ⌘, and a key must never stay held.
    fn key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let Some(live) = self.live.as_ref().filter(|live| live.link.is_some()) else {
            return;
        };
        let pressed = keys::usages(&event.keystroke);
        if pressed.is_empty() {
            return;
        }
        cx.stop_propagation();
        let send = |&usage: &u16, down| live.send(Input::Key { usage, down });
        pressed.iter().for_each(|one| send(one, true));
        pressed.iter().rev().for_each(|one| send(one, false));
    }

    pub(super) fn live_body(&self, live: &Live, cx: &Context<Self>) -> AnyElement {
        let p = palette(cx);
        let message = match &live.state {
            State::Connecting => Some((t::device_connecting().to_owned(), false)),
            State::Live if live.frame.is_none() => Some((t::device_dark().to_owned(), false)),
            State::Live => None,
            State::Ended(end) => Some((reason(*end).to_owned(), true)),
            State::Failed(error) => Some((error.clone(), true)),
        };
        let limits = live.missing.iter().map(|one| match one {
            Missing::Touch => t::device_no_touch(),
            Missing::Keyboard => t::device_no_keyboard(),
            Missing::Rotation => t::device_no_rotation(),
        });
        let device = live.device.clone();
        let (panel, painted) = (cx.entity(), cx.entity());
        v_flex()
            .flex_1()
            .min_h_0()
            .w_full()
            .children(limits.map(|text| strip(p).text_color(p.warning_foreground).child(text)))
            .child(
                div()
                    .id("device-screen")
                    .key_context(CONTEXT)
                    .track_focus(&self.focus)
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .p_3()
                    .on_key_down(cx.listener(Self::key))
                    .on_mouse_down(MouseButton::Left, cx.listener(Self::press))
                    .on_scroll(cx.listener(|this, event, _, cx| this.wheel(event, cx)))
                    .child(
                        canvas(
                            move |bounds, window, cx| {
                                panel.update(cx, |this, _| {
                                    let visible = this.visible && window.is_visible();
                                    if let Some(live) = &mut this.live {
                                        live.fit(bounds, window.scale_factor(), visible);
                                    }
                                });
                            },
                            move |_, _, window, cx| paint(&painted, window, cx),
                        )
                        .size_full(),
                    )
                    .when_some(message, |s, (text, again)| {
                        s.child(
                            v_flex()
                                .absolute()
                                .inset_0()
                                .p_4()
                                .gap_3()
                                .items_center()
                                .justify_center()
                                .text_center()
                                .text_sm()
                                .text_color(p.text_muted)
                                .child(text)
                                .when(again, |s| {
                                    s.child(
                                        Button::new("device-again")
                                            .outline()
                                            .small()
                                            .label(t::device_again())
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.open(device.clone(), cx);
                                            })),
                                    )
                                }),
                        )
                    }),
            )
            .into_any_element()
    }
}

fn paint(panel: &Entity<DevicePanel>, window: &mut Window, cx: &mut App) {
    let this = panel.read(cx);
    let Some(live) = &this.live else { return };
    if live.frame.is_none() {
        return;
    }
    let p = palette(cx);
    let edge = if this.focus.is_focused(window) {
        p.accent
    } else {
        p.border
    };
    window.paint_quad(fill(live.place.dilate(px(1.)), edge));
    #[cfg(target_os = "macos")]
    if let Some(frame) = &live.frame {
        window.paint_surface(live.place, frame.buffer());
    }
    // A finger goes on outside the picture until the button is up.
    // Register before the press. On a still screen even the release may
    // arrive before the next paint. drag() ignores events without a finger.
    {
        let moved = panel.downgrade();
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
            if phase == DispatchPhase::Capture {
                let phase = if event.dragging() {
                    Phase::Move
                } else {
                    Phase::Up
                };
                let _ = moved.update(cx, |this, _| this.drag(event.position, phase));
            }
        });
        let ended = panel.downgrade();
        window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
            if phase == DispatchPhase::Capture && event.button == MouseButton::Left {
                let _ = ended.update(cx, |this, _| this.drag(event.position, Phase::Up));
            }
        });
    }
}

#[cfg(feature = "visual-test")]
impl DevicePanel {
    pub(crate) fn connection(&self) -> Option<&dyn Link> {
        self.live.as_ref()?.link.as_deref()
    }

    /// The list was read.
    pub(crate) fn ready(&self) -> bool {
        !matches!(self.list, super::List::Loading)
    }

    pub(crate) fn device(&self, id: &str) -> Option<Device> {
        match &self.list {
            super::List::Ready(all) => all.iter().find(|one| one.id == id).cloned(),
            _ => None,
        }
    }

    pub(crate) fn place(&self) -> Bounds<Pixels> {
        self.live.as_ref().map(|one| one.place).unwrap_or_default()
    }

    /// The helper reads the screen.
    pub(crate) fn reads(&self) -> bool {
        self.live.as_ref().is_some_and(|one| one.asked.is_some())
    }

    pub(crate) fn drawn(&self) -> (usize, Duration) {
        self.live.as_ref().map(|one| one.drawn).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::{place, spot};
    use gpui_kit::{Bounds, Pixels, point, px, size};

    fn area(x: f32, y: f32, width: f32, height: f32) -> Bounds<Pixels> {
        Bounds {
            origin: point(px(x), px(y)),
            size: size(px(width), px(height)),
        }
    }

    #[test]
    fn a_picture_keeps_its_shape() {
        // Made for this panel: the helper rounded 600 × 1304.3 to pairs.
        let made = place((600, 1304), area(10., 20., 300., 800.), 2.);
        assert_eq!(made, area(10., 20., 300., 652.));
        // The panel grew and the next picture is not here yet.
        let grown = place((600, 1200), area(0., 0., 400., 900.), 2.);
        assert_eq!(grown, area(0., 0., 400., 800.));
        let shrunk = place((600, 1200), area(0., 0., 400., 300.), 2.);
        assert_eq!(shrunk, area(125., 0., 150., 300.));
    }

    #[test]
    fn a_finger_stays_on_the_screen() {
        let place = area(100., 50., 200., 400.);
        assert_eq!(spot(place, point(px(150.), px(150.))), point(0.25, 0.25));
        assert_eq!(spot(place, point(px(0.), px(900.))), point(0., 1.));
    }
}
