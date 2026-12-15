//! The macOS menu bar and its shortcuts (DSK-06). Other systems have no
//! application menu; their window shortcuts come from the window manager.
use super::{NewChat, OpenFolder, OpenSettings};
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
    cx.on_action(|_: &Quit, cx| cx.quit());
    cx.on_action(|_: &Hide, cx| cx.hide());
    cx.on_action(|_: &HideOthers, cx| cx.hide_other_apps());
    cx.on_action(|_: &ShowAll, cx| cx.unhide_other_apps());
    cx.on_action(|_: &Minimize, cx| on_window(cx, |w| w.minimize_window()));
    cx.on_action(|_: &Zoom, cx| on_window(cx, |w| w.zoom_window()));
    // The only window: closing it quits, like the red button.
    cx.on_action(|_: &CloseWindow, cx| on_window(cx, Window::remove_window));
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
                MenuItem::action("Ustawienia…", OpenSettings),
                MenuItem::separator(),
                MenuItem::action("Ukryj Better Code", Hide),
                MenuItem::action("Ukryj pozostałe", HideOthers),
                MenuItem::action("Pokaż wszystkie", ShowAll),
                MenuItem::separator(),
                MenuItem::action("Zakończ Better Code", Quit),
            ],
        ),
        menu(
            "Plik",
            vec![
                MenuItem::action("Nowa rozmowa", NewChat),
                MenuItem::action("Otwórz folder…", OpenFolder),
                MenuItem::separator(),
                MenuItem::action("Zamknij okno", CloseWindow),
            ],
        ),
        // The system actions also serve native panels, e.g. "Open folder".
        menu(
            "Edycja",
            vec![
                MenuItem::os_action("Cofnij", Undo, OsAction::Undo),
                MenuItem::os_action("Przywróć", Redo, OsAction::Redo),
                MenuItem::separator(),
                MenuItem::os_action("Wytnij", Cut, OsAction::Cut),
                MenuItem::os_action("Kopiuj", Copy, OsAction::Copy),
                MenuItem::os_action("Wklej", Paste, OsAction::Paste),
                MenuItem::os_action("Zaznacz wszystko", SelectAll, OsAction::SelectAll),
            ],
        ),
        menu(
            "Okno",
            vec![
                MenuItem::action("Minimalizuj", Minimize),
                MenuItem::action("Powiększ", Zoom),
            ],
        ),
    ]
}
