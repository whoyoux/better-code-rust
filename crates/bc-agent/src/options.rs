//! Session settings the agent offers: mode, model and reasoning effort.
//! ACP config options come first, as ACP recommends; the older `modes` field
//! is used only when there is no mode option.
use super::*;
use acp::v1::schema::SessionConfigValueId;
use bc_engine::{Choice, Choices, SessionOptions, Setting};

#[derive(Clone, Debug)]
pub(crate) enum Control {
    /// `session/set_config_option` on this option.
    Config(SessionConfigId),
    /// `session/set_mode`.
    LegacyMode,
}

#[derive(Clone, Debug, Default)]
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
pub(crate) fn read(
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

/// Replaces the config-option settings with those in `configs`, the agent's
/// full list after a change: a new model can add or drop effort levels. A
/// legacy mode list stays.
pub(crate) fn refresh(
    controls: &mut Controls,
    options: &mut SessionOptions,
    configs: &[SessionConfigOption],
) {
    let (fresh_controls, fresh) = read(configs, None);
    for setting in Setting::ALL {
        if let Some(Control::LegacyMode) = controls.get(setting) {
            continue;
        }
        *controls.slot(setting) = fresh_controls.get(setting).cloned();
        *options.get_mut(setting) = fresh.get(setting).cloned();
    }
}

impl Controls {
    /// The settings this update reports as changed.
    pub(crate) fn switched(&self, update: &SessionUpdate) -> Vec<(Setting, String)> {
        match update {
            SessionUpdate::CurrentModeUpdate(update) if self.mode.is_some() => {
                vec![(Setting::Mode, update.current_mode_id.0.to_string())]
            }
            SessionUpdate::ConfigOptionUpdate(update) => Setting::ALL
                .into_iter()
                .filter_map(|setting| {
                    let Some(Control::Config(id)) = self.get(setting) else {
                        return None;
                    };
                    let option = update.config_options.iter().find(|o| o.id == *id)?;
                    match &option.kind {
                        SessionConfigKind::Select(select) => {
                            Some((setting, select.current_value.0.to_string()))
                        }
                        _ => None,
                    }
                })
                .collect(),
            _ => Vec::new(),
        }
    }

    /// Switches `setting` to `wanted` once the agent confirms it, and updates
    /// `options` with everything the agent reports back (a new model can come
    /// with other effort levels).
    pub(crate) async fn set(
        &mut self,
        cx: &ConnectionTo<Agent>,
        session: &SessionId,
        options: &mut SessionOptions,
        setting: Setting,
        wanted: &str,
    ) -> Result<()> {
        const LIMIT: Duration = Duration::from_secs(10);
        let offered = options
            .get(setting)
            .is_some_and(|choices| choices.get(wanted).is_some());
        ensure!(offered, "Agent nie oferuje tej opcji w tej sesji.");
        match self.get(setting).cloned() {
            Some(Control::Config(id)) => {
                let request = SetSessionConfigOptionRequest::new(
                    session.clone(),
                    id,
                    SessionConfigOptionValue::ValueId {
                        value: SessionConfigValueId::new(wanted),
                    },
                );
                let confirmed = timeout(LIMIT, cx.send_request(request).block_task())
                    .await
                    .context("Agent nie odpowiedział na zmianę ustawienia.")?
                    .map_err(explain)?;
                refresh(self, options, &confirmed.config_options);
                let current = options.get(setting).map(|c| c.current.as_str());
                ensure!(
                    current == Some(wanted),
                    "Agent nie potwierdził zmiany ustawienia."
                );
            }
            Some(Control::LegacyMode) => {
                let request = SetSessionModeRequest::new(session.clone(), wanted.to_owned());
                timeout(LIMIT, cx.send_request(request).block_task())
                    .await
                    .context("Agent nie odpowiedział na zmianę trybu.")?
                    .map_err(explain)?;
                if let Some(mode) = &mut options.mode {
                    mode.current = wanted.to_owned();
                }
            }
            None => bail!("Agent nie udostępnia tego ustawienia."),
        }
        Ok(())
    }
}
