//! Settings (SET-04) and its Providers page (PRV-01), after T3 Code's
//! `ProviderSettingsPanel`: the providers on the left with an enable switch and
//! status line, the selected provider's details on the right. Everything goes
//! through `EngineHandle`; rules: `docs/T3-FUNKCJE-I-ARCHITEKTURA-RUST.md` §6.15.
use super::*;
use crate::identity::{agent_description, agent_label, agent_mark, agent_terms};
use crate::language::{LanguageUi, SaveLanguage};
use crate::theme::{self, Palette, ThemeFiles, palette};
use bc_engine::providers::NODE_MAJOR;
use bc_engine::secrets::{ApiKey, SecretError};
use bc_engine::{
    AuthKind, AuthMethod, InstallEvent, InstallPlan, InstallStage, Installable, LoginOutcome,
    Logout, LogoutOutcome, ProviderState, ProviderStatus,
};
use bc_i18n::ui as t;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::Input,
    switch::Switch,
    v_flex,
};
use gpui_kit::{assets::IconName as Glyph, prelude::FluentBuilder as _};
use std::sync::Arc;

/// Width of the provider list (T3: 17rem).
const LIST: f32 = 272.;
/// Install log lines kept on screen.
const LOG_LINES: usize = 400;
/// The official installers, without a command to type.
const NODE_PAGE: &str = "https://nodejs.org/en/download";

/// A page of Settings. New pages are added here and in [`Workspace::settings_page`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Page {
    /// The language, in `crate::language`.
    General,
    Providers,
    Appearance,
    /// Hints in the editor (PNL-16), in `crate::languages`.
    Code,
    /// Application updates (DSK-03), in `crate::updates`.
    Updates,
}

impl Page {
    pub(crate) const ALL: [Page; 5] = [
        Page::General,
        Page::Providers,
        Page::Appearance,
        Page::Code,
        Page::Updates,
    ];

    fn title(self) -> &'static str {
        match self {
            Page::General => t::general(),
            Page::Providers => t::providers(),
            Page::Appearance => t::appearance(),
            Page::Code => t::code(),
            Page::Updates => t::updates(),
        }
    }
}

/// Settings state. It outlives the open view, so an installation keeps
/// running when the user goes back to a conversation.
pub(crate) struct Settings {
    pub(crate) page: Page,
    pub(crate) setup: Option<usize>,
    pub(crate) setup_done: bool,
    login_after_install: bool,
    details: bool,
    /// Index into the profiles of the selected provider.
    pub(crate) selected: usize,
    /// One per profile, in the same order.
    pub(crate) providers: Vec<Provider>,
    key_input: Entity<InputState>,
    _key_subscription: Subscription,
    log_scroll: ScrollHandle,
    pub(crate) code: crate::languages::CodeUi,
    /// Where the theme choice is saved and reloaded from.
    pub(crate) themes: Option<Arc<dyn ThemeFiles>>,
    pub(crate) language: LanguageUi,
    pub(crate) log_dir: Option<PathBuf>,
    /// Why the log folder did not open.
    pub(crate) log_notice: Option<String>,
    pub(crate) desktop: crate::desktop::DesktopUi,
    /// Problems from the last save or reload.
    pub(crate) theme_problems: Vec<String>,
    /// The theme loaded from VS Code a moment ago.
    pub(crate) theme_loaded: Option<String>,
    /// A running save or reload; clicks on themes wait for it.
    theme_task: Option<Task<()>>,
}

