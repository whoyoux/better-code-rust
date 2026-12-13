//! DSK-03d: the application update in the sidebar and in Settings →
//! Updates (§6.14). One state for both, from `bc_engine::Updates`.
//!
//! A downloaded, verified update installs when the application quits,
//! unless an agent is still working or waiting for a permission. "Restart
//! now" waits for the same reasons and never ends a turn for the user.
use super::*;
use crate::theme::{Palette, palette};
use bc_engine::updates::{Activity, ApplyOutcome, DeferReason};
use bc_engine::{UpdateMode, UpdatePhase, UpdateState, Updates};
use gpui_kit::component::{
    Disableable as _, Icon, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex, v_flex,
};
use gpui_kit::{assets::IconName as Glyph, prelude::FluentBuilder as _};
use std::{
    sync::Arc,
    time::{Duration, SystemTime},
};

/// Stores the chosen mode, e.g. in `settings.json`.
pub type SaveMode = Arc<dyn Fn(UpdateMode) -> Result<(), String> + Send + Sync>;

/// What the application passes to the window.
pub struct AppUpdates {
    pub updates: Updates,
    /// The running version, e.g. `0.2.1`.
    pub version: &'static str,
    /// `None` keeps a changed mode for this session only.
    pub save_mode: Option<SaveMode>,
}

pub(crate) struct UpdatesUi {
    updates: Updates,
    version: &'static str,
    save_mode: Option<SaveMode>,
    /// "Restart now" is waiting for these reasons to clear.
    restart: Option<Vec<DeferReason>>,
    /// The user chose "On exit": the sidebar only says so.
    at_exit: bool,
    /// The last error of saving the mode or of the installer.
    notice: Option<String>,
    _watch: Task<()>,
    _restart_wait: Option<Task<()>>,
    _quit: Subscription,
}

const MODES: [(UpdateMode, &str, &str); 3] = [
    (
        UpdateMode::Automatic,
        "Automatycznie",
        "Sprawdza co godzinę, pobiera w tle i instaluje przy wyjściu.",
    ),
    (
        UpdateMode::NotifyOnly,
        "Tylko powiadamiaj",
        "Sprawdza co godzinę i czeka, aż pobierzesz nową wersję.",
    ),
    (
        UpdateMode::Manual,
        "Ręcznie",
        "Sprawdza tylko po kliknięciu „Sprawdź teraz”.",
    ),
];

impl UpdatesUi {
    pub(crate) fn new(setup: AppUpdates, cx: &mut Context<Workspace>) -> Self {
        #[cfg(feature = "visual-test")]
        let setup = preview(setup);
        let mut watcher = setup.updates.subscribe();
        let watch = cx.spawn(async move |this, cx| {
            while watcher.changed().await.is_ok() {
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
            }
        });
        // Quitting is the moment §6.14 installs a ready update. Closing
        // the last window releases the workspace before the app quits,
        // so that path hands the update over on release; a second call
        // after `Started` does nothing.
        let quit = cx.on_app_quit(|this: &mut Workspace, _| {
            this.install_on_quit();
            async {}
        });
        cx.on_release(|this: &mut Workspace, _| this.install_on_quit())
            .detach();
        #[cfg_attr(not(feature = "visual-test"), allow(unused_mut))]
        let mut ui = Self {
            updates: setup.updates,
            version: setup.version,
            save_mode: setup.save_mode,
            restart: None,
            at_exit: false,
            notice: None,
            _watch: watch,
            _restart_wait: None,
            _quit: quit,
        };
        // BC_UI_UPDATE=waiting: "Restart now" waits for a turn.
        #[cfg(feature = "visual-test")]
        if std::env::var("BC_UI_UPDATE").as_deref() == Ok("waiting") {
            ui.restart = Some(ui.updates.state().deferred);
        }
        ui
    }

    fn state(&self) -> UpdateState {
        self.updates.state()
    }
}

fn percent(received: u64, size: u64) -> u64 {
    (received.saturating_mul(100))
        .checked_div(size)
        .unwrap_or(0)
        .min(100)
}

fn ago(at: SystemTime) -> String {
    let minutes = SystemTime::now()
        .duration_since(at)
        .unwrap_or_default()
        .as_secs()
        / 60;
    match minutes {
        0 => "przed chwilą".into(),
        1..60 => format!("{minutes} min temu"),
        60..1440 => format!("{} godz. temu", minutes / 60),
        _ => format!("{} dni temu", minutes / 1440),
    }
}

