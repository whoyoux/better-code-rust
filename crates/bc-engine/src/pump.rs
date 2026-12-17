//! Sits between a [`Session`](crate::Session) and its agent driver and makes
//! every turn durable: the prompt is stored before the agent sees it, the
//! result before the UI does, and streamed text in short batches. It also
//! starts the thread's queued messages, one after each completed turn.
//! What an agent with subagents adds after a turn is stored with that turn,
//! and at once: a chat with no turn in progress can be closed at any time.
//! The subagents' own conversations are the business of [`Children`].
use crate::{
    Attachment, Attachments, Checkpoints, Command, Content, Event, PauseReason, PermissionRequest,
    Picks, Prompt, Queue, QueueChange, SessionOptions, Setting, SubagentEntry, SubagentId,
    ToolCall,
    checkpoints::Saved,
    children::Children,
    question::AgentQuestion,
    queue::Control,
    store::{Change, ModelCatalog, StateStore, ThreadInfo, now},
    usage::Meter,
};
use bc_core::{AgentOutcome, RunId, RunStatus, ThreadId};
use bc_i18n::engine as t;
use std::{
    collections::{HashMap, HashSet, VecDeque},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::{
    sync::{mpsc, oneshot},
    time::MissedTickBehavior,
};
use tracing::{info, warn};

const FLUSH: Duration = Duration::from_millis(500);

/// The turn's tool calls: which are stored, and updates waiting for a flush.
#[derive(Default)]
struct Tools {
    known: HashSet<String>,
    changed: HashMap<String, ToolCall>,
}

impl Tools {
    fn flush(&mut self, run: RunId) -> Vec<Change> {
        self.changed
            .drain()
            .map(|(_, call)| Change::Tool { run, call })
            .collect()
    }
}

/// Streamed answer and reasoning waiting for a flush.
#[derive(Default)]
struct Said {
    text: String,
    /// The block of reasoning last stored, and what to append to it.
    block: Option<u32>,
    thought: String,
}

impl Said {
    fn is_empty(&self) -> bool {
        self.text.is_empty() && self.thought.is_empty()
    }

    fn flush(&mut self, run: RunId) -> Vec<Change> {
        let mut changes = Vec::new();
        if !self.text.is_empty() {
            changes.push(Change::AppendText {
                run,
                text: std::mem::take(&mut self.text),
            });
        }
        if let Some(id) = self.block.filter(|_| !self.thought.is_empty()) {
            changes.push(Change::Thought {
                run,
                id,
                text: std::mem::take(&mut self.thought),
            });
        }
        changes
    }
}

pub(crate) struct Pump {
    pub store: Arc<dyn StateStore>,
    pub thread: ThreadId,
    pub profile: &'static str,
    /// [`Profile::id`](crate::Profile::id), for the log.
    pub provider: &'static str,
    pub cost_may_restart: bool,
    pub project: Option<std::path::PathBuf>,
    pub ui: mpsc::Sender<Event>,
    pub to_driver: mpsc::Sender<Command>,
    pub closing: Arc<AtomicBool>,
    pub attachments: Option<Arc<dyn Attachments>>,
    pub checkpoints: Option<Arc<dyn Checkpoints>>,
    pub saved: Saved,
}

/// The state of the project before the turn in progress.
struct Before {
    run: RunId,
    state: String,
    at: Instant,
}

/// Also when the window drops the session, which aborts its task.
impl Drop for Pump {
    fn drop(&mut self) {
        info!(
            event = "session.closed",
            provider = self.provider,
            thread = self.thread.0
        );
    }
}

/// How a turn ended, for the log.
fn outcome(status: RunStatus) -> &'static str {
    match status {
        RunStatus::Finished(AgentOutcome::Completed) => "completed",
        RunStatus::Finished(AgentOutcome::Cancelled) => "cancelled",
        RunStatus::Finished(AgentOutcome::Failed) => "failed",
        _ => "interrupted",
    }
}

