mod assets;
mod identity;
mod theme;
mod view;
#[cfg(feature = "visual-test")]
mod visual;

use bc_core::{AgentOutcome, RunStatus, ThreadId};
use bc_engine::{
    EngineHandle, Event, Modes, PermissionOption, PermissionRequest, Profile, Session, SessionPlan,
    StoredRun, ThreadInfo, Workdir,
};
use gpui_kit::component::{
    TitleBar,
    input::{InputEvent, TextareaState},
    message_scroller::MessageScrollerState,
    text::TextViewState,
};
use gpui_kit::*;
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
};

actions!(better_code, [NewChat, OpenFolder]);

/// What the application found on disk before opening the window.
pub struct Startup {
    pub threads: Vec<ThreadInfo>,
    /// Shown above the conversation, e.g. when history cannot be saved.
    pub warning: Option<String>,
}

pub fn run(engine: EngineHandle, profiles: &'static [Profile], startup: Startup) {
    gpui_kit::application()
        .with_assets(assets::Assets)
        .run(move |cx| {
            gpui_kit::init(cx);
            theme::apply(true, cx);
            let (new, open) = if cfg!(target_os = "macos") {
                ("cmd-n", "cmd-o")
            } else {
                ("ctrl-n", "ctrl-o")
            };
            cx.bind_keys([
                KeyBinding::new(new, NewChat, None),
                KeyBinding::new(open, OpenFolder, None),
            ]);
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                    None,
                    size(px(1120.), px(750.)),
                    cx,
                ))),
                window_min_size: Some(size(px(780.), px(540.))),
                ..TitleBar::window_options()
            };
            let opening = gpui_kit::open_window(options, cx, move |window, cx| {
                window.set_window_title("Better Code");
                let view = cx.new(|cx| Workspace::new(engine, profiles, startup, window, cx));
                #[cfg(feature = "visual-test")]
                visual::capture(&view, window);
                view
            });
            cx.spawn(async move |_| {
                opening.await.expect("Better Code window");
            })
            .detach();
            cx.activate(true);
        });
}

struct Turn {
    question: String,
    answer: Entity<TextViewState>,
    plain: String,
    permissions: Vec<Asked>,
    notice: Option<String>,
    /// First turn of a new agent session in a thread that already has turns.
    fresh_session: bool,
}

/// A permission card. Buttons stay active until the user picks an option or the
/// agent's request ends (answered, cancelled by Stop, or the turn finished).
struct Asked {
    id: u64,
    title: String,
    options: Vec<PermissionOption>,
    /// Present while the agent waits; `None` for cards read from history.
    live: Option<PermissionRequest>,
    /// Label of the chosen option and whether it allowed the tool.
    choice: Option<(String, bool)>,
    done: bool,
}

impl Asked {
    fn waiting(&self) -> bool {
        self.live.is_some() && !self.done && self.choice.is_none()
    }
}

fn outcome_notice(status: RunStatus, empty: bool) -> Option<String> {
    match status {
        RunStatus::Finished(AgentOutcome::Completed) if empty => {
            Some("Agent zakończył turę bez tekstu.".into())
        }
        RunStatus::Finished(AgentOutcome::Completed) => None,
        RunStatus::Finished(AgentOutcome::Cancelled) => Some("Zatrzymano.".into()),
        RunStatus::Finished(AgentOutcome::Failed) => {
            Some("Agent przerwał odpowiedź lub osiągnął limit.".into())
        }
        RunStatus::Running | RunStatus::Cancelling | RunStatus::Interrupted => Some(
            "Przerwano: agent lub aplikacja zakończyli pracę przed końcem odpowiedzi. \
             Wiadomość nie zostanie wysłana ponownie."
                .into(),
        ),
    }
}

impl Turn {
    fn new(question: String, cx: &mut App) -> Self {
        Self {
            question,
            answer: cx.new(|cx| TextViewState::markdown("", cx).selectable(true)),
            plain: String::new(),
            permissions: Vec::new(),
            notice: None,
            fresh_session: false,
        }
    }

