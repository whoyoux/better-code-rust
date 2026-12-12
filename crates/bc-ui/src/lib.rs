mod assets;
mod theme;
mod view;
#[cfg(feature = "visual-test")]
mod visual;

use bc_core::{AgentOutcome, RunStatus};
use bc_engine::{EngineHandle, Event, PermissionRequest, Profile, Session};
use gpui_kit::component::{
    TitleBar,
    input::{InputEvent, TextareaState},
    message_scroller::MessageScrollerState,
    text::TextViewState,
};
use gpui_kit::*;

actions!(better_code, [NewChat]);

pub fn run(engine: EngineHandle, profiles: &'static [Profile]) {
    gpui_kit::application()
        .with_assets(assets::Assets)
        .run(move |cx| {
            gpui_kit::init(cx);
            theme::apply(true, cx);
            cx.bind_keys([KeyBinding::new(
                if cfg!(target_os = "macos") {
                    "cmd-n"
                } else {
                    "ctrl-n"
                },
                NewChat,
                None,
            )]);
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
                let view = cx.new(|cx| Workspace::new(engine, profiles, window, cx));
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
}

/// A permission card. Buttons stay active until the user picks an option or the
/// agent's request ends (answered, cancelled by Stop, or the turn finished).
struct Asked {
    request: PermissionRequest,
    /// Index of the option the user picked.
    choice: Option<usize>,
    done: bool,
}

impl Asked {
    fn waiting(&self) -> bool {
        !self.done && self.choice.is_none()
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
        }
    }

    fn close_permissions(&mut self) {
        for asked in &mut self.permissions {
            asked.done = true;
        }
    }
}

struct Chat {
    key: usize,
    profile: Profile,
    model: Option<String>,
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
            profile,
            model: None,
            session: None,
            turns: Vec::new(),
            draft: String::new(),
            scroll: cx.new(|cx| MessageScrollerState::new(0, cx)),
            listener: None,
            error: None,
        }
    }

    fn title(&self) -> String {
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
        let Some(id) = asked.request.options.get(option).map(|o| o.id.clone()) else {
            return;
        };
        if asked.request.answer(&id) {
            asked.choice = Some(option);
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
                request,
                choice: None,
                done: false,
            }),
            Event::PermissionResolved(_, id) => {
                if let Some(asked) = turn.permissions.iter_mut().find(|a| a.request.id == id) {
                    asked.done = true;
                }
            }
            Event::Disconnected(reason) => {
                turn.close_permissions();
                self.error = Some(reason);
            }
            Event::Finished(_, outcome) => {
                turn.close_permissions();
                turn.notice = match outcome {
                    AgentOutcome::Completed if turn.plain.is_empty() => {
                        Some("Agent zakończył turę bez tekstu.".into())
                    }
                    AgentOutcome::Completed => None,
                    AgentOutcome::Cancelled => Some("Zatrzymano.".into()),
                    AgentOutcome::Failed => {
                        Some("Agent przerwał odpowiedź lub osiągnął limit.".into())
                    }
                }
            }
            Event::Ready(model) => self.model = model,
            Event::Started(_) => {}
        }
        self.scroll.update(cx, |s, cx| {
            s.remeasure_items(count - 1..count, cx);
        });
    }
}

struct Workspace {
    engine: EngineHandle,
    profiles: &'static [Profile],
    chats: Vec<Chat>,
    active: usize,
    next_key: usize,
    input: Entity<TextareaState>,
    _subscription: Subscription,
}

impl Workspace {
    fn new(
        engine: EngineHandle,
        profiles: &'static [Profile],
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
        Self {
            engine,
            profiles,
            chats: vec![Chat::new(0, profiles[0], cx)],
            active: 0,
            next_key: 1,
            input,
            _subscription: subscription,
        }
    }

    fn show(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.chats[self.active].draft = self.input.read(cx).value().to_string();
        self.active = index;
        let draft = self.chats[index].draft.clone();
        self.input.update(cx, |s, cx| {
            s.set_value(draft, window, cx);
            s.focus(window, cx);
        });
        cx.notify();
    }

    fn new_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.chats[self.active].turns.is_empty() && self.input.read(cx).value().trim().is_empty()
        {
            self.input.update(cx, |s, cx| s.focus(window, cx));
            return;
        }
        let profile = self.chats[self.active].profile;
        self.chats.push(Chat::new(self.next_key, profile, cx));
        self.next_key += 1;
        self.show(self.chats.len() - 1, window, cx);
    }

    fn close(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.chats[index].busy() {
            return;
        }
        if self.chats.len() == 1 {
            let profile = self.chats[index].profile;
            self.chats.push(Chat::new(self.next_key, profile, cx));
            self.next_key += 1;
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
        if text.is_empty() || chat.busy() || chat.error.is_some() {
            return;
        }
        if chat.session.is_none() {
            let (session, mut events) = self.engine.connect(chat.profile);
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