pub(crate) async fn run(
    pump: Pump,
    commands: mpsc::Receiver<Command>,
    controls: mpsc::UnboundedReceiver<Control>,
    from_driver: mpsc::Receiver<Event>,
) {
    if let Err(reason) = pump.serve(commands, controls, from_driver).await {
        warn!(
            event = "session.lost",
            provider = pump.provider,
            thread = pump.thread.0
        );
        pump.disconnect_queue().await;
        let _ = pump.ui.send(Event::Disconnected(reason)).await;
    }
}

fn unsaved(error: anyhow::Error) -> String {
    t::chat_not_saved(&error)
}

fn title(prompt: &str, attachments: &[Attachment]) -> String {
    let line = prompt
        .lines()
        .find(|l| !l.trim().is_empty())
        .or_else(|| Some(&attachments.first()?.name))
        .unwrap_or_default();
    line.trim().chars().take(80).collect()
}

/// What an agent added to its last turn while the next one was beginning.
fn addition(event: &Event) -> Option<Change> {
    Some(match event {
        Event::Text(run, text) => Change::AppendText {
            run: *run,
            text: text.clone(),
        },
        Event::Thought(run, id, text) => Change::Thought {
            run: *run,
            id: *id,
            text: text.clone(),
        },
        Event::Tool(run, call) => Change::Tool {
            run: *run,
            call: call.clone(),
        },
        _ => return None,
    })
}

/// Resolves when the held prompt is stopped (or its session is gone).
async fn stopped(held: &mut Option<Prompt>) {
    match held {
        Some(prompt) => {
            let _ = (&mut prompt.cancel).await;
        }
        None => std::future::pending().await,
    }
}

impl Pump {
    async fn commit(&self, changes: Vec<Change>) -> Result<(), String> {
        self.store.commit(changes).await.map_err(unsaved)
    }

    /// A request of a subagent has its answer in the turn and in the
    /// subagent's own conversation.
    async fn answered(
        &self,
        children: &mut Children,
        subagent: Option<SubagentId>,
        run: RunId,
        id: u64,
        choice: Option<(String, bool)>,
    ) -> Result<(), String> {
        let mut changes = Vec::new();
        if let Some(subagent) = subagent {
            let entry = SubagentEntry::Answered {
                run,
                id,
                choice: choice.clone(),
            };
            let answered = children.with(&subagent, entry).await;
            changes.extend(answered.map_err(unsaved)?);
        }
        changes.push(Change::PermissionAnswered { run, id, choice });
        self.commit(changes).await
    }

    /// Changes the queue and shows it. `Err` when the store failed.
    async fn change_queue(&self, change: QueueChange) -> Result<(), String> {
        let reply = self.store.change_queue(self.thread, change).await;
        self.show(reply.map_err(unsaved)?.queue).await;
        Ok(())
    }

    /// An empty queue has nothing to show, and its pause matters only once a
    /// message is added, whose reply carries it.
    async fn show(&self, queue: Queue) {
        if !queue.messages.is_empty() {
            // A closed window ends the loop at its next event.
            let _ = self.ui.send(Event::Queue(queue)).await;
        }
    }

    /// Best effort: a queue without a pump sends nothing anyway, and the next
    /// session pauses it before anything else.
    async fn disconnect_queue(&self) {
        let _ = self
            .change_queue(QueueChange::Pause(PauseReason::Disconnected))
            .await;
    }

    fn started(&self, run: RunId, queued: bool) {
        info!(
            event = "turn.started",
            provider = self.provider,
            thread = self.thread.0,
            run = run.0,
            queued
        );
    }

    /// Stores what still waits for a flush before another turn begins.
    async fn settle(
        &self,
        run: Option<RunId>,
        said: &mut Said,
        tools: &mut Tools,
    ) -> Result<(), String> {
        let Some(run) = run else { return Ok(()) };
        let mut changes = tools.flush(run);
        changes.extend(said.flush(run));
        said.block = None;
        tools.known.clear();
        if changes.is_empty() {
            return Ok(());
        }
        self.commit(changes).await
    }