impl Settings {
    pub(crate) fn new(
        count: usize,
        themes: Option<Arc<dyn ThemeFiles>>,
        save_language: Option<SaveLanguage>,
        log_dir: Option<PathBuf>,
        desktop: Option<Arc<dyn crate::DesktopShortcut>>,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> Self {
        let key_input = cx.new(|cx| {
            InputState::new(window, cx)
                .masked(true)
                .placeholder(t::key_placeholder())
        });
        #[cfg(feature = "visual-test")]
        if std::env::var("BC_UI_SETTINGS").as_deref() == Ok("1")
            && std::env::var("BC_UI_STEP").as_deref() == Ok("key")
        {
            key_input.update(cx, |input, cx| {
                input.set_value("fake-visual-key", window, cx)
            });
        }
        let subscription = cx.observe(&key_input, |_, _, cx| cx.notify());
        // BC_UI_PAGE=updates opens Settings → Updates (with BC_UI_UPDATE),
        // BC_UI_PAGE=code the language servers.
        #[cfg(feature = "visual-test")]
        let page = match std::env::var("BC_UI_PAGE").as_deref() {
            Ok("updates") => Page::Updates,
            Ok("code") => Page::Code,
            _ => Page::Providers,
        };
        #[cfg(not(feature = "visual-test"))]
        let page = Page::Providers;
        Self {
            key_input,
            _key_subscription: subscription,
            page,
            selected: 0,
            setup: None,
            setup_done: false,
            login_after_install: false,
            details: false,
            providers: (0..count).map(|_| Provider::default()).collect(),
            log_scroll: ScrollHandle::new(),
            code: Default::default(),
            themes,
            language: LanguageUi::new(save_language, window, cx),
            log_dir,
            log_notice: None,
            desktop: crate::desktop::DesktopUi {
                shortcut: desktop,
                notice: None,
            },
            theme_problems: Vec::new(),
            theme_loaded: None,
            theme_task: None,
        }
    }

    pub(crate) fn refresh_placeholder(&self, window: &mut Window, cx: &mut App) {
        self.key_input.update(cx, |input, cx| {
            input.set_placeholder(t::key_placeholder(), window, cx)
        });
    }

    pub(crate) fn clear_key(&mut self, window: &mut Window, cx: &mut App) {
        // set_value also discards GPUI's undo history.
        self.key_input
            .update(cx, |input, cx| input.set_value("", window, cx));
        if let Some(provider) = self.providers.get_mut(self.selected)
            && matches!(provider.step, Step::ConfirmDeleteKey)
        {
            provider.step = Step::Idle;
        }
    }
}

#[derive(Default)]
pub(crate) struct Provider {
    /// The last check; `None` until the first one finishes.
    pub(crate) status: Option<ProviderStatus>,
    /// A running check.
    pub(crate) checking: Option<Task<()>>,
    pub(crate) step: Step,
    /// What the running installation does; `None` before its first report.
    pub(crate) stage: Option<InstallStage>,
    /// npm output of the last installation.
    pub(crate) log: Vec<String>,
    pub(crate) note: Option<Note>,
    key_error: Option<SecretError>,
}

/// The one action in progress for a provider. Dropping a task stops waiting
/// for it; dropping `Installing` also stops the download or npm and removes what it left.
#[derive(Default)]
pub(crate) enum Step {
    #[default]
    Idle,
    ConfirmInstall(Box<InstallPlan>),
    Installing(#[allow(dead_code)] Task<()>),
    ConfirmLogin(AuthMethod),
    SigningIn(AuthMethod, #[allow(dead_code)] Task<()>),
    ConfirmLogout,
    SigningOut(#[allow(dead_code)] Task<()>),
    ConfirmDeleteKey,
    UpdatingKey(#[allow(dead_code)] Task<()>),
}

/// The result of the last action, with a command for the user to run or copy.
pub(crate) struct Note {
    pub(crate) text: String,
    pub(crate) command: Option<String>,
    pub(crate) error: bool,
}

impl Note {
    pub(crate) fn info(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            command: None,
            error: false,
        }
    }

    pub(crate) fn error(text: impl Into<String>) -> Self {
        Self {
            error: true,
            ..Self::info(text)
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tone {
    Ready,
    Warning,
    Error,
    Neutral,
    Off,
}

fn tone_color(tone: Tone, p: &Palette) -> Hsla {
    match tone {
        Tone::Ready => p.success,
        Tone::Warning => p.warning,
        Tone::Error => p.error,
        Tone::Neutral => p.text_muted,
        Tone::Off => p.text_muted.opacity(0.5),
    }
}

/// Headline and detail of a status, as in T3's `providerStatus.ts`.
fn summary(status: Option<&ProviderStatus>, supports_key: bool) -> (String, Option<String>, Tone) {
    let Some(status) = status else {
        return (
            t::checking().into(),
            Some(t::checking_detail().into()),
            Tone::Neutral,
        );
    };
    match &status.state {
        ProviderState::Disabled => (
            t::provider_off().into(),
            Some(t::provider_off_detail().into()),
            Tone::Off,
        ),
        ProviderState::NodeMissing {
            found: Some(version),
        } => (
            t::node_too_old(NODE_MAJOR, version),
            Some(t::node_too_old_detail(agent_label(status.profile))),
            Tone::Warning,
        ),
        ProviderState::NodeMissing { found: None } => (
            t::node_missing().into(),
            Some(t::node_missing_detail(agent_label(status.profile))),
            Tone::Warning,
        ),
        ProviderState::NotInstalled => (
            t::not_installed().into(),
            Some(t::not_installed_detail().into()),
            Tone::Warning,
        ),
        ProviderState::NotSignedIn => (
            t::not_signed_in().into(),
            Some(
                if supports_key {
                    t::sign_in_or_key()
                } else {
                    t::sign_in_with_tool()
                }
                .into(),
            ),
            Tone::Warning,
        ),
        ProviderState::NeedsAttention(reason) => (
            t::needs_attention().into(),
            Some(reason.clone()),
            Tone::Warning,
        ),
        ProviderState::Ready if supports_key && status.api_key == Ok(true) => {
            let detail = if status.profile == "Kilo Code" {
                t::key_saved()
            } else {
                t::api_key()
            };
            (t::ready().into(), Some(detail.into()), Tone::Ready)
        }
        ProviderState::Ready => (t::ready().into(), Some(t::signed_in().into()), Tone::Ready),
    }
}

/// "Sprawdzono 5 min temu".
fn checked_ago(at: bc_engine::Millis) -> String {
    let minutes = (bc_engine::store::now() - at).max(0) / 60_000;
    match minutes {
        0 => t::checked_now().into(),
        1..60 => t::checked_minutes(minutes),
        60..1440 => t::checked_hours(&minutes / 60),
        1440..2880 => t::checked_yesterday().into(),
        _ => t::checked_days((minutes / 1440) as u64),
    }
}

// Never run a terminal command without displaying it first. Offer a choice
// when the adapter advertises multiple account types.
fn setup_login(status: &ProviderStatus) -> Option<AuthMethod> {
    if status.state != ProviderState::NotSignedIn {
        return None;
    }
    if status.profile == "Codex" {
        return status
            .auth_methods
            .iter()
            .find(|m| m.id == "chat-gpt" && matches!(m.kind, AuthKind::Agent))
            .cloned();
    }
    let mut methods = status
        .auth_methods
        .iter()
        .filter(|m| matches!(m.kind, AuthKind::Terminal(_)));
    let first = methods.next()?;
    methods.next().is_none().then(|| first.clone())
}

fn installed(status: &ProviderStatus) -> bool {
    !matches!(
        status.state,
        ProviderState::Disabled | ProviderState::NodeMissing { .. } | ProviderState::NotInstalled
    )
}

impl Workspace {
    pub(crate) fn provider_enabled(&self, name: &str) -> bool {
        !self.disabled.contains(name)
    }

    /// Opens Settings → Providers, optionally on one provider, and checks
    /// every provider that is not busy (passive check, off the UI thread).
    pub(crate) fn open_settings(&mut self, select: Option<usize>, cx: &mut Context<Self>) {
        if self.settings.setup.take().is_some() {
            self.settings_open = false;
        }
        self.open_menu = None;
        self.preview = None;
        if let Some(index) = select {
            self.settings.selected = index;
        }
        if !self.settings_open {
            self.settings_open = true;
            for index in 0..self.profiles.len() {
                let provider = &self.settings.providers[index];
                if provider.checking.is_none() && matches!(provider.step, Step::Idle) {
                    self.check_provider(index, false, cx);
                }
            }
        }
        cx.notify();
    }

    pub(crate) fn close_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settings.setup = None;
        self.settings.clear_key(window, cx);
        self.settings_open = false;
        self.input.update(cx, |s, cx| s.focus(window, cx));
        cx.notify();
    }

    /// Back from the Node.js installer: look again without being asked.
    pub(crate) fn check_after_return(&mut self, cx: &mut Context<Self>) {
        // The example statuses of a screenshot stay.
        #[cfg(feature = "visual-test")]
        if std::env::var("BC_UI_SETTINGS").as_deref() == Ok("1") {
            return;
        }
        for index in 0..self.profiles.len() {
            let provider = &self.settings.providers[index];
            let waits = provider
                .status
                .as_ref()
                .is_some_and(|s| matches!(s.state, ProviderState::NodeMissing { .. }));
            let returning = self.settings.setup == Some(index)
                && provider
                    .status
                    .as_ref()
                    .is_some_and(|s| s.state == ProviderState::NotSignedIn);
            if (waits || returning)
                && provider.checking.is_none()
                && matches!(provider.step, Step::Idle)
            {
                self.check_provider(index, false, cx);
                cx.notify();
            }
        }
    }

    pub(crate) fn check_provider(&mut self, index: usize, deep: bool, cx: &mut Context<Self>) {
        self.settings.providers[index].key_error = None;
        let profile = self.profiles[index];
        let request = self.engine.provider_status(profile, deep);
        let task = cx.spawn(async move |this, cx| {
            let result = request.await;
            let _ = this.update(cx, |this, cx| {
                let provider = &mut this.settings.providers[index];
                provider.checking = None;
                let first = provider
                    .status
                    .as_ref()
                    .is_none_or(|s| matches!(s.state, ProviderState::NodeMissing { .. }));
                provider.status = Some(result.unwrap_or_else(|error| {
                    ProviderStatus::new(
                        profile.name,
                        ProviderState::NeedsAttention(t::check_failed(&error)),
                    )
                }));
                if this.settings.setup == Some(index) && matches!(provider.step, Step::Idle) {
                    let status = provider.status.as_ref().unwrap();
                    let login = std::mem::take(&mut this.settings.login_after_install);
                    if login {
                        provider.note = None;
                        if let Some(method) = setup_login(status) {
                            this.ask_login(index, method, cx);
                        }
                    } else if first && status.state == ProviderState::NotInstalled {
                        this.ask_install(index, cx);
                    } else if status.state == ProviderState::Ready {
                        provider.note = None;
                    }
                }
                cx.notify();
            });
        });
        self.settings.providers[index].checking = Some(task);
    }

    fn set_enabled(&mut self, index: usize, enabled: bool, cx: &mut Context<Self>) {
        let name = self.profiles[index].name;
        if self.provider_enabled(name) == enabled {
            return;
        }
        let save = self.engine.set_provider_enabled(name, enabled);
        let provider = &mut self.settings.providers[index];
        provider.note = None;
        provider.step = Step::Idle;
        provider.checking = None;
        if enabled {
            self.disabled.remove(name);
            provider.status = None;
        } else {
            self.disabled.insert(name.to_owned());
            provider.status = Some(ProviderStatus::new(name, ProviderState::Disabled));
            self.release_disabled();
        }
        cx.spawn(async move |this, cx| {
            let result = save.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    // The engine reads the flag from the store, so check after saving.
                    Ok(()) if enabled => this.check_provider(index, false, cx),
                    Ok(()) => {}
                    Err(error) => {
                        if enabled {
                            this.disabled.insert(name.to_owned());
                        } else {
                            this.disabled.remove(name);
                        }
                        this.settings.providers[index].note =
                            Some(Note::error(t::setting_not_saved(&error)));
                        this.check_provider(index, false, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Closes idle sessions of disabled providers and moves chats without
    /// turns to an enabled provider. Conversations with turns stay readable.
    pub(crate) fn release_disabled(&mut self) {
        let fallback = self.default_profile();
        let picks = self.picks_for(fallback);
        let usable = self.provider_enabled(fallback.name);
        if self
            .preview
            .as_ref()
            .is_some_and(|chat| self.disabled.contains(chat.profile.name))
        {
            self.preview = None;
        }
        for chat in &mut self.chats {
            if !self.disabled.contains(chat.profile.name) || chat.busy() {
                continue;
            }
            chat.reset_connection();
            if usable && !chat.started() {
                chat.profile = fallback;
                chat.picks = picks.clone();
                chat.agent_session = None;
            }
        }
    }

    fn ask_install(&mut self, index: usize, cx: &mut Context<Self>) {
        let provider = &mut self.settings.providers[index];
        match self.engine.install_plan(self.profiles[index]) {
            Ok(plan) => {
                provider.note = None;
                provider.step = Step::ConfirmInstall(plan.into());
            }
            Err(error) => provider.note = Some(Note::error(format!("{error:#}"))),
        }
        cx.notify();
    }

    fn install(&mut self, index: usize, cx: &mut Context<Self>) {
        let provider = &mut self.settings.providers[index];
        let Step::ConfirmInstall(plan) = std::mem::take(&mut provider.step) else {
            return;
        };
        let mut installation = self.engine.install(*plan);
        provider.log.clear();
        provider.stage = None;
        provider.note = None;
        let task = cx.spawn(async move |this, cx| {
            while let Some(event) = installation.events.recv().await {
                let finished = matches!(event, InstallEvent::Finished(_));
                let updated = this.update(cx, |this, cx| {
                    let provider = &mut this.settings.providers[index];
                    match event {
                        InstallEvent::Stage(stage) => provider.stage = Some(stage),
                        InstallEvent::Output(line) => {
                            provider.log.push(line);
                            if provider.log.len() > LOG_LINES {
                                provider.log.drain(..provider.log.len() - LOG_LINES);
                            }
                            this.settings.log_scroll.scroll_to_bottom();
                        }
                        InstallEvent::Finished(result) => {
                            provider.step = Step::Idle;
                            if this.settings.setup == Some(index) {
                                this.settings.login_after_install = result.is_ok();
                            }
                            provider.note = Some(match result {
                                Ok(()) => Note::info(t::installed_checking()),
                                Err(error) => Note::error(error),
                            });
                            this.check_provider(index, false, cx);
                        }
                    }
                    cx.notify();
                });
                if finished || updated.is_err() {
                    return;
                }
            }
        });
        self.settings.providers[index].step = Step::Installing(task);
        cx.notify();
    }

    fn cancel_install(&mut self, index: usize, cx: &mut Context<Self>) {
        let provider = &mut self.settings.providers[index];
        if matches!(provider.step, Step::Installing(_)) {
            // Dropping the installation stops it and removes what it left.
            provider.step = Step::Idle;
            provider.note = Some(Note::info(t::install_cancelled()));
            self.check_provider(index, false, cx);
        }
        cx.notify();
    }

    fn ask_login(&mut self, index: usize, method: AuthMethod, cx: &mut Context<Self>) {
        match method.kind {
            AuthKind::Terminal(_) => {
                let provider = &mut self.settings.providers[index];
                provider.note = None;
                provider.step = Step::ConfirmLogin(method);
                cx.notify();
            }
            AuthKind::Agent => self.login(index, method, cx),
            AuthKind::ApiKey | AuthKind::EnvVar(_) => {}
        }
    }

    fn login(&mut self, index: usize, method: AuthMethod, cx: &mut Context<Self>) {
        let request = self.engine.login(self.profiles[index], method.clone());
        let task = cx.spawn(async move |this, cx| {
            let result = request.await;
            let _ = this.update(cx, |this, cx| {
                let note = match result {
                    Ok(LoginOutcome::TerminalOpened(_)) => Note::info(t::finish_sign_in()),
                    Ok(LoginOutcome::RunYourself(command)) => Note {
                        command: Some(command.display()),
                        ..Note::info(t::no_terminal_sign_in())
                    },
                    Ok(LoginOutcome::Authenticated) => {
                        this.check_provider(index, false, cx);
                        Note::info(t::signed_in_checking())
                    }
                    Err(error) => Note::error(format!("{error:#}")),
                };
                let provider = &mut this.settings.providers[index];
                provider.step = Step::Idle;
                provider.note = Some(note);
                cx.notify();
            });
        });
        let provider = &mut self.settings.providers[index];
        provider.note = None;
        provider.step = Step::SigningIn(method, task);
        cx.notify();
    }

    fn logout(&mut self, index: usize, cx: &mut Context<Self>) {
        let request = self.engine.logout(self.profiles[index]);
        let task = cx.spawn(async move |this, cx| {
            let result = request.await;
            let _ = this.update(cx, |this, cx| {
                let note = match result {
                    Ok(LogoutOutcome::Done) => {
                        this.check_provider(index, false, cx);
                        Note::info(t::signed_out())
                    }
                    Ok(LogoutOutcome::TerminalOpened(_)) => Note::info(t::finish_sign_out()),
                    Ok(LogoutOutcome::RunYourself(command)) => Note {
                        command: Some(command.display()),
                        ..Note::info(t::no_terminal_sign_in())
                    },
                    Err(error) => Note::error(format!("{error:#}")),
                };
                let provider = &mut this.settings.providers[index];
                provider.step = Step::Idle;
                provider.note = Some(note);
                cx.notify();
            });
        });
        let provider = &mut self.settings.providers[index];
        provider.note = None;
        provider.step = Step::SigningOut(task);
        cx.notify();
    }

    fn set_step(&mut self, index: usize, step: Step, cx: &mut Context<Self>) {
        self.settings.providers[index].step = step;
        cx.notify();
    }

    pub(crate) fn offer_setup(&self) -> bool {
        !self.settings.setup_done
            && self.chats.len() == 1
            && !self.chats[self.active].started()
            && !self.chats[self.active].connected()
            && self.default_model.is_none()
            && self.profiles.iter().any(|p| self.provider_enabled(p.name))
    }

    pub(crate) fn setup_choices(&self, p: &Palette, cx: &Context<Self>) -> Div {
        h_flex()
            .flex_wrap()
            .justify_center()
            .gap_2()
            .mb_6()
            .children(
                self.profiles
                    .iter()
                    .enumerate()
                    .filter(|(_, profile)| self.provider_enabled(profile.name))
                    .map(|(index, profile)| {
                        Button::new(("setup-provider", index))
                            .outline()
                            .child(agent_mark(profile.name, 18., p))
                            .label(agent_label(profile.name).to_owned())
                            .on_click(
                                cx.listener(move |this, _, _, cx| this.begin_setup(index, cx)),
                            )
                    }),
            )
    }

    pub(crate) fn begin_setup(&mut self, index: usize, cx: &mut Context<Self>) {
        self.preview = None;
        self.open_menu = None;
        self.settings_open = true;
        self.settings.selected = index;
        self.settings.setup = Some(index);
        self.settings.login_after_install = false;
        self.settings.details = false;
        let provider = &mut self.settings.providers[index];
        if matches!(provider.step, Step::Idle) {
            provider.status = None;
            provider.note = None;
            self.check_provider(index, false, cx);
        }
        cx.notify();
    }

    pub(crate) fn finish_setup(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let profile = self.profiles[index];
        let picks = self.picks_for(profile);
        let chat = &mut self.chats[self.active];
        if chat.started() || chat.connected() || self.settings.setup != Some(index) {
            return;
        }
        chat.reset_connection();
        chat.profile = profile;
        chat.picks = picks;
        chat.agent_session = None;
        self.settings.setup_done = true;
        self.close_settings(window, cx);
    }

    fn setup_view(&self, index: usize, p: &Palette, cx: &Context<Self>) -> Div {
        v_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .child(
                h_flex().p_3().child(
                    Button::new("setup-back")
                        .ghost()
                        .small()
                        .icon(Icon::new(Glyph::ArrowLeft))
                        .label(t::back_to_chat())
                        .on_click(cx.listener(|this, _, w, cx| this.close_settings(w, cx))),
                ),
            )
            .child(
                div()
                    .id("setup-scroll")
                    .overflow_y_scroll()
                    .flex_1()
                    .min_h_0()
                    .child(
                        h_flex().w_full().justify_center().child(
                            v_flex()
                                .w_full()
                                .max_w(px(760.))
                                .px_5()
                                .pb_6()
                                .gap_3()
                                .child(
                                    h_flex()
                                        .w_full()
                                        .rounded(px(12.))
                                        .border_1()
                                        .border_color(p.border)
                                        .bg(p.card)
                                        .child(self.provider_detail(index, p, cx)),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(p.secondary_label)
                                        .child(t::not_affiliated()),
                                ),
                        ),
                    ),
            )
    }

    /// The main pane while Settings is open.
    pub(crate) fn settings_view(&self, cx: &Context<Self>) -> impl IntoElement {
        let p = palette(cx).clone();
        if let Some(index) = self.settings.setup {
            return self.setup_view(index, &p, cx);
        }
        let current = self.settings.page;
        let tabs = Page::ALL.into_iter().enumerate().map(|(i, page)| {
            let selected = page == current;
            div()
                .id(("settings-page", i))
                .h(px(26.))
                .px_2p5()
                .flex()
                .items_center()
                .rounded(px(7.))
                .text_xs()
                .font_weight(FontWeight::MEDIUM)
                .cursor_pointer()
                .text_color(if selected { p.text } else { p.text_muted })
                .when(selected, |s| s.bg(p.control_hover))
                .hover(|s| s.bg(p.row_hover).text_color(p.text))
                .child(page.title())
                .on_click(cx.listener(move |this, _, window, cx| {
                    if this.settings.page != page {
                        this.settings.clear_key(window, cx);
                    }
                    this.settings.page = page;
                    cx.notify();
                }))
        });
        v_flex()
            .flex_1()
            .h_full()
            .min_w_0()
            .child(
                h_flex()
                    .w_full()
                    .h(px(48.))
                    .flex_shrink_0()
                    .px_3()
                    .gap_2()
                    .border_b_1()
                    .border_color(p.border)
                    .text_sm()
                    .child(
                        Button::new("settings-back")
                            .ghost()
                            .small()
                            .icon(Icon::new(Glyph::ArrowLeft))
                            .tooltip(t::back_to_chat())
                            .on_click(cx.listener(|this, _, w, cx| this.close_settings(w, cx))),
                    )
                    .child(
                        div()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(p.text)
                            .child(t::settings()),
                    )
                    .child(div().text_color(p.secondary_label).child("/"))
                    .child(h_flex().gap_1().children(tabs)),
            )
            .child(
                div()
                    .id("settings-scroll")
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_y_scroll()
                    .child(
                        h_flex().w_full().justify_center().child(
                            v_flex()
                                .w_full()
                                .max_w(px(1040.))
                                .px_6()
                                .pt_6()
                                .pb_8()
                                .gap_4()
                                .child(match current {
                                    Page::General => self.general_page(&p, cx),
                                    Page::Providers => self.providers_page(&p, cx),
                                    Page::Appearance => self.appearance_page(&p, cx),
                                    Page::Code => self.code_page(&p, cx),
                                    Page::Updates => self.updates_page(&p, cx),
                                }),
                        ),
                    ),
            )
    }

    fn providers_page(&self, p: &Palette, cx: &Context<Self>) -> AnyElement {
        let selected = self.settings.selected.min(self.profiles.len() - 1);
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
                            .child(t::providers()),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(p.text_muted)
                            .child(t::providers_intro()),
                    ),
            )
            .child(
                div()
                    .flex()
                    .w_full()
                    .min_h(px(460.))
                    .rounded(px(12.))
                    .border_1()
                    .border_color(p.border)
                    .bg(p.card)
                    .overflow_hidden()
                    .child(
                        v_flex()
                            .w(px(LIST))
                            .flex_shrink_0()
                            .border_r_1()
                            .border_color(p.border)
                            .bg(p.control)
                            .children(
                                (0..self.profiles.len()).map(|i| self.provider_row(i, p, cx)),
                            ),
                    )
                    .child(self.provider_detail(selected, p, cx)),
            )
            .child(
                h_flex()
                    .gap_2()
                    .items_start()
                    .px_1()
                    .text_xs()
                    .text_color(p.secondary_label)
                    .child(Icon::new(Glyph::Info).xsmall().mt_0p5())
                    .child(div().flex_1().child(t::not_affiliated())),
            )
            .into_any_element()
    }

    /// Applies the theme at once and saves it without blocking the window.
    pub(crate) fn select_theme(
        &mut self,
        appearance: bc_theme::Appearance,
        id: String,
        cx: &mut Context<Self>,
    ) {
        if self.settings.theme_task.is_some() {
            return;
        }
        let mut themes = theme::store(cx).clone();
        if let Err(problem) = themes.select(appearance, &id) {
            self.settings.theme_problems = vec![problem.to_string()];
            cx.notify();
            return;
        }
        theme::replace(themes, cx);
        self.settings.theme_problems.clear();
        self.settings.theme_loaded = None;
        if let Some(files) = self.settings.themes.clone() {
            self.settings.theme_task = Some(cx.spawn(async move |this, cx| {
                let saved = cx
                    .background_spawn(async move { files.save(appearance, &id) })
                    .await;
                let _ = this.update(cx, |this, cx| {
                    this.settings.theme_task = None;
                    if let Err(error) = saved {
                        this.settings.theme_problems = vec![t::theme_choice_not_saved(&error)];
                    }
                    cx.notify();
                });
            }));
        }
        cx.notify();
    }

    /// Reads `settings.json` and the theme files again. What is broken is
    /// listed on the page and keeps its previous colors.
    pub(crate) fn reload_themes(&mut self, cx: &mut Context<Self>) {
        let Some(files) = self.settings.themes.clone() else {
            return;
        };
        if self.settings.theme_task.is_some() {
            return;
        }
        let current = theme::store(cx).clone();
        self.settings.theme_task = Some(cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move { files.reload(current) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.settings.theme_task = None;
                theme::replace(result.themes, cx);
                this.settings.theme_problems = result.problems;
                this.settings.theme_loaded = None;
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn choose_vscode_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(t::load_theme().into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = picked.await else {
                return;
            };
            let Some(file) = paths.into_iter().next() else {
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| this.import_theme(file, window, cx));
        })
        .detach();
    }

    /// Saves a VS Code theme as ours and shows it, also when the window is in
    /// the other color mode. A file that cannot be used changes nothing.
    pub(crate) fn import_theme(
        &mut self,
        file: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(files) = self.settings.themes.clone() else {
            return;
        };
        if self.settings.theme_task.is_some() {
            return;
        }
        let current = theme::store(cx).clone();
        self.settings.theme_loaded = None;
        self.settings.theme_task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_spawn(async move { files.import(current, &file) })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.settings.theme_task = None;
                match result {
                    Ok(imported) => {
                        this.settings.theme_problems.clear();
                        this.settings.theme_loaded = Some(imported.name);
                        theme::replace(imported.themes, cx);
                        let dark = imported.appearance == bc_theme::Appearance::Dark;
                        if palette(cx).dark != dark {
                            let mode = if dark {
                                ColorMode::Dark
                            } else {
                                ColorMode::Light
                            };
                            this.set_color_mode(mode, window, cx);
                        }
                    }
                    Err(error) => this.settings.theme_problems = vec![error],
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn appearance_page(&self, p: &Palette, cx: &Context<Self>) -> AnyElement {
        let busy = self.settings.theme_task.is_some();
        let problems = &self.settings.theme_problems;
        v_flex()
            .w_full()
            .gap_4()
            .child(
                h_flex()
                    .w_full()
                    .items_start()
                    .gap_3()
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .child(
                                div()
                                    .text_size(px(20.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(t::appearance()),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(p.text_muted)
                                    .child(t::appearance_intro()),
                            ),
                    )
                    .when(self.settings.themes.is_some(), |s| {
                        s.child(
                            Button::new("themes-vscode")
                                .small()
                                .icon(Icon::new(Glyph::FolderOpen))
                                .label(t::load_vscode_theme())
                                .disabled(busy)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.choose_vscode_theme(window, cx)
                                })),
                        )
                        .child(
                            Button::new("themes-reload")
                                .small()
                                .icon(Icon::new(Glyph::RefreshCw))
                                .label(t::reload())
                                .disabled(busy)
                                .on_click(cx.listener(|this, _, _, cx| this.reload_themes(cx))),
                        )
                    }),
            )
            .when(!problems.is_empty(), |s| {
                s.child(
                    v_flex()
                        .id("theme-problems")
                        .w_full()
                        .gap_1p5()
                        .p_3()
                        .rounded(px(10.))
                        .border_1()
                        .border_color(p.warning)
                        .bg(p.warning_surface)
                        .text_xs()
                        .child(
                            h_flex()
                                .gap_1p5()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(p.warning_foreground)
                                .child(Icon::new(Glyph::CircleAlert).xsmall())
                                .child(t::themes_problem()),
                        )
                        .children(problems.iter().map(|problem| {
                            div()
                                .text_color(p.text)
                                .font_family(cx.theme().mono_font_family.clone())
                                .child(problem.clone())
                        })),
                )
            })
            .when_some(self.settings.theme_loaded.as_ref(), |s, name| {
                s.child(
                    h_flex()
                        .gap_1p5()
                        .text_sm()
                        .text_color(p.success_foreground)
                        .child(Icon::new(Glyph::CircleCheck).small())
                        .child(t::theme_loaded(name)),
                )
            })
            .child(self.theme_group(t::dark_mode(), bc_theme::Appearance::Dark, 0, p, cx))
            .child(self.theme_group(t::light_mode(), bc_theme::Appearance::Light, 1, p, cx))
            .into_any_element()
    }

    fn theme_group(
        &self,
        title: &'static str,
        appearance: bc_theme::Appearance,
        group: usize,
        p: &Palette,
        cx: &Context<Self>,
    ) -> Div {
        let themes = theme::store(cx);
        let chosen = themes.selected(appearance).to_owned();
        let mut infos: Vec<_> = themes
            .themes()
            .filter(|info| info.appearance == appearance)
            .collect();
        // Our own theme, then the bundled ones and those of the user by name.
        infos.sort_by_key(|info| {
            (
                info.source.is_some(),
                !own_theme(&info.id),
                info.name.to_lowercase(),
            )
        });
        let mode = match appearance {
            bc_theme::Appearance::Dark => t::theme_dark(),
            bc_theme::Appearance::Light => t::theme_light(),
        };
        let cards = infos.into_iter().enumerate().map(|(i, info)| {
            let selected = info.id == chosen;
            let id = info.id.clone();
            let name = if own_theme(&info.id) {
                "Better Code".to_owned()
            } else {
                info.name.clone()
            };
            v_flex()
                .id(("theme", group * 1000 + i))
                .w(px(190.))
                .rounded(px(10.))
                .overflow_hidden()
                .border_1()
                .border_color(if selected { p.accent } else { p.border })
                .bg(if selected { p.row_selected } else { p.card })
                .cursor_pointer()
                .hover(|s| s.bg(p.row_hover))
                .children(theme::preview(themes, &info.id).map(|look| theme_preview(&look)))
                .child(
                    h_flex()
                        .w_full()
                        .px_2p5()
                        .py_2()
                        .gap_2()
                        .border_t_1()
                        .border_color(p.border)
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .child(
                                    div()
                                        .text_sm()
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(p.text)
                                        .truncate()
                                        .child(name),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(p.secondary_label)
                                        .truncate()
                                        .child(match &info.source {
                                            Some(file) => format!("{mode} · {file}"),
                                            None => t::builtin_theme(mode),
                                        }),
                                ),
                        )
                        .when(selected, |s| {
                            s.child(Icon::new(Glyph::CircleCheck).small().text_color(p.accent))
                        }),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.select_theme(appearance, id.clone(), cx);
                }))
        });
        section(title, p).child(
            h_flex()
                .w_full()
                .flex_wrap()
                .items_start()
                .gap_3()
                .children(cards),
        )
    }

    fn provider_row(&self, index: usize, p: &Palette, cx: &Context<Self>) -> impl IntoElement {
        let profile = self.profiles[index];
        let provider = &self.settings.providers[index];
        let enabled = self.provider_enabled(profile.name);
        let selected = index == self.settings.selected;
        let (headline, detail, tone) =
            summary(provider.status.as_ref(), profile.api_key_env().is_some());
        let line = match detail {
            Some(detail) => format!("{headline} · {detail}"),
            None => headline,
        };
        let version = provider
            .status
            .as_ref()
            .and_then(|s| s.adapter_version.as_ref())
            .map(|v| format!("v{v}"));
        let busy = matches!(provider.step, Step::Installing(_) | Step::UpdatingKey(_));
        h_flex()
            .id(("provider", index))
            .w_full()
            .px_3()
            .py_3()
            .gap_3()
            .border_b_1()
            .border_color(p.border)
            .cursor_pointer()
            .when(selected, |s| s.bg(p.row_selected))
            .hover(|s| s.bg(p.row_hover))
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_3()
                    .when(!enabled, |s| s.opacity(0.6))
                    .child(agent_mark(profile.name, 20., p))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(
                                h_flex()
                                    .gap_1p5()
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(p.text)
                                            .child(agent_label(profile.name).to_owned()),
                                    )
                                    .when_some(version, |s, version| {
                                        s.child(
                                            div()
                                                .text_xs()
                                                .text_color(p.secondary_label)
                                                .child(version),
                                        )
                                    }),
                            )
                            .child(
                                h_flex()
                                    .gap_1p5()
                                    .text_xs()
                                    .text_color(p.text_muted)
                                    .child(
                                        div()
                                            .size(px(6.))
                                            .flex_shrink_0()
                                            .rounded_full()
                                            .bg(tone_color(tone, p)),
                                    )
                                    .child(div().min_w_0().truncate().child(line)),
                            ),
                    ),
            )
            .child(
                Switch::new(("enable", index))
                    .small()
                    .checked(enabled)
                    .disabled(busy)
                    .tooltip(if enabled {
                        t::turn_provider_off()
                    } else {
                        t::turn_provider_on()
                    })
                    .on_click(cx.listener(move |this, checked: &bool, window, cx| {
                        this.settings.clear_key(window, cx);
                        this.settings.selected = index;
                        this.set_enabled(index, *checked, cx);
                    })),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                if this.settings.selected != index {
                    this.settings.clear_key(window, cx);
                }
                this.settings.selected = index;
                cx.notify();
            }))
    }

    fn provider_detail(&self, index: usize, p: &Palette, cx: &Context<Self>) -> AnyElement {
        let profile = self.profiles[index];
        let label = agent_label(profile.name);
        let provider = &self.settings.providers[index];
        let status = provider.status.as_ref();
        let (headline, detail, tone) = summary(status, profile.api_key_env().is_some());
        let checking = provider.checking.is_some();
        // A check cannot replace the adapter folder under npm or a sign-out.
        let busy = matches!(
            provider.step,
            Step::Installing(_) | Step::SigningOut(_) | Step::UpdatingKey(_)
        );
        let enabled = self.provider_enabled(profile.name);
        let mono = cx.theme().mono_font_family.clone();
        let checked = if checking {
            t::checking().to_owned()
        } else {
            status
                .map(|s| checked_ago(s.checked_at))
                .unwrap_or_default()
        };
        let node_missing =
            status.is_some_and(|s| matches!(s.state, ProviderState::NodeMissing { .. }));
        let status_block = h_flex()
            .w_full()
            .items_start()
            .gap_4()
            .rounded(px(10.))
            .border_1()
            .border_color(p.border)
            .bg(p.canvas.opacity(if p.dark { 0.5 } else { 1. }))
            .px_4()
            .py_3()
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .child(
                        h_flex()
                            .gap_2()
                            .text_sm()
                            .font_weight(FontWeight::MEDIUM)
                            .child(
                                div()
                                    .size(px(8.))
                                    .flex_shrink_0()
                                    .rounded_full()
                                    .bg(tone_color(tone, p)),
                            )
                            .child(headline),
                    )
                    .when_some(detail, |s, detail| {
                        s.child(div().text_sm().text_color(p.text_muted).child(detail))
                    })
                    .when(node_missing, |s| {
                        s.child(div().text_sm().text_color(p.text).child(t::node_steps()))
                            .child(
                                h_flex().pt_1().child(
                                    Button::new("node-link")
                                        .primary()
                                        .small()
                                        .icon(Icon::new(Glyph::ExternalLink))
                                        .label(t::download_node())
                                        .on_click(|_, _, cx| cx.open_url(NODE_PAGE)),
                                ),
                            )
                    })
                    .when(!enabled, |s| {
                        s.child(
                            div()
                                .text_sm()
                                .text_color(p.text_muted)
                                .child(t::turn_on_to_check()),
                        )
                    }),
            )
            .child(
                v_flex()
                    .flex_shrink_0()
                    .items_end()
                    .gap_1()
                    .child(
                        Button::new("check-again")
                            .outline()
                            .small()
                            .icon(Icon::new(Glyph::RefreshCw))
                            .label(t::check_again())
                            .tooltip(t::full_check())
                            .loading(checking)
                            .disabled(!enabled || checking || busy)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.settings.providers[index].note = None;
                                this.check_provider(index, true, cx);
                                cx.notify();
                            })),
                    )
                    .child(div().text_xs().text_color(p.secondary_label).child(checked)),
            );
        let mut sections: Vec<AnyElement> = Vec::new();
        if let Some(status) = status.filter(|_| enabled) {
            // The next thing to do, or to confirm, comes first.
            let install_first = status.state == ProviderState::NotInstalled
                || matches!(provider.step, Step::ConfirmInstall(_) | Step::Installing(_));
            if self.settings.setup == Some(index) {
                if status.state == ProviderState::Ready {
                    sections.push(
                        h_flex()
                            .child(
                                Button::new("setup-write")
                                    .primary()
                                    .label(t::setup_write())
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.finish_setup(index, window, cx)
                                    })),
                            )
                            .into_any_element(),
                    );
                } else if !node_missing {
                    if installed(status) && !install_first {
                        sections.push(self.sign_in_section(index, status, p, mono.clone(), cx));
                    }
                    if install_first || matches!(status.state, ProviderState::NeedsAttention(_)) {
                        sections.push(self.install_section(index, status, p, mono.clone(), cx));
                    }
                }
            } else {
                let install = (!node_missing)
                    .then(|| self.install_section(index, status, p, mono.clone(), cx));
                let key = profile
                    .api_key_env()
                    .map(|_| self.api_key_section(index, status, p, cx));
                sections.extend(
                    if install_first {
                        [install, key]
                    } else {
                        [key, install]
                    }
                    .into_iter()
                    .flatten(),
                );
                if installed(status) {
                    sections.push(self.sign_in_section(index, status, p, mono.clone(), cx));
                }
            }
        }
        v_flex()
            .flex_1()
            .min_w_0()
            .p_5()
            .gap_5()
            .child(
                h_flex()
                    .gap_3()
                    .child(agent_mark(profile.name, 28., p))
                    .child(
                        v_flex()
                            .min_w_0()
                            .child(
                                div()
                                    .text_size(px(16.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(label.to_owned()),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(p.text_muted)
                                    .child(agent_description(profile.name)),
                            ),
                    ),
            )
            .child(status_block)
            .children(sections)
            .when_some(provider.note.as_ref(), |s, note| {
                s.child(note_box(note, p, mono.clone(), cx))
            })
            .into_any_element()
    }

    fn install_section(
        &self,
        index: usize,
        status: &ProviderStatus,
        p: &Palette,
        mono: SharedString,
        cx: &Context<Self>,
    ) -> AnyElement {
        let provider = &self.settings.providers[index];
        let label = agent_label(self.profiles[index].name);
        let not_installed = status.state == ProviderState::NotInstalled;
        let action: AnyElement = match &provider.step {
            Step::ConfirmInstall(plan) => confirm_card(p)
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::MEDIUM)
                        .child(t::install_question(label)),
                )
                .child(install_details(
                    plan,
                    agent_terms(self.profiles[index].name),
                    p,
                    &mono,
                    self.settings.setup.is_none() || self.settings.details,
                ))
                .when(self.settings.setup.is_some(), |s| {
                    s.child(
                        Button::new("setup-details")
                            .small()
                            .ghost()
                            .icon(Icon::new(if self.settings.details {
                                Glyph::ChevronDown
                            } else {
                                Glyph::ChevronRight
                            }))
                            .label(t::setup_details())
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.settings.details = !this.settings.details;
                                cx.notify();
                            })),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(p.text_muted)
                            .child(t::setup_next()),
                    )
                })
                .child(
                    h_flex()
                        .gap_2()
                        .child(
                            Button::new("install-confirm")
                                .primary()
                                .small()
                                .icon(Icon::new(Glyph::Download))
                                .label(t::install_confirm())
                                .on_click(
                                    cx.listener(move |this, _, _, cx| this.install(index, cx)),
                                ),
                        )
                        .child(
                            Button::new("install-cancel")
                                .ghost()
                                .small()
                                .label(t::cancel())
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.set_step(index, Step::Idle, cx)
                                })),
                        ),
                )
                .into_any_element(),
            Step::Installing(_) => h_flex()
                .gap_3()
                .child(install_progress(provider.stage, p))
                .child(
                    Button::new("install-stop")
                        .outline()
                        .small()
                        .label(t::cancel())
                        .on_click(
                            cx.listener(move |this, _, _, cx| this.cancel_install(index, cx)),
                        ),
                )
                .into_any_element(),
            _ => h_flex()
                .gap_3()
                .child(
                    Button::new("install")
                        .when(not_installed, |b| b.primary())
                        .when(!not_installed, |b| b.outline())
                        .small()
                        .icon(Icon::new(Glyph::Download))
                        .label(if not_installed {
                            t::install()
                        } else {
                            t::reinstall()
                        })
                        .tooltip(t::shows_plan())
                        .disabled(!matches!(provider.step, Step::Idle))
                        .on_click(cx.listener(move |this, _, _, cx| this.ask_install(index, cx))),
                )
                .when(!not_installed, |s| {
                    s.child(
                        div()
                            .text_xs()
                            .text_color(p.secondary_label)
                            .child(t::reinstall_hint()),
                    )
                })
                .into_any_element(),
        };
        let log = (!provider.log.is_empty() && self.settings.setup.is_none()).then(|| {
            div()
                .id("install-log")
                .track_scroll(&self.settings.log_scroll)
                .w_full()
                .max_h(px(180.))
                .overflow_y_scroll()
                .rounded(px(8.))
                .border_1()
                .border_color(p.border)
                .bg(p.code_background)
                .px_3()
                .py_2()
                .font_family(mono.clone())
                .text_xs()
                .text_color(p.text_muted)
                .children(provider.log.iter().map(|line| div().child(line.clone())))
        });
        // The confirmation has the same rows for what will be installed.
        let facts =
            (!matches!(provider.step, Step::ConfirmInstall(_)) && !not_installed).then(|| {
                v_flex()
                    .w_full()
                    .gap_2p5()
                    .child(fact(
                        t::plan_version(),
                        status
                            .adapter_version
                            .clone()
                            .unwrap_or_else(|| t::adapter_not_installed().into()),
                        None,
                        p,
                    ))
                    .when_some(status.node_version.clone(), |s, version| {
                        s.child(fact("Node.js", version, None, p))
                    })
                    .when_some(status.install_dir.as_ref(), |s, dir| {
                        let dir = dir.display().to_string();
                        s.child(fact(t::target_folder(), dir, Some(&mono), p))
                    })
                    .when(status.legacy_install, |s| {
                        s.child(
                            h_flex()
                                .w_full()
                                .gap_2()
                                .items_start()
                                .text_xs()
                                .text_color(p.text_muted)
                                .child(Icon::new(Glyph::Info).xsmall().mt_0p5())
                                .child(div().flex_1().min_w_0().child(t::old_installation())),
                        )
                    })
            });
        section(t::installation(), p)
            .children(facts)
            .child(div().pt_1().child(action))
            .children(log)
            .into_any_element()
    }

    fn update_key(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let provider = &self.settings.providers[index];
        if self.settings.selected != index || provider.checking.is_some() {
            return;
        }
        let key = match provider.step {
            Step::ConfirmDeleteKey => None,
            Step::Idle => {
                // Materialize the input once, directly into a zeroizing buffer.
                let result = ApiKey::new(self.settings.key_input.read(cx).text().to_string());
                self.settings.clear_key(window, cx);
                match result {
                    Ok(key) => Some(key),
                    Err(error) => {
                        self.settings.providers[index].key_error = Some(error);
                        cx.notify();
                        return;
                    }
                }
            }
            _ => return,
        };
        let saved = key.is_some();
        let profile = self.profiles[index];
        let request = self.engine.update_api_key(profile, key);
        let task = cx.spawn(async move |this, cx| {
            let result = request.await;
            let _ = this.update(cx, |this, cx| {
                let provider = &mut this.settings.providers[index];
                provider.step = Step::Idle;
                match result {
                    Ok(()) => {
                        if let Some(status) = &mut provider.status {
                            status.api_key = Ok(saved);
                        }
                        if profile.api_key_env().is_some() {
                            for chat in &mut this.chats {
                                if chat.profile.id == profile.id && !chat.busy() {
                                    chat.reset_connection();
                                }
                            }
                        }
                        this.check_provider(index, false, cx);
                    }
                    Err(error) => provider.key_error = Some(error),
                }
                cx.notify();
            });
        });
        self.settings.providers[index].note = None;
        self.settings.providers[index].key_error = None;
        self.set_step(index, Step::UpdatingKey(task), cx);
    }

    fn api_key_section(
        &self,
        index: usize,
        status: &ProviderStatus,
        p: &Palette,
        cx: &Context<Self>,
    ) -> AnyElement {
        let provider = &self.settings.providers[index];
        let idle = matches!(provider.step, Step::Idle) && provider.checking.is_none();
        let saved = status.api_key == Ok(true);
        let mut body = section(t::api_key(), p);
        if self.profiles[index].id == "kilo" {
            body = body.child(
                div()
                    .text_sm()
                    .text_color(p.text_muted)
                    .child(t::kilo_key_hint()),
            );
        }
        if matches!(provider.step, Step::ConfirmDeleteKey) {
            return body
                .child(
                    confirm_card(p)
                        .child(div().text_sm().child(t::delete_key_question(agent_label(
                            self.profiles[index].name,
                        ))))
                        .child(
                            h_flex()
                                .gap_2()
                                .child(
                                    Button::new("delete-key-confirm")
                                        .danger()
                                        .small()
                                        .label(t::delete_key())
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.update_key(index, window, cx)
                                        })),
                                )
                                .child(
                                    Button::new("delete-key-cancel")
                                        .ghost()
                                        .small()
                                        .label(t::cancel())
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.set_step(index, Step::Idle, cx)
                                        })),
                                ),
                        ),
                )
                .into_any_element();
        }
        let empty = self.settings.key_input.read(cx).text().len() == 0;
        body = body.child(
            h_flex()
                .w_full()
                .gap_2()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(Input::new(&self.settings.key_input).small().disabled(!idle)),
                )
                .child(
                    Button::new("save-key")
                        .primary()
                        .small()
                        .label(t::save())
                        .disabled(!idle || empty)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.update_key(index, window, cx)
                        })),
                )
                .child(
                    Button::new("delete-key")
                        .outline()
                        .small()
                        .label(t::delete())
                        .disabled(!idle || !saved)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.settings.clear_key(window, cx);
                            this.set_step(index, Step::ConfirmDeleteKey, cx)
                        })),
                ),
        );
        let mut state = match status.api_key {
            _ if matches!(provider.step, Step::UpdatingKey(_)) => t::saving_changes().into(),
            Ok(true) => t::key_saved().into(),
            Ok(false) => t::no_key().into(),
            Err(error) => error.to_string(),
        };
        if status.api_key.is_ok() {
            state.push_str(t::key_storage());
        }
        body.when_some(provider.key_error, |s, error| {
            s.child(
                div()
                    .text_xs()
                    .text_color(tone_color(Tone::Error, p))
                    .child(error.to_string()),
            )
        })
        .child(
            div()
                .text_xs()
                .text_color(if status.api_key.is_err() {
                    tone_color(Tone::Error, p)
                } else {
                    p.text_muted
                })
                .child(state),
        )
        .into_any_element()
    }

    fn sign_in_section(
        &self,
        index: usize,
        status: &ProviderStatus,
        p: &Palette,
        mono: SharedString,
        cx: &Context<Self>,
    ) -> AnyElement {
        let provider = &self.settings.providers[index];
        let label = agent_label(self.profiles[index].name);
        let ready = status.state == ProviderState::Ready;
        if ready && status.api_key == Ok(true) && self.profiles[index].api_key_env().is_some() {
            let hint = if self.profiles[index].id == "kilo" {
                t::kilo_use_key()
            } else {
                t::key_in_use()
            };
            return section(t::sign_in_section(), p)
                .child(div().text_sm().text_color(p.text_muted).child(hint))
                .into_any_element();
        }
        let idle = matches!(provider.step, Step::Idle);
        let mut body = section(t::sign_in_section(), p).child(
            div().text_sm().text_color(p.text_muted).child(if ready {
                t::signed_in_hint()
            } else {
                t::sign_in_hint()
            }),
        );
        match &provider.step {
            Step::ConfirmLogin(method) => {
                if let AuthKind::Terminal(command) = &method.kind {
                    let method = method.clone();
                    body = body.child(
                        confirm_card(p)
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(t::sign_in_question(&method.name)),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(p.text_muted)
                                    .child(t::opens_terminal()),
                            )
                            .child(command_box(
                                "login-command",
                                command.display(),
                                p,
                                mono.clone(),
                            ))
                            .child(
                                h_flex()
                                    .gap_2()
                                    .child(
                                        Button::new("login-confirm")
                                            .primary()
                                            .small()
                                            .icon(Icon::new(Glyph::SquareTerminal))
                                            .label(t::open_terminal())
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.login(index, method.clone(), cx)
                                            })),
                                    )
                                    .child(
                                        Button::new("login-cancel")
                                            .ghost()
                                            .small()
                                            .label(t::cancel())
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.set_step(index, Step::Idle, cx)
                                            })),
                                    ),
                            ),
                    );
                }
            }
            Step::SigningIn(method, _) => {
                let text = match method.kind {
                    AuthKind::Agent => t::finish_in_browser(label),
                    _ => t::opening_terminal().to_owned(),
                };
                body = body.child(
                    h_flex()
                        .gap_3()
                        .child(
                            h_flex()
                                .flex_1()
                                .gap_2()
                                .text_sm()
                                .text_color(p.text_muted)
                                .child(Icon::new(Glyph::LoaderCircle).small().text_color(p.accent))
                                .child(text),
                        )
                        .child(
                            Button::new("login-stop")
                                .outline()
                                .small()
                                .label(t::cancel())
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.set_step(index, Step::Idle, cx)
                                })),
                        ),
                );
            }
            Step::ConfirmLogout => {
                let command = match &status.logout {
                    Logout::Terminal(command) => Some(command.display()),
                    _ => None,
                };
                body = body.child(
                    confirm_card(p)
                        .child(
                            div()
                                .text_sm()
                                .font_weight(FontWeight::MEDIUM)
                                .child(t::sign_out_question(label)),
                        )
                        .child(
                            div()
                                .text_sm()
                                .text_color(p.text_muted)
                                .child(t::sign_out_explained()),
                        )
                        .when_some(command, |s, command| {
                            s.child(
                                div()
                                    .text_sm()
                                    .text_color(p.text_muted)
                                    .child(t::opens_terminal()),
                            )
                            .child(command_box(
                                "logout-command",
                                command,
                                p,
                                mono.clone(),
                            ))
                        })
                        .child(
                            h_flex()
                                .gap_2()
                                .child(
                                    Button::new("logout-confirm")
                                        .danger()
                                        .small()
                                        .icon(Icon::new(Glyph::LogOut))
                                        .label(t::sign_out())
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.logout(index, cx)
                                        })),
                                )
                                .child(
                                    Button::new("logout-cancel")
                                        .ghost()
                                        .small()
                                        .label(t::cancel())
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.set_step(index, Step::Idle, cx)
                                        })),
                                ),
                        ),
                );
            }
            Step::SigningOut(_) => {
                body = body.child(
                    h_flex()
                        .gap_2()
                        .text_sm()
                        .text_color(p.text_muted)
                        .child(Icon::new(Glyph::LoaderCircle).small().text_color(p.accent))
                        .child(t::signing_out()),
                );
            }
            Step::Idle
            | Step::ConfirmInstall(_)
            | Step::Installing(_)
            | Step::ConfirmDeleteKey
            | Step::UpdatingKey(_) => {}
        }
        if !ready {
            let methods = status
                .auth_methods
                .iter()
                .filter(|m| matches!(m.kind, AuthKind::Agent | AuthKind::Terminal(_)))
                .enumerate()
                .map(|(i, method)| {
                    let terminal = matches!(method.kind, AuthKind::Terminal(_));
                    let chosen = method.clone();
                    h_flex()
                        .w_full()
                        .gap_3()
                        .py_2()
                        .when(i > 0, |s| s.border_t_1().border_color(p.border))
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .child(
                                    div()
                                        .text_sm()
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(p.text)
                                        .child(method.name.clone()),
                                )
                                .when_some(method.description.clone(), |s, text| {
                                    s.child(div().text_xs().text_color(p.text_muted).child(text))
                                }),
                        )
                        .child(
                            Button::new(("login", i))
                                .outline()
                                .small()
                                .icon(Icon::new(if terminal {
                                    Glyph::SquareTerminal
                                } else {
                                    Glyph::LogIn
                                }))
                                .label(if terminal {
                                    t::sign_in_terminal()
                                } else {
                                    t::sign_in()
                                })
                                .disabled(!idle)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.ask_login(index, chosen.clone(), cx)
                                })),
                        )
                });
            body = body.child(v_flex().w_full().children(methods));
        } else if idle {
            body = body.child(match status.logout {
                Logout::Unsupported => div()
                    .text_sm()
                    .text_color(p.text_muted)
                    .child(t::sign_out_with_tool())
                    .into_any_element(),
                _ => h_flex()
                    .child(
                        Button::new("logout")
                            .outline()
                            .small()
                            .icon(Icon::new(Glyph::LogOut))
                            .label(t::sign_out())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.settings.providers[index].note = None;
                                this.set_step(index, Step::ConfirmLogout, cx)
                            })),
                    )
                    .into_any_element(),
            });
        }
        body.into_any_element()
    }
}

