//! Session settings the agent offers: mode, model and reasoning effort.
//! ACP config options come first, as ACP recommends; the older `modes` field
//! is used only when there is no mode option.
use super::*;
use acp::v1::schema::SessionConfigValueId;
use acp::v1::schema::{AvailableCommand, AvailableCommandInput};
use bc_engine::{AgentCommand, Choice, Choices, SessionOptions, Setting};
use bc_i18n::agent as t;

#[derive(Clone, Debug)]
pub(crate) enum Control {
    /// `session/set_config_option` on this option.
    Config(SessionConfigId),
    /// `session/set_mode`.
    LegacyMode,
}

#[derive(Debug, Default)]
pub(crate) struct Controls {
    mode: Option<Control>,
    model: Option<Control>,
    effort: Option<Control>,
}

impl Controls {
    fn get(&self, setting: Setting) -> Option<&Control> {
        match setting {
            Setting::Mode => self.mode.as_ref(),
            Setting::Model => self.model.as_ref(),
            Setting::Effort => self.effort.as_ref(),
        }
    }

    fn slot(&mut self, setting: Setting) -> &mut Option<Control> {
        match setting {
            Setting::Mode => &mut self.mode,
            Setting::Model => &mut self.model,
            Setting::Effort => &mut self.effort,
        }
    }
}

fn setting_of(option: &SessionConfigOption) -> Option<Setting> {
    match &option.category {
        Some(SessionConfigOptionCategory::Mode) => Some(Setting::Mode),
        Some(SessionConfigOptionCategory::Model) => Some(Setting::Model),
        Some(SessionConfigOptionCategory::ThoughtLevel) => Some(Setting::Effort),
        // Older adapters name the model option without a category.
        None if option.id.0.as_ref() == "model" => Some(Setting::Model),
        _ => None,
    }
}

fn choices(select: &SessionConfigSelect) -> Choices {
    let choice = |option: &SessionConfigSelectOption, group: Option<&str>| Choice {
        id: option.value.0.to_string(),
        name: option.name.clone(),
        description: option.description.clone(),
        group: group.map(str::to_owned),
    };
    let choices = match &select.options {
        SessionConfigSelectOptions::Ungrouped(options) => {
            options.iter().map(|o| choice(o, None)).collect()
        }
        SessionConfigSelectOptions::Grouped(groups) => groups
            .iter()
            .flat_map(|g| g.options.iter().map(|o| choice(o, Some(&g.name))))
            .collect(),
        _ => Vec::new(),
    };
    Choices {
        current: select.current_value.0.to_string(),
        choices,
    }
}

/// The settings in `configs`, with the legacy mode list as a fallback.
fn read(
    configs: &[SessionConfigOption],
    legacy: Option<&SessionModeState>,
) -> (Controls, SessionOptions) {
    let mut controls = Controls::default();
    let mut options = SessionOptions::default();
    for option in configs {
        let (Some(setting), SessionConfigKind::Select(select)) = (setting_of(option), &option.kind)
        else {
            continue;
        };
        if options.get(setting).is_some() {
            continue;
        }
        let found = choices(select);
        if found.choices.is_empty() {
            continue;
        }
        *options.get_mut(setting) = Some(found);
        *controls.slot(setting) = Some(Control::Config(option.id.clone()));
    }
    if let (None, Some(legacy)) = (&options.mode, legacy) {
        let found = Choices {
            current: legacy.current_mode_id.0.to_string(),
            choices: legacy
                .available_modes
                .iter()
                .map(|mode| Choice {
                    id: mode.id.0.to_string(),
                    name: mode.name.clone(),
                    description: mode.description.clone(),
                    group: None,
                })
                .collect(),
        };
        if !found.choices.is_empty() {
            options.mode = Some(found);
            controls.mode = Some(Control::LegacyMode);
        }
    }
    (controls, options)
}

/// The names of the model and the effort in effect.
pub(crate) fn names(configs: &[SessionConfigOption]) -> (Option<String>, Option<String>) {
    let (_, options) = read(configs, None);
    let name = |choices: Option<Choices>| {
        choices.map(|choices| choices.name_of(&choices.current).to_owned())
    };
    (name(options.model), name(options.effort))
}

/// The open session's settings. After opening they change only in the order the
/// agent's messages arrive. The connection waits for each settings reply
/// to be handled before dispatching another message.
pub(crate) struct Live {
    pub(crate) session: SessionId,
    controls: Controls,
    legacy_modes: Option<SessionModeState>,
    pub(crate) options: SessionOptions,
    /// `Ready` is queued: the engine hears about later changes.
    pub(crate) announced: bool,
}

pub(crate) type Shared = Arc<std::sync::Mutex<Option<Live>>>;

impl Live {
    pub(crate) fn new(
        session: SessionId,
        configs: &[SessionConfigOption],
        legacy: Option<&SessionModeState>,
    ) -> Self {
        let (controls, options) = read(configs, legacy);
        Self {
            session,
            controls,
            legacy_modes: legacy.cloned(),
            options,
            announced: false,
        }
    }

