//! The “Device” card of the right panel (PNL-12): the simulators of Xcode, and
//! one of them live. Everything slow or private is behind `bc_devices`; the
//! screen itself, the mouse and the keyboard are in `live.rs`.
use crate::{
    Workspace,
    theme::{Palette, palette},
};
use bc_devices::{Device, Devices, End, Power, Problem};
use bc_i18n::ui as t;
use gpui_kit::assets::IconName as Glyph;
use gpui_kit::component::{
    Icon, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::{collections::HashMap, sync::Arc, time::Duration};

mod keys;
mod live;
use live::{Live, State};

const CONTEXT: &str = "Device";
const XCODE: &str = "https://apps.apple.com/app/xcode/id497799835";
/// How often the list is read while a device starts or stops.
const SOON: Duration = Duration::from_millis(1500);
/// How long a good message stays.
const READ: Duration = Duration::from_secs(5);

pub(crate) fn install(cx: &mut App) {
    // GPUI Kit moves the focus with these everywhere in the window; on the
    // device they belong to its application.
    cx.bind_keys(
        ["tab", "shift-tab", "escape", "enter"]
            .map(|key| KeyBinding::new(key, NoAction {}, Some(CONTEXT))),
    );
}

enum List {
    Loading,
    Ready(Vec<Device>),
    Missing(Problem),
}

struct Notice {
    text: String,
    error: bool,
}

pub(crate) struct DevicePanel {
    devices: Arc<dyn Devices>,
    list: List,
    /// The number of the last read of the list. Earlier ones are late.
    reads: usize,
    /// What was asked of Xcode and has not happened yet.
    busy: HashMap<String, Power>,
    /// The device in the question before shutting it down.
    asking: Option<Device>,
    live: Option<Live>,
    visible: bool,
    notice: Option<Notice>,
    focus: FocusHandle,
    again: Option<Task<()>>,
    _hush: Option<Task<()>>,
    sight: Option<Subscription>,
}

impl DevicePanel {
    fn new(devices: Arc<dyn Devices>, cx: &mut Context<Self>) -> Self {
        Self {
            devices,
            list: List::Loading,
            reads: 0,
            busy: HashMap::new(),
            asking: None,
            live: None,
            visible: false,
            notice: None,
            focus: cx.focus_handle(),
            again: None,
            _hush: None,
            sight: None,
        }
    }

    #[cfg(feature = "visual-test")]
    pub(crate) fn backend(&self) -> Arc<dyn Devices> {
        self.devices.clone()
    }

    /// Called whenever the window is drawn.
    pub(crate) fn set_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        if self.visible == visible {
            return;
        }
        self.visible = visible;
        if visible {
            self.refresh(cx);
        } else {
            self.asking = None;
            self.again = None;
            if let Some(live) = &mut self.live {
                live.hide();
            }
        }
        cx.notify();
    }

    /// The system shows the window or stopped showing it: covered, minimized,
    /// on another desktop. Nothing is drawn then, also when pictures come, and
    /// a still screen sends none that would tell.
    fn sighted(&mut self, visible: bool, cx: &mut Context<Self>) {
        if !visible && let Some(live) = &mut self.live {
            live.hide();
        }
        // The next drawing asks for pictures again.
        cx.notify();
    }

    pub(crate) fn refresh(&mut self, cx: &mut Context<Self>) {
        self.reads += 1;
        let read = self.reads;
        let devices = self.devices.clone();
        let list = cx.background_spawn(async move { devices.list() });
        cx.spawn(async move |this, cx| {
            let list = list.await;
            let _ = this.update(cx, |this, cx| {
                if this.reads == read {
                    this.listed(list, cx);
                }
            });
        })
        .detach();
    }

    fn listed(&mut self, list: Result<Vec<Device>, Problem>, cx: &mut Context<Self>) {
        self.list = match list {
            Ok(devices) => List::Ready(devices),
            Err(problem) => List::Missing(problem),
        };
        // The question was about a device that has ended in the meantime.
        if let Some(asking) = &self.asking
            && !matches!(&self.list, List::Ready(all) if all
                .iter()
                .any(|one| one.id == asking.id && one.power == Power::On))
        {
            self.asking = None;
        }
        let changing = matches!(&self.list, List::Ready(all) if all
            .iter()
            .any(|one| matches!(self.power(one), Power::Starting | Power::Stopping)));
        self.again = (changing && self.visible).then(|| {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(SOON).await;
                let _ = this.update(cx, |this, cx| this.refresh(cx));
            })
        });
        cx.notify();
    }

    /// What was asked for wins over what Xcode still says.
    fn power(&self, device: &Device) -> Power {
        self.busy.get(&device.id).copied().unwrap_or(device.power)
    }

    /// Runs one slow command and shows its error.
    fn ask<T: Send + 'static>(
        &mut self,
        work: impl FnOnce(&dyn Devices) -> Result<T, String> + Send + 'static,
        then: impl FnOnce(&mut Self, Option<T>, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        let devices = self.devices.clone();
        let work = cx.background_spawn(async move { work(devices.as_ref()) });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                let value = result.map_err(|error| this.tell(error, true, cx)).ok();
                then(this, value, cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn tell(&mut self, text: String, error: bool, cx: &mut Context<Self>) {
        self.notice = Some(Notice { text, error });
        self._hush = (!error).then(|| {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(READ).await;
                let _ = this.update(cx, |this, cx| {
                    this.notice = None;
                    cx.notify();
                });
            })
        });
        cx.notify();
    }

    pub(crate) fn start(&mut self, device: Device, cx: &mut Context<Self>) {
        self.notice = None;
        self.busy.insert(device.id.clone(), Power::Starting);
        let id = device.id.clone();
        self.ask(
            move |devices| devices.start(&id),
            move |this, done, cx| {
                this.busy.remove(&device.id);
                if done.is_some() && this.live.is_none() && this.visible {
                    this.open(device, cx);
                }
                this.refresh(cx);
            },
            cx,
        );
        cx.notify();
    }

    /// Asks before shutting the device down. Always: it may have been started
    /// here, then restarted by Xcode or a test while nobody looked at the list.
    pub(crate) fn stop(&mut self, device: Device, cx: &mut Context<Self>) {
        self.asking = Some(device);
        cx.notify();
    }

    pub(crate) fn shut_down(&mut self, id: String, cx: &mut Context<Self>) {
        self.asking = None;
        self.notice = None;
        self.busy.insert(id.clone(), Power::Stopping);
        let device = id.clone();
        self.ask(
            move |devices| devices.shut_down(&device),
            move |this, done, cx| {
                this.busy.remove(&id);
                if done.is_some() && this.live.as_ref().is_some_and(|live| live.device.id == id) {
                    this.live = None;
                }
                this.refresh(cx);
            },
            cx,
        );
        cx.notify();
    }

    /// Goes back to the list. The device keeps running.
    fn leave(&mut self, cx: &mut Context<Self>) {
        self.live = None;
        self.asking = None;
        self.notice = None;
        self.refresh(cx);
        cx.notify();
    }

    pub(crate) fn home(&mut self, cx: &mut Context<Self>) {
        if let Some(live) = &self.live {
            let id = live.device.id.clone();
            self.ask(move |devices| devices.home(&id), |_, _, _| (), cx);
        }
    }

    pub(crate) fn screenshot(&mut self, cx: &mut Context<Self>) {
        let Some(live) = &self.live else { return };
        let id = live.device.id.clone();
        self.ask(
            move |devices| devices.screenshot(&id),
            |this, png, cx| {
                if let Some(png) = png {
                    let image = Image::from_bytes(ImageFormat::Png, png);
                    cx.write_to_clipboard(ClipboardItem::new_image(&image));
                    this.tell(t::device_copied().into(), false, cx);
                }
            },
            cx,
        );
    }

    fn header(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let p = palette(cx);
        let icon_button = |id: &'static str, glyph: Glyph, tip: &'static str| {
            Button::new(id)
                .ghost()
                .xsmall()
                .icon(Icon::new(glyph))
                .tooltip(tip)
        };
        let row = h_flex()
            .h(px(48.))
            .flex_shrink_0()
            .px_3()
            .gap_2()
            .border_b_1()
            .border_color(p.border)
            .text_sm();
        let title = |text: String| {
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .font_weight(FontWeight::MEDIUM)
                .child(text)
        };
        let Some(live) = &self.live else {
            return row
                .child(
                    Icon::new(Glyph::Smartphone)
                        .small()
                        .text_color(p.text_muted),
                )
                .child(title(t::device().to_owned()))
                .child(
                    icon_button("devices-refresh", Glyph::RefreshCw, t::refresh())
                        .on_click(cx.listener(|this, _, _, cx| this.refresh(cx))),
                );
        };
        let running = matches!(live.state, State::Live);
        let device = live.device.clone();
        row.child(
            icon_button("device-back", Glyph::ArrowLeft, t::devices_back())
                .on_click(cx.listener(|this, _, _, cx| this.leave(cx))),
        )
        .child(title(format!("{} · {}", device.name, device.system)))
        .when(running, |s| {
            s.child(
                icon_button("device-home", Glyph::House, t::device_home())
                    .on_click(cx.listener(|this, _, _, cx| this.home(cx))),
            )
            .child(
                icon_button("device-rotate", Glyph::RotateCcwSquare, t::device_rotate())
                    .on_click(cx.listener(|this, _, _, _| this.rotate())),
            )
            .child(
                icon_button("device-screenshot", Glyph::Camera, t::device_screenshot())
                    .on_click(cx.listener(|this, _, _, cx| this.screenshot(cx))),
            )
            .child(
                icon_button("device-shut-down", Glyph::Power, t::device_shut_down())
                    .on_click(cx.listener(move |this, _, _, cx| this.stop(device.clone(), cx))),
            )
        })
    }

    /// The question before shutting down a device.
    fn question(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let device = self.asking.as_ref()?;
        let p = palette(cx);
        let id = device.id.clone();
        Some(
            strip(p)
                .child(t::device_shut_down_question(&device.name))
                .child(
                    h_flex()
                        .gap_2()
                        .child(
                            Button::new("shut-down-yes")
                                .danger()
                                .small()
                                .label(t::device_shut_down())
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.shut_down(id.clone(), cx);
                                })),
                        )
                        .child(
                            Button::new("shut-down-no")
                                .outline()
                                .small()
                                .label(t::cancel())
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.asking = None;
                                    cx.notify();
                                })),
                        ),
                )
                .into_any_element(),
        )
    }

    fn rows(&self, cx: &Context<Self>) -> AnyElement {
        let p = palette(cx);
        let devices = match &self.list {
            List::Loading => return crate::files::note(t::loading(), p).into_any_element(),
            List::Missing(problem) => return missing(problem, cx),
            List::Ready(devices) => devices,
        };
        v_flex()
            .id("devices")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .p_2()
            .gap_1()
            .children(
                devices
                    .iter()
                    .enumerate()
                    .map(|(i, device)| self.row(i, device, cx)),
            )
            .into_any_element()
    }

    fn row(&self, i: usize, device: &Device, cx: &Context<Self>) -> impl IntoElement + use<> {
        let p = palette(cx);
        let power = self.power(device);
        let state = match power {
            Power::Off => t::device_off(),
            Power::Starting => t::device_starting(),
            Power::On => t::device_on(),
            Power::Stopping => t::device_stopping(),
        };
        let tablet = device.name.contains("iPad");
        let (one, other) = (device.clone(), device.clone());
        h_flex()
            .w_full()
            .px_2()
            .py_1p5()
            .gap_2p5()
            .rounded(px(8.))
            .hover(|s| s.bg(p.row_hover))
            .child(
                Icon::new(if tablet {
                    Glyph::Tablet
                } else {
                    Glyph::Smartphone
                })
                .small()
                .text_color(if power == Power::On {
                    p.success_foreground
                } else {
                    p.text_muted
                }),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(div().truncate().text_sm().child(device.name.clone()))
                    .child(
                        div()
                            .truncate()
                            .text_xs()
                            .text_color(p.text_muted)
                            .child(format!("{} · {state}", device.system)),
                    ),
            )
            .when(power == Power::On, |s| {
                s.child(
                    Button::new(("device-stop", i))
                        .ghost()
                        .xsmall()
                        .icon(Icon::new(Glyph::Power))
                        .tooltip(t::device_shut_down())
                        .on_click(cx.listener(move |this, _, _, cx| this.stop(one.clone(), cx))),
                )
                .child(
                    Button::new(("device-show", i))
                        .primary()
                        .small()
                        .label(t::device_show())
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.notice = None;
                            this.open(other.clone(), cx);
                            this.focus.clone().focus(window, cx);
                        })),
                )
            })
            .when(power == Power::Off, |s| {
                let device = device.clone();
                s.child(
                    Button::new(("device-start", i))
                        .outline()
                        .small()
                        .label(t::device_start())
                        .on_click(
                            cx.listener(move |this, _, _, cx| this.start(device.clone(), cx)),
                        ),
                )
            })
    }
}