fn own_theme(id: &str) -> bool {
    [bc_theme::BUILTIN_DARK, bc_theme::BUILTIN_LIGHT].contains(&id)
}

/// A small window in the colors of a theme: the sidebar, a few lines of code
/// and a button.
fn theme_preview(look: &Palette) -> Div {
    use crate::code::Kind;
    let bar = |width: f32, color: Hsla| div().w(px(width)).h(px(4.)).rounded(px(2.)).bg(color);
    let code = |kind: Kind| look.syntax[kind as usize];
    let line = || h_flex().gap_1();
    h_flex()
        .w_full()
        .h(px(72.))
        .items_stretch()
        // The card does not cut its corners.
        .rounded_t(px(9.))
        .bg(look.canvas)
        .child(
            v_flex()
                .w(px(44.))
                .p_2()
                .gap_1p5()
                .rounded_tl(px(9.))
                .bg(look.sidebar)
                .border_r_1()
                .border_color(look.border)
                .child(bar(26., look.text))
                .child(bar(20., look.text_muted))
                .child(bar(24., look.text_muted)),
        )
        .child(
            v_flex()
                .flex_1()
                .p_2()
                .gap_1p5()
                .child(bar(64., code(Kind::Comment)))
                .child(
                    line()
                        .child(bar(16., code(Kind::Keyword)))
                        .child(bar(34., code(Kind::Function)))
                        .child(bar(18., code(Kind::Type))),
                )
                .child(
                    line()
                        .pl_2()
                        .child(bar(22., look.text))
                        .child(bar(40., code(Kind::String)))
                        .child(bar(12., code(Kind::Number))),
                )
                .child(
                    div()
                        .mt_auto()
                        .self_end()
                        .w(px(28.))
                        .h(px(10.))
                        .rounded(px(4.))
                        .bg(look.accent),
                ),
        )
}