fn retry_label(retry_in: Option<Duration>) -> String {
    match retry_in {
        Some(wait) if wait.as_secs() < 120 => " Ponowna próba za chwilę.".into(),
        Some(wait) => format!(" Ponowna próba za {} min.", wait.as_secs().div_ceil(60)),
        None => String::new(),
    }
}

/// One line about the phase, for Settings.
fn describe(state: &UpdateState, can_install: bool) -> String {
    match &state.phase {
        UpdatePhase::Disabled(reason) => reason.to_string(),
        UpdatePhase::Idle if state.last_checked.is_some() => "Masz najnowszą wersję.".into(),
        UpdatePhase::Idle => "Jeszcze nie sprawdzono.".into(),
        UpdatePhase::Checking => "Sprawdzanie…".into(),
        UpdatePhase::Available(update) => format!("Dostępna wersja {}.", update.version),
        UpdatePhase::Downloading { update, received } => format!(
            "Pobieranie wersji {}: {}%.",
            update.version,
            percent(*received, update.size)
        ),
        UpdatePhase::Verifying(update) => format!("Sprawdzanie podpisu wersji {}…", update.version),
        UpdatePhase::Ready(ready) if can_install => format!(
            "Wersja {} gotowa. Zainstaluje się przy wyjściu.",
            ready.summary.version
        ),
        UpdatePhase::Ready(ready) => format!(
            "Wersja {} pobrana i sprawdzona. Ta instalacja nie aktualizuje się sama: \
             zainstaluj paczkę z {}.",
            ready.summary.version,
            ready.package.display()
        ),
        UpdatePhase::Applying { update, restart } => format!(
            "Wersja {} instaluje się po zamknięciu{}.",
            update.summary.version,
            if *restart { " i uruchomi ponownie" } else { "" }
        ),
        UpdatePhase::Failed { error, retry_in } => {
            let mut text = error.to_string();
            if !text.ends_with('.') {
                text.push('.');
            }
            text + &retry_label(*retry_in)
        }
    }
}

impl Workspace {
    /// What would defer an installation now, in every chat of this window.
    pub(crate) fn update_activity(&self) -> Activity {
        let chats = self.chats.iter().chain(self.preview.as_ref());
        let mut activity = Activity::default();
        for chat in chats {
            activity.active_turns += usize::from(chat.busy());
            activity.pending_approvals += chat
                .turns
                .iter()
                .flat_map(|turn| &turn.permissions)
                .filter(|asked| asked.live.is_some() && !asked.done)
                .count();
        }
        activity
    }

    fn install_on_quit(&mut self) {
        // A deferred or impossible installation waits for the next exit.
        let _ = self.updates.updates.apply(self.update_activity(), false);
    }

    fn restart_now(&mut self, cx: &mut Context<Self>) {
        self.updates.notice = None;
        match self.updates.updates.apply(self.update_activity(), true) {
            ApplyOutcome::Started => cx.quit(),
            ApplyOutcome::Deferred(reasons) => {
                let waiting = self.updates.restart.is_some();
                self.updates.restart = Some(reasons);
                if !waiting {
                    self.updates._restart_wait = Some(cx.spawn(async move |this, cx| {
                        loop {
                            cx.background_executor().timer(Duration::from_secs(1)).await;
                            let waiting = this.update(cx, |this, cx| {
                                if this.updates.restart.is_none() {
                                    return false;
                                }
                                this.restart_now(cx);
                                this.updates.restart.is_some()
                            });
                            if !waiting.unwrap_or(false) {
                                break;
                            }
                        }
                    }));
                }
            }
            ApplyOutcome::Failed(error) => {
                self.updates.restart = None;
                self.updates.notice = Some(error.to_string());
            }
            ApplyOutcome::NoInstaller | ApplyOutcome::NothingReady => self.updates.restart = None,
        }
        cx.notify();
    }

    fn cancel_restart(&mut self, cx: &mut Context<Self>) {
        self.updates.restart = None;
        self.updates._restart_wait = None;
        cx.notify();
    }

    fn set_update_mode(&mut self, mode: UpdateMode, cx: &mut Context<Self>) {
        self.updates.updates.set_mode(mode);
        self.updates.notice = self
            .updates
            .save_mode
            .as_ref()
            .and_then(|save| save(mode).err())
            .map(|error| format!("Nie udało się zapisać trybu: {error}"));
        cx.notify();
    }

    fn open_update_settings(&mut self, cx: &mut Context<Self>) {
        self.settings.page = settings::Page::Updates;
        self.open_settings(None, cx);
    }

