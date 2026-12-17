//! The card in a pretended window, with a device that only writes down what it
//! is told.
use super::*;
use bc_devices::{Event, Frame, Input, Link, Missing, Session};
use futures::channel::mpsc;
use gpui_kit::{TestAppContext, VisualTestContext, WindowVisibility};
// The glob above also brings a `test` of GPUI, which would expand to itself.
use std::prelude::v1::test;
use std::sync::Mutex;

#[derive(Default)]
struct Log {
    inputs: Vec<Input>,
    shut_down: usize,
    say: Option<mpsc::UnboundedSender<Event>>,
}

#[derive(Clone)]
struct Fake(Arc<Mutex<Log>>);

impl Fake {
    fn log<T>(&self, read: impl FnOnce(&mut Log) -> T) -> T {
        read(&mut self.0.lock().unwrap())
    }

    /// `Show` and `Hide` since the last call.
    fn shown(&self) -> Vec<bool> {
        let inputs = self.log(|log| std::mem::take(&mut log.inputs));
        inputs
            .iter()
            .filter_map(|one| match one {
                Input::Show { .. } => Some(true),
                Input::Hide => Some(false),
                _ => None,
            })
            .collect()
    }
}

impl Link for Fake {
    fn send(&self, input: Input) {
        self.log(|log| log.inputs.push(input));
    }

    /// The screen is still, or there is none.
    fn frame(&self) -> Option<Frame> {
        None
    }
}

fn device() -> Device {
    Device {
        id: "one".into(),
        name: "iPhone".into(),
        system: "iOS 27.0".into(),
        power: Power::On,
    }
}

impl Devices for Fake {
    fn list(&self) -> Result<Vec<Device>, Problem> {
        Ok(vec![device()])
    }

    fn start(&self, _: &str) -> Result<(), String> {
        Ok(())
    }

    fn shut_down(&self, _: &str) -> Result<(), String> {
        self.log(|log| log.shut_down += 1);
        Ok(())
    }

    fn connect(&self, _: &str) -> Result<Session, String> {
        let (say, events) = mpsc::unbounded();
        let _ = say.unbounded_send(Event::Ready);
        self.log(|log| log.say = Some(say));
        let (_, news) = mpsc::channel(0);
        Ok(Session {
            events,
            news,
            link: Box::new(self.clone()),
        })
    }

    fn home(&self, _: &str) -> Result<(), String> {
        Ok(())
    }

    fn screenshot(&self, _: &str) -> Result<Vec<u8>, String> {
        Err(String::new())
    }
}

fn card(cx: &mut TestAppContext) -> (Fake, Entity<DevicePanel>, &mut VisualTestContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::theme::install(&bc_theme::ThemeStore::default(), cx);
        crate::theme::apply(true, cx);
    });
    let fake = Fake(Arc::default());
    let devices = Arc::new(fake.clone());
    let (panel, cx) = cx.add_window_view(|_, cx| DevicePanel::new(devices, cx));
    panel.update(cx, |panel, cx| panel.set_visible(true, cx));
    cx.run_until_parked();
    (fake, panel, cx)
}

#[gpui_kit::test]
fn a_window_out_of_sight_lets_a_still_device_rest(cx: &mut TestAppContext) {
    let (fake, panel, cx) = card(cx);
    panel.update(cx, |panel, cx| panel.open(device(), cx));
    cx.run_until_parked();
    assert_eq!(fake.shown(), [true]);
    // No picture ever came, so none can tell that the window is not drawn.
    cx.simulate_visibility_change(WindowVisibility::Hidden);
    cx.run_until_parked();
    assert_eq!(fake.shown(), [false]);
    // Nothing that happens meanwhile wakes the helper.
    let say = fake.log(|log| log.say.clone().unwrap());
    say.unbounded_send(Event::Dark).unwrap();
    panel.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    assert!(fake.shown().is_empty());
    cx.simulate_visibility_change(WindowVisibility::Visible);
    cx.run_until_parked();
    assert_eq!(fake.shown(), [true]);
    // The closed card rests as well.
    panel.update(cx, |panel, cx| panel.set_visible(false, cx));
    assert_eq!(fake.shown(), [false]);
}

#[gpui_kit::test]
fn a_device_started_here_is_not_shut_down_without_a_question(cx: &mut TestAppContext) {
    let (fake, panel, cx) = card(cx);
    panel.update(cx, |panel, cx| panel.start(device(), cx));
    cx.run_until_parked();
    // While the card is closed Xcode may start the device again. The list
    // looks the same before and after.
    panel.update(cx, |panel, cx| panel.set_visible(false, cx));
    panel.update(cx, |panel, cx| panel.set_visible(true, cx));
    cx.run_until_parked();
    panel.update(cx, |panel, cx| panel.stop(device(), cx));
    cx.run_until_parked();
    assert_eq!(fake.log(|log| log.shut_down), 0);
    assert!(panel.read_with(cx, |panel, _| panel.asking.is_some()));
    panel.update(cx, |panel, cx| panel.shut_down("one".into(), cx));
    cx.run_until_parked();
    assert_eq!(fake.log(|log| log.shut_down), 1);
    assert!(panel.read_with(cx, |panel, _| panel.asking.is_none()
        && panel.live.is_none()));
}

#[gpui_kit::test]
fn what_works_again_is_not_complained_about(cx: &mut TestAppContext) {
    let (fake, panel, cx) = card(cx);
    panel.update(cx, |panel, cx| panel.open(device(), cx));
    cx.run_until_parked();
    let say = fake.log(|log| log.say.clone().unwrap());
    let missing = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        panel.read_with(cx, |panel, _| panel.live.as_ref().unwrap().missing.clone())
    };
    for one in [Missing::Touch, Missing::Keyboard, Missing::Touch] {
        say.unbounded_send(Event::Missing(one)).unwrap();
    }
    assert_eq!(missing(cx), [Missing::Touch, Missing::Keyboard]);
    say.unbounded_send(Event::Back(Missing::Touch)).unwrap();
    assert_eq!(missing(cx), [Missing::Keyboard]);
}