fn section(title: &'static str, p: &Palette) -> Div {
    v_flex()
        .w_full()
        .gap_2p5()
        .pt_4()
        .border_t_1()
        .border_color(p.border)
        .child(
            div()
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.secondary_label)
                .child(title),
        )
}

/// A name and its value in one row; paths and addresses in `mono`.
pub(crate) fn fact(
    name: &'static str,
    value: String,
    mono: Option<&SharedString>,
    p: &Palette,
) -> Div {
    h_flex()
        .w_full()
        .gap_3()
        .text_sm()
        .child(
            div()
                .w(px(96.))
                .flex_shrink_0()
                .text_color(p.text_muted)
                .child(name),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_color(p.text)
                .when_some(mono, |s, mono| s.font_family(mono.clone()).text_xs())
                .child(value),
        )
}

fn megabytes(bytes: u64) -> u64 {
    bytes.div_ceil(1_000_000)
}

/// Everything the user confirms before a download (§6.15 rule 5): what it is,
/// who made it, every file with its address and checksum, and where it goes.
pub(crate) fn install_details(
    plan: &InstallPlan,
    terms: Vec<(&'static str, &'static str)>,
    p: &Palette,
    mono: &SharedString,
    details: bool,
) -> Div {
    let label = |text: String| div().text_sm().text_color(p.text_muted).child(text);
    let files = plan.files.iter().map(|file| {
        v_flex()
            .w_full()
            .font_family(mono.clone())
            .text_xs()
            .child(div().text_color(p.text).child(file.url.clone()))
            .child(
                div()
                    .text_color(p.text_muted)
                    .child(file.checksum.replacen('-', ": ", 1)),
            )
    });
    v_flex()
        .w_full()
        .gap_3()
        .child(label(
            match plan.program {
                Installable::Language(_) => t::language_explained(),
                _ if plan.command.is_some() => t::packages_explained(),
                _ => t::program_explained(),
            }
            .into(),
        ))
        .child(
            v_flex()
                .w_full()
                .gap_1()
                .child(fact(t::plan_version(), plan.version.clone(), None, p))
                .child(fact(t::plan_publisher(), plan.publisher.into(), None, p))
                .when(plan.size > 0, |s| {
                    let size = format!("{} MB", megabytes(plan.size));
                    s.child(fact(t::plan_size(), size, None, p))
                })
                .child(
                    h_flex()
                        .w_full()
                        .gap_3()
                        .text_sm()
                        .child(
                            div()
                                .w(px(96.))
                                .flex_shrink_0()
                                .text_color(p.text_muted)
                                .child(t::plan_page()),
                        )
                        .child(
                            div().flex_1().min_w_0().overflow_hidden().child(link(
                                "plan-page",
                                plan.page
                                    .trim_start_matches("https://")
                                    .trim_start_matches("www.")
                                    .to_owned(),
                                plan.page.clone(),
                                p,
                            )),
                        ),
                )
                .when(details, |s| {
                    s.child(
                        h_flex()
                            .w_full()
                            .items_start()
                            .gap_3()
                            .text_sm()
                            .child(
                                div()
                                    .w(px(96.))
                                    .flex_shrink_0()
                                    .text_color(p.text_muted)
                                    .child(t::target_folder()),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .font_family(mono.clone())
                                    .text_xs()
                                    .child(plan.target.display().to_string()),
                            ),
                    )
                }),
        )
        .child(
            v_flex()
                .w_full()
                .gap_1()
                .child(label(t::plan_files(plan.files.len() as u64)))
                .child(
                    v_flex()
                        .id("plan-files")
                        .w_full()
                        .max_h(px(170.))
                        .overflow_y_scroll()
                        .gap_2()
                        .rounded(px(8.))
                        .border_1()
                        .border_color(p.border)
                        .bg(p.code_background)
                        .px_3()
                        .py_2()
                        .children(files),
                ),
        )
        .when_some(plan.command.as_ref().filter(|_| details), |s, command| {
            s.child(
                v_flex()
                    .w_full()
                    .gap_1()
                    .child(label(t::plan_command().into()))
                    .child(command_box(
                        "install-command",
                        command.display(),
                        p,
                        mono.clone(),
                    )),
            )
        })
        .child(
            v_flex()
                .gap_1()
                .child(label(
                    match plan.program {
                        Installable::Language(_) => t::license(),
                        Installable::Provider(_) => t::provider_terms_apply(),
                    }
                    .into(),
                ))
                .child(
                    h_flex().flex_wrap().gap_x_4().gap_y_1().children(
                        terms
                            .into_iter()
                            .enumerate()
                            .map(|(i, (name, url))| link(("terms", i), name, url, p)),
                    ),
                ),
        )
}