    fn finish(
        &self,
        run: RunId,
        said: &mut Said,
        tools: &mut Tools,
        status: RunStatus,
        meter: &mut Meter,
    ) -> Vec<Change> {
        info!(
            event = "turn.finished",
            outcome = outcome(status),
            thread = self.thread.0,
            run = run.0
        );
        let mut changes = tools.flush(run);
        tools.known.clear();
        changes.extend(said.flush(run));
        said.block = None;
        // A prompt cancelled while connecting never reached the agent.
        if meter.started {
            changes.push(Change::Usage {
                run,
                usage: std::mem::take(&mut meter.run),
            });
            changes.push(Change::SessionUsage {
                thread: self.thread,
                context: meter.context,
                session_cost: meter.finish(),
            });
        }
        changes.push(Change::FinishRun {
            run,
            status,
            at: now(),
        });
        changes
    }

    async fn serve(
        &self,
        mut commands: mpsc::Receiver<Command>,
        mut controls: mpsc::UnboundedReceiver<Control>,
        mut from_driver: mpsc::Receiver<Event>,
    ) -> Result<(), String> {
        let mut ready = false;
        let mut images = false;
        let mut meter = Meter::default();
        // A stored prompt waiting for the agent to finish connecting.
        let mut held: Option<Prompt> = None;
        let mut active: Option<RunId> = None;
        // The turn before it: an agent whose subagents still work can add to it.
        let mut last: Option<RunId> = None;
        let mut stops: VecDeque<SubagentId> = VecDeque::new();
        let mut before: Option<Before> = None;
        let mut said = Said::default();
        let mut tools = Tools::default();
        let mut asked: HashMap<u64, (RunId, PermissionRequest)> = HashMap::new();
        let mut questions: HashMap<u64, (RunId, AgentQuestion)> = HashMap::new();
        // Thread settings to remember (agent session, mode, model, effort);
        // repeated with every stored prompt because a new thread only exists
        // from then on, and is gone again if its only prompt is withdrawn.
        let mut bind: Option<Change> = None;
        let mut known = Picks::default();
        let mut flush = tokio::time::interval(FLUSH);
        flush.set_missed_tick_behavior(MissedTickBehavior::Delay);
        // Look for a queued message as soon as the agent is ready and free.
        let mut check = false;
        // Cancels the active turn if it came from the queue.
        let mut cancel_queued: Option<oneshot::Sender<()>> = None;
        // The user stopped the active turn, whatever the agent reports.
        let mut stopping = false;
        // Opening a session never sends by itself: only the user resumes what
        // an earlier one left.
        self.change_queue(QueueChange::Pause(PauseReason::Disconnected))
            .await?;
        let mut children = Children::open(self.store.clone(), self.thread)
            .await
            .map_err(unsaved)?;
        loop {
            tokio::select! {
                // Stop before a queued message, a changed setting before the
                // message that should use it.
                biased;
                Some(control) = controls.recv() => match control {
                    Control::Check => check = true,
                    Control::Resume => {
                        self.change_queue(QueueChange::Resume).await?;
                        check = true;
                    }
                    Control::Stop(run) => {
                        // The stopped turn may have just ended and a queued
                        // one started before the user could see it.
                        if active == Some(run) || cancel_queued.is_some() {
                            stopping = true;
                            if let Some(cancel) = cancel_queued.take() {
                                let _ = cancel.send(());
                            }
                        } else if active.is_none() {
                            self.change_queue(QueueChange::Pause(PauseReason::Stopped))
                                .await?;
                        }
                    }
                    Control::StopSubagent(id) => stops.push_back(id),
                    Control::ReadSubagent(id) => {
                        let read = children.read(&id).await.map_err(unsaved)?;
                        let read = read.map_err(|error| format!("{error:#}"));
                        if self.ui.send(Event::SubagentRead(id, read)).await.is_err() {
                            return Ok(());
                        }
                    }
                },
                // The driver takes these during a turn too.
                place = self.to_driver.reserve(), if !stops.is_empty() => {
                    match (place, stops.pop_front()) {
                        (Ok(place), Some(id)) => place.send(Command::StopSubagent(id)),
                        // The driver's last event says what happened.
                        _ => stops.clear(),
                    }
                }
                command = commands.recv(), if active.is_none() => {
                    let prompt = match command {
                        None => return Ok(()),
                        Some(Command::Prompt(prompt)) => prompt,
                        Some(Command::Set(setting, value)) => {
                            if ready {
                                self.send(Command::Set(setting, value)).await?;
                            } else if self
                                .ui
                                .send(Event::ChangeFailed(
                                    setting,
                                    t::not_connected_yet().into(),
                                ))
                                .await
                                .is_err()
                            {
                                return Ok(());
                            }
                            continue;
                        }
                        Some(Command::StopBackground(run)) => {
                            // A queued turn can have started already. Never stop it by mistake.
                            if last == Some(run) {
                                self.send(Command::StopBackground(run)).await?;
                            }
                            continue;
                        }
                        // Subagent stops come through `controls`.
                        Some(Command::StopSubagent(_)) => continue,
                    };
                    self.settle(last, &mut said, &mut tools).await?;
                    let mut changes = vec![Change::StartRun {
                        thread: Box::new(ThreadInfo {
                            id: self.thread,
                            profile: self.profile.to_owned(),
                            title: title(&prompt.text, &prompt.attachments),
                            name: None,
                            pinned: None,
                            updated_at: now(),
                            project: self.project.clone(),
                            agent_session: None,
                            context: None,
                            picks: Picks::default(),
                        }),
                        run: prompt.id,
                        prompt: prompt.text.clone(),
                        attachments: prompt.attachments.clone(),
                    }];
                    changes.extend(bind.clone());
                    changes.extend(self.remember(&known));
                    self.commit(changes).await?;
                    active = Some(prompt.id);
                    self.started(prompt.id, false);
                    stopping = false;
                    if !ready {
                        held = Some(prompt);
                    } else if !self.deliver(prompt, images, &mut before).await? {
                        active = None;
                    }
                }
                // With a place for it, so a message is not taken for an agent
                // that is already gone.
                place = self.to_driver.reserve(), if check
                    && ready
                    && active.is_none()
                    && !self.closing.load(Ordering::SeqCst) =>
                {
                    check = false;
                    // The driver's last event says what happened.
                    let Ok(place) = place else { continue };
                    let queue = self.store.queue(self.thread).await.map_err(unsaved)?;
                    let Some(next) = queue.messages.first().filter(|_| queue.live()) else {
                        self.show(queue).await;
                        continue;
                    };
                    let next = next.clone();
                    // Before the message leaves the queue, so a missing file
                    // does not cost it its place.
                    let content = match self.load(&next.attachments, images).await {
                        Ok(content) => content,
                        Err(reason) => {
                            self.change_queue(QueueChange::Pause(PauseReason::Attachment))
                                .await?;
                            if self.ui.send(Event::NotSent(None, reason)).await.is_err() {
                                return Ok(());
                            }
                            continue;
                        }
                    };
                    self.settle(last, &mut said, &mut tools).await?;
                    let (message, queue) = self
                        .store
                        .start_queued(self.thread, next)
                        .await
                        .map_err(unsaved)?;
                    let Some(message) = message else {
                        // Edited or removed meanwhile: look again.
                        check = queue.live();
                        self.show(queue).await;
                        continue;
                    };
                    let (cancel, receiver) = oneshot::channel();
                    let prompt = Prompt {
                        id: message.id,
                        text: message.text.clone(),
                        attachments: message.attachments.clone(),
                        content,
                        cancel: receiver,
                    };
                    active = Some(prompt.id);
                    self.started(prompt.id, true);
                    stopping = false;
                    cancel_queued = Some(cancel);
                    if self.ui.send(Event::Dequeued(message, queue)).await.is_err() {
                        return Ok(());
                    }
                    before = self.before(prompt.id).await;
                    place.send(Command::Prompt(prompt));
                }
                _ = stopped(&mut held) => {
                    // Never left this process: nothing to ask the agent.
                    let Some(prompt) = held.take() else { continue };
                    let outcome = AgentOutcome::Cancelled;
                    let status = RunStatus::Finished(outcome);
                    let mut changes =
                        self.finish(prompt.id, &mut said, &mut tools, status, &mut meter);
                    changes.push(Change::PauseQueue(self.thread, PauseReason::Stopped));
                    self.commit(changes).await?;
                    active = None;
                    if self.ui.send(Event::Finished(prompt.id, outcome)).await.is_err() {
                        return Ok(());
                    }
                    self.show_queue().await?;
                }
                written = children.written(), if children.writing() => written.map_err(unsaved)?,
                _ = flush.tick(), if !said.is_empty()
                    || !tools.changed.is_empty()
                    || children.waiting() =>
                {
                    if let Some(run) = active.or(last) {
                        let mut changes = tools.flush(run);
                        changes.extend(said.flush(run));
                        if !changes.is_empty() {
                            self.commit(changes).await?;
                        }
                    }
                    children.flush();
                }
                event = from_driver.recv() => {
                    // A driver that just ends, or panics, has lost the agent too.
                    let mut event = event.unwrap_or_else(|| {
                        warn!(
                            event = "session.lost",
                            provider = self.provider,
                            thread = self.thread.0
                        );
                        Event::Disconnected(t::connection_lost().into())
                    });
                    if let Event::SubagentPatched(id, update) = event {
                        let whole = children.whole(&id, update).await.map_err(unsaved)?;
                        let Some(whole) = whole else { continue };
                        event = Event::SubagentActivity(id, whole);
                    }
                    let current = |run: &RunId| active == Some(*run);
                    // The turn that `said` and `tools` belong to.
                    let open = active.or(last);
                    let goes_on = |run: &RunId| open == Some(*run);
                    let recent = |run: &RunId| current(run) || last == Some(*run);
                    let mut paused = false;
                    let late = active.is_none();
                    match &mut event {
                        Event::Ready(info) => {
                            info!(
                                event = "session.ready",
                                provider = self.provider,
                                thread = self.thread.0,
                                resumed = info.resumed
                            );
                            let change = Change::BindSession {
                                thread: self.thread,
                                session: info.session.clone(),
                            };
                            let mut changes = vec![change.clone()];
                            bind = Some(change);
                            known = info.options.current();
                            changes.extend(self.remember(&known));
                            self.commit(changes).await?;
                            self.save_catalog(&info.options).await;
                            let baseline = if info.resumed {
                                self.store.session_cost(self.thread).await.ok().flatten()
                            } else {
                                None
                            };
                            meter.open(info.resumed, baseline, self.cost_may_restart);
                            ready = true;
                            images = info.images;
                        }
                        Event::Started(run) if current(run) => meter.started = true,
                        Event::ChangeFailed(..) | Event::Commands(_) => {}
                        Event::Options(options) | Event::Offered(options) => {
                            let current = options.current();
                            let changes: Vec<Change> = self
                                .remember(&current)
                                .into_iter()
                                .filter(|change| match change {
                                    Change::Remember { setting, value, .. } => {
                                        known.get(*setting) != Some(value.as_str())
                                    }
                                    _ => false,
                                })
                                .collect();
                            known = current;
                            if !changes.is_empty() {
                                self.commit(changes).await?;
                            }
                            self.save_catalog(options).await;
                        }
                        Event::Changed(setting, value) => {
                            if known.get(*setting) != Some(value.as_str()) {
                                known.set(*setting, Some(value.clone()));
                                self.commit(vec![Change::Remember {
                                    thread: self.thread,
                                    setting: *setting,
                                    value: value.clone(),
                                }])
                                .await?;
                            }
                        }
                        Event::Quota(_, windows) => {
                            // Optional telemetry must never end a turn.
                            let _ = self.store.commit(vec![Change::Quota {
                                profile: self.profile.to_owned(),
                                windows: windows.clone(),
                            }]).await;
                        }
                        Event::Usage(None, update) => {
                            self.commit(vec![meter.idle(self.thread, update)]).await?;
                        }
                        Event::Usage(Some(run), update) if current(run) => {
                            meter.context = update.context.or(meter.context);
                            if let Some(cost) = &update.session_cost {
                                meter.update(cost.clone());
                            }
                            if let Some(tokens) = update.run.tokens {
                                meter.run.tokens = Some(tokens);
                            }
                            update.run = meter.run.clone();
                        }
                        Event::Text(run, chunk) if goes_on(run) => {
                            said.text.push_str(chunk);
                            if late {
                                self.commit(said.flush(*run)).await?;
                            }
                        }
                        Event::Thought(run, id, chunk) if goes_on(run) => {
                            if said.block == Some(*id) {
                                said.thought.push_str(chunk);
                                if late {
                                    self.commit(said.flush(*run)).await?;
                                }
                            } else {
                                // Its place is after the text streamed so far.
                                let mut changes = said.flush(*run);
                                said.block = Some(*id);
                                changes.push(Change::Thought {
                                    run: *run,
                                    id: *id,
                                    text: chunk.clone(),
                                });
                                self.commit(changes).await?;
                            }
                        }
                        Event::Tool(run, call) if goes_on(run) => {
                            if tools.known.insert(call.id.clone()) {
                                // Its place is after the text streamed so far.
                                let mut changes = said.flush(*run);
                                changes.push(Change::Tool {
                                    run: *run,
                                    call: call.clone(),
                                });
                                self.commit(changes).await?;
                            } else {
                                // Output can stream; keep only the latest
                                // snapshot until the next flush.
                                tools.changed.insert(call.id.clone(), call.clone());
                                if late || call.status.finished() {
                                    self.commit(tools.flush(*run)).await?;
                                }
                            }
                        }
                        Event::Text(run, _) | Event::Thought(run, ..) | Event::Tool(run, _)
                            if recent(run) =>
                        {
                            // The next turn has already begun.
                            self.commit(addition(&event).into_iter().collect()).await?;
                        }
                        Event::Subagent(subagent) => {
                            children.changed(subagent).await.map_err(unsaved)?;
                        }
                        Event::SubagentActivity(id, activity) => {
                            if !children.did(id, activity).await.map_err(unsaved)? {
                                continue;
                            }
                        }
                        Event::SubagentReplayed(id, replay) => {
                            let replay = std::mem::take(replay);
                            if !children.replayed(id, replay).await.map_err(unsaved)? {
                                continue;
                            }
                        }
                        Event::PermissionRequested(run, request) if recent(run) => {
                            let mut changes = open.map_or_else(Vec::new, |run| said.flush(run));
                            changes.push(Change::PermissionAsked {
                                run: *run,
                                id: request.id,
                                title: request.title.clone(),
                            });
                            if let Some(id) = &request.subagent {
                                let entry = SubagentEntry::Asked {
                                    run: *run,
                                    id: request.id,
                                    title: request.title.clone(),
                                    question: false,
                                };
                                let asked = children.with(id, entry).await;
                                changes.extend(asked.map_err(unsaved)?);
                            }
                            self.commit(changes).await?;
                            asked.insert(request.id, (*run, request.clone()));
                        }
                        Event::PermissionResolved(run, id, option) if asked.contains_key(id) => {
                            let request = asked.remove(id).map(|(_, request)| request);
                            let choice = request.as_ref().and_then(|request| {
                                let option = option.as_deref()?;
                                let option = request.options.iter().find(|o| o.id == option)?;
                                Some((option.label.clone(), option.kind.allows()))
                            });
                            let of = request.and_then(|request| request.subagent);
                            self.answered(&mut children, of, *run, *id, choice).await?;
                        }
                        Event::QuestionAsked(run, question) if recent(run) => {
                            let mut changes = open.map_or_else(Vec::new, |run| said.flush(run));
                            changes.push(Change::QuestionAsked {
                                run: *run,
                                id: question.id,
                                message: question.message.clone(),
                            });
                            if let Some(id) = &question.subagent {
                                let entry = SubagentEntry::Asked {
                                    run: *run,
                                    id: question.id,
                                    title: question.message.clone(),
                                    question: true,
                                };
                                let asked = children.with(id, entry).await;
                                changes.extend(asked.map_err(unsaved)?);
                            }
                            self.commit(changes).await?;
                            questions.insert(question.id, (*run, question.clone()));
                        }
                        Event::QuestionResolved(run, id, reply) if questions.contains_key(id) => {
                            let question = questions.remove(id).map(|(_, question)| question);
                            let choice = question.as_ref().zip(reply.as_ref());
                            let choice = choice.map(|(question, reply)| question.summary(reply));
                            let of = question.and_then(|question| question.subagent);
                            self.answered(&mut children, of, *run, *id, choice).await?;
                        }
                        Event::Finished(run, outcome) if current(run) => {
                            let status = RunStatus::Finished(*outcome);
                            let mut changes =
                                self.finish(*run, &mut said, &mut tools, status, &mut meter);
                            let reason = match outcome {
                                _ if stopping => Some(PauseReason::Stopped),
                                AgentOutcome::Completed => None,
                                AgentOutcome::Cancelled => Some(PauseReason::Stopped),
                                AgentOutcome::Failed => Some(PauseReason::Failed),
                            };
                            changes.extend(reason.map(|r| Change::PauseQueue(self.thread, r)));
                            self.commit(changes).await?;
                            paused = reason.is_some();
                            check = !paused;
                            last = active.take();
                            cancel_queued = None;
                            // A subagent may still wait for its answer.
                            asked.retain(|_, (of, request)| {
                                last != Some(*of) || request.subagent.is_some()
                            });
                            questions.retain(|_, (of, question)| {
                                last != Some(*of) || question.subagent.is_some()
                            });
                        }
                        Event::Disconnected(reason) => {
                            if let Some(run) = active {
                                // Best effort: on restart an open run is marked the same way.
                                let status = RunStatus::Interrupted;
                                let _ = self
                                    .commit(self.finish(run, &mut said, &mut tools, status, &mut meter))
                                    .await;
                            } else {
                                let _ = self.settle(last, &mut said, &mut tools).await;
                            }
                            if let Err(error) = children.close().await {
                                warn!(
                                    event = "subagents.unsaved",
                                    kind = crate::error::class(&error),
                                    thread = self.thread.0
                                );
                                *reason += "\n";
                                *reason += &t::subagents_not_saved(&error);
                            }
                            self.disconnect_queue().await;
                            self.after(before.take()).await;
                            let _ = self.ui.send(event).await;
                            return Ok(());
                        }
                        // Late events of an earlier turn.
                        _ => continue,
                    }
                    let finished = matches!(event, Event::Finished(..));
                    if self.ui.send(event).await.is_err() {
                        return Ok(());
                    }
                    if finished {
                        // Before the next turn changes anything.
                        self.after(before.take()).await;
                    }
                    if paused {
                        self.show_queue().await?;
                    }
                    if ready
                        && let Some(prompt) = held.take()
                        && !self.deliver(prompt, images, &mut before).await?
                    {
                        active = None;
                    }
                }
            }
        }
    }