    fn refresh(&mut self, configs: &[SessionConfigOption]) {
        (self.controls, self.options) = read(configs, self.legacy_modes.as_ref());
    }

    fn set_mode(&mut self, mode: &str) {
        if let Some(legacy) = &mut self.legacy_modes {
            legacy.current_mode_id = mode.to_owned().into();
        }
        if let Some(modes) = &mut self.options.mode {
            modes.current = mode.to_owned();
        }
    }

    /// Takes in a change the agent made on its own, and says what to report.
    pub(crate) fn apply(&mut self, update: &SessionUpdate) -> Option<Event> {
        match update {
            SessionUpdate::CurrentModeUpdate(update) if self.controls.mode.is_some() => {
                let mode = update.current_mode_id.0.to_string();
                self.set_mode(&mode);
                Some(Event::Changed(Setting::Mode, mode))
            }
            // The full list of options. An empty one (also what is left of
            // entries the SDK could not read) says nothing, so nothing is lost.
            SessionUpdate::ConfigOptionUpdate(update) if !update.config_options.is_empty() => {
                let before = self.options.clone();
                self.refresh(&update.config_options);
                (self.options != before).then(|| Event::Offered(self.options.clone()))
            }
            _ => None,
        }
    }
}

/// More would not fit any list the user could read.
const COMMANDS: usize = 1_000;

/// The commands of a message that begins with `/`.
pub(crate) fn commands(offered: Vec<AvailableCommand>) -> Vec<AgentCommand> {
    let one_line = |text: &str| -> String {
        let words: Vec<_> = text.split_whitespace().take(60).collect();
        words.join(" ")
    };
    offered
        .into_iter()
        .take(COMMANDS)
        .filter_map(|command| {
            let name = command.name.trim().trim_start_matches('/').to_owned();
            // With a space inside the agent would take the rest for arguments.
            let usable = !name.is_empty() && !name.contains(char::is_whitespace);
            usable.then(|| AgentCommand {
                name,
                description: one_line(&command.description),
                hint: match command.input {
                    Some(AvailableCommandInput::Unstructured(input)) => Some(one_line(&input.hint)),
                    _ => None,
                }
                .filter(|hint| !hint.is_empty()),
            })
        })
        .collect()
}

const LIMIT: Duration = Duration::from_secs(10);

/// Switches `setting` to `wanted` once the agent confirms it, and takes in
/// everything the agent reports back (a new model can come with other effort
/// levels). Success is reported to the engine here, in the reply's place among
/// the agent's messages; the caller reports a failure.
pub(crate) async fn set(
    cx: &ConnectionTo<Agent>,
    shared: &Shared,
    events: &mpsc::Sender<Event>,
    setting: Setting,
    wanted: &str,
) -> Result<()> {
    let (session, control) = {
        let live = shared.lock().unwrap();
        let live = live.as_ref().context(t::session_closed())?;
        let offered = live
            .options
            .get(setting)
            .is_some_and(|choices| choices.get(wanted).is_some());
        ensure!(offered, t::not_offered());
        (live.session.clone(), live.controls.get(setting).cloned())
    };
    let (shared, events) = (shared.clone(), events.clone());
    match control {
        Some(Control::Config(id)) => {
            let request = SetSessionConfigOptionRequest::new(
                session,
                id,
                SessionConfigOptionValue::ValueId {
                    value: SessionConfigValueId::new(wanted),
                },
            );
            let wanted = wanted.to_owned();
            in_order(
                cx,
                request,
                LIMIT,
                t::setting_timeout(),
                move |confirmed| async move {
                    let (switched, report) = {
                        let mut live = shared.lock().unwrap();
                        let live = live.as_mut().context(t::session_closed())?;
                        live.refresh(&confirmed.config_options);
                        let current = live.options.get(setting).map(|c| c.current.as_str());
                        let switched = current == Some(wanted.as_str());
                        let options = live.options.clone();
                        let report = live.announced.then(|| match switched {
                            true => Event::Options(options),
                            // Show what the agent has; the change itself failed.
                            false => Event::Offered(options),
                        });
                        (switched, report)
                    };
                    if let Some(report) = report {
                        events.send(report).await?;
                    }
                    ensure!(switched, t::setting_unconfirmed());
                    Ok(())
                },
            )
            .await
        }
        Some(Control::LegacyMode) => {
            let request = SetSessionModeRequest::new(session, wanted.to_owned());
            let wanted = wanted.to_owned();
            in_order(cx, request, LIMIT, t::mode_timeout(), move |_| async move {
                let report = {
                    let mut live = shared.lock().unwrap();
                    let live = live.as_mut().context(t::session_closed())?;
                    live.set_mode(&wanted);
                    live.announced.then(|| Event::Options(live.options.clone()))
                };
                if let Some(report) = report {
                    events.send(report).await?;
                }
                Ok(())
            })
            .await
        }
        None => bail!(t::no_such_setting()),
    }
}