fn strip(p: &Palette) -> Div {
    v_flex()
        .flex_shrink_0()
        .px_3()
        .py_2()
        .gap_2()
        .border_b_1()
        .border_color(p.border)
        .text_sm()
        .text_color(p.text)
}

/// What to do when there is nothing to list.
fn missing(problem: &Problem, cx: &Context<DevicePanel>) -> AnyElement {
    let p = palette(cx);
    let (title, text) = match problem {
        Problem::NoXcode => (t::xcode_needed(), t::xcode_steps().to_owned()),
        Problem::NoDevices => (t::no_simulators(), t::no_simulators_steps().to_owned()),
        Problem::Failed(error) => (t::xcode_error(), error.clone()),
    };
    v_flex()
        .p_4()
        .gap_3()
        .text_sm()
        .child(
            h_flex()
                .gap_2()
                .font_weight(FontWeight::MEDIUM)
                .child(
                    Icon::new(Glyph::CircleAlert)
                        .small()
                        .text_color(p.warning_foreground),
                )
                .child(title),
        )
        .child(div().text_color(p.text_muted).child(text))
        .child(
            h_flex()
                .flex_wrap()
                .gap_2()
                .when(*problem == Problem::NoXcode, |s| {
                    s.child(
                        Button::new("xcode-get")
                            .primary()
                            .small()
                            .icon(Icon::new(Glyph::ExternalLink))
                            .label(t::xcode_get())
                            .on_click(|_, _, cx| cx.open_url(XCODE)),
                    )
                })
                .child(
                    Button::new("devices-again")
                        .outline()
                        .small()
                        .label(t::check_again())
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.list = List::Loading;
                            this.refresh(cx);
                            cx.notify();
                        })),
                ),
        )
        .into_any_element()
}