/// What the installation does now, with a bar while its length is known.
pub(crate) fn install_progress(stage: Option<InstallStage>, p: &Palette) -> Div {
    let text = match stage {
        None => t::starting_download().into(),
        Some(InstallStage::Downloading { received, total }) => {
            t::downloading_program(received / 1_000_000, megabytes(total))
        }
        Some(InstallStage::Verifying) => t::verifying_program().into(),
        Some(InstallStage::Unpacking) => t::unpacking_program().into(),
        Some(InstallStage::Packages) => t::installing().into(),
    };
    let part = match stage {
        Some(InstallStage::Downloading { received, total }) if total > 0 => {
            Some((received as f32 / total as f32).clamp(0., 1.))
        }
        Some(InstallStage::Verifying | InstallStage::Unpacking) => Some(1.),
        _ => None,
    };
    v_flex()
        .flex_1()
        .min_w_0()
        .gap_2()
        .child(
            h_flex()
                .gap_2()
                .text_sm()
                .text_color(p.text_muted)
                .child(Icon::new(Glyph::LoaderCircle).small().text_color(p.accent))
                .child(text),
        )
        .when_some(part, |s, part| {
            s.child(
                div()
                    .w_full()
                    .h(px(4.))
                    .rounded_full()
                    .bg(p.control_hover)
                    .child(
                        div()
                            .h_full()
                            .w(gpui_kit::relative(part))
                            .rounded_full()
                            .bg(p.accent),
                    ),
            )
        })
}