    fn stored(run: StoredRun, cx: &mut App) -> Self {
        let answer = run.answer;
        Self {
            question: run.prompt,
            answer: cx.new(|cx| TextViewState::markdown(&answer, cx).selectable(true)),
            notice: outcome_notice(run.status, answer.is_empty()),
            plain: answer,
            permissions: run
                .permissions
                .into_iter()
                .map(|p| Asked {
                    id: p.id,
                    title: p.title,
                    options: Vec::new(),
                    live: None,
                    choice: p.choice,
                    done: true,
                })
                .collect(),
            fresh_session: false,
        }
    }

    fn close_permissions(&mut self) {
        for asked in &mut self.permissions {
            asked.done = true;
        }
    }
}

/// Saved turns of a thread opened from history.
enum History {
    /// New thread, or turns already shown.
    Ready,
    NotLoaded,
    Loading(#[allow(dead_code)] Task<()>),
    Failed(String),
}

struct Chat {
    key: usize,
    thread: ThreadId,
    /// Project folder the agent works in; `None` for the thread's own directory.
    project: Option<PathBuf>,
    /// Agent session to resume on the next connection.
    agent_session: Option<String>,
    /// Last activity, for the sidebar.
    updated_at: Option<bc_engine::Millis>,
    /// Title from the database until the turns are loaded.
    saved_title: Option<String>,
    history: History,
    profile: Profile,
    model: Option<String>,
    /// Agent mode for this thread: the one in effect, or the one to switch to
    /// when the next session opens.
    mode: Option<String>,
    /// Modes the connected agent offers.
    modes: Option<Modes>,
    mode_error: Option<String>,
    session: Option<Session>,
    turns: Vec<Turn>,
    draft: String,
    scroll: Entity<MessageScrollerState>,
    listener: Option<Task<()>>,
    error: Option<String>,
}

impl Chat {
    fn new(key: usize, profile: Profile, cx: &mut App) -> Self {
        Self {
            key,
            thread: EngineHandle::new_thread_id(),
            project: None,
            agent_session: None,
            updated_at: None,
            saved_title: None,
            history: History::Ready,
            profile,
            model: None,
            mode: None,
            modes: None,
            mode_error: None,
            session: None,
            turns: Vec::new(),
            draft: String::new(),
            scroll: cx.new(|cx| MessageScrollerState::new(0, cx)),
            listener: None,
            error: None,
        }
    }

    fn saved(key: usize, info: ThreadInfo, profile: Profile, cx: &mut App) -> Self {
        Self {
            thread: info.id,
            project: info.project,
            agent_session: info.agent_session,
            mode: info.mode,
            model: info.model,
            updated_at: Some(info.updated_at),
            saved_title: Some(info.title),
            history: History::NotLoaded,
            ..Self::new(key, profile, cx)
        }
    }

    fn folder_name(&self) -> Option<String> {
        let project = self.project.as_ref()?;
        Some(project.file_name().map_or_else(
            || project.display().to_string(),
            |name| name.to_string_lossy().into_owned(),
        ))
    }

    /// Has turns, shown or not yet loaded.
    fn started(&self) -> bool {
        !self.turns.is_empty() || !matches!(self.history, History::Ready)
    }

    fn title(&self) -> String {
        if let Some(title) = &self.saved_title {
            return title.clone();
        }
        self.turns.first().map_or_else(
            || "Nowa rozmowa".into(),
            |turn| {
                turn.question
                    .lines()
                    .next()
                    .unwrap_or_default()
                    .chars()
                    .take(80)
                    .collect()
            },
        )
    }

    fn busy(&self) -> bool {
        self.session.as_ref().is_some_and(Session::busy)
    }

    /// Whether the mode can change now: before the session opens (applied when
    /// it does) or between turns of an open one.
    fn mode_editable(&self) -> bool {
        match &self.session {
            None => true,
            Some(session) if session.closed() => true,
            Some(session) => session.ready() && !session.busy() && !session.switching(),
        }
    }