fn reason(end: End) -> &'static str {
    match end {
        End::Off | End::NoDevice => t::device_gone(),
        End::NoFrameworks | End::Changed => t::device_changed(),
        End::NoGraphics => t::device_no_graphics(),
        End::Crashed => t::device_crashed(),
    }
}

impl Render for DevicePanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.sight.is_none() {
            self.sight = Some(
                cx.observe_window_visibility(window, |this, visibility, _, cx| {
                    this.sighted(visibility.is_visible(), cx);
                }),
            );
        }
        let p = palette(cx).clone();
        v_flex()
            .size_full()
            .border_l_1()
            .border_color(p.border)
            .bg(p.sidebar)
            .child(self.header(cx))
            .children(self.question(cx))
            .child(
                v_flex()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(match &self.live {
                        Some(live) => self.live_body(live, cx),
                        None => self.rows(cx),
                    })
                    // Over the rest, which must not move under the mouse.
                    .when_some(self.notice.as_ref(), |s, notice| {
                        let color = if notice.error {
                            p.error_foreground
                        } else {
                            p.success_foreground
                        };
                        let text = h_flex()
                            .gap_2()
                            .child(div().flex_1().min_w_0().child(notice.text.clone()))
                            .child(
                                Button::new("device-notice")
                                    .ghost()
                                    .xsmall()
                                    .icon(Icon::new(Glyph::X))
                                    .tooltip(t::close())
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.notice = None;
                                        cx.notify();
                                    })),
                            );
                        s.child(
                            strip(&p)
                                .absolute()
                                .top_0()
                                .left_0()
                                .right_0()
                                .occlude()
                                .bg(p.sidebar)
                                .text_color(color)
                                .child(text),
                        )
                    }),
            )
    }
}