    /// The sidebar card while an update downloads or waits. `None` when
    /// there is nothing to say. The sidebar in view.rs shows it above the
    /// Sidebar card above the settings row.
    pub(crate) fn update_pill(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let p = palette(cx).clone();
        let ui = &self.updates;
        let state = ui.state();
        let can_install = ui.updates.can_install();
        let (icon, title, detail) = match &state.phase {
            UpdatePhase::Available(update) => (
                Glyph::Download,
                format!("Dostępna wersja {}", update.version),
                None,
            ),
            UpdatePhase::Downloading { update, received } => (
                Glyph::LoaderCircle,
                format!("Pobieranie {}", update.version),
                Some(format!("{}%", percent(*received, update.size))),
            ),
            UpdatePhase::Verifying(update) => (
                Glyph::LoaderCircle,
                format!("Sprawdzanie {}", update.version),
                None,
            ),
            UpdatePhase::Ready(ready) if ui.at_exit || !can_install => (
                Glyph::CircleCheck,
                format!("Wersja {} gotowa", ready.summary.version),
                Some(if can_install {
                    "Przy wyjściu".into()
                } else {
                    "Pobrana".into()
                }),
            ),
            UpdatePhase::Ready(ready) => (
                Glyph::CircleCheck,
                format!("Wersja {} gotowa", ready.summary.version),
                None,
            ),
            UpdatePhase::Applying { update, .. } => (
                Glyph::LoaderCircle,
                format!("Instalowanie {}", update.summary.version),
                None,
            ),
            _ => return None,
        };
        let actions = matches!(state.phase, UpdatePhase::Ready(_)) && can_install && !ui.at_exit;
        let header = h_flex()
            .id("update-pill")
            .gap_1p5()
            .cursor_pointer()
            .text_xs()
            .child(Icon::new(icon).xsmall().text_color(p.accent))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(p.text)
                    .child(title),
            )
            .children(detail.map(|d| div().text_color(p.secondary_label).child(d)))
            .on_click(cx.listener(|this, _, _, cx| this.open_update_settings(cx)));
        Some(
            v_flex()
                .mb_1()
                .gap_1p5()
                .p_2()
                .rounded(px(8.))
                .border_1()
                .border_color(p.border)
                .bg(p.card)
                .child(header)
                .when(actions, |s| s.child(self.restart_actions(true, &p, cx)))
                .into_any_element(),
        )
    }

    /// "Restart now" and "On exit", or the reasons a restart waits for.
    /// `compact` for the sidebar card, larger in Settings.
    fn restart_actions(&self, compact: bool, p: &Palette, cx: &Context<Self>) -> AnyElement {
        let id = |name: &'static str| ElementId::Name(format!("{name}-{compact}").into());
        let size = |button: Button| {
            if compact {
                button.xsmall()
            } else {
                button.small()
            }
        };
        if let Some(reasons) = &self.updates.restart {
            return v_flex()
                .gap_1()
                .text_xs()
                .child(
                    h_flex()
                        .gap_1p5()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.warning_foreground)
                        .child(Icon::new(Glyph::CircleAlert).xsmall())
                        .child("Uruchomię ponownie, gdy agent skończy."),
                )
                .children(
                    reasons
                        .iter()
                        .map(|r| div().text_color(p.text_muted).child(r.to_string())),
                )
                .child(
                    h_flex().child(
                        size(Button::new(id("update-cancel-restart")))
                            .ghost()
                            .label("Anuluj ponowne uruchomienie")
                            .on_click(cx.listener(|this, _, _, cx| this.cancel_restart(cx))),
                    ),
                )
                .into_any_element();
        }
        h_flex()
            .gap_1()
            .flex_wrap()
            .child(
                size(Button::new(id("update-restart")))
                    .primary()
                    .label("Uruchom ponownie teraz")
                    .on_click(cx.listener(|this, _, _, cx| this.restart_now(cx))),
            )
            .when(!self.updates.at_exit, |s| {
                s.child(
                    size(Button::new(id("update-at-exit")))
                        .ghost()
                        .label("Przy wyjściu")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.updates.at_exit = true;
                            cx.notify();
                        })),
                )
            })
            .into_any_element()
    }

    /// Settings → Updates.
    pub(crate) fn updates_page(&self, p: &Palette, cx: &Context<Self>) -> AnyElement {
        let ui = &self.updates;
        let state = ui.state();
        let can_install = ui.updates.can_install();
        let disabled = matches!(state.phase, UpdatePhase::Disabled(_));
        let busy = matches!(
            state.phase,
            UpdatePhase::Checking
                | UpdatePhase::Downloading { .. }
                | UpdatePhase::Verifying(_)
                | UpdatePhase::Applying { .. }
                | UpdatePhase::Ready(_)
        );
        let row = |label: &'static str, value: String| {
            h_flex()
                .gap_3()
                .text_sm()
                .child(div().w(px(160.)).text_color(p.text_muted).child(label))
                .child(div().flex_1().min_w_0().text_color(p.text).child(value))
        };
        let summary = match &state.phase {
            UpdatePhase::Available(update) => Some(update.clone()),
            UpdatePhase::Ready(ready) => Some(ready.summary.clone()),
            UpdatePhase::Applying { update, .. } => Some(update.summary.clone()),
            _ => None,
        };
        let status = v_flex()
            .w_full()
            .gap_2p5()
            .p_4()
            .rounded(px(12.))
            .border_1()
            .border_color(p.border)
            .bg(p.card)
            .child(row("Zainstalowana wersja", ui.version.to_owned()))
            .child(row(
                "Ostatnie sprawdzenie",
                state.last_checked.map_or_else(|| "jeszcze nie".into(), ago),
            ))
            .child(row("Stan", describe(&state, can_install)))
            .when(!state.deferred.is_empty() && ui.restart.is_none(), |s| {
                s.child(row(
                    "Czeka na",
                    state
                        .deferred
                        .iter()
                        .map(ToString::to_string)
                        .collect::<Vec<_>>()
                        .join(" "),
                ))
            })
            .child(
                h_flex()
                    .gap_2()
                    .pt_1()
                    .child(
                        Button::new("update-check")
                            .small()
                            .outline()
                            .icon(Icon::new(Glyph::RefreshCw))
                            .label("Sprawdź teraz")
                            .loading(matches!(state.phase, UpdatePhase::Checking))
                            .disabled(disabled || busy)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.updates.notice = None;
                                this.updates.updates.check_now();
                                cx.notify();
                            })),
                    )
                    .when(matches!(state.phase, UpdatePhase::Available(_)), |s| {
                        s.child(
                            Button::new("update-download")
                                .small()
                                .primary()
                                .icon(Icon::new(Glyph::Download))
                                .label("Pobierz")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.updates.updates.download();
                                    cx.notify();
                                })),
                        )
                    }),
            )
            .when(
                matches!(state.phase, UpdatePhase::Ready(_)) && can_install,
                |s| s.child(self.restart_actions(false, p, cx)),
            )
            .children(
                ui.notice
                    .clone()
                    .map(|notice| div().text_xs().text_color(p.error_foreground).child(notice)),
            );
        let current = state.mode;
        let modes = h_flex().gap_1().children(MODES.into_iter().enumerate().map(
            |(i, (mode, label, _))| {
                let selected = mode == current;
                Button::new(("update-mode", i))
                    .small()
                    .label(label)
                    .when(selected, |b| b.primary())
                    .when(!selected, |b| b.ghost())
                    .disabled(disabled)
                    .on_click(cx.listener(move |this, _, _, cx| this.set_update_mode(mode, cx)))
            },
        ));
        let explanation = MODES
            .iter()
            .find(|(mode, ..)| *mode == current)
            .map_or("", |(_, _, text)| *text);
        v_flex()
            .w_full()
            .gap_4()
            .child(
                v_flex()
                    .gap_1()
                    .child(
                        div()
                            .text_size(px(20.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Aktualizacje"),
                    )
                    .child(div().text_sm().text_color(p.text_muted).child(
                        "Nowe wersje z GitHub Releases. Każda paczka ma podpis sprawdzany \
                         przed instalacją. Instalacja odbywa się po zamknięciu aplikacji, \
                         gdy żaden agent nie pracuje.",
                    )),
            )
            .child(status)
            .child(
                v_flex()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.secondary_label)
                            .child("Tryb"),
                    )
                    .child(modes)
                    .child(div().text_xs().text_color(p.text_muted).child(explanation)),
            )
            .children(
                summary
                    .filter(|s| !s.notes.trim().is_empty())
                    .map(|update| {
                        // Plain text from the release body, never markup.
                        v_flex()
                            .gap_2()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.secondary_label)
                                    .child(format!("Co nowego w {}", update.version)),
                            )
                            .child(
                                div()
                                    .w_full()
                                    .p_3()
                                    .rounded(px(10.))
                                    .border_1()
                                    .border_color(p.border)
                                    .text_sm()
                                    .text_color(p.text)
                                    .whitespace_normal()
                                    .child(update.notes),
                            )
                    }),
            )
            .into_any_element()
    }
}