pub(crate) fn confirm_card(p: &Palette) -> Div {
    v_flex()
        .w_full()
        .gap_3()
        .rounded(px(10.))
        .border_1()
        .border_color(p.accent.opacity(0.45))
        .bg(p.accent.opacity(0.06))
        .p_4()
}

/// An exact command with a copy button.
fn command_box(id: &'static str, command: String, p: &Palette, mono: SharedString) -> Div {
    h_flex()
        .w_full()
        .items_start()
        .gap_2()
        .rounded(px(8.))
        .border_1()
        .border_color(p.border)
        .bg(p.code_background)
        .pl_3()
        .pr_1()
        .py_1()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .py_1()
                .font_family(mono)
                .text_xs()
                .text_color(p.text)
                .child(command.clone()),
        )
        .child(
            Button::new(id)
                .ghost()
                .xsmall()
                .icon(Icon::new(Glyph::Copy))
                .tooltip(t::copy_command())
                .on_click(move |_, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(command.clone()))
                }),
        )
}

fn link(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    url: impl Into<SharedString>,
    p: &Palette,
) -> impl IntoElement {
    let url = url.into();
    h_flex()
        .id(id)
        .gap_1()
        .text_sm()
        .text_color(p.accent)
        .cursor_pointer()
        .hover(|s| s.underline())
        .max_w_full()
        .child(div().min_w_0().child(label.into()))
        .child(Icon::new(Glyph::ExternalLink).xsmall().flex_none())
        .on_click(move |_, _, cx| cx.open_url(&url))
}