    /// The mode shown in the composer.
    fn current_mode(&self) -> Option<&str> {
        match &self.modes {
            Some(modes) if self.session.as_ref().is_some_and(|s| !s.closed()) => {
                Some(&modes.current)
            }
            _ => self.mode.as_deref(),
        }
    }

    fn status(&self) -> &'static str {
        let Some(session) = &self.session else {
            return "Sesja tymczasowa";
        };
        if self.error.is_some() {
            return "Rozłączono";
        }
        if !session.ready() {
            return "Łączenie…";
        }
        if session
            .current()
            .is_some_and(|r| r.status == RunStatus::Cancelling)
        {
            return "Zatrzymywanie…";
        }
        if self.waiting_for_user() {
            "Czeka na Twoją decyzję"
        } else if self.busy() {
            "Odpowiada…"
        } else {
            "Połączono"
        }
    }

    /// Forwards the user's choice for one permission card.
    fn answer(&mut self, turn: usize, card: usize, option: usize, cx: &mut App) {
        let Some(asked) = self
            .turns
            .get_mut(turn)
            .and_then(|turn| turn.permissions.get_mut(card))
            .filter(|asked| asked.waiting())
        else {
            return;
        };
        let (Some(live), Some(option)) = (&asked.live, asked.options.get(option)) else {
            return;
        };
        if live.answer(&option.id) {
            asked.choice = Some((option.label.clone(), option.kind.allows()));
        } else {
            asked.done = true;
        }
        self.scroll
            .update(cx, |s, cx| s.remeasure_items(turn..turn + 1, cx));
    }

    fn waiting_for_user(&self) -> bool {
        self.busy()
            && self
                .turns
                .last()
                .is_some_and(|turn| turn.permissions.iter().any(Asked::waiting))
    }

    fn stop(&mut self, cx: &mut App) {
        if let Some(session) = self.session.as_mut() {
            session.stop();
            if !session.busy()
                && let Some(turn) = self.turns.last_mut()
            {
                turn.notice = Some("Zatrzymano przed wysłaniem.".into());
                self.scroll.update(cx, |s, cx| s.remeasure(cx));
            }
        }
    }

    fn receive(&mut self, event: Event, cx: &mut App) {
        let Some(session) = &mut self.session else {
            return;
        };
        if !session.apply(&event) {
            return;
        }
        match &event {
            Event::ModeChanged(id) => {
                if let Some(modes) = &mut self.modes {
                    modes.current = id.clone();
                }
                self.mode = Some(id.clone());
                self.mode_error = None;
                return;
            }
            Event::ModeFailed(reason) => {
                self.mode_error = Some(reason.clone());
                return;
            }
            Event::Ready(info) => {
                self.modes = info.modes.clone();
                if let Some(modes) = &info.modes {
                    if self
                        .mode
                        .as_ref()
                        .is_some_and(|wanted| *wanted != modes.current)
                    {
                        self.mode_error = Some(format!(
                            "Agent nie oferuje już wybranego trybu. Działa w trybie {}.",
                            modes
                                .get(&modes.current)
                                .map_or(&modes.current, |c| &c.name)
                        ));
                    }
                    self.mode = Some(modes.current.clone());
                }
            }
            _ => {}
        }
        let count = self.turns.len();
        let Some(turn) = self.turns.last_mut() else {
            return;
        };
        match event {
            Event::Text(_, text) => {
                turn.plain.push_str(&text);
                turn.answer.update(cx, |s, cx| s.push_str(&text, cx));
            }
            Event::PermissionRequested(_, request) => turn.permissions.push(Asked {
                id: request.id,
                title: request.title.clone(),
                options: request.options.clone(),
                live: Some(request),
                choice: None,
                done: false,
            }),
            Event::PermissionResolved(_, id, _) => {
                if let Some(asked) = turn.permissions.iter_mut().find(|a| a.id == id) {
                    asked.done = true;
                }
            }
            Event::Disconnected(reason) => {
                turn.close_permissions();
                if session
                    .current()
                    .is_some_and(|run| run.status == RunStatus::Interrupted)
                    && turn.notice.is_none()
                {
                    turn.notice = outcome_notice(RunStatus::Interrupted, false);
                }
                self.error = Some(reason);
            }
            Event::Finished(_, outcome) => {
                turn.close_permissions();
                turn.notice = outcome_notice(RunStatus::Finished(outcome), turn.plain.is_empty());
            }
            Event::Ready(info) => {
                self.model = info.model;
                self.agent_session = Some(info.session);
                // The pending turn is the first one this agent session sees.
                turn.fresh_session = !info.resumed && count > 1;
            }
            Event::Started(_) | Event::ModeChanged(_) | Event::ModeFailed(_) => {}
        }
        self.scroll.update(cx, |s, cx| {
            s.remeasure_items(count - 1..count, cx);
        });
    }
}