/// `BC_UI_UPDATE=downloading|ready|waiting|available|disabled|failed` shows a
/// fixed state without any network access. The installer always refuses.
#[cfg(feature = "visual-test")]
fn preview(setup: AppUpdates) -> AppUpdates {
    use bc_engine::{DisabledReason, ReadyUpdate, UpdateError, UpdateSummary};
    struct Refuse;
    impl bc_engine::updates::UpdateInstaller for Refuse {
        fn apply(&self, _: &ReadyUpdate, _: bool) -> Result<(), bc_engine::UpdateError> {
            Err(UpdateError::Verification("podgląd".into()))
        }
    }
    let Ok(kind) = std::env::var("BC_UI_UPDATE") else {
        return setup;
    };
    let summary = UpdateSummary {
        version: "0.2.2".into(),
        tag: "v0.2.2".into(),
        size: 24 * 1024 * 1024,
        notes: "Aktualizacje instalują się po zamknięciu aplikacji.\nPoprawki w panelu plików."
            .into(),
    };
    let ready = ReadyUpdate {
        summary: summary.clone(),
        package: std::path::PathBuf::from(
            r"C:\Users\Ty\AppData\Local\BetterCode\data\updates\v0.2.2\better-code-0.2.2-x86_64-pc-windows-msvc-full.nupkg",
        ),
    };
    let phase = match kind.as_str() {
        "downloading" => UpdatePhase::Downloading {
            update: summary,
            received: 11 * 1024 * 1024,
        },
        "ready" | "waiting" => UpdatePhase::Ready(ready),
        "available" => UpdatePhase::Available(summary),
        "failed" => UpdatePhase::Failed {
            error: UpdateError::Network("brak połączenia z serwerem".into()),
            retry_in: Some(Duration::from_secs(8 * 60)),
        },
        _ => UpdatePhase::Disabled(DisabledReason::NoTrustedKey),
    };
    let deferred = if kind == "waiting" {
        vec![
            DeferReason::ActiveTurns(1),
            DeferReason::PendingApprovals(1),
        ]
    } else {
        Vec::new()
    };
    let updates = Updates::fixed(UpdateState {
        phase,
        mode: if kind == "available" {
            UpdateMode::NotifyOnly
        } else {
            UpdateMode::Automatic
        },
        last_checked: (kind != "disabled").then(|| SystemTime::now() - Duration::from_secs(5 * 60)),
        deferred,
    })
    .with_installer(Arc::new(Refuse));
    AppUpdates {
        updates,
        version: setup.version,
        save_mode: None,
    }
}

