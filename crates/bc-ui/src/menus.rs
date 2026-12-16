//! The macOS menu bar and its shortcuts (DSK-06). Other systems have no
//! application menu; their window shortcuts come from the window manager.
use super::{
    FindInChat, Jump, NewChat, OpenFolder, OpenSettings, PinChat, RenameChat, SaveFile,
    ToggleTerminal, unsaved::leave_window,
};
use bc_i18n::ui as t;
use gpui_kit::component::input::{Copy, Cut, Paste, Redo, SelectAll, Undo};
use gpui_kit::*;

actions!(
    better_code,
    [Quit, Hide, HideOthers, ShowAll, Minimize, Zoom, CloseWindow]
);

/// Runs `act` on the focused window once the current dispatch has released it.
fn on_window(cx: &mut App, act: fn(&mut Window)) {
    cx.defer(move |cx| {
        if let Some(window) = cx.active_window() {
            let _ = window.update(cx, |_, window, _| act(window));
        }
    });
}

pub(super) fn install(cx: &mut App) {
    cx.on_action(|_: &Quit, cx| leave_window(cx, |_, cx| cx.quit()));
    cx.on_action(|_: &Hide, cx| cx.hide());
    cx.on_action(|_: &HideOthers, cx| cx.hide_other_apps());
    cx.on_action(|_: &ShowAll, cx| cx.unhide_other_apps());
    cx.on_action(|_: &Minimize, cx| on_window(cx, |w| w.minimize_window()));
    cx.on_action(|_: &Zoom, cx| on_window(cx, |w| w.zoom_window()));
    // The only window: closing it quits, like the red button.
    cx.on_action(|_: &CloseWindow, cx| leave_window(cx, |window, _| window.remove_window()));
    cx.bind_keys([
        KeyBinding::new("cmd-q", Quit, None),
        KeyBinding::new("cmd-h", Hide, None),
        KeyBinding::new("alt-cmd-h", HideOthers, None),
        KeyBinding::new("cmd-m", Minimize, None),
        KeyBinding::new("cmd-w", CloseWindow, None),
    ]);
    show(cx);
}

/// Builds the menu bar in the current language.
pub(super) fn show(cx: &mut App) {
    cx.set_menus(menus());
}

fn menu(name: &'static str, items: Vec<MenuItem>) -> Menu {
    Menu::new(name).items(items)
}

fn menus() -> [Menu; 4] {
    [
        menu(
            "Better Code",
            vec![
                MenuItem::action(t::menu_settings(), OpenSettings),
                MenuItem::separator(),
                MenuItem::action(t::menu_hide(), Hide),
                MenuItem::action(t::menu_hide_others(), HideOthers),
                MenuItem::action(t::menu_show_all(), ShowAll),
                MenuItem::separator(),
                MenuItem::action(t::menu_quit(), Quit),
            ],
        ),
        menu(
            t::menu_file(),
            vec![
                MenuItem::action(t::menu_new_chat(), NewChat),
                MenuItem::action(t::menu_open_folder(), OpenFolder),
                MenuItem::separator(),
                MenuItem::action(t::menu_rename_chat(), RenameChat),
                MenuItem::action(t::menu_pin_chat(), PinChat),
                MenuItem::separator(),
                MenuItem::action(t::menu_save(), SaveFile),
                MenuItem::action(t::menu_close_window(), CloseWindow),
            ],
        ),
        // The system actions also serve native panels, e.g. "Open folder".
        menu(
            t::menu_edit(),
            vec![
                MenuItem::os_action(t::menu_undo(), Undo, OsAction::Undo),
                MenuItem::os_action(t::menu_redo(), Redo, OsAction::Redo),
                MenuItem::separator(),
                MenuItem::os_action(t::menu_cut(), Cut, OsAction::Cut),
                MenuItem::os_action(t::menu_copy(), Copy, OsAction::Copy),
                MenuItem::os_action(t::menu_paste(), Paste, OsAction::Paste),
                MenuItem::os_action(t::menu_select_all(), SelectAll, OsAction::SelectAll),
                MenuItem::separator(),
                MenuItem::action(t::menu_jump(), Jump),
                MenuItem::action(t::menu_find(), FindInChat),
            ],
        ),
        menu(
            t::menu_window(),
            vec![
                MenuItem::action(t::menu_terminal(), ToggleTerminal),
                MenuItem::separator(),
                MenuItem::action(t::menu_minimize(), Minimize),
                MenuItem::action(t::menu_zoom(), Zoom),
            ],
        ),
    ]
}