/// The card in the window.
#[derive(Default)]
pub(crate) struct Card {
    devices: Option<Arc<dyn Devices>>,
    open: bool,
    panel: Option<Entity<DevicePanel>>,
}

impl Card {
    pub(crate) fn new(devices: Option<Arc<dyn Devices>>) -> Self {
        Self {
            devices,
            ..Self::default()
        }
    }

    /// This computer can have such devices at all.
    pub(crate) fn offered(&self) -> bool {
        self.devices.is_some()
    }

    pub(crate) fn is_open(&self) -> bool {
        self.open
    }

    /// The files take its place.
    pub(crate) fn close(&mut self) {
        self.open = false;
    }
}

impl Workspace {
    pub(crate) fn toggle_device(&mut self, cx: &mut Context<Self>) {
        let open = !self.device.open;
        if open && self.files_open {
            self.files_in_front();
            self.toggle_files(cx);
        }
        self.device.open = open;
        cx.notify();
    }

    /// The panel when it is to be drawn. Also tells a hidden one to rest.
    pub(crate) fn device_panel(&mut self, cx: &mut Context<Self>) -> Option<Entity<DevicePanel>> {
        let shown = self.device.open && !self.settings_open;
        if shown && self.device.panel.is_none() {
            let devices = self.device.devices.clone()?;
            self.device.panel = Some(cx.new(|cx| DevicePanel::new(devices, cx)));
        }
        let panel = self.device.panel.clone()?;
        panel.update(cx, |panel, cx| panel.set_visible(shown, cx));
        shown.then_some(panel)
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests;