pub(crate) fn note_box(note: &Note, p: &Palette, mono: SharedString, _: &App) -> impl IntoElement {
    let (color, surface) = if note.error {
        (p.error_foreground, p.error.opacity(0.1))
    } else {
        (p.text, p.control)
    };
    v_flex()
        .w_full()
        .gap_2()
        .rounded(px(10.))
        .border_1()
        .border_color(if note.error {
            p.error.opacity(0.3)
        } else {
            p.border
        })
        .bg(surface)
        .px_3()
        .py_2p5()
        .child(
            h_flex()
                .gap_2()
                .items_start()
                .text_sm()
                .text_color(color)
                .child(
                    Icon::new(if note.error {
                        Glyph::CircleAlert
                    } else {
                        Glyph::Info
                    })
                    .small()
                    .mt_0p5(),
                )
                .child(div().flex_1().min_w_0().child(note.text.clone())),
        )
        .when_some(note.command.clone(), |s, command| {
            s.child(command_box("note-command", command, p, mono))
        })
}

#[cfg(test)]
mod tests {
    use super::{
        NODE_MAJOR, ProviderState, ProviderStatus, agent_label, agent_terms, installed, summary,
    };

    #[test]
    fn setup_uses_only_the_official_browser_method_when_signed_out() {
        use super::{AuthKind, AuthMethod, setup_login};
        let mut status = ProviderStatus::new("Codex", ProviderState::NotSignedIn);
        let mut method = AuthMethod {
            id: "api-key".into(),
            name: String::new(),
            description: None,
            kind: AuthKind::ApiKey,
        };
        status.auth_methods.push(method.clone());
        assert!(setup_login(&status).is_none());
        method.id = "chat-gpt".into();
        method.kind = AuthKind::Agent;
        status.auth_methods.push(method);
        assert_eq!(setup_login(&status).unwrap().id, "chat-gpt");
        status.state = ProviderState::Ready;
        assert!(setup_login(&status).is_none());
    }