    /// A turn goes on without a checkpoint when it cannot be recorded.
    async fn before(&self, run: RunId) -> Option<Before> {
        let (ops, project) = self.checkpoints.as_ref().zip(self.project.clone())?;
        let at = Instant::now();
        let state = match ops.before(project, run).await {
            Ok(state) => state?,
            Err(error) => {
                self.unrecorded(run, &error);
                return None;
            }
        };
        Some(Before { run, state, at })
    }

    async fn after(&self, before: Option<Before>) {
        let Some(before) = before else { return };
        let Some((ops, project)) = self.checkpoints.as_ref().zip(self.project.clone()) else {
            return;
        };
        let edited = self.saved.since(before.at, &project);
        let run = before.run;
        let done = async {
            let checkpoint = ops.after(project, run, before.state, edited).await?;
            let change = Change::Checkpoint(checkpoint.clone());
            self.store.commit(vec![change]).await?;
            anyhow::Ok(checkpoint)
        };
        match done.await {
            Ok(checkpoint) => {
                // A closed window ends the loop at its next event.
                let _ = self.ui.send(Event::Checkpoint(checkpoint)).await;
            }
            Err(error) => self.unrecorded(run, &error),
        }
    }

    fn unrecorded(&self, run: RunId, error: &anyhow::Error) {
        warn!(
            event = "checkpoint.failed",
            kind = crate::error::class(error),
            thread = self.thread.0,
            run = run.0
        );
    }

