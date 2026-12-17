mod activity;
mod assets;
mod attachments;
mod branches;
mod changes;
mod closing;
mod code;
mod cut;
mod desktop;
mod devices;
mod diff;
mod drafts;
mod editor;
mod failure;
pub use failure::{StartupFailure, show_failure};
mod files;
mod find;
mod fonts;
mod highlight;
mod hints;
mod identity;
mod jump;
mod language;
mod languages;
mod live;
mod menus;
mod names;
mod notices;
mod project;
mod questions;
mod queue;
mod settings;
mod subagents;
mod suggest;
mod terminal;
mod theme;
mod timeline;
pub use desktop::{DesktopOffer, DesktopShortcut};
pub use language::SaveLanguage;
pub use notices::{Notifications, SaveNotifications};
pub use project::{AgentSettings, ProjectFile, SavedPick};
pub use theme::{ImportedTheme, Reloaded, ThemeFiles, Watching};
mod trust;
mod unsaved;
mod updates;
pub use updates::{AppUpdates, SaveMode};
mod usage;
mod view;
#[cfg(feature = "visual-test")]
mod visual;

use activity::{Block, Thought, Used};
use bc_core::{AgentOutcome, RunStatus, ThreadId};
use bc_engine::{
    Choice, ChoiceName, Choices, ColorMode, EngineHandle, Event, ModelPreference, PermissionOption,
    PermissionRequest, Picks, Place, Profile, Session, SessionOptions, SessionPlan, Setting,
    StoredRun, ThreadInfo, ToolCall, Workdir,
};
use bc_i18n::ui as t;
use gpui_kit::component::{
    TitleBar,
    input::{self, InputEvent, InputState, TextareaState},
    message_scroller::MessageScrollerState,
    text::TextViewState,
};
use gpui_kit::*;
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
};
use timeline::{TURN_HEIGHT, Timeline};

actions!(
    better_code,
    [
        NewChat,
        OpenFolder,
        OpenSettings,
        SaveFile,
        ToggleFiles,
        ToggleTerminal,
        RenameChat,
        PinChat,
        Jump,
        FindInChat
    ]
);

/// The code editor has the keyboard.
const EDITOR: &str = "Input && mode == editor";

/// Production B3 icon shared by the title bar and the Linux window.
const APP_ICON: &[u8] = include_bytes!("brand-icon.png");

#[cfg(target_os = "linux")]
fn window_icon() -> std::sync::Arc<image::RgbaImage> {
    std::sync::Arc::new(
        image::load_from_memory_with_format(APP_ICON, image::ImageFormat::Png)
            .expect("embedded Better Code icon")
            .into_rgba8(),
    )
}

/// The new version could not be confirmed. Only the message remains.
struct TrialFailed;
impl Global for TrialFailed {}

/// What the application found on disk before opening the window.
pub struct Startup {
    pub themes: bc_theme::ThemeStore,
    /// Saves the theme choice and reloads theme files; `None` keeps the
    /// choice for this session only.
    pub theme_files: Option<std::sync::Arc<dyn ThemeFiles>>,
    /// The part of `warning` that a correct settings file takes back.
    pub settings_problem: Option<String>,
    /// Saves the language; `None` keeps the choice for this session only.
    pub save_language: Option<SaveLanguage>,
    pub notifications: Notifications,
    /// Saves them; `None` keeps the choice for this session only.
    pub save_notifications: Option<SaveNotifications>,
    /// What new chats start with, from the user's settings.
    pub agents: bc_engine::defaults::UserPicks,
    /// Reads the files of projects and saves the user's part.
    pub agent_settings: Option<std::sync::Arc<dyn AgentSettings>>,
    /// The name Windows knows the application by, the same as its shortcut's.
    pub app_id: String,
    /// The folder Settings → General opens.
    pub log_dir: Option<PathBuf>,
    /// The shortcut on the Windows desktop; `None` hides the option.
    pub desktop: Option<DesktopOffer>,
    pub default_model: Option<ModelPreference>,
    pub threads: Vec<ThreadInfo>,
    /// Messages not sent and files not saved in earlier runs.
    pub drafts: Vec<bc_engine::Draft>,
    pub unsaved: Vec<bc_engine::UnsavedFile>,
    /// Shown above the conversation, e.g. when history cannot be saved.
    pub warning: Option<String>,
    /// Profile names switched off in Settings → Providers.
    pub disabled_providers: Vec<String>,
    /// Display names of choices seen in earlier sessions.
    pub choice_names: Vec<ChoiceName>,
    pub color_mode: ColorMode,
    /// Width of the file panel, when the user changed it.
    pub files_width: Option<u32>,
    /// Simulated devices for the card beside the files; `None` hides it.
    pub devices: Option<std::sync::Arc<dyn bc_devices::Devices>>,
    /// The update coordinator and the mode setting (DSK-03).
    pub updates: AppUpdates,
    /// Commit a trial migration after GPUI draws the first frame.
    pub confirm_startup: Option<Box<dyn FnOnce() -> Result<(), StartupFailure>>>,
    /// Cocoa terminates the process without returning from Application::run.
    #[cfg(target_os = "macos")]
    pub on_terminate: Option<Box<dyn FnOnce()>>,
}