    #[test]
    fn labels_keep_stored_profile_names() {
        assert_eq!(agent_label("Claude Code"), "Claude");
        assert_eq!(agent_label("Codex"), "Codex");
        assert_eq!(agent_label("Kilo Code"), "Kilo Code");
        assert!(!agent_terms("Claude Code").is_empty());
    }

    #[test]
    fn summaries_follow_t3_headlines() {
        let status = |state| ProviderStatus::new("Codex", state);
        assert_eq!(summary(None, true).0, "Checking…");
        let old = status(ProviderState::NodeMissing {
            found: Some("v20.1.0".into()),
        });
        assert_eq!(
            summary(Some(&old), true).0,
            format!("Node.js {NODE_MAJOR} or newer is needed (found v20.1.0)")
        );
        let attention = status(ProviderState::NeedsAttention("limit".into()));
        let (headline, detail, _) = summary(Some(&attention), true);
        assert_eq!(
            (headline.as_str(), detail.as_deref()),
            ("Needs attention", Some("limit"))
        );
        let polish = bc_i18n::with_lang(bc_i18n::Lang::Polish, || summary(Some(&attention), true));
        assert_eq!(polish.0, "Wymaga uwagi");
        let mut ready = status(ProviderState::Ready);
        assert_eq!(summary(Some(&ready), true).0, "Ready");
        ready.api_key = Ok(true);
        assert_eq!(summary(Some(&ready), true).1.as_deref(), Some("API key"));
        assert_eq!(summary(Some(&ready), false).1.as_deref(), Some("Signed in"));
        assert!(!installed(&status(ProviderState::NotInstalled)));
        assert!(installed(&status(ProviderState::NotSignedIn)));
    }
}