    async fn show_queue(&self) -> Result<(), String> {
        let queue = self.store.queue(self.thread).await.map_err(unsaved)?;
        self.show(queue).await;
        Ok(())
    }

    fn remember(&self, picks: &Picks) -> Vec<Change> {
        Setting::ALL
            .into_iter()
            .filter_map(|setting| {
                Some(Change::Remember {
                    thread: self.thread,
                    setting,
                    value: picks.get(setting)?.to_owned(),
                })
            })
            .collect()
    }

    async fn save_catalog(&self, options: &SessionOptions) {
        let Some(list) = options
            .model
            .as_ref()
            .filter(|list| !list.choices.is_empty())
        else {
            return;
        };
        // The catalog is a cache. Keep writes in event order without closing
        // a working session if a catalog write fails.
        let _ = self
            .store
            .commit(vec![Change::ModelCatalog(ModelCatalog {
                profile: self.profile.to_owned(),
                models: list.choices.clone(),
            })])
            .await;
    }

    /// Reads the attachments as they are now. The error is for the user.
    async fn load(&self, attachments: &[Attachment], images: bool) -> Result<Vec<Content>, String> {
        if !images && let Some(image) = attachments.iter().find(|a| a.is_image()) {
            return Err(t::images_unsupported(&image.name));
        }
        let mut content = Vec::with_capacity(attachments.len());
        for attachment in attachments {
            let Some(ops) = &self.attachments else {
                return Err(t::no_attachments().into());
            };
            let loaded = ops.load(attachment.clone()).await;
            content.push(loaded.map_err(|error| format!("{error:#}"))?);
        }
        Ok(content)
    }

