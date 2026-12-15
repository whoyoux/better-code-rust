//! The message after a version that failed its trial start (DSK-03m). Started
//! from the desktop, nobody sees the error on standard error. GPUI draws it,
//! because Linux has no message box that is always installed.
use super::*;
use crate::theme::palette;
use bc_i18n::ui as t;
use gpui_kit::{
    assets::IconName as Glyph,
    component::{
        Icon, Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex, v_flex,
    },
};

actions!(better_code, [Dismiss]);

/// Why the new version cannot run, and what starting it again will do.
pub struct StartupFailure {
    pub message: String,
    /// The technical error, for a bug report.
    pub detail: String,
}

/// The process has nothing else to do: a trial must not go on.
fn exit() -> ! {
    std::process::exit(1)
}

/// Show `failure` instead of the application. Returns only by exiting, after
/// the user closed the message. Release the database before calling it, so
/// that the user can start the application again at once.
pub fn show_failure(failure: StartupFailure) -> ! {
    gpui_kit::application()
        .with_assets(assets::Assets)
        .run(move |cx| {
            gpui_kit::init(cx);
            theme::install(&bc_theme::ThemeStore::new(), cx);
            theme::follow(ColorMode::System, cx.window_appearance(), cx);
            open(failure, cx);
        });
    exit()
}

/// The same message from a running application, whose window must be gone.
pub(super) fn open(failure: StartupFailure, cx: &mut App) {
    eprintln!("{} {}", failure.message, failure.detail);
    cx.bind_keys(
        ["enter", "escape", "cmd-w", "cmd-q"].map(|key| KeyBinding::new(key, Dismiss, None)),
    );
    cx.on_action(|_: &Dismiss, _| exit());
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(480.), px(210.)),
            cx,
        ))),
        is_resizable: false,
        #[cfg(target_os = "linux")]
        icon: Some(window_icon()),
        ..TitleBar::window_options()
    };
    let opening = gpui_kit::open_window(options, cx, |window, cx| {
        window.set_window_title(t::startup_error_title());
        window.on_window_should_close(cx, |_, _| exit());
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        cx.new(|_| Message { failure, focus })
    });
    cx.spawn(async move |_| {
        if opening.await.is_err() {
            exit();
        }
    })
    .detach();
    cx.activate(true);
}

struct Message {
    failure: StartupFailure,
    focus: FocusHandle,
}

impl Render for Message {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        v_flex()
            .track_focus(&self.focus)
            .size_full()
            .bg(p.canvas)
            .text_color(p.text)
            .child(
                TitleBar::new().child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.text_muted)
                        .child("Better Code"),
                ),
            )
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .items_start()
                    .gap_3()
                    .p_5()
                    .child(
                        Icon::new(Glyph::TriangleAlert)
                            .large()
                            .text_color(p.warning_foreground),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_2()
                            .child(div().text_sm().child(self.failure.message.clone()))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(p.text_muted)
                                    .line_clamp(4)
                                    .child(self.failure.detail.clone()),
                            ),
                    ),
            )
            .child(
                h_flex().justify_end().px_5().pb_5().child(
                    Button::new("dismiss")
                        .primary()
                        .small()
                        .label(t::close())
                        .on_click(|_, _, _| exit()),
                ),
            )
    }
}