pub fn run(engine: EngineHandle, profiles: &'static [Profile], mut startup: Startup) {
    #[cfg(feature = "visual-test")]
    visual::start_watchdog();
    gpui_kit::application()
        .with_assets(assets::Assets)
        .run(move |cx| {
            gpui_kit::init(cx);
            cx.set_app_identity(&startup.app_id, "Better Code");
            #[cfg(target_os = "macos")]
            {
                // GPUI polls these futures after releasing all windows. Do the
                // handover in one poll so the quit timeout cannot cut it short.
                let mut shutdown = startup.on_terminate.take();
                cx.on_app_quit(move |_| {
                    let shutdown = shutdown.take();
                    async move {
                        if let Some(shutdown) = shutdown {
                            shutdown();
                        }
                    }
                })
                .detach();
            }
            theme::install(&startup.themes, cx);
            theme::follow(startup.color_mode, cx.window_appearance(), cx);
            code::install(cx);
            editor::install(cx);
            files::pdf::install(cx);
            cx.set_global(hints::Languages::default());
            hints::Languages::load(&engine, cx);
            let (new, open, settings, files, save) = if cfg!(target_os = "macos") {
                ("cmd-n", "cmd-o", "cmd-,", "cmd-shift-e", "cmd-s")
            } else {
                ("ctrl-n", "ctrl-o", "ctrl-,", "ctrl-shift-e", "ctrl-s")
            };
            // As in VS Code.
            let (hover, back, arguments) = if cfg!(target_os = "macos") {
                ("cmd-k cmd-i", "ctrl--", "cmd-shift-space")
            } else {
                ("ctrl-k ctrl-i", "alt-left", "ctrl-shift-space")
            };
            let (rename, pin, jump, find, terminal) = if cfg!(target_os = "macos") {
                ("cmd-shift-r", "cmd-shift-p", "cmd-k", "cmd-f", "cmd-j")
            } else {
                ("ctrl-shift-r", "ctrl-shift-p", "ctrl-k", "ctrl-f", "ctrl-j")
            };
            cx.bind_keys([
                KeyBinding::new(rename, RenameChat, None),
                KeyBinding::new(pin, PinChat, None),
                KeyBinding::new(jump, Jump, None),
                KeyBinding::new(find, FindInChat, None),
                KeyBinding::new(terminal, ToggleTerminal, None),
                KeyBinding::new(new, NewChat, None),
                KeyBinding::new(open, OpenFolder, None),
                KeyBinding::new(settings, OpenSettings, None),
                KeyBinding::new(files, ToggleFiles, None),
                KeyBinding::new(save, SaveFile, None),
                KeyBinding::new("f12", input::GoToDefinition, Some(EDITOR)),
                KeyBinding::new(hover, input::ShowHover, Some(EDITOR)),
                KeyBinding::new(back, hints::GoBack, Some(EDITOR)),
                KeyBinding::new("ctrl-space", input::ShowCompletions, Some(EDITOR)),
                KeyBinding::new(arguments, hints::ShowSignature, Some(EDITOR)),
                KeyBinding::new("shift-f12", hints::FindUsages, Some(EDITOR)),
                KeyBinding::new("f2", hints::Rename, Some(EDITOR)),
            ]);
            // After the keys of the window: of two equal bindings the later one wins.
            terminal::install(cx);
            devices::install(cx);
            if cfg!(target_os = "macos") {
                menus::install(cx);
            }
            cx.on_window_closed(|cx, _| {
                // After a failed trial the message window is still opening.
                if cx.windows().is_empty() && !cx.has_global::<TrialFailed>() {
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
                #[cfg(target_os = "linux")]
                icon: Some(window_icon()),
                ..TitleBar::window_options()
            };
            let opening = gpui_kit::open_window(options, cx, move |window, cx| {
                window.set_window_title("Better Code");
                // GPUI draws the initial frame synchronously inside open_window.
                // Its deferred effects run before the next input event.
                if let Some(confirm) = startup.confirm_startup.take() {
                    window.defer(cx, move |window, cx| {
                        if let Err(failure) = confirm() {
                            // Never admit writes to an unconfirmed database.
                            cx.set_global(TrialFailed);
                            // Only macOS keeps running without a window.
                            cx.set_quit_mode(QuitMode::Explicit);
                            window.remove_window();
                            failure::open(failure, cx);
                        }
                    });
                }
                let ask_desktop = startup.desktop.as_ref().is_some_and(|offer| offer.ask);
                let view = cx.new(|cx| Workspace::new(engine, profiles, startup, window, cx));
                if ask_desktop {
                    let view = view.clone();
                    window.defer(cx, move |window, cx| {
                        view.update(cx, |this, cx| this.ask_desktop_shortcut(window, cx));
                    });
                }
                unsaved::guard(&view, window, cx);
                #[cfg(feature = "visual-test")]
                visual::capture(&view, window, cx);
                view
            });
            cx.spawn(async move |_| {
                opening.await.expect("Better Code window");
            })
            .detach();
            cx.activate(true);
        });
}

#[derive(Default)]
struct Turn {
    usage: bc_engine::usage::RunUsage,
    question: String,
    attachments: Vec<bc_engine::Attachment>,
    /// The answer, split where a tool call or a question came in between.
    parts: Vec<Part>,
    plain: String,
    tools: Vec<Used>,
    thoughts: Vec<Thought>,
    permissions: Vec<Asked>,
    notice: Option<TurnNotice>,
    /// First turn of a new agent session in a thread that already has turns.
    fresh_session: bool,
    /// Long outputs and diffs the user opened in full.
    shown_whole: HashSet<usize>,
    /// The user opened or folded something in it.
    touched: bool,
    run: Option<bc_core::RunId>,
    /// What it changed in the project, when that was recorded.
    checkpoint: Option<bc_engine::Checkpoint>,
    marks: find::Marks,
}

/// A stretch of the answer, from byte `start` to the next part.
struct Part {
    start: usize,
    text: Entity<TextViewState>,
}

impl Part {
    fn new(start: usize, text: &str, cx: &mut App) -> Self {
        Self {
            start,
            text: cx.new(|cx| TextViewState::markdown(text, cx).selectable(true)),
        }
    }
}

/// What a turn shows, top to bottom: indexes into its parts, tools, thoughts
/// and cards.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Piece {
    Text(usize),
    Tool(usize),
    Thought(usize),
    Asked(usize),
    /// A group of subagents, see [`subagents::Groups`].
    Subagents(usize),
}

/// Interleaves the text parts, given by their start offsets, with the items.
fn sequence(starts: &[usize], end: usize, mut items: Vec<(Place, Piece)>) -> Vec<Piece> {
    items.sort_by_key(|(place, _)| *place);
    let mut items = items.into_iter().peekable();
    let mut pieces = Vec::new();
    for (i, start) in starts.iter().enumerate() {
        while let Some((_, piece)) = items.next_if(|(place, _)| place.at <= *start) {
            pieces.push(piece);
        }
        if starts.get(i + 1).copied().unwrap_or(end) > *start {
            pieces.push(Piece::Text(i));
        }
    }
    pieces.extend(items.map(|(_, piece)| piece));
    pieces
}

/// A permission card. Buttons stay active until the user picks an option or the
/// agent's request ends (answered, cancelled by Stop, or the turn finished).
struct Asked {
    subagent: Option<bc_engine::SubagentId>,
    id: u64,
    title: String,
    place: Place,
    /// The change the user is asked to approve; empty for cards from history,
    /// whose tool row holds it.
    blocks: Vec<Block>,
    options: Vec<PermissionOption>,
    /// Present while the agent waits; `None` for cards read from history.
    live: Option<PermissionRequest>,
    /// Label of the chosen option and whether it allowed the tool.
    /// For a question, the answers and whether the user gave any.
    choice: Option<(String, bool)>,
    done: bool,
    /// The agent asked a question, not for permission.
    question: bool,
    /// Present while that question waits.
    form: Option<questions::Form>,
}

impl Asked {
    fn waiting(&self) -> bool {
        (self.live.is_some() || self.form.is_some()) && !self.done && self.choice.is_none()
    }

    /// A subagent's request can outlast the turn.
    fn by_subagent(&self) -> bool {
        self.subagent.is_some()
    }

    /// The agent has its answer; the tool's arguments go with the request.
    fn close(&mut self) {
        self.live = None;
        self.form = None;
        self.done = true;
    }
}

enum TurnNotice {
    Empty,
    Message(fn() -> &'static str),
}

impl TurnNotice {
    fn text(&self) -> &'static str {
        match self {
            Self::Empty => t::finished_without_text(),
            Self::Message(text) => text(),
        }
    }
}

fn outcome_notice(status: RunStatus, empty: bool) -> Option<TurnNotice> {
    Some(match status {
        RunStatus::Finished(AgentOutcome::Completed) if empty => TurnNotice::Empty,
        RunStatus::Finished(AgentOutcome::Completed) => return None,
        RunStatus::Finished(AgentOutcome::Cancelled) => TurnNotice::Message(t::stopped),
        RunStatus::Finished(AgentOutcome::Failed) => TurnNotice::Message(t::agent_failed),
        RunStatus::Running | RunStatus::Cancelling | RunStatus::Interrupted => {
            TurnNotice::Message(t::interrupted)
        }
    })
}

impl Turn {
    fn new(question: String, cx: &mut App) -> Self {
        Self {
            question,
            parts: vec![Part::new(0, "", cx)],
            ..Self::default()
        }
    }

    fn stored(run: StoredRun, cx: &mut App) -> Self {
        let answer = run.answer;
        // Items stored without a place follow the answer.
        let within = |place: Place| Place {
            at: answer.floor_char_boundary(place.at.min(answer.len())),
            ..place
        };
        let tools: Vec<Used> = run
            .tools
            .into_iter()
            .map(|t| Used::new(t.call, within(t.place)))
            .collect();
        let thoughts: Vec<Thought> = run
            .thoughts
            .into_iter()
            .map(|t| Thought::new(t.id, t.text, within(t.place)))
            .collect();
        let permissions: Vec<Asked> = run
            .permissions
            .into_iter()
            .map(|p| Asked {
                subagent: None,
                id: p.id,
                title: p.title,
                place: within(p.place),
                blocks: Vec::new(),
                options: Vec::new(),
                live: None,
                choice: p.choice,
                done: true,
                question: p.question,
                form: None,
            })
            .collect();
        let cuts: std::collections::BTreeSet<usize> = std::iter::once(0)
            .chain(tools.iter().map(|t| t.place.at))
            .chain(thoughts.iter().map(|t| t.place.at))
            .chain(permissions.iter().map(|p| p.place.at))
            .filter(|at| *at == 0 || *at < answer.len())
            .collect();
        let ends = cuts.iter().copied().skip(1).chain([answer.len()]);
        let parts = cuts
            .iter()
            .zip(ends)
            .map(|(&start, end)| Part::new(start, &answer[start..end], cx))
            .collect();
        Self {
            usage: run.usage,
            question: run.prompt,
            attachments: run.attachments,
            parts,
            notice: outcome_notice(run.status, answer.is_empty()),
            plain: answer,
            tools,
            thoughts,
            permissions,
            fresh_session: false,
            shown_whole: HashSet::new(),
            touched: false,
            run: Some(run.id),
            marks: Default::default(),
            checkpoint: run.checkpoint,
        }
    }

    /// The place of an item that happens now, as the store records it.
    fn here(&self) -> Place {
        Place {
            at: self.plain.len(),
            order: (self.tools.len() + self.thoughts.len() + self.permissions.len()) as u32,
        }
    }

    fn push_text(&mut self, text: &str, cx: &mut App) {
        let start = self.plain.len();
        let interrupted = self.parts.last().is_none_or(|part| {
            part.start < start && self.items().any(|(place, _)| place.at == start)
        });
        self.plain.push_str(text);
        if !self.plain.is_empty() && matches!(self.notice, Some(TurnNotice::Empty)) {
            self.notice = None;
        }
        if interrupted {
            self.parts.push(Part::new(start, text, cx));
        } else if let Some(part) = self.parts.last() {
            part.text.update(cx, |s, cx| s.push_str(text, cx));
        }
    }

    fn use_tool(&mut self, call: ToolCall) {
        match self.tools.iter_mut().find(|t| t.call.id == call.id) {
            Some(known) => known.update(call),
            None => {
                let place = self.here();
                self.tools.push(Used::new(call, place));
            }
        }
    }

    fn think(&mut self, id: u32, text: &str, cx: &mut App) {
        match self.thoughts.iter_mut().find(|t| t.id == id) {
            Some(known) => known.push(text, cx),
            None => {
                let place = self.here();
                self.thoughts.push(Thought::new(id, text.to_owned(), place));
            }
        }
    }

    fn ask(&mut self, request: PermissionRequest) {
        self.permissions.push(Asked {
            subagent: request.subagent.clone(),
            id: request.id,
            title: request.title.clone(),
            place: self.here(),
            blocks: Block::all(&request.content),
            options: request.options.clone(),
            live: Some(request),
            choice: None,
            done: false,
            question: false,
            form: None,
        });
    }

    /// Everything but the text, with its place in it.
    fn items(&self) -> impl Iterator<Item = (Place, Piece)> + '_ {
        let tools = self.tools.iter().enumerate();
        let thoughts = self.thoughts.iter().enumerate();
        let asked = self.permissions.iter().enumerate();
        tools
            .map(|(i, tool)| (tool.place, Piece::Tool(i)))
            .chain(thoughts.map(|(i, thought)| (thought.place, Piece::Thought(i))))
            .chain(asked.map(|(i, asked)| (asked.place, Piece::Asked(i))))
    }

    fn pieces(&self) -> Vec<Piece> {
        let starts: Vec<usize> = self.parts.iter().map(|p| p.start).collect();
        sequence(&starts, self.plain.len(), self.items().collect())
    }

    /// The end of the turn; only requests of subagents still wait.
    fn close_permissions(&mut self) {
        for asked in self.permissions.iter_mut().filter(|a| !a.by_subagent()) {
            asked.close();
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
    context: Option<bc_engine::usage::ContextWindow>,
    key: usize,
    thread: ThreadId,
    /// Project folder the agent works in; `None` for the thread's own directory.
    project: Option<PathBuf>,
    /// Agent session to resume on the next connection.
    agent_session: Option<String>,
    /// A preconnected chat may have fallen back to a new session before its next turn.
    fresh_on_send: bool,
    /// Last activity, for the sidebar.
    updated_at: Option<bc_engine::Millis>,
    /// Title from the database of a chat from an earlier run.
    saved_title: Option<String>,
    /// The user's own name, shown instead of any title.
    name: Option<String>,
    /// When it was pinned to the top of the list.
    pinned: Option<bc_engine::Millis>,
    history: History,
    profile: Profile,
    /// Mode, model and effort of this thread: the ones in effect, or the ones
    /// to switch to when the next session opens.
    picks: Picks,
    /// Where they came from, until the first message.
    begun: Option<project::Begun>,
    /// What the connected agent offers.
    options: SessionOptions,
    commands: Vec<bc_engine::AgentCommand>,
    pending_model: Option<ModelPreference>,
    /// Chosen while the agent was still connecting; switched to once it is ready.
    queued_model: Option<ModelPreference>,
    setting_error: Option<String>,
    session: Option<Session>,
    turns: Timeline,
    subagents: subagents::Rows,
    draft: String,
    tray: attachments::Tray,
    queue: queue::ChatQueue,
    scroll: Entity<MessageScrollerState>,
    /// Width of the conversation in the last frame.
    width: std::rc::Rc<std::cell::Cell<Pixels>>,
    /// The width changed in the last frame, see `Workspace::keep_place`.
    rewrapped: std::rc::Rc<std::cell::Cell<bool>>,
    listener: Option<Task<()>>,
    error: Option<String>,
}

impl Chat {
    fn new(key: usize, profile: Profile, cx: &mut App) -> Self {
        Self {
            key,
            context: None,
            thread: EngineHandle::new_thread_id(),
            project: None,
            agent_session: None,
            fresh_on_send: false,
            updated_at: None,
            saved_title: None,
            name: None,
            pinned: None,
            history: History::Ready,
            profile,
            picks: Picks::default(),
            begun: None,
            options: SessionOptions::default(),
            commands: Vec::new(),
            pending_model: None,
            queued_model: None,
            setting_error: None,
            session: None,
            turns: Timeline::default(),
            subagents: Default::default(),
            draft: String::new(),
            tray: Default::default(),
            queue: Default::default(),
            scroll: cx.new(|cx| {
                MessageScrollerState::new(0, cx).with_uniform_item_height(px(TURN_HEIGHT))
            }),
            width: Default::default(),
            rewrapped: Default::default(),
            listener: None,
            error: None,
        }
    }

    fn saved(key: usize, info: ThreadInfo, profile: Profile, cx: &mut App) -> Self {
        Self {
            context: info.context,
            thread: info.id,
            project: info.project,
            agent_session: info.agent_session,
            picks: info.picks,
            updated_at: Some(info.updated_at),
            saved_title: Some(info.title),
            name: info.name,
            pinned: info.pinned,
            history: History::NotLoaded,
            ..Self::new(key, profile, cx)
        }
    }

    /// Where the agent works.
    fn workdir(&self) -> Workdir {
        let project = self.project.clone();
        project.map_or(Workdir::Scratch(self.thread), Workdir::Project)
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
        if let Some(title) = self.name.as_ref().or(self.saved_title.as_ref()) {
            return title.clone();
        }
        let draft = self.draft.trim().lines().next();
        self.turns.get(0).map_or_else(
            || match draft {
                Some(line) => line.chars().take(80).collect(),
                None => t::new_chat().into(),
            },
            |turn| {
                let line = turn.question.lines().next();
                let name = || turn.attachments.first().map(|a| a.name.as_str());
                let title = line.or_else(name).unwrap_or_default();
                title.chars().take(80).collect()
            },
        )
    }

    fn busy(&self) -> bool {
        self.session.as_ref().is_some_and(Session::busy)
    }

    /// Closing a chat would also stop work continuing between prompts.
    fn working(&self) -> bool {
        self.busy()
            || self
                .session
                .as_ref()
                .is_some_and(Session::subagents_working)
            || self.waiting_for_user()
    }

    /// Whether settings can change now: before the session opens (applied when
    /// it does) or between turns of an open one.
    fn settings_editable(&self) -> bool {
        match &self.session {
            None => true,
            Some(session) if session.closed() => true,
            Some(session) => session.ready() && !session.busy() && !session.switching(),
        }
    }

    fn connected(&self) -> bool {
        self.session.as_ref().is_some_and(|s| !s.closed())
    }

    fn connecting(&self) -> bool {
        self.session
            .as_ref()
            .is_some_and(|s| !s.closed() && !s.ready())
    }

    fn reset_connection(&mut self) {
        self.listener = None;
        self.session = None;
        self.options = SessionOptions::default();
        self.commands = Vec::new();
        self.pending_model = None;
        self.queued_model = None;
        self.setting_error = None;
        self.error = None;
        self.fresh_on_send = false;
    }

    /// The value shown in the composer: the one in effect, else the one to apply.
    fn current(&self, setting: Setting) -> Option<&str> {
        match self.options.get(setting) {
            Some(choices) if self.connected() => Some(&choices.current),
            _ => self.picks.get(setting),
        }
    }

    /// The model shown in the header and sidebar.
    fn model(&self) -> Option<&str> {
        self.current(Setting::Model)
    }

    fn status(&self) -> &'static str {
        let Some(session) = &self.session else {
            return t::temporary_session();
        };
        if self.error.is_some() {
            return t::disconnected();
        }
        if !session.ready() {
            return t::connecting();
        }
        if session
            .current()
            .is_some_and(|r| r.status == RunStatus::Cancelling)
        {
            return t::stopping();
        }
        if self.waiting_for_user() {
            t::waiting_for_you()
        } else if self.working() {
            t::answering()
        } else {
            t::connected()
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
        self.turns.waiting_turns().next().is_some()
    }

    fn stop(&mut self, cx: &mut App) {
        if let Some(session) = self.session.as_mut() {
            session.stop();
            if !session.busy()
                && let Some(turn) = self.turns.last_mut()
            {
                turn.notice = Some(TurnNotice::Message(t::stopped_before_sending));
                self.scroll.update(cx, |s, cx| s.remeasure(cx));
            }
        }
    }

    /// What a turn changed. The next one may have begun already.
    fn recorded(
        &mut self,
        checkpoint: bc_engine::Checkpoint,
        current: Option<bc_core::RunId>,
        cx: &mut App,
    ) {
        let current = current == Some(checkpoint.run);
        let last = self.turns.len().checked_sub(1).filter(|_| current);
        if let Some(at) = self.turns.number(checkpoint.run).or(last)
            && let Some(turn) = self.turns.get_mut(at)
        {
            turn.checkpoint = Some(checkpoint);
            self.remeasure(at, cx);
        }
    }

    fn remeasure(&self, at: usize, cx: &mut App) {
        self.scroll
            .update(cx, |s, cx| s.remeasure_items(at..at + 1, cx));
    }

    /// Shows a turn that has just been handed over to be sent.
    fn begin(&mut self, text: String, attachments: Vec<bc_engine::Attachment>, cx: &mut App) {
        let mut turn = Turn::new(text, cx);
        turn.run = self
            .session
            .as_ref()
            .and_then(Session::current)
            .map(|run| run.id);
        turn.attachments = attachments;
        turn.fresh_session = std::mem::take(&mut self.fresh_on_send);
        self.turns.push(turn);
        self.updated_at = Some(bc_engine::store::now());
        self.scroll.update(cx, |s, cx| {
            // A queued message must not pull the user away from what they read.
            let reading = s.is_scrolled_up();
            s.append(1, cx);
            if !reading {
                s.scroll_to_end(cx);
            }
        });
    }

    fn receive(&mut self, event: Event, cx: &mut App) {
        let Some(session) = &mut self.session else {
            return;
        };
        if !session.apply(&event) {
            return;
        }
        if matches!(event, Event::Disconnected(_)) {
            self.queue.resuming = false;
            self.subagents.disconnect();
        }
        match event {
            Event::Subagent(info) => return self.announced(info, cx),
            Event::SubagentActivity(id, activity) => {
                self.subagents.tell(&id, &activity, cx);
                return self.subagents.activity(&id, activity);
            }
            Event::SubagentRead(id, read) => return self.subagents.read(&id, read, cx),
            Event::SubagentReplayed(id, _) => return self.subagents.replayed(&id),
            Event::SubagentPatched(..) => return,
            _ => {}
        }
        match &event {
            Event::Queue(queue) => {
                self.queue.update(queue.clone(), cx);
                return;
            }
            Event::Dequeued(message, queue) => {
                self.queue.update(queue.clone(), cx);
                self.begin(message.text.clone(), message.attachments.clone(), cx);
                return;
            }
            Event::Usage(None, update) => {
                self.context = update.context.or(self.context);
                return;
            }
            Event::Changed(setting, id) => {
                if let Some(choices) = self.options.get_mut(*setting) {
                    choices.current = id.clone();
                }
                self.picks.set(*setting, Some(id.clone()));
                self.setting_error = None;
                return;
            }
            Event::Commands(commands) => {
                self.commands = commands.clone();
                return;
            }
            Event::ChangeFailed(_, reason) => {
                self.setting_error = Some(reason.clone());
                return;
            }
            Event::Options(options) => {
                take_options(&mut self.picks, &mut self.options, options.clone());
                self.setting_error = None;
                return;
            }
            Event::Offered(options) => {
                // The agent's own update: the user's change stays as it was.
                take_options(&mut self.picks, &mut self.options, options.clone());
                return;
            }
            Event::Ready(info) => {
                // Chosen after the session had started to open.
                let queued = self.queued_model.take().filter(|m| {
                    let offered = info.options.model.as_ref();
                    offered.is_some_and(|l| l.current != m.id && l.get(&m.id).is_some())
                });
                // The agent applies the thread's settings it still offers.
                let lost: Vec<String> = Setting::ALL
                    .into_iter()
                    .filter_map(|setting| {
                        let choices = info.options.get(setting)?;
                        if setting == Setting::Model && queued.is_some() {
                            return None;
                        }
                        let wanted = self.picks.get(setting)?;
                        (wanted != choices.current).then(|| {
                            let name = match choices.get(&choices.current) {
                                Some(model) if setting == Setting::Model => {
                                    view::model_name(choices, model)
                                }
                                _ => choices.name_of(&choices.current),
                            };
                            format!("{} {name}", setting_label(setting))
                        })
                    })
                    .collect();
                if !lost.is_empty() {
                    self.setting_error = Some(t::choice_gone(lost.join(", ")));
                }
                take_options(&mut self.picks, &mut self.options, info.options.clone());
                self.context = self.context.filter(|_| info.resumed);
                self.agent_session = Some(info.session.clone());
                if let Some(model) = queued {
                    match session.set(Setting::Model, model.id.clone()) {
                        Ok(()) => self.pending_model = Some(model),
                        Err(error) => self.setting_error = Some(format!("{error:#}")),
                    }
                }
                if session.current().is_none() {
                    self.fresh_on_send = !info.resumed && self.started();
                    return;
                }
            }
            Event::Disconnected(reason) => {
                // A subagent could still ask in any turn, and now nobody listens.
                self.turns.close_requests();
                if session.current().is_none() {
                    self.error = Some(reason.clone());
                    return;
                }
            }
            _ => {}
        }
        let count = self.turns.len();
        let current = session.current().map(|run| run.id);
        if let Event::Checkpoint(checkpoint) = event {
            return self.recorded(checkpoint, current, cx);
        }
        let Some(at) = self.turns.event_turn(&event, current) else {
            return;
        };
        let Some(turn) = self.turns.get_mut(at) else {
            return;
        };
        turn.run = turn.run.or(current);
        match event {
            Event::Usage(_, update) => usage::apply(turn, &mut self.context, update),
            Event::Quota(..) => return,
            Event::Text(_, text) => turn.push_text(&text, cx),
            Event::Thought(_, id, text) => turn.think(id, &text, cx),
            Event::Tool(_, call) => turn.use_tool(call),
            Event::PermissionRequested(run, request) => {
                if let Some(of) = &request.subagent {
                    (self.subagents).asked(of, run, request.id, &request.title, false, cx);
                }
                turn.ask(request);
            }
            Event::QuestionAsked(run, question) => {
                if let Some(of) = &question.subagent {
                    (self.subagents).asked(of, run, question.id, &question.message, true, cx);
                }
                let place = turn.here();
                turn.permissions.push(Asked::question(question, place));
            }
            Event::PermissionResolved(run, id, _) | Event::QuestionResolved(run, id, _) => {
                if let Some(asked) = turn.permissions.iter_mut().find(|a| a.id == id) {
                    asked.close();
                    if let Some(of) = &asked.subagent {
                        (self.subagents).answered(of, run, id, asked.choice.clone(), cx);
                    }
                }
            }
            Event::Disconnected(reason) => {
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
                // The pending turn is the first one this agent session sees.
                turn.fresh_session = !info.resumed && count > 1;
            }
            Event::Started(_)
            | Event::Options(_)
            | Event::Checkpoint(_)
            | Event::Offered(_)
            | Event::Commands(_)
            | Event::Changed(..)
            | Event::Queue(_)
            | Event::Dequeued(..)
            | Event::NotSent(..)
            | Event::Subagent(_)
            | Event::SubagentActivity(..)
            | Event::SubagentPatched(..)
            | Event::SubagentReplayed(..)
            | Event::SubagentRead(..)
            | Event::ChangeFailed(..) => {}
        }
        self.remeasure(at, cx);
    }
}

struct Workspace {
    quotas: bc_engine::usage::Quotas,
    engine: EngineHandle,
    profiles: &'static [Profile],
    warning: Option<String>,
    chats: Vec<Chat>,
    active: usize,
    next_key: usize,
    /// What each agent last offered, to choose settings before connecting.
    options_seen: HashMap<&'static str, SessionOptions>,
    /// Whether each agent takes images, known once it has opened a session.
    images_accepted: HashMap<&'static str, bool>,
    window: AnyWindowHandle,
    /// Models each provider's last session offered, also in earlier runs of the
    /// application. Their `current` value is not used.
    catalogs: HashMap<String, Choices>,
    /// Settings the user last kept for each agent; new chats start with them.
    preferred: HashMap<&'static str, Picks>,
    /// Sidebar groups (by project folder, `None` for chats without one) shown folded.
    collapsed: HashSet<Option<PathBuf>>,
    /// Icon file found in each project folder, if any.
    project_icons: RefCell<HashMap<PathBuf, Option<PathBuf>>>,
    default_model: Option<ModelPreference>,
    /// Names of choices, to label saved picks before a session lists them.
    names: HashMap<(String, Setting, String), String>,
    color_mode: ColorMode,
    /// Browsing a different provider must not replace the active session or draft.
    preview: Option<Chat>,
    open_menu: Option<Setting>,
    /// Filter typed in the model menu.
    model_search: Entity<InputState>,
    input: Entity<TextareaState>,
    /// Profile names switched off (PRV-02): hidden from the composer, no new turns.
    disabled: HashSet<String>,
    settings: settings::Settings,
    /// Settings replaces the conversation pane; the sidebar stays.
    settings_open: bool,
    /// The file panel beside the conversation, for the active chat's folder.
    files_open: bool,
    files: Option<Entity<files::FilePanel>>,
    /// The width the user chose; a small window shows less.
    files_width: f32,
    files_edge: files::EdgeDrag,
    side: subagents::Side,
    /// Takes the place and the width of the file panel.
    device: devices::Card,
    terminal: terminal::Dock,
    /// The sidebar card, Settings → Updates and installing on quit.
    updates: updates::UpdatesUi,
    defaults: project::Defaults,
    notices: notices::Notices,
    drafts: drafts::Drafts,
    suggest: suggest::Suggest,
    renaming: Option<names::Renaming>,
    jump: Option<jump::Jump>,
    find: Option<find::Find>,
    /// Projects with an undo stopped halfway.
    cuts: Vec<PathBuf>,
    _subscriptions: [Subscription; 7],
}

impl Workspace {
    fn new(
        engine: EngineHandle,
        profiles: &'static [Profile],
        mut startup: Startup,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(3, 8)
                .submit_on_enter(true)
                .placeholder(bc_i18n::ui::write_message())
        });
        input.update(cx, |s, cx| s.focus(window, cx));
        let subscription =
            cx.subscribe_in(&input, window, |this, _, event: &InputEvent, window, cx| {
                match event {
                    InputEvent::PressEnter { .. } => this.send(window, cx),
                    InputEvent::Change => {
                        this.draft_changed(cx);
                        this.suggest(cx);
                    }
                    _ => {}
                }
                cx.notify();
            });
        // The sidebar lists the last chat first: oldest saved thread, ..., newest,
        // then a fresh chat on top.
        // The newest thread of each agent says which settings the user last kept.
        let mut preferred = HashMap::new();
        for info in &startup.threads {
            // What the user set for one project must not reach the others.
            let project = info.project.as_ref();
            if project.is_some_and(|project| startup.agents.projects.contains_key(project)) {
                continue;
            }
            if let Some(profile) = profiles.iter().find(|p| p.name == info.profile) {
                preferred
                    .entry(profile.name)
                    .or_insert_with(|| info.picks.clone());
            }
        }
        let model_search =
            cx.new(|cx| InputState::new(window, cx).placeholder(bc_i18n::ui::search_model()));
        let search_subscription = cx.observe(&model_search, |_, _, cx| cx.notify());
        Self::load_quotas(&engine, cx);
        let saved = engine.model_catalogs();
        cx.spawn(async move |this, cx| {
            // Without them the menu waits for the agent, as on a first run.
            let Ok(saved) = saved.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                for catalog in saved {
                    // A session that already reported its list is newer.
                    this.catalogs
                        .entry(catalog.profile)
                        .or_insert_with(|| saved_list(catalog.models));
                }
                cx.notify();
            });
        })
        .detach();
        let waiting = engine.queues();
        cx.spawn(async move |this, cx| {
            // Without them a queue shows when its chat is opened.
            let Ok(waiting) = waiting.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                for (thread, queue) in waiting {
                    if let Some(chat) = this.chats.iter_mut().find(|c| c.thread == thread) {
                        chat.queue.update(queue, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        // The window knows its appearance best; the system can change it any time.
        theme::follow(startup.color_mode, window.appearance(), cx);
        let appearance_subscription = cx.observe_window_appearance(window, |this, window, cx| {
            if this.color_mode == ColorMode::System {
                theme::follow(this.color_mode, window.appearance(), cx);
                cx.notify();
            }
        });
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
        let drafts = drafts::Drafts::new(&startup.drafts);
        let mut begun = Vec::new();
        for draft in std::mem::take(&mut startup.drafts) {
            match chats.iter_mut().find(|chat| chat.thread == draft.thread) {
                Some(chat) => chat.take_draft(draft),
                None => begun.push(draft),
            }
        }
        let unsaved = std::mem::take(&mut startup.unsaved);
        let disabled: HashSet<String> = startup.disabled_providers.into_iter().collect();
        let enabled = |p: &Profile| !disabled.contains(p.name);
        let default_model = startup
            .default_model
            .filter(|m| profiles.iter().any(|p| p.name == m.profile));
        let profile = default_model
            .as_ref()
            .and_then(|m| profiles.iter().find(|p| p.name == m.profile))
            .copied()
            .filter(enabled)
            .or_else(|| chats.last().map(|c| c.profile).filter(enabled))
            .or_else(|| profiles.iter().copied().find(enabled))
            .unwrap_or(profiles[0]);
        let picks = |profile: Profile| {
            let model = default_model
                .as_ref()
                .filter(|model| model.profile == profile.name);
            initial_picks(preferred.get(profile.name), model)
        };
        // Messages begun in new chats come back; the last one is open.
        for draft in begun {
            let own = profiles.iter().find(|p| p.name == draft.profile).copied();
            let own = own.filter(enabled).unwrap_or(profile);
            let mut chat = Chat::begun(chats.len(), draft, own, cx);
            chat.picks = picks(own);
            chats.push(chat);
        }
        if chats.last().is_none_or(Chat::started) {
            let mut fresh = Chat::new(chats.len(), profile, cx);
            fresh.picks = picks(profile);
            chats.push(fresh);
        }
        let active = chats.len() - 1;
        let draft = std::mem::take(&mut chats[active].draft);
        if !draft.is_empty() {
            input.update(cx, |s, cx| s.set_value(draft, window, cx));
        }
        let mut this = Self {
            engine,
            profiles,
            quotas: Default::default(),
            warning: startup.warning,
            active,
            next_key: chats.len(),
            chats,
            options_seen: HashMap::new(),
            images_accepted: HashMap::new(),
            window: window.window_handle(),
            catalogs: HashMap::new(),
            preferred,
            collapsed: HashSet::new(),
            project_icons: RefCell::default(),
            default_model,
            names: startup
                .choice_names
                .into_iter()
                .map(|n| ((n.profile, n.setting, n.id), n.name))
                .collect(),
            preview: None,
            open_menu: None,
            model_search,
            input,
            disabled,
            settings: settings::Settings::new(
                profiles.len(),
                startup.theme_files,
                startup.save_language,
                startup.log_dir,
                startup.desktop.map(|offer| offer.shortcut),
                window,
                cx,
            ),
            updates: updates::UpdatesUi::new(startup.updates, cx),
            settings_open: false,
            files_open: false,
            files: None,
            files_width: startup
                .files_width
                .map_or(files::WIDTH, |width| width as f32),
            files_edge: files::EdgeDrag::default(),
            side: Default::default(),
            device: devices::Card::new(startup.devices),
            terminal: Default::default(),
            color_mode: startup.color_mode,
            notices: notices::Notices::new(startup.notifications, startup.save_notifications),
            defaults: project::Defaults::new(startup.agents, startup.agent_settings),
            drafts,
            suggest: Default::default(),
            renaming: None,
            jump: None,
            find: None,
            cuts: Vec::new(),
            _subscriptions: [
                subscription,
                search_subscription,
                appearance_subscription,
                cx.on_focus_lost(window, |this, window, cx| {
                    // The editor went away with the keyboard: without a focus
                    // no shortcut would work.
                    let editing = this.files_open
                        && this.files.as_ref().is_some_and(|panel| {
                            let document = panel.read(cx).document.as_ref();
                            document.is_some_and(|document| document.open().is_some())
                        });
                    if !this.settings_open && !editing {
                        this.focus_main(window, cx);
                    }
                }),
                cx.observe_window_activation(window, |this, window, cx| {
                    this.follow_activity(window.is_window_active(), cx);
                    if window.is_window_active() && this.settings_open {
                        this.check_after_return(cx);
                    }
                    if window.is_window_active() {
                        this.reread_project(cx);
                    }
                    // Another program may have changed the files meanwhile.
                    if window.is_window_active()
                        && this.files_open
                        && let Some(panel) = &this.files
                    {
                        panel.update(cx, |panel, cx| panel.refresh(cx));
                    }
                }),
                // Without a question: Quit in the Dock, the end of the session.
                cx.on_app_quit(|this, cx| {
                    this.keep_drafts(cx);
                    if let Some(panel) = &this.files {
                        panel.update(cx, |panel, cx| panel.keep_text(cx));
                    }
                    std::future::ready(())
                }),
                cx.on_release(|this, cx| this.keep_drafts(cx)),
            ],
        };
        this.follow_settings(startup.settings_problem, window, cx);
        notices::listen(window, cx);
        // The window can also open behind another one and stay there.
        this.notices.away = !window.is_window_active();
        this.recover(unsaved, window, cx);
        this.find_cuts(cx);
        this
    }

    fn show(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.settings.setup = None;
        self.settings.clear_key(window, cx);
        self.settings_open = false;
        self.preview = None;
        self.open_menu = None;
        self.chats[self.active].draft = self.input.read(cx).value().to_string();
        self.active = index;
        self.chats[index].subagents.leave_main();
        // The open chat is always visible in the sidebar.
        self.collapsed.remove(&self.chats[index].project);
        self.load(index, cx);
        self.close_suggest(cx);
        let draft = std::mem::take(&mut self.chats[index].draft);
        self.input.update(cx, |s, cx| {
            s.set_value(draft, window, cx);
            s.focus(window, cx);
        });
        self.draft_changed(cx);
        cx.notify();
    }

    /// The provider of new chats: the remembered model's, else the active
    /// chat's, else the first enabled one.
    fn default_profile(&self) -> Profile {
        let enabled = |p: &Profile| self.provider_enabled(p.name);
        self.default_model
            .as_ref()
            .and_then(|m| self.profiles.iter().find(|p| p.name == m.profile))
            .copied()
            .filter(enabled)
            .or(Some(self.chats[self.active].profile).filter(enabled))
            .or_else(|| self.profiles.iter().copied().find(enabled))
            .unwrap_or(self.chats[self.active].profile)
    }

    /// Nothing is written or attached yet.
    fn blank(&self, cx: &App) -> bool {
        self.input.read(cx).value().trim().is_empty() && self.chats[self.active].tray.empty()
    }

    fn new_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.chats[self.active].started() && self.blank(cx) {
            self.input.update(cx, |s, cx| s.focus(window, cx));
            return;
        }
        self.push_chat(self.default_profile(), cx);
        self.show(self.chats.len() - 1, window, cx);
    }

    fn picks_for(&self, profile: Profile) -> Picks {
        initial_picks(
            self.preferred.get(profile.name),
            self.default_model
                .as_ref()
                .filter(|m| m.profile == profile.name),
        )
    }

    fn push_chat(&mut self, profile: Profile, cx: &mut Context<Self>) {
        let mut chat = Chat::new(self.next_key, profile, cx);
        chat.picks = self.picks_for(profile);
        self.chats.push(chat);
        self.next_key += 1;
    }

    fn model_chat(&self) -> &Chat {
        self.preview.as_ref().unwrap_or(&self.chats[self.active])
    }

    fn open_models(&mut self, profile: Profile, window: &mut Window, cx: &mut Context<Self>) {
        let active = &self.chats[self.active];
        if active.busy() || active.session.as_ref().is_some_and(Session::switching) {
            return;
        }
        let same = active.profile.name == profile.name;
        if same && (active.started() || active.connected()) {
            self.preview = None;
        } else if self
            .preview
            .as_ref()
            .is_none_or(|c| c.profile.name != profile.name)
        {
            let mut preview = Chat::new(self.next_key, profile, cx);
            self.next_key += 1;
            preview.project = active.project.clone();
            if !active.started() && !active.connected() {
                preview.thread = active.thread;
            }
            preview.begun = active.begun.clone().filter(|_| same);
            preview.picks = if same {
                active.picks.clone()
            } else {
                self.picks_for(profile)
            };
            self.preview = Some(preview);
        }
        self.model_search
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.open_menu = Some(Setting::Model);
        self.connect(cx);
        cx.notify();
    }

    /// The models the menu offers: the session's once it is ready. While it
    /// opens, or after it failed, the ones saved from an earlier session.
    fn model_list(&self) -> Option<&Choices> {
        let chat = self.model_chat();
        if chat.connected() && !chat.connecting() {
            chat.options.model.as_ref()
        } else {
            self.catalogs.get(chat.profile.name)
        }
    }

    fn toggle_menu(
        &mut self,
        setting: Setting,
        open: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if open && self.untrusted().is_some() {
            // The list comes from the agent.
            return self.with_trust(window, cx, move |this, window, cx| {
                this.toggle_menu(setting, true, window, cx);
            });
        }
        if open && setting == Setting::Model {
            // A disabled provider has no catalog; offer the first enabled one.
            let active = self.chats[self.active].profile;
            let profile = Some(active)
                .filter(|p| self.provider_enabled(p.name))
                .or_else(|| {
                    self.profiles
                        .iter()
                        .copied()
                        .find(|p| self.provider_enabled(p.name))
                });
            if let Some(profile) = profile {
                self.open_models(profile, window, cx);
            }
            return;
        }
        if open || self.open_menu == Some(setting) {
            self.preview = None;
            self.open_menu = open.then_some(setting);
            // A chip showing only the saved choice needs the agent's list.
            if open {
                self.connect(cx);
            }
            cx.notify();
        }
    }

    /// System → light → dark → system.
    fn next_color_mode(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mode = match self.color_mode {
            ColorMode::System => ColorMode::Light,
            ColorMode::Light => ColorMode::Dark,
            ColorMode::Dark => ColorMode::System,
        };
        self.set_color_mode(mode, window, cx);
    }

    pub(crate) fn set_color_mode(
        &mut self,
        mode: ColorMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.color_mode = mode;
        theme::follow(self.color_mode, window.appearance(), cx);
        let save = self.engine.remember_color_mode(self.color_mode);
        cx.spawn(async move |this, cx| {
            if let Err(error) = save.await {
                let _ = this.update(cx, |this, cx| {
                    this.warning = Some(t::theme_not_saved(&error));
                    cx.notify();
                });
            }
        })
        .detach();
        cx.notify();
    }

    /// Saves the effort next to the default model, so a new chat shows both
    /// after a restart. An `explicit` change replaces the known one.
    fn keep_effort(
        &mut self,
        profile: &str,
        picks: &Picks,
        explicit: bool,
        cx: &mut Context<Self>,
    ) {
        if let Some(known) = &self.default_model
            && let Some(model) = with_effort(known, profile, picks, explicit)
        {
            self.remember_model(model, cx);
        }
    }

    fn remember_model(&mut self, model: ModelPreference, cx: &mut Context<Self>) {
        let save = self.engine.remember_model(model.clone());
        self.default_model = Some(model);
        cx.spawn(async move |this, cx| {
            if let Err(error) = save.await {
                let _ = this.update(cx, |this, cx| {
                    this.warning = Some(t::model_not_saved(&error));
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// The selected agent owns the new session. Keep an existing conversation intact.
    fn choose(&mut self, setting: Setting, value: String, cx: &mut Context<Self>) {
        if self.open_menu != Some(setting) {
            return;
        }
        self.open_menu = None;
        let mut preference = None;
        if setting == Setting::Model {
            let candidate = self.model_chat();
            // Until the session is ready the choice waits for it.
            if candidate.connected() && !candidate.connecting() && !candidate.settings_editable() {
                self.preview = None;
                return;
            }
            let Some(list) = self.model_list() else {
                return;
            };
            let Some(choice) = list.get(&value) else {
                return;
            };
            preference = Some(ModelPreference {
                profile: candidate.profile.name.to_owned(),
                id: value.clone(),
                label: view::model_name(list, choice).to_owned(),
                // Known once the model is in effect.
                effort: None,
            });
            if let Some(mut preview) = self.preview.take() {
                // The draft goes to the chosen model's chat.
                preview.tray = std::mem::take(&mut self.chats[self.active].tray);
                // Nothing is known yet about one that is still opening.
                if preview.options != SessionOptions::default() {
                    self.options_seen
                        .insert(preview.profile.name, preview.options.clone());
                }
                if self.chats[self.active].started() {
                    self.chats[self.active].draft.clear();
                    self.active = self.chats.len();
                    self.chats.push(preview);
                } else {
                    self.chats[self.active] = preview;
                }
            }
        }
        self.draft_changed(cx);
        let chat = &mut self.chats[self.active];
        let waits = setting == Setting::Model && chat.connecting();
        if !waits && !chat.settings_editable() {
            return;
        }
        chat.setting_error = None;
        // Without a ready session nothing else would save the choice.
        let offline = setting == Setting::Model && (waits || !chat.connected());
        if offline && chat.started() {
            let save = self
                .engine
                .remember_pick(chat.thread, setting, value.clone());
            cx.background_spawn(async move {
                // The session saves it again once it applies it.
                let _ = save.await;
            })
            .detach();
        }
        if waits {
            chat.picks.set(setting, Some(value));
            chat.queued_model = preference.clone();
            self.preferred.insert(chat.profile.name, chat.picks.clone());
            if let Some(model) = preference {
                self.remember_model(model, cx);
            }
        } else if chat.current(setting) == Some(&value) {
            self.preferred.insert(chat.profile.name, chat.picks.clone());
            if let Some(mut model) = preference {
                model.effort = chat.current(Setting::Effort).map(str::to_owned);
                self.remember_model(model, cx);
            }
        } else if let Some(session) = chat.session.as_mut().filter(|s| !s.closed()) {
            match session.set(setting, value) {
                Ok(()) => chat.pending_model = preference,
                Err(error) => chat.setting_error = Some(format!("{error:#}")),
            }
        } else {
            chat.picks.set(setting, Some(value));
            let (profile, picks) = (chat.profile.name, chat.picks.clone());
            self.preferred.insert(profile, picks.clone());
            if let Some(model) = preference {
                self.remember_model(model, cx);
            } else if setting == Setting::Effort {
                self.keep_effort(profile, &picks, true, cx);
            }
        }
        cx.notify();
    }

    /// Choices to offer for the active chat: live ones, else the agent's last list.
    fn choices(&self, setting: Setting) -> Option<&Choices> {
        let chat = &self.chats[self.active];
        if chat.connected() {
            return chat.options.get(setting);
        }
        let seen = self.options_seen.get(chat.profile.name)?;
        if setting == Setting::Effort
            && chat
                .picks
                .model
                .as_deref()
                .is_some_and(|model| seen.model() != Some(model))
        {
            // Effort levels seen for another model may not apply.
            return None;
        }
        seen.get(setting)
    }

    /// Asks for a folder and starts a chat whose agent works in it.
    fn open_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(t::choose_project_folder().into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = picked.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| {
                let to = path.clone();
                this.leave_files(Some(&to), window, cx, |this, window, cx| {
                    this.start_in(path, window, cx);
                });
            });
        })
        .detach();
    }

    fn start_in(&mut self, project: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.settings.setup = None;
        self.settings.clear_key(window, cx);
        self.settings_open = false;
        self.preview = None;
        if self.chats[self.active].started() {
            self.push_chat(self.default_profile(), cx);
            self.show(self.chats.len() - 1, window, cx);
        }
        self.collapsed.remove(&Some(project.clone()));
        let chat = &mut self.chats[self.active];
        if chat.project.as_ref() != Some(&project) {
            chat.reset_connection();
            chat.agent_session = None;
            chat.project = Some(project);
        }
        self.reread_project(cx);
        self.draft_changed(cx);
        self.open_menu = None;
        self.input.update(cx, |s, cx| s.focus(window, cx));
        self.with_trust(window, cx, |_, _, _| ());
        cx.notify();
    }

    /// A chat that works, or has messages it will send, stays in the list.
    fn can_close(&self, index: usize) -> bool {
        let chat = &self.chats[index];
        !chat.working() && !chat.queue_live() && (chat.started() || self.chats.len() > 1)
    }

    fn close(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_close(index) {
            return;
        }
        if self.chats[index].started() {
            self.leave_draft(self.chats[index].thread, cx);
            // Hidden from the list; the turns stay in the database.
            let archive = self.engine.archive(self.chats[index].thread);
            cx.background_spawn(async move {
                let _ = archive.await;
            })
            .detach();
        }
        if self.chats.len() == 1 {
            self.push_chat(self.default_profile(), cx);
        }
        if self.active == index {
            let next = if index > 0 { index - 1 } else { 1 };
            self.show(next, window, cx);
        }
        self.chats.remove(index);
        if index < self.active {
            self.active -= 1;
        }
        self.drop_terminals();
        self.draft_changed(cx);
        cx.notify();
    }

    fn receive(&mut self, key: usize, event: Event, cx: &mut Context<Self>) {
        self.receive_quota(key, &event);
        let event = match event {
            Event::NotSent(run, reason) => return self.not_sent(key, run, reason, cx),
            Event::Ready(info) => {
                let known = self.chats.iter().chain(&self.preview);
                if let Some(chat) = known.into_iter().find(|chat| chat.key == key) {
                    chat.subagents.refresh(chat, &self.engine, cx);
                    self.images_accepted.insert(chat.profile.name, info.images);
                }
                Event::Ready(info)
            }
            event => event,
        };
        if matches!(event, Event::Disconnected(_)) {
            self.reload_queue(key, cx);
        }
        // The agent may have changed files: show them as they are now.
        let touched = match &event {
            Event::Finished(..) => true,
            Event::Tool(_, call) => {
                call.status.finished()
                    && !matches!(
                        call.kind,
                        bc_engine::ToolKind::Read
                            | bc_engine::ToolKind::Search
                            | bc_engine::ToolKind::Think
                            | bc_engine::ToolKind::Fetch
                    )
            }
            _ => false,
        };
        if touched {
            self.refresh_files(key, cx);
        }
        let refresh = matches!(
            event,
            Event::Ready(_) | Event::Options(_) | Event::Offered(_) | Event::Changed(..)
        );
        if let Some(chat) = self.preview.as_mut().filter(|chat| chat.key == key) {
            chat.receive(event, cx);
            if refresh {
                let (profile, options) = (chat.profile, chat.options.clone());
                self.remember_offered(profile, &options, cx);
            }
            return;
        }
        let Some(chat) = self.chats.iter_mut().find(|chat| chat.key == key) else {
            return;
        };
        if matches!(event, Event::Commands(_)) {
            chat.receive(event, cx);
            return self.commands_changed(key, cx);
        }
        let confirmed = matches!(event, Event::Options(_))
            && chat.session.as_ref().is_some_and(Session::switching);
        if matches!(event, Event::ChangeFailed(..) | Event::Disconnected(_)) {
            chat.pending_model = None;
        }
        let news = notices::News::of(&event, chat.working());
        chat.receive(event, cx);
        if refresh {
            self.options_seen
                .insert(chat.profile.name, chat.options.clone());
            // The first session of a provider: new chats start with what it
            // runs, as they do after a restart.
            keep_first(
                self.preferred.entry(chat.profile.name).or_default(),
                &chat.options,
            );
        }
        let named = refresh.then(|| (chat.profile, chat.options.clone()));
        let in_effect = (chat.profile.name, chat.options.current());
        if confirmed {
            self.preferred
                .insert(chat.profile.name, chat.options.current());
            if let Some(model) = chat
                .pending_model
                .take()
                .filter(|m| chat.model() == Some(&m.id))
            {
                self.remember_model(model, cx);
            }
        }
        if refresh {
            self.keep_effort(in_effect.0, &in_effect.1, confirmed, cx);
        }
        if let Some((profile, options)) = named {
            self.remember_offered(profile, &options, cx);
        }
        if let Some(news) = news {
            self.announce(key, news, cx);
        }
    }

    fn chat_folder(&self, chat: &Chat) -> Option<PathBuf> {
        self.engine.folder(&chat.workdir()).ok()
    }

    fn toggle_files(&mut self, cx: &mut Context<Self>) {
        if self.files_open && (self.card().is_some() || self.listing()) {
            // Behind the card: brought to the front first.
            self.files_in_front();
            return cx.notify();
        }
        self.files_open = !self.files_open;
        self.files_in_front();
        self.device.close();
        if !self.files_open
            && let Some(panel) = &self.files
        {
            panel.update(cx, |panel, cx| {
                if !panel.unsaved() && panel.document.as_ref().is_some_and(|d| d.preview.is_some())
                {
                    panel.close(cx);
                }
            });
        }
        if let Some(panel) = &self.files {
            let open = self.files_open;
            panel.update(cx, |panel, cx| {
                panel.set_hidden(!open, cx);
                if open {
                    // Opened again: read the folder as it is now.
                    panel.refresh(cx);
                }
            });
        }
        cx.notify();
    }

    fn keep_files_width(&mut self, cx: &mut Context<Self>) {
        let save = self
            .engine
            .remember_files_width(self.files_width.round() as u32);
        cx.spawn(async move |this, cx| {
            if let Err(error) = save.await {
                let _ = this.update(cx, |this, cx| {
                    this.warning = Some(t::files_width_not_saved(&error));
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// The folders in which an agent works or is about to.
    fn folders_at_work(&self) -> Vec<PathBuf> {
        self.chats
            .iter()
            .filter(|chat| chat.working() || chat.queue_live())
            .filter_map(|chat| self.chat_folder(chat))
            .collect()
    }

    /// The panel shows the active chat's folder.
    fn sync_files(&mut self, cx: &mut Context<Self>) {
        if !self.files_open || self.settings_open {
            return;
        }
        let Some(root) = self.chat_folder(&self.chats[self.active]) else {
            if !self.unsaved(cx) {
                self.files = None;
            }
            return;
        };
        if self
            .files
            .as_ref()
            .is_some_and(|panel| panel.read(cx).root == root)
            // Whatever led here did not ask: the text stays.
            || self.unsaved(cx)
        {
            return;
        }
        let engine = self.engine.clone();
        let window = self.window;
        let panel = cx.new(|cx| files::FilePanel::new(engine, root, window, cx));
        cx.subscribe(&panel, |this, panel, _: &files::Attention, cx| {
            this.files_open = true;
            this.files_in_front();
            this.device.close();
            panel.update(cx, |panel, cx| panel.set_hidden(false, cx));
            this.settings.setup = None;
            this.settings_open = false;
            cx.notify();
        })
        .detach();
        let window = self.window;
        cx.subscribe(&panel, move |_, _, _: &trust::AskTrust, cx| {
            let view = cx.entity();
            cx.defer(move |cx| {
                let _ = window.update(cx, |_, window, cx| {
                    view.update(cx, |this, cx| this.with_trust(window, cx, |_, _, _| ()));
                });
            });
        })
        .detach();
        cx.subscribe(&panel, |this, _, _: &hints::ShowLanguages, cx| {
            this.show_languages(cx);
        })
        .detach();
        cx.subscribe(&panel, |this, panel, undone: &changes::undo::Undone, cx| {
            this.find_cut(panel.read(cx).root.clone(), cx);
            for chat in &mut this.chats {
                let Some(at) = chat.turns.number(undone.0) else {
                    continue;
                };
                let turn = chat.turns.get_mut(at);
                if let Some(checkpoint) = turn.and_then(|turn| turn.checkpoint.as_mut()) {
                    checkpoint.undone = undone.1;
                }
                chat.remeasure(at, cx);
            }
            cx.notify();
        })
        .detach();
        self.files = Some(panel);
    }

    /// Shows the changes of a turn in the file panel.
    fn open_turn(&mut self, key: usize, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.chats[self.active].key != key {
            return;
        }
        let Some(turn) = self.chats[self.active].turns.get(at) else {
            return;
        };
        let Some(checkpoint) = turn.checkpoint.clone() else {
            return;
        };
        let reported = turn
            .tools
            .iter()
            .flat_map(|used| &used.call.content)
            .filter_map(|content| match content {
                bc_engine::ToolContent::Diff { path, .. } => Some(path.replace('\\', "/")),
                bc_engine::ToolContent::Text(_) => None,
            })
            .collect();
        if !self.files_open {
            self.toggle_files(cx);
        }
        self.files_in_front();
        self.sync_files(cx);
        let folder = self.chat_folder(&self.chats[self.active]);
        if let Some(panel) = &self.files {
            panel.update(cx, |panel, cx| {
                // Unsaved text of another project keeps its panel.
                if Some(&panel.root) == folder.as_ref() {
                    panel.open_turn(checkpoint, reported, window, cx);
                }
            });
        }
        cx.notify();
    }

    fn refresh_files(&mut self, key: usize, cx: &mut Context<Self>) {
        let Some(panel) = self.files.clone().filter(|_| self.files_open) else {
            return;
        };
        let Some(folder) = self
            .chats
            .iter()
            .find(|chat| chat.key == key)
            .and_then(|chat| self.chat_folder(chat))
        else {
            return;
        };
        panel.update(cx, |panel, cx| {
            if panel.root == folder {
                panel.refresh(cx);
            }
        });
    }

    /// Updates the menu cache and remembers the names of the values in effect.
    fn remember_offered(
        &mut self,
        profile: Profile,
        options: &SessionOptions,
        cx: &mut Context<Self>,
    ) {
        if let Some(list) = options.model.as_ref().filter(|l| !l.choices.is_empty())
            && self
                .catalogs
                .get(profile.name)
                .is_none_or(|known| known.choices != list.choices)
        {
            self.catalogs
                .insert(profile.name.to_owned(), saved_list(list.choices.clone()));
        }
        let mut changed = Vec::new();
        for setting in Setting::ALL {
            let Some(list) = options.get(setting) else {
                continue;
            };
            let Some(choice) = list.get(&list.current) else {
                continue;
            };
            let name = match setting {
                Setting::Model => view::model_name(list, choice),
                _ => view::short_name(list, &choice.name),
            }
            .to_owned();
            let key = (profile.name.to_owned(), setting, choice.id.clone());
            if self.names.get(&key) != Some(&name) {
                self.names.insert(key, name.clone());
                changed.push(ChoiceName {
                    profile: profile.name.to_owned(),
                    setting,
                    id: choice.id.clone(),
                    name,
                });
            }
        }
        if !changed.is_empty() {
            let save = self.engine.remember_choice_names(changed);
            // A lost label is cosmetic: the next session brings it again.
            cx.background_spawn(async move {
                let _ = save.await;
            })
            .detach();
        }
    }

    /// Opening a picker and sending the first prompt use the same ACP session.
    fn connect(&mut self, cx: &mut Context<Self>) {
        if self.untrusted().is_some() {
            return;
        }
        let chat = self
            .preview
            .as_mut()
            .unwrap_or(&mut self.chats[self.active]);
        if chat.session.as_ref().is_some_and(Session::closed) {
            chat.reset_connection();
        }
        if chat.session.is_none() {
            let plan = SessionPlan {
                workdir: chat
                    .project
                    .clone()
                    .map_or(Workdir::Scratch(chat.thread), Workdir::Project),
                resume: chat.agent_session.clone(),
                picks: chat.picks.clone(),
            };
            let (session, mut events) = self.engine.connect(chat.thread, chat.profile, plan);
            chat.subagents.connected();
            chat.session = Some(session);
            let key = chat.key;
            chat.listener = Some(cx.spawn(async move |this, cx| {
                while let Some(event) = events.recv().await {
                    let terminal = matches!(event, Event::Disconnected(_));
                    if this
                        .update(cx, |this, cx| {
                            this.receive(key, event, cx);
                            while let Ok(event) = events.try_recv() {
                                this.receive(key, event, cx);
                            }
                            cx.notify();
                        })
                        .is_err()
                        || terminal
                    {
                        return;
                    }
                }
                let _ = this.update(cx, |this, cx| {
                    this.receive(key, Event::Disconnected(t::connection_lost().into()), cx);
                    cx.notify();
                });
            }));
        }
    }

    fn take_attachments(&mut self) -> Vec<bc_engine::Attachment> {
        let tray = &mut self.chats[self.active].tray;
        tray.note = None;
        std::mem::take(&mut tray.list)
    }

    fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.input.read(cx).value().trim().to_owned();
        self.draft_changed(cx);
        self.close_suggest(cx);
        let chat = &self.chats[self.active];
        if self.preview.is_some()
            || !self.provider_enabled(chat.profile.name)
            || (text.is_empty() && chat.tray.list.is_empty())
            || chat.tray.adding > 0
            || bc_engine::attachments::too_long(&text).is_some()
            || !matches!(chat.history, History::Ready)
        {
            return;
        }
        if chat.queues() {
            self.input.update(cx, |s, cx| s.set_value("", window, cx));
            let attachments = self.take_attachments();
            self.enqueue(text, attachments, window, cx);
            return;
        }
        if chat.connecting() || chat.session.as_ref().is_some_and(Session::switching) {
            return;
        }
        if self.untrusted().is_some() {
            return self.with_trust(window, cx, Self::send);
        }
        self.open_menu = None;
        self.connect(cx);
        let chat = &mut self.chats[self.active];
        let attachments = chat.tray.list.clone();
        let session = chat.session.as_mut().unwrap();
        if let Err(err) = session.send_with(text.clone(), attachments) {
            chat.error = Some(err.to_string());
            cx.notify();
            return;
        }
        let attachments = self.take_attachments();
        let chat = &mut self.chats[self.active];
        chat.begin(text, attachments, cx);
        chat.scroll.update(cx, |s, cx| s.scroll_to_end(cx));
        self.input.update(cx, |s, cx| {
            s.set_value("", window, cx);
            s.focus(window, cx);
        });
        cx.notify();
    }
}

fn saved_list(models: Vec<bc_engine::Choice>) -> Choices {
    Choices {
        current: String::new(),
        choices: models,
    }
}

/// Compact age for the sidebar: "now", "5 min", "3 h", "2 d", "3 wk",
/// "5 mo", "2 y".
fn ago(at: bc_engine::Millis) -> String {
    let minutes = (bc_engine::store::now() - at).max(0) / 60_000;
    match minutes {
        0 => t::age_now().into(),
        1..60 => t::age_minutes(minutes),
        60..1440 => format!("{} h", minutes / 60),
        1440..10080 => format!("{} d", minutes / 1440),
        10080..43200 => t::age_weeks(&minutes / 10080),
        43200..525600 => t::age_months(&minutes / 43200),
        _ => t::age_years((minutes / 525600) as u64),
    }
}

fn setting_label(setting: Setting) -> &'static str {
    match setting {
        Setting::Mode => t::mode_name(),
        Setting::Model => t::model_name(),
        Setting::Effort => t::effort_name(),
    }
}

/// A mode change in an older conversation must not silently change the model
/// for new chats. Effort levels can differ between models of the same provider.
fn initial_picks(previous: Option<&Picks>, model: Option<&ModelPreference>) -> Picks {
    let mut picks = previous.cloned().unwrap_or_default();
    if let Some(model) = model
        && picks.model.as_ref() != Some(&model.id)
    {
        picks.model = Some(model.id.clone());
        picks.effort = None;
    }
    if let Some(effort) = model.and_then(|m| m.effort.as_ref()) {
        picks.effort = Some(effort.clone());
    }
    picks
}

/// `model` with the effort from `picks`, if that is news about this model.
fn with_effort(
    model: &ModelPreference,
    profile: &str,
    picks: &Picks,
    explicit: bool,
) -> Option<ModelPreference> {
    let same = model.profile == profile && picks.model.as_ref() == Some(&model.id);
    let news = picks.effort != model.effort && (explicit || model.effort.is_none());
    (same && news).then(|| ModelPreference {
        effort: picks.effort.clone(),
        ..model.clone()
    })
}

/// Settings the agent started with, unless a model is already kept for it.
fn keep_first(kept: &mut Picks, offered: &SessionOptions) {
    if kept.model.is_none() && offered.model.is_some() {
        *kept = offered.current();
    }
}

/// Takes what the agent now offers and keeps the values in effect.
fn take_options(picks: &mut Picks, options: &mut SessionOptions, offered: SessionOptions) {
    for setting in Setting::ALL {
        if let Some(choices) = offered.get(setting) {
            picks.set(setting, Some(choices.current.clone()));
        }
    }
    *options = offered;
}

#[cfg(test)]
mod tests {
    use super::{
        Choice, Choices, ModelPreference, Picks, Piece, Place, SessionOptions, initial_picks,
        keep_first, sequence, view, with_effort,
    };

    fn models(current: &str, rows: &[(&str, &str, Option<&str>)]) -> Choices {
        Choices {
            current: current.into(),
            choices: rows
                .iter()
                .map(|(id, name, description)| Choice {
                    id: (*id).into(),
                    name: (*name).into(),
                    description: description.map(Into::into),
                    group: None,
                })
                .collect(),
        }
    }

    fn label<'a>(list: &'a Choices, id: &str) -> &'a str {
        view::model_name(list, list.get(id).unwrap())
    }

    #[test]
    fn claude_default_is_named_after_its_model() {
        let claude = |described| {
            models(
                "default",
                &[
                    ("default", "Default (recommended)", described),
                    ("opus", "Opus 5.5", Some("For complex work")),
                    ("claude-opus-5", "Opus 5", Some("Best for everyday tasks")),
                ],
            )
        };
        let list = claude(Some("Opus 5.5"));
        assert_eq!(label(&list, "default"), "Opus 5.5");
        assert_eq!(label(&list, "opus"), "Opus 5.5");
        assert_eq!(label(&list, "claude-opus-5"), "Opus 5");
        // An id of a listed model, and of one that is not listed.
        assert_eq!(label(&claude(Some("claude-opus-5")), "default"), "Opus 5");
        assert_eq!(
            label(&claude(Some("claude-opus-4-8")), "default"),
            "claude-opus-4-8"
        );
        // The agent did not name the model: no guess.
        for described in [None, Some("Best for everyday tasks"), Some("Recommended")] {
            assert_eq!(
                label(&claude(described), "default"),
                "Default (recommended)"
            );
        }
    }

    #[test]
    fn codex_and_kilo_models_keep_their_names() {
        let codex = models(
            "gpt-6.2-sol",
            &[
                (
                    "gpt-6.3-astra",
                    "6.3 Astra",
                    Some("Our most capable model."),
                ),
                ("gpt-6.2-sol", "6.2 Sol", None),
            ],
        );
        assert_eq!(label(&codex, "gpt-6.3-astra"), "6.3 Astra");
        assert_eq!(label(&codex, "gpt-6.2-sol"), "6.2 Sol");
        let kilo = models(
            "kilo/kilo-auto/free",
            &[
                ("kilo/kilo-auto/free", "Kilo Gateway/Auto Free", None),
                ("kilo/amazon/nova", "Kilo Gateway/Amazon: Nova", None),
            ],
        );
        assert_eq!(label(&kilo, "kilo/kilo-auto/free"), "Auto Free");
        assert_eq!(label(&kilo, "kilo/amazon/nova"), "Amazon: Nova");
    }

    #[test]
    fn first_session_sets_the_start_of_new_chats() {
        let offered = SessionOptions {
            model: Some(models("opus", &[("opus", "Opus 5.5", None)])),
            effort: Some(models("high", &[("high", "High", None)])),
            mode: None,
        };
        let mut kept = Picks::default();
        keep_first(&mut kept, &offered);
        assert_eq!(kept.model.as_deref(), Some("opus"));
        assert_eq!(kept.effort.as_deref(), Some("high"));
        // What the user kept stays.
        let mut kept = Picks {
            model: Some("haiku".into()),
            ..Picks::default()
        };
        keep_first(&mut kept, &offered);
        assert_eq!(kept.model.as_deref(), Some("haiku"));
        assert!(kept.effort.is_none());
    }

    #[test]
    fn new_chat_uses_explicit_model_without_inheriting_unrelated_effort() {
        let previous = Picks {
            model: Some("sonnet".into()),
            mode: Some("manual".into()),
            effort: Some("high".into()),
        };
        let model = ModelPreference {
            profile: "Claude Code".into(),
            id: "opus".into(),
            label: "Opus 5.5".into(),
            effort: None,
        };
        let fresh = initial_picks(Some(&previous), Some(&model));
        assert_eq!(fresh.model.as_deref(), Some("opus"));
        assert_eq!(fresh.mode, previous.mode);
        assert!(fresh.effort.is_none());
        assert_eq!(initial_picks(Some(&previous), None), previous);
        let known = ModelPreference {
            effort: Some("low".into()),
            ..model
        };
        let fresh = initial_picks(Some(&previous), Some(&known));
        assert_eq!(fresh.effort.as_deref(), Some("low"));
    }

    #[test]
    fn only_the_default_models_own_effort_is_kept() {
        let model = |effort: Option<&str>| ModelPreference {
            profile: "Claude Code".into(),
            id: "opus".into(),
            label: "Opus 5.5".into(),
            effort: effort.map(Into::into),
        };
        let picks = |id: &str, effort: Option<&str>| Picks {
            model: Some(id.into()),
            mode: None,
            effort: effort.map(Into::into),
        };
        let high = picks("opus", Some("high"));
        // Reported by the session, then changed by the user.
        let learned = with_effort(&model(None), "Claude Code", &high, false);
        assert_eq!(learned, Some(model(Some("high"))));
        let low = model(Some("low"));
        assert_eq!(with_effort(&low, "Claude Code", &high, false), None);
        assert_eq!(
            with_effort(&low, "Claude Code", &high, true),
            Some(model(Some("high")))
        );
        // Another model or provider, and nothing new.
        let other = picks("haiku", Some("high"));
        assert_eq!(with_effort(&low, "Claude Code", &other, true), None);
        assert_eq!(with_effort(&low, "Codex", &high, true), None);
        assert_eq!(
            with_effort(&model(Some("high")), "Claude Code", &high, true),
            None
        );
    }

    #[test]
    fn model_labels_keep_distinct_vendors_and_remove_duplicates() {
        let list = Choices {
            current: "v3".into(),
            choices: ["DeepSeek: DeepSeek V3", "Amazon: Nova"]
                .map(|name| bc_engine::Choice {
                    name: format!("Kilo Gateway/{name}"),
                    id: name.into(),
                    description: None,
                    group: None,
                })
                .into(),
        };
        assert_eq!(
            view::short_name(&list, &list.choices[0].name),
            "DeepSeek V3"
        );
        assert_eq!(
            view::short_name(&list, &list.choices[1].name),
            "Amazon: Nova"
        );
    }

    #[test]
    fn tools_and_cards_stay_where_they_happened() {
        let item = |at, order, piece| (Place { at, order }, piece);
        // Text, a tool with its question, text, a thought, another tool.
        let items = vec![
            item(4, 0, Piece::Tool(0)),
            item(8, 3, Piece::Tool(1)),
            item(8, 2, Piece::Thought(0)),
            item(4, 1, Piece::Asked(0)),
        ];
        let pieces = sequence(&[0, 4], 8, items);
        assert_eq!(
            pieces,
            [
                Piece::Text(0),
                Piece::Tool(0),
                Piece::Asked(0),
                Piece::Text(1),
                Piece::Thought(0),
                Piece::Tool(1)
            ]
        );
        // A tool before any text; no empty paragraph for an empty answer.
        assert_eq!(
            sequence(&[0], 3, vec![item(0, 0, Piece::Thought(0))]),
            [Piece::Thought(0), Piece::Text(0)]
        );
        assert_eq!(
            sequence(&[0], 0, vec![item(0, 0, Piece::Tool(0))]),
            [Piece::Tool(0)]
        );
    }
}