    /// Hands a stored prompt over to the agent. `false` when an attachment
    /// cannot be sent: the agent got nothing and the turn is undone.
    async fn deliver(
        &self,
        mut prompt: Prompt,
        images: bool,
        before: &mut Option<Before>,
    ) -> Result<bool, String> {
        match self.load(&prompt.attachments, images).await {
            Ok(content) => {
                prompt.content = content;
                *before = self.before(prompt.id).await;
                self.send(Command::Prompt(prompt)).await?;
                Ok(true)
            }
            Err(reason) => {
                warn!(
                    event = "turn.withdrawn",
                    reason = "attachment",
                    thread = self.thread.0,
                    run = prompt.id.0
                );
                self.commit(vec![
                    Change::WithdrawRun(prompt.id),
                    // Messages added after this one must not overtake it.
                    Change::PauseQueue(self.thread, PauseReason::Attachment),
                ])
                .await?;
                // A closed window ends the loop at its next event.
                let _ = self.ui.send(Event::NotSent(Some(prompt.id), reason)).await;
                self.show_queue().await?;
                Ok(false)
            }
        }
    }

    async fn send(&self, command: Command) -> Result<(), String> {
        self.to_driver
            .send(command)
            .await
            .map_err(|_| t::agent_unavailable().to_owned())
    }
}
