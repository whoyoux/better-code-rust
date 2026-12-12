//! Agent session modes. The `mode` config option comes first, as ACP
//! recommends; the older `modes` field is used only when there is none.
use super::*;
use acp::v1::schema::SessionConfigValueId;

#[derive(Clone, Debug)]
pub(crate) enum ModeControl {
    /// `session/set_config_option` on this option.
    Config(SessionConfigId),
    /// `session/set_mode`.
    Legacy,
}

pub(crate) fn read(
    configs: &[SessionConfigOption],
    legacy: Option<&SessionModeState>,
) -> Option<(ModeControl, Modes)> {
    let option = configs.iter().find_map(|option| match &option.kind {
        SessionConfigKind::Select(select)
            if option.category == Some(SessionConfigOptionCategory::Mode) =>
        {
            Some((option, select))
        }
        _ => None,
    });
    let (control, modes) = match option {
        Some((option, select)) => (
            ModeControl::Config(option.id.clone()),
            Modes {
                current: select.current_value.0.to_string(),
                choices: select_values(select)
                    .into_iter()
                    .map(|choice| ModeChoice {
                        id: choice.value.0.to_string(),
                        name: choice.name.clone(),
                        description: choice.description.clone(),
                    })
                    .collect(),
            },
        ),
        None => {
            let legacy = legacy?;
            (
                ModeControl::Legacy,
                Modes {
                    current: legacy.current_mode_id.0.to_string(),
                    choices: legacy
                        .available_modes
                        .iter()
                        .map(|mode| ModeChoice {
                            id: mode.id.0.to_string(),
                            name: mode.name.clone(),
                            description: mode.description.clone(),
                        })
                        .collect(),
                },
            )
        }
    };
    (!modes.choices.is_empty()).then_some((control, modes))
}

impl ModeControl {
    /// The new mode, if this update reports one.
    pub(crate) fn switched(&self, update: &SessionUpdate) -> Option<String> {
        match (self, update) {
            (_, SessionUpdate::CurrentModeUpdate(update)) => {
                Some(update.current_mode_id.0.to_string())
            }
            (Self::Config(id), SessionUpdate::ConfigOptionUpdate(update)) => update
                .config_options
                .iter()
                .find(|option| option.id == *id)
                .and_then(|option| match &option.kind {
                    SessionConfigKind::Select(select) => Some(select.current_value.0.to_string()),
                    _ => None,
                }),
            _ => None,
        }
    }

    /// Switches the agent to `wanted` and returns the mode it confirmed.
    pub(crate) async fn set(
        &self,
        cx: &ConnectionTo<Agent>,
        session: &SessionId,
        wanted: &str,
    ) -> Result<String> {
        const LIMIT: Duration = Duration::from_secs(10);
        match self {
            Self::Config(id) => {
                let request = SetSessionConfigOptionRequest::new(
                    session.clone(),
                    id.clone(),
                    SessionConfigOptionValue::ValueId {
                        value: SessionConfigValueId::new(wanted),
                    },
                );
                let confirmed = timeout(LIMIT, cx.send_request(request).block_task())
                    .await
                    .context("Agent nie odpowiedział na zmianę trybu.")?
                    .map_err(explain)?;
                let current = confirmed
                    .config_options
                    .iter()
                    .find(|option| option.id == *id)
                    .and_then(|option| match &option.kind {
                        SessionConfigKind::Select(select) => {
                            Some(select.current_value.0.to_string())
                        }
                        _ => None,
                    });
                ensure!(
                    current.as_deref() == Some(wanted),
                    "Agent nie potwierdził zmiany trybu."
                );
                Ok(wanted.to_owned())
            }
            Self::Legacy => {
                let request = SetSessionModeRequest::new(session.clone(), wanted.to_owned());
                timeout(LIMIT, cx.send_request(request).block_task())
                    .await
                    .context("Agent nie odpowiedział na zmianę trybu.")?
                    .map_err(explain)?;
                Ok(wanted.to_owned())
            }
        }
    }
}
