//! `BC_UI_DESKTOP`, see `visual.rs`.
use super::*;
use std::sync::{Arc, Mutex};

/// Never touches the desktop; keeps what was asked of it.
#[derive(Default)]
struct Fake {
    exists: bool,
    calls: Mutex<Vec<&'static str>>,
}

impl Fake {
    fn call(&self, call: &'static str) {
        self.calls.lock().unwrap_or_else(|e| fail(e)).push(call);
    }
}

impl DesktopShortcut for Fake {
    fn exists(&self) -> bool {
        self.exists
    }

    fn set(&self, wanted: bool) -> Result<(), String> {
        self.call(if wanted { "add" } else { "remove" });
        Err(bc_i18n::platform::no_start_menu_shortcut().into())
    }

    fn answered(&self) -> Result<(), String> {
        self.call("answered");
        Ok(())
    }
}

pub(super) fn offer(mode: &str, view: &Entity<Workspace>, window: &mut Window, cx: &mut App) {
    view.update(cx, |workspace, cx| {
        workspace.settings.desktop.shortcut = Some(Arc::new(Fake {
            exists: mode == "on",
            ..Fake::default()
        }));
        match mode {
            "ask" => workspace.ask_desktop_shortcut(window, cx),
            "fail" => workspace.set_desktop_shortcut(true, cx),
            _ => {}
        }
    });
}

pub(super) fn keys(
    view: Entity<Workspace>,
    output: std::ffi::OsString,
    window: &mut Window,
    cx: &mut App,
) {
    let fake = Arc::new(Fake::default());
    view.update(cx, |workspace, _| {
        workspace.settings.desktop.shortcut = Some(fake.clone());
    });
    window
        .spawn(cx, async move |cx| {
            let wait = async |cx: &mut AsyncWindowContext| {
                let time = Duration::from_millis(500);
                cx.background_executor().timer(time).await;
            };
            for (keys, expected) in [
                (&["enter"][..], &["answered", "add"][..]),
                (&["tab", "enter"], &["answered"]),
                (&["escape"], &["answered"]),
            ] {
                wait(cx).await;
                let _ = cx.update(|window, cx| {
                    view.update(cx, |this, cx| this.ask_desktop_shortcut(window, cx));
                });
                for name in keys {
                    wait(cx).await;
                    let _ = cx.update(|window, cx| {
                        let key = Keystroke::parse(name).unwrap_or_else(|e| fail(e));
                        window.dispatch_keystroke(key, cx);
                    });
                }
                wait(cx).await;
                let mut calls = fake.calls.lock().unwrap_or_else(|e| fail(e));
                eprintln!("desktop: {keys:?} gives {calls:?}");
                if calls.as_slice() != expected {
                    fail(format_args!("expected {expected:?}"));
                }
                calls.clear();
            }
            let _ = cx.update(|window, cx| save_frame(output, window, cx));
        })
        .detach();
}