struct Workspace {
    engine: EngineHandle,
    profiles: &'static [Profile],
    warning: Option<String>,
    chats: Vec<Chat>,
    active: usize,
    next_key: usize,
    /// Last mode list each agent reported, to choose a mode before connecting.
    modes_seen: HashMap<&'static str, Modes>,
    /// Mode the user last chose for each agent; new chats start in it.
    preferred: HashMap<&'static str, String>,
    /// Sidebar groups (by project folder, `None` for chats without one) shown folded.
    collapsed: HashSet<Option<PathBuf>>,
    /// Icon file found in each project folder, if any.
    project_icons: RefCell<HashMap<PathBuf, Option<PathBuf>>>,
    /// Render test only: show the mode menu open.
    open_mode_menu: bool,
    input: Entity<TextareaState>,
    _subscription: Subscription,
}

impl Workspace {
    fn new(
        engine: EngineHandle,
        profiles: &'static [Profile],
        startup: Startup,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(3, 8)
                .submit_on_enter(true)
                .placeholder("Napisz wiadomość…")
        });
        input.update(cx, |s, cx| s.focus(window, cx));
        let subscription =
            cx.subscribe_in(&input, window, |this, _, event: &InputEvent, window, cx| {
                if let InputEvent::PressEnter { .. } = event {
                    this.send(window, cx);
                }
                cx.notify();
            });
        // The sidebar lists the last chat first: oldest saved thread, ..., newest,
        // then a fresh chat on top.
        // The newest thread of each agent says which mode the user last kept.
        let mut preferred = HashMap::new();
        for info in &startup.threads {
            if let (Some(profile), Some(mode)) =
                (profiles.iter().find(|p| p.name == info.profile), &info.mode)
            {
                preferred
                    .entry(profile.name)
                    .or_insert_with(|| mode.clone());
            }
        }
        let mut chats: Vec<Chat> = startup
            .threads
            .into_iter()
            .rev()
            .enumerate()
            .map(|(key, info)| {
                let profile = profiles
                    .iter()
                    .copied()
                    .find(|p| p.name == info.profile)
                    .unwrap_or(profiles[0]);
                Chat::saved(key, info, profile, cx)
            })
            .collect();
        let key = chats.len();
        let mut fresh = Chat::new(key, profiles[0], cx);
        fresh.mode = preferred.get(profiles[0].name).cloned();
        chats.push(fresh);
        Self {
            engine,
            profiles,
            warning: startup.warning,
            active: chats.len() - 1,
            next_key: key + 1,
            chats,
            modes_seen: HashMap::new(),
            preferred,
            collapsed: HashSet::new(),
            project_icons: RefCell::default(),
            open_mode_menu: false,
            input,
            _subscription: subscription,
        }
    }

    /// Reads the saved turns of the chat at `index` once.
    fn load(&mut self, index: usize, cx: &mut Context<Self>) {
        let chat = &mut self.chats[index];
        if !matches!(chat.history, History::NotLoaded) {
            return;
        }
        let (key, request) = (chat.key, self.engine.history(chat.thread));
        chat.history = History::Loading(cx.spawn(async move |this, cx| {
            let result = request.await;
            let _ = this.update(cx, |this, cx| {
                let Some(chat) = this.chats.iter_mut().find(|c| c.key == key) else {
                    return;
                };
                match result {
                    Ok(runs) => {
                        let mut turns: Vec<Turn> =
                            runs.into_iter().map(|run| Turn::stored(run, cx)).collect();
                        // Anything sent in this window before loading finished comes after.
                        turns.append(&mut chat.turns);
                        chat.turns = turns;
                        chat.saved_title = None;
                        chat.history = History::Ready;
                        let count = chat.turns.len();
                        chat.scroll.update(cx, |s, cx| {
                            s.reset(count, cx);
                            s.scroll_to_end(cx);
                        });
                    }
                    Err(error) => {
                        chat.history =
                            History::Failed(format!("Nie udało się wczytać rozmowy: {error:#}"))
                    }
                }
                cx.notify();
            });
        }));
    }

    fn show(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.chats[self.active].draft = self.input.read(cx).value().to_string();
        self.active = index;
        // The open chat is always visible in the sidebar.
        self.collapsed.remove(&self.chats[index].project);
        self.load(index, cx);
        let draft = self.chats[index].draft.clone();
        self.input.update(cx, |s, cx| {
            s.set_value(draft, window, cx);
            s.focus(window, cx);
        });
        cx.notify();
    }

    fn new_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.chats[self.active].started() && self.input.read(cx).value().trim().is_empty() {
            self.input.update(cx, |s, cx| s.focus(window, cx));
            return;
        }
        let profile = self.chats[self.active].profile;
        self.push_chat(profile, cx);
        self.show(self.chats.len() - 1, window, cx);
    }

    fn push_chat(&mut self, profile: Profile, cx: &mut Context<Self>) {
        let mut chat = Chat::new(self.next_key, profile, cx);
        chat.mode = self.preferred.get(profile.name).cloned();
        self.chats.push(chat);
        self.next_key += 1;
    }

    /// Picks the agent of a chat that has not started yet.
    fn choose_profile(&mut self, index: usize) {
        let profile = self.profiles[index];
        let chat = &mut self.chats[self.active];
        chat.profile = profile;
        chat.mode = self.preferred.get(profile.name).cloned();
        chat.mode_error = None;
    }

    /// Switches the agent mode now, or remembers it for the next session.
    fn choose_mode(&mut self, mode: String, cx: &mut Context<Self>) {
        let chat = &mut self.chats[self.active];
        if !chat.mode_editable() {
            return;
        }
        self.preferred.insert(chat.profile.name, mode.clone());
        chat.mode_error = None;
        match chat.session.as_mut().filter(|s| !s.closed()) {
            Some(session) => {
                if let Err(error) = session.set_mode(mode) {
                    chat.mode_error = Some(format!("{error:#}"));
                }
            }
            None => chat.mode = Some(mode),
        }
        cx.notify();
    }

    /// Modes to offer for the active chat: live ones, else the agent's last list.
    fn mode_list(&self) -> Option<&Modes> {
        let chat = &self.chats[self.active];
        chat.modes
            .as_ref()
            .filter(|_| chat.session.as_ref().is_some_and(|s| !s.closed()))
            .or_else(|| self.modes_seen.get(chat.profile.name))
    }

    /// Asks for a folder and starts a chat whose agent works in it.
    fn open_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Wybierz folder projektu".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = picked.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| {
                this.start_in(path, window, cx);
            });
        })
        .detach();
    }

    fn start_in(&mut self, project: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if self.chats[self.active].started() {
            let profile = self.chats[self.active].profile;
            self.push_chat(profile, cx);
            self.show(self.chats.len() - 1, window, cx);
        }
        self.collapsed.remove(&Some(project.clone()));
        self.chats[self.active].project = Some(project);
        self.input.update(cx, |s, cx| s.focus(window, cx));
        cx.notify();
    }

    fn close(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.chats[index].busy() {
            return;
        }
        if self.chats[index].started() {
            // Hidden from the list; the turns stay in the database.
            let archive = self.engine.archive(self.chats[index].thread);
            cx.background_spawn(async move {
                let _ = archive.await;
            })
            .detach();
        }
        if self.chats.len() == 1 {
            let profile = self.chats[index].profile;
            self.push_chat(profile, cx);
        }
        if self.active == index {
            let next = if index > 0 { index - 1 } else { 1 };
            self.show(next, window, cx);
        }
        self.chats.remove(index);
        if index < self.active {
            self.active -= 1;
        }
        cx.notify();
    }

    fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.input.read(cx).value().trim().to_owned();
        let chat = &mut self.chats[self.active];
        if text.is_empty() || chat.busy() || !matches!(chat.history, History::Ready) {
            return;
        }
        // After a disconnect the next message starts a new agent session.
        if chat.session.as_ref().is_some_and(Session::closed) {
            chat.session = None;
            chat.listener = None;
            chat.error = None;
        }
        if chat.session.is_none() {
            let plan = SessionPlan {
                workdir: chat
                    .project
                    .clone()
                    .map_or(Workdir::Scratch(chat.thread), Workdir::Project),
                resume: chat.agent_session.clone(),
                mode: chat.mode.clone(),
            };
            let (session, mut events) = self.engine.connect(chat.thread, chat.profile, plan);
            chat.session = Some(session);
            let key = chat.key;
            chat.listener = Some(cx.spawn(async move |this, cx| {
                while let Some(event) = events.recv().await {
                    let terminal = matches!(event, Event::Disconnected(_));
                    if this
                        .update(cx, |this, cx| {
                            if let Some(chat) = this.chats.iter_mut().find(|c| c.key == key) {
                                chat.receive(event, cx);
                                while let Ok(event) = events.try_recv() {
                                    chat.receive(event, cx);
                                }
                                if let Some(modes) = &chat.modes {
                                    this.modes_seen.insert(chat.profile.name, modes.clone());
                                }
                                cx.notify();
                            }
                        })
                        .is_err()
                        || terminal
                    {
                        return;
                    }
                }
                let _ = this.update(cx, |this, cx| {
                    if let Some(chat) = this.chats.iter_mut().find(|c| c.key == key) {
                        chat.receive(
                            Event::Disconnected("Utracono połączenie z agentem.".into()),
                            cx,
                        );
                        cx.notify();
                    }
                });
            }));
        }
        if let Err(err) = chat.session.as_mut().unwrap().send(text.clone()) {
            chat.error = Some(err.to_string());
            cx.notify();
            return;
        }
        chat.turns.push(Turn::new(text, cx));
        chat.updated_at = Some(bc_engine::store::now());
        chat.scroll.update(cx, |s, cx| {
            s.append(1, cx);
            s.scroll_to_end(cx);
        });
        self.input.update(cx, |s, cx| {
            s.set_value("", window, cx);
            s.focus(window, cx);
        });
        cx.notify();
    }
}

/// Compact age for the sidebar: "teraz", "5 min", "3 h", "2 d", "3 tyg.",
/// "5 mies.", "2 l.".
fn ago(at: bc_engine::Millis) -> String {
    let minutes = (bc_engine::store::now() - at).max(0) / 60_000;
    match minutes {
        0 => "teraz".into(),
        1..60 => format!("{minutes} min"),
        60..1440 => format!("{} h", minutes / 60),
        1440..10080 => format!("{} d", minutes / 1440),
        10080..43200 => format!("{} tyg.", minutes / 10080),
        43200..525600 => format!("{} mies.", minutes / 43200),
        _ => format!("{} l.", minutes / 525600),
    }
}