#[cfg(test)]
mod tests {
    use super::{UpdateMode, UpdatePhase, UpdateState, describe, percent};
    use bc_engine::{DisabledReason, ReadyUpdate, UpdateError, UpdateSummary};
    use std::time::Duration;

    fn state(phase: UpdatePhase) -> UpdateState {
        UpdateState {
            phase,
            mode: UpdateMode::Automatic,
            last_checked: None,
            deferred: Vec::new(),
        }
    }

    #[test]
    fn every_phase_has_a_polish_description() {
        let summary = UpdateSummary {
            version: "0.3.0".into(),
            tag: "v0.3.0".into(),
            size: 200,
            notes: String::new(),
        };
        let ready = ReadyUpdate {
            summary: summary.clone(),
            package: "p.nupkg".into(),
        };
        let downloading = UpdatePhase::Downloading {
            update: summary.clone(),
            received: 50,
        };
        assert_eq!(
            describe(&state(downloading), true),
            "Pobieranie wersji 0.3.0: 25%."
        );
        assert!(describe(&state(UpdatePhase::Ready(ready.clone())), true).contains("przy wyjściu"));
        assert!(describe(&state(UpdatePhase::Ready(ready.clone())), false).contains("p.nupkg"));
        assert!(
            describe(
                &state(UpdatePhase::Applying {
                    update: ready,
                    restart: true
                }),
                true
            )
            .contains("uruchomi ponownie")
        );
        let failed = UpdatePhase::Failed {
            error: UpdateError::Network("offline".into()),
            retry_in: Some(Duration::from_secs(600)),
        };
        assert!(describe(&state(failed), true).ends_with("za 10 min."));
        assert_eq!(
            describe(
                &state(UpdatePhase::Disabled(DisabledReason::DevelopmentBuild)),
                true
            ),
            DisabledReason::DevelopmentBuild.to_string()
        );
        assert_eq!(percent(5, 0), 0);
        assert_eq!(percent(300, 200), 100);
    }
}
